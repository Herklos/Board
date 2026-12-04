//! Daemon-wide timing overrides, separate from project databases.

use std::{collections::BTreeMap, path::Path};

use hboard_core::store::StoreError;
use rusqlite::Connection;

use crate::sql_err;

/// Open the settings database and return the persisted overrides.
///
/// # Errors
/// Returns an error if SQLite cannot open, upgrade or read the database.
pub fn read_overrides(path: &Path) -> Result<BTreeMap<String, i64>, StoreError> {
    let conn = open(path)?;
    let mut statement = conn
        .prepare("SELECT key, value FROM timing_overrides")
        .map_err(sql_err)?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(sql_err)?;
    rows.collect::<Result<_, _>>().map_err(sql_err)
}

/// Read overrides when the daemon has a settings database.
///
/// # Errors
/// Returns a store error when the path cannot be checked or read.
pub fn read_saved_overrides(data_dir: &Path) -> Result<BTreeMap<String, i64>, StoreError> {
    let path = data_dir.join("settings.db");
    if path.try_exists().map_err(sql_err)? {
        read_overrides(&path)
    } else {
        Ok(BTreeMap::new())
    }
}

/// Report a stored value that differs from its file or default baseline.
#[derive(Debug, serde::Serialize)]
pub struct TimingDifference {
    /// Key as it appears in daemon.yaml.
    pub key: &'static str,
    /// Baseline value from daemon.yaml or its default.
    pub file_value: i64,
    /// Saved app override.
    pub value: i64,
}

/// Find the saved timing overrides that differ from the baseline.
///
/// # Errors
/// Returns a store error when the settings database cannot be read.
pub fn timing_differences(
    data_dir: &Path,
    config: &hboard_core::config::daemon::DaemonConfig,
) -> Result<Vec<TimingDifference>, StoreError> {
    let saved = read_saved_overrides(data_dir)?;
    Ok(hboard_core::config::daemon::TIMING_KEYS
        .iter()
        .filter_map(|key| {
            let value = *saved.get(key.name)?;
            let file_value = (key.read)(config);
            (value != file_value).then_some(TimingDifference {
                key: key.name,
                file_value,
                value,
            })
        })
        .collect())
}

fn open(path: &Path) -> Result<Connection, StoreError> {
    let conn = Connection::open(path).map_err(sql_err)?;
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(sql_err)?;
    match version {
        0 => {
            let has_tables: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table')",
                    [],
                    |row| row.get(0),
                )
                .map_err(sql_err)?;
            if has_tables {
                conn.execute(
                    "VACUUM INTO ?1",
                    [path.with_extension("v0.bak").to_string_lossy()],
                )
                .map_err(sql_err)?;
            }
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS timing_overrides (
                     key TEXT PRIMARY KEY NOT NULL,
                     value INTEGER NOT NULL
                 );
                 PRAGMA user_version = 1;
                 COMMIT;",
            )
            .map_err(sql_err)?;
        }
        1 => {}
        _ => {
            return Err(sql_err(format!(
                "unsupported settings schema version {version}"
            )))
        }
    }
    Ok(conn)
}

/// One validated override and its effective fallback value.
pub type TimingChange<'a> = (&'a str, Option<i64>, i64);

