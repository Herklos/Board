#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! WO-37 agent telemetry: presence history, usage counters and host details.

use hboard::JsonField;
use hboard_core::engine::clock::{format_epoch, Clock, FakeClock};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::engine::telemetry::{agent_intervals, Interval, Uptime};
use hboard_core::store::telemetry::PresenceEvent;
use hboard_core::store::{Agent, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::Arc;

const T0: i64 = 1_700_000_000;

fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn temp_db(tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("hboard-wo37-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("board.db").to_string_lossy().into_owned()
}

fn open(path: &str, clock: &Arc<FakeClock>) -> (Engine, Arc<SqliteStore>) {
    let store = Arc::new(SqliteStore::open(path).unwrap());
    let engine = Engine::new(
        std::sync::Arc::<SqliteStore>::clone(&store),
        std::sync::Arc::<FakeClock>::clone(clock),
        EngineConfig::default(),
    );
    (engine, store)
}

fn enroll(store: &SqliteStore, machine: &str) -> String {
    let token = format!("token-{machine}");
    store
        .create_agent(&Agent {
            id: format!("builder-{machine}"),
            role: "builder".into(),
            machine: machine.into(),
            token_hash: hash_token(&token),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    token
}

fn join(engine: &Engine, token: &str, key: &str) -> String {
    engine
        .join(
            token,
            "test",
            "claude-sonnet",
            None,
            "implementation",
            "builder",
            key,
        )
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_owned()
}

fn call(engine: &Engine, sid: &str) {
    engine.list_items(sid, None, None, None, None).unwrap();
}

fn kinds(store: &SqliteStore) -> Vec<(String, i64, Option<i64>)> {
    store
        .list_presence()
        .unwrap()
        .into_iter()
        .map(|event| (event.kind, event.at, event.up_until))
        .collect()
}

#[test]
fn join_quiet_recover_and_expire_are_recorded_once() {
    let path = temp_db("lifecycle");
    let clock = Arc::new(FakeClock::new(T0));
    let (engine, store) = open(&path, &clock);
    let token = enroll(&store, "laptop");
    let sid = join(&engine, &token, "j1");
    assert_eq!(kinds(&store), vec![("joined".into(), T0, None)]);

    // Half the 40 minute window: quiet, written once however often the sweeper runs.
    clock.advance(1300);
    engine.tick().unwrap();
    engine.tick().unwrap();
    assert_eq!(
        kinds(&store),
        vec![
            ("joined".into(), T0, None),
            ("quiet".into(), T0 + 1200, None)
        ]
    );

    // A call recovers it in the same transaction that stamps last_call_at.
    call(&engine, &sid);
    let recovered = kinds(&store);
    assert_eq!(
        recovered.last().unwrap(),
        &("recovered".to_owned(), T0 + 1300, None)
    );

    // Silence for the whole window expires it at the last call.
    clock.advance(2500);
    engine.tick().unwrap();
    engine.tick().unwrap();
    let all = kinds(&store);
    assert_eq!(all.len(), 5, "{all:?}");
    assert_eq!(
        all.iter().skip(3).cloned().collect::<Vec<_>>(),
        [
            ("quiet".to_owned(), T0 + 1300 + 1200, None),
            ("expired".to_owned(), T0 + 1300 + 2400, Some(T0 + 1300))
        ]
    );
    let events = store.list_presence().unwrap();
    let now = clock.now_epoch();
    let intervals = agent_intervals(&events, "builder-laptop", now, None);
    assert_eq!(
        intervals,
        vec![Interval {
            from: T0,
            to: Some(T0 + 1300)
        }]
    );
}

#[test]
fn restart_closes_at_the_last_call_and_the_next_call_reopens() {
    let path = temp_db("restart");
    let clock = Arc::new(FakeClock::new(T0));
    let sid;
    let token;
    {
        let (engine, store) = open(&path, &clock);
        token = enroll(&store, "laptop");
        sid = join(&engine, &token, "j1");
        clock.advance(600);
        call(&engine, &sid);
    }
    // Daemon down for three hours.
    clock.advance(3 * 3600);
    let (engine, store) = open(&path, &clock);
    engine.telemetry_startup().unwrap();
    let last = store.list_presence().unwrap().pop().unwrap();
    assert_eq!(last.kind, "expired");
    assert_eq!(last.reason, "daemon_restart");
    assert_eq!(last.up_until, Some(T0 + 600));

    // The harness reconnects.
    call(&engine, &sid);
    let now = T0 + 600 + 3 * 3600;
    let events = store.list_presence().unwrap();
    assert_eq!(events.last().unwrap().kind, "recovered");
    let merged = agent_intervals(&events, "builder-laptop", now, None);
    assert_eq!(
        merged,
        vec![
            Interval {
                from: T0,
                to: Some(T0 + 600)
            },
            Interval {
                from: now,
                to: None
            }
        ]
    );
    let uptime = Uptime::from_intervals(&merged, now);
    assert_eq!(uptime.current_since, Some(now));
    assert_eq!(uptime.up_secs_24h, 600);
    // A second startup with the session already up closes it again, once.
    engine.telemetry_startup().unwrap();
    assert_eq!(
        store.list_presence().unwrap().last().unwrap().kind,
        "expired"
    );
}

#[test]
fn sessions_that_predate_the_table_get_a_joined_row() {
    let path = temp_db("backfill");
    let clock = Arc::new(FakeClock::new(T0));
    let (engine, store) = open(&path, &clock);
    enroll(&store, "laptop");
    // A session written by a binary without telemetry has no presence row.
    store
        .create_session(&hboard_core::store::Session {
            id: "old-session".into(),
            agent_id: "builder-laptop".into(),
            role: "builder".into(),
            team: "implementation".into(),
            harness: "test".into(),
            model: "m".into(),
            model_family: "f".into(),
            machine: "laptop".into(),
            joined_at: format_epoch(T0),
            last_call_at: format_epoch(T0),
        })
        .unwrap();
    assert_eq!(store.list_presence().unwrap().len(), 0);
    engine.presence_sync().unwrap();
    assert_eq!(kinds(&store), vec![("joined".into(), T0, None)]);
}

#[test]
fn revoked_agent_stops_counting_at_revocation() {
    let events = vec![PresenceEvent {
        id: 1,
        session_id: "s".into(),
        agent_id: "a".into(),
        kind: "joined".into(),
        at: 1_000,
        up_until: None,
        reason: String::new(),
    }];
    let merged = agent_intervals(&events, "a", 5_000, Some(2_000));
    assert_eq!(
        merged,
        vec![Interval {
            from: 1_000,
            to: Some(2_000)
        }]
    );
    let uptime = Uptime::from_intervals(&merged, 5_000);
    assert_eq!(uptime.current_since, None);
    assert_eq!(uptime.up_secs_24h, 1_000);
}

#[test]
fn prune_drops_old_rows_but_keeps_each_sessions_newest() {
    let path = temp_db("prune");
    let clock = Arc::new(FakeClock::new(T0));
    let (engine, store) = open(&path, &clock);
    let token = enroll(&store, "laptop");
    let sid = join(&engine, &token, "j1");
    let old = |kind: &str, at: i64| PresenceEvent {
        id: 0,
        session_id: "old-session".into(),
        agent_id: "builder-laptop".into(),
        kind: kind.into(),
        at,
        up_until: None,
        reason: String::new(),
    };
    let day = 86_400;
    store
        .record_presence(&old("joined", T0 - 120 * day))
        .unwrap();
    store
        .record_presence(&old("expired", T0 - 100 * day))
        .unwrap();
    store
        .record_presence(&old("joined", T0 - 95 * day))
        .unwrap();
    // A long-lived session whose only row is ancient keeps it.
    let mut alive = old("joined", T0 - 200 * day);
    alive.session_id = "ancient-session".into();
    store.record_presence(&alive).unwrap();

    engine.telemetry_startup().unwrap();
    let rows = store.list_presence().unwrap();
    let old_rows: Vec<_> = rows
        .iter()
        .filter(|row| row.session_id == "old-session")
        .collect();
    assert_eq!(old_rows.len(), 1, "only the newest old row stays");
    assert_eq!(old_rows.first().unwrap().at, T0 - 95 * day);
    assert!(rows.iter().any(|row| row.session_id == "ancient-session"));
    assert!(rows.iter().any(|row| row.session_id == sid));
    let _ = format_epoch(0);
}

// ---- item 2: usage counters ----

use hboard_core::engine::telemetry::UsageSummary;

#[test]
fn counters_flush_per_session_and_into_the_hourly_rollup() {
    let path = temp_db("usage");
    let clock = Arc::new(FakeClock::new(T0));
    let (engine, store) = open(&path, &clock);
    let token = enroll(&store, "laptop");
    let sid = join(&engine, &token, "j1");
    for _ in 0..3 {
        engine.note_call(&sid, "submit");
    }
    engine.note_call(&sid, "claim_next");
    // Names outside the fixed tool list and calls without a session are not counted.
    engine.note_call(&sid, "invented_tool");
    engine.note_call("", "submit");
    // Nothing is written until a flush: the call path stays free of writes.
    assert_eq!(store.list_usage_hours("0").unwrap().len(), 0);
    engine.flush_usage().unwrap();
    engine.flush_usage().unwrap();
    let rows = store.list_usage_hours("0").unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    let telemetry = store.list_session_telemetry().unwrap();
    assert_eq!(telemetry.len(), 1);
    assert_eq!(telemetry.first().unwrap().calls, 4);

    // Later hours land in their own rows; the windows are hour aligned.
    clock.advance(30 * 3600);
    engine.note_call(&sid, "submit");
    engine.flush_usage().unwrap();
    let now = clock.now_epoch();
    let rows = store.list_usage_hours("0").unwrap();
    let summary = UsageSummary::from_rows(&rows, "builder-laptop", now);
    assert_eq!(summary.calls_24h, 1);
    assert_eq!(summary.calls_7d, 5);
    assert_eq!(summary.submits_7d, 4);
    assert_eq!(summary.by_tool.get("submit"), Some(&4));
    assert_eq!(summary.by_tool.get("claim_next"), Some(&1));
    assert_eq!(summary.by_tool.get("invented_tool"), None);
    let other = UsageSummary::from_rows(&rows, "nobody", now);
    assert_eq!(other, UsageSummary::default());
}

#[test]
fn a_flush_for_an_unknown_session_is_dropped_and_old_hours_are_pruned() {
    let path = temp_db("usage-prune");
    let clock = Arc::new(FakeClock::new(T0));
    let (engine, store) = open(&path, &clock);
    let token = enroll(&store, "laptop");
    let sid = join(&engine, &token, "j1");
    engine.note_call("sess-that-does-not-exist", "submit");
    engine.flush_usage().unwrap();
    assert_eq!(store.list_usage_hours("0").unwrap().len(), 0);

    engine.note_call(&sid, "submit");
    engine.flush_usage().unwrap();
    assert_eq!(store.list_usage_hours("0").unwrap().len(), 1);
    // 31 days on, the hour is older than the 30 day retention.
    clock.advance(31 * 86_400);
    engine.telemetry_startup().unwrap();
    assert_eq!(store.list_usage_hours("0").unwrap().len(), 0);
    // The per-session total is part of the session row and stays.
    assert_eq!(
        store
            .list_session_telemetry()
            .unwrap()
            .first()
            .unwrap()
            .calls,
        1
    );
}

#[test]
fn reported_tokens_replace_earlier_totals_and_absent_sides_stay_absent() {
    let path = temp_db("tokens");
    let clock = Arc::new(FakeClock::new(T0));
    let (engine, store) = open(&path, &clock);
    let token = enroll(&store, "laptop");
    let sid = join(&engine, &token, "j1");
    let row = |store: &SqliteStore| store.list_session_telemetry().unwrap().pop().unwrap();
    assert_eq!(row(&store).tokens_input, None);
    assert_eq!(row(&store).tokens_output, None);
    engine
        .report_host(
            &sid,
            &hboard_core::engine::telemetry::HostReport {
                tokens_input: Some(100),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(row(&store).tokens_input, Some(100));
    assert_eq!(row(&store).tokens_output, None);
    engine
        .report_host(
            &sid,
            &hboard_core::engine::telemetry::HostReport {
                tokens_input: Some(250),
                tokens_output: Some(40),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(row(&store).tokens_input, Some(250));
    assert_eq!(row(&store).tokens_output, Some(40));
}
