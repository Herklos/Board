#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! Ideas from the external domain-template reproductions, expressed as CLI tests.

use hboard_core::store::{Record, Store as _};
use hboard_sqlite::SqliteStore;
use std::fmt::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "hboard-l8c-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn dir(&self, name: &str) -> PathBuf {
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

fn hboard(home: &Path, dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env_remove("HBOARD_TOKEN")
        .current_dir(dir)
        .output()
        .unwrap()
}

fn out(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn paths(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    walk(root, root, &mut found);
    found.sort();
    found
}

fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        found.push(path.strip_prefix(root).unwrap().display().to_string());
        if path.is_dir() {
            walk(root, &path, found);
        }
    }
}

fn daemon(home: &Path, project: &Path, db: &Path, board: Option<&str>, library: Option<&Path>) {
    let mut text = String::from("listen: 127.0.0.1:9\n");
    if let Some(library) = library {
        writeln!(text, "roles_library: {}", library.display()).unwrap();
    }
    write!(
        text,
        "projects:\n  - name: named\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
        project.display(),
        db.display()
    )
    .unwrap();
    if let Some(board) = board {
        writeln!(text, "    config_dir: {board}").unwrap();
    }
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(home.join(".hboard/daemon.yaml"), text).unwrap();
}

fn record(store: &SqliteStore, id: &str, project: &str, domain: &str, status: &str) {
    store
        .create_record(&Record {
            id: id.into(),
            project: project.into(),
            kind: "task".into(),
            status: status.into(),
            fields_json: r#"{"title":"t"}"#.into(),
            links_json: "[]".into(),
            team: None,
            workflow: None,
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: "2026-12-08T00:00:00Z".into(),
            updated_at: "2026-12-08T00:00:00Z".into(),
            domains: vec![domain.into()],
        })
        .unwrap();
}

#[test]
fn init_missing_check_writes_nothing() {
    let scratch = Scratch::new("check");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    let reply = hboard(&home, &project, &["init", "--domain", "product,code"]);
    assert!(!reply.status.success(), "{}", out(&reply.stdout));
    assert!(out(&reply.stderr).contains("missing parameter 'check'"));
    assert!(!project.join(".hboard").exists());
    assert!(!home.join(".hboard").exists());
}

#[test]
fn multi_init_restores_preexisting_tree() {
    let scratch = Scratch::new("multi");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    let board = project.join(".hboard");
    std::fs::create_dir_all(&board).unwrap();
    std::fs::write(board.join("skills"), "not a directory\n").unwrap();
    std::fs::write(board.join("roles.yaml"), "roles: {}\n").unwrap();
    std::fs::write(board.join("teams.yaml"), "teams: {}\n").unwrap();
    let before = paths(&board);
    let reply = hboard(
        &home,
        &project,
        &[
            "init",
            "--domain",
            "code,product",
            "--param",
            "check=cargo test",
        ],
    );
    assert!(!reply.status.success(), "{}", out(&reply.stdout));
    let mut after = paths(&board);
    assert!(after.iter().any(|path| path == ".editor.lock"));
    after.retain(|path| path != ".editor.lock");
    assert_eq!(after, before, "{}", out(&reply.stderr));
    assert!(
        !home.join(".hboard/daemon.yaml").exists(),
        "{}",
        out(&reply.stderr)
    );
}

