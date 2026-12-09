#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! S2: `hboard up`, init from the embedded examples (no source tree), the
//! daemon.addr discovery file, and the URL resolution order. All process
//! tests use a temporary HOME, a temporary project cwd and port 0.

use hboard::up::{resolve_url_order, url_answers};
use hboard::JsonField;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

#[test]
fn invalid_daemon_config_prevents_probe() {
    let fixture = Fixture::new("invalid-config");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::fs::write(fixture.home.join(".hboard/daemon.yaml"), "typo: true\n").unwrap();
    std::fs::write(hboard::up::daemon_addr_path(&fixture.home), &url).unwrap();
    for args in [
        &["up"][..],
        &["up", "--foreground"],
        &["status", "--url", &url],
        &["doctor"],
        &["stop"],
        &["restart"],
    ] {
        let output = fixture
            .command(env!("CARGO_BIN_EXE_hboard"))
            .env("HBOARD_URL", &url)
            .args(args)
            .output()
            .unwrap();
        let mut connections = 0;
        loop {
            match listener.accept() {
                Ok(_) => connections += 1,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) => panic!("accept: {error}"),
            }
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        eprintln!("{args:?}: connections={connections}; {stderr}{stdout}");
        assert_eq!(connections, 0, "{args:?}");
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr.contains("E-CFG-082") || stdout.contains("E-CFG-082"),
            "{args:?}: {stderr}{stdout}"
        );
    }
}

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

/// One temporary directory per process test. Keep it until its detached
/// daemon has released the database lock.
struct Fixture {
    root: PathBuf,
    home: PathBuf,
    proj: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = loop {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("hboard-s2-{tag}-{}-{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => break dir,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("create {}: {e}", dir.display()),
            }
        };
        let fixture = Self {
            home: root.join("home"),
            proj: root.join("project"),
            root,
        };
        std::fs::create_dir_all(fixture.home.join(".hboard")).unwrap();
        std::fs::create_dir(&fixture.proj).unwrap();
        fixture
    }

    fn configured(tag: &str, settings: &str) -> Self {
        let fixture = Self::new(tag);
        std::fs::write(
            fixture.home.join(".hboard/daemon.yaml"),
            format!(
                "{settings}projects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}/board.db\n",
                fixture.proj.display(),
                fixture.proj.display()
            ),
        )
        .unwrap();
        fixture
    }

    fn command(&self, bin: impl AsRef<Path>) -> Command {
        let mut cmd = Command::new(bin.as_ref());
        cmd.env_remove("HBOARD_URL")
            .env("HOME", &self.home)
            .current_dir(&self.proj);
        cmd
    }

    fn up(&self, args: &[&str]) -> std::process::Output {
        self.command(env!("CARGO_BIN_EXE_hboard"))
            .arg("up")
            .args(args)
            .output()
            .unwrap()
    }

    fn daemon_pid(&self) -> Option<u32> {
        std::fs::read_to_string(self.proj.join("board.db.lock"))
            .ok()?
            .lines()
            .next()?
            .trim()
            .parse()
            .ok()
    }

    fn stop_daemon(&self) {
        let Ok(lock) = std::fs::File::open(self.proj.join("board.db.lock")) else {
            return;
        };
        if !matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
            return;
        }
        if let Some(pid) = self.daemon_pid() {
            let killed = Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .status()
                .is_ok_and(|status| status.success());
            if killed {
                // A detached daemon cannot be reaped by the test. Wait for
                // the OS to release its project lock before deleting files.
                let _ = lock.lock();
            }
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop_daemon();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct Foreground(std::process::Child);

impl Drop for Foreground {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn status_answers(url: &str, secret: &str) -> bool {
    let c = reqwest::Client::new();
    c.get(format!("{url}/v1/status"))
        .header("cookie", format!("hboard_ui={secret}"))
        .send()
        .await
        .is_ok_and(|r| r.status() == 200)
}

fn secret_of(home: &Path) -> String {
    std::fs::read_to_string(home.join(".hboard/ui-secret"))
        .unwrap()
        .trim()
        .to_string()
}

#[test]
fn no_cargo_manifest_dir_in_hboard_src() {
    // S2: the binary must not depend on the source tree at runtime.
    let src = repo_root().join("crates/hboard/src");
    let mut stack = vec![src];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&p).unwrap();
                assert!(
                    !text.contains("CARGO_MANIFEST_DIR"),
                    "{} still references CARGO_MANIFEST_DIR",
                    p.display()
                );
            }
        }
    }
}

