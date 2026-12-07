#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! C10/C11: one real-process test. The actual `hboard` binary is spawned with
//! a temp HOME, a temp project whose .hboard/ is copied from the repo's, and
//! listen port 0. The test reads the "listening on <addr>" first stdout line,
//! then uses ONLY the binary's own subcommands to set up and drive the board:
//! `hboard token create` for a builder and a reviewer, `hboard file` to file
//! the task (no direct database seeding), then plain HTTP for the session
//! flow: join both roles (different model families), run coding-task through
//! one reject and one accept, and check the record is done. The daemon
//! process is killed at the end.

use hboard::JsonField;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-c10-{}-{}-{}", tag, std::process::id(), n));
    // X1: clear a stale dir first — a reused pid across runs otherwise makes
    // the fresh HOME collide with a previous run's database ("exists").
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

const EV_OK: &str = r#"{"check":"cargo test --workspace","exit_code":0}"#;

/// Run the real binary once with the temp HOME and return its stdout.
fn run_cli(home: &Path, cwd: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "hboard {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn field<'a>(stdout: &'a str, prefix: &str) -> &'a str {
    stdout
        .lines()
        .find_map(|l| l.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("no '{prefix}' line in: {stdout}"))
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
#[expect(
    clippy::too_many_lines,
    reason = "one real daemon drives the whole coding task"
)]
async fn real_daemon_port_zero_and_full_coding_task_over_http() {
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        let home = temp_dir("home");
        let project = temp_dir("proj");
        // Temp project: .hboard/ copied from the repo's, db inside the temp dir.
        copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
        let db_path = project.join("board.db");
        // Temp HOME with daemon.yaml: port 0, one project rooted at the temp dir.
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        let daemon_yaml = format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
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
        // First stdout line must be "listening on <addr>" (port 0 resolved).
        let mut reader = tokio::io::BufReader::new(stdout);
        let mut line = String::new();
        {
            use tokio::io::AsyncBufReadExt as _;
            reader.read_line(&mut line).await.unwrap();
        }
        // Drain the rest so the daemon never blocks on a full pipe.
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
        assert!(
            line.starts_with("listening on "),
            "first stdout line was: {line:?}"
        );
        let addr = line.trim().strip_prefix("listening on ").unwrap();
        let base = format!("http://{addr}");

        // Setup uses only the binary's own subcommands: token create + file.
        let b_out = run_cli(
            &home,
            &project,
            &[
                "token", "create", "--role", "builder", "--machine", "laptop-a", "--project",
                "default",
            ],
        );
        let b_tok = field(&b_out, "token: ").to_string();
        let r_out = run_cli(
            &home,
            &project,
            &[
                "token", "create", "--role", "reviewer", "--machine", "laptop-b", "--project",
                "default",
            ],
        );
        let r_tok = field(&r_out, "token: ").to_string();
        let f_out = run_cli(
            &home,
            &project,
            &[
                "file", "--url", &base, "--project", "default", "--kind", "task", "--title",
                "T", "--criterion", "[test] x", "--workflow", "coding-task",
            ],
        );
        let rec_id = field(&f_out, "record: ").to_string();
        assert_eq!(
            field(&f_out, "open: "),
            format!("{base}/app/board?item={rec_id}")
        );

        let client = reqwest::Client::new();
        // Join a builder (anthropic family) and a reviewer (openai family).
        let b = call(
            &client,
            &base,
            "join",
            &b_tok,
            "j1",
            serde_json::json!({"harness": "claude-code", "model": "claude-sonnet-4", "team": "implementation", "role": "builder"}),
        )
        .await;
        let b = b.json_field("session_id").as_str().unwrap().to_string();
        let r = call(
            &client,
            &base,
            "join",
            &r_tok,
            "j2",
            serde_json::json!({"harness": "codex", "model": "gpt-5", "team": "implementation", "role": "reviewer"}),
        )
        .await;
        let r = r.json_field("session_id").as_str().unwrap().to_string();

        // Builder claims and submits.
        let claim = call(
            &client,
            &base,
            "claim_next",
            &b_tok,
            "c1",
            serde_json::json!({"session_id": b, "record_id": rec_id}),
        )
        .await;
        let step_id = claim.json_field("step_id").as_str().unwrap().to_string();
        let s = call(
            &client,
            &base,
            "submit",
            &b_tok,
            "s1",
            serde_json::json!({"session_id": b, "step_id": step_id, "commit": "aaa111", "evidence": EV_OK}),
        )
        .await;
        assert_eq!(s.json_field("state"), "verifying");

        // Reviewer claims the verifying step and rejects once.
        let claim = call(
            &client,
            &base,
            "claim_next",
            &r_tok,
            "c2",
            serde_json::json!({"session_id": r, "record_id": rec_id}),
        )
        .await;
        assert_eq!(*claim.json_field("step_id"), step_id);
        let v = call(
            &client,
            &base,
            "verify",
            &r_tok,
            "v1",
            serde_json::json!({"session_id": r, "step_id": step_id, "decision": "reject", "note": "fix it", "failing_clause": "[test] x"}),
        )
        .await;
        // on_reject loops the step back to the builder: state queued again.
        assert_eq!(v.json_field("state"), "queued");

        // Loop back to the builder, resubmit, reviewer accepts.
        call(
            &client,
            &base,
            "claim_next",
            &b_tok,
            "c3",
            serde_json::json!({"session_id": b, "record_id": rec_id}),
        )
        .await;
        call(
            &client,
            &base,
            "submit",
            &b_tok,
            "s2",
            serde_json::json!({"session_id": b, "step_id": step_id, "commit": "bbb222", "evidence": EV_OK}),
        )
        .await;
        call(
            &client,
            &base,
            "claim_next",
            &r_tok,
            "c4",
            serde_json::json!({"session_id": r, "record_id": rec_id}),
        )
        .await;
        let v = call(
            &client,
            &base,
            "verify",
            &r_tok,
            "v2",
            serde_json::json!({"session_id": r, "step_id": step_id, "decision": "accept", "note": "looks good"}),
        )
        .await;
        assert_eq!(v.json_field("state"), "accepted");

        // The run is done and the record status was updated (plain GET, no token).
        let secret = std::fs::read_to_string(home.join(".hboard/ui-secret")).unwrap();
        let resp = client
            .get(format!("{}/v1/records/{}", base, rec_id.replace('#', "%23")))
            .header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim()))
            .send()
            .await
            .unwrap();
        let v: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(v.json_field("record").json_field("status"), "done", "record: {v}");

        child.kill().await.unwrap();
        let _ = child.wait().await;
    })
    .await
    .unwrap();
}
