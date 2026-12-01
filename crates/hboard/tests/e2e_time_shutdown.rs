#![allow(clippy::unwrap_used, clippy::expect_used, reason = "integration tests")]
//! Work order 7, E10: time and shutdown on real processes — SIGTERM under
//! load (in-flight requests finish or fail cleanly, exit 0, committed writes
//! survive), SIGTERM during start, 20 start-stop cycles. Clock jumps
//! themselves (scenario G) are covered by the injected-clock tests in
//! `b6_clock`; the system clock cannot be moved here (noted in the report).

use hboard::JsonField;
use serde_json::{json, Value};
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
    let d = std::env::temp_dir().join(format!("hboard-e10-{}-{}-{}", tag, std::process::id(), n));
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

fn make_home(tag: &str) -> (PathBuf, PathBuf) {
    let home = temp_dir(&format!("{tag}-home"));
    let project = temp_dir(&format!("{tag}-proj"));
    copy_dir(
        &repo_root().join("examples/hboard"),
        &project.join(".hboard"),
    );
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
    (home, project)
}

async fn spawn_daemon(home: &Path, project: &Path) -> (tokio::process::Child, String) {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(project)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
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

fn sigterm(pid: u32) {
    let _ = std::process::Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status();
}

fn cli(home: &Path, project: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(project)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "hboard {:?}: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[tokio::test]
async fn e10_sigterm_under_load_then_restart_consistent() {
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        let (home, project) = make_home("load");
        let _g_home = CleanDir(home.clone());
        let _g_project = CleanDir(project.clone());
        let (mut child, line) = spawn_daemon(&home, &project).await;
        assert!(line.starts_with("listening on "), "{line}");
        let base = format!("http://{}", line.trim().strip_prefix("listening on ").unwrap());
        // a committed write before the load: file one record via the CLI
        let out = cli(&home, &project, &["file", "--url", &base, "--project", "default", "--kind", "task", "--title", "T", "--criterion", "[test] x", "--workflow", "coding-task"]);
        let rec = out.lines().find_map(|l| l.strip_prefix("record: ")).unwrap().to_string();
        let tok = cli(&home, &project, &["token", "create", "--role", "builder", "--machine", "m", "--project", "default"]);
        let tok = tok.lines().find_map(|l| l.strip_prefix("token: ")).unwrap().to_string();
        // fire 30 concurrent join calls, then SIGTERM mid-flight
        let client = reqwest::Client::new();
        let mut handles = Vec::new();
        for i in 0..30 {
            let client = client.clone();
            let base = base.clone();
            let tok = tok.clone();
            handles.push(tokio::spawn(async move {
                let r = client
                    .post(format!("{base}/v1/call/join"))
                    .header("Authorization", format!("Bearer {tok}"))
                    .header("Idempotency-Key", format!("load-{i}"))
                    .json(&json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}))
                    .send()
                    .await;
                r.map(|resp| resp.status().as_u16())
            }));
        }
        // SIGTERM while the requests are in flight
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        sigterm(child.id().unwrap());
        let mut any_ok = 0;
        let mut any_err = 0;
        for h in handles {
            match h.await.unwrap() {
                Ok(200) => any_ok += 1,
                Ok(_) | Err(_) => any_err += 1, // failed cleanly with a status, not a hang
                // connection closed mid-flight: acceptable
            }
        }
        // graceful shutdown: exit code 0
        let status = tokio::time::timeout(std::time::Duration::from_secs(30), child.wait())
            .await
            .expect("daemon hung on SIGTERM")
            .unwrap();
        assert_eq!(status.code(), Some(0), "SIGTERM under load must exit 0: {status:?} (ok={any_ok}, clean-err={any_err})");
        // restart: the committed record survives, events are consistent
        let (mut child2, line2) = spawn_daemon(&home, &project).await;
        assert!(line2.starts_with("listening on "));
        let base2 = format!("http://{}", line2.trim().strip_prefix("listening on ").unwrap());
        let secret = std::fs::read_to_string(home.join(".hboard/ui-secret")).unwrap();
        let client = reqwest::Client::new();
        let r = client
            .get(format!("{}/v1/records/{}?project=default", base2, rec.replace('#', "%23")))
            .header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim()))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200, "committed write survived SIGTERM");
        let v: Value = r.json().await.unwrap();
        assert_eq!(*v.json_field("record").json_field("id"), rec);
        let r = client
            .get(format!("{base2}/v1/events?project=default&limit=100000"))
            .header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim()))
            .send()
            .await
            .unwrap();
        let ev = r.json::<Value>().await.unwrap();
        let seqs: Vec<i64> = ev.json_field("events").as_array().unwrap().iter().map(|e| e.json_field("seq").as_i64().unwrap()).collect();
        let mut sorted = seqs.clone();
        sorted.sort_unstable();
        assert_eq!(seqs, sorted, "event seq monotonic after restart");
        let _ = child2.kill().await;
        let _ = child2.wait().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn e10_sigterm_during_start_and_20_start_stop_cycles() {
    tokio::time::timeout(std::time::Duration::from_secs(180), async {
        // SIGTERM during start: spawn and signal immediately; must terminate
        // promptly (no hang), whatever the exit code.
        {
            let (home, project) = make_home("early");
            let _g_home = CleanDir(home.clone());
            let _g_project = CleanDir(project.clone());
            let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
                .arg("daemon")
                .env("HOME", &home)
                .env("RUST_LOG", "off")
                .current_dir(&project)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            sigterm(child.id().unwrap());
            let r = tokio::time::timeout(std::time::Duration::from_secs(15), child.wait()).await;
            assert!(r.is_ok(), "SIGTERM during start hung");
            let _ = r.unwrap();
        }
        // 20 start-stop cycles: each must print "listening on" and exit 0 on SIGTERM
        let (home, project) = make_home("cycles");
        let _g_home = CleanDir(home.clone());
        let _g_project = CleanDir(project.clone());
        for i in 0..20 {
            let (mut child, line) = spawn_daemon(&home, &project).await;
            assert!(line.starts_with("listening on "), "cycle {i}: {line}");
            sigterm(child.id().unwrap());
            let status = tokio::time::timeout(std::time::Duration::from_secs(30), child.wait())
                .await
                .unwrap_or_else(|_| panic!("cycle {i} hung on SIGTERM"))
                .unwrap();
            assert_eq!(status.code(), Some(0), "cycle {i}: exit {status:?}");
        }
    })
    .await
    .unwrap();
}
