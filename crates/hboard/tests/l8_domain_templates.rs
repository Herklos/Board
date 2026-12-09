#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! Domain templates: init, add, remove, and isolation between projects.

use hboard_core::store::{Record, Store as _};
use hboard_sqlite::SqliteStore;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "hboard-l8-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn project(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(home: &Path, dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .env_remove("HBOARD_URL")
        .env_remove("HBOARD_TOKEN")
        .current_dir(dir)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one home hosts the init, add, isolation, and remove checks"
)]
fn minimal_init_validates_and_domain_commands_cover_the_catalogue() {
    let scratch = Scratch::new("main");
    let home = scratch.project("home");
    let one = scratch.project("one");
    let two = scratch.project("two");

    let init = run(&home, &one, &["init"]);
    assert!(init.status.success(), "{}", text(&init.stderr));
    assert!(!one.join(".hboard/domains.yaml").exists());
    assert_eq!(
        std::fs::read_to_string(one.join(".hboard/roles.yaml"))
            .unwrap()
            .trim(),
        "roles: {}"
    );
    let validate = run(&home, &one, &["validate"]);
    assert!(validate.status.success(), "{}", text(&validate.stderr));
    assert!(text(&validate.stderr).contains("hboard domain add"));

    let bare = run(&home, &one, &["domain", "add", "code"]);
    assert!(!bare.status.success(), "{}", text(&bare.stdout));
    assert!(text(&bare.stderr).contains("non-interactive"));
    assert!(!one.join(".hboard/domains.yaml").exists());

    let refused = run(
        &home,
        &one,
        &[
            "domain",
            "add",
            "code",
            "--roles",
            "builder",
            "--param",
            "check=cargo test",
        ],
    );
    assert!(!refused.status.success(), "{}", text(&refused.stdout));
    assert!(
        text(&refused.stderr).contains("not added") || text(&refused.stderr).contains("refusing")
    );
    assert!(!one.join(".hboard/workflows/coding-task.yaml").exists());

    let partial = run(
        &home,
        &one,
        &[
            "domain",
            "add",
            "code",
            "--roles",
            "builder,reviewer",
            "--param",
            "check=cargo test",
        ],
    );
    assert!(partial.status.success(), "{}", text(&partial.stderr));
    assert!(text(&partial.stdout).contains("spec-change"));
    assert!(text(&partial.stdout).contains("restart required: hboard restart"));
    assert!(one.join(".hboard/workflows/coding-task.yaml").is_file());
    assert!(!one.join(".hboard/workflows/spec-change.yaml").exists());

    let none = run(&home, &two, &["init"]);
    assert!(none.status.success(), "{}", text(&none.stderr));
    let no_roles = run(&home, &two, &["domain", "add", "product", "--no-roles"]);
    assert!(no_roles.status.success(), "{}", text(&no_roles.stderr));
    assert_eq!(
        std::fs::read_to_string(two.join(".hboard/roles.yaml"))
            .unwrap()
            .trim(),
        "roles: {}"
    );
    assert!(two.join(".hboard/domains.yaml").is_file());
    let one_domains = std::fs::read_to_string(one.join(".hboard/domains.yaml")).unwrap();
    let two_domains = std::fs::read_to_string(two.join(".hboard/domains.yaml")).unwrap();
    assert!(
        one_domains.contains("code:") && !one_domains.contains("product:"),
        "{one_domains}"
    );
    assert!(
        two_domains.contains("product:") && !two_domains.contains("code:"),
        "{two_domains}"
    );

    let third = scratch.project("three");
    let multi = run(
        &home,
        &third,
        &[
            "init",
            "--domain",
            "code,product,ops",
            "--param",
            "check=cargo test",
        ],
    );
    assert!(multi.status.success(), "{}", text(&multi.stderr));
    let domains = std::fs::read_to_string(third.join(".hboard/domains.yaml")).unwrap();
    assert!(
        domains.contains("code:") && domains.contains("product:") && domains.contains("ops:"),
        "{domains}"
    );
    assert!(!one_domains.contains("ops:"), "{one_domains}");

    let all = run(
        &home,
        &one,
        &[
            "domain",
            "add",
            "code",
            "--all-roles",
            "--param",
            "check=cargo test",
        ],
    );
    assert!(all.status.success(), "{}", text(&all.stderr));
    assert!(text(&all.stdout).contains("conflict:"));
    let roles = std::fs::read_to_string(one.join(".hboard/roles.yaml")).unwrap();
    assert!(roles.contains("planner:"));
    assert!(one.join(".hboard/workflows/spec-change.yaml").is_file());
    let again = std::fs::read_to_string(one.join(".hboard/roles.yaml")).unwrap();
    let repeat = run(
        &home,
        &one,
        &[
            "domain",
            "add",
            "code",
            "--all-roles",
            "--param",
            "check=cargo test",
        ],
    );
    assert!(repeat.status.success(), "{}", text(&repeat.stderr));
    assert!(text(&repeat.stdout).contains("conflict:"));
    assert_eq!(
        again,
        std::fs::read_to_string(one.join(".hboard/roles.yaml")).unwrap()
    );

    let listed = run(&home, &one, &["domain", "list"]);
    assert!(listed.status.success(), "{}", text(&listed.stderr));
    assert!(text(&listed.stdout).contains("code\tactivated"));
    assert!(text(&listed.stdout).contains("growth\tavailable"));

    let removed = run(&home, &two, &["domain", "remove", "product"]);
    assert!(removed.status.success(), "{}", text(&removed.stderr));
    assert!(!two.join(".hboard/domains.yaml").exists());
    assert!(text(&removed.stdout).contains("unused (kept):"));
    assert_eq!(
        std::fs::read_to_string(two.join(".hboard/roles.yaml"))
            .unwrap()
            .trim(),
        "roles: {}"
    );
}

