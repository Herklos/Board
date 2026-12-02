//! SQLite revision storage, approved mirror, and publish outbox.

use hboard_core::store::{
    content::{ContentCapabilities, ContentStore, Revision},
    StoreError,
};
use rusqlite::{params, Connection, OptionalExtension};

use crate::{sql_err, SqliteStore};

pub(super) const MIGRATION: &str = "
ALTER TABLE records ADD COLUMN current_revision TEXT;
ALTER TABLE records ADD COLUMN current_digest TEXT;
ALTER TABLE records ADD COLUMN content_adapter TEXT;
CREATE TABLE content_proposals (
  approval_id TEXT PRIMARY KEY REFERENCES approvals(id),
  adapter TEXT NOT NULL, revision_json TEXT NOT NULL
);
CREATE TABLE approved_revisions (
  doc_id TEXT NOT NULL REFERENCES records(id), revision_id TEXT NOT NULL,
  digest TEXT NOT NULL, revision_json TEXT NOT NULL,
  PRIMARY KEY (doc_id, revision_id)
);
CREATE TABLE content_revisions (
  doc_id TEXT NOT NULL, revision_id TEXT NOT NULL,
  digest TEXT NOT NULL, revision_json TEXT NOT NULL,
  PRIMARY KEY (doc_id, revision_id)
);
CREATE TABLE publish_outbox (
  id TEXT PRIMARY KEY REFERENCES approvals(id),
  doc_id TEXT NOT NULL, revision_id TEXT NOT NULL, adapter TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('pending', 'done')),
  attempts INTEGER NOT NULL CHECK (attempts >= 0), next_attempt INTEGER NOT NULL, last_error TEXT,
  FOREIGN KEY (doc_id, revision_id) REFERENCES approved_revisions(doc_id, revision_id)
);
CREATE INDEX publish_outbox_due ON publish_outbox(state, next_attempt, id);
";

const INSERT_PUBLISHED: &str = "INSERT INTO content_revisions VALUES (?1,?2,?3,?4)
    ON CONFLICT(doc_id,revision_id) DO NOTHING";
const READ_PUBLISHED: &str =
    "SELECT digest,revision_json FROM content_revisions WHERE doc_id=?1 AND revision_id=?2";
const INSERT_APPROVED: &str = "INSERT INTO approved_revisions VALUES (?1,?2,?3,?4)
    ON CONFLICT(doc_id,revision_id) DO NOTHING";
const READ_APPROVED: &str =
    "SELECT digest,revision_json FROM approved_revisions WHERE doc_id=?1 AND revision_id=?2";

/// The engine record's pointer to its currently approved content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentContent {
    /// Current revision ID.
    pub current_revision: String,
    /// Expected SHA-256 digest.
    pub current_digest: String,
    /// Adapter selected when the proposal was staged.
    pub content_adapter: String,
}

struct DueJob {
    id: String,
    adapter: String,
    attempts: i64,
    revision: Revision,
}

fn decode_revision(row: &(String, String), ids: (&str, &str)) -> Result<Revision, StoreError> {
    let revision: Revision = serde_json::from_str(&row.1)?;
    revision.verify_digest(&row.0)?;
    if revision.doc_id != ids.0 || revision.revision_id != ids.1 {
        return Err(StoreError::Conflict("content_identity_mismatch".into()));
    }
    Ok(revision)
}

