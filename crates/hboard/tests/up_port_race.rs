#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! Startup races with temporary homes, projects, and ephemeral ports.
//! If bind fails and connect is refused, the port is unavailable. It may
//! be reserved or blocked.

use std::io::Write;
use std::net::TcpListener;
#[cfg(target_os = "linux")]
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Fixture {
    root: PathBuf,
    home: PathBuf,
    proj: PathBuf,
    spawned_daemon: bool,
}

impl Fixture {
    fn new(tag: &str, listen: &str, grace: u32, extra: &str) -> Self {
        let root = std::env::temp_dir().join(format!("hboard-race-{tag}-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let fixture = Self {
            home: root.join("home"),
            proj: root.join("project"),
            root,
            spawned_daemon: false,
        };
        std::fs::create_dir_all(fixture.home.join(".hboard")).unwrap();
        std::fs::create_dir_all(&fixture.proj).unwrap();
        let init = fixture.command(&["init"]).output().unwrap();
        assert!(init.status.success(), "{init:?}");
        std::fs::write(
            fixture.home.join(".hboard/daemon.yaml"),
            format!(
                "listen: {listen}\nshutdown_grace_seconds: {grace}\n{extra}projects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}/board.db\n",
                fixture.proj.display(),
                fixture.proj.display()
            ),
        )
        .unwrap();
        fixture
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hboard"));
        cmd.args(args)
            .env_remove("HBOARD_URL")
            .env_remove("HBOARD_START_FILE")
            .env("HOME", &self.home)
            .current_dir(&self.proj);
        cmd
    }

    fn log(&self) -> PathBuf {
        self.home.join(".hboard/daemon.log")
    }

    fn daemon_to_log(&self, start_file: Option<&Path>) -> std::process::Child {
        let log = std::fs::File::create(self.log()).unwrap();
        let mut command = self.command(&["daemon"]);
        if let Some(path) = start_file {
            command.env("HBOARD_START_FILE", path);
        }
        command
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log))
            .spawn()
            .unwrap()
    }

    fn log_text(&self) -> String {
        std::fs::read_to_string(self.log()).unwrap_or_default()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if self.spawned_daemon {
            if let Some(pid) = std::fs::read_to_string(self.proj.join("board.db.lock"))
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok())
            {
                let _ = Command::new("kill")
                    .arg(pid.to_string())
                    .stderr(Stdio::null())
                    .status();
                std::thread::sleep(Duration::from_millis(300));
            }
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn wait_exit(child: &mut std::process::Child, limit: Duration) -> Option<std::process::ExitStatus> {
    let start = Instant::now();
    while start.elapsed() < limit {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

/// A live listener that never answers: it accepts connections and keeps them open.
fn accepting_holder() -> (TcpListener, u16) {
    let holder = TcpListener::bind("127.0.0.1:0").unwrap();
    holder.set_nonblocking(true).unwrap();
    let port = holder.local_addr().unwrap().port();
    (holder, port)
}

/// A TCP socket that is bound but never listens: `connect` is refused and
/// `bind` on the same port fails, as for an OS-reserved port.
#[cfg(target_os = "linux")]
fn bound_not_listening() -> (rustix::fd::OwnedFd, u16) {
    use rustix::net::{AddressFamily, SocketAddrV4 as Addr, SocketType};
    let fd = rustix::net::socket(AddressFamily::INET, SocketType::STREAM, None).unwrap();
    rustix::net::bind(&fd, &Addr::new(Ipv4Addr::LOCALHOST, 0)).unwrap();
    let bound = SocketAddrV4::try_from(rustix::net::getsockname(&fd).unwrap()).unwrap();
    (fd, bound.port())
}

// On macOS a connect to a bound, non-listening socket times out instead of being refused.
#[cfg(target_os = "linux")]
#[test]
fn up_names_a_port_nobody_listens_on_once() {
    let (_held, port) = bound_not_listening();
    let fixture = Fixture::new("reserved", &format!("127.0.0.1:{port}"), 10, "");
    let stale = "127.0.0.1:1: E-RUN-038: 127.0.0.1:1 is already in use -> run hboard status or change listen\n";
    std::fs::write(fixture.log(), stale.repeat(3)).unwrap();
    let start = Instant::now();
    let out = fixture.command(&["up"]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(start.elapsed() < Duration::from_secs(5), "{stderr}");
    assert!(stderr.contains("refuses connections"), "{stderr}");
    assert!(stderr.contains(&format!("127.0.0.1:{port}")), "{stderr}");
    assert!(stderr.contains("daemon.yaml"), "{stderr}");
    assert!(!stderr.contains("127.0.0.1:7878"), "{stderr}");
    assert_eq!(stderr.matches("E-RUN-038").count(), 1, "{stderr}");
    assert!(
        !stderr.contains("127.0.0.1:1:"),
        "stale log lines: {stderr}"
    );
}

// On macOS a connect to a bound, non-listening socket times out instead of being refused.
#[cfg(target_os = "linux")]
#[test]
fn up_foreground_names_a_port_nobody_listens_on() {
    let (_held, port) = bound_not_listening();
    let fixture = Fixture::new("foreground", &format!("127.0.0.1:{port}"), 10, "");
    let start = Instant::now();
    let out = fixture.command(&["up", "--foreground"]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(start.elapsed() < Duration::from_secs(5), "{stderr}");
    assert!(stderr.contains("refuses connections"), "{stderr}");
    assert!(stderr.contains("daemon.yaml"), "{stderr}");
}

// On macOS a connect to a bound, non-listening socket times out instead of being refused.
#[cfg(target_os = "linux")]
#[test]
fn wildcard_listen_is_not_called_unlistened() {
    let (_held, port) = bound_not_listening();
    let fixture = Fixture::new(
        "wildcard",
        &format!("0.0.0.0:{port}"),
        2,
        "listen_all_interfaces: true\n",
    );
    let mut daemon = fixture.daemon_to_log(None);
    let status = wait_exit(&mut daemon, Duration::from_secs(6)).expect("daemon outlived its grace");
    assert_eq!(status.code(), Some(1), "{}", fixture.log_text());
    let text = fixture.log_text();
    assert!(text.contains("E-RUN-038"), "{text}");
    assert!(!text.contains("refuses connections"), "{text}");
}

#[test]
fn daemon_reports_a_live_listener_at_once() {
    let (holder, port) = accepting_holder();
    let fixture = Fixture::new("live", &format!("127.0.0.1:{port}"), 10, "");
    let start = Instant::now();
    let mut daemon = fixture.daemon_to_log(None);
    let status = wait_exit(&mut daemon, Duration::from_secs(4)).expect("daemon kept waiting");
    assert_eq!(status.code(), Some(1), "{}", fixture.log_text());
    assert!(start.elapsed() < Duration::from_secs(4));
    let text = fixture.log_text();
    assert!(text.contains("already in use"), "{text}");
    assert!(!text.contains("refuses connections"), "{text}");
    drop(holder);
}

fn wait_for_log(log: &Path, marker: &str, stop: &AtomicBool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
        if std::fs::read_to_string(log).is_ok_and(|text| text.contains(marker)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    false
}

fn up_with_log_noise(fixture: &Fixture, marker: &str, noise: &str) -> std::process::Output {
    let stop = AtomicBool::new(false);
    let log = fixture.log();
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            if !wait_for_log(&log, marker, &stop) {
                return false;
            }
            let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
            loop {
                file.write_all(noise.as_bytes()).unwrap();
                if stop.load(Ordering::Relaxed) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        let out = fixture.command(&["up"]).output();
        stop.store(true, Ordering::Relaxed);
        assert!(
            writer.join().unwrap(),
            "missing log marker {marker}: {}",
            fixture.log_text()
        );
        out.unwrap()
    })
}

#[test]
fn up_ignores_foreign_listening_lines_in_the_shared_log() {
    let mut fixture = Fixture::new("own", "127.0.0.1:0", 10, "");
    fixture.spawned_daemon = true;
    let out = up_with_log_noise(
        &fixture,
        "listening on 127.0.0.1:",
        &"listening on 127.0.0.1:9\n".repeat(5),
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}{stderr}");
    let address = std::fs::read_to_string(fixture.home.join(".hboard/daemon.addr")).unwrap();
    assert!(stdout.contains(address.trim()), "{stdout}{stderr}");
    assert!(!stdout.contains("127.0.0.1:9/"), "{stdout}");
}

fn hold_database_lock(fixture: &Fixture, contents: &str) -> std::fs::File {
    let lock_path = fixture.proj.join("board.db.lock");
    std::fs::write(&lock_path, contents).unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock_path)
        .unwrap();
    lock.lock().unwrap();
    lock
}

#[test]
fn up_waits_for_a_held_database_lock_without_a_pid() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    for (tag, contents) in [("empty", ""), ("invalid", "invalid\n")] {
        let fixture = Fixture::new(tag, "127.0.0.1:0", 10, "");
        let _lock = hold_database_lock(&fixture, contents);
        let mut owner = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = owner.id();
        let out = std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                assert!(wait_for_log(
                    &fixture.log(),
                    "is locked by pid",
                    &AtomicBool::new(false)
                ));
                std::thread::sleep(Duration::from_millis(400));
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let start_file = std::fs::read_dir(fixture.home.join(".hboard"))
                        .unwrap()
                        .map(|entry| entry.unwrap())
                        .find(|entry| {
                            entry
                                .file_name()
                                .to_string_lossy()
                                .starts_with("daemon.start.")
                        })
                        .unwrap_or_else(|| panic!("{tag}: missing daemon.start.* while up waits"));
                    let mode = start_file.metadata().unwrap().permissions().mode() & 0o777;
                    assert_eq!(mode, 0o600, "{tag}: start file mode was {mode:#o}");
                }
                std::fs::write(fixture.proj.join("board.db.lock"), format!("{pid}\n")).unwrap();
                let mut log = std::fs::OpenOptions::new()
                    .append(true)
                    .open(fixture.log())
                    .unwrap();
                writeln!(log, "listening on {address}").unwrap();
            });
            let out = fixture.command(&["up"]).output();
            let written = writer.join();
            let _ = owner.kill();
            owner.wait().unwrap();
            written.unwrap();
            out.unwrap()
        });
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{tag}: {stdout}{stderr}");
        assert!(
            stdout.contains(&address.to_string()),
            "{tag}: {stdout}{stderr}"
        );
    }
}

