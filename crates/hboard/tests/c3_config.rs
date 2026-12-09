#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! C3: the daemon loads .hboard/ — `build_engine_config` derives families,
//! role tools and independent roles from the YAML; daemon --check gates start.

use hboard::build_engine_config;
use hboard::JsonField;
use hboard_core::config::daemon::ProjectConfig;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::Engine;
use hboard_core::store::{Agent, Record, Step, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::process::Command;
use std::sync::Arc;

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn project_for(config_dir: &std::path::Path) -> ProjectConfig {
    ProjectConfig {
        name: "default".into(),
        repo_path: config_dir.to_string_lossy().to_string(),
        git_remote: None,
        trunk: "main".into(),
        adapter: "sqlite".into(),
        db_path: "/tmp/unused.db".into(),
        config_dir: Some(config_dir.to_string_lossy().to_string()),
        content: std::collections::BTreeMap::new(),
        canon: hboard_core::config::daemon::CanonConfig::default(),
        inherits: Vec::new(),
    }
}

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn grants_tools_for(role: &str, dir: &std::path::Path, tmp: &std::path::Path) -> Vec<String> {
    // hboard grants reads ./.hboard/roles.yaml, so stage the config there.
    let proj = tmp.join(format!("proj-{role}"));
    let _ = std::fs::remove_dir_all(&proj);
    std::fs::create_dir_all(proj.join(".hboard")).unwrap();
    copy_dir(dir, &proj.join(".hboard")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["grants", role, "--harness", "claude-code"])
        .current_dir(&proj)
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    v.json_field("permissions")
        .json_field("allow")
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| {
            a.as_str()
                .and_then(|s| s.strip_prefix("mcp__hboard__"))
                .map(std::string::ToString::to_string)
        })
        .collect()
}

