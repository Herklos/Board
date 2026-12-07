#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! N2: ordering between records via the `after` field.

use hboard::JsonField;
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
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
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
                memberships: None,
            })
            .unwrap();
        store.set_agent_domains(id, &["code".into()]).unwrap();
    }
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

const EV_OK: &str = r#"{"check":"cargo test","exit_code":0}"#;

#[test]
fn after_blocks_until_predecessor_done() {
    let (engine, _store) = fixture();
    let rec_a = engine
        .file_record(
            "task",
            "coding-task",
            "A",
            "[test] a",
            &[],
            "default#src",
            "fa",
        )
        .unwrap()
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();
    let rec_b = engine
        .file_record_with_after(
            "task",
            "coding-task",
            "B",
            "[test] b",
            &[],
            "default#src",
            std::slice::from_ref(&rec_a),
            "fb",
        )
        .unwrap()
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();

    let bs = join(&engine, "b-tok", "claude-sonnet", "builder", "j1");
    // Unscoped claim picks A (B is after_pending), never B.
    let claim_a = engine.claim_next(&bs, None, "c1").unwrap();
    assert_eq!(
        *claim_a.json_field("record_id"),
        rec_a,
        "claim should pick A: {claim_a}"
    );
    let step_a = claim_a.json_field("step_id").as_str().unwrap().to_string();
    // Scoped claim on B finds nothing and says why while A's run is not done (DN-371).
    let blocked = engine.claim_next(&bs, Some(&rec_b), "c2").unwrap();
    assert_eq!(*blocked.json_field("step_id"), serde_json::Value::Null);
    assert_eq!(
        *blocked.json_field("reason"),
        serde_json::json!("blocked_by:after_pending")
    );

    // Finish A with the same builder session: submit, reviewer accepts.
    engine.submit(&bs, &step_a, "aaa111", EV_OK, "sb").unwrap();
    let reviewer = join(&engine, "r-tok", "gpt-5", "reviewer", "jr");
    let c2 = engine.claim_next(&reviewer, Some(&rec_a), "cr").unwrap();
    engine
        .verify(
            &reviewer,
            c2.json_field("step_id").as_str().unwrap(),
            "accept",
            Some("lgtm"),
            None,
            None,
            "vr",
        )
        .unwrap();
    let ra = engine.store.get_record(&rec_a).unwrap();
    assert_eq!(ra.status, "done", "A done: {}", ra.status);

    // Now B is claimable.
    let c3 = engine.claim_next(&bs, Some(&rec_b), "c3").unwrap();
    assert_eq!(
        *c3.json_field("record_id"),
        rec_b,
        "B claimable after A done: {c3}"
    );
    assert!(c3.json_field("step_id").is_string());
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
        format!("{e:?}").contains("unknown_after"),
        "expected unknown_after, got {e:?}"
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
        format!("{e:?}").contains("after_cycle"),
        "expected after_cycle, got {e:?}"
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
    let ids: Vec<String> = r
        .json_field("record_ids")
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids.len(), 2);
    // The index was turned into the first item's record id.
    let b_rec = store.get_record(ids.get(1).expect("in range")).unwrap();
    let f: serde_json::Value = serde_json::from_str(&b_rec.fields_json).unwrap();
    assert_eq!(
        f.json_field("after")
            .as_array()
            .unwrap()
            .first()
            .expect("in range")
            .as_str()
            .unwrap(),
        ids.first().expect("in range")
    );

    // Ordering holds: claim picks the first item's step; the second's record
    // is not claimable.
    let bs = join(&engine, "b-tok", "claude-sonnet", "builder", "j1");
    let c = engine.claim_next(&bs, None, "c1").unwrap();
    assert_eq!(c.json_field("record_id"), ids.first().expect("in range"));
    let blocked = engine
        .claim_next(&bs, Some(ids.get(1).expect("in range")), "c2")
        .unwrap();
    assert_eq!(*blocked.json_field("step_id"), serde_json::Value::Null);
    assert_eq!(
        *blocked.json_field("reason"),
        serde_json::json!("blocked_by:after_pending")
    );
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
        .unwrap()
        .json_field("record_id")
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
        .unwrap()
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();
    // The predecessor ends withdrawn (same path as failed: the successor gets
    // a hold with reason predecessor_failed:<id>).
    engine.withdraw(&a, "owner decision", "w1").unwrap();
    let hold = store.get_hold(&b).unwrap().expect("successor must be held");
    assert_eq!(hold.reason, format!("predecessor_failed:{a}"));
    // And it shows in the holds list (the needs-you source).
    let holds = store.list_holds().unwrap();
    assert!(holds.iter().any(|h| h.target == b));
    // B is not claimable while held (hold skip takes precedence).
    let bs = join(&engine, "b-tok", "claude-sonnet", "builder", "j1");
    let res = engine.claim_next(&bs, Some(&b), "c1");
    match res {
        Ok(c) => assert!(
            c.json_field("step_id").is_null(),
            "held successor not claimable: {c}"
        ),
        Err(e) => assert!(format!("{e:?}").contains("after_pending"), "{e:?}"),
    }
}