#[test]
fn multi_init_restores_after_the_real_write() {
    let scratch = Scratch::new("real-write");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    let board = project.join(".hboard");
    std::fs::create_dir_all(board.join("keep")).unwrap();
    std::fs::write(board.join("roles.yaml"), "roles: {}\n").unwrap();
    std::fs::write(board.join("teams.yaml"), "teams: {}\n").unwrap();
    daemon(&home, &project, &project, None, None);
    let daemon_bytes = std::fs::read(home.join(".hboard/daemon.yaml")).unwrap();
    let before = tree(&board);
    let reply = hboard(
        &home,
        &project,
        &[
            "init",
            "--domain",
            "code,product",
            "--param",
            "check=cargo test",
        ],
    );
    assert!(!reply.status.success(), "{}", out(&reply.stdout));
    assert!(
        out(&reply.stderr).contains("E-CFG-081"),
        "{}",
        out(&reply.stderr)
    );
    let mut after = tree(&board);
    assert!(after.iter().any(|(path, _)| path == ".editor.lock"));
    after.retain(|(path, _)| path != ".editor.lock");
    assert_eq!(after, before, "{}", out(&reply.stderr));
    assert_eq!(
        std::fs::read(home.join(".hboard/daemon.yaml")).unwrap(),
        daemon_bytes
    );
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
fn custom_directory_and_list_see_the_activation() {
    let scratch = Scratch::new("custom");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    let board = project.join("custom-config");
    let library = home.join("library");
    std::fs::create_dir_all(&library).unwrap();
    std::fs::write(
        library.join("roles.yaml"),
        "roles:\n  local:\n    title: Local\n    description: Shared role\n    skill: design\n",
    )
    .unwrap();
    std::fs::create_dir_all(&board).unwrap();
    std::fs::write(
        board.join("roles.yaml"),
        "roles:\n  local:\n    use: local\n",
    )
    .unwrap();
    daemon(
        &home,
        &project,
        &home.join("board.db"),
        Some("custom-config"),
        Some(&library),
    );
    let added = hboard(
        &home,
        &home,
        &[
            "domain",
            "add",
            "product",
            "--all-roles",
            "--project",
            "named",
        ],
    );
    assert!(added.status.success(), "{}", out(&added.stderr));
    assert!(board.join("domains.yaml").is_file());
    assert!(!project.join(".hboard").exists());
    let listed = hboard(&home, &home, &["domain", "list", "--project", "named"]);
    assert!(listed.status.success(), "{}", out(&listed.stderr));
    assert!(out(&listed.stdout).contains("product\tactivated"));
    let validation = hboard(&home, &project, &["validate"]);
    assert!(validation.status.success(), "{}", out(&validation.stderr));
}

#[test]
fn library_step_role_joins_the_team() {
    let scratch = Scratch::new("lib-step");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    let board = project.join(".hboard");
    let library = home.join("library");
    std::fs::create_dir_all(&library).unwrap();
    std::fs::write(
        library.join("roles.yaml"),
        "\
roles:
  strategist:
    class: manager
    title: Strategist
    description: Drafts the product change
    skill: strategize
  critic:
    class: validator
    title: Critic
    description: Reviews the draft
    skill: critique
    independent_of: strategist
",
    )
    .unwrap();
    std::fs::create_dir_all(&board).unwrap();
    std::fs::write(
        board.join("roles.yaml"),
        "\
roles:
  strategist:
    use: strategist
  critic:
    use: critic
",
    )
    .unwrap();
    daemon(
        &home,
        &project,
        &home.join("board.db"),
        None,
        Some(&library),
    );
    let added = hboard(&home, &project, &["domain", "add", "product", "--no-roles"]);
    assert!(added.status.success(), "{}", out(&added.stderr));
    let teams = std::fs::read_to_string(board.join("teams.yaml")).unwrap();
    assert!(
        teams.contains("strategist") && teams.contains("product-change"),
        "{teams}"
    );
}

#[test]
fn domain_add_fails_when_validate_rejects_the_daemon() {
    let scratch = Scratch::new("daemon");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    daemon(&home, &project, &project, None, None);
    let added = hboard(
        &home,
        &project,
        &["domain", "add", "product", "--all-roles"],
    );
    let validation = hboard(&home, &project, &["validate"]);
    assert!(!validation.status.success());
    assert!(out(&validation.stderr).contains("E-CFG-081"));
    assert!(!added.status.success(), "{}", out(&added.stdout));
    assert!(!project.join(".hboard").exists());
}

#[test]
fn remove_preserves_database_bytes_and_mode() {
    let scratch = Scratch::new("db");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    let db = home.join("board.db");
    daemon(&home, &project, &db, None, None);
    let added = hboard(
        &home,
        &project,
        &["domain", "add", "product", "--all-roles"],
    );
    assert!(added.status.success(), "{}", out(&added.stderr));
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    record(&store, "rec-own", "named", "product", "open");
    drop(store);
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o644)).unwrap();
    let before = std::fs::read(&db).unwrap();
    let removed = hboard(&home, &project, &["domain", "remove", "product"]);
    assert!(!removed.status.success(), "{}", out(&removed.stdout));
    assert!(out(&removed.stderr).contains("rec-own"));
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert_eq!(
        std::fs::metadata(&db).unwrap().permissions().mode() & 0o777,
        0o644
    );
}

#[test]
fn workflow_name_collision_keeps_the_other_file() {
    let scratch = Scratch::new("name");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    let init = hboard(
        &home,
        &project,
        &["init", "--domain", "code", "--param", "check=cargo test"],
    );
    assert!(init.status.success(), "{}", out(&init.stderr));
    let folder = project.join(".hboard/workflows");
    std::fs::rename(
        folder.join("coding-task.yaml"),
        folder.join("alternate.yaml"),
    )
    .unwrap();
    let before = std::fs::read(folder.join("alternate.yaml")).unwrap();
    let added = hboard(
        &home,
        &project,
        &[
            "domain",
            "add",
            "code",
            "--all-roles",
            "--param",
            "check=cargo test",
        ],
    );
    let stdout = out(&added.stdout);
    assert!(added.status.success(), "{}", out(&added.stderr));
    assert!(stdout.contains("workflow coding-task already present"));
    assert!(stdout.contains("alternate.yaml"));
    assert_eq!(
        std::fs::read(folder.join("alternate.yaml")).unwrap(),
        before
    );
    assert!(!folder.join("coding-task.yaml").exists());
}