fn load_revision(
    conn: &Connection,
    sql: &str,
    doc_id: &str,
    revision_id: &str,
) -> Result<Revision, StoreError> {
    let row = conn
        .query_row(sql, params![doc_id, revision_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()
        .map_err(sql_err)?
        .ok_or_else(|| StoreError::NotFound(format!("revision {doc_id}/{revision_id}")))?;
    decode_revision(&row, (doc_id, revision_id))
}

fn insert_revision(
    conn: &Connection,
    insert: &str,
    read: &str,
    revision: &Revision,
) -> Result<(), StoreError> {
    revision.verify_digest(&revision.digest)?;
    let json = serde_json::to_string(revision)?;
    let inserted = conn
        .execute(
            insert,
            params![revision.doc_id, revision.revision_id, revision.digest, json],
        )
        .map_err(sql_err)?;
    if inserted == 0
        && load_revision(conn, read, &revision.doc_id, &revision.revision_id)? != *revision
    {
        return Err(StoreError::Conflict("content_revision_immutable".into()));
    }
    Ok(())
}

impl ContentStore for SqliteStore {
    fn content_capabilities(&self) -> ContentCapabilities {
        ContentCapabilities {
            durable_write: true,
            markdown_body: true,
            typed_links: true,
            revision_history: true,
            ..ContentCapabilities::default()
        }
    }

    fn put_revision(&self, revision: &Revision) -> Result<(), StoreError> {
        let conn = self.lock()?;
        insert_revision(&conn, INSERT_PUBLISHED, READ_PUBLISHED, revision)
    }

    fn read_revision(
        &self,
        doc_id: &str,
        revision_id: &str,
        expected_digest: &str,
    ) -> Result<Revision, StoreError> {
        let conn = self.lock()?;
        let revision = load_revision(&conn, READ_PUBLISHED, doc_id, revision_id)?;
        revision.verify_digest(expected_digest)?;
        Ok(revision)
    }
}

impl SqliteStore {
    /// Stage an immutable revision against a pending approval for its record.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid revision or an absent, decided or already bound gate.
    pub fn stage_content(
        &self,
        approval_id: &str,
        adapter: &str,
        revision: &Revision,
    ) -> Result<(), StoreError> {
        revision.verify_digest(&revision.digest)?;
        if adapter.is_empty() {
            return Err(StoreError::Conflict("content_adapter_missing".into()));
        }
        let json = serde_json::to_string(revision)?;
        let inserted = self
            .lock()?
            .execute(
                "INSERT INTO content_proposals
             SELECT a.id,?2,?3 FROM approvals a
             JOIN steps s ON s.id=a.step_id JOIN records r ON r.id=s.record_id
             WHERE a.id=?1 AND a.state='pending' AND s.name GLOB 'gate:*'
               AND r.id=?4 AND r.kind=?5
             ON CONFLICT(approval_id) DO NOTHING",
                params![approval_id, adapter, json, revision.doc_id, revision.kind],
            )
            .map_err(sql_err)?;
        if inserted == 0 {
            return Err(StoreError::Conflict("content_gate_unavailable".into()));
        }
        Ok(())
    }

    /// Return the current content pointer for an engine record, if set.
    ///
    /// # Errors
    ///
    /// Returns a store error on query failure.
    pub fn current_content(&self, doc_id: &str) -> Result<Option<CurrentContent>, StoreError> {
        self.lock()?
            .query_row(
                "SELECT current_revision,current_digest,content_adapter FROM records
             WHERE id=?1 AND current_revision IS NOT NULL",
                [doc_id],
                |r| {
                    Ok(CurrentContent {
                        current_revision: r.get(0)?,
                        current_digest: r.get(1)?,
                        content_adapter: r.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(sql_err)
    }

    /// Read an approved revision from the engine's mirror.
    ///
    /// # Errors
    ///
    /// Returns an error for missing content, a digest mismatch or a failed read.
    pub fn approved_revision(
        &self,
        doc_id: &str,
        revision_id: &str,
        expected_digest: &str,
    ) -> Result<Revision, StoreError> {
        let conn = self.lock()?;
        let revision = load_revision(&conn, READ_APPROVED, doc_id, revision_id)?;
        revision.verify_digest(expected_digest)?;
        Ok(revision)
    }

    /// Attempt each due publication once, using injected Unix seconds.
    ///
    /// A crash or competing sweeper can replay a write. The adapter's
    /// immutable-write contract makes a replay safe.
    ///
    /// # Errors
    ///
    /// Returns a store error on outbox or mirror failure. Adapter failures
    /// are recorded on the job and retried on a later sweep.
    pub fn sweep_content<'a>(
        &self,
        now: i64,
        adapter_for: impl Fn(&str) -> Option<&'a dyn ContentStore>,
    ) -> Result<usize, StoreError> {
        let jobs = {
            let conn = self.lock()?;
            due_jobs(&conn, now)?
        };
        let mut completed = 0;
        for job in jobs {
            let result = adapter_for(&job.adapter)
                .ok_or_else(|| StoreError::Backend("content_adapter_unavailable".into()))
                .and_then(|adapter| adapter.put_revision(&job.revision));
            let (state, next, error) = match result {
                Ok(()) => ("done", now, None),
                Err(error) => {
                    let delay = 1_i64 << job.attempts.min(12);
                    (
                        "pending",
                        now.saturating_add(delay.min(3600)),
                        Some(error.to_string()),
                    )
                }
            };
            let updated = self
                .lock()?
                .execute(
                    "UPDATE publish_outbox
                 SET state=?2, attempts=attempts+1, next_attempt=?3, last_error=?4
                 WHERE id=?1 AND state='pending' AND attempts=?5",
                    params![job.id, state, next, error, job.attempts],
                )
                .map_err(sql_err)?;
            if error.is_none() {
                completed += updated;
            }
        }
        Ok(completed)
    }
}

fn due_jobs(conn: &Connection, now: i64) -> Result<Vec<DueJob>, StoreError> {
    let mut statement = conn
        .prepare(
            "SELECT o.id,o.adapter,o.attempts,o.doc_id,o.revision_id,a.digest,a.revision_json
         FROM publish_outbox o JOIN approved_revisions a USING (doc_id,revision_id)
         WHERE o.state='pending' AND o.next_attempt<=?1
         ORDER BY o.next_attempt,o.rowid",
        )
        .map_err(sql_err)?;
    let mut rows = statement.query([now]).map_err(sql_err)?;
    let mut jobs = Vec::new();
    while let Some(row) = rows.next().map_err(sql_err)? {
        let doc_id: String = row.get(3).map_err(sql_err)?;
        let revision_id: String = row.get(4).map_err(sql_err)?;
        let revision = decode_revision(
            &(row.get(5).map_err(sql_err)?, row.get(6).map_err(sql_err)?),
            (&doc_id, &revision_id),
        )?;
        jobs.push(DueJob {
            id: row.get(0).map_err(sql_err)?,
            adapter: row.get(1).map_err(sql_err)?,
            attempts: row.get(2).map_err(sql_err)?,
            revision,
        });
    }
    Ok(jobs)
}

pub(super) fn promote(conn: &Connection, approval_id: &str, now: i64) -> Result<bool, StoreError> {
    let proposal: Option<(String, String)> = conn
        .query_row(
            "SELECT p.adapter,p.revision_json FROM content_proposals p
         JOIN approvals a ON a.id=p.approval_id WHERE a.id=?1 AND a.state='approved'",
            [approval_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(sql_err)?;
    let Some((adapter, json)) = proposal else {
        return Ok(false);
    };
    let revision: Revision = serde_json::from_str(&json)?;
    insert_revision(conn, INSERT_APPROVED, READ_APPROVED, &revision)?;
    conn.execute(
        "UPDATE records SET current_revision=?2,current_digest=?3,content_adapter=?4 WHERE id=?1",
        params![
            revision.doc_id,
            revision.revision_id,
            revision.digest,
            adapter
        ],
    )
    .map_err(sql_err)?;
    conn.execute(
        "INSERT INTO publish_outbox VALUES (?1,?2,?3,?4,'pending',0,?5,NULL)",
        params![
            approval_id,
            revision.doc_id,
            revision.revision_id,
            adapter,
            now
        ],
    )
    .map_err(sql_err)?;
    conn.execute(
        "DELETE FROM content_proposals WHERE approval_id=?1",
        [approval_id],
    )
    .map_err(sql_err)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::{ContentStore, Revision, SqliteStore, StoreError};
    use hboard_core::store::content::content_digest;
    use serde_json::json;

    #[test]
    fn published_body_tampering_is_refused_even_with_original_digest() {
        let store = SqliteStore::in_memory().unwrap();
        let fields = json!({"title": "Original"});
        let mut revision = Revision {
            doc_id: "doc".into(),
            revision_id: "rev".into(),
            digest: content_digest("original", &fields),
            kind: "fixture".into(),
            body: "original".into(),
            fields,
            links: json!([]),
            author: "author".into(),
            created_at: "t".into(),
        };
        store.put_revision(&revision).unwrap();
        revision.body = "tampered".into();
        let json = serde_json::to_string(&revision).unwrap();
        store.lock().unwrap().execute(
            "UPDATE content_revisions SET revision_json=?1 WHERE doc_id='doc' AND revision_id='rev'",
            [json],
        ).unwrap();
        assert!(
            matches!(
                store.read_revision("doc", "rev", &revision.digest),
                Err(StoreError::Conflict(_))
            ),
            "altered content must be refused even if the stored digest was untouched"
        );
    }
}
