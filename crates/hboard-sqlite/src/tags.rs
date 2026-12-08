//! Tag index. The table is filled from `fields_json` and kept by triggers.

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
    INSERT INTO record_tags (project, record_id, tag)
    SELECT r.project, r.id, lower(trim(j.value))
    FROM records r, json_each(json_extract(r.fields_json, '$.tags')) j
    WHERE json_valid(r.fields_json)
      AND json_type(json_extract(r.fields_json, '$.tags')) = 'array'
      AND j.\"type\" = 'text'
      AND length(trim(j.value)) > 0
    ON CONFLICT(project, record_id, tag) DO NOTHING;
    CREATE TRIGGER record_tags_after_insert
    AFTER INSERT ON records
    BEGIN
        INSERT INTO record_tags (project, record_id, tag)
        SELECT NEW.project, NEW.id, lower(trim(j.value))
        FROM json_each(json_extract(NEW.fields_json, '$.tags')) j
        WHERE json_valid(NEW.fields_json)
          AND json_type(json_extract(NEW.fields_json, '$.tags')) = 'array'
          AND j.\"type\" = 'text'
          AND length(trim(j.value)) > 0
        ON CONFLICT(project, record_id, tag) DO NOTHING;
    END;
    CREATE TRIGGER record_tags_after_update
    AFTER UPDATE OF fields_json ON records
    BEGIN
        DELETE FROM record_tags WHERE project = NEW.project AND record_id = NEW.id;
        INSERT INTO record_tags (project, record_id, tag)
        SELECT NEW.project, NEW.id, lower(trim(j.value))
        FROM json_each(json_extract(NEW.fields_json, '$.tags')) j
        WHERE json_valid(NEW.fields_json)
          AND json_type(json_extract(NEW.fields_json, '$.tags')) = 'array'
          AND j.\"type\" = 'text'
          AND length(trim(j.value)) > 0
        ON CONFLICT(project, record_id, tag) DO NOTHING;
    END;
";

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