#[test]
fn init_stops_before_writing_when_a_later_domain_is_unknown() {
    let scratch = Scratch::new("unknown");
    let home = scratch.project("home");
    let project = scratch.project("proj");
    let out = run(
        &home,
        &project,
        &[
            "init",
            "--domain",
            "code,missing",
            "--param",
            "check=cargo test",
        ],
    );
    assert!(!out.status.success(), "{}", text(&out.stdout));
    let err = text(&out.stderr);
    assert!(err.contains("unknown domain template"), "{err}");
    assert!(
        !project.join(".hboard").exists(),
        "project tree must stay absent"
    );
}

#[test]
fn enroll_on_minimal_init_points_at_domain_add() {
    let scratch = Scratch::new("enroll");
    let home = scratch.project("home");
    let project = scratch.project("proj");
    let init = run(&home, &project, &["init"]);
    assert!(init.status.success(), "{}", text(&init.stderr));
    let enroll = run(
        &home,
        &project,
        &["enroll", "builder", "--machine", "laptop"],
    );
    assert_eq!(enroll.status.code(), Some(2), "{}", text(&enroll.stderr));
    let err = text(&enroll.stderr);
    assert!(err.contains("hboard domain add"), "{err}");
}

#[test]
fn domain_remove_refuses_an_open_sqlite_record() {
    let scratch = Scratch::new("open-record");
    let home = scratch.project("home");
    let project = scratch.project("proj");
    let init = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["init", "--domain", "code", "--param", "check=cargo test"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(init.status.success(), "{}", text(&init.stderr));
    let db = project.join("board.db");
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: proj\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            db.display()
        ),
    )
    .unwrap();
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    store
        .create_record(&Record {
            id: "rec-open".into(),
            project: "proj".into(),
            kind: "task".into(),
            status: "open".into(),
            fields_json: r#"{"title":"open"}"#.into(),
            links_json: "[]".into(),
            team: None,
            workflow: None,
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: "2026-12-08T00:00:00Z".into(),
            updated_at: "2026-12-08T00:00:00Z".into(),
            domains: vec!["code".into()],
        })
        .unwrap();
    let removed = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["domain", "remove", "code"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(!removed.status.success(), "{}", text(&removed.stdout));
    let err = text(&removed.stderr);
    assert!(err.contains("rec-open"), "{err}");
    let catalog = std::fs::read_to_string(project.join(".hboard/domains.yaml")).unwrap();
    assert!(catalog.contains("code:"), "{catalog}");
}

