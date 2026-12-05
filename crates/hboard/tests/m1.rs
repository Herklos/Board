#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! M1 acceptance tests (section 19).

use hboard::JsonField;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{compute_bar_digest, Engine, EngineConfig};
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
    clock: Arc<FakeClock>,
}

fn fixture() -> Fixture {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(&store),
        Arc::<FakeClock>::clone(&clock),
        EngineConfig::default(),
    );
    // Register two agents (builder + reviewer tokens).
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
    store
        .create_agent(&Agent {
            id: "reviewer-laptop".into(),
            role: "reviewer".into(),
            machine: "laptop".into(),
            token_hash: hash_token("reviewer-token"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    // One task record with a queued builder step and a queued reviewer step.
    let rec = Record {
        id: "default#1".into(),
        project: "default".into(),
        kind: "task".into(),
        status: "open".into(),
        fields_json: serde_json::json!({
            "title": "Add ping endpoint",
            "criterion": "[test] GET /ping returns 200",
            "cited": []
        })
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
            id: "step-build".into(),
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
    store
        .create_step(&Step {
            id: "step-review".into(),
            run_id: "run-1".into(),
            record_id: "default#1".into(),
            flow_index: 1,
            name: String::new(),
            role: "reviewer".into(),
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
    Fixture {
        engine,
        store,
        clock,
    }
}

fn join(engine: &Engine, token: &str, model: &str, role: &str, team: &str) -> String {
    let r = engine
        .join(
            token,
            "test-harness",
            model,
            None,
            team,
            role,
            &format!("join-{role}-{model}"),
        )
        .unwrap();
    r.json_field("session_id").as_str().unwrap().to_string()
}

#[test]
fn two_families_accept_one_task() {
    let f = fixture();
    let builder = join(
        &f.engine,
        "builder-token",
        "claude-sonnet",
        "builder",
        "implementation",
    );
    let claim = f.engine.claim_next(&builder, None, "c1").unwrap();
    let step_id = claim.json_field("step_id").as_str().unwrap().to_string();
    assert_eq!(step_id, "step-build");
    let sub = f
        .engine
        .submit(&builder, &step_id, "abc123", "tests passed", "s1")
        .unwrap();
    assert_eq!(sub.json_field("state"), "verifying");
    // Reviewer step still queued; builder can't claim it (role mismatch). Reviewer claims the review step.
    let reviewer = join(
        &f.engine,
        "reviewer-token",
        "gpt-5",
        "reviewer",
        "implementation",
    );
    let claim2 = f.engine.claim_next(&reviewer, None, "c2").unwrap();
    // The review step is queued; but note the build step is now "verifying", so claim_next picks step-review.
    assert_eq!(claim2.json_field("step_id"), "step-review");
    // The verifying step is what the reviewer should verify; use step-build id.
    let v = f
        .engine
        .verify(
            &reviewer,
            "step-build",
            "accept",
            Some("looks good"),
            None,
            None,
            "v1",
        )
        .unwrap();
    assert_eq!(v.json_field("state"), "accepted");
}

#[test]
fn same_family_verifier_refused() {
    let f = fixture();
    let builder = join(
        &f.engine,
        "builder-token",
        "claude-sonnet",
        "builder",
        "implementation",
    );
    f.engine.claim_next(&builder, None, "c1").unwrap();
    f.engine
        .submit(&builder, "step-build", "abc123", "ok", "s1")
        .unwrap();
    // Same-family reviewer.
    let reviewer = join(
        &f.engine,
        "reviewer-token",
        "claude-haiku",
        "reviewer",
        "implementation",
    );
    let r = f.engine.claim_next(&reviewer, None, "c2");
    r.unwrap_err();
}

#[test]
fn builder_cannot_verify_own_work() {
    let f = fixture();
    let builder = join(
        &f.engine,
        "builder-token",
        "claude-sonnet",
        "builder",
        "implementation",
    );
    f.engine.claim_next(&builder, None, "c1").unwrap();
    f.engine
        .submit(&builder, "step-build", "abc123", "ok", "s1")
        .unwrap();
    let r = f
        .engine
        .verify(&builder, "step-build", "accept", None, None, None, "v1");
    r.unwrap_err();
}

#[test]
fn claim_before_join_refused() {
    let f = fixture();
    let r = f.engine.claim_next("nonexistent", None, "c1");
    r.unwrap_err();
}

#[test]
fn bar_is_frozen() {
    let f = fixture();
    let builder = join(
        &f.engine,
        "builder-token",
        "claude-sonnet",
        "builder",
        "implementation",
    );
    f.engine.claim_next(&builder, None, "c1").unwrap();
    // Bar frozen now.
    let rec = f.store.get_record("default#1").unwrap();
    assert!(rec.frozen_digest.is_some());
    // Change title -> digest changes -> submit refused.
    let mut rec2 = rec;
    rec2.fields_json = serde_json::json!({
        "title": "CHANGED", "criterion": "[test] GET /ping returns 200", "cited": []
    })
    .to_string();
    rec2.version += 1;
    f.store.update_record(&rec2).unwrap();
    let r = f.engine.submit(&builder, "step-build", "abc", "ok", "s1");
    r.unwrap_err();
}

#[test]
fn any_call_renews_lease() {
    let f = fixture();
    let builder = join(
        &f.engine,
        "builder-token",
        "claude-sonnet",
        "builder",
        "implementation",
    );
    let claim = f.engine.claim_next(&builder, None, "c1").unwrap();
    let step_id = claim.json_field("step_id").as_str().unwrap().to_string();
    let before = f
        .store
        .get_step(&step_id)
        .unwrap()
        .lease_expires_at
        .unwrap();
    f.clock.advance(60);
    f.engine.read_item(&builder, "default#1").unwrap();
    let after = f
        .store
        .get_step(&step_id)
        .unwrap()
        .lease_expires_at
        .unwrap();
    assert!(after > before);
}

#[test]
fn idempotent_replay() {
    let f = fixture();
    let builder = join(
        &f.engine,
        "builder-token",
        "claude-sonnet",
        "builder",
        "implementation",
    );
    f.engine.claim_next(&builder, None, "c1").unwrap();
    let r1 = f
        .engine
        .submit(&builder, "step-build", "abc123", "ok", "same-key")
        .unwrap();
    let r2 = f
        .engine
        .submit(&builder, "step-build", "abc123", "ok", "same-key")
        .unwrap();
    assert_eq!(r1, r2);
}

#[test]
fn role_grants_enforced() {
    // Reviewer token cannot submit: submit requires lease ownership which reviewer doesn't have.
    let f = fixture();
    let reviewer = join(
        &f.engine,
        "reviewer-token",
        "gpt-5",
        "reviewer",
        "implementation",
    );
    let r = f.engine.submit(&reviewer, "step-build", "abc", "ok", "s1");
    r.unwrap_err();
}

#[test]
fn frozen_digest_stable() {
    let f = fixture();
    let rec = f.store.get_record("default#1").unwrap();
    let d1 = compute_bar_digest(&rec);
    let d2 = compute_bar_digest(&rec);
    assert_eq!(d1, d2);
}
