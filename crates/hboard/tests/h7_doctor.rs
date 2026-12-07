#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! H7: hboard doctor. One test per check, each seeding exactly that fault
//! in a throwaway HOME; plus real-binary exit-code tests.

use hboard::doctor::{exit_code, run_doctor, Level};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::{format_epoch, FakeClock};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Approval, Hold, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-h7-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let to = dst.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
}

fn git(project: &Path, branch: &str) {
    let run = |args: &[&str]| {
        let o = std::process::Command::new("git")
            .args(args)
            .current_dir(project)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&o.stderr)
        );
    };
    run(&["init", "-q"]);
    run(&["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")]);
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

/// A complete, healthy HOME: daemon.yaml (loopback), a git project with
/// examples/hboard as its .hboard/, a 0600 ui-secret and a created db.
fn make_home(tag: &str, listen: &str) -> (PathBuf, PathBuf) {
    let home = temp_dir(tag);
    let project = home.join("project");
    std::fs::create_dir_all(&project).unwrap();
    copy_dir(
        &repo_root().join("examples/hboard"),
        &project.join(".hboard"),
    );
    git(&project, "main");
    let db_path = project.join("board.db");
    let daemon_yaml = format!(
        "listen: {listen}\napproval_reminder_hours: 24\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
        project.display(),
        db_path.display()
    );
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(home.join(".hboard/daemon.yaml"), daemon_yaml).unwrap();
    // ui-secret, mode 0600 (as the daemon creates it).
    let secret = home.join(".hboard/ui-secret");
    std::fs::write(&secret, "doctor-test-secret").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    // Create the db (open() migrates and tightens the mode to 0600).
    let _store = SqliteStore::open(db_path.to_str().unwrap()).unwrap();
    // S5: devices.db, mode 0600 (as the daemon creates it on first start).
    let _devices =
        hboard_sqlite::devices::DevicesDb::open(home.join(".hboard/devices.db").to_str().unwrap())
            .unwrap();
    (home, project)
}

fn lines(checks: &[hboard::doctor::Check]) -> Vec<String> {
    checks.iter().map(hboard::doctor::Check::line).collect()
}

fn has(checks: &[hboard::doctor::Check], level: &Level, needle: &str) -> bool {
    checks
        .iter()
        .any(|c| c.level == *level && c.subject.contains(needle))
}

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

