//! Tag index derived from `fields_json` using the engine’s tag normalization.

use crate::{sql_err, SqliteStore};
use hboard_core::store::{Record, StoreError};
use rusqlite::{params, Connection};

pub(crate) const MIGRATION: &str = "
    CREATE TABLE record_tags (
        project TEXT NOT NULL,
        record_id TEXT NOT NULL,
        tag TEXT NOT NULL,
        PRIMARY KEY (project, record_id, tag),
        FOREIGN KEY (project, record_id) REFERENCES records(project, id) ON DELETE CASCADE
    );
    CREATE INDEX record_tags_project_tag ON record_tags(project, tag);
";

pub(crate) const REBUILD_MIGRATION: &str = "
    DROP TRIGGER IF EXISTS record_tags_after_insert;
    DROP TRIGGER IF EXISTS record_tags_after_update;
    DELETE FROM record_tags;
";

pub(crate) fn rebuild(conn: &Connection) -> Result<(), StoreError> {
    let mut statement = conn
        .prepare(
            "SELECT r.project, r.id, CASE WHEN r.kind = 'memory'
                THEN json_extract(a.revision_json, '$.fields')
                ELSE r.fields_json END
             FROM records r LEFT JOIN approved_revisions a
               ON a.doc_id = r.id AND a.revision_id = r.current_revision",
        )
        .map_err(sql_err)?;
    let mut rows = statement.query([]).map_err(sql_err)?;
    while let Some(row) = rows.next().map_err(sql_err)? {
        let fields: Option<String> = row.get(2).map_err(sql_err)?;
        if let Some(fields) = fields {
            insert(
                conn,
                &row.get::<_, String>(0).map_err(sql_err)?,
                &row.get::<_, String>(1).map_err(sql_err)?,
                &fields,
            )?;
        }
    }
    Ok(())
}

pub(crate) fn refresh(conn: &Connection, rec: &Record) -> Result<(), StoreError> {
    if rec.kind == "memory" {
        return refresh_memory(conn, &rec.id);
    }
    replace(conn, &rec.project, &rec.id, &rec.fields_json)
}

pub(crate) fn refresh_memory(conn: &Connection, id: &str) -> Result<(), StoreError> {
    use rusqlite::OptionalExtension;
    let entry = conn
        .query_row(
            "SELECT r.project, COALESCE(json_extract(a.revision_json, '$.fields'), '{}')
         FROM records r LEFT JOIN approved_revisions a
           ON a.doc_id = r.id AND a.revision_id = r.current_revision
         WHERE r.id = ?1 AND r.kind = 'memory'",
            [id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(sql_err)?;
    if let Some((project, fields)) = entry {
        replace(conn, &project, id, &fields)?;
    }
    Ok(())
}

fn replace(conn: &Connection, project: &str, id: &str, fields: &str) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM record_tags WHERE project = ?1 AND record_id = ?2",
        params![project, id],
    )
    .map_err(sql_err)?;
    insert(conn, project, id, fields)
}

fn insert(conn: &Connection, project: &str, id: &str, fields: &str) -> Result<(), StoreError> {
    let tags = hboard_core::engine::pm::stored_tags(fields);
    if tags.is_empty() {
        return Ok(());
    }
    let mut statement = conn
        .prepare_cached("INSERT INTO record_tags (project, record_id, tag) VALUES (?1, ?2, ?3)")
        .map_err(sql_err)?;
    for tag in tags {
        statement
            .execute(params![project, id, tag])
            .map_err(sql_err)?;
    }
    Ok(())
}

pub(crate) fn list_filtered(
    conn: &Connection,
    project: &str,
    domain: Option<&str>,
    tag: Option<&str>,
    after: Option<(&str, &str)>,
    limit: Option<i64>,
) -> Result<Vec<Record>, StoreError> {
    let (created_at, id) = after.map_or((None, None), |(created_at, id)| {
        (Some(created_at), Some(id))
    });
    let sql = crate::record_rows(
        "SELECT r.* FROM records r
         WHERE r.project = ?1
           AND (r.kind != 'memory' OR r.current_revision IS NOT NULL)
           AND (?2 IS NULL OR EXISTS (
                SELECT 1 FROM record_domains d
                WHERE d.project = r.project AND d.record_id = r.id AND d.domain = ?2))
           AND (?3 IS NULL OR EXISTS (
                SELECT 1 FROM record_tags t
                WHERE t.project = r.project AND t.record_id = r.id AND t.tag = ?3))
           AND (?4 IS NULL OR (r.created_at, r.id) > (?4, ?5))
         ORDER BY r.created_at, r.id
         LIMIT ?6",
        "ORDER BY page.created_at, page.id",
    );
    let mut statement = conn.prepare(&sql).map_err(sql_err)?;
    let rows = statement
        .query_map(
            params![project, domain, tag, created_at, id, limit.unwrap_or(-1)],
            crate::row_to_record,
        )
        .map_err(sql_err)?;
    rows.map(|row| row.map_err(sql_err)).collect()
}

pub(crate) fn counts(
    conn: &Connection,
    project: &str,
    domain: Option<&str>,
) -> Result<Vec<(String, i64)>, StoreError> {
    let mut statement = conn
        .prepare(
            "SELECT t.tag, COUNT(*)
             FROM record_tags t
             WHERE t.project = ?1
               AND (?2 IS NULL OR EXISTS (
                    SELECT 1 FROM record_domains d
                    WHERE d.project = t.project AND d.record_id = t.record_id AND d.domain = ?2))
             GROUP BY t.tag
             ORDER BY COUNT(*) DESC, t.tag ASC
             LIMIT 200",
        )
        .map_err(sql_err)?;
    let rows = statement
        .query_map(params![project, domain], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .map_err(sql_err)?;
    rows.map(|row| row.map_err(sql_err)).collect()
}

impl SqliteStore {
    /// Tags on one record, for tests and repair checks.
    ///
    /// # Errors
    /// Returns a store error when the index cannot be read.
    pub fn record_tag_index(&self, id: &str) -> Result<Vec<String>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn
            .prepare("SELECT tag FROM record_tags WHERE record_id = ?1 ORDER BY tag")
            .map_err(sql_err)?;
        let rows = statement
            .query_map([id], |row| row.get(0))
            .map_err(sql_err)?;
        rows.map(|row| row.map_err(sql_err)).collect()
    }
}