#[test]
fn named_minimal_init_writes_roles_and_teams() {
    let scratch = Scratch::new("named");
    let home = scratch.project("home");
    let project = scratch.project("repo");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: demo\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            project.join("board.db").display()
        ),
    )
    .unwrap();
    let init = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["init", "--project", "demo"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&home)
        .output()
        .unwrap();
    assert!(init.status.success(), "{}", text(&init.stderr));
    assert!(project.join(".hboard/roles.yaml").is_file());
    assert!(project.join(".hboard/teams.yaml").is_file());
}

#[test]
fn remove_does_not_share_the_implicit_database() {
    let scratch = Scratch::new("iso");
    let home = scratch.project("home");
    let first = scratch.project("first");
    let second = scratch.project("second");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        "listen: 127.0.0.1:9\nprojects: []\n",
    )
    .unwrap();
    for dir in [&first, &second] {
        let init = Command::new(env!("CARGO_BIN_EXE_hboard"))
            .args(["init", "--domain", "code", "--param", "check=cargo test"])
            .env("HOME", &home)
            .env("HBOARD_URL", "http://127.0.0.1:1")
            .env_remove("HBOARD_TOKEN")
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(init.status.success(), "{}", text(&init.stderr));
    }
    let shared = home.join(".hboard/default/board.db");
    std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
    let store = SqliteStore::open(shared.to_str().unwrap()).unwrap();
    store
        .create_record(&Record {
            id: "rec-from-first".into(),
            project: "default".into(),
            kind: "task".into(),
            status: "open".into(),
            fields_json: r#"{"title":"shared"}"#.into(),
            links_json: "[]".into(),
            team: None,
            workflow: None,
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: "2026-12-08T00:00:00Z".into(),
            updated_at: "2026-12-08T00:00:00Z".into(),
            domains: vec!["code".into()],
        })
        .unwrap();
    let removed = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["domain", "remove", "code"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&second)
        .output()
        .unwrap();
    assert!(!removed.status.success(), "{}", text(&removed.stdout));
    assert!(
        text(&removed.stderr).contains("still has 1 open records"),
        "{}",
        text(&removed.stderr)
    );
    assert!(!text(&removed.stderr).contains("rec-from-first"));
    assert!(second.join(".hboard/domains.yaml").is_file());
}

#[test]
fn relative_config_dir_is_under_the_project() {
    let scratch = Scratch::new("rel");
    let home = scratch.project("home");
    let project = scratch.project("repo");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: demo\n    repo_path: {}\n    config_dir: nested\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            project.join("board.db").display()
        ),
    )
    .unwrap();
    let added = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args([
            "domain",
            "add",
            "code",
            "--all-roles",
            "--param",
            "check=cargo test",
            "--project",
            "demo",
        ])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&home)
        .output()
        .unwrap();
    assert!(added.status.success(), "{}", text(&added.stderr));
    assert!(project.join("nested/roles.yaml").is_file());
    assert!(!home.join("nested").exists());
    let validation = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["validate"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(validation.status.success(), "{}", text(&validation.stderr));
}

#[test]
fn init_domain_restores_the_tree_when_the_port_is_busy() {
    let scratch = Scratch::new("port");
    let home = scratch.project("home");
    let project = scratch.project("project");
    std::fs::create_dir_all(project.join(".hboard/keep")).unwrap();
    std::fs::write(project.join(".hboard/roles.yaml"), "roles: {}\n").unwrap();
    std::fs::write(project.join(".hboard/teams.yaml"), "teams: {}\n").unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let before = tree(&project);
    let reply = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["init", "--domain", "product", "--port", &port.to_string()])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(!reply.status.success(), "{}", text(&reply.stdout));
    assert!(
        text(&reply.stderr).contains("cannot reserve"),
        "{}",
        text(&reply.stderr)
    );
    let after = tree(&project);
    assert_eq!(after, before);
    assert!(before
        .iter()
        .all(|(path, _)| !path.ends_with(".editor.lock")));
    assert!(!project.join(".hboard/domains.yaml").exists());
    assert!(!home.join(".hboard/daemon.yaml").exists());
}

