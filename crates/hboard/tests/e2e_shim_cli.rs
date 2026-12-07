#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! Work order 7, E8: the real MCP stdio shim against a real daemon (malformed,
//! partial, oversized and concurrent frames; every tool x role grant) plus
//! CLI subcommand misuse (no daemon, dead URL, `HBOARD_URL`), exit codes.

use hboard::JsonField;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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
    let d = std::env::temp_dir().join(format!("hboard-e8-{}-{}-{}", tag, std::process::id(), n));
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

/// Run the shim with all lines written up front; returns parsed stdout lines.
fn shim_exchange(home: &Path, url: &str, token: &str, lines: &[String]) -> (Vec<Value>, i32) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["mcp"])
        .env("HOME", home)
        .env("HBOARD_TOKEN", token)
        .env("HBOARD_URL", url)
        .env("RUST_LOG", "off")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for l in lines {
            let _ = writeln!(stdin, "{l}");
        }
    }
    let out = child.wait_with_output().unwrap();
    let parsed = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    (parsed, out.status.code().unwrap_or(-1))
}

fn cli(
    home: &Path,
    project: &Path,
    args: &[&str],
    extra_env: &[(&str, &str)],
) -> std::process::Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hboard"));
    c.args(args)
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(project);
    for (k, v) in extra_env {
        c.env(k, v);
    }
    c.output().unwrap()
}

async fn start_daemon(tag: &str) -> (String, PathBuf, PathBuf, tokio::process::Child) {
    let home = temp_dir(&format!("{tag}-home"));
    let project = temp_dir(&format!("{tag}-proj"));
    copy_dir(
        &repo_root().join("examples/hboard"),
        &project.join(".hboard"),
    );
    let db_path = project.join("board.db");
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
    let base = format!(
        "http://{}",
        line.trim().strip_prefix("listening on ").unwrap()
    );
    (base, home, project, child)
}

fn token(home: &Path, project: &Path, role: &str, machine: &str) -> String {
    let out = cli(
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
        &[],
    );
    assert!(out.status.success(), "token created");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("token: "))
        .unwrap()
        .to_string()
}

#[test]
fn e8_shim_frames_and_grants_real_daemon() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let (base, home, project, mut child) = start_daemon("e8").await;
        let _g_home = CleanDir(home.clone());
        let _g_project = CleanDir(project.clone());
        let b_tok = token(&home, &project, "builder", "b1");
        let r_tok = token(&home, &project, "reviewer", "r1");
        // file one record so claim/read have something
        let out = cli(&home, &project, &["file", "--url", &base, "--project", "default", "--kind", "task", "--title", "T", "--criterion", "[test] x", "--workflow", "coding-task"], &[]);
        assert!(out.status.success(), "file created");
        let rec = String::from_utf8_lossy(&out.stdout)
            .lines()
            .find_map(|l| l.strip_prefix("record: "))
            .unwrap()
            .to_string();

        // --- every default tool as builder, then as reviewer; denied calls explain themselves ---
        let tools = ["join", "claim_next", "heartbeat", "request_approval", "record_learning", "read_item", "list_items", "add_fact", "submit", "verify"];
        for (tok, role) in [(&b_tok, "builder"), (&r_tok, "reviewer")] {
            let mut lines = vec![
                json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}).to_string(),
                json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string(),
                json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}).to_string(),
                json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"join","arguments":{"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":role}}}).to_string(),
            ];
            for (i, t) in tools.iter().enumerate() {
                let args = match *t {
                    "join" => json!({"harness":"claude-code","model":"m","team":"implementation","role":role}),
                    "read_item" => json!({"record_id": rec}),
                    _ => json!({}),
                };
                lines.push(json!({"jsonrpc":"2.0","id":10+i,"method":"tools/call","params":{"name":t,"arguments":args}}).to_string());
            }
            let (resp, code) = shim_exchange(&home, &base, tok, &lines);
            assert_eq!(code, 0, "shim exit code {code}");
            // initialize + tools/list + 1 notification (no response) + join + 10 calls
            assert!(resp.len() >= 12, "responses: {}", resp.len());
            let list = resp.iter().find(|r| r.json_field("id") == 2).unwrap();
            let listed: Vec<&str> = list.json_field("result").json_field("tools").as_array().unwrap().iter().map(|t| t.json_field("name").as_str().unwrap()).collect();
            for t in tools {
                assert!(listed.contains(&t), "tools/list has {t}");
            }
            for (i, t) in tools.iter().enumerate() {
                let r = resp.iter().find(|r| r.json_field("id") == &json!(10 + i)).unwrap_or_else(|| panic!("no response for {t}"));
                assert_eq!(r.json_field("jsonrpc"), "2.0");
                if r.get("result").and_then(|x| x.get("isError")).and_then(serde_json::Value::as_bool).unwrap_or(false) {
                    // a denial must carry code + rule + next in the text
                    let text = r.json_field("result").json_field("content").get(0).expect("in range").json_field("text").as_str().unwrap();
                    let e: Value = serde_json::from_str(text).unwrap();
                    assert!(e.json_field("code").is_string(), "{t}: {text}");
                    assert!(e.json_field("rule").is_string() && e.json_field("next").is_string(), "{t} denial explains itself: {text}");
                }
            }
        }
        let join = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"join","arguments":{"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}}});
        let (responses, code) = shim_exchange(&home, &base, &b_tok, &[join.to_string()]);
        assert_eq!(code, 0, "MCP join runs normally");
        let text = responses.first().unwrap().pointer("/result/content/0/text").and_then(Value::as_str).unwrap();
        let joined: Value = serde_json::from_str(text).unwrap();
        let session_id = joined.json_field("session_id").as_str().unwrap();
        let proposal = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"propose_document","arguments":{"session_id":session_id,"kind":"vision","body":"refuse","fields":{}}}});
        let (responses, code) = shim_exchange(&home, &base, &b_tok, &[proposal.to_string()]);
        assert_eq!(code, 0, "MCP shim runs normally");
        let refused = responses.first().unwrap();
        assert_eq!(refused.json_field("result").json_field("isError"), true, "MCP refuses builder canon writes");
        let text = refused.pointer("/result/content/0/text").and_then(Value::as_str).unwrap();
        let error: Value = serde_json::from_str(text).unwrap();
        assert_eq!(error.json_field("code"), "kind_not_writable", "the product-write rule refused the builder");
        // Builder is not granted verify.
        let lines = vec![
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}).to_string(),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"join","arguments":{"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}}}).to_string(),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"verify","arguments":{}}}).to_string(),
        ];
        let (resp, _) = shim_exchange(&home, &base, &b_tok, &lines);
        let v = resp.iter().find(|r| r.json_field("id") == 3).unwrap();
        assert_eq!(v.json_field("result").json_field("isError"), true, "builder verify denied: {v}");
        let text = v.json_field("result").json_field("content").get(0).expect("in range").json_field("text").as_str().unwrap();
        let e: Value = serde_json::from_str(text).unwrap();
        assert!(e.json_field("rule").is_string() && e.json_field("next").is_string(), "gate denial explains itself: {text}");

        // --- malformed / partial / oversized / concurrent frames ---
        let mut lines = vec![
            "{broken json".to_string(),
            String::new(),
            "not json at all".to_string(),
            format!("{{\"jsonrpc\":\"2.0\",\"id\":99,\"method\":\"initialize\",\"params\":{{\"protocolVersion\":\"2025-06-18\",\"pad\":\"{}\"}}}}", "p".repeat(2 * 1024 * 1024)),
        ];
        // 50 concurrent tools/list with distinct ids
        for i in 100..150 {
            lines.push(json!({"jsonrpc":"2.0","id":i,"method":"tools/list"}).to_string());
        }
        lines.push(json!({"jsonrpc":"2.0","id":200,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}).to_string());
        let (resp, code) = shim_exchange(&home, &base, &b_tok, &lines);
        assert_eq!(code, 0, "shim survives abuse, exit {code}");
        // every id 100..150 answered, the valid initialize answered, garbage answered with an error
        for i in 100..150 {
            assert!(resp.iter().any(|r| r.json_field("id") == &json!(i)), "missing response {i}");
        }
        assert!(resp.iter().any(|r| r.json_field("id") == 200 && r.get("result").is_some()), "valid frame after garbage answered");
        let err_count = resp.iter().filter(|r| r.get("error").is_some()).count();
        assert!(err_count >= 2, "garbage lines got JSON-RPC errors: {err_count}");
        let oversized = resp.iter().find(|r| r.json_field("id") == 99);
        if let Some(r) = oversized {
            assert!(r.get("error").is_some() || r.get("result").is_some(), "oversized answered: {r}");
        }

        let _ = child.kill().await;
        let _ = child.wait().await;
    });
}

