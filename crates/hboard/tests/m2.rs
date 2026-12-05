#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! M2 acceptance tests (section 19).

use hboard::api::server::summary_hash;
use hboard::web::escape_html;
use hboard::JsonField;
use hboard_core::config::validator;
use hboard_core::config::workflows::BoardConfig;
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
    let rec = Record {
        id: "default#spec1".into(),
        project: "default".into(),
        kind: "spec_row".into(),
        status: "draft".into(),
        fields_json:
            serde_json::json!({ "title": "Spec row", "criterion": "[test] ok", "cited": [] })
                .to_string(),
        links_json: "[]".into(),
        team: Some("product".into()),
        workflow: Some("spec-change".into()),
        run_id: Some("run-s".into()),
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
            id: "step-draft".into(),
            run_id: "run-s".into(),
            record_id: "default#spec1".into(),
            flow_index: 0,
            name: String::new(),
            role: "planner".into(),
            team: "product".into(),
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

#[test]
fn approval_flow_via_engine() {
    let (engine, store, clock) = fixture();
    let sid = engine
        .join(
            "planner-token",
            "test",
            "claude-sonnet",
            None,
            "product",
            "planner",
            "j1",
        )
        .unwrap();
    let sid = sid.json_field("session_id").as_str().unwrap().to_string();
    let claim = engine.claim_next(&sid, None, "c1").unwrap();
    let step_id = claim.json_field("step_id").as_str().unwrap().to_string();
    let appr = engine
        .request_approval(&sid, &step_id, "Please approve this spec row", "a1")
        .unwrap();
    assert_eq!(appr.json_field("state"), "awaiting_approval");
    let appr_id = appr.json_field("approval_id").as_str().unwrap();
    clock.advance(60);
    assert_eq!(
        store.get_approval(appr_id).unwrap().created_at.as_deref(),
        Some("2023-11-14T22:13:20Z")
    );
}

#[test]
fn summary_hash_matches() {
    assert_eq!(summary_hash("hello"), {
        let mut h = Sha256::new();
        h.update(b"hello");
        hex::encode(h.finalize())
    });
}

#[test]
fn html_is_escaped() {
    let out = escape_html("<script>alert('x')</script>");
    assert!(!out.contains("<script>"));
    assert!(out.contains("&lt;script&gt;"));
}

#[test]
fn examples_validate() {
    let dir =
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("examples/hboard");
    let problems = validator::validate_dir(&dir).unwrap();
    assert!(
        problems.is_empty(),
        "example config has problems: {problems:?}"
    );
}

#[test]
fn validator_rejects_unknown_role() {
    let mut cfg = BoardConfig::default();
    cfg.roles.roles.insert(
        "builder".into(),
        hboard_core::config::workflows::Role {
            class: None,
            title: None,
            description: None,
            skill: "build".into(),
            tools: vec![],
            reads: vec![],
            writes: vec![],
            worktree: false,
            independent_of: None,
            harness: None,
            machine: None,
            check: None,
            worktree_glob: None,
            work_loop: None,
        },
    );
    cfg.workflows
        .push(hboard_core::config::workflows::WorkflowFile {
            name: "w".into(),
            applies_to: "task".into(),
            trigger: "created".into(),
            flow: vec![hboard_core::config::workflows::FlowEntry::Step(
                hboard_core::config::workflows::StepEntry {
                    step: "ghost.do".into(),
                    requires: vec![],
                    on_reject: None,
                    max_loops: 3,
                    on_exhausted: None,
                    timeout: None,
                    uses: None,
                },
            )],
        });
    let problems = validator::validate(&cfg);
    assert!(problems.iter().any(|p| p.message.contains("unknown role")));
}

#[test]
fn validator_rejects_unknown_guard() {
    let mut cfg = BoardConfig::default();
    cfg.roles.roles.insert(
        "builder".into(),
        hboard_core::config::workflows::Role {
            class: None,
            title: None,
            description: None,
            skill: "build".into(),
            tools: vec![],
            reads: vec![],
            writes: vec![],
            worktree: false,
            independent_of: None,
            harness: None,
            machine: None,
            check: None,
            worktree_glob: None,
            work_loop: None,
        },
    );
    cfg.workflows
        .push(hboard_core::config::workflows::WorkflowFile {
            name: "w".into(),
            applies_to: "task".into(),
            trigger: "created".into(),
            flow: vec![hboard_core::config::workflows::FlowEntry::Step(
                hboard_core::config::workflows::StepEntry {
                    step: "builder.do".into(),
                    requires: vec!["magic_guard".into()],
                    on_reject: None,
                    max_loops: 3,
                    on_exhausted: None,
                    timeout: None,
                    uses: None,
                },
            )],
        });
    let problems = validator::validate(&cfg);
    assert!(problems.iter().any(|p| p.message.contains("unknown guard")));
}

#[test]
fn validator_rejects_unbounded_loop() {
    let mut cfg = BoardConfig::default();
    cfg.roles.roles.insert(
        "builder".into(),
        hboard_core::config::workflows::Role {
            class: None,
            title: None,
            description: None,
            skill: "build".into(),
            tools: vec![],
            reads: vec![],
            writes: vec![],
            worktree: false,
            independent_of: None,
            harness: None,
            machine: None,
            check: None,
            worktree_glob: None,
            work_loop: None,
        },
    );
    cfg.workflows
        .push(hboard_core::config::workflows::WorkflowFile {
            name: "w".into(),
            applies_to: "task".into(),
            trigger: "created".into(),
            flow: vec![
                hboard_core::config::workflows::FlowEntry::Step(
                    hboard_core::config::workflows::StepEntry {
                        step: "builder.a".into(),
                        requires: vec![],
                        on_reject: Some("builder.b".into()),
                        max_loops: 3,
                        on_exhausted: None,
                        timeout: None,
                        uses: None,
                    },
                ),
                hboard_core::config::workflows::FlowEntry::Step(
                    hboard_core::config::workflows::StepEntry {
                        step: "builder.b".into(),
                        requires: vec![],
                        on_reject: None,
                        max_loops: 3,
                        on_exhausted: None,
                        timeout: None,
                        uses: None,
                    },
                ),
            ],
        });
    let problems = validator::validate(&cfg);
    assert!(problems
        .iter()
        .any(|p| p.message.contains("unbounded loop")));
}
