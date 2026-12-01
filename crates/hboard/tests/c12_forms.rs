#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! C12: browser forms work. Every UI POST accepts a urlencoded form body (the
//! shared `UiBody` extractor), not only JSON — the 415 bug is fixed — and a form
//! post gets a 303 redirect back to the board. Six named tests.

use hboard::api::server::{router, summary_hash, ApiState};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Approval, Hold, Record, Step, Store};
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

fn record(id: &str) -> Record {
    Record {
        id: id.into(),
        project: "default".into(),
        kind: "task".into(),
        status: "held".into(),
        fields_json: serde_json::json!({"title": "T", "criterion": "[test] x", "cited": []})
            .to_string(),
        links_json: "[]".into(),
        team: Some("implementation".into()),
        workflow: Some("coding-task".into()),
        run_id: None,
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "2026-11-30T00:00:00Z".into(),
        updated_at: "2026-11-30T00:00:00Z".into(),
    }
}

fn step(id: &str, record_id: &str, state: &str) -> Step {
    Step {
        id: id.into(),
        run_id: "run-1".into(),
        record_id: record_id.into(),
        flow_index: 0,
        name: "builder.implement".into(),
        role: "builder".into(),
        team: "implementation".into(),
        state: state.into(),
        attempt: 0,
        max_attempts: 3,
        lease_owner: None,
        lease_expires_at: None,
        last_activity_at: None,
        next_run_at: None,
        commit_sha: None,
        payload_json: None,
    }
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
    store.create_record(&record("default#1")).unwrap();
    store
        .set_hold(&Hold {
            target: "default#1".into(),
            reason: "loop_exhausted:reviewer.verify".into(),
            who: "test".into(),
            since: "2026-11-30T00:00:00Z".into(),
        })
        .unwrap();
    store
        .create_step(&step("step-gate", "default#1", "awaiting_approval"))
        .unwrap();
    let summary = "{\"gate\":\"human.approve\"}";
    store
        .create_approval(&Approval {
            id: "appr-1".into(),
            step_id: "step-gate".into(),
            summary: summary.into(),
            summary_hash: summary_hash(summary),
            state: "pending".into(),
            decided_by: None,
            decided_at: None,
            note: None,
            created_at: None,
        })
        .unwrap();
    let ui_secret = "test-ui-secret".to_string();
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
    D {
        base: format!("http://{addr}"),
        store,
        ui_secret,
    }
}

fn cookie(d: &D) -> String {
    format!("hboard_ui={}", d.ui_secret)
}

/// A client that does not follow redirects, so 303s are visible.
fn no_redirect() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

#[tokio::test]
async fn login_form_urlencoded_sets_cookie_not_415() {
    let d = start().await;
    let client = no_redirect();
    let resp = client
        .post(format!("{}/login", d.base))
        .form(&[("secret", d.ui_secret.as_str())])
        .send()
        .await
        .unwrap();
    assert_ne!(resp.status(), 415, "the old bug: form post got 415");
    assert_eq!(resp.status(), 303);
    // W3-2: form posts redirect to /app/ (the app bundle), not the legacy board.
    assert_eq!(resp.headers().get("location").unwrap(), "/app/");
    let sc = resp
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(sc.contains("hboard_ui="));
    assert!(sc.contains("HttpOnly") && sc.contains("SameSite=Strict"));
}

#[tokio::test]
async fn login_wrong_password_form_is_401_not_415_or_500() {
    let d = start().await;
    let client = no_redirect();
    let resp = client
        .post(format!("{}/login", d.base))
        .form(&[("secret", "wrong")])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);
    assert!(resp.headers().get("set-cookie").is_none());
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "bad_secret");
}

#[tokio::test]
async fn decide_approval_form_urlencoded_redirects_303_and_applies() {
    let d = start().await;
    let client = no_redirect();
    let resp = client
        .post(format!(
            "{}/v1/approvals/appr-1/decide?project=default",
            d.base
        ))
        .header("Cookie", cookie(&d))
        .form(&[
            ("decision", "approve"),
            (
                "summary_hash",
                &summary_hash("{\"gate\":\"human.approve\"}"),
            ),
            ("note", "ok"),
        ])
        .send()
        .await
        .unwrap();
    assert_ne!(resp.status(), 415);
    assert_eq!(resp.status(), 303);
    assert_eq!(
        resp.headers().get("location").unwrap().to_str().unwrap(),
        "/legacy?project=default"
    );
    let appr = d.store.get_approval("appr-1").unwrap();
    assert_eq!(appr.state, "approved");
}

#[tokio::test]
async fn hold_release_form_urlencoded_redirects_303_and_releases() {
    let d = start().await;
    let client = no_redirect();
    let resp = client
        .post(format!(
            "{}/v1/holds/default%231/release?project=default",
            d.base
        ))
        .header("Cookie", cookie(&d))
        .form(&[("reason", "done")])
        .send()
        .await
        .unwrap();
    assert_ne!(resp.status(), 415);
    assert_eq!(resp.status(), 303);
    assert_eq!(
        resp.headers().get("location").unwrap().to_str().unwrap(),
        "/legacy?project=default"
    );
    assert!(d.store.list_holds().unwrap().is_empty());
}

#[tokio::test]
async fn records_form_urlencoded_redirects_303_and_files() {
    let d = start().await;
    let client = no_redirect();
    let resp = client
        .post(format!("{}/v1/records?project=default", d.base))
        .header("Cookie", cookie(&d))
        .form(&[
            ("kind", "task"),
            ("title", "From the browser form"),
            ("criterion", "[test] x"),
            ("workflow", "coding-task"),
        ])
        .send()
        .await
        .unwrap();
    assert_ne!(resp.status(), 415);
    assert_eq!(resp.status(), 303);
    let records = d
        .store
        .list_records(&hboard_core::store::RecordFilter::default())
        .unwrap();
    assert!(records
        .iter()
        .any(|r| r.fields_json.contains("From the browser form")));
}

#[tokio::test]
async fn json_posts_still_get_json_responses() {
    let d = start().await;
    let client = no_redirect();
    // Login via JSON: 200 + cookie, no redirect.
    let resp = client
        .post(format!("{}/login", d.base))
        .json(&serde_json::json!({"secret": d.ui_secret}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("ok"), true);
    // Filing via JSON: 200 + ok/result.
    let resp = client
        .post(format!("{}/v1/records", d.base))
        .header("Cookie", cookie(&d))
        .json(&serde_json::json!({
            "kind": "task", "title": "From JSON", "criterion": "[test] x", "workflow": "coding-task"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("ok"), true);
    assert!(v
        .json_field("result")
        .json_field("record_id")
        .as_str()
        .unwrap()
        .starts_with("default#"));
}
