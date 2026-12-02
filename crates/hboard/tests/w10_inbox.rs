#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! W10-2: aged approvals lead GET /v1/needs-you. Five of twenty-five pending
//! approvals are past the reminder threshold. Before this order the route
//! followed `ORDER BY id ASC` (newest-first was the product behaviour the UI
//! observed; this fixture's ids sort the fresh rows after the aged ones):
//! a, b, c, d, e, n00..n19. After: b, c, d, a, e, then n00..n19.

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::engine::clock::{format_epoch, Clock, FakeClock};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Approval, Hold, Step, Store};
use hboard_sqlite::SqliteStore;
use std::sync::Arc;

fn seed_inbox(store: &dyn Store, now: i64) {
    let mut rows = vec![
        ("a".to_string(), 1_699_000_003_i64),
        ("b".into(), 1_699_000_001),
        ("c".into(), 1_699_000_001),
        ("d".into(), 1_699_000_002),
        ("e".into(), 1_699_000_004),
        ("n00".into(), now),
        ("n01".into(), now),
    ];
    for index in 2..20 {
        rows.push((
            format!("n{index:02}"),
            1_699_990_000 - (i64::from(index) - 2) * 1000,
        ));
    }
    assert_eq!(rows.len(), 25, "five aged approvals and twenty fresh ones");
    for (id, epoch) in rows {
        store
            .create_approval(&Approval {
                id,
                step_id: "step-missing".into(),
                summary: "wait".into(),
                summary_hash: "00".into(),
                state: "pending".into(),
                decided_by: None,
                decided_at: None,
                note: None,
                created_at: Some(format_epoch(epoch)),
            })
            .unwrap();
    }
    store
        .create_step(&Step {
            id: "step-nc".into(),
            run_id: "run-1".into(),
            record_id: "default#1".into(),
            flow_index: 0,
            name: "builder.implement".into(),
            role: "builder".into(),
            team: "implementation".into(),
            state: "needs_check".into(),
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
    for (target, reason) in [("team:beta", "team hold"), ("default#held", "record hold")] {
        store
            .set_hold(&Hold {
                target: target.into(),
                reason: reason.into(),
                who: "test".into(),
                since: format_epoch(now),
            })
            .unwrap();
    }
}

#[tokio::test]
async fn aged_approvals_lead_needs_you_and_ties_break_by_id() {
    let now = 1_700_000_000_i64;
    let store: Arc<dyn Store> = Arc::new(SqliteStore::in_memory().unwrap());
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(now));
    let engine = Arc::new(Engine::new(
        Arc::clone(&store),
        Arc::clone(&clock),
        EngineConfig::default(),
    ));
    seed_inbox(&*store, now);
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

    let body: serde_json::Value = reqwest::Client::new()
        .get(format!("http://{addr}/v1/needs-you"))
        .header("Cookie", format!("hboard_ui={ui_secret}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let ids: Vec<&str> = body
        .json_field("approvals")
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row.json_field("id").as_str().unwrap())
        .collect();
    let mut expected = vec!["b", "c", "d", "a", "e", "n00", "n01"];
    for index in 2..20 {
        expected.push(Box::leak(format!("n{index:02}").into_boxed_str()));
    }
    assert_eq!(ids, expected);
    let holds: Vec<&str> = body
        .json_field("holds")
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row.json_field("target").as_str())
        .collect();
    assert_eq!(holds, ["default#held", "team:beta"]);
    let needs_check = body.json_field("needs_check").as_array().unwrap();
    assert_eq!(needs_check.len(), 1);
    assert_eq!(
        needs_check.first().unwrap().json_field("id").as_str(),
        Some("step-nc")
    );
}
