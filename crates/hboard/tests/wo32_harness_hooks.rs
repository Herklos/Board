#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! WO-32: doctor compares an enrolled harness file with the body enroll
//! writes, hooks included. Each test enrolls through a real daemon and the
//! real binary, then runs the real `hboard doctor`. A correct enrollment
//! has no harness warning. Each strictness test changes exactly one thing.

use std::io::{BufRead as _, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-wo32-{}-{}-{}", tag, std::process::id(), n));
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

fn git_init(project: &Path) {
    for args in [
        &["init", "-q"][..],
        &["symbolic-ref", "HEAD", "refs/heads/main"],
        &[
            "-c",
            "user.email=t@t",
            "-c",
            "user.name=t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "init",
        ],
    ] {
        let out = Command::new("git")
            .args(args)
            .current_dir(project)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
    }
}

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A healthy HOME and git project, as in H7, plus a private `CODEX_HOME`.
struct Setup {
    home: PathBuf,
    project: PathBuf,
    codex_home: PathBuf,
}

impl Setup {
    fn harness(&self, file: &str) -> PathBuf {
        self.project.join(".hboard/harness").join(file)
    }

    fn codex_hooks(&self) -> PathBuf {
        self.codex_home.join("hooks.json")
    }
}

fn bin_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_hboard"))
        .canonicalize()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn command(setup: &Setup) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hboard"));
    c.env("HOME", &setup.home)
        .env("CODEX_HOME", &setup.codex_home)
        .env("SHELL", "/bin/bash")
        .env("RUST_LOG", "off")
        .env("PATH", format!("{}:/usr/bin:/bin", bin_dir().display()))
        .current_dir(&setup.project);
    c
}

fn make_setup(tag: &str) -> Setup {
    let home = temp_dir(tag);
    let project = home.join("project");
    let codex_home = home.join("codex");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&codex_home).unwrap();
    copy_dir(
        &repo_root().join("examples/hboard"),
        &project.join(".hboard"),
    );
    git_init(&project);
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            project.join("board.db").display()
        ),
    )
    .unwrap();
    Setup {
        home,
        project,
        codex_home,
    }
}

fn spawn_daemon(setup: &Setup) -> (Daemon, String) {
    let mut child = command(setup)
        .arg("daemon")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    std::thread::spawn(move || {
        let mut sink = Vec::new();
        let _ = reader.read_to_end(&mut sink);
    });
    let addr = line
        .trim()
        .strip_prefix("listening on ")
        .unwrap_or_else(|| panic!("first daemon line: {line:?}"))
        .to_string();
    (Daemon(child), format!("http://{addr}"))
}

fn enroll(setup: &Setup, url: &str, role: &str, harness: &str) {
    let out = command(setup)
        .args(["enroll", role, "--machine", "lap", "--harness", harness])
        .env("HBOARD_URL", url)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "enroll {role} {harness}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Enroll builder for Claude Code and reviewer for Codex, then stop the daemon.
fn enrolled(tag: &str) -> Setup {
    let setup = make_setup(tag);
    let (daemon, url) = spawn_daemon(&setup);
    enroll(&setup, &url, "builder", "claude-code");
    enroll(&setup, &url, "reviewer", "codex");
    drop(daemon);
    setup
}

fn doctor(setup: &Setup) -> (Option<i32>, String) {
    let out = command(setup).arg("doctor").output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

/// Every warn or fail line, except the placeholder app bundle in dev builds.
fn problems(stdout: &str) -> Vec<&str> {
    stdout
        .lines()
        .filter(|line| line.starts_with("warn ") || line.starts_with("fail "))
        .filter(|line| !line.starts_with("warn embedded app bundle: placeholder"))
        .collect()
}

fn placeholder_exit() -> i32 {
    i32::from(env!("HB_APP_SOURCE") == "placeholder")
}

const SETTINGS_MISMATCH: &str =
    "does not match roles.yaml -- remove the file and re-run hboard enroll";
const CODEX_MISMATCH: &str = "does not match the hooks hboard enroll writes -- remove the hboard hook handlers from the file and re-run hboard enroll";

/// Doctor warns about exactly one file, and that warning is the mismatch.
fn assert_only_mismatch(setup: &Setup, path: &Path, mismatch: &str) {
    let (code, stdout) = doctor(setup);
    let expected = format!(
        "warn project default: harness {} {mismatch}",
        path.display()
    );
    assert_eq!(problems(&stdout), vec![expected.as_str()], "{stdout}");
    assert_eq!(code, Some(1), "a warning, never a failure: {stdout}");
    std::fs::remove_dir_all(&setup.home).unwrap();
}

fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn write_json(path: &Path, value: &serde_json::Value) {
    std::fs::write(
        path,
        format!("{}\n", serde_json::to_string_pretty(value).unwrap()),
    )
    .unwrap();
}

fn edit_json(path: &Path, edit: impl FnOnce(&mut serde_json::Value)) {
    let mut value = read_json(path);
    edit(&mut value);
    write_json(path, &value);
}

fn array<'a>(value: &'a mut serde_json::Value, pointer: &str) -> &'a mut Vec<serde_json::Value> {
    value
        .pointer_mut(pointer)
        .and_then(serde_json::Value::as_array_mut)
        .unwrap_or_else(|| panic!("no array at {pointer}"))
}

