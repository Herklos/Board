#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! B6: clock robustness with the injected `FakeClock`. Pins the boundary
//! decision (`expires_at` == now is EXPIRED), a backward jump, the sweeper run
//! twice at the same instant, missed cron slots collapsing to one fire, and
//! cron on month-end / leap day. Cron is UTC only (no time-zone field), see
//! docs/DECISIONS.md DN-7.

use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::{Clock, FakeClock};
use hboard_core::engine::machine::{cron_next, fmt_epoch_pub, Engine, EngineConfig};
use hboard_core::store::{Agent, Schedule, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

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
    clock: Arc<FakeClock>,
}

fn fixture() -> F {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("hboard-b6-{}-{}", std::process::id(), n));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Arc::new(SqliteStore::open(dir.join("board.db").to_str().unwrap()).unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000)); // 2023-11-14T22:13:20Z
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    // Keep inactivity out of the way so the tests pin the lease boundary.
    let lease = hboard_core::engine::lease::LeaseConfig {
        inactivity_secs: i64::MAX / 2,
        ..hboard_core::engine::lease::LeaseConfig::default()
    };
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            lease,
            ..EngineConfig::default()
        },
    );
    store
        .create_agent(&Agent {
            id: "b".into(),
            role: "builder".into(),
            machine: "m".into(),
            token_hash: hash_token("b-tok"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store.set_agent_domains("b", &["code".into()]).unwrap();
    F {
        engine,
        store,
        clock,
    }
}

fn file_and_claim(f: &F) -> (String, String, String) {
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
    let rec_id = r.json_field("record_id").as_str().unwrap().to_string();
    let sid = f
        .engine
        .join(
            "b-tok",
            "t",
            "claude-sonnet",
            None,
            "implementation",
            "builder",
            "j1",
        )
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    let c = f.engine.claim_next(&sid, Some(&rec_id), "c1").unwrap();
    let step_id = c.json_field("step_id").as_str().unwrap().to_string();
    (rec_id, step_id, sid)
}

fn step(f: &F, step_id: &str) -> hboard_core::store::Step {
    f.store.get_step(step_id).unwrap()
}

#[test]
fn existing_lease_keeps_its_duration() {
    let f = fixture();
    let (_, step_id, session_id) = file_and_claim(&f);
    let granted_seconds = f.engine.config.lease.lease_build_secs;
    let restarted = Engine::new(
        Arc::<SqliteStore>::clone(&f.store),
        Arc::<FakeClock>::clone(&f.clock),
        EngineConfig {
            board: BoardConfig::load(&repo_root().join("examples/hboard")).unwrap(),
            project: "default".into(),
            lease: hboard_core::engine::lease::LeaseConfig {
                lease_build_secs: 60,
                ..f.engine.config.lease.clone()
            },
            ..EngineConfig::default()
        },
    );
    f.clock.advance(15);
    restarted.heartbeat(&session_id, &step_id, "hb1").unwrap();
    f.clock.advance(15);
    restarted.heartbeat(&session_id, &step_id, "hb2").unwrap();
    assert_eq!(
        step(&f, &step_id).lease_expires_at,
        Some(f.clock.plus_seconds(granted_seconds))
    );
    f.clock.advance(60);
    restarted.tick().unwrap();
    assert_eq!(step(&f, &step_id).state, "leased");
}

/// days-from-civil (Hinnant), for building epochs in tests.
fn epoch_of(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 {
    let y_adj = if mo <= 2 { y - 1 } else { y };
    let era = y_adj.div_euclid(400);
    let yoe = y_adj - era * 400;
    let mp = if mo > 2 { mo - 3 } else { mo + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86400 + h * 3600 + mi * 60 + s
}

#[test]
fn lease_boundary_pinned() {
    let f = fixture();
    let (_rec, step_id, _sid) = file_and_claim(&f);
    let st = step(&f, &step_id);
    let exp = st.lease_expires_at.unwrap();
    // One second before expiry: still leased.
    let exp_ep = epoch_of(2023, 11, 14, 22, 13, 20) + f.engine.config.lease.lease_build_secs - 1;
    f.clock.set(exp_ep);
    let r = f.engine.tick().unwrap();
    assert_eq!(
        r.json_field("moved_to_needs_check"),
        0,
        "one second early: not swept"
    );
    assert_eq!(step(&f, &step_id).state, "leased");
    // Exactly at expiry: expired (pinned decision: expires_at == now is expired).
    let exp_ep = epoch_of(2023, 11, 14, 22, 13, 20) + f.engine.config.lease.lease_build_secs;
    f.clock.set(exp_ep);
    assert_eq!(
        fmt_epoch_pub(exp_ep),
        exp,
        "expiry string matches the pinned epoch"
    );
    let r = f.engine.tick().unwrap();
    assert_eq!(
        r.json_field("moved_to_needs_check"),
        1,
        "at the exact boundary: swept"
    );
    assert_eq!(step(&f, &step_id).state, "needs_check");
}

#[test]
fn clock_backwards_no_panic() {
    let f = fixture();
    let (_rec, step_id, sid) = file_and_claim(&f);
    // Jump the clock 10 000 s into the past.
    f.clock.set(1_700_000_000 - 10_000);
    let r = f.engine.tick().unwrap();
    assert_eq!(
        r.json_field("moved_to_needs_check"),
        0,
        "backward jump must not expire leases"
    );
    let st = step(&f, &step_id);
    assert_eq!(st.state, "leased", "lease survives a backward jump");
    assert!(st.lease_expires_at.as_deref().unwrap() > f.clock.now_string().as_str());
    // No negative durations: a heartbeat and another tick still work.
    f.engine.heartbeat(&sid, &step_id, "h1").unwrap();
    let r2 = f.engine.tick().unwrap();
    assert_eq!(r2.json_field("moved_to_needs_check"), 0);
    let v = hboard_core::testing::check_invariants(&*f.store, "default");
    assert!(v.is_empty(), "invariants after backward jump: {v:?}");
}

#[test]
fn sweeper_idempotent() {
    let f = fixture();
    let (_rec, step_id, _sid) = file_and_claim(&f);
    let base = 1_700_000_000 + f.engine.config.lease.lease_build_secs + 5;
    f.clock.set(base);
    let r1 = f.engine.tick().unwrap();
    assert_eq!(r1.json_field("moved_to_needs_check"), 1);
    // Same instant again: nothing changes the second time.
    let r2 = f.engine.tick().unwrap();
    assert_eq!(
        r2.json_field("moved_to_needs_check"),
        0,
        "second sweep at the same instant is a no-op"
    );
    assert_eq!(step(&f, &step_id).state, "needs_check");
    let mut n = 0i64;
    let mut since = 0i64;
    loop {
        let batch = f.store.list_events_since("default", since).unwrap();
        if batch.is_empty() {
            break;
        }
        since = batch.last().unwrap().seq + 1;
        n += i64::try_from(batch.iter().filter(|e| e.kind == "sweep").count()).expect("count fits");
    }
    assert_eq!(n, 1, "exactly one sweep event for the deterministic key");
}

#[test]
fn cron_missed_fires_collapse() {
    let f = fixture();
    // Every minute, due 10 minutes ago (daemon was down).
    let now = f.clock.now_string();
    let past = f.clock.plus_seconds(-600);
    f.store
        .create_schedule(&Schedule {
            id: "s1".into(),
            workflow: "coding-task".into(),
            cron: "* * * * *".into(),
            next_fire_at: past,
            catch_up: "skip".into(),
        })
        .unwrap();
    let _ = now;
    let r = f.engine.tick().unwrap();
    assert_eq!(
        r.json_field("schedules_fired"),
        1,
        "ten missed slots collapse into one fire, not ten"
    );
    // The schedule advanced past now.
    let s = f.store.list_due_schedules(&f.clock.now_string()).unwrap();
    assert!(s.is_empty(), "schedule is no longer due");
    // Ticking again at the same instant fires nothing (event-key dedup).
    let r2 = f.engine.tick().unwrap();
    assert_eq!(r2.json_field("schedules_fired"), 0);
}

#[test]
fn cron_month_end_and_leap_day() {
    // 31st: from mid-January 2026 the next fire is 2026-01-31T00:00:00Z.
    let from = epoch_of(2026, 1, 15, 12, 0, 0);
    let n = cron_next("0 0 31 * *", from).unwrap();
    assert_eq!(fmt_epoch_pub(n), "2026-01-31T00:00:00Z");
    // April has 30 days: 31 April does not exist; next 31st is May 31.
    let from = epoch_of(2026, 4, 1, 0, 0, 0);
    let n = cron_next("0 0 31 * *", from).unwrap();
    assert_eq!(fmt_epoch_pub(n), "2026-05-31T00:00:00Z");
    // 29 February: 2026 and 2027 are not leap years, 2028 is.
    let from = epoch_of(2026, 3, 1, 0, 0, 0);
    let n = cron_next("0 0 29 2 *", from).unwrap();
    assert_eq!(fmt_epoch_pub(n), "2028-02-29T00:00:00Z");
    // 31 February never exists: no fire within the 5-year scan window.
    let from = epoch_of(2026, 1, 1, 0, 0, 0);
    assert!(cron_next("0 0 31 2 *", from).is_none());
    // Cron is UTC only: there is no time-zone field, so no DST shift applies.
    // (Pinned by this test existing; documented in docs/DECISIONS.md DN-7.)
}
