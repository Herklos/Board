#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! S5: the devices database — fresh schema, legacy fixture upgrade, refusal of
//! a newer file, mode 0600, and "only hashes are stored" (the file's bytes
//! contain neither a code nor a token).

use hboard_core::store::devices::{Device, DeviceStore, PairCode};
use hboard_sqlite::devices::{DevicesDb, DEVICES_SCHEMA_VERSION};

fn temp_db(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("hboard-devices-it-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.join("devices.db")
}

#[test]
fn fresh_devices_db_reaches_version_1_and_is_0600() {
    let path = temp_db("fresh");
    let db = DevicesDb::open(path.to_str().unwrap()).unwrap();
    assert_eq!(db.schema_version().unwrap(), DEVICES_SCHEMA_VERSION);
    assert_eq!(DEVICES_SCHEMA_VERSION, 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "devices.db mode {:o}", mode & 0o777);
    }
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn legacy_fixture_upgrades_with_rows_intact() {
    let path = temp_db("legacy");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(include_str!("fixtures/devices_v1.sql"))
            .unwrap();
    }
    let db = DevicesDb::open(path.to_str().unwrap()).unwrap();
    assert_eq!(db.schema_version().unwrap(), 1);
    let dev = db.get_device_by_token_hash("cafe1234").unwrap();
    assert_eq!(dev.unwrap().id, "dev-legacy");
    assert_eq!(db.list_devices().unwrap().len(), 1);
    // The used code is not usable; consuming it fails.
    assert!(!db.consume_pair_code("beef5678", "1700000100").unwrap());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn newer_devices_db_is_refused() {
    let path = temp_db("newer");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(include_str!("fixtures/devices_v1.sql"))
            .unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations VALUES (999, 'future', '');",
        )
        .unwrap();
    }
    let r = DevicesDb::open(path.to_str().unwrap());
    assert!(r.is_err());
    assert!(r
        .err()
        .map_or_default(|e| e.to_string())
        .contains("database_newer_than_binary"));
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn pair_code_consume_is_atomic_and_expiring_and_file_holds_only_hashes() {
    let path = temp_db("codes");
    let db = DevicesDb::open(path.to_str().unwrap()).unwrap();
    let code = "CANARY-CODE-0123456789abcdef";
    let hash = {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(code.as_bytes());
        hex::encode(h.finalize())
    };
    db.create_pair_code(&PairCode {
        code_hash: hash.clone(),
        label: "phone".into(),
        created_at: "1700000000".into(),
        expires_at: "1700000300".into(),
        used_at: None,
    })
    .unwrap();
    // Valid at 299 s, refused at 300 s (injected clock is the caller's).
    assert!(db.pair_code_usable(&hash, "1700000299").unwrap());
    assert!(!db.pair_code_usable(&hash, "1700000300").unwrap());
    assert!(db.consume_pair_code(&hash, "1700000299").unwrap());
    // Second consume: exactly one row changed the first time only.
    assert!(!db.consume_pair_code(&hash, "1700000299").unwrap());
    // The file's bytes contain neither the code nor a raw token.
    let bytes = std::fs::read(&path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains(code), "devices.db contains the raw code");
    assert!(
        !text.contains("CANARY-TOKEN"),
        "devices.db contains a raw token"
    );
    // Device round trip: create with a hash, find by hash, revoke, gone.
    let tok = "CANARY-TOKEN-device-0011";
    let thash = {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(tok.as_bytes());
        hex::encode(h.finalize())
    };
    db.create_device(&Device {
        id: "dev-1".into(),
        label: "phone".into(),
        token_hash: thash.clone(),
        created_at: "1700000000".into(),
        last_seen: None,
        revoked_at: None,
    })
    .unwrap();
    assert!(db.get_device_by_token_hash(&thash).unwrap().is_some());
    assert!(db.revoke_device("dev-1", "1700000400").unwrap());
    assert!(db.get_device_by_token_hash(&thash).unwrap().is_none());
    assert_eq!(db.list_devices().unwrap().len(), 1);
    assert!(db
        .list_devices()
        .unwrap()
        .first()
        .expect("one device")
        .revoked_at
        .is_some());
    db.touch_device("dev-1", "1700000500").unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains(tok), "devices.db contains the raw token");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
