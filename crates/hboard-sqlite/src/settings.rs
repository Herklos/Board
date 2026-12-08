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

/// Owner-edited display text for one role. `None` means the project config value applies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleTextOverride {
    /// Replacement display title.
    pub title: Option<String>,
    /// Replacement description. May be an empty string.
    pub description: Option<String>,
}

/// Read the saved role text overrides, keyed by role name. Absent database or
/// tables read as no overrides.
///
/// # Errors
/// Returns a store error when the settings database cannot be opened or read.
pub fn read_role_overrides(
    data_dir: &Path,
) -> Result<BTreeMap<String, RoleTextOverride>, StoreError> {
    let path = data_dir.join("settings.db");
    if !path.try_exists().map_err(sql_err)? {
        return Ok(BTreeMap::new());
    }
    let conn = open(&path)?;
    let has_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'role_overrides')",
            [],
            |row| row.get(0),
        )
        .map_err(sql_err)?;
    let mut out: BTreeMap<String, RoleTextOverride> = BTreeMap::new();
    if !has_table {
        return Ok(out);
    }
    let mut statement = conn
        .prepare("SELECT role, field, value FROM role_overrides")
        .map_err(sql_err)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(sql_err)?;
    for row in rows {
        let (role, field, value) = row.map_err(sql_err)?;
        let entry = out.entry(role).or_default();
        match field.as_str() {
            "title" => entry.title = Some(value),
            "description" => entry.description = Some(value),
            _ => {}
        }
    }
    Ok(out)
}

/// One validated role text change: the field and its new value, `None` to remove the override.
pub type RoleChange<'a> = (&'a str, Option<&'a str>);

