#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! PL-14 and PL-15: backup mirror, retention, targets, and doctor visibility.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use hboard::doctor::{run_doctor, Level};
use hboard::mirror::{
    backup_settings, mirror_warnings, on_sweep, restore_from_mirror, run_mirror, status_text,
    verify_mirror, MirrorRequest, ProjectDb,
};
use hboard_core::config::daemon::{BackupConfig, BackupKeep, BackupTarget};
use hboard_core::store::{Event, Record, Store};
use hboard_sqlite::{inspect_database, SqliteStore};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

const JAN1: i64 = 1_704_067_200;
const JAN2: i64 = 1_704_153_600;
const JAN3: i64 = 1_704_240_000;
const JAN8: i64 = 1_704_672_000;

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "hboard-mirror-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn repo_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let to = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), &to).unwrap();
        }
    }
}

fn git_init(project: &Path) {
    let run = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(project)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    run(&["init", "-q"]);
    run(&["symbolic-ref", "HEAD", "refs/heads/main"]);
    run(&[
        "-c",
        "user.email=t@t",
        "-c",
        "user.name=t",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "init",
    ]);
}

fn backup_with(targets: Vec<BackupTarget>, keep: BackupKeep, include: &[&str]) -> BackupConfig {
    BackupConfig {
        targets,
        schedule: None,
        tail_every_minutes: 0,
        keep,
        include: include.iter().map(|item| (*item).to_string()).collect(),
    }
}

fn keep_default() -> BackupKeep {
    BackupKeep {
        daily: 7,
        weekly: 4,
    }
}

fn dir_target(name: &str, path: &Path) -> BackupTarget {
    BackupTarget {
        name: name.to_string(),
        type_name: "dir".into(),
        path: Some(path.display().to_string()),
        argv: Vec::new(),
    }
}

struct Home {
    root: PathBuf,
    data: PathBuf,
    db: PathBuf,
    token_store: String,
}

fn open_db(dir: &Path) -> (PathBuf, SqliteStore) {
    let db = dir.join("board.db");
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    (db, store)
}

fn request<'a>(
    home: &'a Home,
    backup: &'a BackupConfig,
    projects: &'a [ProjectDb],
    now: i64,
) -> MirrorRequest<'a> {
    MirrorRequest {
        data_dir: &home.data,
        home: &home.root,
        projects,
        backup,
        token_store: &home.token_store,
        now,
    }
}

fn home_for(root: PathBuf, data: PathBuf, db: PathBuf) -> Home {
    let token_store = data.join("tokens.db").display().to_string();
    Home {
        root,
        data,
        db,
        token_store,
    }
}

fn project_of(db: &Path) -> ProjectDb {
    ProjectDb {
        name: "default".into(),
        db_path: db.display().to_string(),
    }
}

fn append_events(store: &SqliteStore, prefix: &str, count: i64) {
    for index in 0..count {
        store
            .append_event(&Event {
                seq: 0,
                at: format!("2024-01-01T00:00:{index:02}Z"),
                project: "default".into(),
                record_id: None,
                step_id: None,
                session_id: None,
                kind: "writer".into(),
                idempotency_key: Some(format!("{prefix}-{index}")),
                result_json: None,
            })
            .unwrap();
    }
}

fn ndjson_rows(path: &Path) -> i64 {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    i64::try_from(text.lines().filter(|line| !line.is_empty()).count()).unwrap()
}

fn newest_set(data: &Path) -> PathBuf {
    let sets = data.join("mirror").join("sets");
    let mut found: Vec<PathBuf> = std::fs::read_dir(&sets)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    found.sort();
    found.pop().unwrap()
}

