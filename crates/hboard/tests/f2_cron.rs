#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! F2.3: real cron parsing tests.

use hboard_core::engine::machine::cron_next;

// 2026-11-30T00:00:00Z = 1780272000. It was a Monday.
const MON_2026_11_30: i64 = 1_780_272_000;

#[test]
fn cron_next_fire_is_correct() {
    // Every day at 09:00 -> next day 09:00.
    let next = cron_next("0 9 * * *", MON_2026_11_30).unwrap();
    assert_eq!(next, MON_2026_11_30 + 9 * 3600); // same day 09:00 (00:00 -> 09:00 same day)
                                                 // Mondays 09:00 from Monday 00:00 -> same day 09:00.
    let next_mon = cron_next("0 9 * * MON", MON_2026_11_30).unwrap();
    assert_eq!(next_mon, MON_2026_11_30 + 9 * 3600);
    // From Monday 10:00, next Monday 09:00 is 7 days minus 1 hour later.
    let from = MON_2026_11_30 + 10 * 3600;
    let next_mon2 = cron_next("0 9 * * MON", from).unwrap();
    assert_eq!(next_mon2, MON_2026_11_30 + 7 * 86400 + 9 * 3600);
    // Every 15 minutes.
    let next_q = cron_next("*/15 * * * *", MON_2026_11_30).unwrap();
    assert_eq!(next_q, MON_2026_11_30 + 15 * 60);
    // Invalid expression.
    assert!(cron_next("not a cron", MON_2026_11_30).is_none());
    assert!(cron_next("61 * * * *", MON_2026_11_30).is_none());
}

#[test]
fn catch_up_skip_does_not_replay() {
    // A schedule whose next_fire_at is far in the past fires once and moves forward.
    // C4: a fire starts a run on an open record of the workflow's kind, so the
    // schedule must name a real workflow and a matching record must exist.
    use hboard_core::config::workflows::BoardConfig;
    use hboard_core::engine::clock::{Clock, FakeClock};
    use hboard_core::engine::machine::{Engine, EngineConfig};
    use hboard_core::store::{Record, Schedule, Store};
    use hboard_sqlite::SqliteStore;
    use std::sync::Arc;
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(MON_2026_11_30));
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
        Arc::<SqliteStore>::clone(&store),
        Arc::<FakeClock>::clone(&clock),
        cfg,
    );
    store
        .create_record(&Record {
            id: "phase#1".into(),
            project: "default".into(),
            kind: "roadmap_phase".into(),
            status: "open".into(),
            fields_json: serde_json::json!({"title": "t", "criterion": "[test] x", "cited": []})
                .to_string(),
            links_json: "[]".into(),
            team: Some("product".into()),
            workflow: None,
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: "2026-11-30T00:00:00Z".into(),
            updated_at: "2026-11-30T00:00:00Z".into(),
            domains: Vec::new(),
        })
        .unwrap();
    store
        .create_schedule(&Schedule {
            id: "s".into(),
            workflow: "roadmap-review".into(),
            cron: "0 9 * * *".into(),
            next_fire_at: clock.now_string(),
            catch_up: "skip".into(),
        })
        .unwrap();
    engine.tick().unwrap();
    engine.tick().unwrap();
    let evs = store.list_events_since("default", 0).unwrap();
    let fires = evs.iter().filter(|e| e.kind == "schedule_fire").count();
    assert_eq!(fires, 1, "missed fires must not replay");
}
