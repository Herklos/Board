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
    let mut statement = conn
        .prepare("SELECT key, value FROM timing_overrides")
        .map_err(sql_err)?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(sql_err)?;
    rows.collect::<Result<_, _>>().map_err(sql_err)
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
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute(
                "INSERT INTO timing_overrides VALUES ('lease_build_minutes', 60)",
                [],
            )
            .unwrap();
        }
        assert_eq!(read_overrides(&path).unwrap()["lease_build_minutes"], 60);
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
        assert_eq!(read_overrides(&path).unwrap()["device_idle_days"], 30);
        let backup = Connection::open(path.with_extension("v0.bak")).unwrap();
        let version: i64 = backup
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 0);
        drop(backup);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
