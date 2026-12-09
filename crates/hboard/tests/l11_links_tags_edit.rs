#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! Owner replacement of links and tags keeps the cycle and duplicate guards.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig, EngineError};
use hboard_core::engine::pm::OwnerFile;
use hboard_core::store::Store;
use hboard_sqlite::SqliteStore;
use serde_json::json;

const NOW: i64 = 1_700_000_000;

static KEYS: AtomicU64 = AtomicU64::new(1);

fn key(prefix: &str) -> String {
    format!("{prefix}-{}", KEYS.fetch_add(1, Ordering::SeqCst))
}

fn fixture() -> (Engine, Arc<SqliteStore>) {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(NOW));
    let mut board = BoardConfig::load(
        &std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("examples/hboard"),
    )
    .unwrap();
    board.domains = hboard_core::config::domains::DomainsFile::default();
    let shared: hboard_core::engine::clock::SharedClock = Arc::<FakeClock>::clone(&clock);
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(&store),
        shared,
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    );
    (engine, store)
}

fn code_of(err: EngineError) -> String {
    match err {
        EngineError::Tool(tool) => tool.code,
        EngineError::Store(error) => panic!("expected a tool error, got {error}"),
    }
}

fn task(engine: &Engine, title: &str) -> String {
    engine
        .file_task_with_canon(
            &OwnerFile {
                kind: "task".into(),
                workflow: "coding-task".into(),
                title: title.into(),
                criterion: format!("[test] {title}"),
                fields: None,
                links: None,
                domains: None,
                key: key("task"),
            },
            &[],
            "",
        )
        .unwrap()
        .get("record_id")
        .and_then(|value| value.as_str())
        .unwrap()
        .to_string()
}

#[test]
fn replacing_links_refuses_a_cycle_and_a_duplicate() {
    let (engine, store) = fixture();
    let left = task(&engine, "Left");
    let right = task(&engine, "Right");
    engine
        .replace_links_and_tags(
            &right,
            None,
            Some(&json!([{"type": "depends_on", "target": left}])),
            &key("right"),
        )
        .unwrap();
    let before = store.get_record(&left).unwrap().links_json;
    let cycled = engine.replace_links_and_tags(
        &left,
        Some(&json!(["Alpha"])),
        Some(&json!([{"type": "depends_on", "target": right}])),
        &key("cycle"),
    );
    let err = cycled.unwrap_err();
    match err {
        EngineError::Tool(tool) => {
            assert_eq!(tool.code, "dependency_cycle");
            assert!(
                tool.key.as_deref() == Some(left.as_str())
                    || tool.key.as_deref() == Some(right.as_str()),
                "cycle key {:?}",
                tool.key
            );
        }
        EngineError::Store(error) => panic!("expected a tool error, got {error}"),
    }
    assert_eq!(store.get_record(&left).unwrap().links_json, before);
    assert!(!store
        .get_record(&left)
        .unwrap()
        .fields_json
        .contains("Alpha"));

    engine
        .replace_links_and_tags(
            &left,
            None,
            Some(&json!([{"type": "related_to", "target": right}])),
            &key("related"),
        )
        .unwrap();
    let duplicate = engine.replace_links_and_tags(
        &right,
        None,
        Some(&json!([{"type": "related_to", "target": left}])),
        &key("dup"),
    );
    assert_eq!(code_of(duplicate.unwrap_err()), "duplicate_link");
}

#[test]
fn the_same_key_replays_and_a_new_body_conflicts() {
    let (engine, _) = fixture();
    let id = task(&engine, "Tagged");
    let key = key("tags");
    let first = engine
        .replace_links_and_tags(&id, Some(&json!([" Hello "])), None, &key)
        .unwrap();
    let second = engine
        .replace_links_and_tags(&id, Some(&json!([" Hello "])), None, &key)
        .unwrap();
    assert_eq!(first.get("record_id"), second.get("record_id"));
    let conflict = engine.replace_links_and_tags(&id, Some(&json!(["other"])), None, &key);
    assert_eq!(code_of(conflict.unwrap_err()), "idempotency_conflict");
}
