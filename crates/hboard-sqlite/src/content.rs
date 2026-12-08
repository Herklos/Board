//! SQLite revision storage, approved mirror, and publish outbox.

use hboard_core::store::{
    content::{content_digest, ContentCapabilities, ContentStore, Revision},
    Approval, ContentDrift, Step, StoreError,
};
use rusqlite::{params, Connection, OptionalExtension};

use crate::{sql_err, SqliteStore};

pub(super) const DRIFT_MIGRATION: &str = "
CREATE TABLE content_drift (
  doc_id TEXT PRIMARY KEY,
  external_digest TEXT NOT NULL,
  external_json TEXT NOT NULL,
  detected_at TEXT NOT NULL,
  choice TEXT
);
";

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
        hboard_core::store::content::sqlite_content_capabilities()
    }

    fn observe_revision(&self, doc_id: &str, revision_id: &str) -> Result<Revision, StoreError> {
        let conn = self.lock()?;
        load_revision(&conn, READ_PUBLISHED, doc_id, revision_id)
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
        let conn = self.lock()?;
        stage(&conn, approval_id, adapter, revision)
    }

    /// Return the current content pointer for an engine record, if set.
    ///
    /// # Errors
    ///
    /// Returns a store error on query failure.
    pub fn current_content(&self, doc_id: &str) -> Result<Option<CurrentContent>, StoreError> {
        let conn = self.lock()?;
        read_pointer(&conn, doc_id)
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

    /// Compare every approved document with the adapter that claims edit detection.
    ///
    /// An adapter that does not report `external_edit_detection` is skipped.
    /// A read error is not drift. This does not write the publish outbox.
    ///
    /// # Errors
    ///
    /// Returns a store error when the drift table cannot be read or written.
    pub fn reconcile_with<'a>(
        &self,
        now: i64,
        adapter_for: impl Fn(&str) -> Option<&'a dyn ContentStore>,
    ) -> Result<usize, StoreError> {
        let rows = {
            let conn = self.lock()?;
            approved_pointers(&conn)?
        };
        let mut marked = 0;
        for row in rows {
            let Some(adapter) = adapter_for(&row.adapter) else {
                continue;
            };
            if !adapter.content_capabilities().external_edit_detection {
                continue;
            }
            let Ok(observed) = adapter.observe_revision(&row.doc_id, &row.revision_id) else {
                continue;
            };
            if note_observation(self, &row, &observed, now)? {
                marked += 1;
            }
        }
        Ok(marked)
    }

    /// On-read check against this store. SQLite does not detect external edits,
    /// so this returns without writing a drift row.
    ///
    /// # Errors
    ///
    /// Returns a store error when the pointer cannot be read.
    pub fn reconcile_self(&self, doc_id: &str, now: i64) -> Result<(), StoreError> {
        if !self.content_capabilities().external_edit_detection {
            return Ok(());
        }
        let _ = (doc_id, now);
        Ok(())
    }

    /// Whether a drift row exists for `doc_id`.
    ///
    /// # Errors
    ///
    /// Returns a store error when the read fails.
    pub fn drift_flag(&self, doc_id: &str) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        drift_flag(&conn, doc_id)
    }

    /// Drift rows that still offer adopt and overwrite.
    ///
    /// # Errors
    ///
    /// Returns a store error when the read fails.
    pub fn open_drift(&self) -> Result<Vec<ContentDrift>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn
            .prepare(
                "SELECT doc_id, external_digest, detected_at FROM content_drift
                 WHERE choice IS NULL ORDER BY detected_at, doc_id",
            )
            .map_err(sql_err)?;
        let rows = statement
            .query_map([], |row| {
                Ok(ContentDrift {
                    doc_id: row.get(0)?,
                    external_digest: row.get(1)?,
                    detected_at: row.get(2)?,
                })
            })
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(sql_err)?);
        }
        Ok(out)
    }

    /// Apply `adopt` or `overwrite` to an open drift row.
    ///
    /// Overwrite republishes the approved revision through this store.
    /// Neither choice updates the approved mirror.
    ///
    /// # Errors
    ///
    /// Returns a store error when the choice is unknown, the row is missing,
    /// or the proposal cannot be staged.
    pub fn choose_open_drift(
        &self,
        doc_id: &str,
        choice: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        match choice {
            "adopt" => self.adopt_open_drift(doc_id, now),
            "overwrite" => self.overwrite_with(doc_id, self),
            _ => Err(StoreError::Conflict("bad_choice".into())),
        }
    }

    /// Republish the approved revision through `adapter` and clear the flag.
    ///
    /// # Errors
    ///
    /// Returns a store error when the row is not open, the approved revision
    /// is missing, or the adapter refuses the write. A refused write leaves
    /// the flag set.
    pub fn overwrite_with(
        &self,
        doc_id: &str,
        adapter: &dyn ContentStore,
    ) -> Result<(), StoreError> {
        let revision = {
            let conn = self.lock()?;
            ensure_open(&conn, doc_id)?;
            let (revision_id, digest) = conn
                .query_row(
                    "SELECT current_revision, current_digest FROM records
                     WHERE id=?1 AND current_revision IS NOT NULL",
                    [doc_id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(sql_err)?
                .ok_or_else(|| StoreError::NotFound(format!("approved content {doc_id}")))?;
            load_revision(&conn, READ_APPROVED, doc_id, &revision_id).and_then(|revision| {
                revision.verify_digest(&digest)?;
                Ok(revision)
            })?
        };
        adapter.put_revision(&revision)?;
        self.lock()?
            .execute(
                "DELETE FROM content_drift WHERE doc_id=?1 AND choice IS NULL",
                [doc_id],
            )
            .map_err(sql_err)?;
        Ok(())
    }

    fn adopt_open_drift(&self, doc_id: &str, now: i64) -> Result<(), StoreError> {
        let conn = self.lock()?;
        if self.in_tx.swap(true, std::sync::atomic::Ordering::SeqCst) {
            self.in_tx.store(false, std::sync::atomic::Ordering::SeqCst);
            return Err(StoreError::Conflict("nested_transaction".into()));
        }
        let result = (|| {
            conn.execute_batch("BEGIN IMMEDIATE;").map_err(sql_err)?;
            let outcome = adopt_in_tx(&conn, doc_id, now);
            match &outcome {
                Ok(()) => conn.execute_batch("COMMIT;").map_err(sql_err)?,
                Err(_) => {
                    let _ = conn.execute_batch("ROLLBACK;");
                }
            }
            outcome
        })();
        self.in_tx.store(false, std::sync::atomic::Ordering::SeqCst);
        result
    }
}

struct ApprovedPointer {
    doc_id: String,
    revision_id: String,
    digest: String,
    adapter: String,
}

fn approved_pointers(conn: &Connection) -> Result<Vec<ApprovedPointer>, StoreError> {
    let mut statement = conn
        .prepare(
            "SELECT id, current_revision, current_digest, content_adapter FROM records
             WHERE current_revision IS NOT NULL AND content_adapter IS NOT NULL
             ORDER BY id",
        )
        .map_err(sql_err)?;
    let rows = statement
        .query_map([], |row| {
            Ok(ApprovedPointer {
                doc_id: row.get(0)?,
                revision_id: row.get(1)?,
                digest: row.get(2)?,
                adapter: row.get(3)?,
            })
        })
        .map_err(sql_err)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(sql_err)?);
    }
    Ok(out)
}

