//! SQLite adapter: the only storage backend in v0.

pub mod content;
mod domain_usage;
mod domains;
mod tags;
mod telemetry;

use rusqlite::{params, Connection, OptionalExtension};
use std::sync::{Arc, Mutex};

use hboard_core::store::telemetry::{
    DomainUsageDay, PresenceEvent, SessionTelemetry, UsageDelta, UsageHour,
};
use hboard_core::store::{
    Agent, Approval, ContentDrift, DocumentPointer, Event, Fact, Hold, LandingLease, Question,
    Record, RecordFilter, ResourceLease, Run, Schedule, Session, SessionLoop, Step, Store,
    StoreError, StuckSession, Verdict,
};

/// Convert any backend error into a `StoreError`.
fn sql_err<E: std::fmt::Display>(e: E) -> StoreError {
    StoreError::Backend(e.to_string())
}

const SCHEMA: &str = r"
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
";

/// The v1 schema (the schema of commit ece3691), without `schema_migrations`.
const V1_SCHEMA: &str = SCHEMA;

const MIGRATIONS_TABLE: &str = "CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);";

/// Ordered migrations. Version 1 is the ece3691 baseline. Never edit an applied
/// migration; append new ones.
pub const MIGRATIONS: &[(i64, &str, &str)] = &[
    (1, "v1 baseline", V1_SCHEMA),
    (
        2,
        "steps.name",
        "ALTER TABLE steps ADD COLUMN name TEXT NOT NULL DEFAULT '';",
    ),
    (
        3,
        "agents.project",
        "ALTER TABLE agents ADD COLUMN project TEXT NOT NULL DEFAULT '';",
    ),
    (
        4,
        "resource_leases",
        "CREATE TABLE resource_leases (resource TEXT NOT NULL, step_id TEXT NOT NULL, acquired_at TEXT NOT NULL, expires_at TEXT NOT NULL, PRIMARY KEY (resource, step_id));",
    ),
    (
        5,
        "agents.created_revoked",
        "ALTER TABLE agents ADD COLUMN created_at TEXT; ALTER TABLE agents ADD COLUMN revoked_at TEXT;",
    ),
    (
        6,
        "approvals.created_at",
        "ALTER TABLE approvals ADD COLUMN created_at TEXT;",
    ),
    (
        7,
        "project read indexes",
        "CREATE INDEX records_project_created_id ON records(project, created_at, id);
         CREATE INDEX events_project_seq ON events(project, seq);
         CREATE INDEX steps_record_run_flow_id ON steps(record_id, run_id, flow_index, id);",
    ),
    (8, "approved content and publish outbox", content::MIGRATION),
    (9, "agents.memberships", "ALTER TABLE agents ADD COLUMN memberships TEXT;"),
    (10, "content drift", content::DRIFT_MIGRATION),
    // 11 is the next free number after content drift. Applied by version id.
    (
        11,
        "session_loops",
        "CREATE TABLE session_loops (
            session_id TEXT PRIMARY KEY,
            continues_without_progress INTEGER NOT NULL DEFAULT 0,
            idle_used_secs INTEGER NOT NULL DEFAULT 0,
            state TEXT NOT NULL DEFAULT 'working',
            reason TEXT NOT NULL DEFAULT '',
            progress_seq INTEGER NOT NULL DEFAULT 0
        );",
    ),
    // 12 is the next free number after session_loops. Questions do not reuse 10 or 11.
    (
        12,
        "questions",
        "CREATE TABLE questions (
            id TEXT PRIMARY KEY,
            project TEXT NOT NULL,
            record_id TEXT NOT NULL,
            step_id TEXT NOT NULL,
            asked_by_session TEXT NOT NULL,
            state TEXT NOT NULL,
            question TEXT NOT NULL,
            answer TEXT,
            answered_by TEXT,
            created_at TEXT NOT NULL,
            answered_at TEXT
         );
         CREATE INDEX questions_project_state_created ON questions(project, state, created_at, id);
         CREATE INDEX questions_step_created ON questions(step_id, created_at, id);
         CREATE INDEX questions_record ON questions(record_id);",
    ),
    (
        13,
        "question owner metadata",
        "ALTER TABLE questions ADD COLUMN asked_by_role TEXT;
         ALTER TABLE questions ADD COLUMN pass_up_note TEXT;
         UPDATE questions SET asked_by_role = (
            SELECT role FROM sessions WHERE sessions.id = questions.asked_by_session
         );",
    ),
    (14, "session presence", telemetry::PRESENCE_MIGRATION),
    (15, "session usage counters", telemetry::USAGE_MIGRATION),
    (16, "session host details", telemetry::HOST_MIGRATION),
    (17, "record domains", domains::MIGRATION),
    (18, "papercut quota index", "CREATE INDEX events_papercut_quota
        ON events(project, session_id, at) WHERE kind = 'report_papercut';"),
    (19, "token and session domains", domains::SCOPE_MIGRATION),
    (20, "daily domain usage", domain_usage::MIGRATION),
    (21, "session skill identity", "ALTER TABLE sessions ADD COLUMN skill_name TEXT; ALTER TABLE sessions ADD COLUMN skill_digest TEXT;"),
    (22, "record tags", tags::MIGRATION),
    (23, "rebuild record tags", tags::REBUILD_MIGRATION),
];

/// Highest schema version this binary knows.
pub const SCHEMA_VERSION: i64 = 23;

/// The v1 schema SQL, exposed for migration tests.
#[must_use]
pub fn debug_v1_schema() -> &'static str {
    V1_SCHEMA
}

/// Tables expected in a legacy (pre-migrations) database.
const LEGACY_TABLES: &[&str] = &[
    "records",
    "runs",
    "steps",
    "verdicts",
    "events",
    "approvals",
    "agents",
    "sessions",
    "schedules",
    "holds",
    "facts",
    "landing_leases",
];

/// SQLite-backed store. All SQL lives here.
pub struct SqliteStore {
    conn: Arc<Mutex<Connection>>,
    in_tx: std::sync::atomic::AtomicBool,
    /// W4-2: the pre-migration backup written when this `open()` migrated an
    /// existing database (None for fresh/in-memory databases or when the copy
    /// already existed and was skipped).
    pre_migration_backup: Option<std::path::PathBuf>,
}

impl std::fmt::Debug for SqliteStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteStore")
            .field("in_tx", &self.in_tx)
            .field("pre_migration_backup", &self.pre_migration_backup)
            .finish_non_exhaustive()
    }
}

fn applied_versions(conn: &Connection) -> Result<std::collections::HashSet<i64>, StoreError> {
    let mut out = std::collections::HashSet::new();
    if !table_exists(conn, "schema_migrations")? {
        return Ok(out);
    }
    let mut stmt = conn
        .prepare("SELECT version FROM schema_migrations")
        .map_err(sql_err)?;
    let rows = stmt.query_map([], |row| row.get(0)).map_err(sql_err)?;
    for row in rows {
        out.insert(row.map_err(sql_err)?);
    }
    Ok(out)
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool, StoreError> {
    let n: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?1",
            params![name],
            |r| r.get(0),
        )
        .map_err(sql_err)?;
    Ok(n == 1)
}

fn table_has_rows(conn: &Connection, name: &str) -> Result<bool, StoreError> {
    if !table_exists(conn, name)? {
        return Ok(false);
    }
    let n: i64 = conn
        .query_row(&format!("SELECT count(*) FROM {name}"), [], |r| r.get(0))
        .map_err(sql_err)?;
    Ok(n > 0)
}

fn database_is_empty(conn: &Connection) -> Result<bool, StoreError> {
    for t in LEGACY_TABLES {
        if table_has_rows(conn, t)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// W4-2: before any migration is applied to an existing, non-empty database,
/// write a CONSISTENT copy next to it with VACUUM INTO, named
/// `<db>.pre-v<source_version>.bak` (mode 0600). Skipped when the file already
/// exists, so at most one copy exists per source version. Returns the backup
/// path when one was written.
fn backup_database(
    conn: &Connection,
    path: &std::path::Path,
    source_version: i64,
) -> Result<Option<std::path::PathBuf>, StoreError> {
    use std::{fs, io::ErrorKind};

    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".pre-v{source_version}.bak"));
    let bak = std::path::PathBuf::from(name);
    match fs::symlink_metadata(&bak) {
        Ok(_) => return Ok(None),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(sql_err(e)),
    }

    let (staging, file) = create_backup_staging_file(&bak).map_err(sql_err)?;
    let result = (|| {
        let filename = staging
            .to_str()
            .ok_or_else(|| sql_err("backup path is not UTF-8"))?;
        conn.execute("VACUUM INTO ?1", [filename])
            .map_err(sql_err)?;
        file.sync_all().map_err(sql_err)?;
        // Publish the completed image atomically, without replacing an
        // existing backup if another process published it first.
        match fs::hard_link(&staging, &bak) {
            Ok(()) => Ok(Some(bak)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(None),
            Err(e) => Err(sql_err(e)),
        }
    })();
    drop(file);
    let cleanup = fs::remove_file(&staging).map_err(sql_err);
    result.and_then(|backup| cleanup.map(|()| backup))
}

fn create_backup_staging_file(
    backup: &std::path::Path,
) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // SQLite can write into an existing empty file. Its contents are
        // private from the first write, without changing the process umask.
        options.mode(0o600);
    }
    loop {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let mut name = backup.as_os_str().to_os_string();
        name.push(format!(".tmp-{}-{id}", std::process::id()));
        let path = std::path::PathBuf::from(name);
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

/// Apply migrations. A database with the v1 tables but no `schema_migrations` is
/// legacy: verify the expected tables, record version 1, continue. A database
/// newer than the binary is refused. Returns the W4-2 pre-migration backup
/// path when one was written.
fn migrate(
    conn: &Connection,
    path: Option<&std::path::Path>,
) -> Result<Option<std::path::PathBuf>, StoreError> {
    run_migrations(conn, path, MIGRATIONS, SCHEMA_VERSION)
}

fn run_migrations(
    conn: &Connection,
    path: Option<&std::path::Path>,
    migrations: &[(i64, &str, &str)],
    max_known: i64,
) -> Result<Option<std::path::PathBuf>, StoreError> {
    let has_migrations = table_exists(conn, "schema_migrations")?;
    let has_records = table_exists(conn, "records")?;
    if !has_migrations && has_records {
        // Legacy database: verify every expected table exists, then record v1.
        for t in LEGACY_TABLES {
            if !table_exists(conn, t)? {
                return Err(StoreError::Backend(format!(
                    "legacy database is missing table {t}; refusing to open"
                )));
            }
        }
        conn.execute_batch("BEGIN IMMEDIATE;").map_err(sql_err)?;
        conn.execute_batch(MIGRATIONS_TABLE).map_err(sql_err)?;
        conn.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (1, 'v1 baseline', '')",
            [],
        )
        .map_err(sql_err)?;
        conn.execute_batch("COMMIT;").map_err(sql_err)?;
    }
    let applied = applied_versions(conn)?;
    let max_applied = applied.iter().copied().max().unwrap_or(0);
    if max_applied > max_known {
        return Err(StoreError::Backend(format!(
            "database_newer_than_binary: schema version {max_applied} > binary {max_known}"
        )));
    }
    // Apply every version that is not already recorded, including a number
    // below max(version). A database stamped at 11 still receives 10
    // when that migration lands.
    let pending = migrations
        .iter()
        .any(|(version, _, _)| !applied.contains(version));
    // W4-2: one consistent copy before the first migration runs, named after
    // the SOURCE version; skipped when it already exists.
    let backup = if let Some(p) = path {
        if pending && !database_is_empty(conn)? {
            backup_database(conn, p, max_applied)?
        } else {
            None
        }
    } else {
        None
    };
    for (version, name, sql) in migrations {
        if applied.contains(version) {
            continue;
        }
        conn.execute_batch("BEGIN IMMEDIATE;").map_err(sql_err)?;
        let r = conn.execute_batch(sql).map_err(sql_err).and_then(|()| {
            if *version == 23 {
                tags::rebuild(conn)?;
            }
            conn.execute_batch(MIGRATIONS_TABLE).map_err(sql_err)?;
            conn.execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, '')",
                params![version, name],
            )
            .map_err(sql_err)?;
            Ok(())
        });
        match r {
            Ok(()) => conn.execute_batch("COMMIT;").map_err(sql_err)?,
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK;");
                return Err(e);
            }
        }
    }
    Ok(backup)
}

/// Open record ids for one project and domain, without migrating or creating the file.
///
/// # Errors
/// Returns a backend error when the file exists but cannot be read.
pub fn read_open_domain_records(
    path: &std::path::Path,
    project: &str,
    domain: &str,
) -> Result<Vec<String>, StoreError> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(sql_err)?;
    let sql = "SELECT r.id FROM records r
        INNER JOIN record_domains d ON d.project = r.project AND d.record_id = r.id
        WHERE r.project = ?1 AND d.domain = ?2
        AND r.status NOT IN ('done','failed','withdrawn','approved','rejected','released','landed','superseded')
        ORDER BY r.id";
    // A database that was never migrated has no tables, so it holds no records. Any other
    // failure to prepare the query is an error: answering "no open records" would let a
    // removal proceed while records may exist.
    let mut stmt = match conn.prepare(sql) {
        Ok(stmt) => stmt,
        Err(error) if error.to_string().contains("no such table") => return Ok(Vec::new()),
        Err(error) => return Err(sql_err(error)),
    };
    let rows = stmt
        .query_map(params![project, domain], |row| row.get::<_, String>(0))
        .map_err(sql_err)?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(row.map_err(sql_err)?);
    }
    Ok(ids)
}

