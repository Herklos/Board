#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    reason = "integration fixtures use panics as assertions"
)]

//! Private credential file CLI tests using only a loopback fake.

use serde_json::{json, Value};
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const CANARY: &str = "fake-mcp-env-file-canary-42";
const LIST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = if cfg!(target_os = "macos") {
            "/private/tmp"
        } else {
            "/tmp"
        };
        let output = Command::new("mktemp")
            .args(["-d", &format!("{root}/hboard-mcp-env.XXXXXXXX")])
            .output()
            .unwrap();
        assert!(output.status.success(), "mktemp failed");
        Self(PathBuf::from(
            String::from_utf8(output.stdout).unwrap().trim(),
        ))
    }

    fn write(&self, text: &str) -> PathBuf {
        let path = self.0.join("credentials");
        std::fs::write(&path, text).unwrap();
        mode(&path, 0o600);
        path
    }

    fn command(&self, path: Option<&Path>) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hboard"));
        cmd.env_clear()
            .env("HOME", &self.0)
            .current_dir(&self.0)
            .arg("mcp");
        if let Some(path) = path {
            cmd.arg("--env-file").arg(path);
        }
        cmd
    }

    fn refused(&self, path: &Path, code: &str) {
        assert_refused(&self.command(Some(path)).output().unwrap(), code);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mode(path: &Path, bits: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits)).unwrap();
}

fn assert_no_canary(bytes: &[u8]) {
    assert!(
        !String::from_utf8_lossy(bytes).contains(CANARY),
        "credential canary leaked"
    );
}

fn assert_refused(out: &Output, code: &str) {
    assert!(!out.status.success(), "unsafe configuration accepted");
    assert_eq!(out.stdout.len(), 0, "startup failure wrote to stdout");
    assert_no_canary(&out.stderr);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(code),
        "expected startup error {code}"
    );
}

fn exchange(mut cmd: Command, lines: &[&str]) -> Output {
    assert!(
        !cmd.get_args()
            .any(|arg| arg.to_string_lossy().contains(CANARY)),
        "credential included in argv"
    );
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for line in lines {
            writeln!(stdin, "{line}").unwrap();
        }
    }
    child.wait_with_output().unwrap()
}

async fn policy(headers: axum::http::HeaderMap) -> axum::Json<Value> {
    assert!(
        headers
            .get("authorization")
            .is_some_and(|header| header == format!("Bearer {CANARY}").as_str()),
        "fake daemon did not receive the expected bearer"
    );
    assert_eq!(
        headers
            .get("x-hboard-project")
            .and_then(|v| v.to_str().ok()),
        Some("file-project"),
        "fake daemon did not receive the selected project"
    );
    axum::Json(json!({"result":{"idle_wait_minutes":0}}))
}

async fn fake_daemon() -> (String, tokio::task::JoinHandle<()>) {
    use axum::{routing::post, Router};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new().route("/v1/loop/policy", post(policy)).route(
        "/v1/call/join",
        post(|headers| async move {
            let _ = policy(headers).await;
            axum::Json(json!({"ok":true,"result":{"credential":CANARY}}))
        }),
    );
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, task)
}

