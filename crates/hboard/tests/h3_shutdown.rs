#![allow(clippy::unwrap_used, clippy::expect_used)]
//! H3 (order numbering; prompt 3 "Graceful shutdown and a single daemon per
//! database"): SIGTERM/SIGINT drains and exits 0 after checkpointing every
//! database; a <db>.lock file makes a second daemon on the same database exit
//! 3 naming the holder; a SIGKILLed daemon's lock is taken over. All against
//! the real binary with a temp HOME and port 0.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-h3-{}-{}-{}", tag, std::process::id(), n));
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

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

struct Daemon {
    child: Child,
    home: PathBuf,
    proj: PathBuf,
    addr: String,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Spawn the real daemon with a temp HOME and port 0; return it with the
/// resolved address read from the first stdout line.
fn spawn_daemon(tag: &str) -> Daemon {
    let home = temp_dir(&format!("{}-home", tag));
    let proj = temp_dir(&format!("{}-proj", tag));
    copy_dir(&repo_root().join(".hboard"), &proj.join(".hboard"));
    let db = proj.join("board.db");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nshutdown_grace_seconds: 10\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            proj.display(),
            db.display()
        ),
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &home)
        .env("RUST_LOG", "off")
        .current_dir(&proj)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("listening on "),
        "first stdout line: {:?}",
        line
    );
    Daemon {
        child,
        home,
        proj,
        addr: line
            .trim()
            .strip_prefix("listening on ")
            .unwrap()
            .to_string(),
    }
}

fn sig(pid: u32, name: &str) {
    let out = Command::new("kill")
        .args([name, &pid.to_string()])
        .output()
        .unwrap();
    assert!(out.status.success(), "kill failed: {:?}", out);
}

#[test]
fn sigterm_exits_zero_and_checkpoints_wal() {
    let mut d = spawn_daemon("term");
    let db = d.proj.join("board.db");
    let pid = d.child.id();
    sig(pid, "-TERM");
    let status = d.child.wait().unwrap();
    assert!(status.success(), "exit status: {:?}", status);
    // WAL checkpointed: the -wal file is absent or zero bytes.
    let wal = std::path::PathBuf::from(format!("{}-wal", db.display()));
    if wal.exists() {
        assert_eq!(
            std::fs::metadata(&wal).unwrap().len(),
            0,
            "wal not truncated"
        );
    }
    // The database still opens and answers.
    let store = hboard_sqlite::SqliteStore::open(db.to_str().unwrap()).unwrap();
    use hboard_core::store::Store;
    let _ = store
        .list_records(&hboard_core::store::RecordFilter::default())
        .unwrap();
    // The lock file was released: a new daemon can start on the same db.
    let d2 = spawn_daemon_on(&d.home, &d.proj, "term2");
    assert!(d2.addr.starts_with("127.0.0.1:"));
}

/// Spawn a second daemon on an existing home/proj pair (same db).
fn spawn_daemon_on(home: &Path, proj: &Path, _tag: &str) -> Daemon {
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", home)
        .current_dir(proj)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    Daemon {
        child,
        home: home.to_path_buf(),
        proj: proj.to_path_buf(),
        addr: line
            .trim()
            .strip_prefix("listening on ")
            .unwrap_or("")
            .to_string(),
    }
}

#[test]
fn second_daemon_on_same_db_exits_3_naming_holder() {
    let d = spawn_daemon("lock");
    let holder_pid = d.child.id();
    let out = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &d.home)
        .current_dir(&d.proj)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3), "status: {:?}", out.status);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("lock"), "stderr: {}", stderr);
    assert!(
        stderr.contains(&holder_pid.to_string()),
        "stderr names holder pid {}: {}",
        holder_pid,
        stderr
    );
}

#[test]
fn sigkill_lock_is_taken_over() {
    let mut d = spawn_daemon("kill9");
    let pid = d.child.id();
    sig(pid, "-9");
    let _ = d.child.wait();
    // The OS released the flock on SIGKILL: a new daemon starts cleanly.
    let d2 = spawn_daemon_on(&d.home, &d.proj, "kill9b");
    assert!(d2.addr.starts_with("127.0.0.1:"), "addr: {}", d2.addr);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sigterm_during_requests_completes_and_exits_zero() {
    let mut d = spawn_daemon("drain");
    let base = format!("http://{}", d.addr);
    // Fire a batch of requests, then SIGTERM mid-flight.
    let mut handles = vec![];
    for i in 0..20 {
        let base = base.clone();
        handles.push(tokio::spawn(async move {
            let client = reqwest::Client::new();
            client
                .post(format!("{}/v1/call/join", base))
                .header("Authorization", "Bearer nope")
                .header("Idempotency-Key", format!("d{}", i))
                .json(&serde_json::json!({}))
                .send()
                .await
        }));
    }
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    sig(d.child.id(), "-TERM");
    let mut ok = 0;
    for h in handles {
        if let Ok(Ok(resp)) = h.await {
            // Any well-formed response is fine (the call itself is refused:
            // bad token); what matters is no connection was cut mid-response.
            let v: serde_json::Value = resp.json().await.unwrap();
            assert!(v.get("ok").is_some());
            ok += 1;
        }
    }
    assert!(ok >= 10, "too few completed responses: {}", ok);
    let status = d.child.wait().unwrap();
    assert!(status.success(), "exit status: {:?}", status);
}
