#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! F1.4: shim correctness tests against the spawned binary.

use hboard::JsonField;
use std::io::Write;
use std::process::{Command, Stdio};

fn spawn_shim(token: Option<&str>, url: &str) -> std::process::Child {
    let bin = env!("CARGO_BIN_EXE_hboard");
    let mut cmd = Command::new(bin);
    cmd.args(["mcp"])
        .env("HBOARD_URL", url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    if let Some(t) = token {
        cmd.env("HBOARD_TOKEN", t);
    } else {
        cmd.env_remove("HBOARD_TOKEN");
    }
    cmd.spawn().unwrap()
}

/// Send lines, close stdin, collect all stdout lines.
fn exchange(child: std::process::Child, lines: &[serde_json::Value]) -> Vec<serde_json::Value> {
    let mut child = child;
    {
        let mut stdin = child.stdin.take().unwrap();
        for l in lines {
            let _ = writeln!(stdin, "{l}");
        }
        // drop stdin -> EOF
    }
    let output = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

#[test]
fn initialize_then_list_tools() {
    let child = spawn_shim(Some("t"), "http://127.0.0.1:1");
    let out = exchange(
        child,
        &[
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
            serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        ],
    );
    assert_eq!(out.len(), 2);
    assert!(out
        .first()
        .expect("in range")
        .json_field("result")
        .json_field("protocolVersion")
        .is_string());
    assert!(
        out.get(1)
            .expect("in range")
            .json_field("result")
            .json_field("tools")
            .as_array()
            .unwrap()
            .len()
            > 5
    );
}

#[test]
fn notification_gets_no_reply() {
    let child = spawn_shim(Some("t"), "http://127.0.0.1:1");
    let out = exchange(
        child,
        &[
            serde_json::json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":"ping"}),
        ],
    );
    // Only the ping (with id) gets a reply.
    assert_eq!(out.len(), 1);
    assert_eq!(out.first().expect("in range").json_field("id"), 1);
}

#[test]
fn malformed_line_keeps_running() {
    let child = spawn_shim(Some("t"), "http://127.0.0.1:1");
    let out = exchange(
        child,
        &[serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})],
    );
    // Send a malformed line followed by a valid one: use raw strings.
    let bin = env!("CARGO_BIN_EXE_hboard");
    let mut child = Command::new(bin)
        .args(["mcp"])
        .env("HBOARD_TOKEN", "t")
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        let _ = writeln!(stdin, "this is not json");
        let _ = writeln!(
            stdin,
            "{}",
            serde_json::json!({"jsonrpc":"2.0","id":9,"method":"ping"})
        );
    }
    let output = child.wait_with_output().unwrap();
    let lines: Vec<serde_json::Value> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines
            .first()
            .expect("in range")
            .json_field("error")
            .json_field("code"),
        -32700
    );
    assert_eq!(lines.get(1).expect("in range").json_field("id"), 9);
    let _ = out;
}

#[test]
fn unknown_method_is_an_error() {
    let child = spawn_shim(Some("t"), "http://127.0.0.1:1");
    let out = exchange(
        child,
        &[serde_json::json!({"jsonrpc":"2.0","id":5,"method":"bogus/method"})],
    );
    assert_eq!(out.len(), 1);
    assert_eq!(
        out.first()
            .expect("in range")
            .json_field("error")
            .json_field("code"),
        -32601
    );
}

#[test]
fn daemon_down_gives_a_tool_error() {
    let child = spawn_shim(Some("t"), "http://127.0.0.1:1");
    let out = exchange(
        child,
        &[
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"join","arguments":{}}}),
        ],
    );
    assert_eq!(
        out.first()
            .expect("in range")
            .json_field("result")
            .json_field("isError"),
        true
    );
}

#[test]
fn stdin_close_exits_zero() {
    let child = spawn_shim(Some("t"), "http://127.0.0.1:1");
    let mut child = child;
    drop(child.stdin.take()); // close immediately
    let status = child.wait().unwrap();
    assert!(status.success());
}

#[test]
fn token_missing_exits_with_a_message() {
    let bin = env!("CARGO_BIN_EXE_hboard");
    let out = Command::new(bin)
        .args(["mcp"])
        .env_remove("HBOARD_TOKEN")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("HBOARD_TOKEN"));
}