/// Record all override changes and their audit events in one transaction.
///
/// # Errors
/// Returns a store error on any failed operation; no partial change is committed.
pub fn apply_changes(
    path: &Path,
    actor: &str,
    when: i64,
    request: (&str, &str),
    changes: &[TimingChange<'_>],
) -> Result<bool, StoreError> {
    use rusqlite::{params, OptionalExtension, TransactionBehavior};

    let mut conn = open(path)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sql_err)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS timing_events (
            id INTEGER PRIMARY KEY,
            actor TEXT NOT NULL, changed_at INTEGER NOT NULL, key TEXT NOT NULL,
            old_value INTEGER NOT NULL, new_value INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS timing_requests (
            actor TEXT NOT NULL, request_key TEXT NOT NULL, fingerprint TEXT NOT NULL,
            PRIMARY KEY (actor, request_key)
        );",
    )
    .map_err(sql_err)?;
    let (request_key, fingerprint) = request;
    let previous: Option<String> = tx
        .query_row(
            "SELECT fingerprint FROM timing_requests WHERE actor = ?1 AND request_key = ?2",
            params![actor, request_key],
            |row| row.get(0),
        )
        .optional()
        .map_err(sql_err)?;
    if let Some(previous) = previous {
        return Ok(previous == fingerprint);
    }
    tx.execute(
        "INSERT INTO timing_requests VALUES (?1, ?2, ?3)",
        params![actor, request_key, fingerprint],
    )
    .map_err(sql_err)?;
    for &(key, new, fallback) in changes {
        let old: Option<i64> = tx
            .query_row(
                "SELECT value FROM timing_overrides WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if old == new {
            continue;
        }
        if let Some(value) = new {
            tx.execute(
                "INSERT INTO timing_overrides VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(sql_err)?;
        } else {
            tx.execute("DELETE FROM timing_overrides WHERE key = ?1", [key])
                .map_err(sql_err)?;
        }
        tx.execute(
            "INSERT INTO timing_events (actor, changed_at, key, old_value, new_value)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                actor,
                when,
                key,
                old.unwrap_or(fallback),
                new.unwrap_or(fallback)
            ],
        )
        .map_err(sql_err)?;
    }
    tx.commit().map_err(sql_err)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir() -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("hboard-settings-{}-{next}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn override_survives_restart() {
        let dir = test_dir();
        let path = dir.join("settings.db");
        assert!(read_overrides(&path).unwrap().is_empty());
        apply_changes(
            &path,
            "owner",
            123,
            ("a", "a"),
            &[("lease_build_minutes", Some(60), 120)],
        )
        .unwrap();
        assert_eq!(
            read_overrides(&path).unwrap().get("lease_build_minutes"),
            Some(&60)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn store_records_changes_and_resets() {
        let dir = test_dir();
        let path = dir.join("settings.db");
        apply_changes(
            &path,
            "owner",
            123,
            ("a", "a"),
            &[("device_idle_days", Some(30), 90)],
        )
        .unwrap();
        apply_changes(
            &path,
            "owner",
            456,
            ("b", "b"),
            &[("device_idle_days", None, 90)],
        )
        .unwrap();
        assert!(read_overrides(&path).unwrap().is_empty());
        let conn = Connection::open(path).unwrap();
        let event: (String, i64, String, i64, i64) = conn
            .query_row(
                "SELECT actor, changed_at, key, old_value, new_value FROM timing_events ORDER BY id DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .unwrap();
        assert_eq!(
            event,
            ("owner".into(), 456, "device_idle_days".into(), 30, 90)
        );
        drop(conn);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn upgrade_backs_up_the_original_schema() {
        let dir = test_dir();
        let path = dir.join("settings.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE timing_overrides (key TEXT PRIMARY KEY NOT NULL, value INTEGER NOT NULL);
                 INSERT INTO timing_overrides VALUES ('device_idle_days', 30);",
            )
            .unwrap();
        assert_eq!(
            read_overrides(&path).unwrap().get("device_idle_days"),
            Some(&30)
        );
        let backup = Connection::open(path.with_extension("v0.bak")).unwrap();
        let version: i64 = backup
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 0);
        drop(backup);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// Event columns in the order actor, key, old value, new value, sequence, timestamp.
#[doc(hidden)]
pub type TimingEventRow = (String, String, i64, i64, i64, i64);

/// Logical row dump of the settings database for daemon integration tests.
#[doc(hidden)]
#[derive(Debug)]
pub struct TimingRows {
    /// Event rows, ordered by sequence.
    pub events: Vec<TimingEventRow>,
    /// Request rows, ordered by actor and request key.
    pub requests: Vec<String>,
    /// Override rows, ordered by key.
    pub overrides: Vec<String>,
}

/// Inspect the settings rows without migrating or modifying the database.
///
/// # Errors
/// Returns a store error when the database cannot be opened or read.
#[doc(hidden)]
pub fn read_timing_rows_for_test(path: &Path) -> Result<TimingRows, StoreError> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(sql_err)?;
    let read = |sql: &str| -> Result<Vec<String>, StoreError> {
        let mut statement = conn.prepare(sql).map_err(sql_err)?;
        let rows = statement.query_map([], |row| row.get(0)).map_err(sql_err)?;
        rows.collect::<Result<_, _>>().map_err(sql_err)
    };
    let mut statement = conn
        .prepare("SELECT actor, key, old_value, new_value, id, changed_at FROM timing_events ORDER BY id")
        .map_err(sql_err)?;
    let events = statement
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .map_err(sql_err)?
        .collect::<Result<_, _>>()
        .map_err(sql_err)?;
    Ok(TimingRows {
        events,
        requests: read(
            "SELECT actor || '|' || request_key || '|' || fingerprint
             FROM timing_requests ORDER BY actor, request_key",
        )?,
        overrides: read("SELECT key || '|' || value FROM timing_overrides ORDER BY key")?,
    })
}
