#![allow(clippy::unwrap_used, clippy::expect_used)]
//! S2: `hboard up`, init from the embedded examples (no source tree), the
//! daemon.addr discovery file, and the URL resolution order. All process
//! tests use a temporary HOME, a temporary project cwd and port 0.

use hboard::up::{resolve_url_order, url_answers};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-s2-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A spawned `hboard up` result plus the daemon it started (kill guard).
struct Up {
    out: String,
    err: String,
    code: i32,
    home: PathBuf,
    proj: PathBuf,
    daemon_pid: Option<u32>,
}

impl Drop for Up {
    fn drop(&mut self) {
        if let Some(pid) = self.daemon_pid {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).output();
        }
    }
}

/// Run `hboard up --json` with a temp HOME and project cwd; collect output.
/// daemon.yaml is pre-written with port 0 (the default fixed port would
/// collide between parallel tests); init must not overwrite it.
fn run_up(tag: &str) -> Up {
    let (home, proj) = configure_up(tag, "listen: 127.0.0.1:0\n");
    run_configured_up(home, proj, &["--json"])
}

fn configure_up(tag: &str, settings: &str) -> (PathBuf, PathBuf) {
    let home = temp_dir(&format!("{}-home", tag));
    let proj = temp_dir(&format!("{}-proj", tag));
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "{settings}projects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}/board.db\n",
            proj.display(),
            proj.display()
        ),
    )
    .unwrap();
    (home, proj)
}

fn run_configured_up(home: PathBuf, proj: PathBuf, args: &[&str]) -> Up {
    let out = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("up")
        .args(args)
        .env_remove("HBOARD_URL")
        .env("HOME", &home)
        .current_dir(&proj)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let code = out.status.code().unwrap_or(-1);
    let daemon_pid = std::fs::read_to_string(proj.join("board.db.lock"))
        .ok()
        .and_then(|lock| lock.lines().next()?.trim().parse().ok());
    Up {
        out: stdout,
        err: stderr,
        code,
        home,
        proj,
        daemon_pid,
    }
}

async fn status_answers(url: &str, secret: &str) -> bool {
    let c = reqwest::Client::new();
    c.get(format!("{}/v1/status", url))
        .header("cookie", format!("hboard_ui={}", secret))
        .send()
        .await
        .map(|r| r.status() == 200)
        .unwrap_or(false)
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
            } else if p.extension().map(|x| x == "rs").unwrap_or(false) {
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
    assert!(url_answers(&format!("http://{}", addr)));
    drop(l);
    // Port 1 is never bound in tests: connect is refused there.
    assert!(
        !url_answers("http://127.0.0.1:1"),
        "closed port must not answer"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn up_on_empty_home_starts_daemon_and_status_answers() {
    let mut up = run_up("start");
    assert_eq!(up.code, 0, "err: {}", up.err);
    let v: serde_json::Value = serde_json::from_str(up.out.trim()).unwrap();
    assert_eq!(v["started"], true);
    let url = v["url"].as_str().unwrap().to_string();
    assert!(v["pid"].as_u64().unwrap() > 0);
    up.daemon_pid = v["pid"].as_u64().map(|p| p as u32);
    // init ran: config + example tree created, never overwritten.
    assert!(up.proj.join(".hboard/roles.yaml").exists());
    assert!(up.proj.join(".hboard/workflows/coding-task.yaml").exists());
    assert!(up.home.join(".hboard/daemon.yaml").exists());
    assert!(up.home.join(".hboard/daemon.log").exists());
    // The discovery file exists, mode 600, one line with the real address.
    let addr_file = up.home.join(".hboard/daemon.addr");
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
        status_answers(&url, &secret_of(&up.home)).await,
        "status 200 at {url}"
    );
    // Graceful stop removes the discovery file.
    let pid = up.daemon_pid.unwrap();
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
    up.daemon_pid = None; // already stopped
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn second_up_attaches_and_after_kill9_starts_new() {
    let mut up1 = run_up("attach");
    assert_eq!(up1.code, 0, "{}", up1.err);
    let v1: serde_json::Value = serde_json::from_str(up1.out.trim()).unwrap();
    let url1 = v1["url"].as_str().unwrap().to_string();
    let pid1 = v1["pid"].as_u64().unwrap();
    // Second up attaches: same URL, started false, same pid (from the db lock).
    let home = up1.home.clone();
    let proj = up1.proj.clone();
    let out = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["up", "--json"])
        .env("HOME", &home)
        .current_dir(&proj)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v2: serde_json::Value =
        serde_json::from_str(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
    assert_eq!(v2["started"], false);
    assert_eq!(v2["url"].as_str().unwrap(), url1);
    assert_eq!(
        v2["pid"].as_u64().unwrap(),
        pid1,
        "attach reports the lock holder pid"
    );
    // kill -9: the OS releases the lock; up starts a fresh daemon.
    let _ = Command::new("kill")
        .args(["-9", &pid1.to_string()])
        .output();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let out = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["up", "--json"])
        .env("HOME", &home)
        .current_dir(&proj)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v3: serde_json::Value =
        serde_json::from_str(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
    assert_eq!(v3["started"], true);
    let pid3 = v3["pid"].as_u64().unwrap();
    assert_ne!(pid3, pid1);
    up1.daemon_pid = Some(pid3 as u32); // guard kills the new one
    assert!(status_answers(v3["url"].as_str().unwrap(), &secret_of(&home)).await);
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
    let home = temp_dir("foreign-home");
    let proj = temp_dir("foreign-proj");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!("listen: {}\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}/board.db\n", addr, proj.display(), proj.display()),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["up"])
        .env("HOME", &home)
        .current_dir(&proj)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3), "status: {:?}", out.status);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains(&format!("http://{}", addr)),
        "names the address: {err}"
    );
    // Nothing was started: no discovery file, no log.
    assert!(!home.join(".hboard/daemon.addr").exists());
    assert!(!home.join(".hboard/daemon.log").exists());
}