impl SqliteStore {
    /// Open (and create if needed) a SQLite database at `path`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Backend`] when the file cannot be opened or the
    /// schema migration fails.
    pub fn open(path: &str) -> Result<Self, StoreError> {
        let conn = Connection::open(path).map_err(sql_err)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON;",
        )
        .map_err(sql_err)?;
        let pre_migration_backup = migrate(&conn, Some(std::path::Path::new(path)))?;
        // H7: the db file holds the role tokens (C8), so it must not be
        // group/world-readable; tighten it (and the WAL sidecars) to 0600.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for suffix in ["", "-wal", "-shm"] {
                let p = format!("{path}{suffix}");
                if let Ok(md) = std::fs::metadata(&p) {
                    if md.permissions().mode() & 0o777 != 0o600 {
                        let _ =
                            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
                    }
                }
            }
        }
        Ok(SqliteStore {
            conn: Arc::new(Mutex::new(conn)),
            in_tx: std::sync::atomic::AtomicBool::new(false),
            pre_migration_backup,
        })
    }

    /// W4-2: the pre-migration backup written by this `open()`, if any.
    pub fn pre_migration_backup(&self) -> Option<&std::path::Path> {
        self.pre_migration_backup.as_deref()
    }

    /// H3: checkpoint the WAL and truncate it (used on graceful shutdown).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Backend`] when the lock is poisoned or the
    /// checkpoint fails.
    pub fn checkpoint_truncate(&self) -> Result<(), StoreError> {
        let conn = self
            .conn
            .lock()
            .map_err(|_err| StoreError::Backend("lock poisoned".into()))?;
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(sql_err)?;
        Ok(())
    }

    /// Current schema version of the open database.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Conflict`] when the lock is poisoned and
    /// [`StoreError::Backend`] when the query fails.
    pub fn debug_schema_version(&self) -> Result<i64, StoreError> {
        let c = self.lock()?;
        c.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |r| r.get(0),
        )
        .map_err(sql_err)
    }

    /// Observe SQL statements executed by this store in integration tests.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Conflict`] when the connection lock is poisoned.
    #[cfg(feature = "testing")]
    pub fn trace_statements(&self, trace: Option<fn(&str)>) -> Result<(), StoreError> {
        self.lock()?.trace(trace);
        Ok(())
    }

    /// In-memory store for tests.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Backend`] when the in-memory database cannot be
    /// created or migrated.
    pub fn in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory().map_err(sql_err)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;")
            .map_err(sql_err)?;
        migrate(&conn, None)?;
        Ok(SqliteStore {
            conn: Arc::new(Mutex::new(conn)),
            in_tx: std::sync::atomic::AtomicBool::new(false),
            pre_migration_backup: None,
        })
    }
}

fn row_to_record(r: &rusqlite::Row) -> rusqlite::Result<Record> {
    let index = r.as_ref().column_index("domains_json")?;
    let encoded: String = r.get(index)?;
    let domains = serde_json::from_str(&encoded).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })?;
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
        domains,
    })
}

