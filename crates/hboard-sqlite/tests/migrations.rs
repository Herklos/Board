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
fn v4_database_upgrades_to_agent_created_revoked() {
    // S3: build a real v4 database by applying exactly the migrations a v4
    // binary knows (MIGRATIONS[..4]) plus its schema_migrations rows, seed one
    // agent row, and close.
    let path = temp_db("v4");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);",
        )
        .unwrap();
        for (version, name, sql) in hboard_sqlite::MIGRATIONS {
            if *version > 4 {
                continue;
            }
            conn.execute_batch(sql).unwrap();
            conn.execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, '')",
                rusqlite::params![version, name],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO agents (id, role, machine, token_hash, last_seen_at, project) VALUES ('builder-laptop', 'builder', 'laptop', 'cafe', NULL, 'default')",
            [],
        )
        .unwrap();
    }
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    // W3-4 follow-up (a) bumped the schema to 6 (approvals.created_at); the
    // assertion changed from == 5 to == 6 with migration 6 (Deviations).
    assert_eq!(SCHEMA_VERSION, 6);
    // Migration 5 added created_at/revoked_at; the pre-migration row is
    // intact and active, with NULL created/revoked.
    let agent = store.get_agent_by_token_hash("cafe").unwrap().unwrap();
    assert_eq!(agent.id, "builder-laptop");
    assert!(agent.created_at.is_none());
    assert!(agent.revoked_at.is_none());
    // S3 soft revoke: the hash stops authenticating, but the row is listed
    // with its revoked stamp.
    assert!(store
        .revoke_agent("builder", "laptop", "1700000000")
        .unwrap());
    assert!(store.get_agent_by_token_hash("cafe").unwrap().is_none());
    let all = store.list_agents_with_revoked().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].revoked_at.as_deref(), Some("1700000000"));
    assert!(store.list_agents().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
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

#[test]
fn v5_database_upgrades_to_approval_created_at() {
    // W3-4 follow-up (a): build a real v5 database (MIGRATIONS[..5] + rows),
    // seed one approval, open with this binary -> migration 6 adds
    // approvals.created_at; the old row keeps NULL (field omitted in JSON).
    let path = temp_db("v5");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);",
        )
        .unwrap();
        for (version, name, sql) in hboard_sqlite::MIGRATIONS {
            if *version > 5 {
                continue;
            }
            conn.execute_batch(sql).unwrap();
            conn.execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, '')",
                rusqlite::params![version, name],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO approvals (id, step_id, summary, summary_hash, state, decided_by, decided_at, note) VALUES ('appr-old', 'default#1:0', 'old spec', 'hash', 'pending', NULL, NULL, NULL)",
            [],
        )
        .unwrap();
    }
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    assert_eq!(SCHEMA_VERSION, 6);
    let old = store.get_approval("appr-old").unwrap();
    assert_eq!(old.id, "appr-old");
    assert!(old.created_at.is_none(), "pre-migration row: NULL");
    // serde omits the field for None.
    let v = serde_json::to_value(&old).unwrap();
    assert!(v.get("created_at").is_none(), "{v}");
    // A new approval stores its created_at and reads it back.
    let a = hboard_core::store::Approval {
        id: "appr-new".into(),
        step_id: "default#1:0".into(),
        summary: "new".into(),
        summary_hash: "h".into(),
        state: "pending".into(),
        decided_by: None,
        decided_at: None,
        note: None,
        created_at: Some("2026-12-01T08:18:00Z".into()),
    };
    store.create_approval(&a).unwrap();
    let back = store.get_approval("appr-new").unwrap();
    assert_eq!(back.created_at.as_deref(), Some("2026-12-01T08:18:00Z"));
}