#[tokio::test(flavor = "multi_thread")]
async fn valid_file_connects_and_canary_stays_private() {
    let fixture = Fixture::new();
    let (url, server) = fake_daemon().await;
    let path = fixture.write(&format!(
        "export HBOARD_TOKEN='{CANARY}'\nHBOARD_URL={url}\nset -gx HBOARD_PROJECT file-project\n"
    ));
    let trace = fixture.0.join("trace");
    let mut cmd = fixture.command(Some(&path));
    cmd.env("HBOARD_URL", "ignored")
        .env("HBOARD_PROJECT", "ignored")
        .env("HBOARD_TRACE", &trace);
    let call =
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"join","arguments":{}}}"#;
    let out = exchange(cmd, &[LIST, call]);
    server.abort();
    assert!(out.status.success(), "file-mode shim failed");
    assert_no_canary(&out.stderr);
    assert_eq!(out.stderr.len(), 0);
    assert_no_canary(&out.stdout);
    assert_no_canary(&std::fs::read(trace).unwrap());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("response withheld"),
        "fake daemon's credential-bearing response was not withheld"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_flag_preserves_tools_list_bytes() {
    let fixture = Fixture::new();
    let (url, server) = fake_daemon().await;
    let path = fixture.write(&format!(
        "HBOARD_TOKEN={CANARY}\nHBOARD_URL={url}\nHBOARD_PROJECT=file-project\n"
    ));
    let mut cmd = fixture.command(None);
    cmd.env("HBOARD_TOKEN", CANARY)
        .env("HBOARD_URL", url)
        .env("HBOARD_PROJECT", "file-project");
    let legacy = exchange(cmd, &[LIST]);
    let file = exchange(fixture.command(Some(&path)), &[LIST]);
    server.abort();
    assert!(
        legacy.status.success() && file.status.success(),
        "tools/list shim failed"
    );
    assert_eq!(legacy.stderr.len(), 0);
    assert_eq!(legacy.stdout, file.stdout);
    let response: Value = serde_json::from_slice(&legacy.stdout).unwrap();
    assert_eq!(
        response
            .pointer("/result/tools")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        12,
        "default tools/list count changed"
    );
}

#[test]
fn refuses_relative_path() {
    Fixture::new().refused(Path::new("credentials"), "E-MCP-002");
}

#[test]
fn refuses_symlink() {
    let fixture = Fixture::new();
    let target = fixture.write(&format!("HBOARD_TOKEN={CANARY}"));
    let link = fixture.0.join("link");
    symlink(target, &link).unwrap();
    fixture.refused(&link, "E-MCP-003");
}

#[test]
fn refuses_nonregular_file() {
    let fixture = Fixture::new();
    let path = fixture.0.join("directory");
    std::fs::create_dir(&path).unwrap();
    fixture.refused(&path, "E-MCP-003");
}

#[test]
fn refuses_mode_0644() {
    let fixture = Fixture::new();
    let path = fixture.write(&format!("HBOARD_TOKEN={CANARY}"));
    mode(&path, 0o644);
    fixture.refused(&path, "E-MCP-003");
}

#[test]
fn refuses_mode_0400() {
    let fixture = Fixture::new();
    let path = fixture.write(&format!("HBOARD_TOKEN={CANARY}"));
    mode(&path, 0o400);
    fixture.refused(&path, "E-MCP-003");
}

#[test]
fn refuses_parent_mode_0755() {
    let fixture = Fixture::new();
    let path = fixture.write(&format!("HBOARD_TOKEN={CANARY}"));
    mode(&fixture.0, 0o755);
    fixture.refused(&path, "E-MCP-004");
}

#[test]
fn refuses_unknown_key() {
    let fixture = Fixture::new();
    let path = fixture.write(&format!("HBOARD_TOKEN={CANARY}\n{CANARY}=unknown\n"));
    fixture.refused(&path, "E-MCP-006");
}

#[test]
fn refuses_malformed_assignment() {
    let fixture = Fixture::new();
    let path = fixture.write(CANARY);
    fixture.refused(&path, "E-MCP-005");
}

#[test]
fn refuses_missing_token() {
    let fixture = Fixture::new();
    let path = fixture.write("HBOARD_PROJECT=file-project");
    fixture.refused(&path, "E-MCP-007");
}

#[test]
fn refuses_token_also_in_environment() {
    let fixture = Fixture::new();
    let path = fixture.write(&format!("HBOARD_TOKEN={CANARY}"));
    for token in ["", CANARY] {
        assert_refused(
            &fixture
                .command(Some(&path))
                .env("HBOARD_TOKEN", token)
                .output()
                .unwrap(),
            "E-MCP-001",
        );
    }
}
