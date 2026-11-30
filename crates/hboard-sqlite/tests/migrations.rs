#![allow(clippy::unwrap_used, clippy::expect_used)]
//! C1: schema migrations — fresh, legacy upgrade, newer-than-binary refusal.

use hboard_core::store::Store;
use hboard_sqlite::{SqliteStore, SCHEMA_VERSION};

fn temp_db(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("hboard-mig-it-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.join("board.db")
}

fn schema_version(store: &SqliteStore) -> i64 {
    store.debug_schema_version().unwrap()
}

#[test]
fn fresh_database_reaches_latest_version() {
    let path = temp_db("fresh");
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
}

#[test]
fn legacy_fixture_upgrades_with_data_intact() {
    let path = temp_db("legacy");
    // Build a legacy database: v1 tables, rows, no schema_migrations.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let fixture = include_str!("fixtures/v1.sql");
        conn.execute_batch(fixture).unwrap();
    }
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    let rec = store.get_record("default#1").unwrap();
    assert!(rec.fields_json.contains("legacy row"));
    let agent = store.get_agent_by_token_hash("deadbeef").unwrap();
    assert!(agent.is_some());
}

#[test]
fn newer_database_is_refused() {
    let path = temp_db("newer");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(hboard_sqlite::debug_v1_schema())
            .unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations VALUES (999, 'future', '');",
        )
        .unwrap();
    }
    let r = SqliteStore::open(path.to_str().unwrap());
    assert!(r.is_err());
    assert!(
        r.err()
            .map(|e| e.to_string())
            .unwrap_or_default()
            .contains("database_newer_than_binary"),
        "must refuse with database_newer_than_binary"
    );
}
