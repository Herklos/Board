#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! C4: runs pinned to workflow snapshots, steps created from the flow,
//! schedules firing through `start_run`.

use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Record, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

struct F {
    engine: Engine,
    store: Arc<SqliteStore>,
    clock: Arc<FakeClock>,
}

fn fixture() -> F {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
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
            id: "planner-laptop".into(),
            role: "planner".into(),
            machine: "laptop".into(),
            token_hash: hash_token("planner-token"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    F {
        engine,
        store,
        clock,
    }
}

fn rec(id: &str, kind: &str, team: &str) -> Record {
    Record {
        id: id.into(),
        project: "default".into(),
        kind: kind.into(),
        status: "open".into(),
        fields_json: serde_json::json!({"title": id, "criterion": "[test] x", "cited": []})
            .to_string(),
        links_json: "[]".into(),
        team: Some(team.into()),
        workflow: None,
        run_id: None,
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "2026-11-30T00:00:00Z".into(),
        updated_at: "2026-11-30T00:00:00Z".into(),
        domains: Vec::new(),
    }
}

#[test]
fn run_has_snapshot_and_hash_and_first_step_from_flow() {
    let f = fixture();
    f.store
        .create_record(&rec("default#1", "task", "implementation"))
        .unwrap();
    let r = f
        .engine
        .start_run("default#1", "coding-task", "k1")
        .unwrap();
    let run_id = r.json_field("run_id").as_str().unwrap().to_string();
    let run = f.store.get_run(&run_id).unwrap();
    assert!(
        !run.yaml_snapshot.is_empty(),
        "snapshot must be written (K8)"
    );
    let mut h = Sha256::new();
    h.update(run.yaml_snapshot.as_bytes());
    assert_eq!(
        run.yaml_hash,
        hex::encode(h.finalize()),
        "hash matches snapshot"
    );
    assert!(run.yaml_snapshot.contains("coding-task"));
    let step = f
        .store
        .get_step(r.json_field("step_id").as_str().unwrap())
        .unwrap();
    assert_eq!(step.flow_index, 0);
    assert_eq!(
        step.name, "builder.implement",
        "step name from flow entry (D3)"
    );
    assert_eq!(step.role, "builder");
    assert_eq!(step.team, "implementation", "team from teams.yaml");
    assert_eq!(step.max_attempts, 3, "max_attempts from max_loops");
    let rec2 = f.store.get_record("default#1").unwrap();
    assert_eq!(rec2.run_id.as_deref(), Some(run_id.as_str()));
}

#[test]
fn snapshot_is_pinned_not_live() {
    let f = fixture();
    f.store
        .create_record(&rec("default#1", "task", "implementation"))
        .unwrap();
    let r = f
        .engine
        .start_run("default#1", "coding-task", "k1")
        .unwrap();
    let run = f
        .store
        .get_run(r.json_field("run_id").as_str().unwrap())
        .unwrap();
    // The snapshot stored at start is the canonical workflow JSON; later
    // engine calls execute from Run.yaml_snapshot, never the live config.
    let snap: serde_json::Value = serde_json::from_str(&run.yaml_snapshot).unwrap();
    assert_eq!(snap.json_field("name").as_str().unwrap(), "coding-task");
    assert!(snap.json_field("flow").as_array().unwrap().len() >= 2);
}

#[test]
fn unknown_workflow_and_kind_mismatch_errors() {
    let f = fixture();
    f.store
        .create_record(&rec("default#1", "task", "implementation"))
        .unwrap();
    let e = f.engine.start_run("default#1", "nosuch", "k").unwrap_err();
    assert!(
        matches!(e, hboard_core::engine::machine::EngineError::Tool(ref t) if t.code == "unknown_workflow")
    );
    let e = f
        .engine
        .start_run("default#1", "roadmap-planning", "k2")
        .unwrap_err();
    assert!(
        matches!(e, hboard_core::engine::machine::EngineError::Tool(ref t) if t.code == "workflow_kind_mismatch")
    );
}

#[test]
fn file_record_without_workflow_picks_unique_created_trigger() {
    let f = fixture();
    f.store
        .create_record(&rec("default#src", "task", "implementation"))
        .unwrap();
    let r = f
        .engine
        .file_record("task", "", "A task", "[test] x", &[], "default#src", "kf")
        .unwrap();
    assert_eq!(r.json_field("workflow").as_str().unwrap(), "coding-task");
    // A kind with no created workflow of that team is ambiguous_workflow.
    let e = f
        .engine
        .file_record("spec_row", "", "s", "c", &[], "default#src", "kf2")
        .unwrap_err();
    assert!(
        matches!(e, hboard_core::engine::machine::EngineError::Tool(ref t) if t.code == "ambiguous_workflow")
    );
}

#[test]
fn schedule_fire_creates_step_for_planner_and_skips_without_record() {
    let f = fixture();
    // roadmap-review is the schedule-triggered workflow (trigger: schedule: ...).
    let wf = f
        .engine
        .config
        .board
        .workflows
        .iter()
        .find(|w| w.trigger.starts_with("schedule: "))
        .expect("examples have a schedule workflow")
        .name
        .clone();
    f.engine.ensure_schedules().unwrap();
    // No open record of kind roadmap_phase yet: fire logs schedule_skipped.
    let scheds = f.store.list_due_schedules("9999-12-31T00:00:00Z").unwrap();
    assert!(scheds.iter().any(|s| s.workflow == wf));
    f.clock.advance(10 * 365 * 24 * 3600); // far future: all due
    let r = f.engine.tick().unwrap();
    assert!(r.json_field("schedules_fired").as_i64().unwrap() >= 1);
    let skipped = f
        .store
        .list_events_since("default", 0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == "schedule_skipped")
        .count();
    assert_eq!(skipped, 1, "no usable record -> schedule_skipped");
    // Now file a roadmap_phase and fire again: a planner step appears.
    f.store
        .create_record(&rec("default#phase", "roadmap_phase", "product"))
        .unwrap();
    f.clock.advance(10 * 365 * 24 * 3600);
    f.engine.tick().unwrap();
    let steps = f.store.list_steps_by_state("default", "queued").unwrap();
    assert!(
        steps
            .iter()
            .any(|s| s.role == "planner" && s.record_id == "default#phase"),
        "roadmap-review fire creates a planner step on the phase record"
    );
}
