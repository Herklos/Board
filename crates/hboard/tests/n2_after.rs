#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! N2: ordering between records via the `after` field.

use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Arc;

fn repo_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn fixture() -> (Engine, Arc<SqliteStore>) {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let engine = Engine::new(
        store.clone(),
        clock,
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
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
            })
            .unwrap();
    }
    (engine, store)
}

fn join(engine: &Engine, token: &str, model: &str, role: &str, key: &str) -> String {
    engine
        .join(token, "test", model, None, "implementation", role, key)
        .unwrap()["session_id"]
        .as_str()
        .unwrap()
        .to_string()
}

const EV_OK: &str = r#"{"check":"cargo test","exit_code":0}"#;

#[test]
fn after_blocks_until_predecessor_done() {
    let (engine, _store) = fixture();
    let a = engine
        .file_record(
            "task",
            "coding-task",
            "A",
            "[test] a",
            &[],
            "default#src",
            "fa",
        )
        .unwrap()["record_id"]
        .as_str()
        .unwrap()
        .to_string();
    let b = engine
        .file_record_with_after(
            "task",
            "coding-task",
            "B",
            "[test] b",
            &[],
            "default#src",
            std::slice::from_ref(&a),
            "fb",
        )
        .unwrap()["record_id"]
        .as_str()
        .unwrap()
        .to_string();

    let bs = join(&engine, "b-tok", "claude-sonnet", "builder", "j1");
    // Unscoped claim picks A (B is after_pending), never B.
    let c = engine.claim_next(&bs, None, "c1").unwrap();
    assert_eq!(c["record_id"], a, "claim should pick A: {}", c);
    let step_a = c["step_id"].as_str().unwrap().to_string();
    // Scoped claim on B is refused with after_pending while A's run is not done.
    let e = engine.claim_next(&bs, Some(&b), "c2").unwrap_err();
    assert!(
        format!("{:?}", e).contains("after_pending"),
        "expected after_pending, got {:?}",
        e
    );

    // Finish A with the same builder session: submit, reviewer accepts.
    engine.submit(&bs, &step_a, "aaa111", EV_OK, "sb").unwrap();
    let r = join(&engine, "r-tok", "gpt-5", "reviewer", "jr");
    let c2 = engine.claim_next(&r, Some(&a), "cr").unwrap();
    engine
        .verify(
            &r,
            c2["step_id"].as_str().unwrap(),
            "accept",
            Some("lgtm"),
            None,
            None,
            "vr",
        )
        .unwrap();
    let ra = engine.store.get_record(&a).unwrap();
    assert_eq!(ra.status, "done", "A done: {}", ra.status);

    // Now B is claimable.
    let c3 = engine.claim_next(&bs, Some(&b), "c3").unwrap();
    assert_eq!(c3["record_id"], b, "B claimable after A done: {}", c3);
    assert!(c3["step_id"].is_string());
}

#[test]
fn after_unknown_id_refused() {
    let (engine, _store) = fixture();
    let res = engine.file_record_with_after(
        "task",
        "coding-task",
        "X",
        "[test] x",
        &[],
        "default#src",
        &["default#nope".to_string()],
        "fx",
    );
    let e = res.unwrap_err();
    assert!(
        format!("{:?}", e).contains("unknown_after"),
        "expected unknown_after, got {:?}",
        e
    );
}

#[test]
fn after_cycle_refused() {
    let (engine, _store) = fixture();
    let items = serde_json::json!([
        {"kind": "task", "title": "A", "criterion": "[test] a", "workflow": "coding-task", "after": [1]},
        {"kind": "task", "title": "B", "criterion": "[test] b", "workflow": "coding-task", "after": [0]}
    ]);
    let res = engine.file_items(items.as_array().unwrap(), "batch1");
    let e = res.unwrap_err();
    assert!(
        format!("{:?}", e).contains("after_cycle"),
        "expected after_cycle, got {:?}",
        e
    );
}

#[test]
fn file_items_after_by_index() {
    let (engine, store) = fixture();
    let items = serde_json::json!([
        {"kind": "task", "title": "A", "criterion": "[test] a", "workflow": "coding-task"},
        {"kind": "task", "title": "B", "criterion": "[test] b", "workflow": "coding-task", "after": [0]}
    ]);
    let r = engine
        .file_items(items.as_array().unwrap(), "batch2")
        .unwrap();
    let ids: Vec<String> = r["record_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids.len(), 2);
    // The index was turned into the first item's record id.
    let b_rec = store.get_record(&ids[1]).unwrap();
    let f: serde_json::Value = serde_json::from_str(&b_rec.fields_json).unwrap();
    assert_eq!(f["after"].as_array().unwrap()[0].as_str().unwrap(), ids[0]);

    // Ordering holds: claim picks the first item's step; the second's record
    // is not claimable.
    let bs = join(&engine, "b-tok", "claude-sonnet", "builder", "j1");
    let c = engine.claim_next(&bs, None, "c1").unwrap();
    assert_eq!(c["record_id"], ids[0]);
    let e = engine.claim_next(&bs, Some(&ids[1]), "c2").unwrap_err();
    assert!(format!("{:?}", e).contains("after_pending"), "{:?}", e);
}

#[test]
fn failed_predecessor_holds_successor() {
    let (engine, store) = fixture();
    let a = engine
        .file_record(
            "task",
            "coding-task",
            "A",
            "[test] a",
            &[],
            "default#src",
            "fa",
        )
        .unwrap()["record_id"]
        .as_str()
        .unwrap()
        .to_string();
    let b = engine
        .file_record_with_after(
            "task",
            "coding-task",
            "B",
            "[test] b",
            &[],
            "default#src",
            std::slice::from_ref(&a),
            "fb",
        )
        .unwrap()["record_id"]
        .as_str()
        .unwrap()
        .to_string();
    // The predecessor ends withdrawn (same path as failed: the successor gets
    // a hold with reason predecessor_failed:<id>).
    engine.withdraw(&a, "owner decision", "w1").unwrap();
    let hold = store.get_hold(&b).unwrap().expect("successor must be held");
    assert_eq!(hold.reason, format!("predecessor_failed:{}", a));
    // And it shows in the holds list (the needs-you source).
    let holds = store.list_holds().unwrap();
    assert!(holds.iter().any(|h| h.target == b));
    // B is not claimable while held (hold skip takes precedence).
    let bs = join(&engine, "b-tok", "claude-sonnet", "builder", "j1");
    let res = engine.claim_next(&bs, Some(&b), "c1");
    match res {
        Ok(c) => assert!(
            c["step_id"].is_null(),
            "held successor not claimable: {}",
            c
        ),
        Err(e) => assert!(format!("{:?}", e).contains("after_pending"), "{:?}", e),
    }
}
