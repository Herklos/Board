#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! M5 acceptance tests (section 19): typed thread, rules, sentinels.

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

fn fixture() -> (Engine, Arc<SqliteStore>) {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        clock,
        EngineConfig::default(),
    );
    store
        .create_agent(&Agent {
            id: "r-lap".into(),
            role: "reviewer".into(),
            machine: "laptop".into(),
            token_hash: hash_token("r-tok"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store
        .create_agent(&Agent {
            id: "b-lap".into(),
            role: "builder".into(),
            machine: "laptop".into(),
            token_hash: hash_token("b-tok"),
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
    (engine, store)
}

fn join(engine: &Engine, token: &str, model: &str, role: &str, key: &str) -> String {
    engine
        .join(token, "test", model, None, "implementation", role, key)
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn reject_can_cite_rule_id() {
    let (engine, _store) = fixture();
    let b = join(&engine, "b-tok", "claude-sonnet", "builder", "j1");
    engine.claim_next(&b, None, "c1").unwrap();
    engine.submit(&b, "step-1", "abc", "ok", "s1").unwrap();
    let r = join(&engine, "r-tok", "gpt-5", "reviewer", "j2");
    // REJECT citing a rule id as the failing clause.
    let v = engine
        .verify(
            &r,
            "step-1",
            "reject",
            Some("violates rule"),
            Some("BEHAVIOR_MISMATCH"),
            Some("rule:no-unwrap"),
            "v1",
        )
        .unwrap();
    assert_eq!(v.json_field("state"), "queued");
    let verdicts = engine.store.list_verdicts_for_record("default#1").unwrap();
    assert_eq!(
        verdicts
            .first()
            .expect("in range")
            .failing_clause
            .as_deref(),
        Some("rule:no-unwrap")
    );
}

#[test]
fn failing_sentinel_files_exactly_one_open_record() {
    let (engine, store) = fixture();
    let r1 = engine
        .file_sentinel_failure("roadmap-review", "coverage 40%", "80%", "s1")
        .unwrap();
    assert_eq!(r1.json_field("attached"), false);
    let id1 = r1.json_field("record_id").as_str().unwrap().to_string();
    // Second failure attaches, does not file a second record.
    let r2 = engine
        .file_sentinel_failure("roadmap-review", "coverage 41%", "80%", "s2")
        .unwrap();
    assert_eq!(r2.json_field("attached"), true);
    assert_eq!(*r2.json_field("record_id"), id1);
    let open = store
        .list_records(&hboard_core::store::RecordFilter {
            kind: Some("task".into()),
            status: Some("open".into()),
            team: None,
            limit: None,
        })
        .unwrap();
    let sentinels: Vec<_> = open
        .iter()
        .filter(|r| r.fields_json.contains("sentinel_for"))
        .collect();
    assert_eq!(sentinels.len(), 1);
}

#[test]
fn add_fact_typed_thread() {
    let (engine, store) = fixture();
    let r = join(&engine, "r-tok", "gpt-5", "reviewer", "j1");
    let f1 = engine
        .add_fact(&r, "default#1", "root_cause", "missing test", None, "f1")
        .unwrap();
    let f2 = engine
        .add_fact(
            &r,
            "default#1",
            "note",
            "corrected",
            Some(f1.json_field("fact_id").as_str().unwrap()),
            "f2",
        )
        .unwrap();
    let facts = store.list_facts_for_record("default#1").unwrap();
    assert_eq!(facts.len(), 2);
    assert_eq!(
        facts.get(1).expect("in range").supersedes.as_deref(),
        Some(facts.first().expect("in range").id.as_str())
    );
    let _ = f2;
}

#[test]
fn add_fact_rejects_bad_kind() {
    let (engine, _store) = fixture();
    let r = join(&engine, "r-tok", "gpt-5", "reviewer", "j1");
    let res = engine.add_fact(&r, "default#1", "bogus", "x", None, "f1");
    res.unwrap_err();
}

// N1: the three required acceptance names. The older names above stay.

#[test]
fn reject_can_cite_a_rule_id() {
    let (engine, _store) = fixture();
    let b = join(&engine, "b-tok", "claude-sonnet", "builder", "j1");
    engine.claim_next(&b, None, "c1").unwrap();
    engine.submit(&b, "step-1", "abc", "ok", "s1").unwrap();
    let r = join(&engine, "r-tok", "gpt-5", "reviewer", "j2");
    let v = engine
        .verify(
            &r,
            "step-1",
            "reject",
            Some("violates rule"),
            Some("BEHAVIOR_MISMATCH"),
            Some("rule:no-unwrap"),
            "v1",
        )
        .unwrap();
    assert_eq!(v.json_field("state"), "queued");
    let verdicts = engine.store.list_verdicts_for_record("default#1").unwrap();
    assert_eq!(
        verdicts
            .first()
            .expect("in range")
            .failing_clause
            .as_deref(),
        Some("rule:no-unwrap")
    );
}

#[test]
fn failing_sentinel_files_exactly_one_open_item() {
    let (engine, store) = fixture();
    let r1 = engine
        .file_sentinel_failure("roadmap-review", "coverage 40%", "80%", "s1")
        .unwrap();
    let id1 = r1.json_field("record_id").as_str().unwrap().to_string();
    let r2 = engine
        .file_sentinel_failure("roadmap-review", "coverage 41%", "80%", "s2")
        .unwrap();
    assert_eq!(r2.json_field("attached"), true);
    assert_eq!(*r2.json_field("record_id"), id1);
    let open = store
        .list_records(&hboard_core::store::RecordFilter {
            kind: None,
            status: Some("open".into()),
            team: None,
            limit: None,
        })
        .unwrap();
    let sentinel_items: Vec<_> = open
        .iter()
        .filter(|r| r.fields_json.contains("sentinel_for"))
        .collect();
    assert_eq!(
        sentinel_items.len(),
        1,
        "exactly one open item per sentinel"
    );
}

#[test]
fn judgement_fact_only_from_holder_or_coordinator() {
    let (engine, store) = fixture();
    // A coordinator agent (the role m4.rs already uses).
    store
        .create_agent(&Agent {
            id: "c-lap".into(),
            role: "coordinator".into(),
            machine: "laptop".into(),
            token_hash: hash_token("c-tok"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    // Builder claims step-1: it is the lease holder of the record.
    let builder = join(&engine, "b-tok", "claude-sonnet", "builder", "j1");
    engine
        .claim_next(&builder, Some("default#1"), "c1")
        .unwrap();
    let step = store.get_step("step-1").unwrap();
    assert_eq!(step.lease_owner.as_deref(), Some(builder.as_str()));

    // Holder may write a judgement fact.
    let fact = engine
        .add_fact(
            &builder,
            "default#1",
            "judgement",
            "accept with note",
            None,
            "f1",
        )
        .unwrap();
    assert_eq!(fact.json_field("kind"), "judgement");

    // Reviewer is neither holder nor coordinator: refused with a typed error.
    let reviewer = join(&engine, "r-tok", "gpt-5", "reviewer", "j2");
    let res = engine.add_fact(
        &reviewer,
        "default#1",
        "judgement",
        "looks fine",
        None,
        "f2",
    );
    let err = res.unwrap_err();
    assert!(
        format!("{err:?}").contains("judgement_not_allowed"),
        "expected judgement_not_allowed, got: {err:?}"
    );

    // Coordinator may write a judgement fact.
    let coordinator = join(&engine, "c-tok", "gpt-5", "coordinator", "j3");
    let f3 = engine
        .add_fact(
            &coordinator,
            "default#1",
            "judgement",
            "coordinator judgement",
            None,
            "f3",
        )
        .unwrap();
    assert_eq!(f3.json_field("kind"), "judgement");

    // Other kinds are unaffected by the rule.
    let f4 = engine
        .add_fact(&reviewer, "default#1", "note", "reviewer note", None, "f4")
        .unwrap();
    assert_eq!(f4.json_field("kind"), "note");
}