fn row_to_step(r: &rusqlite::Row) -> rusqlite::Result<Step> {
    Ok(Step {
        id: r.get(0)?,
        run_id: r.get(1)?,
        record_id: r.get(2)?,
        flow_index: r.get(3)?,
        name: r.get(15)?,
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
    /// Lock the connection, turning a poisoned mutex into a `StoreError`.
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, StoreError> {
        self.conn
            .lock()
            .map_err(|_err| StoreError::Conflict("mutex poisoned".into()))
    }

    /// H1: PRAGMA `integrity_check` (`fast_check` on big databases is not needed
    /// here; test databases are small). Inherent, not on the Store trait, so
    /// other adapters are not forced to expose raw SQL.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Conflict`] when the lock is poisoned and
    /// [`StoreError::Backend`] when the pragma fails.
    pub fn integrity_check(&self) -> Result<String, StoreError> {
        let guard = self.lock()?;
        guard
            .query_row("PRAGMA integrity_check;", [], |r| r.get::<_, String>(0))
            .map_err(sql_err)
    }

    /// H10: the current schema version (max applied migration), 0 if none.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Conflict`] when the lock is poisoned and
    /// [`StoreError::Backend`] when the query fails.
    pub fn schema_version(&self) -> Result<i64, StoreError> {
        let guard = self.lock()?;
        guard
            .query_row(
                "SELECT COALESCE(MAX(version),0) FROM schema_migrations",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map_err(sql_err)
    }

    /// H6: consistent backup via VACUUM INTO — safe while the daemon is
    /// writing (the source connection is only read). Refuses to overwrite an
    /// existing file. Returns (sha256 of the backup, schema version).
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Conflict`] when `out` already exists and
    /// [`StoreError::Backend`] when the copy or the hash fails.
    pub fn backup(&self, out: &std::path::Path) -> Result<(String, i64), StoreError> {
        use sha2::Digest as _;
        if out.exists() {
            return Err(StoreError::Conflict(format!(
                "backup target {} already exists (refusing to overwrite)",
                out.display()
            )));
        }
        let out_str = out.to_str().ok_or_else(|| {
            StoreError::Backend(format!("non-UTF-8 backup path {}", out.display()))
        })?;
        if out_str.contains('\'') {
            return Err(StoreError::Backend(
                "backup path must not contain a single quote".into(),
            ));
        }
        let guard = self.lock()?;
        let sql = format!("VACUUM INTO '{}'", out_str.replace('\'', "''"));
        guard.execute_batch(&sql).map_err(sql_err)?;
        drop(guard);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| StoreError::Backend(e.to_string()))?;
        }
        let bytes = std::fs::read(out).map_err(|e| StoreError::Backend(e.to_string()))?;
        let mut h = sha2::Sha256::new();
        h.update(&bytes);
        let digest = hex::encode(h.finalize());
        let schema = self.schema_version()?;
        Ok((digest, schema))
    }
}

/// Snapshot an existing SQLite store without opening it through migrations.
///
/// # Errors
/// Returns an error if the source cannot be read or the snapshot cannot be published.
pub fn snapshot(
    source: &std::path::Path,
    out: &std::path::Path,
) -> Result<(String, i64), StoreError> {
    use sha2::Digest as _;
    let conn = Connection::open_with_flags(source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(sql_err)?;
    let (staging, file) = create_backup_staging_file(out).map_err(sql_err)?;
    let result = (|| {
        let name = staging
            .to_str()
            .ok_or_else(|| sql_err("non-UTF-8 backup path"))?;
        conn.execute("VACUUM INTO ?1", [name]).map_err(sql_err)?;
        file.sync_all().map_err(sql_err)?;
        let copy =
            Connection::open_with_flags(&staging, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(sql_err)?;
        let schema = if table_exists(&copy, "schema_migrations")? {
            copy.query_row(
                "SELECT COALESCE(MAX(version),0) FROM schema_migrations",
                [],
                |row| row.get(0),
            )
            .map_err(sql_err)?
        } else {
            0
        };
        let sha = hex::encode(sha2::Sha256::digest(
            std::fs::read(&staging).map_err(sql_err)?,
        ));
        std::fs::hard_link(&staging, out).map_err(|error| {
            sql_err(format!(
                "{}: E-CLI-004: {error} -> choose another backup path",
                out.display()
            ))
        })?;
        Ok((sha, schema))
    })();
    drop(file);
    let cleanup = std::fs::remove_file(staging).map_err(sql_err);
    result.and_then(|snapshot| cleanup.map(|()| snapshot))
}

/// H6: restore `backup` over `db_path`. Refuses when the daemon holds the
/// `<db>.lock` file (unless `force`), refuses a backup whose schema is newer
/// than this binary, runs PRAGMA `integrity_check` on the backup first, moves
/// the current database to `<db>.before-restore-<UTC>` and copies the backup
/// in with mode 0600.
///
/// # Errors
///
/// Returns an error when the backup is missing, the daemon holds the lock,
/// the schema is newer than this binary, or the integrity check fails.
pub fn restore(
    db_path: &std::path::Path,
    backup: &std::path::Path,
    force: bool,
) -> Result<(), String> {
    if !backup.exists() {
        return Err(format!("backup {} does not exist", backup.display()));
    }
    let lock_path = format!("{}.lock", db_path.display());
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("open {lock_path}: {e}"))?;
    if lock.try_lock().is_err() && !force {
        let pid = std::fs::read_to_string(&lock_path).unwrap_or_default();
        let pid = pid.trim();
        let pid = if pid.is_empty() { "unknown" } else { pid };
        return Err(format!(
            "a daemon holds {lock_path} (pid {pid}); stop it first or pass --force"
        ));
    }
    // Integrity-check the backup on its own connection.
    let bconn = Connection::open(backup).map_err(|e| format!("open backup: {e}"))?;
    let ic: String = bconn
        .query_row("PRAGMA integrity_check;", [], |r| r.get(0))
        .map_err(|e| format!("integrity_check on backup: {e}"))?;
    if ic != "ok" {
        return Err(format!("backup fails integrity_check: {ic}"));
    }
    let bver: i64 = bconn
        .query_row(
            "SELECT COALESCE(MAX(version),0) FROM schema_migrations",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if bver > SCHEMA_VERSION {
        return Err(format!(
            "backup schema version {bver} is newer than this binary ({SCHEMA_VERSION})"
        ));
    }
    drop(bconn);
    if db_path.exists() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let aside =
            std::path::PathBuf::from(format!("{}.before-restore-{}", db_path.display(), ts));
        std::fs::rename(db_path, &aside).map_err(|e| format!("move current db aside: {e}"))?;
    }
    std::fs::copy(backup, db_path).map_err(|e| format!("copy backup in: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(db_path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
    }
    // Also move aside any stale -wal/-shm so the restored db is used cleanly.
    for ext in ["-wal", "-shm"] {
        let side = std::path::PathBuf::from(format!("{}{}", db_path.display(), ext));
        if side.exists() {
            let _ = std::fs::remove_file(side);
        }
    }
    let _ = lock; // released on drop
    Ok(())
}

/// Point-in-time facts read from a database file without migrating it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbInspection {
    /// Highest applied `schema_migrations` version.
    pub schema_version: i64,
    /// `PRAGMA integrity_check` result. `ok` is a clean file.
    pub integrity: String,
    /// `MAX(events.seq)`, or 0 when the table is empty.
    pub last_event_id: i64,
    /// Row counts for the exported tables.
    pub counts: std::collections::BTreeMap<String, i64>,
}

const INSPECT_TABLES: &[&str] = &[
    "records",
    "runs",
    "steps",
    "verdicts",
    "approvals",
    "facts",
    "sessions",
    "events",
];

/// Open `path` read-only and collect integrity, schema, and row counts.
///
/// # Errors
///
/// Returns an error when the file cannot be opened or a count query fails.
pub fn inspect_database(path: &std::path::Path) -> Result<DbInspection, String> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    let integrity: String = conn
        .query_row("PRAGMA integrity_check;", [], |row| row.get(0))
        .map_err(|e| format!("integrity_check: {e}"))?;
    let schema_version: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(version),0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let last_event_id: i64 = conn
        .query_row("SELECT COALESCE(MAX(seq),0) FROM events", [], |row| {
            row.get(0)
        })
        .unwrap_or(0);
    let mut counts = std::collections::BTreeMap::new();
    let domains = (schema_version >= 17).then_some("record_domains");
    for table in INSPECT_TABLES.iter().copied().chain(domains) {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        let count: i64 = conn
            .query_row(&sql, [], |row| row.get(0))
            .map_err(|e| format!("count {table}: {e}"))?;
        counts.insert(table.to_string(), count);
    }
    Ok(DbInspection {
        schema_version,
        integrity,
        last_event_id,
        counts,
    })
}

fn read_document_pointer(
    conn: &Connection,
    doc_id: &str,
) -> Result<Option<DocumentPointer>, StoreError> {
    content::read_pointer(conn, doc_id).map(|found| {
        found.map(|current| DocumentPointer {
            revision_id: current.current_revision,
            digest: current.current_digest,
            adapter: current.content_adapter,
        })
    })
}

impl Store for SqliteStore {
    fn domain_inbox(
        &self,
        project: &str,
        domain: &str,
    ) -> Result<hboard_core::store::DomainInbox, StoreError> {
        let conn = self.lock()?;
        domains::domain_inbox(&conn, project, domain)
    }

    fn domain_questions(&self, project: &str, domain: &str) -> Result<Vec<Question>, StoreError> {
        let conn = self.lock()?;
        domains::domain_questions(&conn, project, domain)
    }

    fn domain_stuck_sessions(
        &self,
        project: &str,
        domain: &str,
        active_after: &str,
    ) -> Result<Vec<StuckSession>, StoreError> {
        let conn = self.lock()?;
        list_stuck_sessions(&conn, project, active_after, Some(domain))
    }

    fn domain_counts(
        &self,
        project: &str,
        active_after: &str,
        now: &str,
    ) -> Result<std::collections::BTreeMap<String, hboard_core::store::DomainCounts>, StoreError>
    {
        let conn = self.lock()?;
        domains::domain_counts(&conn, project, active_after, now)
    }

    fn schema_version(&self) -> Result<i64, StoreError> {
        SqliteStore::schema_version(self)
    }

    fn stage_content_proposal(
        &self,
        approval_id: &str,
        adapter: &str,
        revision: &hboard_core::store::content::Revision,
    ) -> Result<(), StoreError> {
        let conn = self.lock()?;
        content::stage(&conn, approval_id, adapter, revision)
    }

    fn staged_proposal(
        &self,
        approval_id: &str,
    ) -> Result<Option<hboard_core::store::content::Revision>, StoreError> {
        let conn = self.lock()?;
        content::read_staged(&conn, approval_id)
    }

    fn read_approved_revision(
        &self,
        doc_id: &str,
        revision_id: &str,
    ) -> Result<hboard_core::store::content::Revision, StoreError> {
        let conn = self.lock()?;
        content::read_approved(&conn, doc_id, revision_id)
    }

    fn content_pointer_verifies(&self, doc_id: &str) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        content::pointer_verifies(&conn, doc_id)
    }

    fn document_pointer(&self, doc_id: &str) -> Result<Option<DocumentPointer>, StoreError> {
        let conn = self.lock()?;
        read_document_pointer(&conn, doc_id)
    }

    fn list_mirrored_revisions(
        &self,
        doc_id: &str,
    ) -> Result<Vec<hboard_core::store::content::Revision>, StoreError> {
        let conn = self.lock()?;
        content::list_approved(&conn, doc_id)
    }

    fn published_digest(
        &self,
        doc_id: &str,
        revision_id: &str,
    ) -> Result<Option<String>, StoreError> {
        let conn = self.lock()?;
        content::published_digest(&conn, doc_id, revision_id)
    }

    fn create_record(&self, rec: &Record) -> Result<(), StoreError> {
        let mut c = self.lock()?;
        let tx = c.transaction().map_err(sql_err)?;
        create_record(&tx, rec)?;
        tx.commit().map_err(sql_err)
    }

    fn get_record(&self, id: &str) -> Result<Record, StoreError> {
        let c = self.lock()?;
        get_record(&c, id)
    }

    fn update_record(&self, rec: &Record) -> Result<(), StoreError> {
        let mut c = self.lock()?;
        let tx = c.transaction().map_err(sql_err)?;
        update_record(&tx, rec)?;
        tx.commit().map_err(sql_err)
    }

    fn list_records(&self, f: &RecordFilter) -> Result<Vec<Record>, StoreError> {
        let c = self.lock()?;
        list_records(&c, f)
    }

    fn list_records_page(
        &self,
        project: &str,
        after: Option<(&str, &str)>,
        limit: Option<i64>,
    ) -> Result<Vec<Record>, StoreError> {
        let c = self.lock()?;
        list_records_page(&c, project, after, limit)
    }

    fn list_domain_records(
        &self,
        project: &str,
        domain: &str,
        after: Option<(&str, &str)>,
        limit: Option<i64>,
    ) -> Result<Vec<Record>, StoreError> {
        let conn = self.lock()?;
        let (created_at, id) = after.map_or((None, None), |(created_at, id)| {
            (Some(created_at), Some(id))
        });
        let sql = record_rows(
            "SELECT r.* FROM record_domains d
             JOIN records r ON r.project=d.project AND r.id=d.record_id
             WHERE d.project=?1 AND d.domain=?2 AND (?3 IS NULL OR (r.created_at, r.id) > (?3, ?4))
             ORDER BY r.created_at, r.id LIMIT ?5",
            "ORDER BY page.created_at, page.id",
        );
        let mut statement = conn.prepare(&sql).map_err(sql_err)?;
        let rows = statement
            .query_map(
                params![project, domain, created_at, id, limit.unwrap_or(-1)],
                row_to_record,
            )
            .map_err(sql_err)?;
        rows.map(|row| row.map_err(sql_err)).collect()
    }

    fn list_filtered_records(
        &self,
        project: &str,
        domain: Option<&str>,
        tag: Option<&str>,
        after: Option<(&str, &str)>,
        limit: Option<i64>,
    ) -> Result<Vec<Record>, StoreError> {
        let conn = self.lock()?;
        tags::list_filtered(&conn, project, domain, tag, after, limit)
    }

    fn list_tag_counts(
        &self,
        project: &str,
        domain: Option<&str>,
    ) -> Result<Vec<(String, i64)>, StoreError> {
        let conn = self.lock()?;
        tags::counts(&conn, project, domain)
    }

    fn list_records_by_ids(&self, ids: &[String]) -> Result<Vec<Record>, StoreError> {
        let c = self.lock()?;
        list_records_by_ids(&c, ids)
    }

    fn create_run(&self, run: &Run) -> Result<(), StoreError> {
        let c = self.lock()?;
        create_run(&c, run)
    }

    fn get_run(&self, id: &str) -> Result<Run, StoreError> {
        let c = self.lock()?;
        get_run(&c, id)
    }

    fn update_run_state(&self, id: &str, state: &str) -> Result<(), StoreError> {
        let c = self.lock()?;
        update_run_state(&c, id, state)
    }

    fn create_step(&self, s: &Step) -> Result<(), StoreError> {
        let c = self.lock()?;
        create_step(&c, s)
    }

    fn get_step(&self, id: &str) -> Result<Step, StoreError> {
        let c = self.lock()?;
        get_step(&c, id)
    }

    fn update_step(&self, s: &Step) -> Result<(), StoreError> {
        let c = self.lock()?;
        update_step(&c, s)
    }

    fn list_steps_by_state(&self, project: &str, state: &str) -> Result<Vec<Step>, StoreError> {
        let c = self.lock()?;
        list_steps_by_state(&c, project, state)
    }

    fn list_resource_waiters(&self, project: &str) -> Result<Vec<Step>, StoreError> {
        let c = self.lock()?;
        list_resource_waiters(&c, project)
    }

    fn list_steps_for_record(&self, record_id: &str) -> Result<Vec<Step>, StoreError> {
        let c = self.lock()?;
        list_steps_for_record(&c, record_id)
    }

    fn list_steps_by_ids(&self, ids: &[String]) -> Result<Vec<Step>, StoreError> {
        let c = self.lock()?;
        list_steps_by_ids(&c, ids)
    }

    fn list_queued_steps(
        &self,
        project: &str,
        role: &str,
        team: &str,
    ) -> Result<Vec<Step>, StoreError> {
        let c = self.lock()?;
        list_queued_steps(&c, project, role, team)
    }

    fn create_verdict(&self, v: &Verdict) -> Result<(), StoreError> {
        let c = self.lock()?;
        create_verdict(&c, v)
    }

    fn list_verdicts_for_record(&self, record_id: &str) -> Result<Vec<Verdict>, StoreError> {
        let c = self.lock()?;
        list_verdicts_for_record(&c, record_id)
    }

    fn find_verdict(
        &self,
        step_id: &str,
        commit: &str,
        decision: &str,
    ) -> Result<Option<Verdict>, StoreError> {
        let c = self.lock()?;
        find_verdict(&c, step_id, commit, decision)
    }

    fn append_event(&self, ev: &Event) -> Result<i64, StoreError> {
        let c = self.lock()?;
        append_event(&c, ev)
    }

    fn get_event_by_key(&self, key: &str) -> Result<Option<Event>, StoreError> {
        let c = self.lock()?;
        get_event_by_key(&c, key)
    }

    fn latest_freeze(&self, project: &str, record_id: &str) -> Result<Option<String>, StoreError> {
        let conn = self.lock()?;
        latest_freeze(&conn, project, record_id)
    }

    fn count_papercuts_since(
        &self,
        project: &str,
        session_id: &str,
        since: &str,
    ) -> Result<usize, StoreError> {
        let c = self.lock()?;
        count_papercuts_since(&c, project, session_id, since)
    }

    fn list_events_page(
        &self,
        project: &str,
        since: i64,
        limit: Option<i64>,
    ) -> Result<Vec<Event>, StoreError> {
        let c = self.lock()?;
        list_events_page(&c, project, since, limit)
    }

    fn create_approval(&self, a: &Approval) -> Result<(), StoreError> {
        let c = self.lock()?;
        create_approval(&c, a)
    }

    fn get_approval(&self, id: &str) -> Result<Approval, StoreError> {
        let c = self.lock()?;
        get_approval(&c, id)
    }

    fn update_approval(&self, a: &Approval) -> Result<(), StoreError> {
        let c = self.lock()?;
        update_approval(&c, a)
    }

    fn list_pending_approvals(&self, project: &str) -> Result<Vec<Approval>, StoreError> {
        let c = self.lock()?;
        list_pending_approvals(&c, project)
    }

    fn list_all_approvals(&self) -> Result<Vec<Approval>, StoreError> {
        let c = self.lock()?;
        list_all_approvals(&c)
    }

    fn list_all_verdicts(&self) -> Result<Vec<Verdict>, StoreError> {
        let c = self.lock()?;
        list_all_verdicts(&c)
    }

    fn list_runs(&self) -> Result<Vec<Run>, StoreError> {
        let c = self.lock()?;
        list_runs(&c)
    }

    fn agent_domains(&self, agent_id: &str) -> Result<Vec<String>, StoreError> {
        let c = self.lock()?;
        domains::agent_domains(&c, agent_id)
    }

    fn set_agent_domains(&self, agent_id: &str, scope: &[String]) -> Result<(), StoreError> {
        let mut connection = self.lock()?;
        let tx = connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        domains::set_agent_domains(&tx, agent_id, scope)?;
        tx.commit().map_err(sql_err)
    }

    fn session_domains(&self, session_id: &str) -> Result<Vec<String>, StoreError> {
        let c = self.lock()?;
        domains::session_domains(&c, session_id)
    }

    fn set_session_domains(
        &self,
        project: &str,
        session_id: &str,
        scope: &[String],
    ) -> Result<(), StoreError> {
        let c = self.lock()?;
        domains::set_session_domains(&c, project, session_id, scope)
    }

    fn create_agent(&self, a: &Agent) -> Result<(), StoreError> {
        let c = self.lock()?;
        create_agent(&c, a)
    }

    fn get_agent_by_token_hash(&self, hash: &str) -> Result<Option<Agent>, StoreError> {
        let c = self.lock()?;
        get_agent_by_token_hash(&c, hash)
    }

    fn delete_agent(&self, role: &str, machine: &str) -> Result<(), StoreError> {
        let c = self.lock()?;
        delete_agent(&c, role, machine)
    }

    fn list_agents(&self) -> Result<Vec<Agent>, StoreError> {
        let c = self.lock()?;
        list_agents(&c)
    }

    fn revoke_agent_hash(&self, hash: &str, at: &str) -> Result<bool, StoreError> {
        let c = self.lock()?;
        let n = c
            .execute(
                "UPDATE agents SET revoked_at=?2 WHERE token_hash=?1 AND revoked_at IS NULL",
                params![hash, at],
            )
            .map_err(sql_err)?;
        Ok(n > 0)
    }

    fn revoke_agent(&self, role: &str, machine: &str, at: &str) -> Result<bool, StoreError> {
        let c = self.lock()?;
        revoke_agent(&c, role, machine, at)
    }

    fn list_agents_with_revoked(&self) -> Result<Vec<Agent>, StoreError> {
        let c = self.lock()?;
        list_agents_with_revoked(&c)
    }

    fn list_resource_leases(&self, resource: &str) -> Result<Vec<ResourceLease>, StoreError> {
        let c = self.lock()?;
        list_resource_leases(&c, resource)
    }

    fn create_resource_lease(&self, l: &ResourceLease) -> Result<(), StoreError> {
        let c = self.lock()?;
        create_resource_lease(&c, l)
    }

    fn set_resource_lease_expiry(&self, step_id: &str, expires_at: &str) -> Result<(), StoreError> {
        let c = self.lock()?;
        set_resource_lease_expiry(&c, step_id, expires_at)
    }

    fn delete_resource_leases_for_step(&self, step_id: &str) -> Result<(), StoreError> {
        let c = self.lock()?;
        delete_resource_leases_for_step(&c, step_id)
    }

    fn delete_expired_resource_leases(&self, now: &str) -> Result<u64, StoreError> {
        let c = self.lock()?;
        delete_expired_resource_leases(&c, now)
    }

    fn update_agent_seen(&self, id: &str, at: &str) -> Result<(), StoreError> {
        let c = self.lock()?;
        update_agent_seen(&c, id, at)
    }

    fn create_session(&self, s: &Session) -> Result<(), StoreError> {
        let c = self.lock()?;
        create_session(&c, s)
    }

    fn get_session(&self, id: &str) -> Result<Session, StoreError> {
        let c = self.lock()?;
        get_session(&c, id)
    }

    fn update_session_activity(&self, id: &str, at: &str) -> Result<(), StoreError> {
        let c = self.lock()?;
        update_session_activity(&c, id, at)
    }

    fn list_sessions(&self) -> Result<Vec<Session>, StoreError> {
        let c = self.lock()?;
        list_sessions(&c)
    }

    fn record_presence(&self, event: &PresenceEvent) -> Result<(), StoreError> {
        let c = self.lock()?;
        telemetry::record_presence(&c, event)
    }

    fn list_presence_states(&self) -> Result<Vec<(String, String)>, StoreError> {
        let c = self.lock()?;
        telemetry::list_presence_states(&c)
    }

    fn list_presence(&self) -> Result<Vec<PresenceEvent>, StoreError> {
        let c = self.lock()?;
        telemetry::list_presence(&c)
    }

    fn prune_telemetry(
        &self,
        presence_before: i64,
        usage_before_hour: &str,
    ) -> Result<(), StoreError> {
        let c = self.lock()?;
        telemetry::prune_telemetry(&c, presence_before, usage_before_hour)
    }

    fn add_usage(&self, deltas: &[UsageDelta]) -> Result<(), StoreError> {
        let c = self.lock()?;
        telemetry::add_usage(&c, deltas)
    }

    fn list_usage_hours(&self, since_hour: &str) -> Result<Vec<UsageHour>, StoreError> {
        let c = self.lock()?;
        telemetry::list_usage_hours(&c, since_hour)
    }

    fn list_session_telemetry(&self) -> Result<Vec<SessionTelemetry>, StoreError> {
        let c = self.lock()?;
        telemetry::list_session_telemetry(&c)
    }

    fn set_session_tokens(
        &self,
        session_id: &str,
        input: Option<i64>,
        output: Option<i64>,
    ) -> Result<(), StoreError> {
        let c = self.lock()?;
        telemetry::set_session_tokens(&c, session_id, input, output, None)
    }

    fn set_session_tokens_at(
        &self,
        session_id: &str,
        input: Option<i64>,
        output: Option<i64>,
        at: &str,
    ) -> Result<(), StoreError> {
        let c = self.lock()?;
        telemetry::set_session_tokens(&c, session_id, input, output, Some(at))
    }

    fn list_domain_usage_days(
        &self,
        project: &str,
        domain: &str,
        default_domain: &str,
        since: &str,
    ) -> Result<Vec<DomainUsageDay>, StoreError> {
        let c = self.lock()?;
        domain_usage::read(&c, project, domain, default_domain, since)
    }

    fn set_session_host(
        &self,
        session_id: &str,
        os: Option<&str>,
        arch: Option<&str>,
        harness_version: Option<&str>,
    ) -> Result<(), StoreError> {
        let c = self.lock()?;
        telemetry::set_session_host(&c, session_id, os, arch, harness_version)
    }

    fn create_schedule(&self, s: &Schedule) -> Result<(), StoreError> {
        let c = self.lock()?;
        create_schedule(&c, s)
    }

    fn list_due_schedules(&self, now: &str) -> Result<Vec<Schedule>, StoreError> {
        let c = self.lock()?;
        list_due_schedules(&c, now)
    }

    fn update_schedule_fire(&self, id: &str, next: &str) -> Result<(), StoreError> {
        let c = self.lock()?;
        update_schedule_fire(&c, id, next)
    }

    fn set_hold(&self, h: &Hold) -> Result<(), StoreError> {
        let c = self.lock()?;
        set_hold(&c, h)
    }

    fn get_hold(&self, target: &str) -> Result<Option<Hold>, StoreError> {
        let c = self.lock()?;
        get_hold(&c, target)
    }

    fn remove_hold(&self, target: &str) -> Result<(), StoreError> {
        let c = self.lock()?;
        remove_hold(&c, target)
    }

    fn list_holds(&self) -> Result<Vec<Hold>, StoreError> {
        let c = self.lock()?;
        list_holds(&c)
    }

    fn create_fact(&self, f: &Fact) -> Result<(), StoreError> {
        let c = self.lock()?;
        create_fact(&c, f)
    }

    fn list_facts_for_record(&self, record_id: &str) -> Result<Vec<Fact>, StoreError> {
        let c = self.lock()?;
        list_facts_for_record(&c, record_id)
    }

    fn list_questions(&self, project: &str) -> Result<Vec<Question>, StoreError> {
        let c = self.lock()?;
        list_questions(&c, project)
    }

    fn list_questions_for_record(
        &self,
        project: &str,
        record_id: &str,
    ) -> Result<Vec<Question>, StoreError> {
        let c = self.lock()?;
        list_questions_for_record(&c, project, record_id)
    }

    fn list_questions_for_step(&self, step_id: &str) -> Result<Vec<Question>, StoreError> {
        let c = self.lock()?;
        list_questions_for_step(&c, step_id)
    }

    fn list_questions_by_state(
        &self,
        project: &str,
        state: &str,
    ) -> Result<Vec<Question>, StoreError> {
        let c = self.lock()?;
        list_questions_by_state(&c, project, state)
    }

    fn get_question(&self, id: &str) -> Result<Question, StoreError> {
        let c = self.lock()?;
        get_question(&c, id)
    }

    fn create_question(&self, q: &Question) -> Result<(), StoreError> {
        let c = self.lock()?;
        create_question(&c, q)
    }

    fn update_question(&self, q: &Question) -> Result<(), StoreError> {
        let c = self.lock()?;
        update_question(&c, q)
    }

    fn get_landing_lease(
        &self,
        project: &str,
        trunk: &str,
    ) -> Result<Option<LandingLease>, StoreError> {
        let c = self.lock()?;
        get_landing_lease(&c, project, trunk)
    }

    fn set_landing_lease(&self, l: &LandingLease) -> Result<(), StoreError> {
        let c = self.lock()?;
        set_landing_lease(&c, l)
    }

    fn list_stuck_sessions(
        &self,
        project: &str,
        active_after: &str,
    ) -> Result<Vec<StuckSession>, StoreError> {
        let c = self.lock()?;
        list_stuck_sessions(&c, project, active_after, None)
    }

    fn get_session_loop(&self, session_id: &str) -> Result<Option<SessionLoop>, StoreError> {
        let c = self.lock()?;
        get_session_loop(&c, session_id)
    }

    fn upsert_session_loop(&self, row: &SessionLoop) -> Result<(), StoreError> {
        let c = self.lock()?;
        upsert_session_loop(&c, row)
    }

    fn add_session_idle(&self, session_id: &str, seconds: i64) -> Result<(), StoreError> {
        let c = self.lock()?;
        add_session_idle(&c, session_id, seconds)
    }

    fn session_submit_count(&self, session_id: &str) -> Result<i64, StoreError> {
        let c = self.lock()?;
        session_submit_count(&c, session_id)
    }

    fn session_progress_seq(&self, session_id: &str) -> Result<i64, StoreError> {
        let c = self.lock()?;
        session_progress_seq(&c, session_id)
    }

    fn transact(
        &self,
        f: &mut dyn FnMut(&dyn Store) -> Result<serde_json::Value, serde_json::Value>,
    ) -> Result<serde_json::Value, StoreError> {
        // Serialize on the connection lock first: concurrent top-level
        // transactions must queue here, not be rejected. The in_tx flag only
        // trips on genuine same-thread reentrancy while the lock is held.
        let guard = self.lock()?;
        if self.in_tx.swap(true, std::sync::atomic::Ordering::SeqCst) {
            self.in_tx.store(false, std::sync::atomic::Ordering::SeqCst);
            return Err(StoreError::Conflict("nested_transaction".into()));
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let conn: &Connection = &guard;
            conn.execute_batch("BEGIN IMMEDIATE;").map_err(sql_err)?;
            let tx = TxView(conn);
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&tx)));
            match r {
                Ok(Ok(v)) => {
                    conn.execute_batch("COMMIT;").map_err(sql_err)?;
                    Ok(v)
                }
                Ok(Err(e)) => {
                    let _ = conn.execute_batch("ROLLBACK;");
                    Err(StoreError::Closure(e.to_string()))
                }
                Err(p) => {
                    let _ = conn.execute_batch("ROLLBACK;");
                    std::panic::resume_unwind(p)
                }
            }
        }));
        self.in_tx.store(false, std::sync::atomic::Ordering::SeqCst);
        result.unwrap_or_else(|p| std::panic::resume_unwind(p))
    }

    fn document_drifted(&self, doc_id: &str) -> Result<bool, StoreError> {
        self.drift_flag(doc_id)
    }

    fn list_open_drift(&self) -> Result<Vec<ContentDrift>, StoreError> {
        self.open_drift()
    }

    fn choose_drift(&self, doc_id: &str, choice: &str, now: i64) -> Result<(), StoreError> {
        self.choose_open_drift(doc_id, choice, now)
    }

    fn reconcile_document(&self, doc_id: &str, now: i64) -> Result<(), StoreError> {
        self.reconcile_self(doc_id, now)
    }
}

pub(crate) fn create_record(c: &Connection, rec: &Record) -> Result<(), StoreError> {
    c.execute(
            "INSERT INTO records (id, project, kind, status, fields_json, links_json, team, workflow, run_id, frozen_digest, hold_json, version, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![rec.id, rec.project, rec.kind, rec.status, rec.fields_json, rec.links_json, rec.team, rec.workflow, rec.run_id, rec.frozen_digest, rec.hold_json, rec.version, rec.created_at, rec.updated_at],
        ).map_err(sql_err)?;
    if !rec.domains.is_empty() {
        domains::replace_memberships(c, &rec.project, &rec.id, &rec.domains)?;
    }
    tags::refresh(c, rec)
}

// Materialize the requested record page before joining and aggregating its memberships.
fn record_rows(selection: &str, order: &str) -> String {
    format!(
        "WITH page AS MATERIALIZED ({selection})
         SELECT page.*, json_group_array(d.domain ORDER BY d.domain)
             FILTER (WHERE d.domain IS NOT NULL) AS domains_json
         FROM page LEFT JOIN record_domains d ON d.project = page.project AND d.record_id = page.id
         GROUP BY page.id {order}"
    )
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "every rusqlite error except a missing row is a backend failure"
)]
pub(crate) fn get_record(c: &Connection, id: &str) -> Result<Record, StoreError> {
    c.query_row(
        &record_rows("SELECT * FROM records WHERE id=?1", ""),
        params![id],
        row_to_record,
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound(format!("record {id}")),
        other => StoreError::Backend(other.to_string()),
    })
}

pub(crate) fn update_record(c: &Connection, rec: &Record) -> Result<(), StoreError> {
    let changed = c.execute(
            "UPDATE records SET project=?2, kind=?3, status=?4, fields_json=?5, links_json=?6, team=?7, workflow=?8, run_id=?9, frozen_digest=?10, hold_json=?11, version=?12, created_at=?13, updated_at=?14 WHERE id=?1",
            params![rec.id, rec.project, rec.kind, rec.status, rec.fields_json, rec.links_json, rec.team, rec.workflow, rec.run_id, rec.frozen_digest, rec.hold_json, rec.version, rec.created_at, rec.updated_at],
        ).map_err(sql_err)?;
    if changed != 0 {
        tags::refresh(c, rec)?;
    }
    Ok(())
}

pub(crate) fn list_records(c: &Connection, f: &RecordFilter) -> Result<Vec<Record>, StoreError> {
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
        sql.push_str(" LIMIT ");
        sql.push_str(&l.to_string());
    }
    let refs: Vec<&dyn rusqlite::types::ToSql> =
        args.iter().map(std::convert::AsRef::as_ref).collect();
    let mut stmt = c
        .prepare(&record_rows(&sql, "ORDER BY page.created_at ASC"))
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(refs.as_slice(), row_to_record)
        .map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

fn list_records_page(
    c: &Connection,
    project: &str,
    after: Option<(&str, &str)>,
    limit: Option<i64>,
) -> Result<Vec<Record>, StoreError> {
    let limit = limit.unwrap_or(-1);
    let (sql, args) = match &after {
        Some((created_at, id)) => (
            "SELECT * FROM records WHERE project=?1 AND (created_at, id) > (?2, ?3)
             ORDER BY created_at, id LIMIT ?4",
            params![project, *created_at, *id, limit],
        ),
        None => (
            "SELECT * FROM records WHERE project=?1 ORDER BY created_at, id LIMIT ?2",
            params![project, limit],
        ),
    };
    let mut stmt = c
        .prepare(&record_rows(sql, "ORDER BY page.created_at, page.id"))
        .map_err(sql_err)?;
    let rows = stmt.query_map(args, row_to_record).map_err(sql_err)?;
    rows.map(|row| row.map_err(sql_err)).collect()
}

/// W8-1: one query for many record ids (the needs-you inbox used to run one
/// `get_record` per pending approval or hold). Missing ids are absent from
/// the result, like `get_record` returning `NotFound`.
pub(crate) fn list_records_by_ids(
    c: &Connection,
    ids: &[String],
) -> Result<Vec<Record>, StoreError> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let sql = format!(
        "SELECT * FROM records WHERE id IN ({placeholders}) ORDER BY created_at ASC, id ASC"
    );
    let mut stmt = c
        .prepare(&record_rows(
            &sql,
            "ORDER BY page.created_at ASC, page.id ASC",
        ))
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(ids.iter()), row_to_record)
        .map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

pub(crate) fn create_run(c: &Connection, run: &Run) -> Result<(), StoreError> {
    c.execute(
            "INSERT INTO runs (id, record_id, workflow, yaml_snapshot, yaml_hash, state, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![run.id, run.record_id, run.workflow, run.yaml_snapshot, run.yaml_hash, run.state, run.created_at],
        ).map_err(sql_err)?;
    Ok(())
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "every rusqlite error except a missing row is a backend failure"
)]
pub(crate) fn get_run(c: &Connection, id: &str) -> Result<Run, StoreError> {
    c.query_row("SELECT id, record_id, workflow, yaml_snapshot, yaml_hash, state, created_at FROM runs WHERE id=?1", params![id],
            |r| Ok(Run { id: r.get(0)?, record_id: r.get(1)?, workflow: r.get(2)?, yaml_snapshot: r.get(3)?, yaml_hash: r.get(4)?, state: r.get(5)?, created_at: r.get(6)? }))
            .map_err(|e| match e { rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound(format!("run {id}")), other => StoreError::Backend(other.to_string()) })
}

pub(crate) fn update_run_state(c: &Connection, id: &str, state: &str) -> Result<(), StoreError> {
    c.execute("UPDATE runs SET state=?2 WHERE id=?1", params![id, state])
        .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn create_step(c: &Connection, s: &Step) -> Result<(), StoreError> {
    c.execute(
            "INSERT INTO steps (id, run_id, record_id, flow_index, name, role, team, state, attempt, max_attempts, lease_owner, lease_expires_at, last_activity_at, next_run_at, commit_sha, payload_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![s.id, s.run_id, s.record_id, s.flow_index, s.name, s.role, s.team, s.state, s.attempt, s.max_attempts, s.lease_owner, s.lease_expires_at, s.last_activity_at, s.next_run_at, s.commit_sha, s.payload_json],
        ).map_err(sql_err)?;
    Ok(())
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "every rusqlite error except a missing row is a backend failure"
)]
pub(crate) fn get_step(c: &Connection, id: &str) -> Result<Step, StoreError> {
    c.query_row("SELECT * FROM steps WHERE id=?1", params![id], row_to_step)
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound(format!("step {id}")),
            other => StoreError::Backend(other.to_string()),
        })
}

pub(crate) fn update_step(c: &Connection, s: &Step) -> Result<(), StoreError> {
    c.execute(
            "UPDATE steps SET run_id=?2, record_id=?3, flow_index=?4, name=?5, role=?6, team=?7, state=?8, attempt=?9, max_attempts=?10, lease_owner=?11, lease_expires_at=?12, last_activity_at=?13, next_run_at=?14, commit_sha=?15, payload_json=?16 WHERE id=?1",
            params![s.id, s.run_id, s.record_id, s.flow_index, s.name, s.role, s.team, s.state, s.attempt, s.max_attempts, s.lease_owner, s.lease_expires_at, s.last_activity_at, s.next_run_at, s.commit_sha, s.payload_json],
        ).map_err(sql_err)?;
    Ok(())
}

pub(crate) fn list_resource_waiters(
    c: &Connection,
    _project: &str,
) -> Result<Vec<Step>, StoreError> {
    let mut stmt = c
        .prepare("SELECT * FROM steps WHERE state IN ('queued', 'verifying') ORDER BY rowid ASC")
        .map_err(sql_err)?;
    let rows = stmt.query_map(params![], row_to_step).map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

pub(crate) fn list_steps_by_state(
    c: &Connection,
    _project: &str,
    state: &str,
) -> Result<Vec<Step>, StoreError> {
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

/// W8-1: one query for many step ids (the needs-you inbox used to run one
/// `get_step` per pending approval). Missing ids are absent from the result.
pub(crate) fn list_steps_by_ids(c: &Connection, ids: &[String]) -> Result<Vec<Step>, StoreError> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let sql = format!("SELECT * FROM steps WHERE id IN ({placeholders}) ORDER BY rowid ASC");
    let mut stmt = c.prepare(&sql).map_err(sql_err)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(ids.iter()), row_to_step)
        .map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

/// G4: steps of one record in run, flow, id order (stable, unique tie break).
pub(crate) fn list_steps_for_record(
    c: &Connection,
    record_id: &str,
) -> Result<Vec<Step>, StoreError> {
    let mut stmt = c
        .prepare(
            "SELECT * FROM steps WHERE record_id=?1 ORDER BY run_id ASC, flow_index ASC, id ASC",
        )
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(params![record_id], row_to_step)
        .map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

pub(crate) fn list_queued_steps(
    c: &Connection,
    _project: &str,
    role: &str,
    team: &str,
) -> Result<Vec<Step>, StoreError> {
    let mut stmt = c
        .prepare(
            "SELECT * FROM steps WHERE state='queued' AND role=?1 AND team=?2 ORDER BY rowid ASC",
        )
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(params![role, team], row_to_step)
        .map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

pub(crate) fn create_verdict(c: &Connection, v: &Verdict) -> Result<(), StoreError> {
    c.execute(
            "INSERT INTO verdicts (id, step_id, record_id, decision, reason_code, failing_clause, note, commit_sha, digest, verifier_session, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![v.id, v.step_id, v.record_id, v.decision, v.reason_code, v.failing_clause, v.note, v.commit_sha, v.digest, v.verifier_session, v.created_at],
        ).map_err(sql_err)?;
    Ok(())
}

pub(crate) fn list_verdicts_for_record(
    c: &Connection,
    record_id: &str,
) -> Result<Vec<Verdict>, StoreError> {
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

pub(crate) fn find_verdict(
    c: &Connection,
    step_id: &str,
    commit: &str,
    decision: &str,
) -> Result<Option<Verdict>, StoreError> {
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

pub(crate) fn append_event(c: &Connection, ev: &Event) -> Result<i64, StoreError> {
    c.execute(
            "INSERT INTO events (at, project, record_id, step_id, session_id, kind, idempotency_key, result_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![ev.at, ev.project, ev.record_id, ev.step_id, ev.session_id, ev.kind, ev.idempotency_key, ev.result_json],
        ).map_err(sql_err)?;
    Ok(c.last_insert_rowid())
}

pub(crate) fn get_event_by_key(c: &Connection, key: &str) -> Result<Option<Event>, StoreError> {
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

fn latest_freeze(
    conn: &Connection,
    project: &str,
    record_id: &str,
) -> Result<Option<String>, StoreError> {
    let payload: Option<Option<String>> = conn
        .query_row(
            "SELECT CASE WHEN kind='freeze' THEN result_json END FROM events
         WHERE project=?1 AND record_id=?2 AND kind IN ('freeze','reopen')
         ORDER BY seq DESC LIMIT 1",
            params![project, record_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(sql_err)?;
    Ok(payload.flatten())
}

fn count_papercuts_since(
    c: &Connection,
    project: &str,
    session_id: &str,
    since: &str,
) -> Result<usize, StoreError> {
    c.query_row(
        "SELECT count(*) FROM events WHERE project = ?1 AND session_id = ?2 AND at >= ?3 AND kind = 'report_papercut'",
        params![project, session_id, since],
        |row| row.get(0),
    ).map_err(sql_err)
}

fn list_events_page(
    c: &Connection,
    project: &str,
    since: i64,
    limit: Option<i64>,
) -> Result<Vec<Event>, StoreError> {
    let mut stmt = c.prepare(
        "SELECT seq, at, project, record_id, step_id, session_id, kind, idempotency_key, result_json
         FROM events WHERE project=?1 AND seq>?2 ORDER BY seq LIMIT ?3",
    ).map_err(sql_err)?;
    let rows = stmt
        .query_map(params![project, since, limit.unwrap_or(-1)], |r| {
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

pub(crate) const APPROVAL_COLS: &str =
    "id, step_id, summary, summary_hash, state, decided_by, decided_at, note, created_at";

fn row_to_approval(r: &rusqlite::Row) -> rusqlite::Result<Approval> {
    Ok(Approval {
        id: r.get(0)?,
        step_id: r.get(1)?,
        summary: r.get(2)?,
        summary_hash: r.get(3)?,
        state: r.get(4)?,
        decided_by: r.get(5)?,
        decided_at: r.get(6)?,
        note: r.get(7)?,
        created_at: r.get(8)?,
    })
}

pub(crate) fn create_approval(c: &Connection, a: &Approval) -> Result<(), StoreError> {
    c.execute(
            "INSERT INTO approvals (id, step_id, summary, summary_hash, state, decided_by, decided_at, note, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![a.id, a.step_id, a.summary, a.summary_hash, a.state, a.decided_by, a.decided_at, a.note, a.created_at],
        ).map_err(sql_err)?;
    Ok(())
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "every rusqlite error except a missing row is a backend failure"
)]
pub(crate) fn get_approval(c: &Connection, id: &str) -> Result<Approval, StoreError> {
    c.query_row(
        &format!("SELECT {APPROVAL_COLS} FROM approvals WHERE id=?1"),
        params![id],
        row_to_approval,
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound(format!("approval {id}")),
        other => StoreError::Backend(other.to_string()),
    })
}

pub(crate) fn update_approval(c: &Connection, a: &Approval) -> Result<(), StoreError> {
    c.execute(
            "UPDATE approvals SET step_id=?2, summary=?3, summary_hash=?4, state=?5, decided_by=?6, decided_at=?7, note=?8, created_at=?9 WHERE id=?1",
            params![a.id, a.step_id, a.summary, a.summary_hash, a.state, a.decided_by, a.decided_at, a.note, a.created_at],
        ).map_err(sql_err)?;
    Ok(())
}

pub(crate) fn list_pending_approvals(
    c: &Connection,
    _project: &str,
) -> Result<Vec<Approval>, StoreError> {
    let mut stmt = c
        .prepare(&format!(
            "SELECT {APPROVAL_COLS} FROM approvals WHERE state='pending' ORDER BY id ASC"
        ))
        .map_err(sql_err)?;
    let rows = stmt.query_map([], row_to_approval).map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

const AGENT_COLS: &str =
    "id, role, machine, token_hash, last_seen_at, project, created_at, revoked_at, memberships";

fn row_to_agent(r: &rusqlite::Row) -> rusqlite::Result<Agent> {
    Ok(Agent {
        id: r.get(0)?,
        role: r.get(1)?,
        machine: r.get(2)?,
        token_hash: r.get(3)?,
        last_seen_at: r.get(4)?,
        project: r.get(5)?,
        created_at: r.get(6)?,
        revoked_at: r.get(7)?,
        memberships: r
            .get::<_, Option<String>>(8)?
            .map(|json| {
                serde_json::from_str(&json).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        8,
                        rusqlite::types::Type::Text,
                        Box::new(e),
                    )
                })
            })
            .transpose()?,
    })
}

pub(crate) fn create_agent(c: &Connection, a: &Agent) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO agents (id, role, machine, token_hash, last_seen_at, project, created_at, memberships) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![a.id, a.role, a.machine, a.token_hash, a.last_seen_at, a.project, a.created_at, a.memberships.as_ref().map(serde_json::to_string).transpose()?],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn get_agent_by_token_hash(
    c: &Connection,
    hash: &str,
) -> Result<Option<Agent>, StoreError> {
    c.query_row(
        &format!("SELECT {AGENT_COLS} FROM agents WHERE token_hash=?1 AND revoked_at IS NULL"),
        params![hash],
        row_to_agent,
    )
    .optional()
    .map_err(sql_err)
}

/// Count canon snapshots and their JSON bytes without opening a writable database.
///
/// # Errors
///
/// Returns an error when the database or the event table cannot be read.
pub fn inspect_canon_snapshots(
    path: &std::path::Path,
    project: &str,
) -> Result<(i64, i64), StoreError> {
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(sql_err)?;
    c.query_row(
        "SELECT COUNT(snapshot), COALESCE(SUM(length(CAST(snapshot AS BLOB))), 0)
         FROM (SELECT CASE WHEN json_valid(result_json)
                      THEN json_extract(result_json, '$.canon') END AS snapshot
               FROM events WHERE project = ?1 AND kind = 'freeze')",
        params![project],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .map_err(sql_err)
}

/// Read active identities for doctor without migrating the database.
///
/// # Errors
/// Returns an error if the database cannot be opened or read.
pub fn inspect_identity_agents(path: &std::path::Path) -> Result<Vec<Agent>, StoreError> {
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(sql_err)?;
    let has_memberships: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('agents') WHERE name='memberships')",
            [],
            |row| row.get(0),
        )
        .map_err(sql_err)?;
    if !has_memberships {
        return Ok(Vec::new());
    }
    list_agents_where(&c, "revoked_at IS NULL AND memberships IS NOT NULL")
}

pub(crate) fn list_agents(c: &Connection) -> Result<Vec<Agent>, StoreError> {
    // Active rows only (S3): revoked tokens are invisible to auth and to B8 list.
    list_agents_where(c, "revoked_at IS NULL")
}

pub(crate) fn list_agents_with_revoked(c: &Connection) -> Result<Vec<Agent>, StoreError> {
    list_agents_where(c, "1=1")
}

fn list_agents_where(c: &Connection, cond: &str) -> Result<Vec<Agent>, StoreError> {
    let mut stmt = c
        .prepare(&format!(
            "SELECT {AGENT_COLS} FROM agents WHERE {cond} ORDER BY id ASC"
        ))
        .map_err(sql_err)?;
    let rows = stmt.query_map([], row_to_agent).map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

/// S3: soft revoke — the row stays (the owner list shows created/revoked),
/// but auth (`get_agent_by_token_hash`) and `list_agents` no longer see it.
pub(crate) fn revoke_agent(
    c: &Connection,
    role: &str,
    machine: &str,
    at: &str,
) -> Result<bool, StoreError> {
    let n = c
        .execute(
            "UPDATE agents SET revoked_at=?3 WHERE role=?1 AND machine=?2 AND revoked_at IS NULL AND memberships IS NULL",
            params![role, machine, at],
        )
        .map_err(sql_err)?;
    Ok(n > 0)
}

fn row_to_resource_lease(r: &rusqlite::Row) -> rusqlite::Result<ResourceLease> {
    Ok(ResourceLease {
        resource: r.get(0)?,
        step_id: r.get(1)?,
        acquired_at: r.get(2)?,
        expires_at: r.get(3)?,
    })
}

pub(crate) fn list_resource_leases(
    c: &Connection,
    resource: &str,
) -> Result<Vec<ResourceLease>, StoreError> {
    let mut stmt = c
        .prepare("SELECT resource, step_id, acquired_at, expires_at FROM resource_leases WHERE resource=?1 ORDER BY acquired_at ASC")
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(params![resource], row_to_resource_lease)
        .map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

pub(crate) fn create_resource_lease(c: &Connection, l: &ResourceLease) -> Result<(), StoreError> {
    c.execute(
        "INSERT OR REPLACE INTO resource_leases (resource, step_id, acquired_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
        params![l.resource, l.step_id, l.acquired_at, l.expires_at],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn set_resource_lease_expiry(
    c: &Connection,
    step_id: &str,
    expires_at: &str,
) -> Result<(), StoreError> {
    c.execute(
        "UPDATE resource_leases SET expires_at=?2 WHERE step_id=?1",
        params![step_id, expires_at],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn delete_resource_leases_for_step(
    c: &Connection,
    step_id: &str,
) -> Result<(), StoreError> {
    c.execute(
        "DELETE FROM resource_leases WHERE step_id=?1",
        params![step_id],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn delete_expired_resource_leases(c: &Connection, now: &str) -> Result<u64, StoreError> {
    let n = c
        .execute(
            "DELETE FROM resource_leases WHERE expires_at <= ?1",
            params![now],
        )
        .map_err(sql_err)?;
    Ok(u64::try_from(n).unwrap_or(u64::MAX))
}

pub(crate) fn delete_agent(c: &Connection, role: &str, machine: &str) -> Result<(), StoreError> {
    c.execute(
        "DELETE FROM agents WHERE role=?1 AND machine=?2 AND memberships IS NULL",
        params![role, machine],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn update_agent_seen(c: &Connection, id: &str, at: &str) -> Result<(), StoreError> {
    c.execute(
        "UPDATE agents SET last_seen_at=?2 WHERE id=?1",
        params![id, at],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn create_session(c: &Connection, s: &Session) -> Result<(), StoreError> {
    c.execute(
            "INSERT INTO sessions (id, agent_id, role, team, harness, model, model_family, machine, joined_at, last_call_at, skill_name, skill_digest) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![s.id, s.agent_id, s.role, s.team, s.harness, s.model, s.model_family, s.machine, s.joined_at, s.last_call_at, s.skill.as_ref().map(|skill| &skill.name), s.skill.as_ref().map(|skill| &skill.digest)],
        ).map_err(sql_err)?;
    Ok(())
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "every rusqlite error except a missing row is a backend failure"
)]
pub(crate) fn get_session(c: &Connection, id: &str) -> Result<Session, StoreError> {
    c.query_row("SELECT id, agent_id, role, team, harness, model, model_family, machine, joined_at, last_call_at, skill_name, skill_digest FROM sessions WHERE id=?1", params![id],
            |r| Ok(Session { id: r.get(0)?, agent_id: r.get(1)?, role: r.get(2)?, team: r.get(3)?, harness: r.get(4)?, model: r.get(5)?, model_family: r.get(6)?, machine: r.get(7)?, joined_at: r.get(8)?, last_call_at: r.get(9)?, skill: session_skill(r)? }))
            .map_err(|e| match e { rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound(format!("session {id}")), other => StoreError::Backend(other.to_string()) })
}

pub(crate) fn update_session_activity(
    c: &Connection,
    id: &str,
    at: &str,
) -> Result<(), StoreError> {
    c.execute(
        "UPDATE sessions SET last_call_at=?2 WHERE id=?1",
        params![id, at],
    )
    .map_err(sql_err)?;
    telemetry::presence_on_activity(c, id, at)
}

fn session_skill(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Option<hboard_core::store::SessionSkill>> {
    let name: Option<String> = row.get(10)?;
    let digest: Option<String> = row.get(11)?;
    Ok(name
        .zip(digest)
        .map(|(name, digest)| hboard_core::store::SessionSkill { name, digest }))
}

pub(crate) fn list_sessions(c: &Connection) -> Result<Vec<Session>, StoreError> {
    let mut stmt = c.prepare("SELECT id, agent_id, role, team, harness, model, model_family, machine, joined_at, last_call_at, skill_name, skill_digest FROM sessions ORDER BY joined_at ASC").map_err(sql_err)?;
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
                skill: session_skill(r)?,
            })
        })
        .map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

pub(crate) fn create_schedule(c: &Connection, s: &Schedule) -> Result<(), StoreError> {
    c.execute(
            "INSERT INTO schedules (id, workflow, cron, next_fire_at, catch_up) VALUES (?1,?2,?3,?4,?5)",
            params![s.id, s.workflow, s.cron, s.next_fire_at, s.catch_up],
        ).map_err(sql_err)?;
    Ok(())
}

pub(crate) fn list_due_schedules(c: &Connection, now: &str) -> Result<Vec<Schedule>, StoreError> {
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

pub(crate) fn update_schedule_fire(c: &Connection, id: &str, next: &str) -> Result<(), StoreError> {
    c.execute(
        "UPDATE schedules SET next_fire_at=?2 WHERE id=?1",
        params![id, next],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn set_hold(c: &Connection, h: &Hold) -> Result<(), StoreError> {
    c.execute(
            "INSERT INTO holds (target, reason, who, since) VALUES (?1,?2,?3,?4) ON CONFLICT(target) DO UPDATE SET reason=?2, who=?3, since=?4",
            params![h.target, h.reason, h.who, h.since],
        ).map_err(sql_err)?;
    Ok(())
}

pub(crate) fn get_hold(c: &Connection, target: &str) -> Result<Option<Hold>, StoreError> {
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

pub(crate) fn remove_hold(c: &Connection, target: &str) -> Result<(), StoreError> {
    c.execute("DELETE FROM holds WHERE target=?1", params![target])
        .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn list_holds(c: &Connection) -> Result<Vec<Hold>, StoreError> {
    let mut stmt = c
        .prepare("SELECT target, reason, who, since FROM holds ORDER BY target ASC")
        .map_err(sql_err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Hold {
                target: r.get(0)?,
                reason: r.get(1)?,
                who: r.get(2)?,
                since: r.get(3)?,
            })
        })
        .map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

fn row_to_question(r: &rusqlite::Row<'_>) -> rusqlite::Result<Question> {
    Ok(Question {
        id: r.get(0)?,
        project: r.get(1)?,
        record_id: r.get(2)?,
        step_id: r.get(3)?,
        asked_by_session: r.get(4)?,
        state: r.get(5)?,
        question: r.get(6)?,
        answer: r.get(7)?,
        answered_by: r.get(8)?,
        created_at: r.get(9)?,
        answered_at: r.get(10)?,
        asked_by_role: r.get(11)?,
        pass_up_note: r.get(12)?,
    })
}

const QUESTION_COLS: &str = "id, project, record_id, step_id, asked_by_session, state, question, answer, answered_by, created_at, answered_at, asked_by_role, pass_up_note";

pub(crate) fn list_questions(c: &Connection, project: &str) -> Result<Vec<Question>, StoreError> {
    let mut stmt = c
        .prepare(&format!(
            "SELECT {QUESTION_COLS} FROM questions WHERE project=?1 ORDER BY created_at ASC, id ASC"
        ))
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(params![project], row_to_question)
        .map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

fn list_questions_for_record(
    c: &Connection,
    project: &str,
    record_id: &str,
) -> Result<Vec<Question>, StoreError> {
    let mut stmt = c.prepare(&format!(
        "SELECT {QUESTION_COLS} FROM questions WHERE record_id=?1 AND project=?2 ORDER BY created_at ASC, id ASC"
    )).map_err(sql_err)?;
    let rows = stmt
        .query_map(params![record_id, project], row_to_question)
        .map_err(sql_err)?;
    rows.map(|row| row.map_err(sql_err)).collect()
}

pub(crate) fn list_questions_for_step(
    c: &Connection,
    step_id: &str,
) -> Result<Vec<Question>, StoreError> {
    let mut stmt = c
        .prepare(&format!(
            "SELECT {QUESTION_COLS} FROM questions WHERE step_id=?1 ORDER BY created_at ASC, id ASC"
        ))
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(params![step_id], row_to_question)
        .map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

pub(crate) fn list_questions_by_state(
    c: &Connection,
    project: &str,
    state: &str,
) -> Result<Vec<Question>, StoreError> {
    let mut stmt = c
        .prepare(&format!(
            "SELECT {QUESTION_COLS} FROM questions WHERE project=?1 AND state=?2 ORDER BY created_at ASC, id ASC"
        ))
        .map_err(sql_err)?;
    let rows = stmt
        .query_map(params![project, state], row_to_question)
        .map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "every rusqlite error except a missing row is a backend failure"
)]
pub(crate) fn get_question(c: &Connection, id: &str) -> Result<Question, StoreError> {
    c.query_row(
        &format!("SELECT {QUESTION_COLS} FROM questions WHERE id=?1"),
        params![id],
        row_to_question,
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => StoreError::NotFound(format!("question {id}")),
        other => StoreError::Backend(other.to_string()),
    })
}

pub(crate) fn create_question(c: &Connection, q: &Question) -> Result<(), StoreError> {
    c.execute(
        &format!(
            "INSERT INTO questions ({QUESTION_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)"
        ),
        params![
            q.id,
            q.project,
            q.record_id,
            q.step_id,
            q.asked_by_session,
            q.state,
            q.question,
            q.answer,
            q.answered_by,
            q.created_at,
            q.answered_at,
            q.asked_by_role,
            q.pass_up_note
        ],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn update_question(c: &Connection, q: &Question) -> Result<(), StoreError> {
    c.execute(
        "UPDATE questions SET project=?2, record_id=?3, step_id=?4, asked_by_session=?5, state=?6, question=?7, answer=?8, answered_by=?9, created_at=?10, answered_at=?11, asked_by_role=?12, pass_up_note=?13 WHERE id=?1",
        params![
            q.id,
            q.project,
            q.record_id,
            q.step_id,
            q.asked_by_session,
            q.state,
            q.question,
            q.answer,
            q.answered_by,
            q.created_at,
            q.answered_at,
            q.asked_by_role,
            q.pass_up_note
        ],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn create_fact(c: &Connection, f: &Fact) -> Result<(), StoreError> {
    c.execute(
            "INSERT INTO facts (id, record_id, kind, author_session, text, supersedes, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![f.id, f.record_id, f.kind, f.author_session, f.text, f.supersedes, f.created_at],
        ).map_err(sql_err)?;
    Ok(())
}

pub(crate) fn list_facts_for_record(
    c: &Connection,
    record_id: &str,
) -> Result<Vec<Fact>, StoreError> {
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

pub(crate) fn get_landing_lease(
    c: &Connection,
    project: &str,
    trunk: &str,
) -> Result<Option<LandingLease>, StoreError> {
    c.query_row("SELECT project, trunk, holder_session, lease_expires_at FROM landing_leases WHERE project=?1 AND trunk=?2", params![project, trunk],
            |r| Ok(LandingLease { project: r.get(0)?, trunk: r.get(1)?, holder_session: r.get(2)?, lease_expires_at: r.get(3)? }))
            .optional().map_err(sql_err)
}

fn list_stuck_sessions(
    c: &Connection,
    project: &str,
    active_after: &str,
    domain: Option<&str>,
) -> Result<Vec<StuckSession>, StoreError> {
    // Keep an ordinary inbox poll off the event log entirely.
    let may_have_stops: bool = c
        .query_row(
            "SELECT EXISTS (
                SELECT 1 FROM session_loops l
                JOIN sessions s ON s.id=l.session_id
                JOIN agents a ON a.id=s.agent_id AND a.revoked_at IS NULL
                WHERE l.state='stopped' AND l.reason='no_progress' AND s.last_call_at>?1
            )",
            params![active_after],
            |row| row.get(0),
        )
        .map_err(sql_err)?;
    if !may_have_stops {
        return Ok(Vec::new());
    }
    let mut statement = c.prepare(
        "SELECT s.id, s.agent_id, s.role, s.harness, s.machine,
                e.step_id, e.record_id, l.continues_without_progress, e.at, s.last_call_at
         FROM session_loops l
         JOIN sessions s ON s.id=l.session_id
         JOIN agents a ON a.id=s.agent_id AND a.revoked_at IS NULL
         JOIN events e ON e.idempotency_key = COALESCE(
            (SELECT idempotency_key FROM events WHERE idempotency_key =
                'loop-stop:' || s.id || ':no_progress:' || l.continues_without_progress || ':' || l.progress_seq),
            'loop-stop:' || s.id || ':no_progress:' || l.continues_without_progress
         )
         LEFT JOIN steps st ON st.id=e.step_id
         WHERE l.state='stopped' AND l.reason='no_progress' AND e.project=?1
           AND s.last_call_at>?2
           AND (?3 IS NULL OR EXISTS (SELECT 1 FROM record_domains d
               WHERE d.project=?1 AND d.domain=?3 AND d.record_id=e.record_id))
           AND (e.step_id IS NULL OR st.lease_owner=s.id)
           AND NOT EXISTS (
               SELECT 1 FROM events progress
               WHERE progress.project=e.project AND progress.session_id=s.id
                 AND progress.seq>l.progress_seq
                 AND progress.kind IN ('claim', 'submit', 'verify', 'heartbeat')
           )
         ORDER BY e.at, s.id"
    ).map_err(sql_err)?;
    let rows = statement
        .query_map(params![project, active_after, domain], |row| {
            Ok(StuckSession {
                id: row.get(0)?,
                identity: row.get(1)?,
                role: row.get(2)?,
                harness: row.get(3)?,
                machine: row.get(4)?,
                step_id: row.get(5)?,
                record_id: row.get(6)?,
                continues: row.get(7)?,
                stopped_at: row.get(8)?,
                last_call_at: row.get(9)?,
            })
        })
        .map_err(sql_err)?;
    rows.collect::<Result<_, _>>().map_err(sql_err)
}

pub(crate) fn get_session_loop(
    c: &Connection,
    session_id: &str,
) -> Result<Option<SessionLoop>, StoreError> {
    c.query_row(
        "SELECT session_id, continues_without_progress, idle_used_secs, state, reason, progress_seq FROM session_loops WHERE session_id=?1",
        params![session_id],
        |row| {
            Ok(SessionLoop {
                session_id: row.get(0)?,
                continues_without_progress: row.get(1)?,
                idle_used_secs: row.get(2)?,
                state: row.get(3)?,
                reason: row.get(4)?,
                progress_seq: row.get(5)?,
            })
        },
    )
    .optional()
    .map_err(sql_err)
}

pub(crate) fn upsert_session_loop(c: &Connection, row: &SessionLoop) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO session_loops (session_id, continues_without_progress, idle_used_secs, state, reason, progress_seq)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(session_id) DO UPDATE SET
           continues_without_progress=excluded.continues_without_progress,
           state=excluded.state,
           reason=excluded.reason,
           progress_seq=excluded.progress_seq",
        params![
            row.session_id,
            row.continues_without_progress,
            row.idle_used_secs,
            row.state,
            row.reason,
            row.progress_seq
        ],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn add_session_idle(
    c: &Connection,
    session_id: &str,
    seconds: i64,
) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO session_loops (session_id, continues_without_progress, idle_used_secs, state, reason, progress_seq)
         VALUES (?1, 0, ?2, 'waiting', '', 0)
         ON CONFLICT(session_id) DO UPDATE SET idle_used_secs = idle_used_secs + excluded.idle_used_secs",
        params![session_id, seconds],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn session_submit_count(c: &Connection, session_id: &str) -> Result<i64, StoreError> {
    c.query_row(
        "SELECT COUNT(*) FROM events WHERE session_id=?1 AND kind='submit'",
        params![session_id],
        |row| row.get(0),
    )
    .map_err(sql_err)
}

pub(crate) fn session_progress_seq(c: &Connection, session_id: &str) -> Result<i64, StoreError> {
    c.query_row(
        "SELECT COALESCE(MAX(seq), 0) FROM events WHERE session_id=?1 AND kind IN ('claim', 'submit', 'verify', 'heartbeat')",
        params![session_id],
        |row| row.get(0),
    )
    .map_err(sql_err)
}

pub(crate) fn set_landing_lease(c: &Connection, l: &LandingLease) -> Result<(), StoreError> {
    c.execute(
            "INSERT INTO landing_leases (project, trunk, holder_session, lease_expires_at) VALUES (?1,?2,?3,?4) ON CONFLICT(project, trunk) DO UPDATE SET holder_session=?3, lease_expires_at=?4",
            params![l.project, l.trunk, l.holder_session, l.lease_expires_at],
        ).map_err(sql_err)?;
    Ok(())
}

/// A `Store` view bound to an open transaction: forwards every call to the
/// free functions on the transaction's connection.
struct TxView<'a>(&'a Connection);

#[expect(
    unsafe_code,
    reason = "rusqlite::Connection is !Send; the mutex around transact is the bound"
)]
// SAFETY: a TxView is only constructed inside `transact`, which holds the
// connection's mutex for the whole closure, so no other thread can reach
// this connection. Send follows from that exclusive access.
unsafe impl Send for TxView<'_> {}
#[expect(
    unsafe_code,
    reason = "rusqlite::Connection is !Sync; the mutex around transact is the bound"
)]
// SAFETY: same exclusive access as the Send impl. The mutex still
// serializes every use of the connection, so sharing the view is sound.
unsafe impl Sync for TxView<'_> {}

impl Store for TxView<'_> {
    fn document_drifted(&self, doc_id: &str) -> Result<bool, StoreError> {
        content::drift_flag(self.0, doc_id)
    }

    fn promote_approval_content(&self, approval_id: &str, now: i64) -> Result<bool, StoreError> {
        content::promote(self.0, approval_id, now)
    }

    fn stage_content_proposal(
        &self,
        approval_id: &str,
        adapter: &str,
        revision: &hboard_core::store::content::Revision,
    ) -> Result<(), StoreError> {
        content::stage(self.0, approval_id, adapter, revision)
    }

    fn staged_proposal(
        &self,
        approval_id: &str,
    ) -> Result<Option<hboard_core::store::content::Revision>, StoreError> {
        content::read_staged(self.0, approval_id)
    }

    fn read_approved_revision(
        &self,
        doc_id: &str,
        revision_id: &str,
    ) -> Result<hboard_core::store::content::Revision, StoreError> {
        content::read_approved(self.0, doc_id, revision_id)
    }

    fn content_pointer_verifies(&self, doc_id: &str) -> Result<bool, StoreError> {
        content::pointer_verifies(self.0, doc_id)
    }

    fn document_pointer(&self, doc_id: &str) -> Result<Option<DocumentPointer>, StoreError> {
        read_document_pointer(self.0, doc_id)
    }

    fn list_mirrored_revisions(
        &self,
        doc_id: &str,
    ) -> Result<Vec<hboard_core::store::content::Revision>, StoreError> {
        content::list_approved(self.0, doc_id)
    }

    fn published_digest(
        &self,
        doc_id: &str,
        revision_id: &str,
    ) -> Result<Option<String>, StoreError> {
        content::published_digest(self.0, doc_id, revision_id)
    }

    fn create_record(&self, rec: &Record) -> Result<(), StoreError> {
        create_record(self.0, rec)
    }

    fn get_record(&self, id: &str) -> Result<Record, StoreError> {
        get_record(self.0, id)
    }

    fn update_record(&self, rec: &Record) -> Result<(), StoreError> {
        update_record(self.0, rec)
    }

    fn list_records(&self, f: &RecordFilter) -> Result<Vec<Record>, StoreError> {
        list_records(self.0, f)
    }

    fn list_records_page(
        &self,
        project: &str,
        after: Option<(&str, &str)>,
        limit: Option<i64>,
    ) -> Result<Vec<Record>, StoreError> {
        list_records_page(self.0, project, after, limit)
    }

    fn list_records_by_ids(&self, ids: &[String]) -> Result<Vec<Record>, StoreError> {
        list_records_by_ids(self.0, ids)
    }

    fn create_run(&self, run: &Run) -> Result<(), StoreError> {
        create_run(self.0, run)
    }

    fn get_run(&self, id: &str) -> Result<Run, StoreError> {
        get_run(self.0, id)
    }

    fn update_run_state(&self, id: &str, state: &str) -> Result<(), StoreError> {
        update_run_state(self.0, id, state)
    }

    fn create_step(&self, s: &Step) -> Result<(), StoreError> {
        create_step(self.0, s)
    }

    fn get_step(&self, id: &str) -> Result<Step, StoreError> {
        get_step(self.0, id)
    }

    fn update_step(&self, s: &Step) -> Result<(), StoreError> {
        update_step(self.0, s)
    }

    fn list_steps_by_state(&self, project: &str, state: &str) -> Result<Vec<Step>, StoreError> {
        list_steps_by_state(self.0, project, state)
    }

    fn list_resource_waiters(&self, project: &str) -> Result<Vec<Step>, StoreError> {
        list_resource_waiters(self.0, project)
    }

    fn list_steps_for_record(&self, record_id: &str) -> Result<Vec<Step>, StoreError> {
        list_steps_for_record(self.0, record_id)
    }

    fn list_steps_by_ids(&self, ids: &[String]) -> Result<Vec<Step>, StoreError> {
        list_steps_by_ids(self.0, ids)
    }

    fn list_queued_steps(
        &self,
        project: &str,
        role: &str,
        team: &str,
    ) -> Result<Vec<Step>, StoreError> {
        list_queued_steps(self.0, project, role, team)
    }

    fn create_verdict(&self, v: &Verdict) -> Result<(), StoreError> {
        create_verdict(self.0, v)
    }

    fn list_verdicts_for_record(&self, record_id: &str) -> Result<Vec<Verdict>, StoreError> {
        list_verdicts_for_record(self.0, record_id)
    }

    fn find_verdict(
        &self,
        step_id: &str,
        commit: &str,
        decision: &str,
    ) -> Result<Option<Verdict>, StoreError> {
        find_verdict(self.0, step_id, commit, decision)
    }

    fn append_event(&self, ev: &Event) -> Result<i64, StoreError> {
        append_event(self.0, ev)
    }

    fn get_event_by_key(&self, key: &str) -> Result<Option<Event>, StoreError> {
        get_event_by_key(self.0, key)
    }

    fn latest_freeze(&self, project: &str, record_id: &str) -> Result<Option<String>, StoreError> {
        latest_freeze(self.0, project, record_id)
    }

    fn count_papercuts_since(
        &self,
        project: &str,
        session_id: &str,
        since: &str,
    ) -> Result<usize, StoreError> {
        count_papercuts_since(self.0, project, session_id, since)
    }

    fn list_events_page(
        &self,
        project: &str,
        since: i64,
        limit: Option<i64>,
    ) -> Result<Vec<Event>, StoreError> {
        list_events_page(self.0, project, since, limit)
    }

    fn create_approval(&self, a: &Approval) -> Result<(), StoreError> {
        create_approval(self.0, a)
    }

    fn get_approval(&self, id: &str) -> Result<Approval, StoreError> {
        get_approval(self.0, id)
    }

    fn update_approval(&self, a: &Approval) -> Result<(), StoreError> {
        update_approval(self.0, a)
    }

    fn list_pending_approvals(&self, project: &str) -> Result<Vec<Approval>, StoreError> {
        list_pending_approvals(self.0, project)
    }

    fn list_all_approvals(&self) -> Result<Vec<Approval>, StoreError> {
        list_all_approvals(self.0)
    }

    fn list_all_verdicts(&self) -> Result<Vec<Verdict>, StoreError> {
        list_all_verdicts(self.0)
    }

    fn list_runs(&self) -> Result<Vec<Run>, StoreError> {
        list_runs(self.0)
    }

    fn agent_domains(&self, agent_id: &str) -> Result<Vec<String>, StoreError> {
        domains::agent_domains(self.0, agent_id)
    }

    fn set_agent_domains(&self, agent_id: &str, scope: &[String]) -> Result<(), StoreError> {
        domains::set_agent_domains(self.0, agent_id, scope)
    }

    fn session_domains(&self, session_id: &str) -> Result<Vec<String>, StoreError> {
        domains::session_domains(self.0, session_id)
    }

    fn set_session_domains(
        &self,
        project: &str,
        session_id: &str,
        scope: &[String],
    ) -> Result<(), StoreError> {
        domains::set_session_domains(self.0, project, session_id, scope)
    }

    fn create_agent(&self, a: &Agent) -> Result<(), StoreError> {
        create_agent(self.0, a)
    }

    fn get_agent_by_token_hash(&self, hash: &str) -> Result<Option<Agent>, StoreError> {
        get_agent_by_token_hash(self.0, hash)
    }

    fn delete_agent(&self, role: &str, machine: &str) -> Result<(), StoreError> {
        delete_agent(self.0, role, machine)
    }

    fn list_agents(&self) -> Result<Vec<Agent>, StoreError> {
        list_agents(self.0)
    }

    fn revoke_agent(&self, role: &str, machine: &str, at: &str) -> Result<bool, StoreError> {
        revoke_agent(self.0, role, machine, at)
    }

    fn list_agents_with_revoked(&self) -> Result<Vec<Agent>, StoreError> {
        list_agents_with_revoked(self.0)
    }

    fn list_resource_leases(&self, resource: &str) -> Result<Vec<ResourceLease>, StoreError> {
        list_resource_leases(self.0, resource)
    }

    fn create_resource_lease(&self, l: &ResourceLease) -> Result<(), StoreError> {
        create_resource_lease(self.0, l)
    }

    fn set_resource_lease_expiry(&self, step_id: &str, expires_at: &str) -> Result<(), StoreError> {
        set_resource_lease_expiry(self.0, step_id, expires_at)
    }

    fn delete_resource_leases_for_step(&self, step_id: &str) -> Result<(), StoreError> {
        delete_resource_leases_for_step(self.0, step_id)
    }

    fn delete_expired_resource_leases(&self, now: &str) -> Result<u64, StoreError> {
        delete_expired_resource_leases(self.0, now)
    }

    fn update_agent_seen(&self, id: &str, at: &str) -> Result<(), StoreError> {
        update_agent_seen(self.0, id, at)
    }

    fn create_session(&self, s: &Session) -> Result<(), StoreError> {
        create_session(self.0, s)
    }

    fn get_session(&self, id: &str) -> Result<Session, StoreError> {
        get_session(self.0, id)
    }

    fn update_session_activity(&self, id: &str, at: &str) -> Result<(), StoreError> {
        update_session_activity(self.0, id, at)
    }

    fn list_sessions(&self) -> Result<Vec<Session>, StoreError> {
        list_sessions(self.0)
    }

    fn record_presence(&self, event: &PresenceEvent) -> Result<(), StoreError> {
        telemetry::record_presence(self.0, event)
    }

    fn list_presence_states(&self) -> Result<Vec<(String, String)>, StoreError> {
        telemetry::list_presence_states(self.0)
    }

    fn list_presence(&self) -> Result<Vec<PresenceEvent>, StoreError> {
        telemetry::list_presence(self.0)
    }

    fn prune_telemetry(
        &self,
        presence_before: i64,
        usage_before_hour: &str,
    ) -> Result<(), StoreError> {
        telemetry::prune_telemetry(self.0, presence_before, usage_before_hour)
    }

    fn add_usage(&self, deltas: &[UsageDelta]) -> Result<(), StoreError> {
        telemetry::add_usage(self.0, deltas)
    }

    fn list_usage_hours(&self, since_hour: &str) -> Result<Vec<UsageHour>, StoreError> {
        telemetry::list_usage_hours(self.0, since_hour)
    }

    fn list_session_telemetry(&self) -> Result<Vec<SessionTelemetry>, StoreError> {
        telemetry::list_session_telemetry(self.0)
    }

    fn set_session_tokens(
        &self,
        session_id: &str,
        input: Option<i64>,
        output: Option<i64>,
    ) -> Result<(), StoreError> {
        telemetry::set_session_tokens(self.0, session_id, input, output, None)
    }

    fn set_session_tokens_at(
        &self,
        session_id: &str,
        input: Option<i64>,
        output: Option<i64>,
        at: &str,
    ) -> Result<(), StoreError> {
        telemetry::set_session_tokens(self.0, session_id, input, output, Some(at))
    }

    fn list_domain_usage_days(
        &self,
        project: &str,
        domain: &str,
        default_domain: &str,
        since: &str,
    ) -> Result<Vec<DomainUsageDay>, StoreError> {
        domain_usage::read(self.0, project, domain, default_domain, since)
    }

    fn set_session_host(
        &self,
        session_id: &str,
        os: Option<&str>,
        arch: Option<&str>,
        harness_version: Option<&str>,
    ) -> Result<(), StoreError> {
        telemetry::set_session_host(self.0, session_id, os, arch, harness_version)
    }

    fn create_schedule(&self, s: &Schedule) -> Result<(), StoreError> {
        create_schedule(self.0, s)
    }

    fn list_due_schedules(&self, now: &str) -> Result<Vec<Schedule>, StoreError> {
        list_due_schedules(self.0, now)
    }

    fn update_schedule_fire(&self, id: &str, next: &str) -> Result<(), StoreError> {
        update_schedule_fire(self.0, id, next)
    }

    fn set_hold(&self, h: &Hold) -> Result<(), StoreError> {
        set_hold(self.0, h)
    }

    fn get_hold(&self, target: &str) -> Result<Option<Hold>, StoreError> {
        get_hold(self.0, target)
    }

    fn remove_hold(&self, target: &str) -> Result<(), StoreError> {
        remove_hold(self.0, target)
    }

    fn list_holds(&self) -> Result<Vec<Hold>, StoreError> {
        list_holds(self.0)
    }

    fn create_fact(&self, f: &Fact) -> Result<(), StoreError> {
        create_fact(self.0, f)
    }

    fn list_facts_for_record(&self, record_id: &str) -> Result<Vec<Fact>, StoreError> {
        list_facts_for_record(self.0, record_id)
    }

    fn list_questions(&self, project: &str) -> Result<Vec<Question>, StoreError> {
        list_questions(self.0, project)
    }

    fn list_questions_for_record(
        &self,
        project: &str,
        record_id: &str,
    ) -> Result<Vec<Question>, StoreError> {
        list_questions_for_record(self.0, project, record_id)
    }

    fn list_questions_for_step(&self, step_id: &str) -> Result<Vec<Question>, StoreError> {
        list_questions_for_step(self.0, step_id)
    }

    fn list_questions_by_state(
        &self,
        project: &str,
        state: &str,
    ) -> Result<Vec<Question>, StoreError> {
        list_questions_by_state(self.0, project, state)
    }

    fn get_question(&self, id: &str) -> Result<Question, StoreError> {
        get_question(self.0, id)
    }

    fn create_question(&self, q: &Question) -> Result<(), StoreError> {
        create_question(self.0, q)
    }

    fn update_question(&self, q: &Question) -> Result<(), StoreError> {
        update_question(self.0, q)
    }

    fn get_landing_lease(
        &self,
        project: &str,
        trunk: &str,
    ) -> Result<Option<LandingLease>, StoreError> {
        get_landing_lease(self.0, project, trunk)
    }

    fn set_landing_lease(&self, l: &LandingLease) -> Result<(), StoreError> {
        set_landing_lease(self.0, l)
    }

    fn list_stuck_sessions(
        &self,
        project: &str,
        active_after: &str,
    ) -> Result<Vec<StuckSession>, StoreError> {
        list_stuck_sessions(self.0, project, active_after, None)
    }

    fn get_session_loop(&self, session_id: &str) -> Result<Option<SessionLoop>, StoreError> {
        get_session_loop(self.0, session_id)
    }

    fn upsert_session_loop(&self, row: &SessionLoop) -> Result<(), StoreError> {
        upsert_session_loop(self.0, row)
    }

    fn add_session_idle(&self, session_id: &str, seconds: i64) -> Result<(), StoreError> {
        add_session_idle(self.0, session_id, seconds)
    }

    fn session_submit_count(&self, session_id: &str) -> Result<i64, StoreError> {
        session_submit_count(self.0, session_id)
    }

    fn session_progress_seq(&self, session_id: &str) -> Result<i64, StoreError> {
        session_progress_seq(self.0, session_id)
    }

    fn schema_version(&self) -> Result<i64, StoreError> {
        let c = self.0;
        c.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |r| r.get(0),
        )
        .map_err(sql_err)
    }

    fn transact(
        &self,
        _f: &mut dyn FnMut(&dyn Store) -> Result<serde_json::Value, serde_json::Value>,
    ) -> Result<serde_json::Value, StoreError> {
        Err(StoreError::Conflict("nested_transaction".into()))
    }
}

pub(crate) fn list_all_approvals(c: &Connection) -> Result<Vec<Approval>, StoreError> {
    let mut stmt = c
        .prepare(&format!(
            "SELECT {APPROVAL_COLS} FROM approvals ORDER BY id ASC"
        ))
        .map_err(sql_err)?;
    let rows = stmt.query_map([], row_to_approval).map_err(sql_err)?;
    let mut out = vec![];
    for r in rows {
        out.push(r.map_err(sql_err)?);
    }
    Ok(out)
}

pub(crate) fn list_all_verdicts(c: &Connection) -> Result<Vec<Verdict>, StoreError> {
    let mut stmt = c.prepare("SELECT id, step_id, record_id, decision, reason_code, failing_clause, note, commit_sha, digest, verifier_session, created_at FROM verdicts ORDER BY id ASC").map_err(sql_err)?;
    let rows = stmt
        .query_map([], |r| {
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

pub(crate) fn list_runs(c: &Connection) -> Result<Vec<Run>, StoreError> {
    let mut stmt = c.prepare("SELECT id, record_id, workflow, yaml_snapshot, yaml_hash, state, created_at FROM runs ORDER BY id ASC").map_err(sql_err)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Run {
                id: r.get(0)?,
                record_id: r.get(1)?,
                workflow: r.get(2)?,
                yaml_snapshot: r.get(3)?,
                yaml_hash: r.get(4)?,
                state: r.get(5)?,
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
#[cfg(test)]
mod migration_tests {
    use super::*;

    fn temp_db(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("hboard-mig-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("board.db")
    }

    #[test]
    fn failing_migration_leaves_version_and_data_unchanged() {
        let path = temp_db("fail");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(V1_SCHEMA).unwrap();
        conn.execute("INSERT INTO records (id, project, kind, status, fields_json, links_json, version, created_at, updated_at) VALUES ('r1','default','task','open','{}','[]',1,'t','t')", []).unwrap();
        let bad: &[(i64, &str, &str)] = &[
            (1, "v1 baseline", V1_SCHEMA),
            (2, "broken", "THIS IS NOT SQL;"),
        ];
        let r = run_migrations(&conn, Some(&path), bad, 2);
        r.unwrap_err();
        // W4-2: the consistent copy exists even though the migration failed.
        assert!(std::path::PathBuf::from(format!("{}.pre-v1.bak", path.display())).exists());
        let v: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(version),0) FROM schema_migrations",
                [],
                |r| r.get(0),
            )
            .unwrap();
        // v1 applied, v2 rolled back.
        assert_eq!(v, 1);
        let n: i64 = conn
            .query_row("SELECT count(*) FROM records", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[cfg(unix)]
    #[test]
    fn backup_staging_file_is_private_at_creation() {
        use std::os::unix::fs::PermissionsExt;

        let backup = temp_db("bak-mode");
        let (staging, file) = create_backup_staging_file(&backup).unwrap();
        let metadata = file.metadata().unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        assert_eq!(metadata.len(), 0);
        drop(file);
        std::fs::remove_file(staging).unwrap();
    }

    #[test]
    fn backup_file_created_before_migrating_non_empty_db() {
        let path = temp_db("bak");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(V1_SCHEMA).unwrap();
        conn.execute("INSERT INTO records (id, project, kind, status, fields_json, links_json, version, created_at, updated_at) VALUES ('r1','default','task','open','{}','[]',1,'t','t')", []).unwrap();
        let migs: &[(i64, &str, &str)] = &[
            (1, "v1 baseline", V1_SCHEMA),
            (
                2,
                "add column",
                "ALTER TABLE records ADD COLUMN extra TEXT;",
            ),
        ];
        let bak = run_migrations(&conn, Some(&path), migs, 2).unwrap();
        // W4-2: the copy is named after the SOURCE version and is a consistent
        // VACUUM INTO image of the pre-migration database, mode 0600.
        let expected = std::path::PathBuf::from(format!("{}.pre-v1.bak", path.display()));
        assert_eq!(bak.as_deref(), Some(expected.as_path()));
        assert!(expected.exists(), "expected {}", expected.display());
        {
            let b = Connection::open(&expected).unwrap();
            let v: i64 = b
                .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
                    r.get(0)
                })
                .unwrap();
            assert_eq!(v, 1, "backup is the pre-migration image");
            let n: i64 = b
                .query_row("SELECT count(*) FROM records", [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 1, "backup carries the data");
            // The backup predates migration 2: no extra column.
            assert_eq!(
                b.query_row(
                    "SELECT count(*) FROM pragma_table_info('records') WHERE name='extra'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
                0
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&expected).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "backup mode is {:o}", mode & 0o777);
        }
        let v: i64 = conn
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(v, 2);
        // A second run with the copy present skips it (at most one per source
        // version) and returns None.
        let again = run_migrations(&conn, Some(&path), migs, 2).unwrap();
        assert!(again.is_none(), "existing copy is skipped");
    }
}

pub mod devices;
pub mod settings;
