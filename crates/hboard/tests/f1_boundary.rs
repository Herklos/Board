#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! F1.1: person-only approval boundary tests at HTTP and shim level.

use hboard::api::server::{router, summary_hash, ApiState};
use hboard::JsonField;
use hboard_core::engine::clock::{Clock, FakeClock};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Record, Step, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

struct Daemon {
    base: String,
    engine: Arc<Engine>,
    store: Arc<SqliteStore>,
    #[expect(dead_code, reason = "the harness keeps the fake clock with the daemon")]
    clock: Arc<FakeClock>,
    ui_secret: String,
}

async fn start_daemon() -> Daemon {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let engine = Arc::new(Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig::default(),
    ));
    for (id, role, token) in [
        ("b-lap", "builder", "b-tok"),
        ("r-lap", "reviewer", "r-tok"),
        ("p-lap", "planner", "p-tok"),
    ] {
        store
            .create_agent(&Agent {
                id: id.into(),
                role: role.into(),
                machine: "laptop".into(),
                token_hash: hash_token(token),
                last_seen_at: None,
                project: String::new(),
                created_at: None,
                revoked_at: None,
                memberships: None,
            })
            .unwrap();
    }
    let rec = Record {
        id: "default#spec1".into(),
        project: "default".into(),
        kind: "spec_row".into(),
        status: "draft".into(),
        fields_json: serde_json::json!({ "title": "Spec", "criterion": "[test] ok", "cited": [] })
            .to_string(),
        links_json: "[]".into(),
        team: Some("product".into()),
        workflow: Some("spec-change".into()),
        run_id: Some("run-s".into()),
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "2026-11-30T00:00:00Z".into(),
        updated_at: "2026-11-30T00:00:00Z".into(),
        domains: Vec::new(),
    };
    store.create_record(&rec).unwrap();
    store
        .create_step(&Step {
            id: "step-draft".into(),
            run_id: "run-s".into(),
            record_id: "default#spec1".into(),
            flow_index: 0,
            name: String::new(),
            role: "planner".into(),
            team: "product".into(),
            state: "queued".into(),
            attempt: 0,
            max_attempts: 3,
            lease_owner: None,
            lease_expires_at: None,
            last_activity_at: None,
            next_run_at: None,
            commit_sha: None,
            payload_json: None,
        })
        .unwrap();
    let ui_secret = "test-ui-secret".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(
        std::sync::Arc::<hboard_core::engine::Engine>::clone(&engine),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        ui_secret.clone(),
    );
    state.own_addr = addr.to_string(); // H8: Origin/Host check target
    let app = router(Arc::new(state));
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    Daemon {
        base: format!("http://{addr}"),
        engine,
        store,
        clock,
        ui_secret,
    }
}

async fn call_tool(
    d: &Daemon,
    tool: &str,
    token: &str,
    body: serde_json::Value,
) -> serde_json::Value {
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{}/v1/call/{}", d.base, tool))
        .bearer_auth(token)
        .header("Idempotency-Key", format!("t-{}", rand::random::<u64>()))
        .json(&body)
        .send()
        .await
        .unwrap();
    resp.json().await.unwrap()
}

async fn join(d: &Daemon, token: &str, role: &str, model: &str, team: &str) -> String {
    let r = call_tool(
        d,
        "join",
        token,
        serde_json::json!({
            "harness": "test", "model": model, "team": team, "role": role
        }),
    )
    .await;
    r.json_field("result")
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn role_token_cannot_approve() {
    let d = start_daemon().await;
    // Create an approval via the engine directly.
    let sid = join(&d, "b-tok", "builder", "claude-sonnet", "implementation").await;
    d.store
        .create_step(&Step {
            id: "step-b".into(),
            run_id: "run-b".into(),
            record_id: "default#spec1".into(),
            flow_index: 0,
            name: String::new(),
            role: "builder".into(),
            team: "implementation".into(),
            state: "queued".into(),
            attempt: 0,
            max_attempts: 3,
            lease_owner: None,
            lease_expires_at: None,
            last_activity_at: None,
            next_run_at: None,
            commit_sha: None,
            payload_json: None,
        })
        .unwrap();
    d.engine
        .claim_next(&sid, Some("default#spec1"), "c1")
        .unwrap();
    // Force step-b claim by builder.
    let appr = d
        .engine
        .request_approval(&sid, "step-b", "summary text", "a1")
        .unwrap();
    let appr_id = appr.json_field("approval_id").as_str().unwrap().to_string();
    // Role token to the decide endpoint is refused.
    let client = reqwest::Client::new();
    let resp = client.post(format!("{}/v1/approvals/{}/decide", d.base, appr_id))
        .bearer_auth("b-tok")
        .json(&serde_json::json!({ "decision": "approve", "summary_hash": summary_hash("summary text") }))
        .send().await.unwrap();
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "wrong_credential");
    // Step did not move.
    let step = d.store.get_step("step-b").unwrap();
    assert_eq!(step.state, "awaiting_approval");
}

