#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! C5: guards are evaluated from the table (D9), the verification stage is not
//! a second step row (D4), independence uses the actual submitter (D5), loops
//! are counted from verdicts (D6), `on_exhausted` human/fail (D7).

use hboard::JsonField;
use hboard_core::config::workflows::{
    BoardConfig, FlowEntry, Role, RolesFile, StepEntry, WorkflowFile,
};
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::guards::{self, ALL_GUARDS};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Record, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

struct F {
    engine: Engine,
    store: Arc<SqliteStore>,
}

fn fixture() -> F {
    fixture_with(&repo_root().join("examples/hboard"))
}

fn fixture_with(dir: &std::path::Path) -> F {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(dir).unwrap();
    let cfg = EngineConfig {
        board,
        project: "default".into(),
        ..EngineConfig::default()
    };
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        clock,
        cfg,
    );
    for (id, role, token) in [
        ("b-lap", "builder", "b-tok"),
        ("r-lap", "reviewer", "r-tok"),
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
        store
            .set_agent_domains(
                id,
                std::slice::from_ref(&engine.config.board.domains.default_domain),
            )
            .unwrap();
    }
    F { engine, store }
}

fn join(f: &F, token: &str, model: &str, role: &str, key: &str) -> String {
    f.engine
        .join(token, "t", model, None, "implementation", role, key)
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

fn task_record(id: &str) -> Record {
    Record {
        id: id.into(),
        project: "default".into(),
        kind: "task".into(),
        status: "open".into(),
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
        domains: Vec::new(),
    }
}

const EV_OK: &str = r#"{"check":"cargo test","exit_code":0}"#;

/// File a task through the real coding-task workflow and return (record, run, step).
fn file_task(f: &F) -> (String, String, String) {
    let r = f
        .engine
        .file_record(
            "task",
            "coding-task",
            "T",
            "[test] x",
            &[],
            "default#src",
            "f1",
        )
        .unwrap();
    (
        r.json_field("record_id").as_str().unwrap().to_string(),
        r.json_field("run_id").as_str().unwrap().to_string(),
        r.json_field("step_id").as_str().unwrap().to_string(),
    )
}

#[test]
#[expect(
    clippy::many_single_char_names,
    reason = "the scenario uses one-letter record ids"
)]
fn coding_task_end_to_end() {
    let f = fixture();
    let (rec_id, run_id, step_id) = file_task(&f);
    // Only one step row exists: reviewer.verify is the verification stage (D4).
    let queued = f
        .store
        .list_queued_steps("default", "builder", "implementation")
        .unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued.first().expect("in range").name, "builder.implement");

    let b = join(&f, "b-tok", "claude-sonnet", "builder", "j1");
    let claim = f.engine.claim_next(&b, Some(&rec_id), "c1").unwrap();
    assert_eq!(*claim.json_field("step_id"), step_id);
    let s = f
        .engine
        .submit(&b, &step_id, "abc123", EV_OK, "s1")
        .unwrap();
    assert_eq!(s.json_field("state"), "verifying");

    // The reviewer claims the verifying step through claim_next (D4).
    let r = join(&f, "r-tok", "gpt-5", "reviewer", "j2");
    let claim = f.engine.claim_next(&r, Some(&rec_id), "c2").unwrap();
    assert_eq!(*claim.json_field("step_id"), step_id);
    assert_eq!(claim.json_field("state"), "verifying");
    let v = f
        .engine
        .verify(&r, &step_id, "accept", Some("looks good"), None, None, "v1")
        .unwrap();
    assert_eq!(v.json_field("state"), "accepted");
    // The run is done and the record status was updated.
    assert_eq!(f.store.get_run(&run_id).unwrap().state, "done");
    assert_eq!(f.store.get_record(&rec_id).unwrap().status, "done");
}

fn loop_roles() -> RolesFile {
    let mut roles = RolesFile::default();
    roles.roles.insert(
        "builder".into(),
        Role {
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
            check: Some("cargo test".into()),
            worktree_glob: None,
            work_loop: None,
        },
    );
    roles.roles.insert(
        "reviewer".into(),
        Role {
            class: None,
            title: None,
            description: None,
            skill: "verify".into(),
            tools: vec![],
            reads: vec![],
            writes: vec![],
            worktree: false,
            independent_of: Some("builder".into()),
            harness: None,
            machine: None,
            check: None,
            worktree_glob: None,
            work_loop: None,
        },
    );
    roles
}