fn note_observation(
    store: &SqliteStore,
    pointer: &ApprovedPointer,
    observed: &Revision,
    now: i64,
) -> Result<bool, StoreError> {
    let mismatch = observed.digest != pointer.digest
        || observed.digest != content_digest(&observed.body, &observed.fields);
    let conn = store.lock()?;
    if !mismatch {
        conn.execute(
            "DELETE FROM content_drift WHERE doc_id=?1",
            [&pointer.doc_id],
        )
        .map_err(sql_err)?;
        return Ok(false);
    }
    let json = serde_json::to_string(observed)?;
    conn.execute(
        "INSERT INTO content_drift (doc_id, external_digest, external_json, detected_at, choice)
         VALUES (?1, ?2, ?3, ?4, NULL)
         ON CONFLICT(doc_id) DO UPDATE SET
           external_digest=excluded.external_digest,
           external_json=excluded.external_json,
           detected_at=excluded.detected_at
         WHERE content_drift.choice IS NULL",
        params![pointer.doc_id, observed.digest, json, now.to_string()],
    )
    .map_err(sql_err)?;
    Ok(true)
}

fn ensure_open(conn: &Connection, doc_id: &str) -> Result<(), StoreError> {
    let choice: Option<Option<String>> = conn
        .query_row(
            "SELECT choice FROM content_drift WHERE doc_id=?1",
            [doc_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(sql_err)?;
    match choice {
        None => Err(StoreError::NotFound(format!("drift {doc_id}"))),
        Some(Some(_)) => Err(StoreError::Conflict("drift_already_chosen".into())),
        Some(None) => Ok(()),
    }
}

fn adopt_in_tx(conn: &Connection, doc_id: &str, now: i64) -> Result<(), StoreError> {
    ensure_open(conn, doc_id)?;
    let (kind, json): (String, String) = conn
        .query_row(
            "SELECT r.kind, d.external_json FROM content_drift d
             JOIN records r ON r.id=d.doc_id WHERE d.doc_id=?1",
            [doc_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(sql_err)?;
    let mut revision: Revision = serde_json::from_str(&json)?;
    revision.kind = kind;
    revision.revision_id = format!("{}-outside-{now}", revision.revision_id);
    revision.verify_digest(&revision.digest)?;
    let step_id = format!("drift-gate-{now}-{doc_id}");
    let approval_id = format!("drift-adopt-{now}-{doc_id}");
    crate::create_step(
        conn,
        &Step {
            id: step_id.clone(),
            run_id: format!("drift-run-{now}-{doc_id}"),
            record_id: doc_id.to_string(),
            flow_index: 0,
            name: "gate:adopt".into(),
            role: "person".into(),
            team: "product".into(),
            state: "awaiting_approval".into(),
            attempt: 0,
            max_attempts: 1,
            lease_owner: None,
            lease_expires_at: None,
            last_activity_at: None,
            next_run_at: None,
            commit_sha: None,
            payload_json: None,
        },
    )?;
    crate::create_approval(
        conn,
        &Approval {
            id: approval_id.clone(),
            step_id,
            summary: "Outside edit of an approved document".into(),
            summary_hash: "drift-adopt".into(),
            state: "pending".into(),
            decided_by: None,
            decided_at: None,
            note: None,
            created_at: Some(now.to_string()),
        },
    )?;
    let stored = serde_json::to_string(&revision)?;
    let inserted = conn
        .execute(
            "INSERT INTO content_proposals
             SELECT a.id, r.content_adapter, ?2 FROM approvals a
             JOIN steps s ON s.id=a.step_id JOIN records r ON r.id=s.record_id
             WHERE a.id=?1 AND a.state='pending' AND s.name GLOB 'gate:*'
               AND r.id=?3 AND r.kind=?4
             ON CONFLICT(approval_id) DO NOTHING",
            params![approval_id, stored, revision.doc_id, revision.kind],
        )
        .map_err(sql_err)?;
    if inserted == 0 {
        return Err(StoreError::Conflict("content_gate_unavailable".into()));
    }
    conn.execute(
        "UPDATE content_drift SET choice='adopt' WHERE doc_id=?1 AND choice IS NULL",
        [doc_id],
    )
    .map_err(sql_err)?;
    Ok(())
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

pub(super) fn stage(
    conn: &Connection,
    approval_id: &str,
    adapter: &str,
    revision: &Revision,
) -> Result<(), StoreError> {
    revision.verify_digest(&revision.digest)?;
    if adapter.is_empty() {
        return Err(StoreError::Conflict("content_adapter_missing".into()));
    }
    let json = serde_json::to_string(revision)?;
    let inserted = conn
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

pub(super) fn read_approved(
    conn: &Connection,
    doc_id: &str,
    revision_id: &str,
) -> Result<Revision, StoreError> {
    load_revision(conn, READ_APPROVED, doc_id, revision_id)
}

pub(super) fn pointer_verifies(conn: &Connection, doc_id: &str) -> Result<bool, StoreError> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT current_revision, current_digest FROM records
             WHERE id=?1 AND current_revision IS NOT NULL",
            [doc_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(sql_err)?;
    let Some((revision_id, digest)) = row else {
        return Ok(true);
    };
    match load_revision(conn, READ_APPROVED, doc_id, &revision_id) {
        Ok(revision) => match revision.verify_digest(&digest) {
            Ok(()) => Ok(true),
            Err(StoreError::Conflict(_)) => Ok(false),
            Err(other) => Err(other),
        },
        Err(StoreError::NotFound(_) | StoreError::Conflict(_)) => Ok(false),
        Err(other) => Err(other),
    }
}

pub(super) fn read_pointer(
    conn: &Connection,
    doc_id: &str,
) -> Result<Option<CurrentContent>, StoreError> {
    conn.query_row(
        "SELECT current_revision,current_digest,content_adapter FROM records
         WHERE id=?1 AND current_revision IS NOT NULL",
        [doc_id],
        |row| {
            Ok(CurrentContent {
                current_revision: row.get(0)?,
                current_digest: row.get(1)?,
                content_adapter: row.get(2)?,
            })
        },
    )
    .optional()
    .map_err(sql_err)
}

pub(super) fn list_approved(conn: &Connection, doc_id: &str) -> Result<Vec<Revision>, StoreError> {
    let mut statement = conn
        .prepare(
            "SELECT revision_id,digest,revision_json FROM approved_revisions
             WHERE doc_id=?1 ORDER BY rowid",
        )
        .map_err(sql_err)?;
    let mut rows = statement.query([doc_id]).map_err(sql_err)?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(sql_err)? {
        let revision_id: String = row.get(0).map_err(sql_err)?;
        let digest: String = row.get(1).map_err(sql_err)?;
        let json: String = row.get(2).map_err(sql_err)?;
        out.push(decode_revision(&(digest, json), (doc_id, &revision_id))?);
    }
    Ok(out)
}

pub(super) fn drift_flag(conn: &Connection, doc_id: &str) -> Result<bool, StoreError> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM content_drift WHERE doc_id=?1",
            [doc_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(sql_err)?;
    Ok(found.is_some())
}

pub(super) fn published_digest(
    conn: &Connection,
    doc_id: &str,
    revision_id: &str,
) -> Result<Option<String>, StoreError> {
    conn.query_row(
        "SELECT digest FROM content_revisions WHERE doc_id=?1 AND revision_id=?2",
        params![doc_id, revision_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(sql_err)
}

/// The revision bound to a gate, read back from `content_proposals`.
pub(super) fn read_staged(
    conn: &Connection,
    approval_id: &str,
) -> Result<Option<Revision>, StoreError> {
    let json: Option<String> = conn
        .query_row(
            "SELECT revision_json FROM content_proposals WHERE approval_id=?1",
            [approval_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql_err)?;
    json.map(|text| serde_json::from_str(&text).map_err(StoreError::from))
        .transpose()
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
    if revision.kind == "memory" {
        crate::tags::refresh_memory(conn, &revision.doc_id)?;
    }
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
