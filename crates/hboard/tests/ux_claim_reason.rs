#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! DN-371: `claim_next` reason stays inside the caller's role, project, and team.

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

struct Board {
    engine: Engine,
    store: Arc<SqliteStore>,
}

fn board() -> Board {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(&store),
        Arc::<FakeClock>::clone(&clock),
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
    store
        .set_agent_domains("builder-laptop", &["default".into()])
        .unwrap();
    Board { engine, store }
}

fn join(board: &Board, team: &str, key: &str) -> String {
    board
        .engine
        .join(
            "builder-token",
            "test-harness",
            "claude-sonnet",
            None,
            team,
            "builder",
            key,
        )
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

fn record(id: &str, project: &str, cited: &serde_json::Value, domains: &[&str]) -> Record {
    Record {
        id: id.into(),
        project: project.into(),
        kind: "task".into(),
        status: "open".into(),
        fields_json: serde_json::json!({"title": "T", "criterion": "[test] x", "cited": cited})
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
        domains: domains.iter().map(|d| (*d).to_string()).collect(),
    }
}

fn step(id: &str, record_id: &str, team: &str, state: &str) -> Step {
    Step {
        id: id.into(),
        run_id: "run-1".into(),
        record_id: record_id.into(),
        flow_index: 0,
        name: "builder.implement".into(),
        role: "builder".into(),
        team: team.into(),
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

fn reason(board: &Board, session: &str, key: &str) -> String {
    board
        .engine
        .claim_next(session, None, key)
        .unwrap()
        .json_field("reason")
        .as_str()
        .unwrap()
        .to_string()
}

fn blocked_reason() -> String {
    let blocked = board();
    let mut spec = record("default#spec", "default", &serde_json::json!([]), &[]);
    spec.kind = "spec_row".into();
    spec.status = "draft".into();
    spec.workflow = None;
    blocked.store.create_record(&spec).unwrap();
    blocked
        .store
        .create_record(&record(
            "default#task",
            "default",
            &serde_json::json!(["default#spec"]),
            &[],
        ))
        .unwrap();
    blocked
        .store
        .create_step(&step(
            "step-blocked",
            "default#task",
            "implementation",
            "queued",
        ))
        .unwrap();
    let session = join(&blocked, "implementation", "join-blocked");
    reason(&blocked, &session, "blocked")
}

fn other_team_reason() -> String {
    let other_team = board();
    other_team
        .store
        .create_record(&record(
            "default#task",
            "default",
            &serde_json::json!([]),
            &[],
        ))
        .unwrap();
    other_team
        .store
        .create_step(&step("step-product", "default#task", "product", "queued"))
        .unwrap();
    let session = join(&other_team, "implementation", "join-team");
    reason(&other_team, &session, "team")
}

fn gate_reason() -> String {
    let gate = board();
    gate.store
        .create_record(&record(
            "default#task",
            "default",
            &serde_json::json!([]),
            &[],
        ))
        .unwrap();
    gate.store
        .create_step(&step(
            "step-gate",
            "default#task",
            "implementation",
            "awaiting_approval",
        ))
        .unwrap();
    let session = join(&gate, "implementation", "join-gate");
    reason(&gate, &session, "gate")
}

fn foreign_reason() -> String {
    let foreign = board();
    let mut foreign_spec = record("other#spec", "other", &serde_json::json!([]), &[]);
    foreign_spec.kind = "spec_row".into();
    foreign_spec.status = "draft".into();
    foreign.store.create_record(&foreign_spec).unwrap();
    foreign
        .store
        .create_record(&record(
            "other#task",
            "other",
            &serde_json::json!(["other#spec"]),
            &[],
        ))
        .unwrap();
    foreign
        .store
        .create_step(&step(
            "step-other-project",
            "other#task",
            "implementation",
            "queued",
        ))
        .unwrap();
    foreign
        .store
        .create_record(&record(
            "default#hidden",
            "default",
            &serde_json::json!([]),
            &["hidden"],
        ))
        .unwrap();
    foreign
        .store
        .create_step(&step(
            "step-hidden",
            "default#hidden",
            "implementation",
            "queued",
        ))
        .unwrap();
    let session = join(&foreign, "implementation", "join-foreign");
    reason(&foreign, &session, "foreign")
}

#[test]
fn claim_next_reason_stays_inside_the_token_scope() {
    let empty = board();
    let session = join(&empty, "implementation", "join-empty");
    assert_eq!(reason(&empty, &session, "empty"), "no_work");
    assert_eq!(blocked_reason(), "blocked_by:spec_rows_approved");
    assert_eq!(other_team_reason(), "no_team_match");
    assert_eq!(gate_reason(), "awaiting_human_gate");
    assert_eq!(foreign_reason(), "no_work");
}