fn tree(root: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    walk_tree(root, root, &mut found);
    found.sort();
    found
}

fn walk_tree(root: &Path, dir: &Path, found: &mut Vec<(String, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap().display().to_string();
        let meta = std::fs::symlink_metadata(&path).unwrap();
        let mode = meta.permissions().mode() & 0o777;
        if meta.file_type().is_symlink() {
            let target = std::fs::read_link(&path).unwrap();
            found.push((rel, format!("link:{mode:o}:{}", target.display())));
        } else if meta.is_dir() {
            found.push((rel, format!("dir:{mode:o}")));
            walk_tree(root, &path, found);
        } else {
            let bytes = std::fs::read(&path).unwrap();
            found.push((
                rel,
                format!("file:{mode:o}:{}", String::from_utf8_lossy(&bytes)),
            ));
        }
    }
}

#[test]
fn named_removal_refuses_a_relative_db_path() {
    let scratch = Scratch::new("reldb");
    let home = scratch.project("home");
    let project = scratch.project("project");
    let other = scratch.project("other");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: named\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: data/board.db\n",
            project.display()
        ),
    )
    .unwrap();
    let init = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["init", "--project", "named", "--domain", "product"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&other)
        .output()
        .unwrap();
    assert!(init.status.success(), "{}", text(&init.stderr));
    let removed = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["domain", "remove", "product", "--project", "named"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&other)
        .output()
        .unwrap();
    assert!(!removed.status.success(), "{}", text(&removed.stdout));
    assert!(
        text(&removed.stderr).contains("is relative"),
        "{}",
        text(&removed.stderr)
    );
}

#[test]
fn activation_fails_when_another_configured_board_is_invalid() {
    let scratch = Scratch::new("other-board");
    let home = scratch.project("home");
    let project = scratch.project("project");
    let other = scratch.project("other");
    std::fs::create_dir_all(other.join(".hboard/workflows")).unwrap();
    std::fs::write(
        other.join(".hboard/workflows/bad.yaml"),
        "name: bad\napplies_to: task\nflow:\n  - step: missing.role\n",
    )
    .unwrap();
    std::fs::write(other.join(".hboard/roles.yaml"), "roles: {}\n").unwrap();
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: one\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n  - name: two\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            project.join("one.db").display(),
            other.display(),
            other.join("two.db").display()
        ),
    )
    .unwrap();
    let added = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args([
            "domain",
            "add",
            "product",
            "--all-roles",
            "--project",
            "one",
        ])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&home)
        .output()
        .unwrap();
    assert!(!added.status.success(), "{}", text(&added.stdout));
    assert!(
        text(&added.stderr).contains("E-CFG-016"),
        "{}",
        text(&added.stderr)
    );
    assert!(!project.join(".hboard/domains.yaml").exists());
}

#[test]
fn refused_edits_leave_the_fresh_tree_unchanged() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let cases: &[(&str, &[&str])] = &[
        ("unknown", &["init", "--domain", "nosuch"]),
        ("param", &["init", "--domain", "code"]),
        ("remove", &["domain", "remove", "product"]),
        ("stage", &["init", "--domain", "product"]),
        ("port", &["init", "--domain", "product", "--port"]),
    ];
    for (name, args) in cases {
        let scratch = Scratch::new(name);
        let home = scratch.project("home");
        let project = scratch.project("project");
        std::fs::write(project.join(".marker"), "keep\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("target", project.join(".link")).unwrap();
        let mut args = args.to_vec();
        if *name == "port" {
            args.push(port.as_str());
        }
        if *name == "stage" {
            std::fs::create_dir_all(project.join(".hboard")).unwrap();
            std::fs::write(project.join(".hboard/skills"), "not a directory\n").unwrap();
        }
        if *name == "remove" {
            std::fs::create_dir_all(home.join(".hboard")).unwrap();
            std::fs::write(home.join(".hboard/daemon.yaml"), "listen: 127.0.0.1:9\n").unwrap();
        }
        let before = tree(&project);
        let reply = Command::new(env!("CARGO_BIN_EXE_hboard"))
            .args(&args)
            .env("HOME", &home)
            .env("HBOARD_URL", "http://127.0.0.1:1")
            .env_remove("HBOARD_TOKEN")
            .current_dir(&project)
            .output()
            .unwrap();
        assert!(!reply.status.success(), "{name}: {}", text(&reply.stdout));
        let after = tree(&project);
        assert_eq!(after, before, "{name}: {}", text(&reply.stderr));
        assert!(
            before
                .iter()
                .all(|(path, _)| !path.ends_with(".editor.lock")),
            "{name}"
        );
        assert!(!home.join(".hboard/daemon.yaml").is_dir());
    }
}

