#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! C0: regression tests for bugs B1 and B2 (reproduced on ece3691).

use hboard::JsonField;
use hboard_core::engine::clock::FakeClock;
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

struct Fixture {
    engine: Engine,
    store: Arc<SqliteStore>,
    #[expect(
        dead_code,
        reason = "the fixture keeps the fake clock beside the engine"
    )]
    clock: Arc<FakeClock>,
}

fn make_record(id: &str, title: &str, cited: &serde_json::Value) -> Record {
    Record {
        id: id.into(),
        project: "default".into(),
        kind: "task".into(),
        status: "open".into(),
        fields_json: serde_json::json!({"title": title, "criterion": "[test] x", "cited": cited})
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
    }
}

fn make_step(id: &str, record_id: &str, role: &str) -> Step {
    Step {
        id: id.into(),
        run_id: "run-1".into(),
        record_id: record_id.into(),
        flow_index: 0,
        name: String::new(),
        role: role.into(),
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
    }
}

fn fixture() -> Fixture {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig::default(),
    );
    for (id, token, role) in [
        ("builder-laptop", "builder-token", "builder"),
        ("reviewer-laptop", "reviewer-token", "reviewer"),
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
    Fixture {
        engine,
        store,
        clock,
    }
}

fn join(engine: &Engine, token: &str, model: &str, role: &str) -> String {
    engine
        .join(
            token,
            "test-harness",
            model,
            None,
            "implementation",
            role,
            &format!("join-{role}-{model}"),
        )
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

/// Drive a builder step to verifying; return (builder, reviewer, `step_id`).
fn to_verifying(f: &Fixture) -> (String, String, String) {
    let builder = join(&f.engine, "builder-token", "claude-sonnet", "builder");
    let claim = f.engine.claim_next(&builder, None, "c-claim").unwrap();
    let step_id = claim.json_field("step_id").as_str().unwrap().to_string();
    f.engine
        .submit(&builder, &step_id, "abc123", "tests passed", "c-sub")
        .unwrap();
    let reviewer = join(&f.engine, "reviewer-token", "gpt-5", "reviewer");
    (builder, reviewer, step_id)
}

#[test]
fn verify_reject_without_clause_leaves_no_verdict() {
    let f = fixture();
    f.store
        .create_record(&make_record("default#1", "t", &serde_json::json!([])))
        .unwrap();
    f.store
        .create_step(&make_step("step-build", "default#1", "builder"))
        .unwrap();
    let (_b, reviewer, step_id) = to_verifying(&f);
    let r = f
        .engine
        .verify(&reviewer, &step_id, "reject", None, None, None, "v-bad");
    assert!(r.is_err());
    let e = match r.unwrap_err() {
        hboard_core::engine::machine::EngineError::Tool(t) => t.code,
        x @ hboard_core::engine::machine::EngineError::Store(_) => format!("{x:?}"),
    };
    assert!(e.contains("no_failing_clause"), "{}", e);
    assert!(
        f.store
            .list_verdicts_for_record("default#1")
            .unwrap()
            .is_empty(),
        "invalid reject must leave no verdict (B1)"
    );
}

#[test]
fn verify_unknown_decision_leaves_no_verdict() {
    let f = fixture();
    f.store
        .create_record(&make_record("default#1", "t", &serde_json::json!([])))
        .unwrap();
    f.store
        .create_step(&make_step("step-build", "default#1", "builder"))
        .unwrap();
    let (_b, reviewer, step_id) = to_verifying(&f);
    let r = f
        .engine
        .verify(&reviewer, &step_id, "maybe", None, None, None, "v-bad2");
    assert!(r.is_err());
    assert!(
        matches!(r.unwrap_err(), hboard_core::engine::machine::EngineError::Tool(ref t) if t.code == "bad_decision")
    );
    assert!(f
        .store
        .list_verdicts_for_record("default#1")
        .unwrap()
        .is_empty());
}

#[test]
fn verify_corrected_retry_after_invalid_applies() {
    let f = fixture();
    f.store
        .create_record(&make_record("default#1", "t", &serde_json::json!([])))
        .unwrap();
    f.store
        .create_step(&make_step("step-build", "default#1", "builder"))
        .unwrap();
    let (_b, reviewer, step_id) = to_verifying(&f);
    // Invalid first (no clause): error, nothing stored.
    f.engine
        .verify(&reviewer, &step_id, "reject", None, None, None, "v1")
        .unwrap_err();
    // Corrected retry with a new key: applies.
    let v = f
        .engine
        .verify(
            &reviewer,
            &step_id,
            "reject",
            None,
            None,
            Some("clause 2"),
            "v2",
        )
        .unwrap();
    assert_eq!(v.json_field("state"), "queued");
    let verdicts = f.store.list_verdicts_for_record("default#1").unwrap();
    assert_eq!(
        verdicts.len(),
        1,
        "exactly one verdict after corrected retry"
    );
    assert_eq!(
        verdicts
            .first()
            .expect("in range")
            .failing_clause
            .as_deref(),
        Some("clause 2")
    );
}

#[test]
fn claim_skips_blocked_step_and_claims_next() {
    let f = fixture();
    // Draft spec row.
    let mut spec = make_record("default#spec1", "spec", &serde_json::json!([]));
    spec.kind = "spec_row".into();
    spec.status = "draft".into();
    f.store.create_record(&spec).unwrap();
    // Task A cites the draft spec row; task B is clean.
    f.store
        .create_record(&make_record(
            "default#a",
            "A",
            &serde_json::json!(["default#spec1"]),
        ))
        .unwrap();
    f.store
        .create_record(&make_record("default#b", "B", &serde_json::json!([])))
        .unwrap();
    f.store
        .create_step(&make_step("step-a", "default#a", "builder"))
        .unwrap();
    f.store
        .create_step(&make_step("step-b", "default#b", "builder"))
        .unwrap();
    let builder = join(&f.engine, "builder-token", "claude-sonnet", "builder");
    let claim = f.engine.claim_next(&builder, None, "c-b2").unwrap();
    assert_eq!(
        claim.json_field("step_id").as_str().unwrap(),
        "step-b",
        "blocked step must be skipped, not fatal (B2)"
    );
}

#[test]
fn claim_reports_unapproved_spec_when_nothing_else_claimable() {
    let f = fixture();
    let mut spec = make_record("default#spec1", "spec", &serde_json::json!([]));
    spec.kind = "spec_row".into();
    spec.status = "draft".into();
    f.store.create_record(&spec).unwrap();
    f.store
        .create_record(&make_record(
            "default#a",
            "A",
            &serde_json::json!(["default#spec1"]),
        ))
        .unwrap();
    f.store
        .create_step(&make_step("step-a", "default#a", "builder"))
        .unwrap();
    let builder = join(&f.engine, "builder-token", "claude-sonnet", "builder");
    let r = f.engine.claim_next(&builder, None, "c-b2-only");
    assert!(r.is_err());
    assert!(
        matches!(r.unwrap_err(), hboard_core::engine::machine::EngineError::Tool(ref t) if t.code == "unapproved_spec_row"),
        "error must surface when nothing else is claimable"
    );
}
