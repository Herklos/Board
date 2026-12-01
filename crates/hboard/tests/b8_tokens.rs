#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! B8: token lifecycle. `hboard token list` never prints a secret; a revoked
//! or rotated-out token is refused on its next call with a typed error; a
//! lease held by a revoked token is not freed at once (it expires normally).

use hboard::JsonField;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-b8-{}-{}-{}", tag, std::process::id(), n));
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

fn run_cli(home: &Path, cwd: &Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn field<'a>(stdout: &'a str, prefix: &str) -> &'a str {
    stdout
        .lines()
        .find_map(|l| l.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("no '{prefix}' line in: {stdout}"))
}

async fn spawn_daemon(tag: &str) -> (PathBuf, PathBuf, String, tokio::process::Child) {
    let home = temp_dir(&format!("{tag}-home"));
    let project = temp_dir(&format!("{tag}-proj"));
    copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
    let db_path = project.join("board.db");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nsweep_interval_secs: 5\nlease_build_minutes: 120\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            db_path.display()
        ),
    )
    .unwrap();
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

async fn call_raw(
    client: &reqwest::Client,
    base: &str,
    tool: &str,
    token: &str,
    key: &str,
    body: serde_json::Value,
) -> (reqwest::StatusCode, serde_json::Value) {
    let resp = client
        .post(format!("{base}/v1/call/{tool}"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Idempotency-Key", key)
        .json(&body)
        .send()
        .await
        .unwrap();
    let code = resp.status();
    let v = resp.json().await.unwrap();
    (code, v)
}

async fn call_ok(
    client: &reqwest::Client,
    base: &str,
    tool: &str,
    token: &str,
    key: &str,
    body: serde_json::Value,
) -> serde_json::Value {
    let (code, v) = call_raw(client, base, tool, token, key, body).await;
    assert_eq!(code, reqwest::StatusCode::OK, "tool {tool} -> {code}: {v}");
    assert_eq!(v.json_field("ok"), true, "tool {tool}: {v}");
    v.json_field("result").clone()
}

fn make_token(home: &Path, project: &Path, role: &str, machine: &str) -> String {
    let out = run_cli(
        home,
        project,
        &[
            "token",
            "create",
            "--role",
            role,
            "--machine",
            machine,
            "--project",
            "default",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    field(&String::from_utf8_lossy(&out.stdout), "token: ").to_string()
}

fn file_task(home: &Path, project: &Path, base: &str, title: &str) -> String {
    let out = run_cli(
        home,
        project,
        &[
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
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    field(&String::from_utf8_lossy(&out.stdout), "record: ").to_string()
}

#[tokio::test]
async fn revoked_token_rejected_next_call_and_lease_not_freed() {
    tokio::time::timeout(std::time::Duration::from_secs(90), async {
        let (home, project, base, mut child) = spawn_daemon("revoke").await;
        let tok = make_token(&home, &project, "builder", "m1");
        let rec = file_task(&home, &project, &base, "T");
        let client = reqwest::Client::new();
        let j = call_ok(&client, &base, "join", &tok, "j1", serde_json::json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"})).await;
        let sid = j.json_field("session_id").as_str().unwrap().to_string();
        let c = call_ok(&client, &base, "claim_next", &tok, "c1", serde_json::json!({"session_id": sid, "record_id": rec})).await;
        assert!(c.json_field("step_id").is_string());

        // Revoke: the next call is refused with a typed error.
        let out = run_cli(&home, &project, &["token", "revoke", "--role", "builder", "--machine", "m1"]);
        assert!(out.status.success());
        let (_code, v) = call_raw(&client, &base, "list_items", &tok, "l1", serde_json::json!({"session_id": sid})).await;
        assert_eq!(v.json_field("ok"), false, "revoked token refused: {v}");
        assert_eq!(v.json_field("error").json_field("code"), "bad_token", "typed error: {v}");
        assert!(v.json_field("error").json_field("next").as_str().unwrap().contains("token"), "clear next: {v}");

        // The lease is NOT freed at once: /v1/status still shows it leased.
        let secret = std::fs::read_to_string(home.join(".hboard/ui-secret")).unwrap();
        let resp = client
            .get(format!("{base}/v1/status"))
            .header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim()))
            .send()
            .await
            .unwrap();
        let v: serde_json::Value = resp.json().await.unwrap();
        let leases = v.json_field("projects").get(0).expect("in range").json_field("leases").as_array().unwrap();
        assert_eq!(leases.len(), 1, "lease survives revocation until expiry: {v}");

        child.kill().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn rotated_old_token_rejected_new_accepted() {
    tokio::time::timeout(std::time::Duration::from_secs(90), async {
        let (home, project, base, mut child) = spawn_daemon("rotate").await;
        let old = make_token(&home, &project, "reviewer", "m2");
        let client = reqwest::Client::new();
        // Old token works before rotation.
        let (code, v) = call_raw(&client, &base, "join", &old, "j0", serde_json::json!({"harness":"codex","model":"gpt-5","team":"implementation","role":"reviewer"})).await;
        assert_eq!((code, v.json_field("ok").clone()), (reqwest::StatusCode::OK, true.into()), "{v}");

        let out = run_cli(&home, &project, &["token", "rotate", "--role", "reviewer", "--machine", "m2", "--project", "default"]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let stdout = String::from_utf8_lossy(&out.stdout);
        let new = field(&stdout, "token: ").to_string();
        assert_ne!(old, new);
        // The new token is printed exactly once.
        assert_eq!(stdout.matches("token: ").count(), 1, "printed once: {stdout}");

        // Old token refused on its next call; new token accepted.
        let (_code, v) = call_raw(&client, &base, "list_items", &old, "l1", serde_json::json!({"session_id": "x"})).await;
        assert_eq!(v.json_field("ok"), false, "rotated-out token refused: {v}");
        assert_eq!(v.json_field("error").json_field("code"), "bad_token");
        let (code, v) = call_raw(&client, &base, "join", &new, "j2", serde_json::json!({"harness":"codex","model":"gpt-5","team":"implementation","role":"reviewer"})).await;
        assert_eq!(code, reqwest::StatusCode::OK, "{v}");
        assert_eq!(v.json_field("ok"), true);

        child.kill().await.unwrap();
    })
    .await
    .unwrap();
}

#[test]
fn grants_list_never_prints_secret() {
    let home = temp_dir("list-home");
    let project = temp_dir("list-proj");
    copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
    let db_path = project.join("board.db");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            db_path.display()
        ),
    )
    .unwrap();
    let tok = make_token(&home, &project, "builder", "laptop-a");
    let sha = {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(tok.as_bytes());
        hex::encode(h.finalize())
    };
    let out = run_cli(&home, &project, &["token", "list", "--project", "default"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stdout.contains(&tok), "token printed: {stdout}");
    assert!(!stdout.contains(&sha), "token hash printed: {stdout}");
    assert!(
        stdout.contains("role=builder") && stdout.contains("machine=laptop-a"),
        "{}",
        stdout
    );
    assert!(stdout.contains("project=default"), "{}", stdout);
}