#[test]
fn snapshot_restores_and_doctor_has_no_integrity_failure() {
    let root = temp_dir("doctor");
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    copy_dir(
        &repo_root().join("examples/hboard"),
        &project.join(".hboard"),
    );
    git_init(&project);
    let db = project.join("board.db");
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    let record = Record {
        id: "default#domains".into(),
        project: "default".into(),
        kind: "task".into(),
        status: "open".into(),
        fields_json: "{}".into(),
        links_json: "[]".into(),
        team: None,
        workflow: None,
        run_id: None,
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "2026-12-05T00:00:00Z".into(),
        updated_at: "2026-12-05T00:00:00Z".into(),
        domains: vec!["code".into(), "ops".into()],
    };
    store.create_record(&record).unwrap();
    drop(store);
    let data = root.join(".hboard");
    std::fs::create_dir_all(&data).unwrap();
    let secret = data.join("ui-secret");
    std::fs::write(&secret, "doctor-test-secret").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let _devices =
        hboard_sqlite::devices::DevicesDb::open(data.join("devices.db").to_str().unwrap()).unwrap();
    let disk = temp_dir("disk");
    let backup = backup_with(
        vec![dir_target("disk", &disk)],
        keep_default(),
        &["projects"],
    );
    let home = home_for(root.clone(), data.clone(), db.clone());
    std::fs::write(
        data.join("daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\nbackup:\n  targets:\n    - name: disk\n      type: dir\n      path: {}\n",
            project.display(),
            db.display(),
            disk.display()
        ),
    )
    .unwrap();
    let projects = vec![project_of(&db)];
    let req = request(&home, &backup, &projects, JAN1);
    run_mirror(&req).unwrap();
    let set = newest_set(&data);
    let export = std::fs::read_to_string(set.join("tail/records.ndjson")).unwrap();
    assert!(
        export.trim_end().ends_with(r#""domains":["code","ops"]}"#),
        "{export}"
    );
    assert!(export.starts_with(r#"{"created_at":"#), "{export}");
    std::fs::remove_file(&db).unwrap();
    restore_from_mirror(&data, "default", "disk", &db, false).unwrap();
    let restored = SqliteStore::open(db.to_str().unwrap()).unwrap();
    assert_eq!(
        restored.get_record(&record.id).unwrap().domains,
        ["code", "ops"]
    );
    drop(restored);
    let checks = run_doctor(&root, None);
    let fails: Vec<_> = checks
        .iter()
        .filter(|check| check.level == Level::Fail)
        .map(|check| check.subject.clone())
        .collect();
    assert!(fails.is_empty(), "doctor failures: {fails:?}");
    assert!(checks
        .iter()
        .any(|check| { check.level == Level::Ok && check.subject.contains("db integrity ok") }));
    assert!(checks
        .iter()
        .any(|check| { check.level == Level::Ok && check.subject.contains("schema version") }));
}

#[test]
fn flipped_byte_is_refused() {
    let root = temp_dir("flip");
    let data = root.join(".hboard");
    std::fs::create_dir_all(&data).unwrap();
    let (db, _store) = open_db(&root);
    let backup = backup_with(Vec::new(), keep_default(), &["projects"]);
    let home = home_for(root.clone(), data.clone(), db.clone());
    let projects = vec![project_of(&db)];
    run_mirror(&request(&home, &backup, &projects, JAN1)).unwrap();
    let set = newest_set(&data);
    let snapshot = set.join("snapshot.db");
    let mut bytes = std::fs::read(&snapshot).unwrap();
    let index = bytes.len() / 2;
    if let Some(byte) = bytes.get_mut(index) {
        *byte ^= 0xff;
    }
    std::fs::write(&snapshot, bytes).unwrap();
    let err = verify_mirror(&data).unwrap_err();
    assert!(
        err.starts_with("backup_hash_mismatch"),
        "refusal code: {err}"
    );
    let restored = root.join("restored.db");
    let err = restore_from_mirror(&data, "default", "local", &restored, false).unwrap_err();
    assert!(
        err.starts_with("backup_hash_mismatch"),
        "restore code: {err}"
    );
}

#[test]
fn restore_refuses_a_database_a_daemon_holds() {
    let root = temp_dir("lock");
    let data = root.join(".hboard");
    std::fs::create_dir_all(&data).unwrap();
    let (db, _store) = open_db(&root);
    let backup = backup_with(Vec::new(), keep_default(), &["projects"]);
    let home = home_for(root, data.clone(), db.clone());
    let projects = vec![project_of(&db)];
    run_mirror(&request(&home, &backup, &projects, JAN1)).unwrap();
    let lock_path = format!("{}.lock", db.display());
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .unwrap();
    lock.try_lock().unwrap();
    let err = restore_from_mirror(&data, "default", "local", &db, false).unwrap_err();
    assert!(err.contains("a daemon holds"), "{err}");
    drop(lock);
}

#[test]
fn retention_keeps_newest_verified_and_the_budget() {
    let root = temp_dir("keep");
    let data = root.join(".hboard");
    std::fs::create_dir_all(&data).unwrap();
    let (db, _store) = open_db(&root);
    let disk = temp_dir("keep-disk");
    let backup = backup_with(
        vec![dir_target("disk", &disk)],
        BackupKeep {
            daily: 1,
            weekly: 1,
        },
        &["projects"],
    );
    let home = home_for(root, data.clone(), db);
    let projects = vec![project_of(&home.db)];
    let stamp = |now: i64| {
        run_mirror(&request(&home, &backup, &projects, now)).unwrap();
    };
    stamp(JAN1);
    verify_mirror(&data).unwrap();
    stamp(JAN2);
    stamp(JAN3);
    stamp(JAN8);
    let names = |dir: &Path| -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let local = names(&data.join("mirror").join("sets"));
    let copied = names(&disk);
    for epoch in [JAN1, JAN8] {
        let needle = format!("{epoch:020}");
        assert!(local.iter().any(|name| name.contains(&needle)), "{local:?}");
        assert!(
            copied.iter().any(|name| name.contains(&needle)),
            "{copied:?}"
        );
    }
    for epoch in [JAN2, JAN3] {
        let needle = format!("{epoch:020}");
        assert!(
            local.iter().all(|name| !name.contains(&needle)),
            "{local:?}"
        );
        assert!(
            copied.iter().all(|name| !name.contains(&needle)),
            "{copied:?}"
        );
    }
}

#[test]
fn failing_command_is_recorded_and_dir_still_succeeds() {
    let root = temp_dir("targets");
    let data = root.join(".hboard");
    std::fs::create_dir_all(&data).unwrap();
    let (db, _store) = open_db(&root);
    let disk = temp_dir("targets-disk");
    let script_dir = temp_dir("dir; echo pwned");
    let script = script_dir.join("copy.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nprintf '%s\\n' \"$1\" > \"$HBOARD_BACKUP_DIR/argv.txt\"\nenv | sort > \"$HBOARD_BACKUP_DIR/env.txt\"\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let argument = "weird; rm -rf $(echo hi)".to_string();
    let backup = backup_with(
        vec![
            dir_target("disk", &disk),
            BackupTarget {
                name: "ship".into(),
                type_name: "command".into(),
                path: None,
                argv: vec![script.display().to_string(), argument.clone()],
            },
            BackupTarget {
                name: "broken".into(),
                type_name: "command".into(),
                path: None,
                argv: vec!["/usr/bin/false".into()],
            },
        ],
        keep_default(),
        &["projects"],
    );
    let home = home_for(root, data.clone(), db.clone());
    let projects = vec![project_of(&db)];
    run_mirror(&request(&home, &backup, &projects, JAN1)).unwrap();
    let set = newest_set(&data);
    let argv = std::fs::read_to_string(set.join("argv.txt")).unwrap();
    assert_eq!(argv.trim(), argument);
    let env = std::fs::read_to_string(set.join("env.txt")).unwrap();
    assert!(env.contains("HBOARD_BACKUP_DIR="), "{env}");
    assert!(!env.contains("HOME="), "{env}");
    assert!(!env.contains("HBOARD_UI_SECRET"), "{env}");
    assert!(!env.contains("CARGO_"), "{env}");
    let status = status_text(&data, &backup, JAN1);
    assert!(status.contains("target disk type dir"));
    assert!(status.contains("last_success"));
    assert!(status.contains(&disk.display().to_string()));
    assert!(status.contains("target broken type command"));
    assert!(status.contains(&format!("last_failure {JAN1}")));
    assert!(!status.contains("/usr/bin/false"), "{status}");
    assert!(!status.contains(&argument), "{status}");
    assert!(
        std::fs::read_dir(&disk).unwrap().next().is_some(),
        "dir target is empty"
    );
    let settings = backup_settings(&data, &backup, JAN1);
    let text = settings.to_string();
    assert!(!text.contains(&disk.display().to_string()), "{text}");
    assert!(!text.contains("/usr/bin/false"), "{text}");
    assert!(!text.contains("argv"), "{text}");
    assert!(
        text.contains("\"type\":\"dir\"") || text.contains("\"type\": \"dir\""),
        "{text}"
    );
}

#[test]
fn snapshot_during_writes_verifies() {
    let root = temp_dir("race");
    let data = root.join(".hboard");
    std::fs::create_dir_all(&data).unwrap();
    let db = root.join("board.db");
    let store = Arc::new(SqliteStore::open(db.to_str().unwrap()).unwrap());
    let writer_store = Arc::clone(&store);
    let writer = std::thread::spawn(move || {
        for index in 0..30 {
            let _ = writer_store.append_event(&Event {
                seq: 0,
                at: format!("2024-01-01T00:00:{index:02}Z"),
                project: "default".into(),
                record_id: None,
                step_id: None,
                session_id: None,
                kind: "writer".into(),
                idempotency_key: Some(format!("w{index}")),
                result_json: None,
            });
        }
    });
    let backup = backup_with(Vec::new(), keep_default(), &["projects"]);
    let home = home_for(root, data.clone(), db.clone());
    let projects = vec![project_of(&db)];
    run_mirror(&request(&home, &backup, &projects, JAN1)).unwrap();
    writer.join().unwrap();
    verify_mirror(&data).unwrap();
    drop(store);
}

#[test]
fn tail_plus_snapshot_matches_live_counts() {
    let root = temp_dir("tail");
    let data = root.join(".hboard");
    std::fs::create_dir_all(&data).unwrap();
    let (db, store) = open_db(&root);
    append_events(&store, "base", 3);
    let mut backup = backup_with(Vec::new(), keep_default(), &["projects"]);
    backup.schedule = Some("0 3 * * *".into());
    backup.tail_every_minutes = 1;
    let home = home_for(root, data.clone(), db.clone());
    let projects = vec![project_of(&db)];
    on_sweep(&request(&home, &backup, &projects, JAN1)).unwrap();
    let sets = data.join("mirror").join("sets");
    let staged = if sets.exists() {
        std::fs::read_dir(&sets).unwrap().count()
    } else {
        0
    };
    assert_eq!(staged, 0, "the first sweeper pass must not snapshot");
    run_mirror(&request(&home, &backup, &projects, JAN1)).unwrap();
    append_events(&store, "tail", 2);
    on_sweep(&request(&home, &backup, &projects, JAN1 + 120)).unwrap();
    let set = newest_set(&data);
    let snapshot = inspect_database(&set.join("snapshot.db")).unwrap();
    let live = inspect_database(&db).unwrap();
    let tail_events = ndjson_rows(&set.join("tail").join("events.ndjson"));
    let snapshot_events = snapshot.counts.get("events").copied().unwrap();
    let live_events = live.counts.get("events").copied().unwrap();
    assert_eq!(snapshot_events + tail_events, live_events);
    assert_eq!(tail_events, 2);
    for (table, count) in &live.counts {
        if table == "events" {
            continue;
        }
        assert_eq!(snapshot.counts.get(table), Some(count), "{table}");
    }
    drop(store);
}

#[test]
fn devices_and_tokens_are_opt_in_and_the_ui_secret_is_absent() {
    let root = temp_dir("include");
    let data = root.join(".hboard");
    std::fs::create_dir_all(&data).unwrap();
    let (db, _store) = open_db(&root);
    std::fs::write(data.join("devices.db"), b"device-rows").unwrap();
    std::fs::write(data.join("tokens.db"), b"token-rows").unwrap();
    std::fs::write(data.join("ui-secret"), b"ui-secret-value").unwrap();
    let excluded = backup_with(Vec::new(), keep_default(), &["projects"]);
    let home = home_for(root.clone(), data.clone(), db.clone());
    let projects = vec![project_of(&db)];
    run_mirror(&request(&home, &excluded, &projects, JAN1)).unwrap();
    let plain = newest_set(&data);
    assert!(!plain.join("devices.db").exists());
    assert!(!plain.join("tokens.db").exists());
    assert!(!plain.join("ui-secret").exists());
    let included = backup_with(
        Vec::new(),
        keep_default(),
        &["projects", "devices", "tokens"],
    );
    run_mirror(&request(&home, &included, &projects, JAN2)).unwrap();
    let opted = newest_set(&data);
    assert_eq!(
        std::fs::read(opted.join("devices.db")).unwrap(),
        b"device-rows"
    );
    assert_eq!(
        std::fs::read(opted.join("tokens.db")).unwrap(),
        b"token-rows"
    );
    assert!(!opted.join("ui-secret").exists());
    let secret_store = backup_with(Vec::new(), keep_default(), &["tokens"]);
    let mut secret_home = home_for(root, data.clone(), db);
    secret_home.token_store = data.join("ui-secret").display().to_string();
    run_mirror(&request(&secret_home, &secret_store, &projects, JAN3)).unwrap();
    let blocked = newest_set(&data);
    assert!(!blocked.join("ui-secret").exists());
    assert!(!blocked.join("tokens.db").exists());
}

#[test]
fn doctor_warns_when_the_verified_set_is_old_and_lists_adapter_capabilities() {
    let root = temp_dir("stale");
    let project = root.join("project");
    std::fs::create_dir_all(project.join(".hboard")).unwrap();
    copy_dir(
        &repo_root().join("examples/hboard"),
        &project.join(".hboard"),
    );
    git_init(&project);
    let db = project.join("board.db");
    let _store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    let data = root.join(".hboard");
    std::fs::create_dir_all(&data).unwrap();
    let disk = temp_dir("stale-disk");
    std::fs::write(
        data.join("daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\nbackup:\n  schedule: \"0 3 * * *\"\n  targets:\n    - name: disk\n      type: dir\n      path: {}\n",
            project.display(),
            db.display(),
            disk.display()
        ),
    )
    .unwrap();
    let backup = BackupConfig {
        targets: vec![dir_target("disk", &disk)],
        schedule: Some("0 3 * * *".into()),
        tail_every_minutes: 0,
        keep: keep_default(),
        include: vec!["projects".into()],
    };
    let home = home_for(root.clone(), data.clone(), db.clone());
    let projects = vec![project_of(&db)];
    let checks = run_doctor(&root, None);
    assert!(checks
        .iter()
        .any(|check| { check.level == Level::Warn && check.subject == "no verified backup set" }));
    assert!(checks.iter().any(|check| {
        check.level == Level::Info && check.subject.starts_with("adapter sqlite capabilities:")
    }));
    run_mirror(&request(&home, &backup, &projects, JAN1)).unwrap();
    verify_mirror(&data).unwrap();
    let warnings = mirror_warnings(&data, &backup, JAN8);
    assert!(warnings
        .iter()
        .any(|(subject, _)| subject.contains("older than twice the snapshot schedule")));
    let checks = run_doctor(&root, None);
    assert!(checks.iter().any(|check| {
        check.level == Level::Warn
            && check
                .subject
                .contains("older than twice the snapshot schedule")
    }));
}

#[test]
fn mirror_commands_parse() {
    use clap::Parser;
    let status = hboard::cli::Cli::try_parse_from(["hboard", "mirror", "status"]).unwrap();
    assert!(matches!(
        status.command,
        Some(hboard::cli::Commands::Mirror {
            action: hboard::cli::MirrorAction::Status
        })
    ));
    let restore = hboard::cli::Cli::try_parse_from([
        "hboard",
        "restore",
        "--project",
        "default",
        "--from-mirror",
        "disk",
    ])
    .unwrap();
    match restore.command {
        Some(hboard::cli::Commands::Restore {
            from, from_mirror, ..
        }) => {
            assert!(from.is_none());
            assert_eq!(from_mirror.as_deref(), Some("disk"));
        }
        other => panic!("unexpected command: {other:?}"),
    }
}
