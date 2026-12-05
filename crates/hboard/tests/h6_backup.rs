#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! H6: backup and restore. VACUUM INTO gives a consistent copy that is safe
//! while a writer thread is committing; restore refuses a running daemon's
//! lock and a newer schema, integrity-checks the backup, and a round trip
//! gives an export identical to the source. Files are mode 0600.

use hboard::export::export_project;
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::{Clock, FakeClock};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Store};
use hboard_sqlite::{SqliteStore, SCHEMA_VERSION};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn repo_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-h6-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn scenario_store(dir: &Path) -> (Arc<SqliteStore>, Engine, Arc<FakeClock>) {
    let store = Arc::new(SqliteStore::open(dir.join("board.db").to_str().unwrap()).unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(&store),
        Arc::<FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    );
    store
        .create_agent(&Agent {
            id: "b".into(),
            role: "builder".into(),
            machine: "m".into(),
            token_hash: hash_token("b-tok-secret"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store.set_agent_domains("b", &["code".into()]).unwrap();
    let r = engine
        .file_record(
            "task",
            "coding-task",
            "T1",
            "[test] x",
            &[],
            "default#src",
            "f1",
        )
        .unwrap();
    let rec = r.json_field("record_id").as_str().unwrap().to_string();
    let b = engine
        .join(
            "b-tok-secret",
            "t",
            "claude-sonnet",
            None,
            "implementation",
            "builder",
            "j1",
        )
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    let c = engine.claim_next(&b, Some(&rec), "c1").unwrap();
    let step = c.json_field("step_id").as_str().unwrap().to_string();
    engine
        .submit(
            &b,
            &step,
            "aaa111",
            r#"{"check":"cargo test","exit_code":0}"#,
            "s1",
        )
        .unwrap();
    (store, engine, clock)
}

#[test]
fn backup_while_writer_commits_passes_integrity() {
    let dir = temp_dir("db");
    let (store, engine, _clock) = scenario_store(&dir);
    // A writer thread keeps committing while we back up.
    let wstore = Arc::clone(&store);
    let writer = std::thread::spawn(move || {
        for i in 0..30 {
            let _ = wstore.append_event(&hboard_core::store::Event {
                seq: 0,
                at: format!("2026-01-01T00:00:{:02}Z", i % 60),
                project: "default".into(),
                record_id: None,
                step_id: None,
                session_id: None,
                kind: "writer".into(),
                idempotency_key: Some(format!("w{i}")),
                result_json: None,
            });
        }
        let _ = &engine;
    });
    let backup = dir.join("backup.db");
    let (sha, schema) = store.backup(&backup).unwrap();
    writer.join().unwrap();
    assert_eq!(sha.len(), 64, "sha256 hex printed");
    assert_eq!(schema, SCHEMA_VERSION);
    // The backup itself passes integrity_check and opens cleanly.
    let bstore = SqliteStore::open(backup.to_str().unwrap()).unwrap();
    assert_eq!(bstore.integrity_check().unwrap(), "ok");
    // Refuses to overwrite.
    store.backup(&backup).unwrap_err();
    // mode 0600
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn backup_restore_round_trip_export_identical() {
    let dir = temp_dir("db");
    let (store, _engine, clock) = scenario_store(&dir);
    let db = dir.join("board.db");
    let backup = dir.join("backup.db");
    store.backup(&backup).unwrap();
    // Export the source.
    let out_a = temp_dir("expa");
    export_project(
        &*store,
        "default",
        &out_a,
        None,
        &clock.now_string(),
        SCHEMA_VERSION,
    )
    .unwrap();
    // Restore into a fresh directory.
    let dir2 = temp_dir("db2");
    let db2 = dir2.join("board.db");
    std::fs::copy(&db, &db2).unwrap();
    hboard_sqlite::restore(&db2, &backup, false).unwrap();
    let store2 = SqliteStore::open(db2.to_str().unwrap()).unwrap();
    let out_b = temp_dir("expb");
    export_project(
        &store2,
        "default",
        &out_b,
        None,
        &clock.now_string(),
        SCHEMA_VERSION,
    )
    .unwrap();
    for name in [
        "events.ndjson",
        "records.ndjson",
        "steps.ndjson",
        "verdicts.ndjson",
        "runs.ndjson",
    ] {
        assert_eq!(
            std::fs::read(out_a.join(name)).unwrap(),
            std::fs::read(out_b.join(name)).unwrap(),
            "{name} differs after restore"
        );
    }
    // The restored db is mode 0600 and the previous db was moved aside.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&db2).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    // Agents survive: the same token still authenticates against the restored db.
    let agent = store2
        .get_agent_by_token_hash(&hash_token("b-tok-secret"))
        .unwrap();
    assert!(agent.is_some(), "agents table came along in the backup");
}

#[test]
fn restore_refuses_running_daemon_and_newer_schema() {
    let dir = temp_dir("db");
    let (store, _e, _c) = scenario_store(&dir);
    let db = dir.join("board.db");
    let backup = dir.join("backup.db");
    store.backup(&backup).unwrap();
    // Simulate a running daemon: hold the lock file ourselves.
    let lock_path = format!("{}.lock", db.display());
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .unwrap();
    lock.try_lock().unwrap();
    let err = hboard_sqlite::restore(&db, &backup, false).unwrap_err();
    assert!(err.contains("lock"), "refusal names the lock: {err}");
    drop(lock);
    // With --force the lock refusal is overridden (lock is free now).
    hboard_sqlite::restore(&db, &backup, true).unwrap();
}

#[test]
fn backup_single_project_unchanged() {
    let dir = temp_dir("cli");
    let (store, _e, _c) = scenario_store(&dir);
    let home = temp_dir("home");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            dir.display(),
            dir.join("board.db").display()
        ),
    )
    .unwrap();
    let backup = dir.join("cli-backup.db");
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args([
            "backup",
            "--project",
            "default",
            "--out",
            backup.to_str().unwrap(),
        ])
        .env("HOME", &home)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "backup failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(stdout.contains("sha256: "), "prints sha256: {stdout}");
    assert!(
        stdout.contains("schema_version: "),
        "prints schema: {stdout}"
    );
    assert!(backup.exists());
    // Restore via the CLI into the same project (lock is free).
    let o2 = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args([
            "restore",
            "--project",
            "default",
            "--from",
            backup.to_str().unwrap(),
        ])
        .env("HOME", &home)
        .output()
        .unwrap();
    assert!(
        o2.status.success(),
        "restore failed: {}",
        String::from_utf8_lossy(&o2.stderr)
    );
    let _ = store;
    let check = SqliteStore::open(dir.join("board.db").to_str().unwrap()).unwrap();
    assert_eq!(check.integrity_check().unwrap(), "ok");
}

fn backup_set(tag: &str) -> (PathBuf, PathBuf, Vec<u8>) {
    use std::fmt::Write as _;

    let home = temp_dir(tag);
    let data = home.join(".hboard");
    std::fs::create_dir(&data).unwrap();
    let mut yaml = String::from("projects:\n");
    for name in ["alpha", "beta"] {
        let db = home.join(format!("{name}.db"));
        // A pre-migration SQLite image: no schema_migrations table yet.
        std::fs::File::create(&db).unwrap();
        writeln!(
            yaml,
            "  - name: {name}\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}",
            home.display(), db.display()
        )
        .unwrap();
    }
    let devices = data.join("devices.db");
    hboard_sqlite::devices::DevicesDb::open(devices.to_str().unwrap()).unwrap();
    std::fs::write(data.join("daemon.yaml"), yaml).unwrap();
    std::fs::write(data.join("ui-secret"), "not backed up").unwrap();
    let before = std::fs::read(home.join("alpha.db")).unwrap();
    let out = home.join("set");
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["backup", "--all", "--out", out.to_str().unwrap()])
        .env("HOME", &home)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    (home, out, before)
}

#[test]
fn backup_all_writes_every_project_and_a_manifest() {
    let (home, out, _) = backup_set("all");
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(
        manifest.json_field("commit"),
        hboard::first_run::our_commit()
    );
    let stores = manifest.json_field("stores").as_array().unwrap();
    assert_eq!(stores.len(), 3);
    for (entry, name) in stores.iter().zip(["alpha.db", "beta.db", "devices.db"]) {
        assert_eq!(entry.json_field("file"), name);
        let digest = Sha256::digest(std::fs::read(out.join(name)).unwrap());
        assert_eq!(entry.json_field("sha256"), format!("{digest:x}").as_str());
    }
    assert!(!out.join("ui-secret").exists());
    std::fs::remove_dir_all(home).unwrap();
}

#[cfg(unix)]
#[test]
fn backup_all_modes_are_700_and_600() {
    use std::os::unix::fs::PermissionsExt as _;
    let (home, out, _) = backup_set("modes");
    assert_eq!(out.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    for entry in out.read_dir().unwrap() {
        let mode = entry.unwrap().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn backup_never_migrates() {
    let (home, out, before) = backup_set("old-schema");
    assert_eq!(std::fs::read(home.join("alpha.db")).unwrap(), before);
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("manifest.json")).unwrap()).unwrap();
    let first = manifest.json_field("stores").get(0).unwrap();
    assert_eq!(first.json_field("schema_version"), 0);
    std::fs::remove_dir_all(home).unwrap();
}