/// Engine scenario: one builder agent, one filed record, one leased step.
fn scenario(home: &Path, project: &Path) -> (Arc<SqliteStore>, Engine, String, String) {
    let store = Arc::new(SqliteStore::open(project.join("board.db").to_str().unwrap()).unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(&project.join(".hboard")).unwrap();
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        clock,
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
            project: "default".into(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store
        .set_agent_domains(
            "b",
            std::slice::from_ref(&engine.config.board.domains.default_domain),
        )
        .unwrap();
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
    let sid = engine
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
    let step = engine
        .claim_next(&sid, Some(&rec), "c1")
        .unwrap()
        .json_field("step_id")
        .as_str()
        .unwrap()
        .to_string();
    let _ = home;
    (store, engine, rec, step)
}

#[test]
fn doctor_clean_project_has_no_failures() {
    let (home, _project) = make_home("clean", "127.0.0.1:0");
    let checks = run_doctor(&home, None);
    let ls = lines(&checks);
    assert!(
        !ls.iter().any(|l| l.starts_with("fail")),
        "unexpected fail: {ls:?}"
    );
    assert!(has(&checks, &Level::Ok, "daemon.yaml parses"));
    assert!(has(&checks, &Level::Ok, "loopback"));
    assert!(has(&checks, &Level::Ok, "ui-secret mode"));
    assert!(has(&checks, &Level::Ok, ".hboard validates"));
    assert!(has(&checks, &Level::Ok, "db integrity ok"));
    assert!(has(&checks, &Level::Ok, "schema version"));
    assert!(has(&checks, &Level::Ok, "no stale leases"));
    assert!(has(&checks, &Level::Ok, "no orphan steps or verdicts"));
    assert!(has(&checks, &Level::Ok, "no holds"));
    assert!(has(&checks, &Level::Ok, "no long-pending approvals"));
    assert!(has(&checks, &Level::Ok, "db mode"));
    assert!(has(&checks, &Level::Ok, "git repository"));
    assert!(has(&checks, &Level::Ok, "trunk branch 'main'"));
    // Every warn/fail line carries a remedy.
    for c in &checks {
        if c.level == Level::Warn || c.level == Level::Fail {
            assert!(!c.remedy.is_empty(), "no remedy on: {}", c.line());
        }
    }
}

#[test]
fn doctor_bad_daemon_yaml_fails() {
    let (home, _p) = make_home("badyaml", "127.0.0.1:0");
    std::fs::write(home.join(".hboard/daemon.yaml"), "listen: [broken\n").unwrap();
    let checks = run_doctor(&home, None);
    assert!(has(&checks, &Level::Fail, "daemon.yaml parses"));
    assert_eq!(exit_code(&checks), 2);
}

#[test]
fn doctor_warns_about_unclassified_roles() {
    let (home, project) = make_home("unclassified", "127.0.0.1:0");
    let roles = project.join(".hboard/roles.yaml");
    let mut contents: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(&roles).unwrap()).unwrap();
    assert!(contents
        .get_mut("roles")
        .and_then(|roles| roles.get_mut("planner"))
        .and_then(serde_yaml::Value::as_mapping_mut)
        .and_then(|planner| planner.remove("class"))
        .is_some());
    std::fs::write(&roles, serde_yaml::to_string(&contents).unwrap()).unwrap();

    let checks = run_doctor(&home, None);
    assert!(has(&checks, &Level::Ok, ".hboard validates"));
    assert!(has(&checks, &Level::Warn, "role planner has no class"));
    assert!(!has(&checks, &Level::Warn, "role builder has no class"));
}

#[test]
fn doctor_non_loopback_listen_warns() {
    // S4: 0.0.0.0 without listen_all_interfaces is now a hard refusal
    // (E-CFG-043 listen_not_private), so doctor fails on it — stricter than
    // the old warn-only check. Assertion changed in S4 (Deviations).
    let (home, _p) = make_home("wildcard", "0.0.0.0:7878");
    let checks = run_doctor(&home, None);
    assert!(has(&checks, &Level::Warn, "not loopback"));
    assert!(has(&checks, &Level::Fail, "listen"));
    assert!(checks
        .iter()
        .any(|c| c.line().contains("listen_not_private")));
    assert_eq!(exit_code(&checks), 2);
    // With the flag the listen is allowed (warn only, as before).
    let (home2, _p2) = make_home("wildcard-flag", "0.0.0.0:7878");
    std::fs::write(
        home2.join(".hboard/daemon.yaml"),
        format!(
            "listen: 0.0.0.0:7878\nlisten_all_interfaces: true\napproval_reminder_hours: 24\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            home2.join("project").display(),
            home2.join("project/board.db").display()
        ),
    )
    .unwrap();
    let checks2 = run_doctor(&home2, None);
    assert!(has(&checks2, &Level::Warn, "not loopback"));
    assert!(!checks2.iter().any(|c| c.level == Level::Fail));
    assert_eq!(exit_code(&checks2), 1);
    // S4: non-loopback listen without public_url gets the public_url warning.
    assert!(checks2
        .iter()
        .any(|c| c.line().contains("public_url is not set")));
}

#[test]
fn doctor_wildcard_listen_without_public_url_warns() {
    // W3-3: a wildcard listen with no public_url means `hboard up` cannot
    // print a usable address; doctor must say so.
    let (home, _p) = make_home("wild-nopub", "0.0.0.0:7878");
    let checks = run_doctor(&home, None);
    assert!(
        has(
            &checks,
            &Level::Warn,
            "wildcard address and public_url is not set"
        ),
        "{:?}",
        checks
            .iter()
            .map(hboard::doctor::Check::line)
            .collect::<Vec<_>>()
    );
    // With public_url set, no such warning.
    let (home2, _p2) = make_home("wild-pub", "0.0.0.0:7878");
    let yaml = std::fs::read_to_string(home2.join(".hboard/daemon.yaml")).unwrap();
    std::fs::write(
        home2.join(".hboard/daemon.yaml"),
        format!("public_url: https://host.tailnet.ts.net\n{yaml}"),
    )
    .unwrap();
    let checks2 = run_doctor(&home2, None);
    assert!(!checks2
        .iter()
        .any(|c| c.subject.contains("wildcard address and public_url")));
}

#[test]
fn doctor_ui_secret_mode_fails() {
    let (home, _p) = make_home("secretmode", "127.0.0.1:0");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            home.join(".hboard/ui-secret"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
    }
    let checks = run_doctor(&home, None);
    assert!(has(&checks, &Level::Fail, "ui-secret mode"));
    assert_eq!(exit_code(&checks), 2);
}

#[test]
fn doctor_missing_ui_secret_warns() {
    let (home, _p) = make_home("nosecret", "127.0.0.1:0");
    std::fs::remove_file(home.join(".hboard/ui-secret")).unwrap();
    let checks = run_doctor(&home, None);
    assert!(has(&checks, &Level::Warn, "ui-secret missing"));
    assert!(!checks.iter().any(|c| c.level == Level::Fail));
}

#[test]
fn doctor_db_mode_fails() {
    let (home, project) = make_home("dbmode", "127.0.0.1:0");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            project.join("board.db"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
    }
    let checks = run_doctor(&home, None);
    assert!(has(&checks, &Level::Fail, "db mode"));
    assert_eq!(exit_code(&checks), 2);
}

#[test]
fn doctor_invalid_project_config_fails() {
    let (home, project) = make_home("badcfg", "127.0.0.1:0");
    // Duplicate step name in the shipped workflow breaks the validator.
    let wf = project.join(".hboard/workflows/coding-task.yaml");
    std::fs::write(
        &wf,
        "name: coding-task\napplies_to: task\nflow:\n  - step: builder.implement\n  - step: builder.implement\n  - gate: human.approve\n",
    )
    .unwrap();
    let checks = run_doctor(&home, None);
    assert!(
        checks.iter().any(|c| c.level == Level::Fail
            && c.subject.starts_with("project default:")
            && c.subject.contains("E-CFG-015")),
        "expected a config fail, got: {:?}",
        lines(&checks)
    );
    assert_eq!(exit_code(&checks), 2);
}

#[test]
fn doctor_stale_lease_warns() {
    let (home, project) = make_home("stale", "127.0.0.1:0");
    let (_store, _engine, _rec, step) = scenario(&home, &project);
    // The claim was made at FakeClock 2023; real now (2026) is past expiry.
    let checks = run_doctor(&home, None);
    assert!(
        has(&checks, &Level::Warn, "lease(s) past expiry"),
        "step {step}: {:?}",
        lines(&checks)
    );
    assert!(!checks.iter().any(|c| c.level == Level::Fail));
}

#[test]
fn doctor_hold_warns_with_reason() {
    let (home, project) = make_home("hold", "127.0.0.1:0");
    let (store, _e, rec, _step) = scenario(&home, &project);
    store
        .set_hold(&Hold {
            target: rec,
            reason: "waiting on the owner".into(),
            who: "owner".into(),
            since: format_epoch(1_700_000_000),
        })
        .unwrap();
    let checks = run_doctor(&home, None);
    assert!(has(&checks, &Level::Warn, "hold on"));
    let line = checks
        .iter()
        .find(|c| c.subject.contains("hold on"))
        .unwrap();
    assert!(
        line.remedy.contains("waiting on the owner"),
        "{}",
        line.line()
    );
}

#[test]
fn doctor_long_pending_approval_warns() {
    let (home, project) = make_home("appr", "127.0.0.1:0");
    let (store, _e, _rec, step) = scenario(&home, &project);
    // Age the step's last activity past approval_reminder_hours (24h).
    let mut s = store.get_step(&step).unwrap();
    s.last_activity_at = Some(format_epoch(1_700_000_000));
    store.update_step(&s).unwrap();
    store
        .create_approval(&Approval {
            id: "ap1".into(),
            step_id: step.clone(),
            summary: "spec change".into(),
            summary_hash: "abc".into(),
            state: "pending".into(),
            decided_by: None,
            decided_at: None,
            note: None,
            created_at: None,
        })
        .unwrap();
    let checks = run_doctor(&home, None);
    assert!(
        has(&checks, &Level::Warn, "pending over 24h"),
        "step {step}: {:?}",
        lines(&checks)
    );
}

#[test]
fn doctor_missing_trunk_warns() {
    let home = temp_dir("trunk");
    let project = home.join("project");
    std::fs::create_dir_all(&project).unwrap();
    copy_dir(
        &repo_root().join("examples/hboard"),
        &project.join(".hboard"),
    );
    git(&project, "master"); // daemon expects trunk main
    let db_path = project.join("board.db");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            db_path.display()
        ),
    )
    .unwrap();
    let _ = SqliteStore::open(db_path.to_str().unwrap()).unwrap();
    let checks = run_doctor(&home, None);
    assert!(has(&checks, &Level::Warn, "trunk branch 'main' missing"));
    assert!(!checks.iter().any(|c| c.level == Level::Fail));
}

