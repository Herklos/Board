#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! C9: the web UI shows the new states. Needs-you lists holds (`loop_exhausted`:*,
//! `approval_rejected`:*, `guard_failed`:*, clause rejected twice), gate approvals,
//! `needs_check` steps and spec rows waiting for approval; hold rows carry
//! release/reopen/withdraw forms; every form needs the UI cookie; agent text is
//! escaped. All through the router in-process.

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

fn record(id: &str, kind: &str, status: &str, title: &str) -> Record {
    Record {
        id: id.into(),
        project: "default".into(),
        kind: kind.into(),
        status: status.into(),
        fields_json: serde_json::json!({"title": title, "criterion": "[test] x", "cited": []})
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

#[expect(clippy::too_many_lines, reason = "daemon setup is one sequence")]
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
    // Records: a held task, a spec row waiting, and one with hostile title text.
    store
        .create_record(&record("default#1", "task", "open", "Held task"))
        .unwrap();
    store
        .create_record(&record("default#spec1", "spec_row", "draft", "Spec row"))
        .unwrap();
    store
        .create_record(&record(
            "default#evil",
            "task",
            "open",
            "<script>alert(1)</script>",
        ))
        .unwrap();
    for id in ["default#2", "default#3", "default#4"] {
        store
            .create_record(&record(id, "task", "held", "Held target"))
            .unwrap();
    }
    // Holds with the C9 reason families.
    for (target, reason) in [
        ("default#1", "loop_exhausted:reviewer.verify"),
        ("default#2", "approval_rejected:not good enough"),
        ("default#3", "guard_failed:human.approve"),
        ("default#4", "clause rejected twice: [test] c"),
    ] {
        store
            .set_hold(&Hold {
                target: target.into(),
                reason: reason.into(),
                who: "test".into(),
                since: "2026-11-30T00:00:00Z".into(),
            })
            .unwrap();
    }
    // A gate approval (pending) and a needs_check step.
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
    store
        .create_step(&step("step-nc", "default#1", "needs_check"))
        .unwrap();

    let ui_secret = "test-ui-secret".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(
        std::sync::Arc::<hboard_core::engine::Engine>::clone(&engine),
        clock,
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

#[tokio::test]
async fn needs_you_shows_holds_gate_approvals_needs_check_and_waiting_spec() {
    let d = start().await;
    let client = reqwest::Client::new();
    // JSON view.
    let v: serde_json::Value = client
        .get(format!("{}/v1/needs-you", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let holds: Vec<String> = v
        .json_field("holds")
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h.json_field("reason").as_str().unwrap().to_string())
        .collect();
    for needle in [
        "loop_exhausted:reviewer.verify",
        "approval_rejected:not good enough",
        "guard_failed:human.approve",
        "clause rejected twice: [test] c",
    ] {
        assert!(holds.iter().any(|r| r == needle), "missing hold {needle}");
    }
    assert_eq!(v.json_field("approvals").as_array().unwrap().len(), 1);
    assert_eq!(v.json_field("needs_check").as_array().unwrap().len(), 1);
    assert!(v
        .json_field("waiting_spec_rows")
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r.json_field("id") == "default#spec1"));

    // HTML view: reasons visible, hold action forms present, script escaped.
    let html = client
        .get(format!("{}/legacy", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("loop_exhausted:reviewer.verify"));
    assert!(html.contains("approval_rejected:not good enough"));
    assert!(html.contains("guard_failed:human.approve"));
    assert!(html.contains("clause rejected twice"));
    assert!(html.contains("spec row waiting for approval"));
    assert!(html.contains("/v1/holds/default%231/release"));
    assert!(html.contains("/v1/holds/default%231/reopen"));
    assert!(html.contains("/v1/holds/default%231/withdraw"));
    assert!(
        !html.contains("<script>alert(1)</script>"),
        "raw script leaked"
    );
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
}

#[tokio::test]
async fn hold_forms_need_the_ui_cookie_and_act() {
    let d = start().await;
    let client = reqwest::Client::new();
    // Without the cookie: refused.
    let resp = client
        .post(format!("{}/v1/holds/default%231/release", d.base))
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "no_ui_cookie");
    assert!(d.store.get_hold("default#1").unwrap().is_some());
    // With a role token instead: wrong credential.
    let resp = client
        .post(format!("{}/v1/holds/default%231/release", d.base))
        .bearer_auth("b-tok")
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::FORBIDDEN);
    // With the cookie: the hold is released.
    let resp = client
        .post(format!("{}/v1/holds/default%231/release", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("ok"), true);
    assert!(d.store.get_hold("default#1").unwrap().is_none());
    // Reopen and withdraw work with the cookie.
    let resp = client
        .post(format!("{}/v1/holds/default%232/reopen", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .json(&serde_json::json!({"reason": "rework"}))
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("ok"), true);
    store_check_record(&d, "default#2", "open");
    let resp = client
        .post(format!("{}/v1/holds/default%234/withdraw", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .json(&serde_json::json!({"reason": "drop"}))
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("ok"), true);
    store_check_record(&d, "default#4", "withdrawn");
}

#[tokio::test]
async fn reopen_and_withdraw_drop_the_hold_and_replay() {
    let d = start().await;
    let client = reqwest::Client::new();
    let cookie = format!("hboard_ui={}", d.ui_secret);
    let reopen = |target: &str| {
        client
            .post(format!(
                "{}/v1/holds/{}/reopen",
                d.base,
                target.replace('#', "%23")
            ))
            .header("Cookie", cookie.clone())
            .json(&serde_json::json!({ "reason": "rework" }))
            .send()
    };
    let (left, right) = tokio::join!(reopen("default#2"), reopen("default#2"));
    let left = left.unwrap();
    let right = right.unwrap();
    assert_eq!(left.status(), 200);
    assert_eq!(right.status(), 200);
    let left_body: serde_json::Value = left.json().await.unwrap();
    let right_body: serde_json::Value = right.json().await.unwrap();
    assert_eq!(
        left_body, right_body,
        "second client gets the stored reopen"
    );
    assert_eq!(left_body.json_field("ok"), true);
    let events = d.store.list_events_since("default", 0).unwrap();
    assert_eq!(events.iter().filter(|e| e.kind == "reopen").count(), 1);
    assert!(events.iter().any(|e| {
        e.kind == "release"
            && e.record_id.as_deref() == Some("default#2")
            && e.idempotency_key.is_none()
    }));
    assert!(d.store.get_hold("default#2").unwrap().is_none());

    let withdrawn = client
        .post(format!("{}/v1/holds/default%234/withdraw", d.base))
        .header("Cookie", &cookie)
        .json(&serde_json::json!({ "reason": "drop" }))
        .send()
        .await
        .unwrap();
    assert_eq!(withdrawn.status(), 200);
    assert!(d.store.get_hold("default#4").unwrap().is_none());
    store_check_record(&d, "default#2", "open");
    store_check_record(&d, "default#4", "withdrawn");

    let needs: serde_json::Value = client
        .get(format!("{}/v1/needs-you", d.base))
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let hold_targets: Vec<&str> = needs
        .json_field("holds")
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|h| h.json_field("target").as_str())
        .collect();
    assert!(!hold_targets.contains(&"default#2"));
    assert!(!hold_targets.contains(&"default#4"));

    let board: serde_json::Value = client
        .get(format!("{}/v1/board", d.base))
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let rows = board.json_field("records").as_array().unwrap();
    let count = |status: &str| {
        rows.iter()
            .filter(|r| r.json_field("status").as_str() == Some(status))
            .count()
    };
    let stored = d
        .store
        .list_records(&hboard_core::store::RecordFilter::default())
        .unwrap();
    let stored_count = |status: &str| stored.iter().filter(|r| r.status == status).count();
    assert_eq!(count("open"), stored_count("open"));
    assert_eq!(count("withdrawn"), stored_count("withdrawn"));
    assert_eq!(count("withdrawn"), 1);
}

fn store_check_record(d: &D, id: &str, status: &str) {
    assert_eq!(
        d.store.get_record(id).unwrap().status,
        status,
        "record {id} status"
    );
}