#[test]
fn validate_and_activation_ignore_an_unused_invalid_cwd_board_when_projects_are_configured() {
    let scratch = Scratch::new("cfgdir");
    let home = scratch.project("home");
    let project = scratch.project("repo");
    std::fs::create_dir_all(project.join(".hboard/workflows")).unwrap();
    std::fs::write(
        project.join(".hboard/workflows/bad.yaml"),
        "name: bad\napplies_to: task\nflow:\n  - step: missing.role\n",
    )
    .unwrap();
    std::fs::write(project.join(".hboard/roles.yaml"), "roles: {}\n").unwrap();
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: demo\n    repo_path: {}\n    config_dir: nested\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            project.join("board.db").display()
        ),
    )
    .unwrap();
    let added = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args([
            "domain",
            "add",
            "code",
            "--all-roles",
            "--param",
            "check=cargo test",
            "--project",
            "demo",
        ])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    let validation = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["validate"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    // With projects configured, neither `validate` nor activation reads the caller's `.hboard`
    // when it is none of the configured boards.
    assert!(
        !text(&validation.stderr).contains("E-CFG-016"),
        "{}",
        text(&validation.stderr)
    );
    assert!(
        !text(&added.stderr).contains("E-CFG-016"),
        "{}",
        text(&added.stderr)
    );
}

#[test]
fn activation_rejects_a_directory_daemon_yaml_like_validate() {
    let scratch = Scratch::new("daemondir");
    let home = scratch.project("home");
    let project = scratch.project("project");
    std::fs::create_dir_all(project.join(".hboard")).unwrap();
    std::fs::write(project.join(".hboard/roles.yaml"), "roles: {}\n").unwrap();
    std::fs::write(project.join(".hboard/teams.yaml"), "teams: {}\n").unwrap();
    std::fs::create_dir_all(home.join(".hboard/daemon.yaml")).unwrap();
    let added = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["domain", "add", "product", "--all-roles"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    let validation = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["validate"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(!added.status.success(), "{}", text(&added.stdout));
    assert!(!validation.status.success(), "{}", text(&validation.stdout));
    assert!(
        text(&added.stderr).contains("E-CFG-001"),
        "{}",
        text(&added.stderr)
    );
    assert!(
        text(&validation.stderr).contains("E-CFG-001"),
        "{}",
        text(&validation.stderr)
    );
    assert!(!project.join(".hboard/domains.yaml").exists());
}

#[test]
fn relative_configured_board_with_a_symlink_ancestor_is_refused() {
    let scratch = Scratch::new("relguard");
    let home = scratch.project("home");
    let project = scratch.project("proj");
    let outside = scratch.project("outside");
    std::os::unix::fs::symlink(&outside, project.join("a")).unwrap();
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: demo\n    repo_path: {}\n    config_dir: a/board\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            project.join("board.db").display()
        ),
    )
    .unwrap();
    for args in [
        vec![
            "domain",
            "add",
            "product",
            "--all-roles",
            "--project",
            "demo",
        ],
        vec!["domain", "remove", "product", "--project", "demo"],
        vec!["init", "--domain", "product", "--project", "demo"],
    ] {
        let reply = Command::new(env!("CARGO_BIN_EXE_hboard"))
            .args(&args)
            .env("HOME", &home)
            .env("HBOARD_URL", "http://127.0.0.1:1")
            .env_remove("HBOARD_TOKEN")
            .current_dir(&project)
            .output()
            .unwrap();
        let command = args.first().copied().unwrap_or("command");
        assert!(
            !reply.status.success(),
            "{command}: {}",
            text(&reply.stdout)
        );
        assert!(
            text(&reply.stderr).contains("refusing to follow symlink"),
            "{command}: {}",
            text(&reply.stderr)
        );
    }
    assert!(!outside.join("board").exists());
}

