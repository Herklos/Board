//! S5: the SQLite implementation of the device store (`~/.hboard/devices.db`).
//! rusqlite stays in this crate. Only hashes are ever stored. The file is
//! created by the daemon only, mode 0600, with its own `schema_migrations`
//! table (schema version 1).

use hboard_core::store::devices::{Device, DeviceStore, PairCode};
use hboard_core::store::StoreError;
use rusqlite::{params, Connection, OptionalExtension};
use std::sync::{Arc, Mutex};

/// Schema version of `devices.db`.
pub const DEVICES_SCHEMA_VERSION: i64 = 1;

const DEVICES_V1: &str = "
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS devices (id TEXT PRIMARY KEY, label TEXT NOT NULL, token_hash TEXT NOT NULL UNIQUE,
  created_at TEXT NOT NULL, last_seen TEXT, revoked_at TEXT);
CREATE TABLE IF NOT EXISTS pair_codes (code_hash TEXT PRIMARY KEY, label TEXT NOT NULL,
  created_at TEXT NOT NULL, expires_at TEXT NOT NULL, used_at TEXT);
";

#[expect(
    clippy::needless_pass_by_value,
    reason = "map_err passes the rusqlite error by value"
)]
fn sql_err(e: rusqlite::Error) -> StoreError {
    StoreError::Backend(e.to_string())
}

/// The device store database. Cheap to clone (one shared connection).
#[derive(Clone)]
pub struct DevicesDb {
    conn: Arc<Mutex<Connection>>,
}

impl std::fmt::Debug for DevicesDb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DevicesDb").finish_non_exhaustive()
    }
}

impl DevicesDb {
    /// Open (creating if needed) the devices database at `path`, apply
    /// migrations, and tighten the file (and WAL sidecars) to mode 0600.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Backend`] when the file cannot be opened or the
    /// schema migration fails.
    pub fn open(path: &str) -> Result<Self, StoreError> {
        let conn = Connection::open(path).map_err(sql_err)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;")
            .map_err(sql_err)?;
        migrate(&conn)?;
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
        Ok(DevicesDb {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// In-memory device store for tests.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Backend`] when the in-memory database cannot be
    /// created or migrated.
    pub fn in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory().map_err(sql_err)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;")
            .map_err(sql_err)?;
        migrate(&conn)?;
        Ok(DevicesDb {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, StoreError> {
        self.conn
            .lock()
            .map_err(|_err| StoreError::Backend("lock poisoned".into()))
    }
}

fn migrate(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);",
    )
    .map_err(sql_err)?;
    let has: bool = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='devices'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(sql_err)?
        > 0;
    let max_applied: i64 = if has && table_exists(conn, "schema_migrations")? {
        conn.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |r| r.get(0),
        )
        .map_err(sql_err)?
    } else {
        0
    };
    if max_applied > DEVICES_SCHEMA_VERSION {
        return Err(StoreError::Backend(format!(
            "database_newer_than_binary: schema {max_applied} > {DEVICES_SCHEMA_VERSION}"
        )));
    }
    // Version 1: the v1 schema. A legacy file (tables but no migrations rows)
    // is stamped as version 1.
    if max_applied < 1 {
        if !has {
            conn.execute_batch(DEVICES_V1).map_err(sql_err)?;
        }
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, name, applied_at) VALUES (1, 'devices v1', '')",
            [],
        )
        .map_err(sql_err)?;
    }
    Ok(())
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool, StoreError> {
    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
            params![name],
            |r| r.get(0),
        )
        .map_err(sql_err)?;
    Ok(n > 0)
}

fn row_to_device(r: &rusqlite::Row) -> rusqlite::Result<Device> {
    Ok(Device {
        id: r.get(0)?,
        label: r.get(1)?,
        token_hash: r.get(2)?,
        created_at: r.get(3)?,
        last_seen: r.get(4)?,
        revoked_at: r.get(5)?,
    })
}

