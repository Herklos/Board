#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! H6 (adapter-side): restore refuses a backup whose schema is newer than
//! the binary. Uses rusqlite directly, which only hboard-sqlite may do.

use hboard_sqlite::{SqliteStore, SCHEMA_VERSION};

#[test]
fn restore_refuses_newer_schema() {
    let dir = std::env::temp_dir().join(format!("hboard-h6schema-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("board.db");
    let backup = dir.join("backup.db");
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    store.backup(&backup).unwrap();
    // Tamper a copy: claim a future schema version.
    let backup2 = dir.join("backup-newer.db");
    std::fs::copy(&backup, &backup2).unwrap();
    {
        let conn = rusqlite::Connection::open(&backup2).unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO schema_migrations (version, name, applied_at) VALUES (?1, 'future', 't')",
            rusqlite::params![SCHEMA_VERSION + 1],
        )
        .unwrap();
    }
    let err = hboard_sqlite::restore(&db, &backup2, false).unwrap_err();
    assert!(err.contains("newer"), "refusal names the schema: {err}");
    // A corrupt backup fails integrity_check.
    let backup3 = dir.join("backup-corrupt.db");
    std::fs::copy(&backup, &backup3).unwrap();
    {
        let mut bytes = std::fs::read(&backup3).unwrap();
        // Corrupt the file header (magic string) so the backup cannot open.
        if let Some(head) = bytes.get_mut(..16) {
            for b in head {
                *b ^= 0xFF;
            }
        }
        std::fs::write(&backup3, bytes).unwrap();
    }
    let r = hboard_sqlite::restore(&db, &backup3, false);
    assert!(r.is_err(), "corrupt backup refused");
    let _ = std::fs::remove_dir_all(&dir);
}
