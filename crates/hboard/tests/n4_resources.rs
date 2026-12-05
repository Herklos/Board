#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! N4: resources with capacity, queue and lease. A step entry may list
//! `uses: [name, ...]`; the names must exist in .hboard/resources.yaml.
//! Claiming acquires every listed resource all-or-nothing; a full resource
//! leaves the step queued. Leases are renewed by heartbeat, released at
//! submit, on expiry (sweeper), on hold and on withdraw.

use hboard::JsonField;
use hboard_core::config::validator::validate_dir;
use hboard_core::config::workflows::{BoardConfig, FlowEntry, ResourceDef};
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

/// Engine over an in-memory store whose board config has two resources and
/// three workflows: coding-task uses [test-db], gpu-task uses [gpu],
/// wide-task uses [test-db, gpu].
fn fixture() -> (Engine, Arc<SqliteStore>, Arc<FakeClock>) {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let mut board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    board.resources.resources.insert(
        "test-db".to_string(),
        ResourceDef {
            capacity: 1,
            lease_minutes: 30,
        },
    );
    board.resources.resources.insert(
        "gpu".to_string(),
        ResourceDef {
            capacity: 1,
            lease_minutes: 30,
        },
    );
    let base = board
        .workflows
        .iter()
        .find(|w| w.name == "coding-task")
        .unwrap()
        .clone();
    for (name, uses) in [
        ("coding-task", vec!["test-db"]),
        ("gpu-task", vec!["gpu"]),
        ("wide-task", vec!["test-db", "gpu"]),
    ] {
        let mut wf = base.clone();
        wf.name = name.to_string();
        if let Some(FlowEntry::Step(se)) = wf.flow.first_mut() {
            se.uses = Some(serde_json::json!(uses));
        }
        board.workflows.retain(|w| w.name != name);
        board.workflows.push(wf);
    }
    // Reviewer step on the same capacity-1 resource, for the head-of-line case.
    let mut review = base;
    review.name = "review-task".to_string();
    if let Some(FlowEntry::Step(se)) = review.flow.first_mut() {
        se.step = "reviewer.verify".to_string();
        se.uses = Some(serde_json::json!(["test-db"]));
        se.on_reject = None;
    }
    board.workflows.retain(|w| w.name != "review-task");
    board.workflows.push(review);
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    );
    for (id, role, token) in [
        ("b-one", "builder", "b-one-tok"),
        ("b-two", "builder", "b-two-tok"),
        ("r-one", "reviewer", "r-one-tok"),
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
    (engine, store, clock)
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

fn file(engine: &Engine, title: &str, workflow: &str, key: &str) -> String {
    engine
        .file_record("task", workflow, title, "[test] x", &[], "default#src", key)
        .unwrap()
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string()
}

const EV_OK: &str = r#"{"check":"cargo test","exit_code":0}"#;

#[test]
fn third_step_waits_until_a_resource_is_free() {
    let (engine, store, _clock) = fixture();
    let a = file(&engine, "A", "coding-task", "fa");
    let b = file(&engine, "B", "coding-task", "fb");
    let c = file(&engine, "C", "coding-task", "fc");
    let b1 = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j1");
    let b2 = join(&engine, "b-two-tok", "claude-sonnet", "builder", "j2");

    // Oldest first: b1 gets A and its test-db lease.
    let cl = engine.claim_next(&b1, None, "c1").unwrap();
    assert_eq!(*cl.json_field("record_id"), a);
    assert_eq!(store.list_resource_leases("test-db").unwrap().len(), 1);

    // While A holds test-db (capacity 1), b2 cannot claim B or C.
    let e = engine.claim_next(&b2, None, "c2").unwrap_err();
    assert!(
        format!("{e:?}").contains("resource_busy"),
        "expected resource_busy, got {e:?}"
    );
    let e = engine.claim_next(&b2, Some(&c), "c3").unwrap_err();
    assert!(format!("{e:?}").contains("resource_busy"), "{e:?}");

    // Submitting A releases the resource; b2 then gets the next oldest, B.
    engine
        .submit(
            &b1,
            cl.json_field("step_id").as_str().unwrap(),
            "aaa111",
            EV_OK,
            "s1",
        )
        .unwrap();
    assert!(store.list_resource_leases("test-db").unwrap().is_empty());
    let cl2 = engine.claim_next(&b2, None, "c4").unwrap();
    assert_eq!(
        *cl2.json_field("record_id"),
        b,
        "next oldest queued step is B: {cl2}"
    );
}

#[test]
fn resource_released_on_submit() {
    let (engine, store, _clock) = fixture();
    let a = file(&engine, "A", "coding-task", "fa");
    let b1 = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j1");
    let cl = engine.claim_next(&b1, Some(&a), "c1").unwrap();
    assert_eq!(store.list_resource_leases("test-db").unwrap().len(), 1);
    engine
        .submit(
            &b1,
            cl.json_field("step_id").as_str().unwrap(),
            "aaa111",
            EV_OK,
            "s1",
        )
        .unwrap();
    assert!(
        store.list_resource_leases("test-db").unwrap().is_empty(),
        "submit must release the resource lease"
    );
}

#[test]
fn resource_released_on_expiry() {
    let (engine, store, clock) = fixture();
    let a = file(&engine, "A", "coding-task", "fa");
    let b = file(&engine, "B", "coding-task", "fb");
    let b1 = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j1");
    let b2 = join(&engine, "b-two-tok", "claude-sonnet", "builder", "j2");
    let cl = engine.claim_next(&b1, Some(&a), "c1").unwrap();
    let step_a = cl.json_field("step_id").as_str().unwrap().to_string();
    let leases = store.list_resource_leases("test-db").unwrap();
    let lease = leases.first().expect("in range");
    assert_eq!(lease.step_id, step_a);
    let exp = lease.expires_at.clone();

    // Heartbeat renews the resource lease (lease_minutes = 30 -> +1800s).
    clock.advance(1000);
    engine.heartbeat(&b1, &step_a, "h1").unwrap();
    let renewed_leases = store.list_resource_leases("test-db").unwrap();
    let renewed = renewed_leases.first().expect("in range");
    assert!(
        renewed.expires_at > exp,
        "heartbeat must renew the resource lease: {} -> {}",
        exp,
        renewed.expires_at
    );

    // Advance past the resource lease (30 min); the sweeper frees capacity
    // even though the step lease (2 h) has not expired yet.
    clock.advance(1801);
    engine.tick().unwrap();
    assert!(
        store.list_resource_leases("test-db").unwrap().is_empty(),
        "expired resource lease must be deleted by the sweeper"
    );
    let step = store.get_step(&step_a).unwrap();
    assert_eq!(step.state, "leased", "step lease (2h) still valid");

    // Now the third step can proceed: b2 claims B.
    let cl2 = engine.claim_next(&b2, Some(&b), "c2").unwrap();
    assert_eq!(*cl2.json_field("record_id"), b);
}

#[test]
fn all_or_nothing_acquisition() {
    let (engine, store, _clock) = fixture();
    // G uses only gpu; W uses both test-db and gpu.
    let g = file(&engine, "G", "gpu-task", "fg");
    let w = file(&engine, "W", "wide-task", "fw");
    let b1 = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j1");
    let b2 = join(&engine, "b-two-tok", "claude-sonnet", "builder", "j2");

    // b1 takes gpu via G. test-db is still free.
    let cg = engine.claim_next(&b1, Some(&g), "c1").unwrap();
    assert_eq!(*cg.json_field("record_id"), g);
    assert_eq!(store.list_resource_leases("gpu").unwrap().len(), 1);
    assert!(store.list_resource_leases("test-db").unwrap().is_empty());

    // W needs gpu too -> refused, and all-or-nothing: NO lease on test-db.
    let e = engine.claim_next(&b2, Some(&w), "c2").unwrap_err();
    assert!(format!("{e:?}").contains("resource_busy"), "{e:?}");
    assert!(
        store.list_resource_leases("test-db").unwrap().is_empty(),
        "all-or-nothing: a busy second resource must leave no lease on the first"
    );
    assert_eq!(store.list_resource_leases("gpu").unwrap().len(), 1);

    // Release gpu by submitting G; now W acquires both.
    engine
        .submit(
            &b1,
            cg.json_field("step_id").as_str().unwrap(),
            "aaa111",
            EV_OK,
            "s1",
        )
        .unwrap();
    let cw = engine.claim_next(&b2, Some(&w), "c3").unwrap();
    assert_eq!(*cw.json_field("record_id"), w);
    assert_eq!(store.list_resource_leases("test-db").unwrap().len(), 1);
    assert_eq!(store.list_resource_leases("gpu").unwrap().len(), 1);
}

/// Capacity-1 `test-db`. A, B, and C are filed in that order. The holder
/// claims A, submits (the lease is released), and re-claims C by record id
/// before anyone claims B. C is newer. B has waited longer, so C must not
/// take the resource even though C's holder asked first.
#[test]
fn holder_reclaim_of_a_newer_step_leaves_the_oldest_waiter() {
    let (engine, store, _clock) = fixture();
    let a = file(&engine, "A", "coding-task", "fa");
    let b = file(&engine, "B", "coding-task", "fb");
    let c = file(&engine, "C", "coding-task", "fc");
    let holder = join(&engine, "b-one-tok", "claude-sonnet", "builder", "jh");

    let cl = engine.claim_next(&holder, Some(&a), "c1").unwrap();
    assert_eq!(*cl.json_field("record_id"), a);
    engine
        .submit(
            &holder,
            cl.json_field("step_id").as_str().unwrap(),
            "aaa111",
            EV_OK,
            "s1",
        )
        .unwrap();
    assert!(store.list_resource_leases("test-db").unwrap().is_empty());

    let err = engine.claim_next(&holder, Some(&c), "c2").unwrap_err();
    assert!(
        format!("{err:?}").contains("resource_busy"),
        "newer step must wait: {err:?}"
    );
    assert!(
        store.list_resource_leases("test-db").unwrap().is_empty(),
        "the re-claim must not take the lease"
    );
    let next = engine.claim_next(&holder, None, "c3").unwrap();
    assert_eq!(
        *next.json_field("record_id"),
        b,
        "oldest waiter is B: {next}"
    );
}

/// Two waiters, then a third. Targeted claims of the newer records stay
/// `resource_busy` until each older waiter has been served.
#[test]
fn two_and_three_waiters_are_served_oldest_first() {
    let (engine, _store, _clock) = fixture();
    let a = file(&engine, "A", "coding-task", "fa");
    let b = file(&engine, "B", "coding-task", "fb");
    let c = file(&engine, "C", "coding-task", "fc");
    let holder = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j1");

    let err = engine.claim_next(&holder, Some(&b), "c-b").unwrap_err();
    assert!(format!("{err:?}").contains("resource_busy"), "{err:?}");
    let err = engine.claim_next(&holder, Some(&c), "c-c").unwrap_err();
    assert!(format!("{err:?}").contains("resource_busy"), "{err:?}");

    let first = engine.claim_next(&holder, None, "c1").unwrap();
    assert_eq!(*first.json_field("record_id"), a, "{first}");
    engine
        .submit(
            &holder,
            first.json_field("step_id").as_str().unwrap(),
            "aaa111",
            EV_OK,
            "s1",
        )
        .unwrap();

    let err = engine.claim_next(&holder, Some(&c), "c-c2").unwrap_err();
    assert!(
        format!("{err:?}").contains("resource_busy"),
        "C is still behind B: {err:?}"
    );
    let second = engine.claim_next(&holder, None, "c2").unwrap();
    assert_eq!(*second.json_field("record_id"), b, "{second}");
    engine
        .submit(
            &holder,
            second.json_field("step_id").as_str().unwrap(),
            "bbb222",
            EV_OK,
            "s2",
        )
        .unwrap();

    let third = engine.claim_next(&holder, None, "c3").unwrap();
    assert_eq!(*third.json_field("record_id"), c, "{third}");
}

/// A builder step with no builder session reserves test-db only for
/// `lease_minutes` (30). A reviewer who arrives inside that window waits.
/// After the window, the reviewer takes the resource and the builder step
/// stays queued.
#[test]
fn unclaimable_waiter_does_not_block_past_its_reservation() {
    let (engine, store, clock) = fixture();
    let older = file(&engine, "Older", "coding-task", "fo");
    let newer = file(&engine, "Newer", "review-task", "fn");
    let reviewer = join(&engine, "r-one-tok", "gpt-4", "reviewer", "jr");

    let err = engine
        .claim_next(&reviewer, Some(&newer), "c1")
        .unwrap_err();
    assert!(
        format!("{err:?}").contains("resource_busy"),
        "inside the reservation: {err:?}"
    );
    assert!(store.list_resource_leases("test-db").unwrap().is_empty());

    clock.advance(30 * 60);
    let cl = engine.claim_next(&reviewer, Some(&newer), "c2").unwrap();
    assert_eq!(*cl.json_field("record_id"), newer, "{cl}");
    assert_eq!(store.list_resource_leases("test-db").unwrap().len(), 1);
    let waiting = store
        .list_steps_by_state("default", "queued")
        .unwrap()
        .into_iter()
        .find(|step| step.record_id == older);
    assert!(waiting.is_some(), "the builder step stays queued");
}

const ROLES: &str = "roles:\n  builder:  { skill: build,  tools: [read] }\n  reviewer: { skill: verify, tools: [read], independent_of: builder }\n";
const TEAMS: &str = "teams:\n  implementation: { roles: [builder, reviewer], workflows: [w] }\n";

fn cfg_dir(tag: &str, workflow: &str, resources: Option<&str>) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hboard-n4-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("workflows")).unwrap();
    std::fs::write(d.join("roles.yaml"), ROLES).unwrap();
    std::fs::write(d.join("teams.yaml"), TEAMS).unwrap();
    std::fs::write(d.join("workflows").join("w.yaml"), workflow).unwrap();
    if let Some(r) = resources {
        std::fs::write(d.join("resources.yaml"), r).unwrap();
    }
    d
}