#[test]
fn role_tools_match_generated_grants() {
    let tmp = std::env::temp_dir().join(format!("hboard-c3-grants-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    for dir in [
        repo_root().join("examples/hboard"),
        repo_root().join(".hboard"),
    ] {
        let roles: hboard_core::config::workflows::RolesFile = {
            let text = std::fs::read_to_string(dir.join("roles.yaml")).unwrap();
            serde_yaml::from_str(&text).unwrap()
        };
        let cfg = build_engine_config(&project_for(&dir)).unwrap();
        for role in roles.roles.keys() {
            let granted = grants_tools_for(role, &dir, &tmp);
            assert_eq!(
                cfg.role_tools.get(role).cloned().unwrap_or_default(),
                granted,
                "engine role_tools[{}] must equal the grants output for {} (dir {})",
                role,
                role,
                dir.display()
            );
        }
        // independent_roles comes from independent_of in roles.yaml.
        assert!(
            cfg.independent_roles.contains(&"reviewer".to_string()),
            "reviewer has independent_of in roles.yaml"
        );
    }
}

#[test]
fn planner_session_can_claim_next() {
    let dir = repo_root().join("examples/hboard");
    let cfg = build_engine_config(&project_for(&dir)).unwrap();
    assert!(
        cfg.role_tools.get("planner").is_some_and(|t| !t.is_empty()),
        "planner must have board tools from roles.yaml"
    );
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        clock,
        cfg,
    );
    store
        .create_agent(&Agent {
            id: "planner-laptop".into(),
            role: "planner".into(),
            machine: "laptop".into(),
            token_hash: hash_token("planner-token"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store
        .set_agent_domains("planner-laptop", &["growth".into()])
        .unwrap();
    store
        .create_record(&Record {
            id: "default#1".into(),
            project: "default".into(),
            kind: "roadmap_phase".into(),
            status: "open".into(),
            fields_json: serde_json::json!({"title": "t"}).to_string(),
            links_json: "[]".into(),
            team: Some("product".into()),
            workflow: Some("roadmap-planning".into()),
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: "2026-11-30T00:00:00Z".into(),
            updated_at: "2026-11-30T00:00:00Z".into(),
            domains: vec!["growth".into()],
        })
        .unwrap();
    store
        .create_step(&Step {
            id: "step-plan".into(),
            run_id: "run-1".into(),
            record_id: "default#1".into(),
            flow_index: 0,
            name: String::new(),
            role: "planner".into(),
            team: "product".into(),
            state: "queued".into(),
            attempt: 0,
            max_attempts: 3,
            lease_owner: None,
            lease_expires_at: None,
            last_activity_at: None,
            next_run_at: None,
            commit_sha: None,
            payload_json: None,
        })
        .unwrap();
    let sess = engine
        .join(
            "planner-token",
            "test-harness",
            "claude-sonnet",
            None,
            "product",
            "planner",
            "j1",
        )
        .unwrap();
    assert!(sess
        .json_field("granted_tools")
        .as_array()
        .unwrap()
        .iter()
        .any(|tool| tool == "submit"));
    let sid = sess.json_field("session_id").as_str().unwrap().to_string();
    let claim = engine.claim_next(&sid, None, "c1").unwrap();
    assert_eq!(claim.json_field("step_id").as_str().unwrap(), "step-plan");
}

fn write_daemon_home(home: &std::path::Path, repo: &std::path::Path) {
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    let yaml = format!(
        "listen: 127.0.0.1:7878\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}/board.db\n",
        repo.display(),
        home.display()
    );
    std::fs::write(home.join(".hboard/daemon.yaml"), yaml).unwrap();
}

#[test]
fn daemon_check_exit_codes() {
    let tmp = std::env::temp_dir().join(format!("hboard-c3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let good = tmp.join("good");
    std::fs::create_dir_all(&good).unwrap();
    // Good config: copy examples/hboard as the project's .hboard/.
    let repo = tmp.join("repo-good");
    std::fs::create_dir_all(repo.join(".hboard")).unwrap();
    copy_dir(&repo_root().join("examples/hboard"), &repo.join(".hboard")).unwrap();
    let home = good.join("home");
    write_daemon_home(&home, &repo);
    let out = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["daemon", "--check"])
        .env("HOME", &home)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "good config must exit 0: {out:?}"
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("ok"));

    // Broken config: roles.yaml with an unknown role reference in a workflow.
    let repo2 = tmp.join("repo-bad");
    std::fs::create_dir_all(repo2.join(".hboard/workflows")).unwrap();
    copy_dir(&repo_root().join("examples/hboard"), &repo2.join(".hboard")).unwrap();
    std::fs::write(
        repo2.join(".hboard/workflows/broken.yaml"),
        "name: broken\napplies_to: task\nflow:\n  - step: nosuchrole.do\n",
    )
    .unwrap();
    let home2 = tmp.join("home-bad");
    write_daemon_home(&home2, &repo2);
    let out2 = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["daemon", "--check"])
        .env("HOME", &home2)
        .output()
        .unwrap();
    assert_eq!(
        out2.status.code(),
        Some(2),
        "broken config must exit 2: {out2:?}"
    );
    let err = String::from_utf8_lossy(&out2.stderr);
    assert!(
        err.contains("broken.yaml") && err.contains(':'),
        "stderr must name file:line, got: {err}"
    );
}

#[test]
fn custom_families_from_config_change_assignment() {
    let tmp = std::env::temp_dir().join(format!("hboard-c3-fam-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(
        tmp.join("roles.yaml"),
        "roles:\n  builder: { skill: build, tools: [write] }\nfamilies:\n  - { contains: foo, family: bar }\n",
    )
    .unwrap();
    let cfg = build_engine_config(&project_for(&tmp)).unwrap();
    assert_eq!(
        cfg.families.family_for("foo-model-x").as_deref(),
        Some("bar")
    );
    // And the file order wins: first match.
    std::fs::write(
        tmp.join("roles.yaml"),
        "roles:\n  builder: { skill: build, tools: [write] }\nfamilies:\n  - { contains: foo, family: first }\n  - { contains: foo, family: second }\n",
    )
    .unwrap();
    let cfg = build_engine_config(&project_for(&tmp)).unwrap();
    assert_eq!(cfg.families.family_for("foo").as_deref(), Some("first"));
    // No families in file -> defaults.
    std::fs::write(
        tmp.join("roles.yaml"),
        "roles:\n  builder: { skill: build, tools: [write] }\n",
    )
    .unwrap();
    let cfg = build_engine_config(&project_for(&tmp)).unwrap();
    assert_eq!(
        cfg.families.family_for("claude-x").as_deref(),
        Some("anthropic")
    );
}

fn copy_dir(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &dst.join(e.file_name()))?;
        } else {
            std::fs::copy(&p, dst.join(e.file_name()))?;
        }
    }
    Ok(())
}

