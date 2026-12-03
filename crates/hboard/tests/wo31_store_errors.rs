#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! WO-31: a failed stuck-session read is visible in GET /v1/needs-you.
//! The section is JSON null, never an empty list. The other sections keep
//! their values, and a successful read keeps the `[]` bytes.

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::engine::clock::{format_epoch, Clock, FakeClock};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Hold, Store};
use hboard_sqlite::SqliteStore;
use std::sync::Arc;

const NOW: i64 = 1_700_000_000;

/// Serve one in-memory project with a record hold and return the raw inbox.
async fn inbox_bytes() -> String {
    let store: Arc<dyn Store> = Arc::new(SqliteStore::in_memory().unwrap());
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(NOW));
    store
        .set_hold(&Hold {
            target: "default#held".into(),
            reason: "record hold".into(),
            who: "test".into(),
            since: format_epoch(NOW),
        })
        .unwrap();
    let engine = Arc::new(Engine::new(
        Arc::clone(&store),
        Arc::clone(&clock),
        EngineConfig::default(),
    ));
    let ui_secret = "test-ui-secret".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(engine, clock, ui_secret.clone());
    state.own_addr = addr.to_string();
    let app = router(Arc::new(state));
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let response = reqwest::Client::new()
        .get(format!("http://{addr}/v1/needs-you"))
        .header("Cookie", format!("hboard_ui={ui_secret}"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        200,
        "the inbox degrades, it does not fail"
    );
    response.text().await.unwrap()
}

fn holds(body: &str) -> Vec<serde_json::Value> {
    let value: serde_json::Value = serde_json::from_str(body).unwrap();
    value.json_field("holds").as_array().unwrap().clone()
}

#[tokio::test]
async fn stuck_session_read_without_failure_keeps_empty_list_bytes() {
    let body = inbox_bytes().await;
    assert!(body.ends_with(r#","stuck_sessions":[]}"#), "{body}");
    assert_eq!(holds(&body).len(), 1, "{body}");
}

#[cfg(feature = "failpoints")]
#[test]
fn stuck_session_read_error_is_null_not_an_empty_list() {
    use std::process::Command;

    const CHILD: &str = "HBOARD_WO31_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let body = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(inbox_bytes());
        assert!(body.ends_with(r#","stuck_sessions":null}"#), "{body}");
        assert!(!body.contains(r#""stuck_sessions":[]"#), "{body}");
        assert_eq!(holds(&body).len(), 1, "other sections survive: {body}");
        return;
    }
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "stuck_session_read_error_is_null_not_an_empty_list",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("HBOARD_FAILPOINT", "stuck_sessions_read")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "child failed: {stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("1 passed"),
        "the child ran the test: {stdout}"
    );
}
