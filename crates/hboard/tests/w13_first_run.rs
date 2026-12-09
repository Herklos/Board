#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! W13: a stale daemon is visible, restart and stop prove the process first,
//! a daemon home is not a project, and enroll plus launch reach one session.

use hboard::JsonField;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

const HOME_MSG: &str = hboard::first_run::DAEMON_HOME_MESSAGE;
const EV_OK: &str = r#"{"check":"cargo test --workspace","exit_code":0}"#;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_hboard")
}

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn scratch(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("hboard-w13-{tag}-{}-{n}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    dir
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

fn write_exe(path: &Path, body: &str) {
    std::fs::write(path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(path, perms).unwrap();
    }
}

struct Layout {
    root: PathBuf,
    home: PathBuf,
    project: PathBuf,
}

impl Layout {
    fn new(tag: &str) -> Self {
        let root = scratch(tag);
        let home = root.join("home");
        let project = root.join("project");
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        std::fs::create_dir(&project).unwrap();
        Self {
            root,
            home,
            project,
        }
    }

    fn with_board(tag: &str) -> Self {
        let layout = Self::new(tag);
        copy_dir(
            &repo_root().join(".hboard"),
            &layout.project.join(".hboard"),
        );
        layout
    }

    fn daemon_yaml(&self, body: &str) {
        std::fs::write(self.home.join(".hboard/daemon.yaml"), body).unwrap();
    }

    fn project_yaml(&self, extra: &str) {
        self.daemon_yaml(&format!(
            "{extra}projects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}/board.db\n",
            self.project.display(),
            self.project.display()
        ));
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_env(args, &[])
    }

    fn run_env(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(bin());
        cmd.args(args)
            .env("HOME", &self.home)
            .env_remove("HBOARD_URL")
            .env("SHELL", "/bin/bash")
            .current_dir(&self.project);
        for (key, value) in env {
            cmd.env(key, value);
        }
        cmd.output().unwrap()
    }

    fn lock_pid(&self) -> Option<u32> {
        std::fs::read_to_string(self.project.join("board.db.lock"))
            .ok()?
            .lines()
            .next()?
            .trim()
            .parse()
            .ok()
    }
}

impl Drop for Layout {
    fn drop(&mut self) {
        let _ = Command::new(bin())
            .args(["stop"])
            .env("HOME", &self.home)
            .env_remove("HBOARD_URL")
            .current_dir(&self.project)
            .output();
        if let Some(pid) = self.lock_pid() {
            let _ = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn assert_ok(out: &Output, what: &str) {
    assert!(
        out.status.success(),
        "{what} failed ({:?})\nstdout:\n{}\nstderr:\n{}",
        out.status.code(),
        text(&out.stdout),
        text(&out.stderr)
    );
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

struct Stub {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Stub {
    fn start(body: &str) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let payload = body.to_string();
        let thread = std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        // On macOS, the accepted socket inherits nonblocking mode.
                        // Wait for the HTTP headers within the configured timeout.
                        sock.set_nonblocking(false).unwrap();
                        sock.set_read_timeout(Some(Duration::from_millis(200)))
                            .unwrap();
                        let mut reader = BufReader::new(&sock);
                        let mut line = String::new();
                        while matches!(reader.read_line(&mut line), Ok(n) if n > 0) {
                            if line == "\r\n" {
                                break;
                            }
                            line.clear();
                        }
                        if line != "\r\n" {
                            continue;
                        }
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                            payload.len()
                        );
                        let _ = sock.write_all(resp.as_bytes());
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
        });
        let stub = Self {
            port,
            stop,
            thread: Some(thread),
        };
        let ready = std::time::Instant::now();
        while !stub.accepts() {
            assert!(
                ready.elapsed() < Duration::from_secs(2),
                "stub did not accept"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        stub
    }

    fn accepts(&self) -> bool {
        std::net::TcpStream::connect_timeout(
            &std::net::SocketAddr::from(([127, 0, 0, 1], self.port)),
            Duration::from_millis(500),
        )
        .is_ok()
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn shell_ok(shell: &str, source: &str) {
    let dir = scratch("shell");
    let path = dir.join("snippet.sh");
    std::fs::write(&path, source).unwrap();
    let shown = path.display().to_string();
    let out = Command::new(shell).args(["-n", &shown]).output().unwrap();
    assert!(
        out.status.success(),
        "{shell} -n failed: {}",
        text(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn stale_daemon_is_reported_on_up_status_and_doctor() {
    let stub =
        Stub::start(r#"{"ok":true,"version":"0.0.1","commit":"abc123","listen":"127.0.0.1:1"}"#);
    let layout = Layout::with_board("stale");
    layout.project_yaml(&format!("listen: 127.0.0.1:{}\n", stub.port));
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt;
        let mut secret = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(layout.home.join(".hboard/ui-secret"))
            .unwrap();
        writeln!(secret, "test-secret").unwrap();
    }
    let up = layout.run(&["up", "--json"]);
    assert_ok(&up, "up against stale stub");
    let stderr = text(&up.stderr);
    assert!(stderr.contains("differs"), "{stderr}");
    assert!(stderr.contains("0.0.1 abc123"), "{stderr}");
    assert!(stderr.contains("hboard restart"), "{stderr}");
    let value: serde_json::Value = serde_json::from_slice(&up.stdout).unwrap();
    assert_eq!(value.json_field("stale"), true, "{value}");
    assert_eq!(value.json_field("started"), false, "{value}");
    let status = layout.run(&["status", "--json"]);
    assert_ok(&status, "status");
    assert!(
        text(&status.stderr).contains("differs"),
        "{}",
        text(&status.stderr)
    );
    let doctor = layout.run(&["doctor"]);
    assert!(
        text(&doctor.stdout).contains("differs"),
        "doctor stdout:\n{}\nstderr:\n{}",
        text(&doctor.stdout),
        text(&doctor.stderr)
    );
    assert!(stub.accepts(), "up must not signal the stub");
}

fn run_synced_copy(copy: &Path, layout: &Layout) -> Output {
    {
        use std::io::Write as _;
        let bytes = std::fs::read(bin()).unwrap();
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(copy)
            .unwrap();
        file.write_all(&bytes).unwrap();
        file.sync_all().unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(copy).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(copy, perms).unwrap();
    }
    let mut busy = None;
    for attempt in 0..8 {
        match Command::new(copy)
            .args(["up", "--json"])
            .env("HOME", &layout.home)
            .env_remove("HBOARD_URL")
            .env("SHELL", "/bin/bash")
            .current_dir(&layout.project)
            .output()
        {
            Ok(output) => return output,
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                busy = Some(error);
                if attempt + 1 == 8 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => panic!("copy up failed: {error}"),
        }
    }
    panic!("copy up stayed busy: {}", busy.unwrap());
}

#[test]
fn restart_unsupervised_is_unchanged() {
    let layout = Layout::with_board("restart");
    layout.project_yaml("listen: 127.0.0.1:0\npublic_url: http://100.64.0.1:9\n");
    let copy = layout.root.join("hboard-copy");
    let started = run_synced_copy(&copy, &layout);
    assert_ok(&started, "copy up");
    let first: serde_json::Value = serde_json::from_slice(&started.stdout).unwrap();
    assert_eq!(first.json_field("stale"), false, "{first}");
    assert_eq!(first.json_field("started"), true, "{first}");
    let stderr = text(&started.stderr);
    assert!(!stderr.contains("differs"), "{stderr}");
    assert!(
        stderr.contains("public_url is http://100.64.0.1:9"),
        "{stderr}"
    );
    assert!(stderr.contains("not reachable"), "{stderr}");
    assert!(
        !text(&started.stdout).contains("0.0.0.0"),
        "{}",
        text(&started.stdout)
    );
    let old_pid = layout.lock_pid().unwrap();

    let attach = layout.run(&["up", "--json"]);
    assert_ok(&attach, "attach");
    let attached: serde_json::Value = serde_json::from_slice(&attach.stdout).unwrap();
    assert_eq!(attached.json_field("stale"), false, "{attached}");
    assert_eq!(attached.json_field("started"), false, "{attached}");
    assert!(
        !text(&attach.stderr).contains("differs"),
        "{}",
        text(&attach.stderr)
    );

    // 10.1.2.3 is refused by E-CFG-043 before the probe. A tailnet address
    // still differs from the running daemon and is accepted, so `up` warns
    // and leaves the unsupervised daemon in place.
    layout.project_yaml("listen: 100.64.1.2:9\n");
    let drifted = layout.run(&["up", "--json"]);
    assert_ok(&drifted, "drifted up");
    assert!(
        text(&drifted.stderr).contains("daemon.yaml says 100.64.1.2:9"),
        "{}",
        text(&drifted.stderr)
    );
    layout.project_yaml("listen: 127.0.0.1:0\n");

    let filed = layout.run(&[
        "file",
        "--project",
        "default",
        "--kind",
        "task",
        "--title",
        "kept",
        "--criterion",
        "[test] x",
        "--workflow",
        "coding-task",
    ]);
    assert_ok(&filed, "file");
    let record = text(&filed.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("record: "))
        .unwrap()
        .trim()
        .to_string();

    let restarted = layout.run(&["restart"]);
    assert_ok(&restarted, "restart");
    let line = text(&restarted.stdout);
    assert_eq!(line.lines().count(), 1, "{line}");
    assert!(line.contains("restarted the daemon"), "{line}");
    assert!(!line.contains("stopped daemon"), "{line}");
    assert!(!pid_alive(old_pid), "old pid {old_pid} still alive");
    let new_pid = layout.lock_pid().unwrap();
    assert_ne!(new_pid, old_pid);
    assert!(line.contains(&new_pid.to_string()), "{line}");

    let addr = std::fs::read_to_string(layout.home.join(".hboard/daemon.addr")).unwrap();
    let secret = std::fs::read_to_string(layout.home.join(".hboard/ui-secret")).unwrap();
    let listed = http_get(
        &format!(
            "{}/v1/records/{}",
            addr.trim().trim_end_matches('/'),
            record.replace('#', "%23")
        ),
        secret.trim(),
    );
    assert!(listed.contains(&record), "{listed}");
}

fn exercise_supervisor(manager: &str, action: &str) -> (Layout, Output, u32) {
    let layout = Layout::with_board(manager);
    layout.project_yaml("listen: 127.0.0.1:0\n");
    assert_ok(&layout.run(&["up", "--json"]), "up");
    let pid = layout.lock_pid().unwrap();
    let dir = layout.root.join("fake-bin");
    std::fs::create_dir(&dir).unwrap();
    for (name, probe, field) in [
        ("launchctl", "print", "pid = "),
        ("systemctl", "--user show", "MainPID="),
    ] {
        let reported = if name == manager { pid } else { 0 };
        write_exe(
            &dir.join(name),
            &format!(
                "#!/bin/sh\ncase \"$*\" in\n  '{probe} '*) printf '%s\\n' '{field}{reported}';;\n  *) printf '%s\\n' \"$*\" > \"$HOME/manager-call\"\n     PATH=/usr/bin:/bin \"$TEST_HBOARD\" stop >/dev/null && PATH=/usr/bin:/bin \"$TEST_HBOARD\" up --json >/dev/null;;\nesac\n"
            ),
        );
    }
    let path = format!("{}:/usr/bin:/bin", dir.display());
    let out = layout.run_env(&[action], &[("PATH", &path), ("TEST_HBOARD", bin())]);
    (layout, out, pid)
}

#[test]
fn restart_uses_launchctl_when_supervised() {
    let (layout, out, old_pid) = exercise_supervisor("launchctl", "restart");
    assert_ok(&out, "launchctl restart");
    let uid = hboard::first_run::current_uid().unwrap();
    assert_eq!(
        std::fs::read_to_string(layout.home.join("manager-call")).unwrap(),
        format!("kickstart -k gui/{uid}/dev.hboard.daemon\n")
    );
    assert_ne!(layout.lock_pid().unwrap(), old_pid);
}

#[test]
fn restart_uses_systemctl_when_supervised() {
    let (layout, out, old_pid) = exercise_supervisor("systemctl", "restart");
    assert_ok(&out, "systemctl restart");
    assert_eq!(
        std::fs::read_to_string(layout.home.join("manager-call")).unwrap(),
        "--user restart hboard.service\n"
    );
    assert_ne!(layout.lock_pid().unwrap(), old_pid);
}

#[test]
fn stop_under_supervisor_never_lies() {
    let (layout, out, pid) = exercise_supervisor("launchctl", "stop");
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("launchctl bootout"));
    let empty: [u8; 0] = [];
    assert_eq!(out.stdout, empty);
    assert!(!layout.home.join("manager-call").exists());
    assert!(pid_alive(pid));
}

#[test]
fn restart_refuses_a_non_hboard_listener() {
    let stub = Stub::start(r#"{"ok":false}"#);
    let layout = Layout::new("foreign");
    layout.project_yaml(&format!("listen: 127.0.0.1:{}\n", stub.port));
    std::fs::write(layout.home.join(".hboard/ui-secret"), "secret\n").unwrap();
    let out = layout.run(&["restart"]);
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let stderr = text(&out.stderr);
    assert!(
        stderr.contains("answers but is not an hboard daemon"),
        "{stderr}"
    );
    assert!(
        stub.accepts(),
        "restart must not signal the foreign listener"
    );
    assert!(
        layout.lock_pid().is_none(),
        "restart must not start a daemon"
    );
}

#[test]
fn stop_is_a_noop_when_nothing_is_listening() {
    let port = free_port();
    let layout = Layout::new("noop");
    layout.project_yaml(&format!("listen: 127.0.0.1:{port}\n"));
    let out = layout.run(&["stop"]);
    assert_ok(&out, "stop");
    assert_eq!(
        text(&out.stdout).trim(),
        "hboard: no daemon is listening; stop is a no-op"
    );
}

#[test]
fn daemon_home_is_refused() {
    let root = scratch("home-as-cwd");
    let home = root.join("home");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(home.join(".hboard/daemon.yaml"), "listen: 127.0.0.1:9\n").unwrap();
    for args in [
        &["validate"][..],
        &["init"][..],
        &["up"][..],
        &["doctor"][..],
        &["daemon", "--check"][..],
        &["enroll", "--machine", "laptop"][..],
        &["grants", "planner", "--harness", "claude-code"][..],
    ] {
        let out = Command::new(bin())
            .args(args)
            .env("HOME", &home)
            .env_remove("HBOARD_URL")
            .current_dir(&home)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?} {}", text(&out.stderr));
        assert!(
            text(&out.stderr).contains(HOME_MSG),
            "{args:?} {}",
            text(&out.stderr)
        );
    }
    assert!(!home.join(".hboard/roles.yaml").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn validate_without_board_points_to_init() {
    let layout = Layout::new("missing-board");
    let out = layout.run(&["validate"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(stderr.contains(".hboard/ not found -> run hboard init"));
    assert!(!stderr.contains("E-CFG-016"));
}

#[test]
fn fresh_directory_inits_and_validates() {
    let layout = Layout::new("fresh");
    let init = layout.run(&["init"]);
    assert_ok(&init, "init");
    assert!(layout.project.join(".hboard/roles.yaml").exists());
    let validate = layout.run(&["validate"]);
    assert_ok(&validate, "validate");
    assert!(
        text(&validate.stdout).contains("OK"),
        "{}",
        text(&validate.stdout)
    );
}

#[test]
fn empty_roles_names_the_file() {
    let layout = Layout::new("empty-roles");
    assert_ok(&layout.run(&["init"]), "init");
    let roles = layout.project.join(".hboard/roles.yaml");
    std::fs::write(&roles, "roles: {}\n").unwrap();
    let workflows = layout.project.join(".hboard/workflows");
    std::fs::create_dir_all(&workflows).unwrap();
    std::fs::write(
        workflows.join("coding-task.yaml"),
        "name: coding-task\napplies_to: task\nflow:\n  - step: builder.implement\n",
    )
    .unwrap();
    let out = layout.run(&["validate"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let stderr = text(&out.stderr);
    let expected = format!("{}:1: E-CFG-010: no roles defined", roles.display());
    assert!(stderr.contains(&expected), "{stderr}");
}

#[test]
fn demo_stop_refuses_an_unmarked_home() {
    let layout = Layout::new("not-a-demo");
    let out = layout.run(&["demo", "stop", "--home", "."]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("not an isolated demo home"));
}

#[test]
fn status_before_first_start_points_to_up() {
    let layout = Layout::new("never-started");
    let out = layout.run(&["status", "--url", "http://127.0.0.1:0"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("daemon has never been started -> run hboard up"));
    assert_eq!(stderr.matches("hboard up").count(), 1);
}

#[test]
fn daemon_check_names_projects_and_an_empty_list() {
    let layout = Layout::with_board("check");
    layout.project_yaml("listen: 127.0.0.1:9\n");
    let out = layout.run(&["daemon", "--check"]);
    assert_ok(&out, "check");
    let stdout = text(&out.stdout);
    let mut lines = stdout.lines();
    let first = lines.next().unwrap_or("");
    assert!(first.starts_with("project default:"), "{stdout}");
    assert!(
        first.contains(&layout.project.display().to_string()),
        "{first}"
    );
    assert!(first.contains("builder"), "{first}");
    assert!(first.contains("reviewer"), "{first}");
    assert_eq!(lines.next(), Some("ok"), "{stdout}");

    let empty = Layout::new("empty-projects");
    assert_ok(&empty.run(&["init"]), "init empty");
    empty.daemon_yaml("listen: 127.0.0.1:9\nprojects: []\n");
    let out = empty.run(&["daemon", "--check"]);
    assert_ok(&out, "empty check");
    let stdout = text(&out.stdout);
    assert!(
        stdout.contains("the current directory is the project"),
        "{stdout}"
    );
    assert!(
        stdout.ends_with("ok\n") || stdout.ends_with("ok"),
        "{stdout}"
    );
}

#[test]
fn enroll_prints_bash_and_fish_and_launch_hides_the_token() {
    let layout = Layout::with_board("enroll");
    layout.project_yaml("listen: 127.0.0.1:0\n");
    assert_ok(&layout.run(&["up", "--json"]), "up");

    let bash = layout.run(&[
        "enroll",
        "--all",
        "--machine",
        "laptop",
        "--harness",
        "claude-code",
        "--shell",
        "bash",
    ]);
    assert_ok(&bash, "enroll bash");
    let bash_out = text(&bash.stdout);
    shell_ok(
        "bash",
        bash_out
            .lines()
            .find(|line| line.starts_with("while "))
            .unwrap(),
    );
    assert!(
        bash_out.lines().any(|line| line
            .contains("claude --settings ./.hboard/harness/builder.settings.json")
            && line.ends_with(" -- go")),
        "{bash_out}"
    );
    assert!(
        bash_out.contains("claude --settings ./.hboard/harness/reviewer.settings.json"),
        "{bash_out}"
    );
    assert!(!bash_out.contains("set -gx "), "{bash_out}");
    let builder_settings = layout.project.join(".hboard/harness/builder.settings.json");
    let reviewer_settings = layout
        .project
        .join(".hboard/harness/reviewer.settings.json");
    assert!(builder_settings.exists());
    assert!(reviewer_settings.exists());
    let builder_json = std::fs::read_to_string(&builder_settings).unwrap();
    assert!(
        builder_json.contains("Edit(.hboard/worktrees/builder/**)"),
        "{builder_json}"
    );
    assert!(!builder_json.contains("\"Edit\""), "{builder_json}");
    let reviewer_json = std::fs::read_to_string(&reviewer_settings).unwrap();
    assert!(reviewer_json.contains("\"Edit\""), "{reviewer_json}");
    assert!(
        reviewer_json.contains("not an OS sandbox"),
        "{reviewer_json}"
    );

    let fish = layout.run(&[
        "enroll",
        "--all",
        "--machine",
        "other",
        "--harness",
        "codex",
        "--shell",
        "fish",
    ]);
    assert_ok(&fish, "enroll fish");
    let fish_out = text(&fish.stdout);
    shell_ok(
        "fish",
        fish_out
            .lines()
            .find(|line| line.starts_with("while "))
            .unwrap(),
    );
    assert!(fish_out.contains("set -gx $hboard_pair[1]"));
    assert!(
        fish_out
            .lines()
            .any(|line| line.ends_with("codex --profile hboard-builder go")),
        "{fish_out}"
    );
    assert!(
        fish_out.contains("codex --profile hboard-reviewer"),
        "{fish_out}"
    );
    assert!(!fish_out.contains("codex --config"), "{fish_out}");
    let builder_toml =
        std::fs::read_to_string(layout.project.join(".hboard/harness/builder.toml")).unwrap();
    assert!(
        builder_toml.contains("sandbox_mode = \"workspace-write\""),
        "{builder_toml}"
    );
    assert!(builder_toml.contains("not a write limit"), "{builder_toml}");
    let reviewer_toml =
        std::fs::read_to_string(layout.project.join(".hboard/harness/reviewer.toml")).unwrap();
    assert!(
        reviewer_toml.contains("sandbox_mode = \"read-only\""),
        "{reviewer_toml}"
    );
    assert!(layout
        .home
        .join(".codex/hboard-builder.config.toml")
        .exists());

    let env = std::fs::read_to_string(layout.home.join(".hboard/env/builder.env")).unwrap();
    let builder_token = env
        .lines()
        .find_map(|line| line.strip_prefix("HBOARD_TOKEN="))
        .unwrap()
        .to_owned();
    assert!(!fish_out.contains(&builder_token));

    let record = layout.root.join("launch-record");
    let fake_bin = layout.root.join("fake-bin");
    std::fs::create_dir(&fake_bin).unwrap();
    write_exe(
        &fake_bin.join("claude"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" > \"$RECORD\"\nprintf '%s\\n' \"${HBOARD_TOKEN-}\" >> \"$RECORD\"\nprintf '%s\\n' launched\n",
    );
    write_exe(
        &fake_bin.join("codex"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" > \"$RECORD\"\nprintf '%s\\n' \"${HBOARD_TOKEN-}\" >> \"$RECORD\"\nprintf '%s\\n' launched\n",
    );
    let fake_path = fake_bin.display().to_string();
    let record_path = record.display().to_string();
    let launched = layout.run_env(
        &["launch", "builder"],
        &[
            ("PATH", fake_path.as_str()),
            ("RECORD", record_path.as_str()),
        ],
    );
    assert_ok(&launched, "launch");
    assert_eq!(text(&launched.stdout).trim(), "launched");
    assert!(!text(&launched.stdout).contains(&builder_token));
    assert!(!text(&launched.stderr).contains(&builder_token));
    let recorded = std::fs::read_to_string(&record).unwrap();
    let mut lines = recorded.lines();
    let argv = lines.next().unwrap_or("");
    let env_token = lines.next().unwrap_or("");
    assert_eq!(argv, "--profile hboard-builder");
    assert!(!argv.contains(&builder_token), "{argv}");
    assert_eq!(env_token, builder_token);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let env_path = layout.home.join(".hboard/env/builder.env");
        let mut perms = std::fs::metadata(&env_path).unwrap().permissions();
        perms.set_mode(0o644);
        std::fs::set_permissions(&env_path, perms).unwrap();
        let refused = layout.run(&["launch", "builder", "--harness", "codex"]);
        assert_eq!(refused.status.code(), Some(1), "{}", text(&refused.stderr));
        assert!(
            text(&refused.stderr).contains("is not mode 600"),
            "{}",
            text(&refused.stderr)
        );
        assert!(!text(&refused.stderr).contains(&builder_token));
    }

    std::fs::write(&reviewer_settings, "{}\n").unwrap();
    let doctor = layout.run(&["doctor"]);
    assert!(
        text(&doctor.stdout).contains("does not match roles.yaml"),
        "{}",
        text(&doctor.stdout)
    );

    let qr_bin = layout.root.join("no-qr");
    std::fs::create_dir(&qr_bin).unwrap();
    let qr_path = qr_bin.display().to_string();
    let pair = layout.run_env(
        &["pair", "--qr", "--label", "phone"],
        &[("PATH", qr_path.as_str())],
    );
    assert_ok(&pair, "pair");
    let pair_out = text(&pair.stdout);
    assert!(pair_out.contains("/pair?code="), "{pair_out}");
    assert!(
        pair_out.contains("valid for 5 minutes and works once"),
        "{pair_out}"
    );
    let pair_err = text(&pair.stderr);
    assert!(pair_err.contains("brew install qrencode"), "{pair_err}");
    assert!(pair_err.contains("apt install qrencode"), "{pair_err}");
}

fn pid_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .is_ok_and(|status| status.success())
}

fn http_get(url: &str, secret: &str) -> String {
    let rest = url.trim_start_matches("http://");
    let (hostport, path) = rest.split_once('/').unwrap_or((rest, ""));
    let mut stream = std::net::TcpStream::connect(hostport).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let request = format!(
        "GET /{path} HTTP/1.1\r\nHost: {hostport}\r\nCookie: hboard_ui={secret}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut body = String::new();
    let _ = stream.read_to_string(&mut body);
    body
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one daemon runs both pairings and the refusal"
)]
async fn reverse_harness_pairing_accepted_and_same_family_refused() {
    let layout = Layout::with_board("pairings");
    layout.project_yaml("listen: 127.0.0.1:0\n");
    let up = layout.run(&["up", "--json"]);
    assert_ok(&up, "up");
    let value: serde_json::Value = serde_json::from_slice(&up.stdout).unwrap();
    let base = value
        .json_field("url")
        .as_str()
        .unwrap()
        .trim_end_matches('/')
        .to_string();

    let builder = token_of(&layout, "builder", "laptop-a");
    let reviewer = token_of(&layout, "reviewer", "laptop-b");
    let client = reqwest::Client::new();
    let record = file_record(&layout, &base, "reverse");
    let b = call(
        &client,
        &base,
        "join",
        &builder,
        "j-b",
        serde_json::json!({"harness": "codex", "model": "gpt-5", "team": "implementation", "role": "builder"}),
    )
    .await;
    let b = b.json_field("session_id").as_str().unwrap().to_string();
    let r = call(
        &client,
        &base,
        "join",
        &reviewer,
        "j-r",
        serde_json::json!({"harness": "claude-code", "model": "claude-sonnet-4", "team": "implementation", "role": "reviewer"}),
    )
    .await;
    let r = r.json_field("session_id").as_str().unwrap().to_string();
    let claim = call(
        &client,
        &base,
        "claim_next",
        &builder,
        "c1",
        serde_json::json!({"session_id": b, "record_id": record}),
    )
    .await;
    let step = claim.json_field("step_id").as_str().unwrap().to_string();
    call(
        &client,
        &base,
        "submit",
        &builder,
        "s1",
        serde_json::json!({"session_id": b, "step_id": step, "commit": "abc", "evidence": EV_OK}),
    )
    .await;
    call(
        &client,
        &base,
        "claim_next",
        &reviewer,
        "c2",
        serde_json::json!({"session_id": r, "record_id": record}),
    )
    .await;
    let accepted = call(
        &client,
        &base,
        "verify",
        &reviewer,
        "v1",
        serde_json::json!({"session_id": r, "step_id": step, "decision": "accept", "note": "ok"}),
    )
    .await;
    assert_eq!(accepted.json_field("state"), "accepted");

    let builder_same = token_of(&layout, "builder", "laptop-c");
    let reviewer_same = token_of(&layout, "reviewer", "laptop-d");
    let record_same = file_record(&layout, &base, "same-family");
    let b = call(
        &client,
        &base,
        "join",
        &builder_same,
        "j-b2",
        serde_json::json!({"harness": "claude-code", "model": "claude-sonnet-4", "team": "implementation", "role": "builder"}),
    )
    .await;
    let b = b.json_field("session_id").as_str().unwrap().to_string();
    let r = call(
        &client,
        &base,
        "join",
        &reviewer_same,
        "j-r2",
        serde_json::json!({"harness": "claude-code", "model": "claude-sonnet-4", "team": "implementation", "role": "reviewer"}),
    )
    .await;
    let r = r.json_field("session_id").as_str().unwrap().to_string();
    let claim = call(
        &client,
        &base,
        "claim_next",
        &builder_same,
        "c3",
        serde_json::json!({"session_id": b, "record_id": record_same}),
    )
    .await;
    let step = claim.json_field("step_id").as_str().unwrap().to_string();
    call(
        &client,
        &base,
        "submit",
        &builder_same,
        "s2",
        serde_json::json!({"session_id": b, "step_id": step, "commit": "def", "evidence": EV_OK}),
    )
    .await;
    call(
        &client,
        &base,
        "claim_next",
        &reviewer_same,
        "c4",
        serde_json::json!({"session_id": r, "record_id": record_same}),
    )
    .await;
    let refused = post(
        &client,
        &base,
        "verify",
        &reviewer_same,
        "v-same",
        serde_json::json!({"session_id": r, "step_id": step, "decision": "accept", "note": "same family"}),
    )
    .await;
    assert_eq!(refused.json_field("ok"), false, "{refused}");
    assert_eq!(
        refused.json_field("error").json_field("code"),
        "same_family",
        "{refused}"
    );
}

fn token_of(layout: &Layout, role: &str, machine: &str) -> String {
    let out = layout.run(&[
        "token",
        "create",
        "--role",
        role,
        "--machine",
        machine,
        "--project",
        "default",
    ]);
    assert_ok(&out, "token create");
    text(&out.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("token: "))
        .unwrap()
        .trim()
        .to_string()
}

fn file_record(layout: &Layout, base: &str, title: &str) -> String {
    let out = layout.run(&[
        "file",
        "--url",
        base,
        "--project",
        "default",
        "--kind",
        "task",
        "--title",
        title,
        "--criterion",
        "[test] x",
        "--workflow",
        "coding-task",
    ]);
    assert_ok(&out, "file");
    text(&out.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("record: "))
        .unwrap()
        .trim()
        .to_string()
}

async fn post(
    client: &reqwest::Client,
    base: &str,
    tool: &str,
    token: &str,
    key: &str,
    body: serde_json::Value,
) -> serde_json::Value {
    client
        .post(format!("{base}/v1/call/{tool}"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Idempotency-Key", key)
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn call(
    client: &reqwest::Client,
    base: &str,
    tool: &str,
    token: &str,
    key: &str,
    body: serde_json::Value,
) -> serde_json::Value {
    let value = post(client, base, tool, token, key, body).await;
    assert_eq!(value.json_field("ok"), true, "tool {tool} failed: {value}");
    value.json_field("result").clone()
}

fn domain_layout(tag: &str) -> Layout {
    let layout = Layout::new(tag);
    copy_dir(
        &repo_root().join("examples/hboard"),
        &layout.project.join(".hboard"),
    );
    layout.project_yaml("listen: 127.0.0.1:0\n");
    layout
}

#[test]
fn enroll_domain_forms_preserve_the_old_goldens_and_append_the_scope() {
    let layout = domain_layout("enroll-domains");
    let roles = layout.project.join(".hboard/roles.yaml");
    let config = std::fs::read_to_string(&roles).unwrap();
    // Use the builder check in the existing settings golden.
    std::fs::write(
        &roles,
        config.replacen(
            "check: \"cargo test\"",
            "check: \"cargo test --workspace\"",
            1,
        ),
    )
    .unwrap();
    assert_ok(&layout.run(&["up", "--json"]), "up");
    for (machine, harness, args, expected) in [
        (
            "single",
            "claude-code",
            vec!["--domain", "code"],
            vec!["code"],
        ),
        (
            "repeated",
            "claude-code",
            vec![
                "--domain",
                " product ",
                "--domain",
                "code",
                "--domain",
                "code",
            ],
            vec!["code", "product"],
        ),
        (
            "comma",
            "codex",
            vec!["--domain", "code, product"],
            vec!["code", "product"],
        ),
        ("implicit", "none", vec![], vec!["code"]),
    ] {
        let mut command = vec![
            "enroll",
            "builder",
            "--machine",
            machine,
            "--harness",
            harness,
            "--dir",
            machine,
            "--json",
        ];
        command.extend(args);
        let output = layout.run(&command);
        assert!(
            output.status.success(),
            "enroll {machine}: {}",
            text(&output.stderr)
        );
        let store =
            hboard_sqlite::SqliteStore::open(layout.project.join("board.db").to_str().unwrap())
                .unwrap();
        let scopes =
            hboard_core::store::Store::agent_domains(&store, &format!("builder-{machine}"))
                .unwrap();
        assert_eq!(scopes, expected);
    }
    let generated = |path| std::fs::read_to_string(layout.project.join(path)).unwrap();
    assert_eq!(
        generated("single/.mcp.json"),
        include_str!("golden/enroll-single.mcp.json")
    );
    assert_eq!(
        generated("repeated/.mcp.json"),
        include_str!("golden/enroll-two-domains.mcp.json")
    );
    assert_eq!(
        generated("comma/builder.toml"),
        include_str!("golden/enroll-two-domains.toml")
    );
    assert_eq!(
        generated("repeated/builder.settings.json"),
        generated("single/builder.settings.json")
    );
    assert_eq!(
        generated("single/builder.settings.json"),
        include_str!("golden/enroll-single.settings.json")
    );
    assert_unknown_enrollment(&layout);
    assert_scope_refresh_on_rotation(&layout);
}

fn assert_scope_refresh_on_rotation(layout: &Layout) {
    for (machine, harness, path, golden) in [
        (
            "repeated",
            "claude-code",
            "repeated/.mcp.json",
            include_str!("golden/enroll-single.mcp.json"),
        ),
        (
            "comma",
            "codex",
            "comma/builder.toml",
            include_str!("golden/builder.toml"),
        ),
    ] {
        let output = layout.run(&[
            "enroll",
            "builder",
            "--machine",
            machine,
            "--harness",
            harness,
            "--dir",
            machine,
            "--rotate",
            "--domain",
            "product",
            "--json",
        ]);
        assert!(
            output.status.success(),
            "rotate {machine}: {}",
            text(&output.stderr)
        );
        assert_eq!(
            std::fs::read_to_string(layout.project.join(path))
                .unwrap()
                .trim_end(),
            golden.trim_end(),
            "old scope survived rotation",
        );
    }
}

fn assert_unknown_enrollment(layout: &Layout) {
    let refused = layout.run(&[
        "enroll",
        "builder",
        "--machine",
        "unknown",
        "--harness",
        "claude-code",
        "--dir",
        "unknown",
        "--domain",
        "absent",
        "--json",
    ]);
    assert!(
        !refused.status.success(),
        "unknown domain enrollment succeeded"
    );
    assert!(
        text(&refused.stderr).contains("unknown_domain"),
        "expected domain refusal"
    );
    assert!(
        !layout.project.join("unknown").exists(),
        "refused enrollment wrote a harness file"
    );
    let store = hboard_sqlite::SqliteStore::open(layout.project.join("board.db").to_str().unwrap())
        .unwrap();
    assert_eq!(
        hboard_core::store::Store::list_agents(&store)
            .unwrap()
            .len(),
        4,
        "refused enrollment created a token"
    );
}

#[test]
fn token_create_validates_domains_before_opening_the_direct_database() {
    let layout = domain_layout("token-domains");
    let base = [
        "token",
        "create",
        "--direct",
        "--role",
        "builder",
        "--machine",
        "direct",
        "--domain",
    ];
    let mut command = base.to_vec();
    command.push("absent");
    let refused = layout.run(&command);
    assert!(!refused.status.success());
    assert!(text(&refused.stderr).contains("unknown_domain"));
    assert!(!layout.project.join("board.db").exists());

    let mut command = base.to_vec();
    command.extend(["product,code", "--domain", "product"]);
    let created = layout.run(&command);
    assert!(created.status.success(), "{}", text(&created.stderr));
    let store = hboard_sqlite::SqliteStore::open(layout.project.join("board.db").to_str().unwrap())
        .unwrap();
    assert_eq!(
        hboard_core::store::Store::agent_domains(&store, "builder-direct").unwrap(),
        ["code", "product"]
    );

    let unconfigured = Layout::new("token-default");
    unconfigured.project_yaml("listen: 127.0.0.1:0\n");
    let created = unconfigured.run(&[
        "token",
        "create",
        "--direct",
        "--role",
        "builder",
        "--machine",
        "bare",
    ]);
    assert!(created.status.success(), "{}", text(&created.stderr));
    let store =
        hboard_sqlite::SqliteStore::open(unconfigured.project.join("board.db").to_str().unwrap())
            .unwrap();
    assert_eq!(
        hboard_core::store::Store::agent_domains(&store, "builder-bare").unwrap(),
        ["default"]
    );
}

fn shim_domain_join(layout: &Layout, base: &str, token: &str, scope: &str) -> serde_json::Value {
    use std::process::Stdio;
    let mut child = Command::new(bin())
        .arg("mcp")
        .env("HOME", &layout.home)
        .env("HBOARD_URL", base)
        .env("HBOARD_PROJECT", "default")
        .env("HBOARD_TOKEN", token)
        .env("HBOARD_DOMAINS", scope)
        .env_remove("HBOARD_TRACE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "join", "arguments": {
                "harness": "codex", "model": "gpt-5", "team": "implementation", "role": "builder"
            }}
        })
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "shim process failed");
    assert!(
        !text(&output.stderr).contains(token),
        "shim printed a credential"
    );
    let rpc: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    serde_json::from_str(
        rpc.pointer("/result/content/0/text")
            .and_then(serde_json::Value::as_str)
            .unwrap(),
    )
    .unwrap()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one credential is followed through join, reporting and catalog removal"
)]
async fn domain_joins_and_doctor_use_the_daemon_held_scope() {
    use serde_json::{json, Value};
    let layout = domain_layout("join-domains");
    let url = || {
        let up = layout.run(&["up", "--json"]);
        assert_ok(&up, "up");
        serde_json::from_slice::<Value>(&up.stdout)
            .unwrap()
            .json_field("url")
            .as_str()
            .unwrap()
            .to_owned()
    };
    let base = url();
    let output = layout.run(&[
        "token",
        "create",
        "--role",
        "builder",
        "--machine",
        "scoped",
        "--domain",
        "code,product",
    ]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    let token_text = text(&output.stdout);
    let token = token_text
        .lines()
        .find_map(|line| line.strip_prefix("token: "))
        .unwrap();
    let client = reqwest::Client::new();
    let body = json!({"harness":"codex","model":"gpt-5","team":"implementation","role":"builder"});
    let scoped = |names| {
        let mut body = body.clone();
        body.as_object_mut()
            .unwrap()
            .insert("domains".into(), names);
        body
    };
    let legacy = call(&client, &base, "join", token, "old-shim", body.clone()).await;
    let subset = call(
        &client,
        &base,
        "join",
        token,
        "subset",
        scoped(json!([" code ", "code"])),
    )
    .await;
    let refused = post(
        &client,
        &base,
        "join",
        token,
        "unauthorized",
        scoped(json!(["ops"])),
    )
    .await;
    assert_eq!(
        refused.pointer("/error/code"),
        Some(&json!("domain_not_allowed"))
    );
    assert_eq!(
        refused.pointer("/error/rule"),
        Some(&json!(
            "Requested domains outside the token scope: ops. Allowed domains: code, product."
        ))
    );
    assert_eq!(
        shim_domain_join(&layout, &base, token, "ops"),
        refused.json_field("error").clone()
    );
    for (key, names, error) in [
        ("unknown", json!(["absent"]), "unknown_domain"),
        ("wrong-case", json!(["Code"]), "unknown_domain"),
        ("empty", json!([]), "invalid_domains"),
    ] {
        let response = post(&client, &base, "join", token, key, scoped(names)).await;
        assert_eq!(response.pointer("/error/code"), Some(&json!(error)));
    }
    let shim = shim_domain_join(&layout, &base, token, " code, code ");
    let empty_env = shim_domain_join(&layout, &base, token, "");
    let secret = std::fs::read_to_string(layout.home.join(".hboard/ui-secret")).unwrap();
    for route in ["/v1/agents", "/v1/agents/all"] {
        let raw = client
            .get(format!("{base}{route}"))
            .header("Cookie", format!("hboard_ui={}", secret.trim()))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(!raw.contains(token), "agents view printed a credential");
        let view: Value = serde_json::from_str(&raw).unwrap();
        let project = view.pointer("/identities/0/projects/0").unwrap();
        assert_eq!(
            project.json_field("allowed_domains"),
            &json!(["code", "product"])
        );
        let sessions = project.json_field("sessions").as_array().unwrap();
        assert_eq!(sessions.len(), 4);
        for (joined, domains) in [
            (&legacy, json!(["code", "product"])),
            (&subset, json!(["code"])),
            (&shim, json!(["code"])),
            (&empty_env, json!(["code", "product"])),
        ] {
            let session = sessions
                .iter()
                .find(|session| session.json_field("id") == joined.json_field("session_id"))
                .unwrap();
            assert_eq!(session.json_field("domains"), &domains);
        }
    }
    assert_ok(&layout.run(&["stop"]), "stop");
    let catalog = layout.project.join(".hboard/domains.yaml");
    let text_without_product = std::fs::read_to_string(&catalog).unwrap();
    let (beginning, rest) = text_without_product.split_once("  product:\n").unwrap();
    let (_, ending) = rest.split_once("  growth:\n").unwrap();
    std::fs::write(catalog, format!("{beginning}  growth:\n{ending}")).unwrap();
    let base = url();
    let doctor = layout.run(&["doctor"]);
    let doctor_out = text(&doctor.stdout);
    assert!(doctor_out.contains("token builder-scoped allowed domains [code, product]"));
    assert!(doctor_out.contains("missing from domains.yaml: product"));
    assert!(doctor_out.contains("domains [code]"));
    assert!(
        !doctor_out.contains(token) && !text(&doctor.stderr).contains(token),
        "doctor printed a credential"
    );
    let response = post(
        &client,
        &base,
        "join",
        token,
        "stale",
        scoped(json!(["product"])),
    )
    .await;
    assert_eq!(
        response.pointer("/error/code"),
        Some(&json!("unknown_domain"))
    );
    let log = std::fs::read_to_string(layout.home.join(".hboard/daemon.log")).unwrap();
    assert!(!log.contains(token), "daemon log contained a credential");
}
