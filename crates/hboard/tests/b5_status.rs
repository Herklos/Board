#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! B5: hboard status. A real daemon process on port 0 serves the owner-only
//! GET /v1/status (UI cookie; a role token is refused with 403). The CLI
//! prints one screen, --json prints the raw object, and an unreachable
//! daemon exits 2 with a line saying how to start it.

use hboard::JsonField;
use hboard_sqlite::SCHEMA_VERSION;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-b5-{}-{}-{}", tag, std::process::id(), n));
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

fn field<'a>(stdout: &'a str, prefix: &str) -> &'a str {
    stdout
        .lines()
        .find_map(|l| l.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("no '{prefix}' line in: {stdout}"))
}

fn run_cli(home: &Path, cwd: &Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(cwd)
        .output()
        .unwrap()
}

/// Temp HOME + project with the repo's .hboard/, daemon.yaml on port 0 with
/// a 1s sweeper. Returns (home, project, base url, child).
async fn spawn_daemon(tag: &str) -> (PathBuf, PathBuf, String, tokio::process::Child) {
    let home = temp_dir(&format!("{tag}-home"));
    let project = temp_dir(&format!("{tag}-proj"));
    copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
    let db_path = project.join("board.db");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    let daemon_yaml = format!(
        "listen: 127.0.0.1:0\nsweep_interval_secs: 1\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
        project.display(),
        db_path.display()
    );
    std::fs::write(home.join(".hboard/daemon.yaml"), daemon_yaml).unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &home)
        .env("RUST_LOG", "off")
        .current_dir(&project)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = tokio::io::BufReader::new(stdout);
    let mut line = String::new();
    {
        use tokio::io::AsyncBufReadExt as _;
        reader.read_line(&mut line).await.unwrap();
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
    assert!(line.starts_with("listening on "), "first line: {line:?}");
    let base = format!(
        "http://{}",
        line.trim().strip_prefix("listening on ").unwrap()
    );
    (home, project, base, child)
}

fn ui_secret(home: &Path) -> String {
    std::fs::read_to_string(home.join(".hboard/ui-secret"))
        .unwrap()
        .trim()
        .to_string()
}

async fn get_status(
    client: &reqwest::Client,
    base: &str,
    secret: &str,
) -> (reqwest::StatusCode, serde_json::Value) {
    let resp = client
        .get(format!("{base}/v1/status"))
        .header(reqwest::header::COOKIE, format!("hboard_ui={secret}"))
        .send()
        .await
        .unwrap();
    let code = resp.status();
    let v = resp.json().await.unwrap();
    (code, v)
}

