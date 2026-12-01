#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! HBOARD_TRACE tests: spawned shim binary, JSON-lines trace file.

use std::io::Write;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_hboard-mcp");

fn tmpdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("hboard-trace-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run_shim(lines: &[&str], trace: Option<&std::path::Path>) -> String {
    let mut cmd = Command::new(BIN);
    cmd.env("HBOARD_TOKEN", "sentinel-token-xyz")
        .env("HBOARD_URL", "http://127.0.0.1:1") // daemon down; tools/call errors are fine
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    if let Some(p) = trace {
        cmd.env("HBOARD_TRACE", p);
    } else {
        cmd.env_remove("HBOARD_TRACE");
    }
    let mut child = cmd.spawn().unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for l in lines {
            writeln!(stdin, "{}", l).unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[test]
fn trace_is_off_by_default() {
    let dir = tmpdir("off");
    let stdout = run_shim(
        &["{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}"],
        None,
    );
    assert!(stdout.contains("\"id\":1"));
    // No trace file should be created anywhere we asked for.
    assert!(!dir.join("trace.jsonl").exists());
}

#[test]
fn trace_records_methods_and_versions() {
    let dir = tmpdir("methods");
    let trace = dir.join("trace.jsonl");
    run_shim(
        &[
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{},\"clientInfo\":{\"name\":\"t\",\"version\":\"0\"}}}",
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{\"_meta\":{\"io.modelcontextprotocol/protocolVersion\":\"2025-06-18\"}}}",
        ],
        Some(&trace),
    );
    let content = std::fs::read_to_string(&trace).unwrap();
    let lines: Vec<&str> = content.lines().collect();
    // 3 in + 2 out (notification gets no reply).
    assert_eq!(lines.len(), 5, "trace lines: {}", content);
    assert!(content.contains("\"method\":\"initialize\""));
    assert!(content.contains("\"protocol_version\":\"2024-11-05\""));
    assert!(content.contains("\"protocol_version\":\"2025-06-18\""));
    assert!(content.contains("\"kind\":\"notification\""));
    assert!(content.contains("\"direction\":\"out\""));
}

#[test]
fn trace_never_contains_token_or_arguments() {
    let dir = tmpdir("secrets");
    let trace = dir.join("trace.jsonl");
    run_shim(
        &[
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"join\",\"arguments\":{\"session_id\":\"sentinel-arg-123\"}}}",
        ],
        Some(&trace),
    );
    let content = std::fs::read_to_string(&trace).unwrap();
    assert!(
        !content.contains("sentinel-token-xyz"),
        "token leaked: {}",
        content
    );
    assert!(
        !content.contains("sentinel-arg-123"),
        "argument leaked: {}",
        content
    );
    // The method name itself is metadata and is allowed.
    assert!(content.contains("\"method\":\"tools/call\""));
}

#[test]
fn trace_file_is_private() {
    let dir = tmpdir("mode");
    let trace = dir.join("trace.jsonl");
    run_shim(
        &["{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}"],
        Some(&trace),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&trace).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "trace file mode is {:o}", mode & 0o777);
    }
}