#[test]
fn loop_limit_then_fail() {
    // A workflow with on_exhausted: fail: step failed, run failed, record failed.
    let roles = loop_roles();
    let wf = WorkflowFile {
        name: "wf-fail".into(),
        applies_to: "task".into(),
        trigger: "created".into(),
        flow: vec![
            FlowEntry::Step(StepEntry {
                step: "builder.impl".into(),
                requires: vec![],
                on_reject: None,
                max_loops: 3,
                on_exhausted: None,
                timeout: None,
                uses: None,
            }),
            FlowEntry::Step(StepEntry {
                step: "reviewer.verify".into(),
                requires: vec![],
                on_reject: Some("builder.impl".into()),
                max_loops: 2,
                on_exhausted: Some("fail".into()),
                timeout: None,
                uses: None,
            }),
        ],
    };
    let dir = std::env::temp_dir().join(format!("hboard-c5-fail-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("workflows")).unwrap();
    std::fs::write(
        dir.join("roles.yaml"),
        serde_yaml::to_string(&roles).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("workflows/wf-fail.yaml"),
        serde_yaml::to_string(&wf).unwrap(),
    )
    .unwrap();
    let f = fixture_with(&dir);
    let _ = std::fs::remove_dir_all(&dir);

    f.store.create_record(&task_record("default#1")).unwrap();
    let run = f.engine.start_run("default#1", "wf-fail", "sr").unwrap();
    let step_id = run.json_field("step_id").as_str().unwrap().to_string();
    let run_id = run.json_field("run_id").as_str().unwrap().to_string();
    let b = join(&f, "b-tok", "claude-sonnet", "builder", "j1");
    f.engine.claim_next(&b, None, "c0").unwrap();
    f.engine.submit(&b, &step_id, "c0", EV_OK, "s0").unwrap();
    let r = join(&f, "r-tok", "gpt-5", "reviewer", "j2");
    for i in 0..2 {
        let clause = format!("[test] c{i}");
        f.engine
            .verify(
                &r,
                &step_id,
                "reject",
                None,
                None,
                Some(&clause),
                &format!("v{i}"),
            )
            .unwrap();
        if i == 0 {
            f.engine.claim_next(&b, None, "c1").unwrap();
            f.engine.submit(&b, &step_id, "c1", EV_OK, "s1").unwrap();
        }
    }
    assert_eq!(f.store.get_step(&step_id).unwrap().state, "failed");
    assert_eq!(f.store.get_run(&run_id).unwrap().state, "failed");
    assert_eq!(f.store.get_record("default#1").unwrap().status, "failed");
}

#[test]
fn loop_base_resets_after_release() {
    let f = fixture();
    let (rec_id, run_id, step_id) = file_task(&f);
    let b = join(&f, "b-tok", "claude-sonnet", "builder", "j1");
    f.engine.claim_next(&b, Some(&rec_id), "c0").unwrap();
    f.engine.submit(&b, &step_id, "c0", EV_OK, "s0").unwrap();
    let r = join(&f, "r-tok", "gpt-5", "reviewer", "j2");
    // Three rejects with distinct clauses: loop_exhausted hold at max_loops 3.
    for i in 0..3 {
        let clause = format!("[test] c{i}");
        f.engine
            .verify(
                &r,
                &step_id,
                "reject",
                None,
                None,
                Some(&clause),
                &format!("v{i}"),
            )
            .unwrap();
        if i < 2 {
            f.engine
                .claim_next(&b, Some(&rec_id), &format!("c{}", i + 1))
                .unwrap();
            f.engine
                .submit(
                    &b,
                    &step_id,
                    &format!("c{}", i + 1),
                    EV_OK,
                    &format!("s{}", i + 1),
                )
                .unwrap();
        }
    }
    let hold = f.store.get_hold(&rec_id).unwrap().expect("hold");
    assert!(hold.reason.starts_with("loop_exhausted:"));
    assert_eq!(f.store.get_run(&run_id).unwrap().state, "held");
    // Release: loop_base becomes the current reject count (3).
    f.engine.release(&rec_id, "rel1").unwrap();
    assert!(f.store.get_hold(&rec_id).unwrap().is_none());
    let st = f.store.get_step(&step_id).unwrap();
    let payload: serde_json::Value =
        serde_json::from_str(st.payload_json.as_ref().unwrap()).unwrap();
    assert_eq!(payload.json_field("loop_base"), 3);
    assert_eq!(f.store.get_run(&run_id).unwrap().state, "running");
    // Two more rejects: count 5 - base 3 = 2 < 3, no new hold.
    f.engine.claim_next(&b, Some(&rec_id), "c10").unwrap();
    f.engine.submit(&b, &step_id, "c10", EV_OK, "s10").unwrap();
    for i in 3..5 {
        let clause = format!("[test] c{i}");
        f.engine
            .verify(
                &r,
                &step_id,
                "reject",
                None,
                None,
                Some(&clause),
                &format!("v{i}"),
            )
            .unwrap();
        if i == 3 {
            f.engine.claim_next(&b, Some(&rec_id), "c11").unwrap();
            f.engine.submit(&b, &step_id, "c11", EV_OK, "s11").unwrap();
        }
    }
    assert!(f.store.get_hold(&rec_id).unwrap().is_none());
    assert_eq!(f.store.get_step(&step_id).unwrap().state, "queued");
    // The third fresh reject (count 6 - base 3 = 3) exhausts again.
    f.engine.claim_next(&b, Some(&rec_id), "c12").unwrap();
    f.engine.submit(&b, &step_id, "c12", EV_OK, "s12").unwrap();
    f.engine
        .verify(&r, &step_id, "reject", None, None, Some("[test] c5"), "v5")
        .unwrap();
    let hold = f.store.get_hold(&rec_id).unwrap().expect("hold again");
    assert!(hold.reason.starts_with("loop_exhausted:"));
}

#[test]
fn tests_pass_refuses_submit_without_passing_evidence() {
    let f = fixture();
    let (rec_id, _run_id, step_id) = file_task(&f);
    let b = join(&f, "b-tok", "claude-sonnet", "builder", "j1");
    f.engine.claim_next(&b, Some(&rec_id), "c1").unwrap();
    // Free text: refused, no state change.
    let e = f
        .engine
        .submit(&b, &step_id, "abc123", "ok it passes", "s1")
        .unwrap_err();
    let te = match e {
        hboard_core::engine::machine::EngineError::Tool(t) => t,
        other @ hboard_core::engine::machine::EngineError::Store(_) => {
            panic!("expected tool error, got {other:?}")
        }
    };
    assert_eq!(te.code, "tests_not_passing");
    assert_eq!(f.store.get_step(&step_id).unwrap().state, "leased");
    // Wrong check command: refused.
    let e = f
        .engine
        .submit(
            &b,
            &step_id,
            "abc123",
            r#"{"check":"make","exit_code":0}"#,
            "s2",
        )
        .unwrap_err();
    assert!(matches!(
        e,
        hboard_core::engine::machine::EngineError::Tool(ref t) if t.code == "tests_not_passing"
    ));
    // exit_code != 0: refused.
    let e = f
        .engine
        .submit(
            &b,
            &step_id,
            "abc123",
            r#"{"check":"cargo test","exit_code":1}"#,
            "s3",
        )
        .unwrap_err();
    assert!(matches!(
        e,
        hboard_core::engine::machine::EngineError::Tool(ref t) if t.code == "tests_not_passing"
    ));
    // No submit event was consumed by the failed calls.
    let events = f.store.list_events_since("default", 0).unwrap();
    assert!(events
        .iter()
        .all(|e| e.kind != "submit" || e.idempotency_key.is_none()));
    // The passing evidence is accepted.
    let s = f
        .engine
        .submit(&b, &step_id, "abc123", EV_OK, "s4")
        .unwrap();
    assert_eq!(s.json_field("state"), "verifying");
}

#[test]
fn same_family_verifier_refused_by_actual_submitter() {
    let f = fixture();
    let (rec_id, _run_id, step_id) = file_task(&f);
    let b = join(&f, "b-tok", "claude-sonnet", "builder", "j1");
    f.engine.claim_next(&b, Some(&rec_id), "c1").unwrap();
    f.engine
        .submit(&b, &step_id, "abc123", EV_OK, "s1")
        .unwrap();
    // A reviewer of the same family as the actual submitter is refused (D5).
    let r_same = join(&f, "r-tok", "claude-opus", "reviewer", "j2");
    let e = f
        .engine
        .verify(&r_same, &step_id, "accept", None, None, None, "v1")
        .unwrap_err();
    assert!(matches!(
        e,
        hboard_core::engine::machine::EngineError::Tool(ref t) if t.code == "same_family"
    ));
    // A different family can verify.
    let r_ok = join(&f, "r-tok", "gpt-5", "reviewer", "j3");
    let v = f
        .engine
        .verify(&r_ok, &step_id, "accept", None, None, None, "v2")
        .unwrap();
    assert_eq!(v.json_field("state"), "accepted");
}

#[test]
fn all_guards_have_an_evaluator() {
    // D9: adding a name to ALL_GUARDS without an arm in evaluate() fails here.
    let store = SqliteStore::in_memory().unwrap();
    for g in ALL_GUARDS {
        let ctx = guards::GuardCtx::empty(&store, "default");
        match guards::evaluate(g, &ctx) {
            Ok(()) => {}
            Err(f) => assert_ne!(
                f.code, "unknown_guard",
                "guard '{g}' has no evaluator in guards::evaluate"
            ),
        }
    }
}
