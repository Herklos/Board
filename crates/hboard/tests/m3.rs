#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! M3 acceptance tests (section 19).

use hboard::JsonField;
use hboard_core::engine::clock::{Clock, FakeClock};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Hold, Record, Step, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn fixture() -> (Engine, Arc<SqliteStore>, Arc<FakeClock>) {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig::default(),
    );
    store
        .create_agent(&Agent {
            id: "builder-laptop".into(),
            role: "builder".into(),
            machine: "laptop".into(),
            token_hash: hash_token("builder-token"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    let rec = Record {
        id: "default#1".into(),
        project: "default".into(),
        kind: "task".into(),
        status: "open".into(),
        fields_json: serde_json::json!({ "title": "T", "criterion": "[test] c", "cited": [] })
            .to_string(),
        links_json: "[]".into(),
        team: Some("implementation".into()),
        workflow: Some("coding-task".into()),
        run_id: Some("run-1".into()),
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
            id: "step-1".into(),
            run_id: "run-1".into(),
            record_id: "default#1".into(),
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
    (engine, store, clock)
}

fn join_builder(engine: &Engine) -> String {
    let r = engine
        .join(
            "builder-token",
            "test",
            "claude-sonnet",
            None,
            "implementation",
            "builder",
            "j",
        )
        .unwrap();
    r.json_field("session_id").as_str().unwrap().to_string()
}

#[test]
fn silent_session_goes_to_needs_check() {
    let (engine, store, clock) = fixture();
    let sid = join_builder(&engine);
    engine.claim_next(&sid, None, "c1").unwrap();
    engine.submit(&sid, "step-1", "abc123", "ok", "s1").unwrap();
    // Move back to leased to test inactivity: directly set state.
    let mut st = store.get_step("step-1").unwrap();
    st.state = "leased".into();
    st.lease_owner = Some(sid);
    st.lease_expires_at = Some(clock.plus_seconds(7200));
    st.last_activity_at = Some(clock.now_string());
    store.update_step(&st).unwrap();
    // Advance past inactivity (40 min = 2400s).
    clock.advance(2500);
    engine.tick().unwrap();
    let after = store.get_step("step-1").unwrap();
    assert_eq!(after.state, "needs_check");
    // Commit untouched.
    assert_eq!(after.commit_sha.as_deref(), Some("abc123"));
}

#[test]
fn sweeper_is_idempotent() {
    let (engine, store, clock) = fixture();
    let sid = join_builder(&engine);
    engine.claim_next(&sid, None, "c1").unwrap();
    let mut st = store.get_step("step-1").unwrap();
    st.state = "leased".into();
    st.lease_owner = Some(sid);
    st.lease_expires_at = Some(clock.plus_seconds(10));
    st.last_activity_at = Some(clock.now_string());
    store.update_step(&st).unwrap();
    clock.advance(100);
    engine.tick().unwrap();
    engine.tick().unwrap();
    let after = store.get_step("step-1").unwrap();
    assert_eq!(after.state, "needs_check");
    // Only one sweep event.
    let evs = store.list_events_since("default", 0).unwrap();
    let sweeps = evs.iter().filter(|e| e.kind == "sweep").count();
    assert_eq!(sweeps, 1);
}

#[test]
fn hold_blocks_claims() {
    let (engine, store, _clock) = fixture();
    let sid = join_builder(&engine);
    engine
        .hold("default#1", "criterion unclear", "person", "h1")
        .unwrap();
    let r = engine.claim_next(&sid, None, "c1").unwrap();
    assert_eq!(*r.json_field("step_id"), serde_json::Value::Null);
    engine.release("default#1", "h2").unwrap();
    let r2 = engine.claim_next(&sid, None, "c2").unwrap();
    assert_eq!(r2.json_field("step_id"), "step-1");
    let _ = store;
}

#[test]
fn reopen_and_withdraw() {
    let (engine, store, _clock) = fixture();
    let sid = join_builder(&engine);
    engine.claim_next(&sid, None, "c1").unwrap();
    engine.submit(&sid, "step-1", "abc", "ok", "s1").unwrap();
    let ro = engine.reopen("default#1", "trunk moved", "r1").unwrap();
    assert!(ro.get("run_id").is_some());
    let rec = store.get_record("default#1").unwrap();
    assert_eq!(rec.status, "open");
    engine
        .withdraw("default#1", "done elsewhere", "w1")
        .unwrap();
    let rec2 = store.get_record("default#1").unwrap();
    assert_eq!(rec2.status, "withdrawn");
}

#[test]
fn reopen_and_withdraw_clear_holds() {
    let (engine, store, _clock) = fixture();
    store
        .set_hold(&Hold {
            target: "default#1".into(),
            reason: "paused".into(),
            who: "person".into(),
            since: "1700000000".into(),
        })
        .unwrap();
    let first = engine.reopen("default#1", "trunk moved", "r1").unwrap();
    let second = engine.reopen("default#1", "ignored", "r1").unwrap();
    assert_eq!(first, second, "the second reopen is the stored result");
    assert!(store.get_hold("default#1").unwrap().is_none());
    let events = store.list_events_since("default", 0).unwrap();
    assert_eq!(events.iter().filter(|e| e.kind == "reopen").count(), 1);
    let closed = events
        .iter()
        .find(|e| e.kind == "release")
        .expect("release event");
    assert!(closed.idempotency_key.is_none());
    let body: serde_json::Value =
        serde_json::from_str(closed.result_json.as_deref().unwrap()).unwrap();
    assert_eq!(body.json_field("held"), false);
    assert_eq!(body.json_field("target"), "default#1");
    engine
        .hold("default#1", "again", "person", "h-again")
        .unwrap();
    let withdrawn = engine
        .withdraw("default#1", "done elsewhere", "w1")
        .unwrap();
    let withdrawn_again = engine.withdraw("default#1", "ignored", "w1").unwrap();
    assert_eq!(withdrawn, withdrawn_again);
    assert_eq!(store.get_record("default#1").unwrap().status, "withdrawn");
    assert!(store.get_hold("default#1").unwrap().is_none());
    let violations = hboard_core::testing::check_invariants(&*store, "default");
    assert!(
        violations.iter().all(|v| !v.starts_with("I11")),
        "{violations:?}"
    );
}

#[test]
fn refreeze_changes_digest() {
    let (engine, store, _clock) = fixture();
    let sid = join_builder(&engine);
    engine.claim_next(&sid, None, "c1").unwrap();
    let d1 = store
        .get_record("default#1")
        .unwrap()
        .frozen_digest
        .unwrap();
    // Change criterion then refreeze.
    let mut rec = store.get_record("default#1").unwrap();
    rec.fields_json =
        serde_json::json!({ "title": "T", "criterion": "[test] NEW", "cited": [] }).to_string();
    rec.version += 1;
    store.update_record(&rec).unwrap();
    let r = engine.refreeze("default#1", "f1").unwrap();
    let d2 = r.json_field("frozen_digest").as_str().unwrap().to_string();
    assert_ne!(d1, d2);
}
