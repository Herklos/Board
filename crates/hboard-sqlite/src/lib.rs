//! SQLite adapter: the only storage backend in v0.

use rusqlite::{params, Connection, OptionalExtension};
use std::sync::{Arc, Mutex};

use hboard_core::store::*;

/// Convert any backend error into a StoreError.
fn sql_err<E: std::fmt::Display>(e: E) -> StoreError {
    StoreError::Backend(e.to_string())
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS records (
  id TEXT PRIMARY KEY, project TEXT NOT NULL, kind TEXT NOT NULL,
  status TEXT NOT NULL, fields_json TEXT NOT NULL, links_json TEXT NOT NULL DEFAULT '[]',
  team TEXT, workflow TEXT, run_id TEXT, frozen_digest TEXT, hold_json TEXT,
  version INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS runs (
  id TEXT PRIMARY KEY, record_id TEXT NOT NULL, workflow TEXT NOT NULL,
  yaml_snapshot TEXT NOT NULL, yaml_hash TEXT NOT NULL, state TEXT NOT NULL,
  created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS steps (
  id TEXT PRIMARY KEY, run_id TEXT NOT NULL, record_id TEXT NOT NULL, flow_index INTEGER NOT NULL,
  role TEXT NOT NULL, team TEXT NOT NULL, state TEXT NOT NULL,
  attempt INTEGER NOT NULL DEFAULT 0, max_attempts INTEGER NOT NULL,
  lease_owner TEXT, lease_expires_at TEXT, last_activity_at TEXT,
  next_run_at TEXT, commit_sha TEXT, payload_json TEXT
);
CREATE TABLE IF NOT EXISTS verdicts (
  id TEXT PRIMARY KEY, step_id TEXT NOT NULL, record_id TEXT NOT NULL,
  decision TEXT NOT NULL, reason_code TEXT, failing_clause TEXT, note TEXT,
  commit_sha TEXT NOT NULL, digest TEXT NOT NULL, verifier_session TEXT NOT NULL, created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, at TEXT NOT NULL, project TEXT NOT NULL,
  record_id TEXT, step_id TEXT, session_id TEXT, kind TEXT NOT NULL,
  idempotency_key TEXT, result_json TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS events_idem ON events(idempotency_key) WHERE idempotency_key IS NOT NULL;
CREATE TABLE IF NOT EXISTS approvals (id TEXT PRIMARY KEY, step_id TEXT NOT NULL, summary TEXT NOT NULL,
  summary_hash TEXT NOT NULL, state TEXT NOT NULL, decided_by TEXT, decided_at TEXT, note TEXT);
CREATE TABLE IF NOT EXISTS agents (id TEXT PRIMARY KEY, role TEXT NOT NULL, machine TEXT NOT NULL,
  token_hash TEXT NOT NULL UNIQUE, last_seen_at TEXT);
CREATE TABLE IF NOT EXISTS sessions (id TEXT PRIMARY KEY, agent_id TEXT NOT NULL, role TEXT NOT NULL, team TEXT NOT NULL,
  harness TEXT NOT NULL, model TEXT NOT NULL, model_family TEXT NOT NULL, machine TEXT NOT NULL,
  joined_at TEXT NOT NULL, last_call_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS schedules (id TEXT PRIMARY KEY, workflow TEXT NOT NULL, cron TEXT NOT NULL,
  next_fire_at TEXT NOT NULL, catch_up TEXT NOT NULL DEFAULT 'skip');
CREATE TABLE IF NOT EXISTS holds (target TEXT PRIMARY KEY, reason TEXT NOT NULL, who TEXT NOT NULL, since TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS facts (id TEXT PRIMARY KEY, record_id TEXT NOT NULL, kind TEXT NOT NULL, author_session TEXT NOT NULL,
  text TEXT NOT NULL, supersedes TEXT, created_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS landing_leases (project TEXT NOT NULL, trunk TEXT NOT NULL, holder_session TEXT,
  lease_expires_at TEXT, PRIMARY KEY (project, trunk));
"#;

/// SQLite-backed store. All SQL lives here.
pub struct SqliteStore {
    conn: Arc<Mutex<Connection>>,
}

impl SqliteStore {
    /// Open (and create if needed) a SQLite database at `path`.
    pub fn open(path: &str) -> Result<Self, StoreError> {
        let conn = Connection::open(path).map_err(sql_err)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON;",
        )
        .map_err(sql_err)?;
        conn.execute_batch(SCHEMA).map_err(sql_err)?;
        Ok(SqliteStore {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// In-memory store for tests.
    pub fn in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory().map_err(sql_err)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;")
            .map_err(sql_err)?;
        conn.execute_batch(SCHEMA).map_err(sql_err)?;
        Ok(SqliteStore {
            conn: Arc::new(Mutex::new(conn)),
        })
    }
}

fn row_to_record(r: &rusqlite::Row) -> rusqlite::Result<Record> {
    Ok(Record {
        id: r.get(0)?,
        project: r.get(1)?,
        kind: r.get(2)?,
        status: r.get(3)?,
        fields_json: r.get(4)?,
        links_json: r.get(5)?,
        team: r.get(6)?,
        workflow: r.get(7)?,
        run_id: r.get(8)?,
        frozen_digest: r.get(9)?,
        hold_json: r.get(10)?,
        version: r.get(11)?,
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
    })
}

fn row_to_step(r: &rusqlite::Row) -> rusqlite::Result<Step> {
    Ok(Step {
        id: r.get(0)?,
        run_id: r.get(1)?,
        record_id: r.get(2)?,
        flow_index: r.get(3)?,
        role: r.get(4)?,
        team: r.get(5)?,
        state: r.get(6)?,
        attempt: r.get(7)?,
        max_attempts: r.get(8)?,
        lease_owner: r.get(9)?,
        lease_expires_at: r.get(10)?,
        last_activity_at: r.get(11)?,
        next_run_at: r.get(12)?,
        commit_sha: r.get(13)?,
        payload_json: r.get(14)?,
    })
}

impl SqliteStore {
    /// Lock the connection, turning a poisoned mutex into a StoreError.
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, StoreError> {
        self.conn
            .lock()
            .map_err(|_| StoreError::Conflict("mutex poisoned".into()))
    }
}

impl Store for SqliteStore {
    fn create_record(&self, rec: &Record) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO records (id, project, kind, status, fields_json, links_json, team, workflow, run_id, frozen_digest, hold_json, version, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![rec.id, rec.project, rec.kind, rec.status, rec.fields_json, rec.links_json, rec.team, rec.workflow, rec.run_id, rec.frozen_digest, rec.hold_json, rec.version, rec.created_at, rec.updated_at],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn get_record(&self, id: &str) -> Result<Record, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.query_row(
            "SELECT * FROM records WHERE id=?1",
            params![id],
            row_to_record,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound(format!("record {}", id)),
            _ => StoreError::Backend(e.to_string()),
        })
    }

    fn update_record(&self, rec: &Record) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "UPDATE records SET project=?2, kind=?3, status=?4, fields_json=?5, links_json=?6, team=?7, workflow=?8, run_id=?9, frozen_digest=?10, hold_json=?11, version=?12, created_at=?13, updated_at=?14 WHERE id=?1",
            params![rec.id, rec.project, rec.kind, rec.status, rec.fields_json, rec.links_json, rec.team, rec.workflow, rec.run_id, rec.frozen_digest, rec.hold_json, rec.version, rec.created_at, rec.updated_at],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn list_records(&self, f: &RecordFilter) -> Result<Vec<Record>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        let mut sql = String::from("SELECT * FROM records WHERE 1=1");
        let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = vec![];
        if let Some(k) = &f.kind {
            sql.push_str(" AND kind=?");
            args.push(Box::new(k.clone()));
        }
        if let Some(s) = &f.status {
            sql.push_str(" AND status=?");
            args.push(Box::new(s.clone()));
        }
        if let Some(t) = &f.team {
            sql.push_str(" AND team=?");
            args.push(Box::new(t.clone()));
        }
        sql.push_str(" ORDER BY created_at ASC");
        if let Some(l) = f.limit {
            sql.push_str(&format!(" LIMIT {}", l));
        }
        let refs: Vec<&dyn rusqlite::types::ToSql> = args.iter().map(|a| a.as_ref()).collect();
        let mut stmt = c.prepare(&sql).map_err(sql_err)?;
        let rows = stmt
            .query_map(refs.as_slice(), row_to_record)
            .map_err(sql_err)?;
        let mut out = vec![];
        for r in rows {
            out.push(r.map_err(sql_err)?);
        }
        Ok(out)
    }

    fn create_run(&self, run: &Run) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO runs (id, record_id, workflow, yaml_snapshot, yaml_hash, state, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![run.id, run.record_id, run.workflow, run.yaml_snapshot, run.yaml_hash, run.state, run.created_at],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn get_run(&self, id: &str) -> Result<Run, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.query_row("SELECT id, record_id, workflow, yaml_snapshot, yaml_hash, state, created_at FROM runs WHERE id=?1", params![id],
            |r| Ok(Run { id: r.get(0)?, record_id: r.get(1)?, workflow: r.get(2)?, yaml_snapshot: r.get(3)?, yaml_hash: r.get(4)?, state: r.get(5)?, created_at: r.get(6)? }))
            .map_err(|e| match e { rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound(format!("run {}", id)), _ => StoreError::Backend(e.to_string()) })
    }

    fn update_run_state(&self, id: &str, state: &str) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute("UPDATE runs SET state=?2 WHERE id=?1", params![id, state])
            .map_err(sql_err)?;
        Ok(())
    }

    fn create_step(&self, s: &Step) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO steps (id, run_id, record_id, flow_index, role, team, state, attempt, max_attempts, lease_owner, lease_expires_at, last_activity_at, next_run_at, commit_sha, payload_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
            params![s.id, s.run_id, s.record_id, s.flow_index, s.role, s.team, s.state, s.attempt, s.max_attempts, s.lease_owner, s.lease_expires_at, s.last_activity_at, s.next_run_at, s.commit_sha, s.payload_json],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn get_step(&self, id: &str) -> Result<Step, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.query_row("SELECT * FROM steps WHERE id=?1", params![id], row_to_step)
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => {
                    StoreError::NotFound(format!("step {}", id))
                }
                _ => StoreError::Backend(e.to_string()),
            })
    }

    fn update_step(&self, s: &Step) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "UPDATE steps SET run_id=?2, record_id=?3, flow_index=?4, role=?5, team=?6, state=?7, attempt=?8, max_attempts=?9, lease_owner=?10, lease_expires_at=?11, last_activity_at=?12, next_run_at=?13, commit_sha=?14, payload_json=?15 WHERE id=?1",
            params![s.id, s.run_id, s.record_id, s.flow_index, s.role, s.team, s.state, s.attempt, s.max_attempts, s.lease_owner, s.lease_expires_at, s.last_activity_at, s.next_run_at, s.commit_sha, s.payload_json],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn list_steps_by_state(&self, _project: &str, state: &str) -> Result<Vec<Step>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        let mut stmt = c
            .prepare("SELECT * FROM steps WHERE state=?1 ORDER BY rowid ASC")
            .map_err(sql_err)?;
        let rows = stmt
            .query_map(params![state], row_to_step)
            .map_err(sql_err)?;
        let mut out = vec![];
        for r in rows {
            out.push(r.map_err(sql_err)?);
        }
        Ok(out)
    }

    fn list_queued_steps(
        &self,
        _project: &str,
        role: &str,
        team: &str,
    ) -> Result<Vec<Step>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        let mut stmt = c.prepare(
            "SELECT * FROM steps WHERE state='queued' AND role=?1 AND team=?2 ORDER BY rowid ASC",
        ).map_err(sql_err)?;
        let rows = stmt
            .query_map(params![role, team], row_to_step)
            .map_err(sql_err)?;
        let mut out = vec![];
        for r in rows {
            out.push(r.map_err(sql_err)?);
        }
        Ok(out)
    }

    fn create_verdict(&self, v: &Verdict) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO verdicts (id, step_id, record_id, decision, reason_code, failing_clause, note, commit_sha, digest, verifier_session, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![v.id, v.step_id, v.record_id, v.decision, v.reason_code, v.failing_clause, v.note, v.commit_sha, v.digest, v.verifier_session, v.created_at],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn list_verdicts_for_record(&self, record_id: &str) -> Result<Vec<Verdict>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        let mut stmt = c.prepare("SELECT id, step_id, record_id, decision, reason_code, failing_clause, note, commit_sha, digest, verifier_session, created_at FROM verdicts WHERE record_id=?1 ORDER BY created_at ASC").map_err(sql_err)?;
        let rows = stmt
            .query_map(params![record_id], |r| {
                Ok(Verdict {
                    id: r.get(0)?,
                    step_id: r.get(1)?,
                    record_id: r.get(2)?,
                    decision: r.get(3)?,
                    reason_code: r.get(4)?,
                    failing_clause: r.get(5)?,
                    note: r.get(6)?,
                    commit_sha: r.get(7)?,
                    digest: r.get(8)?,
                    verifier_session: r.get(9)?,
                    created_at: r.get(10)?,
                })
            })
            .map_err(sql_err)?;
        let mut out = vec![];
        for r in rows {
            out.push(r.map_err(sql_err)?);
        }
        Ok(out)
    }

    fn find_verdict(
        &self,
        step_id: &str,
        commit: &str,
        decision: &str,
    ) -> Result<Option<Verdict>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.query_row(
            "SELECT id, step_id, record_id, decision, reason_code, failing_clause, note, commit_sha, digest, verifier_session, created_at FROM verdicts WHERE step_id=?1 AND commit_sha=?2 AND decision=?3",
            params![step_id, commit, decision],
            |r| Ok(Verdict {
                id: r.get(0)?, step_id: r.get(1)?, record_id: r.get(2)?, decision: r.get(3)?,
                reason_code: r.get(4)?, failing_clause: r.get(5)?, note: r.get(6)?,
                commit_sha: r.get(7)?, digest: r.get(8)?, verifier_session: r.get(9)?, created_at: r.get(10)?,
            }),
        ).optional().map_err(sql_err)
    }

    fn append_event(&self, ev: &Event) -> Result<i64, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO events (at, project, record_id, step_id, session_id, kind, idempotency_key, result_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![ev.at, ev.project, ev.record_id, ev.step_id, ev.session_id, ev.kind, ev.idempotency_key, ev.result_json],
        ).map_err(sql_err)?;
        Ok(c.last_insert_rowid())
    }

    fn get_event_by_key(&self, key: &str) -> Result<Option<Event>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.query_row(
            "SELECT seq, at, project, record_id, step_id, session_id, kind, idempotency_key, result_json FROM events WHERE idempotency_key=?1",
            params![key],
            |r| Ok(Event {
                seq: r.get(0)?, at: r.get(1)?, project: r.get(2)?,
                record_id: r.get(3)?, step_id: r.get(4)?, session_id: r.get(5)?,
                kind: r.get(6)?, idempotency_key: r.get(7)?, result_json: r.get(8)?,
            }),
        ).optional().map_err(sql_err)
    }

    fn list_events_since(&self, project: &str, since: i64) -> Result<Vec<Event>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        let mut stmt = c.prepare("SELECT seq, at, project, record_id, step_id, session_id, kind, idempotency_key, result_json FROM events WHERE project=?1 AND seq>?2 ORDER BY seq ASC").map_err(sql_err)?;
        let rows = stmt
            .query_map(params![project, since], |r| {
                Ok(Event {
                    seq: r.get(0)?,
                    at: r.get(1)?,
                    project: r.get(2)?,
                    record_id: r.get(3)?,
                    step_id: r.get(4)?,
                    session_id: r.get(5)?,
                    kind: r.get(6)?,
                    idempotency_key: r.get(7)?,
                    result_json: r.get(8)?,
                })
            })
            .map_err(sql_err)?;
        let mut out = vec![];
        for r in rows {
            out.push(r.map_err(sql_err)?);
        }
        Ok(out)
    }

    fn create_approval(&self, a: &Approval) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO approvals (id, step_id, summary, summary_hash, state, decided_by, decided_at, note) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![a.id, a.step_id, a.summary, a.summary_hash, a.state, a.decided_by, a.decided_at, a.note],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn get_approval(&self, id: &str) -> Result<Approval, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.query_row("SELECT id, step_id, summary, summary_hash, state, decided_by, decided_at, note FROM approvals WHERE id=?1", params![id],
            |r| Ok(Approval { id: r.get(0)?, step_id: r.get(1)?, summary: r.get(2)?, summary_hash: r.get(3)?, state: r.get(4)?, decided_by: r.get(5)?, decided_at: r.get(6)?, note: r.get(7)? }))
            .map_err(|e| match e { rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound(format!("approval {}", id)), _ => StoreError::Backend(e.to_string()) })
    }

    fn update_approval(&self, a: &Approval) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "UPDATE approvals SET step_id=?2, summary=?3, summary_hash=?4, state=?5, decided_by=?6, decided_at=?7, note=?8 WHERE id=?1",
            params![a.id, a.step_id, a.summary, a.summary_hash, a.state, a.decided_by, a.decided_at, a.note],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn list_pending_approvals(&self, _project: &str) -> Result<Vec<Approval>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        let mut stmt = c.prepare("SELECT id, step_id, summary, summary_hash, state, decided_by, decided_at, note FROM approvals WHERE state='pending' ORDER BY id ASC").map_err(sql_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Approval {
                    id: r.get(0)?,
                    step_id: r.get(1)?,
                    summary: r.get(2)?,
                    summary_hash: r.get(3)?,
                    state: r.get(4)?,
                    decided_by: r.get(5)?,
                    decided_at: r.get(6)?,
                    note: r.get(7)?,
                })
            })
            .map_err(sql_err)?;
        let mut out = vec![];
        for r in rows {
            out.push(r.map_err(sql_err)?);
        }
        Ok(out)
    }

    fn create_agent(&self, a: &Agent) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO agents (id, role, machine, token_hash, last_seen_at) VALUES (?1,?2,?3,?4,?5)",
            params![a.id, a.role, a.machine, a.token_hash, a.last_seen_at],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn get_agent_by_token_hash(&self, hash: &str) -> Result<Option<Agent>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.query_row(
            "SELECT id, role, machine, token_hash, last_seen_at FROM agents WHERE token_hash=?1",
            params![hash],
            |r| {
                Ok(Agent {
                    id: r.get(0)?,
                    role: r.get(1)?,
                    machine: r.get(2)?,
                    token_hash: r.get(3)?,
                    last_seen_at: r.get(4)?,
                })
            },
        )
        .optional()
        .map_err(sql_err)
    }

    fn delete_agent(&self, role: &str, machine: &str) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "DELETE FROM agents WHERE role=?1 AND machine=?2",
            params![role, machine],
        )
        .map_err(sql_err)?;
        Ok(())
    }

    fn update_agent_seen(&self, id: &str, at: &str) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "UPDATE agents SET last_seen_at=?2 WHERE id=?1",
            params![id, at],
        )
        .map_err(sql_err)?;
        Ok(())
    }

    fn create_session(&self, s: &Session) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO sessions (id, agent_id, role, team, harness, model, model_family, machine, joined_at, last_call_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![s.id, s.agent_id, s.role, s.team, s.harness, s.model, s.model_family, s.machine, s.joined_at, s.last_call_at],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn get_session(&self, id: &str) -> Result<Session, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.query_row("SELECT id, agent_id, role, team, harness, model, model_family, machine, joined_at, last_call_at FROM sessions WHERE id=?1", params![id],
            |r| Ok(Session { id: r.get(0)?, agent_id: r.get(1)?, role: r.get(2)?, team: r.get(3)?, harness: r.get(4)?, model: r.get(5)?, model_family: r.get(6)?, machine: r.get(7)?, joined_at: r.get(8)?, last_call_at: r.get(9)? }))
            .map_err(|e| match e { rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound(format!("session {}", id)), _ => StoreError::Backend(e.to_string()) })
    }

    fn update_session_activity(&self, id: &str, at: &str) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "UPDATE sessions SET last_call_at=?2 WHERE id=?1",
            params![id, at],
        )
        .map_err(sql_err)?;
        Ok(())
    }

    fn list_sessions(&self) -> Result<Vec<Session>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        let mut stmt = c.prepare("SELECT id, agent_id, role, team, harness, model, model_family, machine, joined_at, last_call_at FROM sessions ORDER BY joined_at ASC").map_err(sql_err)?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Session {
                    id: r.get(0)?,
                    agent_id: r.get(1)?,
                    role: r.get(2)?,
                    team: r.get(3)?,
                    harness: r.get(4)?,
                    model: r.get(5)?,
                    model_family: r.get(6)?,
                    machine: r.get(7)?,
                    joined_at: r.get(8)?,
                    last_call_at: r.get(9)?,
                })
            })
            .map_err(sql_err)?;
        let mut out = vec![];
        for r in rows {
            out.push(r.map_err(sql_err)?);
        }
        Ok(out)
    }

    fn create_schedule(&self, s: &Schedule) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO schedules (id, workflow, cron, next_fire_at, catch_up) VALUES (?1,?2,?3,?4,?5)",
            params![s.id, s.workflow, s.cron, s.next_fire_at, s.catch_up],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn list_due_schedules(&self, now: &str) -> Result<Vec<Schedule>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        let mut stmt = c.prepare("SELECT id, workflow, cron, next_fire_at, catch_up FROM schedules WHERE next_fire_at<=?1").map_err(sql_err)?;
        let rows = stmt
            .query_map(params![now], |r| {
                Ok(Schedule {
                    id: r.get(0)?,
                    workflow: r.get(1)?,
                    cron: r.get(2)?,
                    next_fire_at: r.get(3)?,
                    catch_up: r.get(4)?,
                })
            })
            .map_err(sql_err)?;
        let mut out = vec![];
        for r in rows {
            out.push(r.map_err(sql_err)?);
        }
        Ok(out)
    }

    fn update_schedule_fire(&self, id: &str, next: &str) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "UPDATE schedules SET next_fire_at=?2 WHERE id=?1",
            params![id, next],
        )
        .map_err(sql_err)?;
        Ok(())
    }

    fn set_hold(&self, h: &Hold) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO holds (target, reason, who, since) VALUES (?1,?2,?3,?4) ON CONFLICT(target) DO UPDATE SET reason=?2, who=?3, since=?4",
            params![h.target, h.reason, h.who, h.since],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn get_hold(&self, target: &str) -> Result<Option<Hold>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.query_row(
            "SELECT target, reason, who, since FROM holds WHERE target=?1",
            params![target],
            |r| {
                Ok(Hold {
                    target: r.get(0)?,
                    reason: r.get(1)?,
                    who: r.get(2)?,
                    since: r.get(3)?,
                })
            },
        )
        .optional()
        .map_err(sql_err)
    }

    fn remove_hold(&self, target: &str) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute("DELETE FROM holds WHERE target=?1", params![target])
            .map_err(sql_err)?;
        Ok(())
    }

    fn create_fact(&self, f: &Fact) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO facts (id, record_id, kind, author_session, text, supersedes, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![f.id, f.record_id, f.kind, f.author_session, f.text, f.supersedes, f.created_at],
        ).map_err(sql_err)?;
        Ok(())
    }

    fn list_facts_for_record(&self, record_id: &str) -> Result<Vec<Fact>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        let mut stmt = c.prepare("SELECT id, record_id, kind, author_session, text, supersedes, created_at FROM facts WHERE record_id=?1 ORDER BY created_at ASC").map_err(sql_err)?;
        let rows = stmt
            .query_map(params![record_id], |r| {
                Ok(Fact {
                    id: r.get(0)?,
                    record_id: r.get(1)?,
                    kind: r.get(2)?,
                    author_session: r.get(3)?,
                    text: r.get(4)?,
                    supersedes: r.get(5)?,
                    created_at: r.get(6)?,
                })
            })
            .map_err(sql_err)?;
        let mut out = vec![];
        for r in rows {
            out.push(r.map_err(sql_err)?);
        }
        Ok(out)
    }

    fn get_landing_lease(
        &self,
        project: &str,
        trunk: &str,
    ) -> Result<Option<LandingLease>, StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.query_row("SELECT project, trunk, holder_session, lease_expires_at FROM landing_leases WHERE project=?1 AND trunk=?2", params![project, trunk],
            |r| Ok(LandingLease { project: r.get(0)?, trunk: r.get(1)?, holder_session: r.get(2)?, lease_expires_at: r.get(3)? }))
            .optional().map_err(sql_err)
    }

    fn set_landing_lease(&self, l: &LandingLease) -> Result<(), StoreError> {
        let c = self.lock().map_err(sql_err)?;
        c.execute(
            "INSERT INTO landing_leases (project, trunk, holder_session, lease_expires_at) VALUES (?1,?2,?3,?4) ON CONFLICT(project, trunk) DO UPDATE SET holder_session=?3, lease_expires_at=?4",
            params![l.project, l.trunk, l.holder_session, l.lease_expires_at],
        ).map_err(sql_err)?;
        Ok(())
    }
}