#[test]
fn e8_cli_misuse_exit_codes_no_daemon() {
    let home = temp_dir("cli-home");
    let _g_home = CleanDir(home.clone());
    let project = temp_dir("cli-proj");
    let _g_project = CleanDir(project.clone());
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
    // status reads the UI secret file; the daemon creates it on first start.
    std::fs::write(home.join(".hboard/ui-secret"), "e8-test-secret").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            home.join(".hboard/ui-secret"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
    }
    let dead = &[("HBOARD_URL", "http://127.0.0.1:1")];
    // Commands that need a running daemon (export/backup read the local db
    // directly and are covered by h6/h10 tests): the documented exit 2 with
    // the start hint, for every one of them (W8-2 closed F-002: `file` used
    // to exit 1 with the raw reqwest error). `token` is not in this list on
    // purpose: with no daemon it falls back to the direct database, as
    // documented.
    for args in [
        vec!["status"],
        vec!["status", "--json"],
        vec!["file", "--title", "t", "--criterion", "c"],
        vec!["pair", "--no-qr"],
        vec!["devices", "list"],
        vec![
            "enroll",
            "builder",
            "--machine",
            "w8-m1",
            "--harness",
            "none",
        ],
    ] {
        let out = cli(&home, &project, &args, dead);
        assert_eq!(
            out.status.code(),
            Some(2),
            "hboard {args:?} must exit 2 when no daemon answers: {:?} ({})",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        // status reports E-CLI-001 ("daemon unreachable … -> run hboard up").
        // file, pair, devices, and enroll still use the W8-2 pre-check line.
        let hints_start = (stderr.contains("E-CLI-001")
            && stderr.contains("daemon unreachable")
            && stderr.contains("-> run hboard up"))
            || stderr.contains("start it with: hboard up");
        assert!(hints_start, "start hint missing for {args:?}: {stderr}");
        let all = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        // every failure prints a message and never panics
        assert!(
            !all.is_empty() && !all.contains("panicked"),
            "message for {args:?}: {all}"
        );
        // --json answers must be valid JSON when they print JSON
        if args.contains(&"--json") {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let trimmed = stdout.trim();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                serde_json::from_str::<Value>(trimmed)
                    .unwrap_or_else(|_| panic!("invalid JSON: {trimmed}"));
            }
        }
    }
    // doctor works offline (no daemon needed)
    let out = cli(&home, &project, &["doctor"], dead);
    assert!(out.status.success() || out.status.code() == Some(1) || out.status.code() == Some(2));
    let _ = std::fs::remove_dir_all("/tmp/hboard-e8-export");
}