#[test]
fn refused_init_removes_nested_ancestors_and_a_bad_daemon() {
    let scratch = Scratch::new("nested-refuse");
    let home = scratch.project("home");
    let project = scratch.project("proj");
    std::fs::create_dir_all(project.join("keep")).unwrap();
    std::fs::write(project.join("keep/file"), "stay\n").unwrap();
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(home.join(".hboard/daemon.yaml"), "listen: [\n").unwrap();
    let before = tree(&project);
    let reply = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["init", "--domain", "nosuch"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(!reply.status.success(), "{}", text(&reply.stdout));
    assert_eq!(tree(&project), before, "{}", text(&reply.stderr));
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: demo\n    repo_path: {}\n    config_dir: nest/deep\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            project.join("board.db").display()
        ),
    )
    .unwrap();
    let reply = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["init", "--domain", "nosuch", "--project", "demo"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(!reply.status.success(), "{}", text(&reply.stdout));
    assert!(!project.join("nest").exists(), "{}", text(&reply.stderr));
    assert!(project.join("keep/file").is_file());
}

#[test]
fn activation_preflight_runs_without_daemon_yaml() {
    let scratch = Scratch::new("nodeamon");
    let home = scratch.project("home");
    let project = scratch.project("proj");
    let implicit = home.join(".hboard/default/board.db");
    std::fs::create_dir_all(&implicit).unwrap();
    let added = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["domain", "add", "product", "--all-roles"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    let validation = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["validate"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(!added.status.success(), "{}", text(&added.stdout));
    assert!(
        text(&added.stderr).contains("E-CFG-081"),
        "{}",
        text(&added.stderr)
    );
    assert!(
        text(&validation.stderr).contains("E-CFG-081"),
        "{}",
        text(&validation.stderr)
    );
    assert!(!project.join(".hboard/domains.yaml").exists());
}

#[test]
fn validate_accepts_a_valid_override_beside_an_unused_invalid_default_board() {
    // The project's own board is `nested`; its default `.hboard` is not what the daemon loads,
    // so a broken one there must not fail validation of the board that is.
    let scratch = Scratch::new("validate-override");
    let home = scratch.project("home");
    let project = scratch.project("repo");
    let elsewhere = scratch.project("elsewhere");
    std::fs::create_dir_all(project.join(".hboard/workflows")).unwrap();
    std::fs::write(
        project.join(".hboard/workflows/bad.yaml"),
        "name: bad\napplies_to: task\nflow:\n  - step: missing.role\n",
    )
    .unwrap();
    std::fs::write(project.join(".hboard/roles.yaml"), "roles: {}\n").unwrap();
    std::fs::create_dir_all(project.join("nested")).unwrap();
    std::fs::write(project.join("nested/roles.yaml"), "roles: {}\n").unwrap();
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: demo\n    repo_path: {}\n    config_dir: nested\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            project.join("board.db").display()
        ),
    )
    .unwrap();
    let validation = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["validate"])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&elsewhere)
        .output()
        .unwrap();
    assert!(
        validation.status.success(),
        "{}{}",
        text(&validation.stdout),
        text(&validation.stderr)
    );
}