impl DeviceStore for DevicesDb {
    fn schema_version(&self) -> Result<i64, StoreError> {
        let c = self.lock()?;
        c.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |r| r.get(0),
        )
        .map_err(sql_err)
    }

    fn create_device(&self, d: &Device) -> Result<(), StoreError> {
        let c = self.lock()?;
        c.execute(
            "INSERT INTO devices (id, label, token_hash, created_at, last_seen, revoked_at) VALUES (?1,?2,?3,?4,?5,?6)",
            params![d.id, d.label, d.token_hash, d.created_at, d.last_seen, d.revoked_at],
        )
        .map_err(sql_err)?;
        Ok(())
    }

    fn get_device_by_token_hash(&self, hash: &str) -> Result<Option<Device>, StoreError> {
        let c = self.lock()?;
        c.query_row(
            "SELECT id, label, token_hash, created_at, last_seen, revoked_at FROM devices WHERE token_hash=?1 AND revoked_at IS NULL",
            params![hash],
            row_to_device,
        )
        .optional()
        .map_err(sql_err)
    }

    fn list_devices(&self) -> Result<Vec<Device>, StoreError> {
        let c = self.lock()?;
        let mut stmt = c
            .prepare("SELECT id, label, token_hash, created_at, last_seen, revoked_at FROM devices ORDER BY created_at ASC, id ASC")
            .map_err(sql_err)?;
        let rows = stmt.query_map([], row_to_device).map_err(sql_err)?;
        let mut out = vec![];
        for r in rows {
            out.push(r.map_err(sql_err)?);
        }
        Ok(out)
    }

    fn revoke_device(&self, id: &str, at: &str) -> Result<bool, StoreError> {
        let c = self.lock()?;
        let n = c
            .execute(
                "UPDATE devices SET revoked_at=?2 WHERE id=?1 AND revoked_at IS NULL",
                params![id, at],
            )
            .map_err(sql_err)?;
        Ok(n > 0)
    }

    fn touch_device(&self, id: &str, at: &str) -> Result<(), StoreError> {
        let c = self.lock()?;
        c.execute(
            "UPDATE devices SET last_seen=?2 WHERE id=?1",
            params![id, at],
        )
        .map_err(sql_err)?;
        Ok(())
    }

    fn create_pair_code(&self, pc: &PairCode) -> Result<(), StoreError> {
        let c = self.lock()?;
        c.execute(
            "INSERT INTO pair_codes (code_hash, label, created_at, expires_at, used_at) VALUES (?1,?2,?3,?4,?5)",
            params![pc.code_hash, pc.label, pc.created_at, pc.expires_at, pc.used_at],
        )
        .map_err(sql_err)?;
        Ok(())
    }

    fn pair_code_usable(&self, code_hash: &str, now: &str) -> Result<bool, StoreError> {
        let c = self.lock()?;
        let n: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM pair_codes WHERE code_hash=?1 AND used_at IS NULL AND expires_at>?2",
                params![code_hash, now],
                |r| r.get(0),
            )
            .map_err(sql_err)?;
        Ok(n > 0)
    }

    fn consume_pair_code(&self, code_hash: &str, now: &str) -> Result<bool, StoreError> {
        let c = self.lock()?;
        // One atomic UPDATE: exactly one row changed means this caller won.
        let n = c
            .execute(
                "UPDATE pair_codes SET used_at=?2 WHERE code_hash=?1 AND used_at IS NULL AND expires_at>?2",
                params![code_hash, now],
            )
            .map_err(sql_err)?;
        Ok(n == 1)
    }

    fn pair_code_label(&self, code_hash: &str, now: &str) -> Result<Option<String>, StoreError> {
        let c = self.lock()?;
        c.query_row(
            "SELECT label FROM pair_codes WHERE code_hash=?1 AND used_at IS NULL AND expires_at>?2",
            params![code_hash, now],
            |r| r.get(0),
        )
        .optional()
        .map_err(sql_err)
    }
}