#[test]
fn up_exit_1_on_corrupt_daemon_yaml() {
    let home = temp_dir("corrupt-home");
    let proj = temp_dir("corrupt-proj");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(home.join(".hboard/daemon.yaml"), "listen: [unclosed\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["up"])
        .env("HOME", &home)
        .current_dir(&proj)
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
    let home = temp_dir("fg-home");
    let proj = temp_dir("fg-proj");
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["up", "--foreground"])
        .env("HOME", &home)
        .current_dir(&proj)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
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
    let bin_dir = temp_dir("bin");
    let bin = bin_dir.join("hboard-copy");
    std::fs::copy(env!("CARGO_BIN_EXE_hboard"), &bin).unwrap();
    let home = temp_dir("inst-home");
    let proj = temp_dir("inst-proj");
    let out = Command::new(&bin)
        .arg("init")
        .env("HOME", &home)
        .current_dir(&proj)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(proj.join(".hboard/roles.yaml").exists());
    assert!(proj.join(".hboard/teams.yaml").exists());
    assert!(proj.join(".hboard/workflows/coding-task.yaml").exists());
    assert!(home.join(".hboard/daemon.yaml").exists());
    // validate passes on the result
    let out = Command::new(&bin)
        .arg("validate")
        .env("HOME", &home)
        .current_dir(&proj)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "validate: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("OK") || stdout.contains("ok"), "{stdout}");
    // init again: nothing is overwritten
    std::fs::write(proj.join(".hboard/roles.yaml"), "roles: {}\n").unwrap();
    let out = Command::new(&bin)
        .arg("init")
        .env("HOME", &home)
        .current_dir(&proj)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        std::fs::read_to_string(proj.join(".hboard/roles.yaml")).unwrap(),
        "roles: {}\n",
        "init never overwrites"
    );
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
        assert!(hboard::up::display_url(bad, Some("")).is_err());
        assert!(hboard::up::display_url("http://127.0.0.1:7878", Some(bad)).is_err());
    }
}

#[test]
fn up_wildcard_listen_starts_and_attaches_without_printing_wildcard_url() {
    let (home, proj) = configure_up(
        "wildcard",
        "listen: 0.0.0.0:0\nlisten_all_interfaces: true\n",
    );
    let up = run_configured_up(home, proj, &[]);
    assert_eq!(up.code, 0, "{}", up.err);
    assert!(!up.out.contains("0.0.0.0"), "{}", up.out);
    assert!(up.out.contains("public_url"), "{}", up.out);
    let daemon_pid = up.daemon_pid.unwrap();

    let attach = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["up", "--json"])
        .env_remove("HBOARD_URL")
        .env("HOME", &up.home)
        .current_dir(&up.proj)
        .output()
        .unwrap();
    assert!(attach.status.success(), "{attach:?}");
    let v: serde_json::Value = serde_json::from_slice(&attach.stdout).unwrap();
    assert!(v["url"].is_null(), "{v}");
    assert_eq!(v["started"], false, "{v}");
    assert_eq!(v["pid"], daemon_pid, "{v}");
    assert!(v["next"].as_str().unwrap().contains("public_url"), "{v}");
}

#[test]
fn up_wildcard_listen_with_public_url_prints_public_url() {
    let (home, proj) = configure_up(
        "wildcard-public",
        "listen: 0.0.0.0:0\nlisten_all_interfaces: true\npublic_url: https://h.tailnet.ts.net\n",
    );
    let up = run_configured_up(home, proj, &["--json"]);
    assert_eq!(up.code, 0, "{}", up.err);
    let v: serde_json::Value = serde_json::from_str(up.out.trim()).unwrap();
    assert_eq!(v["url"], "https://h.tailnet.ts.net");
    assert_eq!(v["started"], true);
    assert_eq!(v["pid"], up.daemon_pid.unwrap());
}

#[tokio::test]
async fn foreground_wildcard_json_stdout_contains_only_the_status() {
    use tokio::io::AsyncBufReadExt;

    let (home, proj) = configure_up(
        "wildcard-fg",
        "listen: 0.0.0.0:0\nlisten_all_interfaces: true\n",
    );
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["up", "--foreground", "--json"])
        .env("HOME", &home)
        .current_dir(&proj)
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
    assert!(v["url"].is_null(), "{v}");
    assert_eq!(v["started"], true, "{v}");
    assert_eq!(v["pid"], child.id().unwrap(), "{v}");
    assert!(v["next"].as_str().unwrap().contains("public_url"), "{v}");
    assert!(!line.contains("0.0.0.0"), "{line}");
    child.kill().await.unwrap();
    line.clear();
    assert_eq!(stdout.read_line(&mut line).await.unwrap(), 0, "{line}");
}