#[test]
fn init_with_a_port_over_an_existing_daemon_changes_nothing() {
    let scratch = Scratch::new("port-refused");
    let home = scratch.project("home");
    let project = scratch.project("repo");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    let daemon = home.join(".hboard/daemon.yaml");
    std::fs::write(&daemon, "listen: 127.0.0.1:9\nprojects: []\n").unwrap();
    let reply = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args([
            "init",
            "--domain",
            "code",
            "--param",
            "check=cargo test",
            "--port",
            "8123",
        ])
        .env("HOME", &home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(!reply.status.success(), "{}", text(&reply.stdout));
    assert!(
        text(&reply.stderr).contains("--port 8123 was not applied"),
        "{}",
        text(&reply.stderr)
    );
    assert!(
        !project.join(".hboard").exists(),
        "no domain was activated behind the refusal"
    );
    assert_eq!(
        std::fs::read(&daemon).unwrap(),
        b"listen: 127.0.0.1:9\nprojects: []\n"
    );
}

fn run_in(home: &Path, dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(dir)
        .output()
        .unwrap()
}

#[test]
fn validate_never_touches_an_unused_cwd_board_when_a_project_is_configured() {
    let scratch = Scratch::new("loopcwd");
    let home = scratch.project("home");
    let project = scratch.project("project");
    let other = scratch.project("other");
    let init = run_in(&home, &project, &["init"]);
    assert!(init.status.success(), "{}", text(&init.stderr));
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: demo\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            project.join("board.db").display()
        ),
    )
    .unwrap();
    std::os::unix::fs::symlink(".hboard", other.join(".hboard")).unwrap();
    let validation = run_in(&home, &other, &["validate"]);
    assert!(
        validation.status.success(),
        "{} {}",
        text(&validation.stdout),
        text(&validation.stderr)
    );
}

#[test]
fn validate_rejects_an_empty_db_path_from_every_directory() {
    let scratch = Scratch::new("emptydb");
    let home = scratch.project("home");
    let project = scratch.project("project");
    std::fs::create_dir_all(project.join(".hboard")).unwrap();
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: demo\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: \"\"\n",
            project.display()
        ),
    )
    .unwrap();
    let validation = run_in(&home, &project, &["validate"]);
    assert!(!validation.status.success(), "{}", text(&validation.stdout));
}

#[test]
fn validate_with_a_configured_project_ignores_a_daemon_looking_cwd() {
    let scratch = Scratch::new("daemoncwd");
    let home = scratch.project("home");
    let project = scratch.project("project");
    let other = scratch.project("other");
    assert!(run_in(&home, &project, &["init"]).status.success());
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:9\nprojects:\n  - name: demo\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            project.join("board.db").display()
        ),
    )
    .unwrap();
    // The dispatch guard would refuse a directory whose .hboard holds daemon files.
    std::fs::create_dir_all(other.join(".hboard")).unwrap();
    std::fs::write(other.join(".hboard/daemon.yaml"), "listen: 127.0.0.1:9\n").unwrap();
    let validation = run_in(&home, &other, &["validate"]);
    assert!(
        validation.status.success(),
        "{} {}",
        text(&validation.stdout),
        text(&validation.stderr)
    );
}

#[test]
fn a_db_path_that_cannot_name_a_file_is_refused_by_activation_and_validate() {
    for bad in ["data/", "data/.", "data/..", "\"a\\u0000b\""] {
        let scratch = Scratch::new("badshape");
        let home = scratch.project("home");
        let project = scratch.project("project");
        std::fs::create_dir_all(project.join(".hboard")).unwrap();
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        let db = if bad.starts_with('"') {
            bad.to_string()
        } else {
            format!("\"{bad}\"")
        };
        std::fs::write(
            home.join(".hboard/daemon.yaml"),
            format!(
                "listen: 127.0.0.1:9\nprojects:\n  - name: demo\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {db}\n",
                project.display()
            ),
        )
        .unwrap();
        let validation = run_in(&home, &project, &["validate"]);
        assert!(
            !validation.status.success(),
            "{bad}: {}",
            text(&validation.stdout)
        );
        let added = run_in(
            &home,
            &project,
            &[
                "domain",
                "add",
                "product",
                "--all-roles",
                "--project",
                "demo",
            ],
        );
        assert!(!added.status.success(), "{bad}: {}", text(&added.stdout));
        assert!(
            !project.join(".hboard/domains.yaml").exists(),
            "{bad}: activation committed"
        );
    }
}