#[test]
fn doctor_not_a_git_repo_warns() {
    let home = temp_dir("nogit");
    let project = home.join("project");
    std::fs::create_dir_all(&project).unwrap();
    copy_dir(
        &repo_root().join("examples/hboard"),
        &project.join(".hboard"),
    );
    let db_path = project.join("board.db");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            db_path.display()
        ),
    )
    .unwrap();
    let _ = SqliteStore::open(db_path.to_str().unwrap()).unwrap();
    let checks = run_doctor(&home, None);
    assert!(has(&checks, &Level::Warn, "not a git repository"));
    assert!(!checks.iter().any(|c| c.level == Level::Fail));
}

#[test]
fn doctor_unknown_project_fails() {
    let (home, _p) = make_home("noproj", "127.0.0.1:0");
    let checks = run_doctor(&home, Some("nope"));
    assert!(has(&checks, &Level::Fail, "project 'nope'"));
    assert_eq!(exit_code(&checks), 2);
}

fn spawn_doctor(home: &Path, extra: &[&str]) -> std::process::Output {
    let bindir = PathBuf::from(env!("CARGO_BIN_EXE_hboard"))
        .parent()
        .unwrap()
        .to_path_buf();
    let path = std::env::var("PATH").unwrap_or_default();
    std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("doctor")
        .args(extra)
        .env("HOME", home)
        .env("PATH", format!("{}:{}", bindir.display(), path))
        .output()
        .unwrap()
}