#[test]
fn unknown_resource_refused_by_validator() {
    let wf = "name: w\napplies_to: task\nflow:\n  - step: builder.implement\n    uses: [nope]\n  - gate: human.approve\n    then: { status: approved }\n";
    let d = cfg_dir(
        "unknown",
        wf,
        Some("resources:\n  test-db: { capacity: 1 }\n"),
    );
    let out = match validate_dir(&d) {
        Ok(ps) => ps
            .iter()
            .map(|p| format!("{}: {}", p.file, p.message))
            .collect::<Vec<_>>()
            .join(" | "),
        Err(e) => format!("ERR {e}"),
    };
    assert!(
        out.contains("E-CFG-026") && out.contains("unknown resource"),
        "expected E-CFG-026 unknown resource, got: {out}"
    );
    let _ = std::fs::remove_dir_all(&d);

    // capacity below 1 -> E-CFG-039; lease_minutes below 1 -> E-CFG-040.
    let d = cfg_dir(
        "cap",
        "name: w\napplies_to: task\nflow:\n  - step: builder.implement\n  - gate: human.approve\n    then: { status: approved }\n",
        Some("resources:\n  test-db: { capacity: 0, lease_minutes: 0 }\n"),
    );
    let out = match validate_dir(&d) {
        Ok(ps) => ps
            .iter()
            .map(|p| p.message.clone())
            .collect::<Vec<_>>()
            .join(" | "),
        Err(e) => format!("ERR {e}"),
    };
    assert!(out.contains("E-CFG-039"), "capacity: {out}");
    assert!(out.contains("E-CFG-040"), "lease_minutes: {out}");
    let _ = std::fs::remove_dir_all(&d);

    // uses on a gate entry -> E-CFG-026.
    let wf = "name: w\napplies_to: task\nflow:\n  - step: builder.implement\n  - gate: human.approve\n    uses: [test-db]\n    then: { status: approved }\n";
    let d = cfg_dir("gate", wf, Some("resources:\n  test-db: { capacity: 1 }\n"));
    let out = match validate_dir(&d) {
        Ok(ps) => ps
            .iter()
            .map(|p| p.message.clone())
            .collect::<Vec<_>>()
            .join(" | "),
        Err(e) => format!("ERR {e}"),
    };
    assert!(
        out.contains("E-CFG-026") && out.contains("only allowed on step entries"),
        "gate uses: {out}"
    );
    let _ = std::fs::remove_dir_all(&d);
}