#[test]
fn local_reviewer_without_independence_plays_spec_change() {
    let scratch = Scratch::new("local");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    let board = project.join(".hboard");
    std::fs::create_dir_all(&board).unwrap();
    std::fs::write(
        board.join("roles.yaml"),
        "roles:\n  reviewer:\n    class: validator\n    title: Local reviewer\n    description: Reviews independently of assignment\n    skill: verify\n",
    )
    .unwrap();
    let init = hboard(&home, &project, &["init"]);
    assert!(init.status.success(), "{}", out(&init.stderr));
    let added = hboard(
        &home,
        &project,
        &[
            "domain",
            "add",
            "code",
            "--roles",
            "planner,reviewer",
            "--param",
            "check=cargo test",
        ],
    );
    assert!(added.status.success(), "{}", out(&added.stderr));
    assert!(board.join("workflows/spec-change.yaml").is_file());
    assert!(!board.join("workflows/coding-task.yaml").exists());
}

#[test]
fn no_roles_still_attaches_the_team_for_existing_roles() {
    let scratch = Scratch::new("team");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    let board = project.join(".hboard");
    let init = hboard(&home, &project, &["init", "--domain", "product"]);
    assert!(init.status.success(), "{}", out(&init.stderr));
    let removed = hboard(&home, &project, &["domain", "remove", "product"]);
    assert!(removed.status.success(), "{}", out(&removed.stderr));
    std::fs::remove_file(board.join("teams.yaml")).unwrap();
    std::fs::remove_file(board.join("workflows/product-change.yaml")).unwrap();
    let added = hboard(&home, &project, &["domain", "add", "product", "--no-roles"]);
    assert!(added.status.success(), "{}", out(&added.stderr));
    assert!(board.join("workflows/product-change.yaml").is_file());
    assert!(board.join("teams.yaml").is_file());
}

#[test]
fn enroll_uses_the_roles_library() {
    let scratch = Scratch::new("enroll");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    let library = home.join("library");
    std::fs::create_dir_all(&library).unwrap();
    std::fs::write(
        library.join("roles.yaml"),
        "roles:\n  local:\n    title: Local\n    description: Shared role\n    skill: design\n",
    )
    .unwrap();
    std::fs::create_dir_all(project.join(".hboard")).unwrap();
    std::fs::write(
        project.join(".hboard/roles.yaml"),
        "roles:\n  local:\n    use: local\n",
    )
    .unwrap();
    daemon(
        &home,
        &project,
        &home.join("board.db"),
        None,
        Some(&library),
    );
    let validation = hboard(&home, &project, &["validate"]);
    assert!(validation.status.success(), "{}", out(&validation.stderr));
    let enrolled = hboard(
        &home,
        &project,
        &["enroll", "local", "--machine", "test-origin"],
    );
    let stderr = out(&enrolled.stderr);
    assert!(stderr.contains("no daemon answers"), "{stderr}");
    assert!(!stderr.contains("E-CFG-048"), "{stderr}");
}

#[test]
fn first_step_independence_skips_only_that_workflow() {
    let scratch = Scratch::new("first");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    daemon(&home, &project, &home.join("board.db"), None, None);
    std::fs::create_dir_all(project.join(".hboard")).unwrap();
    std::fs::write(
        project.join(".hboard/roles.yaml"),
        "roles:\n  planner:\n    class: manager\n    description: Local planner\n    skill: plan\n  builder:\n    class: executor\n    description: Local builder\n    skill: build\n    independent_of: planner\n",
    )
    .unwrap();
    let validation = hboard(&home, &project, &["validate"]);
    assert!(validation.status.success(), "{}", out(&validation.stderr));
    let added = hboard(
        &home,
        &project,
        &[
            "domain",
            "add",
            "code",
            "--all-roles",
            "--param",
            "check=cargo test",
        ],
    );
    assert!(added.status.success(), "{}", out(&added.stderr));
    assert!(out(&added.stdout).contains("workflow not added: coding-task"));
    assert!(project.join(".hboard/workflows/spec-change.yaml").is_file());
}

#[test]
fn remove_omits_assets_still_referenced_by_a_local_domain() {
    let scratch = Scratch::new("remain");
    let home = scratch.dir("home");
    let project = scratch.dir("project");
    let init = hboard(&home, &project, &["init", "--domain", "product"]);
    assert!(init.status.success(), "{}", out(&init.stderr));
    let catalog = project.join(".hboard/domains.yaml");
    let mut text = std::fs::read_to_string(&catalog).unwrap();
    text.push_str(
        "  custom:\n    title: Local\n    summary: A local domain\n    icon: box\n    workflows: [product-change]\n    skills: {executor: design}\n",
    );
    std::fs::write(&catalog, text).unwrap();
    let validation = hboard(&home, &project, &["validate"]);
    assert!(validation.status.success(), "{}", out(&validation.stderr));
    let removed = hboard(&home, &project, &["domain", "remove", "product"]);
    assert!(removed.status.success(), "{}", out(&removed.stderr));
    let report = out(&removed.stdout);
    assert!(!report.contains("workflow product-change"), "{report}");
    assert!(!report.contains("skill design"), "{report}");
}