#[test]
fn repo_configs_validate() {
    for dir in [
        repo_root().join("examples/hboard"),
        repo_root().join(".hboard"),
    ] {
        let cfg = BoardConfig::load(&dir).unwrap();
        assert!(
            hboard_core::config::validator::validate(&cfg).is_empty(),
            "{} must validate",
            dir.display()
        );
    }
}

#[test]
fn inheritance_configuration_reports_each_invalid_rule() {
    use hboard_core::config::daemon::DaemonConfig;
    let root = std::env::temp_dir().join(format!("hboard-wo24-config-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let _cleanup = RemoveConfigFixture(root.clone());
    std::fs::create_dir(root.join(".hboard")).unwrap();
    let path = root.join(".hboard/daemon.yaml");
    let project = |name: &str, rules: &str| {
        format!(
        "  - name: {name}\n    repo_path: .\n    trunk: main\n    adapter: sqlite\n    db_path: {name}.db\n{rules}"
    )
    };
    let rule = |from: &str, kinds: &str| {
        format!("    inherits:\n      - from: {from}\n        kinds: {kinds}\n")
    };
    for (code, web, org) in [
        ("061", rule("missing", "[persona]"), String::new()),
        ("062", rule("web", "[persona]"), String::new()),
        ("063", rule("org", "[persona]"), rule("web", "[persona]")),
        ("064", rule("org", "[task]"), String::new()),
        ("064", rule("org", "[bogus]"), String::new()),
        ("065", rule("org", "[]"), String::new()),
        (
            "066",
            format!(
                "{}      - from: org\n        kinds: [vision]\n",
                rule("org", "[persona]")
            ),
            String::new(),
        ),
        (
            "067",
            format!("{}        extra: false\n", rule("org", "[persona]")),
            String::new(),
        ),
    ] {
        std::fs::write(
            &path,
            format!(
                "projects:\n{}{}",
                project("web", &web),
                project("org", &org)
            ),
        )
        .unwrap();
        let error = DaemonConfig::load(&path).unwrap_err();
        assert!(error.starts_with(&format!("E-CFG-{code}:")), "{error}");
        assert_daemon_diagnostic(&root, &path, &["validate"], &format!("E-CFG-{code}"));
    }
    std::fs::write(
        &path,
        format!(
            "projects:\n{}{}",
            project("web", &rule("org", "[persona]")),
            project("org", "")
        ),
    )
    .unwrap();
    DaemonConfig::load(&path).unwrap();
}

fn assert_daemon_diagnostic(
    home: &std::path::Path,
    path: &std::path::Path,
    args: &[&str],
    code: &str,
) {
    let project = home.join("project");
    std::fs::create_dir_all(project.join(".hboard")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .current_dir(project)
        .env("HOME", home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let line = stderr
        .lines()
        .find(|line| line.contains(code))
        .unwrap_or_else(|| panic!("{args:?}: {stderr}"));
    assert!(
        !output.status.success(),
        "{args:?} accepted {code}: {stderr}"
    );
    assert_eq!(
        line.matches(path.to_str().unwrap()).count(),
        1,
        "{args:?}: {line}"
    );
    assert_eq!(line.matches("daemon.yaml").count(), 1, "{args:?}: {line}");
}

#[test]
fn validate_prints_daemon_loader_paths_once() {
    let root = std::env::temp_dir().join(format!("hboard-config-path-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let _cleanup = RemoveConfigFixture(root.clone());
    std::fs::create_dir(root.join(".hboard")).unwrap();
    let path = root.join(".hboard/daemon.yaml");
    for (yaml, code) in [
        (&b"typo: true\n"[..], "E-CFG-082"),
        (&b"\xff"[..], "E-CFG-001"),
        (&b"listen: [unclosed\n"[..], "E-CFG-002"),
    ] {
        std::fs::write(&path, yaml).unwrap();
        assert_daemon_diagnostic(&root, &path, &["validate"], code);
    }
}

#[test]
fn offline_commands_do_not_repeat_the_daemon_filename() {
    let root =
        std::env::temp_dir().join(format!("hboard-offline-config-path-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let _cleanup = RemoveConfigFixture(root.clone());
    std::fs::create_dir(root.join(".hboard")).unwrap();
    let path = root.join(".hboard/daemon.yaml");
    std::fs::write(&path, "typo: true\n").unwrap();
    for args in [
        &["daemon", "--check"][..],
        &["export", "--out", "snapshot.json"],
        &["export", "evals", "--domain", "default"],
        &["backup", "--out", "backup.db"],
        &["restore", "--project", "default", "--from", "backup.db"],
        &["mirror", "status"],
        &[
            "tokens",
            "export",
            "--project",
            "default",
            "--format",
            "json",
        ],
    ] {
        assert_daemon_diagnostic(&root, &path, args, "E-CFG-082");
    }
}

struct RemoveConfigFixture(std::path::PathBuf);

impl Drop for RemoveConfigFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn validate_matches_daemon_preflight_without_starting_it() {
    let root = std::env::temp_dir().join(format!("hboard-preflight-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let _cleanup = RemoveConfigFixture(root.clone());
    let home = root.join("home");
    let repo = root.join("repo");
    let board = repo.join(".hboard");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::create_dir_all(&board).unwrap();
    std::fs::write(
        board.join("roles.yaml"),
        "roles: {builder: {skill: build}}\n",
    )
    .unwrap();
    let daemon = home.join(".hboard/daemon.yaml");
    let blocker = root.join("not-a-directory");
    std::fs::write(&blocker, "").unwrap();
    let db = root.join("new-dir/board.db");
    let missing_repo = root.join("missing");
    let invalid_db = blocker.join("board.db");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_hboard"))
            .args(args)
            .env("HOME", &home)
            .env_remove("HBOARD_TOKEN")
            .env_remove("HBOARD_URL")
            .current_dir(&repo)
            .output()
            .unwrap()
    };
    for (listen, repo_path, db_path, diagnostic) in [
        ("not-an-address", &repo, &db, "E-CFG-080"),
        ("0.0.0.0:0", &repo, &db, "E-CFG-043"),
        ("127.0.0.1:0", &missing_repo, &db, "repo_path"),
        ("127.0.0.1:0", &repo, &invalid_db, "db_path"),
        ("127.0.0.1:0", &repo, &db, ""),
    ] {
        std::fs::write(
            &daemon,
            format!(
            "listen: {listen}\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            repo_path.display(), db_path.display()
        ),
        )
        .unwrap();
        for args in [&["validate"][..], &["daemon", "--check"][..]] {
            let output = run(args);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(
                output.status.success(),
                diagnostic.is_empty(),
                "{args:?}: {stderr}"
            );
            if !diagnostic.is_empty() {
                assert!(
                    stderr.contains(daemon.to_str().unwrap()) && stderr.contains(diagnostic),
                    "{args:?}: {stderr}"
                );
            } else if args == ["validate"] {
                let stdout = String::from_utf8_lossy(&output.stdout);
                assert!(stdout.contains("OK\nNot checked here:"), "{stdout}");
            }
        }
    }
    assert!(!db.parent().unwrap().exists());
}

#[test]
fn init_writes_block_roles_that_validate() {
    let root = std::env::temp_dir().join(format!("hboard-init-roles-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let _cleanup = RemoveConfigFixture(root.clone());
    let home = root.join("home");
    let project = root.join("project");
    std::fs::create_dir(&home).unwrap();
    std::fs::create_dir(&project).unwrap();
    let run = |arg: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_hboard"))
            .arg(arg)
            .env("HOME", &home)
            .env_remove("HBOARD_TOKEN")
            .env_remove("HBOARD_URL")
            .current_dir(&project)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{arg}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let output = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["init", "--domain", "code", "--param", "check=cargo test"])
        .env("HOME", &home)
        .env_remove("HBOARD_TOKEN")
        .env_remove("HBOARD_URL")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "init --domain code: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = std::fs::read_to_string(project.join(".hboard/roles.yaml")).unwrap();
    assert!(generated.contains("\n  builder:\n    class: executor\n"));
    assert!(generated.lines().all(|line| line.len() <= 100));
    run("validate");
}