async fn call(
    client: &reqwest::Client,
    base: &str,
    tool: &str,
    token: &str,
    key: &str,
    body: serde_json::Value,
) -> serde_json::Value {
    let resp = client
        .post(format!("{base}/v1/call/{tool}"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Idempotency-Key", key)
        .json(&body)
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("ok"), true, "tool {tool} failed: {v}");
    v.json_field("result").clone()
}

#[tokio::test]
async fn status_json_shape() {
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        let (home, _project, base, mut child) = spawn_daemon("shape").await;
        let secret = ui_secret(&home);
        let client = reqwest::Client::new();

        let (code, v) = get_status(&client, &base, &secret).await;
        assert_eq!(code, reqwest::StatusCode::OK, "status: {v}");
        assert_eq!(v.json_field("ok"), true);
        assert_ne!(v.json_field("version").as_str().unwrap(), "");
        assert!(v.json_field("uptime_secs").as_i64().unwrap() >= 0);
        assert!(v.json_field("started_at").as_str().unwrap().ends_with('Z'));
        let projects = v.json_field("projects").as_array().unwrap();
        assert_eq!(projects.len(), 1);
        let p = &projects.first().expect("in range");
        assert_eq!(p.json_field("name"), "default");
        assert!(p.json_field("records").is_object());
        assert_eq!(p.json_field("open_approvals"), 0);
        assert_eq!(p.json_field("holds").as_array().unwrap().len(), 0);
        assert_eq!(p.json_field("leases").as_array().unwrap().len(), 0);
        assert!(
            p.json_field("db_bytes").as_i64().unwrap() > 0,
            "db file exists: {p}"
        );
        assert_eq!(*p.json_field("schema_version"), SCHEMA_VERSION);
        // Sweeper runs every 1s in this fixture: poll until the timestamp
        // appears (F3: no fixed sleep before a state assertion — on a loaded
        // box the sweeper task may not have been scheduled yet).
        let mut v2 = get_status(&client, &base, &secret).await.1;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !v2.json_field("last_sweep_at").is_string() && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            v2 = get_status(&client, &base, &secret).await.1;
        }
        assert!(
            v2.json_field("last_sweep_at").is_string(),
            "after polling: {v2}"
        );

        // No cookie -> 401; a role token -> 403 wrong_credential.
        let resp = client
            .get(format!("{base}/v1/status"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
        let resp = client
            .get(format!("{base}/v1/status"))
            .header("Authorization", "Bearer some-role-token")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);
        let v: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(v.json_field("error").json_field("code"), "wrong_credential");

        child.kill().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn status_counts_match_board() {
    tokio::time::timeout(std::time::Duration::from_secs(90), async {
        let (home, project, base, mut child) = spawn_daemon("counts").await;
        let secret = ui_secret(&home);
        // One builder token, one filed record, one claimed step — all through
        // the binary's own subcommands and the HTTP API, no db seeding.
        let out = run_cli(
            &home,
            &project,
            &[
                "token", "create", "--role", "builder", "--machine", "m", "--project", "default",
            ],
        );
        assert!(out.status.success());
        let tok = field(&String::from_utf8_lossy(&out.stdout), "token: ").to_string();
        let out = run_cli(
            &home,
            &project,
            &[
                "file", "--url", &base, "--project", "default", "--kind", "task", "--title", "T",
                "--criterion", "[test] x", "--workflow", "coding-task",
            ],
        );
        assert!(out.status.success());
        let rec_id = field(&String::from_utf8_lossy(&out.stdout), "record: ").to_string();

        let client = reqwest::Client::new();
        let j = call(
            &client,
            &base,
            "join",
            &tok,
            "j1",
            serde_json::json!({"harness": "claude-code", "model": "claude-sonnet-4", "team": "implementation", "role": "builder"}),
        )
        .await;
        let sid = j.json_field("session_id").as_str().unwrap().to_string();
        let c = call(
            &client,
            &base,
            "claim_next",
            &tok,
            "c1",
            serde_json::json!({"session_id": sid, "record_id": rec_id}),
        )
        .await;
        let step_id = c.json_field("step_id").as_str().unwrap().to_string();

        let (_, v) = get_status(&client, &base, &secret).await;
        let p = &v.json_field("projects").get(0).expect("in range");
        // records: one open record, matching /v1/board.
        let board: serde_json::Value = client
            .get(format!("{base}/v1/board"))
            .header(reqwest::header::COOKIE, format!("hboard_ui={secret}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let board_n = i64::try_from(board.json_field("records").as_array().unwrap().len()).expect("count fits");
        let status_n: i64 = p.json_field("records")
            .as_object()
            .unwrap()
            .values()
            .map(|n| n.as_i64().unwrap())
            .sum();
        assert_eq!(status_n, board_n, "status records vs board: {status_n} vs {board_n}");
        assert_eq!(p.json_field("records").json_field("open"), 1, "records: {}", p.json_field("records"));
        // one active lease, held by the session that claimed.
        let leases = p.json_field("leases").as_array().unwrap();
        assert_eq!(leases.len(), 1);
        assert_eq!(*leases.first().expect("in range").json_field("step_id"), step_id);
        assert_eq!(*leases.first().expect("in range").json_field("holder"), sid);
        assert!(leases.first().expect("in range").json_field("expires_at").as_str().unwrap().ends_with('Z'));
        assert!(leases.first().expect("in range").json_field("age_secs").as_i64().unwrap() >= 0);

        // The CLI screen: exit 0, prints the project and the lease line.
        let out = run_cli(&home, &project, &["status", "--url", &base]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let screen = String::from_utf8_lossy(&out.stdout);
        assert!(screen.contains("hboard "), "{screen}");
        assert!(screen.contains("project default"), "{screen}");
        assert!(screen.contains("open=1"), "{screen}");
        assert!(screen.contains("lease:"), "{screen}");
        assert!(screen.contains(&step_id), "{screen}");
        assert!(
            screen.contains(&format!("schema {SCHEMA_VERSION}")),
            "{screen}"
        );
        // --json prints the raw object.
        let out = run_cli(&home, &project, &["status", "--json", "--url", &base]);
        assert!(out.status.success());
        let j: serde_json::Value =
            serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(j.json_field("ok"), true);
        assert_eq!(j.json_field("projects").get(0).expect("in range").json_field("records").json_field("open"), 1);

        child.kill().await.unwrap();
    })
    .await
    .unwrap();
}

#[test]
fn status_unreachable_exit_2() {
    let home = temp_dir("unreach");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(home.join(".hboard/ui-secret"), "x").unwrap();
    // Port 9 (discard) is closed: connection refused immediately.
    let out = run_cli(&home, &home, &["status", "--url", "http://127.0.0.1:9"]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    // S2: the hint now names `hboard up` (changed message, not assertion shape).
    assert!(stderr.contains("hboard up"), "{stderr}");
    assert!(stderr.contains("unreachable"), "{stderr}");
}
