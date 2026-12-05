#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! H5 (order numbering; prompt 3 "Logging that cannot leak"): the in-tree
//! JSON-lines logger never records tokens, the UI secret, or request bodies.
//! One info line per tool call. Log file is created with mode 0600.

use hboard::api::server::{router, ApiState};
use hboard::log::{set_sink_for_test, Level};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::Arc;

const CANARY_TOKEN: &str = "CANARY-TOKEN-9f8e7d6c";
const CANARY_SECRET: &str = "CANARY-SECRET-1a2b3c4d";
const CANARY_EVIDENCE: &str = "CANARY-EVIDENCE-5e5e5e";
const CANARY_SUMMARY: &str = "CANARY-SUMMARY-6f5e4d3c";
const CANARY_ENROLLED: &str = "hb-canary-ENROLLED-0011223344556677";

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the secret canary is one scripted sequence"
)]
fn logs_never_contain_secrets() {
    let dir = std::env::temp_dir().join(format!("hboard-h5-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log_path = dir.join("hboard.log");
    set_sink_for_test(log_path.to_str().unwrap(), Level::Debug);

    let store = Arc::new(SqliteStore::open(dir.join("default.db").to_str().unwrap()).unwrap());
    let other = SqliteStore::open(dir.join("other.db").to_str().unwrap()).unwrap();
    let identity = hboard::tokens::create_scoped_identity(
        &[("default", &*store), ("other", &other)],
        "shared-canary",
        &[
            ("default".into(), "builder".into()),
            ("other".into(), "reviewer".into()),
        ]
        .into(),
        "2023-11-14T22:13:20Z",
        &[
            ("default".into(), vec!["code".into()]),
            ("other".into(), vec!["code".into()]),
        ]
        .into_iter()
        .collect(),
    )
    .unwrap();
    let identity_hash = hash_token(&identity);
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(
        &std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("examples/hboard"),
    )
    .unwrap();
    let engine = Arc::new(Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    ));
    store
        .create_agent(&Agent {
            id: "b".into(),
            role: "builder".into(),
            machine: "m".into(),
            token_hash: hash_token(CANARY_TOKEN),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store.set_agent_domains("b", &["code".into()]).unwrap();
    let mut state = ApiState::single(engine, clock, CANARY_SECRET.to_string());

    // Drive the API over HTTP in a tiny blocking runtime.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut enrolled = String::new();
    let mut pair_code = String::new();
    let mut device_token = String::new();
    rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        state.own_addr = addr.to_string(); // H8: Origin/Host check target
        let app = router(Arc::new(state));
        tokio::spawn(async move { axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        ).await.unwrap(); });
        let base = format!("http://{addr}");
        let client = reqwest::Client::new();
        // join with the canary token
        let v: serde_json::Value = client
            .post(format!("{base}/v1/call/join"))
            .header("Authorization", format!("Bearer {CANARY_TOKEN}"))
            .header("Idempotency-Key", "lj1")
            .json(&serde_json::json!({"harness":"t","model":"claude-sonnet","team":"implementation","role":"builder"}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(v.json_field("ok"), true);
        let sid = v.json_field("result").json_field("session_id").as_str().unwrap().to_string();
        // login with the canary secret
        let _: serde_json::Value = client
            .post(format!("{base}/login"))
            .json(&serde_json::json!({"secret": CANARY_SECRET}))
            .send().await.unwrap().json().await.unwrap();
        // file + claim + submit with canary evidence; then request approval with canary summary
        let r: serde_json::Value = client
            .post(format!("{base}/v1/records"))
            .header("Cookie", format!("hboard_ui={CANARY_SECRET}"))
            .json(&serde_json::json!({"kind":"task","title":"t","criterion":"[test] x","workflow":"coding-task"}))
            .send().await.unwrap().json().await.unwrap();
        let rec = r.json_field("result").json_field("record_id").as_str().unwrap().to_string();
        let step = r.json_field("result").json_field("step_id").as_str().unwrap().to_string();
        let _: serde_json::Value = client
            .post(format!("{base}/v1/call/claim_next"))
            .header("Authorization", format!("Bearer {CANARY_TOKEN}"))
            .header("Idempotency-Key", "lc1")
            .json(&serde_json::json!({"session_id": sid, "record_id": rec}))
            .send().await.unwrap().json().await.unwrap();
        let _: serde_json::Value = client
            .post(format!("{base}/v1/call/submit"))
            .header("Authorization", format!("Bearer {CANARY_TOKEN}"))
            .header("Idempotency-Key", "ls1")
            .json(&serde_json::json!({"session_id": sid, "step_id": step, "commit": "abc", "evidence": format!("{{\"check\":\"cargo test\",\"exit_code\":0,\"note\":\"{}\"}}", CANARY_EVIDENCE)}))
            .send().await.unwrap().json().await.unwrap();
        let _: serde_json::Value = client
            .post(format!("{base}/v1/call/request_approval"))
            .header("Authorization", format!("Bearer {CANARY_TOKEN}"))
            .header("Idempotency-Key", "la1")
            .json(&serde_json::json!({"session_id": sid, "step_id": step, "summary": CANARY_SUMMARY}))
            .send().await.unwrap().json().await.unwrap();
        // S3: an enrolled token goes through the owner route; the route's
        // response carries it once, and a role token on the owner route is
        // refused. Neither the enrolled token nor the canary token may land
        // in the log.
        let v: serde_json::Value = client
            .post(format!("{base}/v1/owner/tokens"))
            .header("Cookie", format!("hboard_ui={CANARY_SECRET}"))
            .json(&serde_json::json!({"role": "reviewer", "machine": "canary"}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(v.json_field("ok"), true, "owner create: {v}");
        enrolled = v.json_field("result").json_field("token").as_str().unwrap().to_string();
        let r = client
            .get(format!("{base}/v1/owner/tokens"))
            .header("Cookie", format!("hboard_ui={CANARY_SECRET}"))
            .header("Authorization", format!("Bearer {CANARY_ENROLLED}"))
            .send().await.unwrap();
        assert_eq!(r.status(), 403);
        let r = client
            .get(format!("{base}/v1/owner/tokens"))
            .header("Cookie", format!("hboard_ui={CANARY_SECRET}"))
            .send().await.unwrap();
        assert_eq!(r.status(), 200);
        let body = r.text().await.unwrap();
        assert!(!body.contains(&enrolled), "list must not contain the token");
        assert!(!body.contains(&identity) && !body.contains(&identity_hash));
        let shared: serde_json::Value = client.post(format!("{base}/v1/call/join"))
            .bearer_auth(&identity)
            .json(&serde_json::json!({"harness":"test","model":"claude-sonnet","team":"implementation","role":"builder"}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(shared.json_field("ok"), true, "{shared}");
        // S5: a pairing code and the device token it mints are credentials.
        // Neither the code, nor the token, nor a "?code=" query string may
        // land in the log. The link redirects before the confirmation page.
        let v: serde_json::Value = client
            .post(format!("{base}/v1/owner/pair-codes"))
            .header("Cookie", format!("hboard_ui={CANARY_SECRET}"))
            .json(&serde_json::json!({"label": "canary-phone"}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(v.json_field("ok"), true);
        pair_code = v.json_field("code").as_str().unwrap().to_string();
        let quiet = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let r = quiet
            .get(format!("{base}/pair?code={pair_code}"))
            .send().await.unwrap();
        assert_eq!(r.status(), 303);
        let loc = r.headers().get("location").unwrap().to_str().unwrap();
        assert!(!loc.contains(&pair_code) && !loc.contains("code="));
        let v: serde_json::Value = client
            .post(format!("{base}/pair"))
            .json(&serde_json::json!({"code": pair_code}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(v.json_field("ok"), true);
        device_token = v.json_field("token").as_str().unwrap().to_string();
        let r = client
            .get(format!("{base}/v1/owner/devices"))
            .header("Cookie", format!("hboard_ui={device_token}"))
            .send().await.unwrap();
        assert_eq!(r.status(), 200, "device token must work as cookie");
    });

    let log = std::fs::read_to_string(&log_path).unwrap();
    assert!(!log.is_empty(), "log file is empty");
    for line in log.lines() {
        let v: serde_json::Value =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("not JSON: {line:?} ({e})"));
        assert!(
            v.json_field("ts").is_string()
                && v.json_field("level").is_string()
                && v.json_field("msg").is_string()
        );
    }
    // One info line per tool call, with the tool name.
    assert!(log.contains("\"tool_call\""));
    assert!(log.contains("\"tool\":\"submit\""));
    // No canary anywhere — including the S3 enrolled token.
    for canary in [
        CANARY_TOKEN,
        CANARY_SECRET,
        CANARY_EVIDENCE,
        CANARY_SUMMARY,
        CANARY_ENROLLED,
    ] {
        assert!(!log.contains(canary), "log contains {canary}: {log}");
    }
    assert_ne!(enrolled, "");
    assert!(
        !log.contains(&enrolled),
        "log contains the enrolled token: {log}"
    );
    // S5: the pair code, the device token and the query string never appear.
    assert!(!pair_code.is_empty() && !device_token.is_empty());
    assert!(
        !log.contains(&pair_code),
        "log contains the pair code: {log}"
    );
    assert!(
        !log.contains(&device_token),
        "log contains the device token: {log}"
    );
    assert!(!log.contains("code="), "log contains a query string: {log}");
    // File mode is 0600.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&log_path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "log file mode is {:o}", mode & 0o777);
    }
    assert!(!log.contains(&identity) && !log.contains(&identity_hash));
    for entry in std::fs::read_dir(&dir).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        assert!(!bytes
            .windows(identity.len())
            .any(|window| window == identity.as_bytes()));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