/// Record role text changes and their audit events in one transaction. Request keys
/// share the timing settings table, so a key replayed with another body conflicts.
///
/// # Errors
/// Returns a store error on any failed operation; no partial change is committed.
pub fn apply_role_changes(
    path: &Path,
    actor: &str,
    when: i64,
    request: (&str, &str),
    role: &str,
    changes: &[RoleChange<'_>],
) -> Result<bool, StoreError> {
    use rusqlite::{params, OptionalExtension, TransactionBehavior};

    let mut conn = open(path)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sql_err)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS timing_requests (
            actor TEXT NOT NULL, request_key TEXT NOT NULL, fingerprint TEXT NOT NULL,
            PRIMARY KEY (actor, request_key)
        );
        CREATE TABLE IF NOT EXISTS role_overrides (
            role TEXT NOT NULL, field TEXT NOT NULL, value TEXT NOT NULL,
            PRIMARY KEY (role, field)
        );
        CREATE TABLE IF NOT EXISTS role_events (
            id INTEGER PRIMARY KEY,
            actor TEXT NOT NULL, changed_at INTEGER NOT NULL, role TEXT NOT NULL,
            field TEXT NOT NULL, old_value TEXT, new_value TEXT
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
    for &(field, new) in changes {
        let old: Option<String> = tx
            .query_row(
                "SELECT value FROM role_overrides WHERE role = ?1 AND field = ?2",
                params![role, field],
                |row| row.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if old.as_deref() == new {
            continue;
        }
        if let Some(value) = new {
            tx.execute(
                "INSERT INTO role_overrides VALUES (?1, ?2, ?3)
                 ON CONFLICT(role, field) DO UPDATE SET value = excluded.value",
                params![role, field, value],
            )
            .map_err(sql_err)?;
        } else {
            tx.execute(
                "DELETE FROM role_overrides WHERE role = ?1 AND field = ?2",
                params![role, field],
            )
            .map_err(sql_err)?;
        }
        tx.execute(
            "INSERT INTO role_events (actor, changed_at, role, field, old_value, new_value)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![actor, when, role, field, old, new],
        )
        .map_err(sql_err)?;
    }
    tx.commit().map_err(sql_err)?;
    Ok(true)
}

/// One audited role text change: actor, time, role, field, old value, new value.
#[doc(hidden)]
pub type RoleEventRow = (String, i64, String, String, Option<String>, Option<String>);

/// Inspect the role audit rows without migrating the database.
///
/// # Errors
/// Returns a store error when the database cannot be opened or read.
#[doc(hidden)]
pub fn read_role_events_for_test(path: &Path) -> Result<Vec<RoleEventRow>, StoreError> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(sql_err)?;
    let mut statement = conn
        .prepare(
            "SELECT actor, changed_at, role, field, old_value, new_value FROM role_events ORDER BY id",
        )
        .map_err(sql_err)?;
    let rows = statement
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
    fn role_overrides_are_saved_audited_and_idempotent() {
        let dir = test_dir();
        let path = dir.join("settings.db");
        assert!(read_role_overrides(&dir).unwrap().is_empty());
        assert!(apply_role_changes(
            &path,
            "owner",
            10,
            ("k1", "f1"),
            "builder",
            &[("title", Some("Lead")), ("description", Some("Ships"))],
        )
        .unwrap());
        let saved = read_role_overrides(&dir).unwrap();
        assert_eq!(
            saved.get("builder"),
            Some(&RoleTextOverride {
                title: Some("Lead".into()),
                description: Some("Ships".into())
            })
        );
        // Same key and fingerprint: accepted, no new event. Other fingerprint: refused.
        assert!(apply_role_changes(&path, "owner", 11, ("k1", "f1"), "builder", &[]).unwrap());
        assert!(!apply_role_changes(&path, "owner", 12, ("k1", "other"), "builder", &[]).unwrap());
        // A no-op change writes nothing; a removal records old and new.
        apply_role_changes(
            &path,
            "owner",
            13,
            ("k2", "f2"),
            "builder",
            &[("title", Some("Lead")), ("description", None)],
        )
        .unwrap();
        let events = read_role_events_for_test(&path).unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(
            events.last().unwrap(),
            &(
                "owner".to_owned(),
                13,
                "builder".to_owned(),
                "description".to_owned(),
                Some("Ships".to_owned()),
                None
            )
        );
        assert_eq!(
            read_role_overrides(&dir)
                .unwrap()
                .get("builder")
                .and_then(|role| role.description.clone()),
            None
        );
        // The timing store keeps working next to the role tables.
        assert!(read_overrides(&path).unwrap().is_empty());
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

/// A prepared address change contains the reply URL, saved and requested ports,
/// and an edit that calls the commit callback after writing the file.
pub type PreparedAddressChange<F> = (String, (u16, u16), F);

/// Serialize address edits and persist their replay response and audit event.
/// The edit calls the commit callback while it can still restore the file on
/// failure. A saved port absent from the latest audit is reconciled on demand.
///
/// # Errors
/// Returns a settings store or callback error.
pub fn apply_address_change<E, F>(
    path: &Path,
    when: i64,
    request: (&str, &str),
    prepare: impl FnOnce() -> Result<PreparedAddressChange<F>, E>,
) -> Result<Option<String>, E>
where
    E: From<StoreError>,
    F: FnOnce(&dyn Fn() -> Result<(), E>) -> Result<(), E>,
{
    use rusqlite::{params, OptionalExtension, TransactionBehavior};

    let mut conn = open(path)?;
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sql_err)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS address_requests (
            request_key TEXT PRIMARY KEY NOT NULL, fingerprint TEXT NOT NULL, url TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS address_events (
            id INTEGER PRIMARY KEY, actor TEXT NOT NULL, changed_at INTEGER NOT NULL,
            old_port INTEGER NOT NULL, new_port INTEGER NOT NULL
        );",
    )
    .map_err(sql_err)?;
    let (key, fingerprint) = request;
    let previous: Option<(String, String)> = tx
        .query_row(
            "SELECT fingerprint, url FROM address_requests WHERE request_key = ?1",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(sql_err)?;
    if let Some((saved_fingerprint, url)) = previous {
        return Ok((saved_fingerprint == fingerprint).then_some(url));
    }
    let (url, (saved, requested), edit) = prepare()?;
    tx.execute(
        "INSERT INTO address_requests VALUES (?1, ?2, ?3)",
        params![key, fingerprint, url],
    )
    .map_err(sql_err)?;
    let (actor, old) = if saved == requested {
        let latest: Option<u16> = tx
            .query_row(
                "SELECT new_port FROM address_events ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(sql_err)?;
        if latest == Some(requested) {
            (None, saved)
        } else {
            (Some("local-ui (reconciled)"), latest.unwrap_or(saved))
        }
    } else {
        (Some("local-ui"), saved)
    };
    if let Some(actor) = actor {
        tx.execute(
            "INSERT INTO address_events (actor, changed_at, old_port, new_port)
             VALUES (?1, ?2, ?3, ?4)",
            params![actor, when, old, requested],
        )
        .map_err(sql_err)?;
    }
    // Keep the transaction alive during restoration if COMMIT fails and
    // SQLite still holds the write lock.
    edit(&|| tx.execute_batch("COMMIT").map_err(sql_err).map_err(E::from))?;
    Ok(Some(url))
}

/// One address audit entry: actor, timestamp, old port and new port.
pub type AddressEvent = (String, i64, u16, u16);

/// Inspect the local owner's address audit entries in insertion order.
///
/// # Errors
/// Returns a store error when the audit entries cannot be read.
#[doc(hidden)]
pub fn read_address_events(path: &Path) -> Result<Vec<AddressEvent>, StoreError> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(sql_err)?;
    let mut statement = conn
        .prepare("SELECT actor, changed_at, old_port, new_port FROM address_events ORDER BY id")
        .map_err(sql_err)?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .map_err(sql_err)?;
    rows.collect::<Result<_, _>>().map_err(sql_err)
}