#[test]
fn up_keeps_the_database_lock_error_through_shared_log_noise() {
    let fixture = Fixture::new("locked-noise", "127.0.0.1:0", 10, "");
    let _lock = hold_database_lock(&fixture, "999999\n");
    let out = up_with_log_noise(&fixture, "is locked by pid", &"junk\n".repeat(50));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("is locked by pid"), "{stderr}");
}

#[test]
fn daemon_exits_when_the_start_record_cannot_be_written() {
    let fixture = Fixture::new("start-file-error", "127.0.0.1:0", 10, "");
    let path = fixture.root.join("missing/daemon.start");
    let mut daemon = fixture.daemon_to_log(Some(&path));
    let status = wait_exit(&mut daemon, Duration::from_secs(4));
    let log = fixture.log_text();
    assert!(
        status.is_some_and(|status| !status.success()),
        "{status:?}: {log}"
    );
    assert!(log.contains(path.to_str().unwrap()), "{log}");
    let addr = fixture.home.join(".hboard/daemon.addr");
    assert!(
        !log.contains("listening on ") && !addr.exists(),
        "daemon announced before failing; daemon.addr exists: {}; log: {log}",
        addr.exists()
    );
}

#[test]
fn up_reports_only_new_shared_log_lines_when_the_daemon_writes_no_start_record() {
    let fixture = Fixture::new("log-fallback", "127.0.0.1:0", 10, "");
    let stale = ["stale daemon error", "stale daemon output"];
    std::fs::write(fixture.log(), format!("{}\n", stale.join("\n"))).unwrap();
    let out = fixture
        .command(&["up"])
        .env("HBOARD_APP_DIR", fixture.root.join("missing-app"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}{stderr}");
    assert!(stderr.contains("E-CFG-041: HBOARD_APP_DIR="), "{stderr}");
    for line in stale {
        assert!(
            !stderr.contains(line) && !stdout.contains(line),
            "{stdout}{stderr}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn daemon_does_not_publish_readiness_when_stdout_fails() {
    let fixture = Fixture::new("stdout-error", "127.0.0.1:0", 10, "");
    let path = fixture.root.join("daemon.start");
    std::fs::File::create(&path).unwrap();
    let mut daemon = fixture
        .command(&["daemon"])
        .env("HBOARD_START_FILE", &path)
        .stdout(
            std::fs::File::options()
                .write(true)
                .open("/dev/full")
                .unwrap(),
        )
        .stderr(std::fs::File::create(fixture.log()).unwrap())
        .spawn()
        .unwrap();
    let status = wait_exit(&mut daemon, Duration::from_secs(4));
    assert!(
        status.is_some_and(|status| !status.success()),
        "{status:?}: {}",
        fixture.log_text()
    );
    let record = std::fs::read_to_string(path).unwrap();
    assert!(
        !record
            .split_inclusive('\n')
            .any(|line| line.starts_with("listening on ") && line.ends_with('\n')),
        "readiness published despite stdout failure: {record:?}"
    );
}

#[test]
fn up_reports_a_held_database_lock_at_once() {
    let fixture = Fixture::new("locked", "127.0.0.1:0", 10, "");
    let _lock = hold_database_lock(&fixture, "999999\n");
    std::thread::sleep(Duration::from_millis(50));
    let stale = "127.0.0.1:1: E-RUN-038: stale line from an earlier start\n";
    std::fs::write(fixture.log(), stale).unwrap();
    let start = Instant::now();
    let out = fixture.command(&["up"]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(start.elapsed() < Duration::from_secs(5), "{stderr}");
    assert!(stderr.contains("is locked by pid"), "{stderr}");
    assert!(!stderr.contains("stale line"), "{stderr}");
}

// On macOS a connect to a bound, non-listening socket times out instead of being refused.
#[cfg(target_os = "linux")]
#[test]
fn up_names_an_unavailable_ipv6_loopback_port() {
    use rustix::net::{AddressFamily, SocketAddrV6 as Addr, SocketType};
    let fd = rustix::net::socket(AddressFamily::INET6, SocketType::STREAM, None).unwrap();
    rustix::net::bind(&fd, &Addr::new(std::net::Ipv6Addr::LOCALHOST, 0, 0, 0)).unwrap();
    let port = std::net::SocketAddrV6::try_from(rustix::net::getsockname(&fd).unwrap())
        .unwrap()
        .port();
    let fixture = Fixture::new("ipv6", &format!("\"[::1]:{port}\""), 10, "");
    let out = fixture.command(&["up"]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("refuses connections"), "{stderr}");
    assert!(stderr.contains("is unavailable"), "{stderr}");
    drop(fd);
}