#[test]
fn doctor_binary_clean_except_for_placeholder_warning() {
    let (home, _p) = make_home("binok", "127.0.0.1:0");
    let out = spawn_doctor(&home, &[]);
    assert_eq!(
        out.status.code(),
        Some(i32::from(env!("HB_APP_SOURCE") == "placeholder")),
        "exit {:?}: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("\nfail ") && !stdout.starts_with("fail "),
        "{stdout}"
    );
    assert!(stdout.contains("ok daemon.yaml parses"), "{stdout}");
}

#[test]
fn doctor_binary_json_and_bad_yaml_exit_2() {
    let (home, _p) = make_home("binjson", "127.0.0.1:0");
    let out = spawn_doctor(&home, &["--json"]);
    assert_eq!(
        out.status.code(),
        Some(i32::from(env!("HB_APP_SOURCE") == "placeholder")),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let arr = v.as_array().unwrap();
    assert!(arr.len() > 10);
    assert!(arr
        .iter()
        .all(|c| c.json_field("level").is_string() && c.json_field("subject").is_string()));

    std::fs::write(home.join(".hboard/daemon.yaml"), "nope: [").unwrap();
    let out = spawn_doctor(&home, &[]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("fail daemon.yaml parses"));
}

#[test]
fn doctor_reports_pre_migration_backup_as_info() {
    // W4-2: a pre-v<N>.bak next to the project database is an info row.
    let (home, project) = make_home("bakinfo", "127.0.0.1:0");
    let db = project.join("board.db");
    let bak = std::path::PathBuf::from(format!("{}.pre-v5.bak", db.display()));
    std::fs::write(&bak, "x").unwrap();
    let checks = run_doctor(&home, None);
    assert!(
        has(&checks, &Level::Info, "pre-v5.bak"),
        "info row missing: {:?}",
        lines(&checks)
    );
}

#[test]
fn doctor_reports_missing_identity_membership_without_credentials() {
    let (home, project) = make_home("identity", "127.0.0.1:0");
    let path = home.join(".hboard/daemon.yaml");
    let original = std::fs::read_to_string(&path).unwrap();
    let config = format!(
        "{original}  - name: beta\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
        project.display(), project.join("beta.db").display()
    );
    std::fs::write(&path, config).unwrap();
    let a = SqliteStore::open(project.join("board.db").to_str().unwrap()).unwrap();
    let b = SqliteStore::open(project.join("beta.db").to_str().unwrap()).unwrap();
    let stores: [(&str, &dyn Store); 2] = [("default", &a), ("beta", &b)];
    let memberships = [
        ("default".into(), "builder".into()),
        ("beta".into(), "reviewer".into()),
    ]
    .into();
    let token =
        hboard::tokens::create_identity(&stores, "shared", &memberships, "2023-11-14T22:13:20Z")
            .unwrap();
    let hash = hash_token(&token);
    assert!(!has(
        &run_doctor(&home, None),
        &Level::Warn,
        "incomplete identity"
    ));
    assert!(b.revoke_agent_hash(&hash, "2023-11-14T22:13:21Z").unwrap());
    let checks = run_doctor(&home, Some("default"));
    assert!(has(
        &checks,
        &Level::Warn,
        "incomplete identity 'shared': project 'beta'"
    ));
    for line in lines(&checks) {
        assert!(!line.contains(&token) && !line.contains(&hash));
    }
    drop((a, b));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn doctor_warns_about_missing_inherited_source() {
    let (home, _) = make_home("inherit-missing", "127.0.0.1:0");
    let path = home.join(".hboard/daemon.yaml");
    let mut yaml = std::fs::read_to_string(&path).unwrap();
    yaml.push_str("    inherits:\n      - from: org\n        kinds: [persona]\n");
    std::fs::write(&path, yaml).unwrap();
    let checks = run_doctor(&home, None);
    assert!(has(
        &checks,
        &Level::Warn,
        "inherited source org is unavailable"
    ));
    assert!(has(&checks, &Level::Info, "0 canon snapshots (0 bytes)"));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn doctor_warns_above_canon_snapshot_byte_limit() {
    let (home, project) = make_home("canon-size", "127.0.0.1:0");
    let store = SqliteStore::open(project.join("board.db").to_str().unwrap()).unwrap();
    store
        .append_event(&hboard_core::store::Event {
            seq: 0,
            at: format_epoch(1),
            project: "default".into(),
            record_id: None,
            step_id: None,
            session_id: None,
            kind: "freeze".into(),
            idempotency_key: None,
            result_json: Some(format!(
                r#"{{"canon":{{"fixture":"{}"}}}}"#,
                "x".repeat(64 * 1024 * 1024)
            )),
        })
        .unwrap();
    let checks = run_doctor(&home, None);
    assert!(has(&checks, &Level::Warn, "1 canon snapshots"));
    std::fs::remove_dir_all(home).unwrap();
}

/// WO-31: write the hook configuration `hboard enroll` writes for builder.
fn enroll_builder_hooks(project: &Path) {
    let hb = project.join(".hboard");
    let board = BoardConfig::load(&hb).unwrap();
    hboard::grants::write_harness_files(
        "builder",
        board.roles.roles.get("builder").expect("builder role"),
        "claude-code",
        &hb.join("harness"),
    )
    .unwrap();
}

/// The real binary under a PATH this test controls. Returns exit code and stdout.
fn doctor_on_path(home: &Path, path: &str) -> (Option<i32>, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("doctor")
        .env("HOME", home)
        .env("PATH", path)
        .env_remove("CODEX_HOME")
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn bin_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_hboard"))
        .canonicalize()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

const HOOK_LINE: &str = "project default: role builder hook PATH";

#[test]
fn doctor_hook_path_resolves_to_the_running_binary() {
    let (home, project) = make_home("hook-same", "127.0.0.1:0");
    enroll_builder_hooks(&project);
    let path = format!("{}:/usr/bin:/bin", bin_dir().display());
    let (code, stdout) = doctor_on_path(&home, &path);
    assert!(
        stdout.contains(&format!("ok {HOOK_LINE} resolves to the running hboard")),
        "{stdout}"
    );
    assert!(!stdout.contains(&format!("warn {HOOK_LINE}")), "{stdout}");
    // WO-32: the hooked settings file matches its enroll body, so no line warns.
    let others: Vec<&str> = stdout
        .lines()
        .filter(|line| line.starts_with("warn ") || line.starts_with("fail "))
        .filter(|line| !line.starts_with("warn embedded app bundle: placeholder"))
        .collect();
    assert!(others.is_empty(), "{stdout}");
    assert_eq!(
        code,
        Some(i32::from(env!("HB_APP_SOURCE") == "placeholder")),
        "{stdout}"
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn doctor_hook_path_warns_when_hboard_is_not_found() {
    let (home, project) = make_home("hook-missing", "127.0.0.1:0");
    enroll_builder_hooks(&project);
    let (code, stdout) = doctor_on_path(&home, "/usr/bin:/bin");
    let dir = bin_dir().display().to_string();
    assert!(
        stdout.contains(&format!(
            "warn {HOOK_LINE} does not find hboard -- put the running hboard first on the harness PATH (fish: fish_add_path --move -- '{dir}'; bash: export PATH='{dir}':\"$PATH\")"
        )),
        "{stdout}"
    );
    assert_eq!(code, Some(1), "a warning, never a failure: {stdout}");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn doctor_hook_path_warns_when_hboard_resolves_elsewhere() {
    use std::os::unix::fs::PermissionsExt;

    let (home, project) = make_home("hook-other", "127.0.0.1:0");
    enroll_builder_hooks(&project);
    let other = home.join("other-bin");
    std::fs::create_dir_all(&other).unwrap();
    let fake = other.join("hboard");
    std::fs::write(&fake, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}:/usr/bin:/bin", other.display(), bin_dir().display());
    let (code, stdout) = doctor_on_path(&home, &path);
    assert!(
        stdout.contains(&format!(
            "warn {HOOK_LINE} finds a different hboard at {}",
            fake.display()
        )),
        "{stdout}"
    );
    assert!(stdout.contains("fish_add_path --move -- '"), "{stdout}");
    assert_eq!(code, Some(1), "a warning, never a failure: {stdout}");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn doctor_hook_path_is_silent_without_enrolled_hooks() {
    let (home, _project) = make_home("hook-none", "127.0.0.1:0");
    let (_, stdout) = doctor_on_path(&home, "/usr/bin:/bin");
    assert!(!stdout.contains("hook PATH"), "{stdout}");
    std::fs::remove_dir_all(home).unwrap();
}
