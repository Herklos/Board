#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! H2 (order numbering; prompt 3 "Limits and rate control"): [limits] config,
//! byte/char caps enforced by the engine, the HTTP 413/429 mapping, the
//! per-token rate limiter on the daemon clock, text sanitizing, and the shim
//! turning 413/429 into MCP tool errors.

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::config::LimitsConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{sanitize_text, Engine, EngineConfig};
use hboard_core::store::{Agent, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

struct F {
    engine: Engine,
    store: Arc<SqliteStore>,
}

fn fixture(limits: LimitsConfig) -> F {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        clock,
        EngineConfig {
            board,
            project: "default".into(),
            limits,
            ..EngineConfig::default()
        },
    );
    store
        .create_agent(&Agent {
            id: "b".into(),
            role: "builder".into(),
            machine: "m".into(),
            token_hash: hash_token("b-tok"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store.set_agent_domains("b", &["code".into()]).unwrap();
    store
        .create_agent(&Agent {
            id: "r".into(),
            role: "reviewer".into(),
            machine: "m".into(),
            token_hash: hash_token("r-tok"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store.set_agent_domains("r", &["code".into()]).unwrap();
    F { engine, store }
}

fn join(f: &F, token: &str, key: &str) -> String {
    f.engine
        .join(
            token,
            "t",
            "claude-sonnet",
            None,
            "implementation",
            "builder",
            key,
        )
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

fn file(f: &F, title: &str, criterion: &str, key: &str) -> serde_json::Value {
    f.engine
        .file_record(
            "task",
            "coding-task",
            title,
            criterion,
            &[],
            "default#src",
            key,
        )
        .unwrap()
}

#[test]
fn title_boundary_200_ok_201_too_large() {
    let f = fixture(LimitsConfig::default());
    file(&f, &"x".repeat(200), "[test] x", "t1");
    let e = f
        .engine
        .file_record(
            "task",
            "coding-task",
            &"x".repeat(201),
            "[test] x",
            &[],
            "default#src",
            "t2",
        )
        .unwrap_err();
    let hboard_core::engine::machine::EngineError::Tool(t) = e else {
        panic!("expected tool error")
    };
    assert_eq!(t.code, "too_large");
}

#[test]
fn criterion_boundary_8k_ok_over_too_large() {
    let f = fixture(LimitsConfig::default());
    let ok = "c".repeat(8192);
    file(&f, "t", &ok, "c1");
    let over = "c".repeat(8193);
    let e = f
        .engine
        .file_record("task", "coding-task", "t", &over, &[], "default#src", "c2")
        .unwrap_err();
    match e {
        hboard_core::engine::machine::EngineError::Tool(t) => assert_eq!(t.code, "too_large"),
        hboard_core::engine::machine::EngineError::Store(_) => panic!("expected tool error"),
    }
}

const EV_BASE: &str = r#"{"check":"cargo test","exit_code":0}"#;

/// Evidence JSON padded with trailing spaces to exactly `n` bytes.
fn ev_of_len(n: usize) -> String {
    let mut s = EV_BASE.to_string();
    while s.len() < n {
        s.push(' ');
    }
    s
}

#[test]
#[expect(
    clippy::many_single_char_names,
    reason = "the scenario uses one-letter record ids"
)]
fn evidence_boundary_16k_ok_over_too_large() {
    let f = fixture(LimitsConfig::default());
    let r = file(&f, "T", "[test] x", "f1");
    let rec = r.json_field("record_id").as_str().unwrap().to_string();
    let step = r.json_field("step_id").as_str().unwrap().to_string();
    let b = join(&f, "b-tok", "j1");
    f.engine.claim_next(&b, Some(&rec), "c1").unwrap();
    // At the limit: accepted past the size check (guards pass).
    f.engine
        .submit(&b, &step, "aaa", &ev_of_len(16384), "s1")
        .unwrap();
    // One byte over: too_large, no state change.
    let e = f
        .engine
        .submit(&b, &step, "aaa", &ev_of_len(16385), "s2")
        .unwrap_err();
    match e {
        hboard_core::engine::machine::EngineError::Tool(t) => assert_eq!(t.code, "too_large"),
        hboard_core::engine::machine::EngineError::Store(_) => panic!("expected tool error"),
    }
}

#[test]
fn list_items_capped_at_max() {
    let f = fixture(LimitsConfig {
        max_list_items: 3,
        ..LimitsConfig::default()
    });
    for i in 0..5 {
        file(&f, &format!("t{i}"), "[test] x", &format!("f{i}"));
    }
    let b = join(&f, "b-tok", "j1");
    let r = f.engine.list_items(&b, None, None, None, Some(10)).unwrap();
    assert_eq!(r.json_field("records").as_array().unwrap().len(), 3);
    let r = f.engine.list_items(&b, None, None, None, None).unwrap();
    assert_eq!(r.json_field("records").as_array().unwrap().len(), 3);
}

#[test]
fn sessions_capped_per_agent() {
    let f = fixture(LimitsConfig {
        max_sessions_per_agent: 2,
        ..LimitsConfig::default()
    });
    join(&f, "b-tok", "j1");
    join(&f, "b-tok", "j2");
    let e = f
        .engine
        .join(
            "b-tok",
            "t",
            "claude-sonnet",
            None,
            "implementation",
            "builder",
            "j3",
        )
        .unwrap_err();
    match e {
        hboard_core::engine::machine::EngineError::Tool(t) => {
            assert_eq!(t.code, "too_many_sessions");
        }
        hboard_core::engine::machine::EngineError::Store(_) => panic!("expected tool error"),
    }
}

#[test]
fn approvals_capped_per_project() {
    let f = fixture(LimitsConfig {
        max_pending_approvals: 1,
        ..LimitsConfig::default()
    });
    let r1 = file(&f, "T1", "[test] x", "f1");
    let r2 = file(&f, "T2", "[test] x", "f2");
    let b = join(&f, "b-tok", "j1");
    f.engine
        .claim_next(&b, Some(r1.json_field("record_id").as_str().unwrap()), "c1")
        .unwrap();
    f.engine
        .request_approval(&b, r1.json_field("step_id").as_str().unwrap(), "sum1", "a1")
        .unwrap();
    f.engine
        .claim_next(&b, Some(r2.json_field("record_id").as_str().unwrap()), "c2")
        .unwrap();
    let e = f
        .engine
        .request_approval(&b, r2.json_field("step_id").as_str().unwrap(), "sum2", "a2")
        .unwrap_err();
    match e {
        hboard_core::engine::machine::EngineError::Tool(t) => {
            assert_eq!(t.code, "too_many_approvals");
        }
        hboard_core::engine::machine::EngineError::Store(_) => panic!("expected tool error"),
    }
}

#[test]
fn sanitize_strips_control_chars_and_ansi() {
    assert_eq!(sanitize_text("a\x1b[31mb\x00c\td\ne\x7f"), "abc\td\ne");
    assert_eq!(sanitize_text("\x1b]0;title\x07ok"), "ok");
    // Round-trip: filing stores the sanitized text verbatim.
    let f = fixture(LimitsConfig::default());
    let r = f
        .engine
        .file_record(
            "task",
            "coding-task",
            "ti\x1b[1mtle\x00",
            "[test] x",
            &[],
            "default#src",
            "f1",
        )
        .unwrap();
    let rec = f
        .store
        .get_record(r.json_field("record_id").as_str().unwrap())
        .unwrap();
    assert!(rec.fields_json.contains("title\":\"title"));
    assert!(!rec.fields_json.contains('\x1b'));
    assert!(!rec.fields_json.contains('\x00'));
}

// ---- HTTP layer ----

async fn http_state(limits: LimitsConfig) -> (String, Arc<FakeClock>) {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    // B8: every call authenticates the token, so register one for "t".
    store
        .create_agent(&hboard_core::store::Agent {
            id: "a-t".into(),
            role: "builder".into(),
            machine: "m".into(),
            token_hash: hash_token("t"),
            last_seen_at: None,
            project: "default".into(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store.set_agent_domains("a-t", &["code".into()]).unwrap();
    let engine = Arc::new(Engine::new(
        store,
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            limits,
            ..EngineConfig::default()
        },
    ));
    let state = Arc::new(ApiState::single(
        engine,
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        "sec".into(),
    ));
    let app = router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    (format!("http://{addr}"), clock)
}

#[tokio::test]
async fn http_body_over_limit_is_413() {
    let (base, _clock) = http_state(LimitsConfig {
        max_body_bytes: 64,
        ..LimitsConfig::default()
    })
    .await;
    let client = reqwest::Client::new();
    let big = "x".repeat(200);
    let resp = client
        .post(format!("{base}/v1/call/join"))
        .header("Authorization", "Bearer t")
        .json(&serde_json::json!({"pad": big}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 413);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "too_large");
}

#[tokio::test]
async fn http_engine_too_large_maps_to_413() {
    let (base, _clock) = http_state(LimitsConfig {
        max_criterion_bytes: 16,
        ..LimitsConfig::default()
    })
    .await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/v1/call/record_learning"))
        .header("Authorization", "Bearer t")
        .json(&serde_json::json!({"text": "this is way over sixteen bytes"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 413);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "too_large");
}

#[tokio::test]
async fn http_rate_limit_429_with_retry_after_then_ok() {
    async fn call(client: &reqwest::Client, base: &str, key: &str) -> reqwest::Response {
        client
            .post(format!("{base}/v1/call/heartbeat"))
            .header("Authorization", "Bearer tok")
            .header("Idempotency-Key", key)
            .json(&serde_json::json!({}))
            .send()
            .await
            .unwrap()
    }
    let (base, clock) = http_state(LimitsConfig {
        rate_limit_rps: 1.0,
        rate_limit_burst: 2.0,
        ..LimitsConfig::default()
    })
    .await;
    let client = reqwest::Client::new();
    // Burst of 2 allowed (the calls themselves fail with engine errors, that is fine).
    assert_ne!(call(&client, &base, "k1").await.status(), 429);
    assert_ne!(call(&client, &base, "k2").await.status(), 429);
    // Third within the same second: 429 with retry_after_ms.
    let resp = call(&client, &base, "k3").await;
    assert_eq!(resp.status(), 429);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "rate_limited");
    assert!(
        v.json_field("error")
            .json_field("retry_after_ms")
            .as_u64()
            .unwrap()
            > 0
    );
    // After the clock advances one second, a token is refilled.
    clock.advance(1);
    assert_ne!(call(&client, &base, "k4").await.status(), 429);
}

// ---- shim: 413/429 become tool errors, never protocol errors ----

async fn canned_server(status: u16, body: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = [0u8; 16384];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    status,
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}")
}

fn shim_exchange(url: &str, lines: &[serde_json::Value]) -> Vec<serde_json::Value> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["mcp"])
        .env("HBOARD_URL", url)
        .env("HBOARD_TOKEN", "tok")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for l in lines {
            let _ = writeln!(stdin, "{l}");
        }
    }
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shim_turns_413_and_429_into_tool_errors() {
    let body_429 = r#"{"ok":false,"error":{"code":"rate_limited","rule":"Over 50 requests/second.","next":"Slow down.","retry_after_ms":20}}"#;
    let url = canned_server(429, body_429).await;
    let out = shim_exchange(
        &url,
        &[
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"heartbeat","arguments":{}}}),
        ],
    );
    assert_eq!(out.len(), 1);
    assert!(
        out.first().expect("in range").get("error").is_none(),
        "must not be a protocol error: {}",
        out.first().expect("in range")
    );
    assert_eq!(
        out.first()
            .expect("in range")
            .json_field("result")
            .json_field("isError"),
        true
    );
    assert!(out
        .first()
        .expect("in range")
        .json_field("result")
        .json_field("content")
        .get(0)
        .expect("in range")
        .json_field("text")
        .as_str()
        .unwrap()
        .contains("rate_limited"));

    let body_413 =
        r#"{"ok":false,"error":{"code":"too_large","rule":"over the limit","next":"shrink"}}"#;
    let url = canned_server(413, body_413).await;
    let out = shim_exchange(
        &url,
        &[
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"submit","arguments":{}}}),
        ],
    );
    assert_eq!(out.len(), 1);
    assert!(out.first().expect("in range").get("error").is_none());
    assert_eq!(
        out.first()
            .expect("in range")
            .json_field("result")
            .json_field("isError"),
        true
    );
    assert!(out
        .first()
        .expect("in range")
        .json_field("result")
        .json_field("content")
        .get(0)
        .expect("in range")
        .json_field("text")
        .as_str()
        .unwrap()
        .contains("too_large"));
}
