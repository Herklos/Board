#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! Work order 7, E7 (process part): stale lock after SIGKILL, port in use,
//! a second daemon on the same database, 10 concurrent `hboard up`.
//! The schema-upgrade sweep lives in hboard-sqlite/tests/migrations.rs
//! (`e7_every_historical_version_upgrades_with_one_own_version_backup`,
//! `e7_downgrade_is_refused_with_a_clear_message`).

use hboard::JsonField;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Fixture guard: removes the temp dir on drop, also on panic (W6-1 pattern).
struct CleanDir(PathBuf);
impl Drop for CleanDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-e7-{}-{}-{}", tag, std::process::id(), n));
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

fn make_home(tag: &str, listen: &str) -> (PathBuf, PathBuf) {
    let home = temp_dir(&format!("{tag}-home"));
    let project = temp_dir(&format!("{tag}-proj"));
    copy_dir(
        &repo_root().join("examples/hboard"),
        &project.join(".hboard"),
    );
    let db_path = project.join("board.db");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    let daemon_yaml = format!(
        "listen: {}\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
        listen,
        project.display(),
        db_path.display()
    );
    std::fs::write(home.join(".hboard/daemon.yaml"), daemon_yaml).unwrap();
    (home, project)
}

/// Spawn `hboard daemon`, return (child, first stdout line).
async fn spawn_daemon(home: &Path, project: &Path) -> (tokio::process::Child, String) {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(project)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = tokio::io::BufReader::new(stdout);
    let mut line = String::new();
    {
        use tokio::io::AsyncBufReadExt as _;
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            reader.read_line(&mut line),
        )
        .await
        .unwrap()
        .unwrap();
    }
    tokio::spawn(async move {
        use tokio::io::AsyncReadExt as _;
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    });
    (child, line)
}

fn cli(home: &Path, project: &Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(project)
        .output()
        .unwrap()
}

#[tokio::test]
async fn e7_stale_lock_after_kill9_and_second_daemon_and_port_in_use() {
    tokio::time::timeout(std::time::Duration::from_secs(90), async {
        let (home, project) = make_home("faults", "127.0.0.1:0");
        let _g_home = CleanDir(home.clone());
        let _g_project = CleanDir(project.clone());
        // first daemon
        let (child, line) = spawn_daemon(&home, &project).await;
        assert!(line.starts_with("listening on "), "{line}");
        let addr = line
            .trim()
            .strip_prefix("listening on ")
            .unwrap()
            .to_string();
        // second daemon on the SAME database must be refused with the lock message
        let out = cli(&home, &project, &["daemon"]);
        assert_eq!(
            out.status.code(),
            Some(3),
            "second daemon exit: {:?}",
            out.status
        );
        let msg = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(msg.contains("locked by pid"), "lock message: {msg}");
        // port in use: a daemon told to bind the SAME port must fail clearly
        let (home2, project2) = make_home("portbusy", &addr);
        let _g_home2 = CleanDir(home2.clone());
        let _g_project2 = CleanDir(project2.clone());
        let out = cli(&home2, &project2, &["daemon"]);
        assert!(!out.status.success(), "port-in-use daemon must fail");
        let msg = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!msg.is_empty(), "port-in-use prints a message");
        assert!(!msg.contains("panicked"), "no panic: {msg}");
        // SIGKILL the first daemon: the lock file is stale
        let pid = child.id().unwrap();
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status();
        let mut child = child;
        let _ = child.wait().await;
        assert!(
            project.join("board.db.lock").exists(),
            "stale lock file remains"
        );
        // restart on the same home: must recover and listen
        let (mut child2, line2) = spawn_daemon(&home, &project).await;
        assert!(
            line2.starts_with("listening on "),
            "restart after kill -9: {line2}"
        );
        let _ = child2.kill().await;
        let _ = child2.wait().await;
    })
    .await
    .unwrap();
}

/// Kills only the daemon pids this test observed. `cargo test --workspace`
/// runs other binaries at the same time, and those also spawn
/// `hboard daemon`. A global `pkill -f hboard daemon` stops them too, so
/// their first-stdout read comes back empty.
struct KillThese(Vec<u32>);

impl Drop for KillThese {
    fn drop(&mut self) {
        for pid in self.0.drain(..) {
            let _ = std::process::Command::new("kill")
                .arg(pid.to_string())
                .status();
        }
    }
}

#[tokio::test]
async fn e7_ten_concurrent_up_exactly_one_daemon() {
    tokio::time::timeout(std::time::Duration::from_secs(90), async {
        let (home, project) = make_home("up10", "127.0.0.1:0");
        let _g_home = CleanDir(home.clone());
        let _g_project = CleanDir(project.clone());
        let mut handles = Vec::new();
        for _ in 0..10 {
            let home = home.clone();
            let project = project.clone();
            handles.push(tokio::spawn(async move {
                let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
                    .args(["up", "--json"])
                    .env("HOME", &home)
                    .env("RUST_LOG", "off")
                    .current_dir(&project)
                    .output()
                    .unwrap();
                (
                    out.status.code().unwrap_or(-1),
                    String::from_utf8_lossy(&out.stdout).into_owned(),
                    String::from_utf8_lossy(&out.stderr).into_owned(),
                )
            }));
        }
        // Drop kills these pids even when an assertion below fails.
        let mut kill = KillThese(Vec::new());
        let mut started = 0;
        let mut pids = std::collections::BTreeSet::new();
        for h in handles {
            let (code, stdout, stderr) = h.await.unwrap();
            assert!(
                code == 0 || code == 3,
                "up exit code {code}: {stdout} {stderr}"
            );
            // Exit 3 prints the refusal on stderr and no JSON object.
            if code != 0 {
                continue;
            }
            let v: serde_json::Value = serde_json::from_str(stdout.trim())
                .unwrap_or_else(|_| panic!("up --json not JSON: {stdout}"));
            if v.json_field("started") == true {
                started += 1;
            }
            if let Some(pid) = v
                .json_field("pid")
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
            {
                pids.insert(pid);
                if !kill.0.contains(&pid) {
                    kill.0.push(pid);
                }
            }
        }
        assert!(started >= 1, "at least one up started the daemon");
        // Every successful up names the same pid: one daemon for this home,
        // not every `hboard daemon` on the machine.
        assert_eq!(
            pids.len(),
            1,
            "exactly one daemon pid across the 10 ups, got {pids:?}"
        );
        let pid = *pids.iter().next().unwrap();
        let alive = std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success());
        assert!(alive, "daemon {pid} is not running");
        let lock = std::fs::read_to_string(project.join("board.db.lock")).unwrap_or_default();
        assert_eq!(
            lock.trim(),
            pid.to_string(),
            "lock file names a different pid: {lock:?}"
        );
    })
    .await
    .unwrap();
}