#[tokio::test]
async fn ui_secret_cannot_call_tools() {
    let d = start_daemon().await;
    let client = reqwest::Client::new();
    let resp = client.post(format!("{}/v1/call/join", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .json(&serde_json::json!({ "harness": "t", "model": "claude", "team": "t", "role": "builder" }))
        .send().await.unwrap();
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "wrong_credential");
}

#[tokio::test]
async fn spec_change_needs_ui_button() {
    let d = start_daemon().await;
    // Planner joins and claims; no sequence of tool calls can approve.
    let _r = call_tool(
        &d,
        "join",
        "r-tok",
        serde_json::json!({
            "harness": "test", "model": "gpt-5", "team": "product", "role": "reviewer"
        }),
    )
    .await;
    // Reviewer cannot claim a planner step; use engine directly for planner session:
    let sid = d
        .engine
        .join(
            "p-tok",
            "test",
            "claude-sonnet",
            None,
            "product",
            "planner",
            "jp",
        )
        .unwrap();
    let sid = sid.json_field("session_id").as_str().unwrap().to_string();
    d.engine.claim_next(&sid, None, "c1").unwrap();
    let appr = d
        .engine
        .request_approval(&sid, "step-draft", "approve this spec", "a1")
        .unwrap();
    let appr_id = appr.json_field("approval_id").as_str().unwrap().to_string();
    // Any tool call cannot approve: try verify accept on it — refused (wrong state).
    let v = d
        .engine
        .verify(&sid, "step-draft", "accept", None, None, None, "v1");
    v.unwrap_err();
    // Only the UI decision moves it.
    let client = reqwest::Client::new();
    let resp = client.post(format!("{}/v1/approvals/{}/decide", d.base, appr_id))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .json(&serde_json::json!({ "decision": "approve", "summary_hash": summary_hash("approve this spec") }))
        .send().await.unwrap();
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("ok"), true);
    let step = d.store.get_step("step-draft").unwrap();
    assert_eq!(step.state, "queued");
}

#[tokio::test]
async fn no_person_only_tool_names() {
    use std::io::{BufRead, Write};
    // Spawn the built shim, initialize, list tools.
    let bin = env!("CARGO_BIN_EXE_hboard");
    let mut child = std::process::Command::new(bin)
        .args(["mcp"])
        .env("HBOARD_TOKEN", "dummy")
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let send = |stdin: &mut std::process::ChildStdin, line: String| {
        let _ = writeln!(stdin, "{line}");
        let _ = stdin.flush();
    };
    send(
        &mut stdin,
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}).to_string(),
    );
    let mut line = String::new();
    let mut reader = std::io::BufReader::new(&mut stdout);
    let _ = reader.read_line(&mut line);
    send(
        &mut stdin,
        serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}).to_string(),
    );
    line.clear();
    let _ = reader.read_line(&mut line);
    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
    let re = regex_lite_person_only();
    for t in v
        .json_field("result")
        .json_field("tools")
        .as_array()
        .unwrap()
    {
        let name = t.json_field("name").as_str().unwrap();
        if name != "request_approval" {
            assert!(!re(name), "person-only tool name: {name}");
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn regex_lite_person_only() -> impl Fn(&str) -> bool {
    |name: &str| {
        let n = name.to_lowercase();
        [
            "approv",
            "declin",
            "answer",
            "sign_off",
            "signoff",
            "decide",
            "decision",
            "check_accept",
            "checkaccept",
        ]
        .iter()
        .any(|p| n.contains(p))
    }
}

#[tokio::test]
async fn ui_refuses_outside_tailnet() {
    // Unit-level: the peer check refuses public addresses.
    assert!(!hboard::api::server::is_loopback_or_tailnet("8.8.8.8"));
    assert!(hboard::api::server::is_loopback_or_tailnet("100.64.0.5"));
}

#[tokio::test]
async fn shim_refuses_person_only_call() {
    use std::io::Write;
    let d = start_daemon().await;
    let bin = env!("CARGO_BIN_EXE_hboard");
    let mut child = std::process::Command::new(bin)
        .args(["mcp"])
        .env("HBOARD_TOKEN", "b-tok")
        .env("HBOARD_URL", &d.base)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        let _ = writeln!(
            stdin,
            "{}",
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})
        );
        let _ = writeln!(
            stdin,
            "{}",
            serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"approve","arguments":{}}})
        );
        // stdin dropped here -> shim sees EOF after answering
    }
    let out = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        tokio::task::spawn_blocking(move || match child.wait_with_output() {
            Ok(output) => String::from_utf8_lossy(&output.stdout).to_string(),
            Err(_) => String::new(),
        }),
    )
    .await
    .unwrap_or_else(|_| Ok(String::new()))
    .unwrap_or_else(|_| String::new());
    // Find the tools/call response (id 2).
    let resp = out
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|v| v.json_field("id") == 2)
        .unwrap();
    assert_eq!(resp.json_field("result").json_field("isError"), true);
}

#[test]
fn clock_still_works() {
    let c = FakeClock::new(1_700_000_000);
    let _ = c.now_string();
    c.advance(60);
    let _ = c.now_epoch();
}
