#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! C11: filing items. POST /v1/records is UI-cookie-only (a role token is
//! refused, a missing cookie is refused, a foreign Origin is refused), accepts
//! JSON (the `hboard file` CLI) and urlencoded forms (the New item form, which
//! gets a 303 back to the board). The board page carries the form and escapes
//! agent/person-written titles. All through the router in-process.

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

struct D {
    base: String,
    store: Arc<SqliteStore>,
    ui_secret: String,
}

async fn start() -> D {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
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
            token_hash: hash_token("b-tok"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
        })
        .unwrap();
    let ui_secret = "test-ui-secret".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(
        engine,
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
    D {
        base: format!("http://{addr}"),
        store,
        ui_secret,
    }
}

fn cookie(d: &D) -> String {
    format!("hboard_ui={}", d.ui_secret)
}

#[tokio::test]
async fn post_records_needs_ui_cookie_and_refuses_bearer() {
    let d = start().await;
    let client = reqwest::Client::new();
    let body = serde_json::json!({
        "kind": "task", "title": "Filed via JSON", "criterion": "[test] x",
        "workflow": "coding-task"
    });
    // No cookie: refused.
    let resp = client
        .post(format!("{}/v1/records", d.base))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "no_ui_cookie");
    // Role token: refused as the wrong credential.
    let resp = client
        .post(format!("{}/v1/records", d.base))
        .header("Authorization", "Bearer b-tok")
        .json(&body)
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("ok"), false);
    assert_eq!(v.json_field("error").json_field("code"), "wrong_credential");
    // UI cookie: accepted, record created, run queued.
    let resp = client
        .post(format!("{}/v1/records", d.base))
        .header("Cookie", cookie(&d))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("ok"), true);
    let rec_id = v
        .json_field("result")
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();
    assert!(rec_id.starts_with("default#"));
    let rec = d.store.get_record(&rec_id).unwrap();
    assert_eq!(rec.kind, "task");
    assert_eq!(rec.status, "open");
    let queued = d
        .store
        .list_queued_steps("default", "builder", "implementation")
        .unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued.first().expect("in range").record_id, rec_id);
}

#[tokio::test]
async fn new_item_form_posts_urlencoded_redirects_and_escapes() {
    let d = start().await;
    let client = reqwest::Client::new();
    // The board page carries the New item form posting to /v1/records.
    let resp = client
        .get(format!("{}/legacy", d.base))
        .header("Cookie", cookie(&d))
        .send()
        .await
        .unwrap();
    let html = resp.text().await.unwrap();
    assert!(html.contains("<h2>New item</h2>"), "form missing:\n{html}");
    assert!(html.contains("action='/v1/records?project=default'"));
    // Form post (urlencoded) with the cookie: 303 back to the board.
    // (No-redirect client: the default client would follow the 303 to / .)
    let no_redirect = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let resp = no_redirect
        .post(format!("{}/v1/records", d.base))
        .header("Cookie", cookie(&d))
        .form(&[
            ("kind", "task"),
            ("title", "<script>alert(1)</script>"),
            ("criterion", "[test] x"),
            ("workflow", "coding-task"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 303, "body: {}", resp.text().await.unwrap());
    assert_eq!(
        resp.headers().get("location").unwrap().to_str().unwrap(),
        "/legacy?project=default"
    );
    // The record exists and the hostile title is escaped on the board page.
    let records = d
        .store
        .list_records(&hboard_core::store::RecordFilter::default())
        .unwrap();
    let rec = records
        .iter()
        .find(|r| r.fields_json.contains("alert(1)"))
        .expect("filed record not found");
    let resp = client
        .get(format!("{}/legacy", d.base))
        .header("Cookie", cookie(&d))
        .send()
        .await
        .unwrap();
    let html = resp.text().await.unwrap();
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!html.contains("<script>alert(1)</script>"));
    assert_eq!(rec.workflow.as_deref(), Some("coding-task"));
}

#[tokio::test]
async fn post_records_refuses_foreign_origin() {
    let d = start().await;
    let client = reqwest::Client::new();
    let body = serde_json::json!({
        "kind": "task", "title": "x", "criterion": "[test] x", "workflow": "coding-task"
    });
    let host = d.base.trim_start_matches("http://").to_string();
    let resp = client
        .post(format!("{}/v1/records", d.base))
        .header("Cookie", cookie(&d))
        .header("Origin", "http://evil.example")
        .header("Host", &host)
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 403);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "foreign_origin");
    // Same request with a matching Origin is accepted.
    let resp = client
        .post(format!("{}/v1/records", d.base))
        .header("Cookie", cookie(&d))
        .header("Origin", d.base.clone())
        .header("Host", &host)
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("ok"), true);
}
