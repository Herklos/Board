#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! F1.3: UI login page tests.

use hboard::api::server::{router, ApiState};
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_sqlite::SqliteStore;
use std::sync::Arc;

async fn start() -> (String, String) {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let engine = Arc::new(Engine::new(
        store,
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig::default(),
    ));
    let ui_secret = "s3cret".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(engine, clock, ui_secret.clone());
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
    (format!("http://{addr}"), ui_secret)
}

#[tokio::test]
async fn wrong_secret_gives_401_and_no_cookie() {
    let (base, _) = start().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/login"))
        .json(&serde_json::json!({"secret": "wrong"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);
    assert!(resp.headers().get("set-cookie").is_none());
}

#[tokio::test]
async fn right_secret_sets_cookie_with_attributes() {
    let (base, secret) = start().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/login"))
        .json(&serde_json::json!({"secret": secret}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let cookie = resp
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("SameSite=Strict"));
    assert!(cookie.contains("hboard_ui="));
}

#[tokio::test]
async fn foreign_origin_refused() {
    let (base, secret) = start().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/login"))
        .header("Origin", "https://evil.example.com")
        .header("Host", "127.0.0.1:1234")
        .json(&serde_json::json!({"secret": secret}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 403);
}

#[tokio::test]
async fn login_page_has_csp() {
    let (base, _) = start().await;
    let client = reqwest::Client::new();
    let resp = client.get(format!("{base}/login")).send().await.unwrap();
    let csp = resp
        .headers()
        .get("content-security-policy")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(csp.contains("default-src 'none'"));
    assert!(csp.contains("img-src 'self'"));
    assert!(!csp.contains("script-src"));
    let body = resp.text().await.unwrap();
    assert!(body.contains("/login"));
}

#[tokio::test]
async fn logout_clears_cookie() {
    let (base, secret) = start().await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}/logout"))
        // S4 amendment: /logout is gated; the test sends the cookie (input only).
        .header("Cookie", format!("hboard_ui={secret}"))
        .header("Origin", &base)
        .send()
        .await
        .unwrap();
    let cookie = resp.headers().get("set-cookie").unwrap().to_str().unwrap();
    assert!(cookie.contains("Max-Age=0"));
}
