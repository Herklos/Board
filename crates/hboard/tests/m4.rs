#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! M4 acceptance tests (section 19): teams, handoffs, landing.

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

fn fixture() -> (Engine, Arc<SqliteStore>, Arc<FakeClock>) {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(
        &std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("examples/hboard"),
    )
    .unwrap();
    let cfg = EngineConfig {
        board,
        project: "default".into(),
        ..EngineConfig::default()
    };
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        cfg,
    );
    for (id, role, token) in [
        ("b-lap", "builder", "b-tok"),
        ("r-lap", "reviewer", "r-tok"),
        ("c-lap", "coordinator", "c-tok"),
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
    (engine, store, clock)
}

fn join(engine: &Engine, token: &str, model: &str, role: &str, team: &str, key: &str) -> String {
    engine
        .join(token, "test", model, None, team, role, key)
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn file_creates_task_in_other_workflow() {
    let (engine, store, _clock) = fixture();
    let r = engine
        .file_record(
            "task",
            "coding-task",
            "Build X",
            "[test] passes",
            &[],
            "default#phase1",
            "f1",
        )
        .unwrap();
    let rec_id = r.json_field("record_id").as_str().unwrap().to_string();
    let rec = store.get_record(&rec_id).unwrap();
    assert_eq!(rec.kind, "task");
    assert_eq!(rec.workflow.as_deref(), Some("coding-task"));
    // A queued builder step exists.
    let queued = store
        .list_queued_steps("default", "builder", "implementation")
        .unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued.first().expect("in range").record_id, rec_id);
}

#[test]
fn landing_lease_serializes_second_landing() {
    let (engine, _store, _clock) = fixture();
    let c1 = join(
        &engine,
        "c-tok",
        "claude-sonnet",
        "coordinator",
        "implementation",
        "j1",
    );
    // First landing acquires the lease.
    engine
        .landing_acquire(&c1, "default#1", "main", "l1")
        .unwrap();
    // Second session cannot acquire while held.
    let c2 = join(
        &engine,
        "c-tok",
        "gpt-5",
        "coordinator",
        "implementation",
        "j2",
    );
    let r = engine.landing_acquire(&c2, "default#2", "main", "l2");
    r.unwrap_err();
    // First records the landing, releasing the lease.
    // Need a record to land.
    let rec = hboard_core::store::Record {
        id: "default#1".into(),
        project: "default".into(),
        kind: "task".into(),
        status: "accepted".into(),
        fields_json: "{}".into(),
        links_json: "[]".into(),
        team: None,
        workflow: None,
        run_id: None,
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "2026-11-30T00:00:00Z".into(),
        updated_at: "2026-11-30T00:00:00Z".into(),
    };
    engine.store.create_record(&rec).unwrap();
    let lr = engine
        .landing_record(&c1, "default#1", "main", "deadbeef", "lr1")
        .unwrap();
    assert_eq!(lr.json_field("status"), "landed");
    // Now the second can acquire.
    let r2 = engine.landing_acquire(&c2, "default#2", "main", "l3");
    r2.unwrap();
}

#[test]
fn full_pipeline_file_build_verify_land() {
    let (engine, store, _clock) = fixture();
    // Product team files a task.
    let filed = engine
        .file_record(
            "task",
            "coding-task",
            "Add feature",
            "[test] works",
            &[],
            "default#phase1",
            "f1",
        )
        .unwrap();
    let rec_id = filed.json_field("record_id").as_str().unwrap().to_string();
    let step_id = filed.json_field("step_id").as_str().unwrap().to_string();
    // Builder claims, submits.
    let b = join(
        &engine,
        "b-tok",
        "claude-sonnet",
        "builder",
        "implementation",
        "j1",
    );
    let claim = engine.claim_next(&b, Some(&rec_id), "c1").unwrap();
    assert_eq!(*claim.json_field("step_id"), step_id);
    engine
        .submit(
            &b,
            &step_id,
            "abc123",
            r#"{"check":"cargo test","exit_code":0}"#,
            "s1",
        )
        .unwrap();
    // Reviewer (different family) verifies accept.
    let r = join(
        &engine,
        "r-tok",
        "gpt-5",
        "reviewer",
        "implementation",
        "j2",
    );
    let v = engine
        .verify(&r, &step_id, "accept", Some("ok"), None, None, "v1")
        .unwrap();
    assert_eq!(v.json_field("state"), "accepted");
    // Coordinator lands it.
    let c = join(
        &engine,
        "c-tok",
        "claude-sonnet",
        "coordinator",
        "implementation",
        "j3",
    );
    engine.landing_acquire(&c, &rec_id, "main", "la1").unwrap();
    let lr = engine
        .landing_record(&c, &rec_id, "main", "merged123", "lr1")
        .unwrap();
    assert_eq!(lr.json_field("status"), "landed");
    let rec = store.get_record(&rec_id).unwrap();
    assert_eq!(rec.status, "landed");
}