#[test]
fn enrolled_claude_code_and_codex_have_no_harness_warning() {
    let setup = enrolled("clean");
    assert!(read_json(&setup.harness("builder.settings.json"))
        .pointer("/hooks/Stop")
        .is_some());
    assert!(read_json(&setup.codex_hooks())
        .pointer("/hooks/Stop")
        .is_some());
    let (code, stdout) = doctor(&setup);
    assert!(problems(&stdout).is_empty(), "{stdout}");
    assert_eq!(code, Some(placeholder_exit()), "{stdout}");
    for file in [
        setup.harness("builder.settings.json"),
        setup.harness("reviewer.toml"),
    ] {
        assert!(
            stdout.contains(&format!(
                "ok project default: harness {} matches roles.yaml",
                file.display()
            )),
            "{stdout}"
        );
    }
    assert!(
        stdout.contains(&format!(
            "ok project default: harness {} matches the hooks hboard enroll writes",
            setup.codex_hooks().display()
        )),
        "{stdout}"
    );
    assert!(
        stdout.contains("ok project default: role builder hook PATH resolves")
            && stdout.contains("ok project default: role reviewer hook PATH resolves"),
        "{stdout}"
    );
    std::fs::remove_dir_all(&setup.home).unwrap();
}

#[test]
fn settings_without_hooks_compare_without_hooks() {
    let setup = enrolled("nohooks");
    let path = setup.harness("builder.settings.json");
    edit_json(&path, |settings| {
        settings.as_object_mut().unwrap().remove("hooks");
    });
    let (code, stdout) = doctor(&setup);
    assert!(problems(&stdout).is_empty(), "{stdout}");
    assert_eq!(code, Some(placeholder_exit()), "{stdout}");
    assert!(
        stdout.contains(&format!(
            "ok project default: harness {} matches roles.yaml",
            path.display()
        )),
        "{stdout}"
    );
    std::fs::remove_dir_all(&setup.home).unwrap();
}

#[test]
fn changed_permission_grant_still_warns() {
    let setup = enrolled("grant");
    let path = setup.harness("builder.settings.json");
    edit_json(&path, |settings| {
        array(settings, "/permissions/allow").push("Bash(*)".into());
    });
    assert_only_mismatch(&setup, &path, SETTINGS_MISMATCH);
}

#[test]
fn changed_project_binding_still_warns() {
    let setup = enrolled("binding");
    let path = setup.harness("builder.settings.json");
    edit_json(&path, |settings| {
        for tool in array(settings, "/permissions/allow") {
            if let Some(name) = tool.as_str().and_then(|t| t.strip_prefix("mcp__hboard__")) {
                *tool = format!("mcp__hboard-other__{name}").into();
            }
        }
    });
    assert_only_mismatch(&setup, &path, SETTINGS_MISMATCH);
}

#[test]
fn wrong_hook_command_still_warns() {
    let setup = enrolled("command");
    let path = setup.harness("builder.settings.json");
    edit_json(&path, |settings| {
        let handler = array(settings, "/hooks/Stop/0/hooks").first_mut().unwrap();
        handler["command"] = "exec hboard hook stopp".into();
    });
    assert_only_mismatch(&setup, &path, SETTINGS_MISMATCH);
}

#[test]
fn duplicated_hook_still_warns() {
    let setup = enrolled("duplicate");
    let path = setup.harness("builder.settings.json");
    edit_json(&path, |settings| {
        let groups = array(settings, "/hooks/Stop");
        let group = groups.first().unwrap().clone();
        groups.push(group);
    });
    assert_only_mismatch(&setup, &path, SETTINGS_MISMATCH);
}

#[test]
fn hook_on_wrong_event_still_warns() {
    let setup = enrolled("event");
    let path = setup.harness("builder.settings.json");
    edit_json(&path, |settings| {
        let hooks = settings["hooks"].as_object_mut().unwrap();
        let stop = hooks.remove("Stop").unwrap();
        hooks.insert("SubagentStop".into(), stop);
    });
    assert_only_mismatch(&setup, &path, SETTINGS_MISMATCH);
}

#[test]
fn wrong_codex_hook_command_still_warns() {
    let setup = enrolled("codex-command");
    let path = setup.codex_hooks();
    edit_json(&path, |hooks| {
        let handler = array(hooks, "/hooks/Stop/0/hooks").first_mut().unwrap();
        handler["command"] = "exec hboard hook stop".into();
    });
    assert_only_mismatch(&setup, &path, CODEX_MISMATCH);
}

#[test]
fn user_codex_hook_added_after_enroll_is_not_a_warning() {
    let setup = enrolled("codex-user");
    edit_json(&setup.codex_hooks(), |hooks| {
        array(hooks, "/hooks/Stop").push(serde_json::json!({
            "hooks": [{"type": "command", "command": "say done"}]
        }));
    });
    let (code, stdout) = doctor(&setup);
    assert!(problems(&stdout).is_empty(), "{stdout}");
    assert_eq!(code, Some(placeholder_exit()), "{stdout}");
    std::fs::remove_dir_all(&setup.home).unwrap();
}