#[test]
fn resolve_url_order_priority() {
    let d = "http://127.0.0.1:9999";
    // --url beats everything
    assert_eq!(
        resolve_url_order(
            Some("http://x:1"),
            Some("http://e:2"),
            Some(d),
            true,
            Some("127.0.0.1:3")
        ),
        "http://x:1"
    );
    // HBOARD_URL next
    assert_eq!(
        resolve_url_order(
            None,
            Some("http://e:2/"),
            Some(d),
            true,
            Some("127.0.0.1:3")
        ),
        "http://e:2"
    );
    // daemon.addr only when it answers
    assert_eq!(
        resolve_url_order(None, None, Some(d), true, Some("127.0.0.1:3")),
        d
    );
    assert_eq!(
        resolve_url_order(None, None, Some(d), false, Some("127.0.0.1:3")),
        "http://127.0.0.1:3"
    );
    // listen from daemon.yaml, then the default
    assert_eq!(
        resolve_url_order(None, None, None, false, Some("0.0.0.0:7878")),
        "http://0.0.0.0:7878"
    );
    assert_eq!(
        resolve_url_order(None, None, None, false, None),
        "http://127.0.0.1:7878"
    );
}

#[test]
fn url_answers_checks_tcp() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    assert!(url_answers(&format!("http://{addr}")));
    drop(l);
    // Port 1 is never bound in tests: connect is refused there.
    assert!(
        !url_answers("http://127.0.0.1:1"),
        "closed port must not answer"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn up_on_empty_home_starts_daemon_and_status_answers() {
    let fixture = Fixture::configured("start", "listen: 127.0.0.1:0\n");
    let out = fixture.up(&["--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v.json_field("started"), true);
    let url = v.json_field("url").as_str().unwrap();
    assert!(v.json_field("pid").as_u64().unwrap() > 0);
    assert_eq!(v.json_field("pid"), fixture.daemon_pid().unwrap());
    // `hboard up` writes the minimal project. Workflows arrive with domain add.
    assert!(fixture.proj.join(".hboard/roles.yaml").exists());
    assert!(!fixture
        .proj
        .join(".hboard/workflows/coding-task.yaml")
        .exists());
    assert!(fixture.home.join(".hboard/daemon.yaml").exists());
    assert!(fixture.home.join(".hboard/daemon.log").exists());
    // The discovery file exists, mode 600, one line with the real address.
    let addr_file = fixture.home.join(".hboard/daemon.addr");
    assert!(addr_file.exists(), "daemon.addr written after bind");
    let content = std::fs::read_to_string(&addr_file).unwrap();
    assert_eq!(content.trim(), url);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&addr_file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    // GET /v1/status with the file secret answers 200.
    assert!(
        status_answers(url, &secret_of(&fixture.home)).await,
        "status 200 at {url}"
    );
    // Graceful stop removes the discovery file.
    let pid = fixture.daemon_pid().unwrap();
    let _ = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .output();
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(5) {
        if !addr_file.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(!addr_file.exists(), "daemon.addr removed on graceful exit");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn second_up_attaches_and_after_kill9_starts_new() {
    let fixture = Fixture::configured("attach", "listen: 127.0.0.1:0\n");
    let first = fixture.up(&["--json"]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let v1: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    let url1 = v1.json_field("url").as_str().unwrap();
    let pid1 = v1.json_field("pid").as_u64().unwrap();
    // Second up attaches: same URL, started false, same pid (from the db lock).
    let out = fixture.up(&["--json"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v2: serde_json::Value =
        serde_json::from_str(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
    assert_eq!(v2.json_field("started"), false);
    assert_eq!(v2.json_field("url").as_str().unwrap(), url1);
    assert_eq!(
        v2.json_field("pid").as_u64().unwrap(),
        pid1,
        "attach reports the lock holder pid"
    );
    // kill -9: the OS releases the lock; up starts a fresh daemon.
    fixture.stop_daemon();
    let out = fixture.up(&["--json"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v3: serde_json::Value =
        serde_json::from_str(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
    assert_eq!(v3.json_field("started"), true);
    let pid3 = v3.json_field("pid").as_u64().unwrap();
    assert_ne!(pid3, pid1);
    assert!(
        status_answers(
            v3.json_field("url").as_str().unwrap(),
            &secret_of(&fixture.home)
        )
        .await
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn up_exit_3_on_foreign_listener() {
    // A plain TCP listener that answers HTTP 200 with a short body.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let _ =
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi");
        }
    });
    let fixture = Fixture::configured("foreign", &format!("listen: {addr}\n"));
    let out = fixture.up(&[]);
    assert_eq!(out.status.code(), Some(3), "status: {:?}", out.status);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains(&format!("http://{addr}")),
        "names the address: {err}"
    );
    // Nothing was started: no discovery file, no log.
    assert!(!fixture.home.join(".hboard/daemon.addr").exists());
    assert!(!fixture.home.join(".hboard/daemon.log").exists());
}

#[test]
fn up_exit_1_on_corrupt_daemon_yaml() {
    // A corrupt file has no listen, so resolution would fall through to
    // 127.0.0.1:7878. Aim the probe at a port nothing owns. `up` has no
    // --url flag; Fixture::command strips HBOARD_URL, so set it after.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let fixture = Fixture::new("corrupt");
    std::fs::write(
        fixture.home.join(".hboard/daemon.yaml"),
        "listen: [unclosed\n",
    )
    .unwrap();
    let url = format!("http://127.0.0.1:{port}");
    let out = fixture
        .command(env!("CARGO_BIN_EXE_hboard"))
        .arg("up")
        .env("HBOARD_URL", &url)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "status: {:?}", out.status);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("E-CFG"),
        "log tail carries the config error: {err}"
    );
    assert!(!err.contains("listening on"), "must not have bound: {err}");
}

#[test]
fn up_foreground_prints_url_and_exits_zero_on_sigterm() {
    let fixture = Fixture::configured("fg", "listen: 127.0.0.1:0\n");
    let mut child = Foreground(
        fixture
            .command(env!("CARGO_BIN_EXE_hboard"))
            .args(["up", "--foreground"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let child = &mut child.0;
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(line.contains("is running at http://"), "{line:?}");
    let pid = child.id();
    let _ = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .output();
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "no exit in 10s"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(
        status.success(),
        "foreground exits 0 on SIGTERM: {status:?}"
    );
}

#[test]
fn init_from_installed_binary_in_empty_dir() {
    // Copy the release/debug binary into an empty dir: no source tree, no
    // CARGO_MANIFEST_DIR at runtime.
    let fixture = Fixture::new("bin");
    let bin = fixture.root.join("hboard-copy");
    std::fs::copy(env!("CARGO_BIN_EXE_hboard"), &bin).unwrap();
    let out = fixture
        .command(&bin)
        .args(["init", "--domain", "code", "--param", "check=cargo test"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(fixture.proj.join(".hboard/roles.yaml").exists());
    assert!(fixture.proj.join(".hboard/teams.yaml").exists());
    assert!(fixture
        .proj
        .join(".hboard/workflows/coding-task.yaml")
        .exists());
    assert!(fixture.home.join(".hboard/daemon.yaml").exists());
    // validate passes on the result
    let out = fixture.command(&bin).arg("validate").output().unwrap();
    assert!(
        out.status.success(),
        "validate: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("OK") || stdout.contains("ok"), "{stdout}");
    // init again: nothing is overwritten
    std::fs::write(fixture.proj.join(".hboard/roles.yaml"), "roles: {}\n").unwrap();
    let out = fixture.command(&bin).arg("init").output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        std::fs::read_to_string(fixture.proj.join(".hboard/roles.yaml")).unwrap(),
        "roles: {}\n",
        "init never overwrites"
    );
}

#[test]
fn fixture_stops_daemon_and_cleans_up_on_unwind() {
    let fixture = Fixture::configured("cleanup", "listen: 127.0.0.1:0\n");
    let root = fixture.root.clone();
    let out = fixture.up(&["--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let status: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let url = status.json_field("url").as_str().unwrap();
    assert!(url_answers(url));
    let unwind = std::panic::catch_unwind(move || {
        let _fixture = fixture;
        panic!("simulated test failure");
    });
    assert!(unwind.is_err());
    assert!(
        !url_answers(url),
        "fixture left its daemon listening at {url}"
    );
    assert!(!root.exists(), "fixture left {}", root.display());
}

#[test]
fn display_url_rules() {
    // public_url wins when set.
    assert_eq!(
        hboard::up::display_url("http://0.0.0.0:7878", Some("https://h.tailnet.ts.net")).unwrap(),
        "https://h.tailnet.ts.net"
    );
    assert_eq!(
        hboard::up::display_url("http://127.0.0.1:7878", Some("https://h.tailnet.ts.net")).unwrap(),
        "https://h.tailnet.ts.net"
    );
    // Normal addresses pass through.
    assert_eq!(
        hboard::up::display_url("http://127.0.0.1:7878", None).unwrap(),
        "http://127.0.0.1:7878"
    );
    assert_eq!(
        hboard::up::display_url("http://100.64.1.2:7878", None).unwrap(),
        "http://100.64.1.2:7878"
    );
    assert_eq!(
        hboard::up::local_probe_url("http://0.0.0.0:7878"),
        "http://127.0.0.1:7878"
    );
    assert_eq!(
        hboard::up::local_probe_url("http://[::]:7878"),
        "http://[::1]:7878"
    );
    // Wildcard addresses are refused (also in [::]:port and bare forms).
    for bad in ["http://0.0.0.0:7878", "http://[::]:7878", "0.0.0.0:7878"] {
        assert!(
            hboard::up::display_url(bad, None).is_err(),
            "{bad} must be refused"
        );
        hboard::up::display_url(bad, Some("")).unwrap_err();
        hboard::up::display_url("http://127.0.0.1:7878", Some(bad)).unwrap_err();
    }
}

#[test]
fn up_wildcard_listen_starts_and_attaches_without_printing_wildcard_url() {
    let fixture = Fixture::configured(
        "wildcard",
        "listen: 0.0.0.0:0\nlisten_all_interfaces: true\n",
    );
    let up = fixture.up(&[]);
    let stdout = String::from_utf8(up.stdout).unwrap();
    assert!(
        up.status.success(),
        "{}",
        String::from_utf8_lossy(&up.stderr)
    );
    assert!(!stdout.contains("0.0.0.0"), "{stdout}");
    assert!(stdout.contains("public_url"), "{stdout}");
    let daemon_pid = fixture.daemon_pid().unwrap();

    let attach = fixture.up(&["--json"]);
    assert!(attach.status.success(), "{attach:?}");
    let v: serde_json::Value = serde_json::from_slice(&attach.stdout).unwrap();
    assert!(v.json_field("url").is_null(), "{v}");
    assert_eq!(v.json_field("started"), false, "{v}");
    assert_eq!(*v.json_field("pid"), daemon_pid, "{v}");
    assert!(
        v.json_field("next")
            .as_str()
            .unwrap()
            .contains("public_url"),
        "{v}"
    );
}

#[test]
fn up_wildcard_listen_with_public_url_prints_public_url() {
    let fixture = Fixture::configured(
        "wildcard-public",
        "listen: 0.0.0.0:0\nlisten_all_interfaces: true\npublic_url: https://h.tailnet.ts.net\n",
    );
    let up = fixture.up(&["--json"]);
    assert!(
        up.status.success(),
        "{}",
        String::from_utf8_lossy(&up.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&up.stdout).unwrap();
    assert_eq!(v.json_field("url"), "https://h.tailnet.ts.net");
    assert_eq!(v.json_field("started"), true);
    assert_eq!(v.json_field("pid"), fixture.daemon_pid().unwrap());
}

#[tokio::test]
async fn foreground_wildcard_json_stdout_contains_only_the_status() {
    use tokio::io::AsyncBufReadExt;

    let fixture = Fixture::configured(
        "wildcard-fg",
        "listen: 0.0.0.0:0\nlisten_all_interfaces: true\n",
    );
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["up", "--foreground", "--json"])
        .env_remove("HBOARD_URL")
        .env("HOME", &fixture.home)
        .current_dir(&fixture.proj)
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdout = tokio::io::BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        stdout.read_line(&mut line),
    )
    .await
    .unwrap()
    .unwrap();
    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert!(v.json_field("url").is_null(), "{v}");
    assert_eq!(v.json_field("started"), true, "{v}");
    assert_eq!(v.json_field("pid"), child.id().unwrap(), "{v}");
    assert!(
        v.json_field("next")
            .as_str()
            .unwrap()
            .contains("public_url"),
        "{v}"
    );
    assert!(!line.contains("0.0.0.0"), "{line}");
    child.kill().await.unwrap();
    line.clear();
    assert_eq!(stdout.read_line(&mut line).await.unwrap(), 0, "{line}");
}
