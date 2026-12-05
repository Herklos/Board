#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! WO-H / PL-70 through PL-75. Peek agrees with `claim_next` and writes nothing.
//! The Stop hook follows the decision table against a real daemon. Secrets
//! never appear in hook output, files, or the daemon log.

use hboard::JsonField;
use hboard_core::config::workflows::{BoardConfig, FlowEntry, ResourceDef, WorkLoop};
use hboard_core::engine::clock::{Clock, FakeClock};
use hboard_core::engine::eligibility;
use hboard_core::engine::lease::LeaseConfig;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::engine::work_loop::{ROLE_RECIPES_TEXT, STANDING_TEXT};
use hboard_core::store::{Agent, Event, Hold, Record, RecordFilter, Step, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const CANARY_TOKEN: &str = "CANARY-TOKEN-9f8e7d6c";
const CANARY_SECRET: &str = "CANARY-SECRET-1a2b3c4d";
const EV_OK: &str = r#"{"check":"cargo test --workspace","exit_code":0}"#;
const UNTRUSTED_TITLE: &str = "UNTRUSTED-TITLE-ZZ";

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("hboard-wo22-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn hash_token(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

fn loaded_board() -> BoardConfig {
    BoardConfig::load(&repo_root().join("examples/hboard")).unwrap()
}

fn engine_with(
    board: BoardConfig,
    mut lease: hboard_core::engine::lease::LeaseConfig,
) -> (Engine, Arc<SqliteStore>, Arc<FakeClock>) {
    lease.max_leased_per_harness = lease.max_leased_per_harness.max(2);
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(&store),
        Arc::<FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            lease,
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

fn file(engine: &Engine, title: &str, key: &str) -> String {
    engine
        .file_record(
            "task",
            "coding-task",
            title,
            "[test] x",
            &[],
            "default#src",
            key,
        )
        .unwrap()
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string()
}

fn dump_rows(store: &SqliteStore) -> String {
    let records = store.list_records(&RecordFilter::default()).unwrap();
    let mut steps = Vec::new();
    for record in &records {
        steps.extend(store.list_steps_for_record(&record.id).unwrap());
    }
    let holds = store.list_holds().unwrap();
    let sessions = store.list_sessions().unwrap();
    let events = store.list_events_since("default", 0).unwrap();
    let leases = store.list_resource_leases("test-db").unwrap();
    format!("{records:?}|{steps:?}|{holds:?}|{sessions:?}|{events:?}|{leases:?}")
}

fn claim_returned_step(
    result: Result<serde_json::Value, hboard_core::engine::machine::EngineError>,
) -> bool {
    match result {
        Ok(value) => value
            .get("step_id")
            .and_then(serde_json::Value::as_str)
            .is_some(),
        Err(_) => false,
    }
}

fn generated_runner_world(seed: u64) -> (Engine, Arc<SqliteStore>, Vec<String>) {
    let (mut engine, store, _) = engine_with(loaded_board(), LeaseConfig::default());
    let builder = join(&engine, "b-one-tok", "claude-sonnet", "builder", "source");
    let mut records = Vec::new();
    let mut random = seed;
    for i in 0..5 {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let flags = random >> 32;
        let record = file(&engine, "generated work", &format!("file-{i}"));
        let mut step = store.list_steps_for_record(&record).unwrap().remove(0);
        step.role = "reviewer".into();
        if flags & 1 != 0 {
            step.payload_json = Some(serde_json::json!({"submitter": builder}).to_string());
        }
        store.update_step(&step).unwrap();
        if flags & 2 != 0 {
            store
                .set_hold(&Hold {
                    target: record.clone(),
                    reason: "generated hold".into(),
                    who: "owner".into(),
                    since: "2023-11-14T22:13:20Z".into(),
                })
                .unwrap();
        }
        records.push(record);
    }
    if seed == 301 {
        engine
            .config
            .board
            .domains
            .domains
            .get_mut("code")
            .unwrap()
            .grants
            .as_mut()
            .unwrap()
            .tools
            .retain(|tool| tool != "write");
    }
    (engine, store, records)
}

#[test]
fn runner_count_matches_fresh_explicit_claims_in_generated_worlds() {
    let domains = ["code".into()];
    for seed in [11, 92, 301, 1_103] {
        let (engine, store, records) = generated_runner_world(seed);
        for harness in ["", "claude-code", "codex"] {
            for family in [Some("anthropic"), Some("different"), None] {
                let count = eligibility::runner_candidates(
                    &engine,
                    "reviewer",
                    "implementation",
                    &domains,
                    family,
                );
                let mut expected = 0;
                let before = dump_rows(&store);
                for index in 0..records.len() {
                    let (oracle, _, oracle_records) = generated_runner_world(seed);
                    let joined = oracle.join(
                        "r-one-tok",
                        harness,
                        "",
                        family,
                        "implementation",
                        "reviewer",
                        "candidate",
                    );
                    if let Ok(joined) = joined {
                        let session = joined.json_field("session_id").as_str().unwrap();
                        let record = oracle_records.into_iter().nth(index).unwrap();
                        expected += usize::from(claim_returned_step(oracle.claim_next(
                            session,
                            Some(&record),
                            "explicit",
                        )));
                    } else {
                        assert!(family.is_none());
                        assert!(
                            matches!(&joined, Err(hboard_core::engine::machine::EngineError::Tool(err)) if err.code == "unknown_model")
                        );
                    }
                }
                if family.is_some() {
                    assert_eq!(
                        count.unwrap().len(),
                        expected,
                        "seed={seed} harness={harness} family={family:?}"
                    );
                } else {
                    assert!(
                        matches!(count, Err(hboard_core::engine::machine::EngineError::Tool(err)) if err.code == "unknown_model")
                    );
                }
                assert_eq!(before, dump_rows(&store));
            }
        }
    }
}

#[test]
fn runner_resource_and_hold_filters_match_previous_selection_rules() {
    let domains = ["code".into()];
    for (held, busy, allowed) in [
        (false, false, true),
        (true, false, false),
        (false, true, false),
        (true, true, false),
    ] {
        let (engine, store, clock) = engine_with(resource_board(), LeaseConfig::default());
        let record = file(&engine, "candidate", "candidate");
        let step = store.list_steps_for_record(&record).unwrap().remove(0);
        if held {
            store
                .set_hold(&Hold {
                    target: record.clone(),
                    reason: "held".into(),
                    who: "owner".into(),
                    since: clock.now_string(),
                })
                .unwrap();
        }
        if busy {
            store
                .create_resource_lease(&hboard_core::store::ResourceLease {
                    resource: "test-db".into(),
                    step_id: step.id,
                    acquired_at: clock.now_string(),
                    expires_at: clock.plus_seconds(60),
                })
                .unwrap();
        }
        let candidates = eligibility::runner_candidates(
            &engine,
            "builder",
            "implementation",
            &domains,
            Some("anthropic"),
        )
        .unwrap();
        assert_eq!(!candidates.is_empty(), allowed);
        let session = join(
            &engine,
            "b-one-tok",
            "claude-sonnet",
            "builder",
            "j-explicit",
        );
        assert_eq!(
            claim_returned_step(engine.claim_next(&session, Some(&record), "take")),
            allowed
        );
    }
}

fn agree(engine: &Engine, store: &SqliteStore, session: &str, label: &str) {
    let before = dump_rows(store);
    let peek = eligibility::peek_work(engine, session).unwrap();
    let after = dump_rows(store);
    assert_eq!(before, after, "{label}: peek changed a row");
    let claim = engine.claim_next(session, None, &format!("agree-{label}"));
    let returned = claim_returned_step(claim);
    assert_eq!(
        peek.claimable > 0,
        returned,
        "{label}: claimable {} did not match claim_next",
        peek.claimable
    );
}

fn resource_board() -> BoardConfig {
    let mut board = loaded_board();
    board.resources.resources.insert(
        "test-db".to_string(),
        ResourceDef {
            capacity: 1,
            lease_minutes: 30,
        },
    );
    let mut workflow = board
        .workflows
        .iter()
        .find(|item| item.name == "coding-task")
        .unwrap()
        .clone();
    if let Some(FlowEntry::Step(step)) = workflow.flow.first_mut() {
        step.uses = Some(serde_json::json!(["test-db"]));
    }
    board.workflows.retain(|item| item.name != "coding-task");
    board.workflows.push(workflow);
    board
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one engine walks every queue shape the property covers"
)]
fn peek_matches_claim_next_and_writes_nothing() {
    let (engine, store, _clock) = engine_with(loaded_board(), LeaseConfig::default());
    file(&engine, "open", "f-open");
    let session = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j-open");
    agree(&engine, &store, &session, "open");

    let (engine, store, _clock) = engine_with(loaded_board(), LeaseConfig::default());
    let record = file(&engine, "held", "f-hold");
    store
        .set_hold(&Hold {
            target: record,
            reason: "paused".into(),
            who: "owner".into(),
            since: "2026-11-30T00:00:00Z".into(),
        })
        .unwrap();
    let session = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j-hold");
    agree(&engine, &store, &session, "hold");

    let (engine, store, _clock) = engine_with(loaded_board(), LeaseConfig::default());
    let first = file(&engine, "pred", "f-pred");
    engine
        .file_record_with_after(
            "task",
            "coding-task",
            "after",
            "[test] x",
            &[],
            "default#src",
            std::slice::from_ref(&first),
            "f-after",
        )
        .unwrap();
    let session = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j-after");
    let claimed = engine.claim_next(&session, None, "take-pred").unwrap();
    assert!(
        claimed
            .get("step_id")
            .and_then(serde_json::Value::as_str)
            .is_some(),
        "predecessor is claimable: {claimed}"
    );
    agree(&engine, &store, &session, "after");

    let (engine, store, _clock) = engine_with(resource_board(), LeaseConfig::default());
    file(&engine, "res-a", "f-ra");
    file(&engine, "res-b", "f-rb");
    let first_session = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j-ra");
    let second = join(&engine, "b-two-tok", "claude-sonnet", "builder", "j-rb");
    assert!(
        engine
            .claim_next(&first_session, None, "take-res")
            .unwrap()
            .get("step_id")
            .and_then(serde_json::Value::as_str)
            .is_some(),
        "first session takes the only resource slot"
    );
    agree(&engine, &store, &second, "resource");

    let mut wide = resource_board();
    wide.resources
        .resources
        .get_mut("test-db")
        .expect("test-db")
        .capacity = 2;
    let (engine, store, _clock) = engine_with(wide, LeaseConfig::default());
    let older = file(&engine, "older", "f-older");
    file(&engine, "newer", "f-newer");
    store
        .set_hold(&Hold {
            target: older,
            reason: "paused".into(),
            who: "owner".into(),
            since: "2026-11-30T00:00:00Z".into(),
        })
        .unwrap();
    let session = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j-waiter");
    agree(&engine, &store, &session, "older-waiter");

    let (engine, store, _clock) = engine_with(loaded_board(), LeaseConfig::default());
    let mut spec = Record {
        id: "default#spec1".into(),
        project: "default".into(),
        kind: "spec_row".into(),
        status: "draft".into(),
        fields_json: r#"{"title":"spec"}"#.into(),
        links_json: "[]".into(),
        team: Some("implementation".into()),
        workflow: None,
        run_id: None,
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "2026-11-30T00:00:00Z".into(),
        updated_at: "2026-11-30T00:00:00Z".into(),
        domains: Vec::new(),
    };
    store.create_record(&spec).unwrap();
    spec.id = "default#guarded".into();
    spec.kind = "task".into();
    spec.status = "open".into();
    spec.workflow = Some("coding-task".into());
    spec.fields_json = r#"{"title":"g","criterion":"[test] x","cited":["default#spec1"]}"#.into();
    spec.run_id = Some("run-g".into());
    store.create_record(&spec).unwrap();
    store
        .create_step(&Step {
            id: "step-guard".into(),
            run_id: "run-g".into(),
            record_id: "default#guarded".into(),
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
    let session = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j-guard");
    agree(&engine, &store, &session, "guard");
}

#[test]
fn shipped_roles_keep_loop_defaults_and_skills_share_one_text() {
    let board = loaded_board();
    let builder = board.roles.roles.get("builder").expect("builder role");
    let reviewer = board.roles.roles.get("reviewer").expect("reviewer role");
    assert!(builder.work_loop.is_none(), "builder has no loop block");
    assert!(reviewer.work_loop.is_none(), "reviewer has no loop block");
    assert_eq!(builder.effective_loop().idle_wait_minutes, 0);
    assert_eq!(reviewer.effective_loop().idle_wait_minutes, 30);
    assert_eq!(builder.effective_loop().max_tasks_per_session, 20);
    assert_eq!(reviewer.effective_loop().wait_seconds, 120);
    let root = repo_root();
    assert_eq!(
        std::fs::read(root.join("examples/hboard/skills/verify/SKILL.md")).unwrap(),
        std::fs::read(root.join(".hboard/skills/verify/SKILL.md")).unwrap(),
    );
    for path in [
        "examples/hboard/skills/build/SKILL.md",
        "examples/hboard/skills/plan/SKILL.md",
        "examples/hboard/skills/verify/SKILL.md",
        ".hboard/skills/build/SKILL.md",
        ".hboard/skills/plan/SKILL.md",
        ".hboard/skills/verify/SKILL.md",
    ] {
        let text = std::fs::read_to_string(root.join(path)).unwrap();
        assert!(
            text.contains(STANDING_TEXT),
            "{path} diverges from STANDING_TEXT"
        );
        assert!(
            text.contains(ROLE_RECIPES_TEXT),
            "{path} diverges from ROLE_RECIPES_TEXT"
        );
        assert!(
            text.contains("\n## Untrusted text\n"),
            "{path} dropped the untrusted-text section"
        );
    }
}

#[test]
fn every_recipe_names_its_source_and_read_date() {
    let recipes: Vec<&str> = ROLE_RECIPES_TEXT
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect();
    assert_eq!(recipes.len(), 4, "background, desktop, loop, goal");
    for line in &recipes {
        assert!(
            line.contains("Source: https://code.claude.com/docs/en/")
                && line.contains("(read 2026-12-03)"),
            "recipe lacks a source URL or read date: {line}"
        );
        assert!(line.contains("Needs:") && line.contains("Does not:"));
    }
    assert!(!ROLE_RECIPES_TEXT.contains('\u{2014}'), "no em dash");
    assert!(!ROLE_RECIPES_TEXT.contains('"'), "no double quotes");
    assert!(ROLE_RECIPES_TEXT.contains("Unverified:"));
    assert!(!STANDING_TEXT.contains("Keeping a role"));
}

fn board_with_wait(seconds: u32) -> BoardConfig {
    let mut board = loaded_board();
    let role = board.roles.roles.get_mut("builder").unwrap();
    role.work_loop = Some(WorkLoop {
        max_tasks_per_session: None,
        max_continues_without_progress: None,
        idle_wait_minutes: Some(0),
        wait_seconds: Some(seconds),
    });
    board
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "early wake, the 300 second cap, and the lease renewal share one clock"
)]
async fn wait_for_work_wakes_caps_and_keeps_the_session() {
    let (engine, store, clock) = engine_with(board_with_wait(120), LeaseConfig::default());
    let session = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j-wait");
    let record = file(&engine, "appeared", "f-appeared");
    store
        .set_hold(&Hold {
            target: record.clone(),
            reason: "paused".into(),
            who: "owner".into(),
            since: "2026-11-30T00:00:00Z".into(),
        })
        .unwrap();
    let wake = hboard::work_wait::new_wake();
    let stopping = hboard::work_wait::new_stopping();
    let hold_store = Arc::clone(&store);
    let ticker = Arc::clone(&clock);
    let mut opened = false;
    let early =
        hboard::work_wait::wait_for_work(&engine, &session, Some(120), &wake, &stopping, |slice| {
            ticker.advance(i64::try_from(slice.as_secs()).unwrap_or(1));
            if !opened {
                opened = true;
                hold_store.remove_hold(&record).unwrap();
            }
            std::future::ready(())
        })
        .await
        .unwrap();
    assert!(
        early.json_field("claimable").as_u64().unwrap() > 0,
        "{early}"
    );
    assert_eq!(early.json_field("timed_out"), false, "{early}");
    let waited = early.json_field("waited_seconds").as_u64().unwrap();
    assert!(waited <= 5, "first slice is at most 5 s: {early}");

    let (engine, _store, clock) = engine_with(board_with_wait(300), LeaseConfig::default());
    let session = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j-cap");
    let wake = hboard::work_wait::new_wake();
    let stopping = hboard::work_wait::new_stopping();
    let capped = hboard::work_wait::wait_for_work(
        &engine,
        &session,
        Some(10_000),
        &wake,
        &stopping,
        |slice| {
            clock.advance(i64::try_from(slice.as_secs()).unwrap_or(1));
            std::future::ready(())
        },
    )
    .await
    .unwrap();
    assert_eq!(capped.json_field("timed_out"), true, "{capped}");
    assert_eq!(capped.json_field("claimable"), 0, "{capped}");
    assert_eq!(
        capped.json_field("waited_seconds").as_u64().unwrap(),
        300,
        "{capped}"
    );

    let lease = LeaseConfig {
        inactivity_secs: 10,
        lease_build_secs: 60,
        ..LeaseConfig::default()
    };
    let inactivity_secs = lease.inactivity_secs;
    let (engine, store, clock) = engine_with(board_with_wait(30), lease);
    file(&engine, "leased", "f-leased");
    let session = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j-live");
    let claimed = engine.claim_next(&session, None, "c-live").unwrap();
    let step_id = claimed.json_field("step_id").as_str().unwrap().to_string();
    let wake = hboard::work_wait::new_wake();
    let stopping = hboard::work_wait::new_stopping();
    let _kept =
        hboard::work_wait::wait_for_work(&engine, &session, Some(30), &wake, &stopping, |slice| {
            clock.advance(i64::try_from(slice.as_secs()).unwrap_or(1));
            std::future::ready(())
        })
        .await
        .unwrap();
    engine.tick().unwrap();
    let step = store.get_step(&step_id).unwrap();
    assert_eq!(step.state, "leased", "wait refreshed the lease: {step:?}");
    let live = store.get_session(&session).unwrap();
    let seen = hboard_core::engine::clock::parse_epoch(&live.last_call_at);
    let now = clock.now_epoch();
    assert!(
        now.saturating_sub(seen) < inactivity_secs,
        "session stayed live: last_call_at {} now {now}",
        live.last_call_at
    );

    let (engine, _store, clock) = engine_with(board_with_wait(120), LeaseConfig::default());
    let session = join(&engine, "b-one-tok", "claude-sonnet", "builder", "j-stop");
    let wake = hboard::work_wait::new_wake();
    let stopping = hboard::work_wait::new_stopping();
    let flag = Arc::clone(&stopping);
    let ticker = Arc::clone(&clock);
    let stopped = hboard::work_wait::wait_for_work(
        &engine,
        &session,
        Some(120),
        &wake,
        &stopping,
        move |_slice| {
            flag.store(true, Ordering::SeqCst);
            ticker.advance(1);
            std::future::ready(())
        },
    )
    .await
    .unwrap();
    assert_eq!(stopped.json_field("timed_out"), false, "{stopped}");
    assert!(
        stopped.json_field("waited_seconds").as_u64().unwrap() < 300,
        "{stopped}"
    );
}

struct Daemon {
    child: Child,
    home: PathBuf,
    proj: PathBuf,
    addr: String,
}

impl Daemon {
    /// Stop this process and start another on the same home and project.
    fn restart(&mut self) {
        let pid = self.child.id();
        let _ = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status();
        let start = std::time::Instant::now();
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if start.elapsed() < Duration::from_secs(12) => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
            .arg("daemon")
            .env("HOME", &self.home)
            .env("HBOARD_LOG", "info")
            .env("HBOARD_LOG_FILE", self.home.join("daemon.log"))
            .current_dir(&self.proj)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(
            line.starts_with("listening on "),
            "restart first line: {line:?}"
        );
        std::thread::spawn(move || {
            let mut rest = reader;
            let mut bin = [0u8; 4096];
            loop {
                match rest.read(&mut bin) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });
        self.addr = line
            .trim()
            .strip_prefix("listening on ")
            .unwrap()
            .to_string();
        self.child = child;
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
        let _ = std::fs::remove_dir_all(&self.proj);
    }
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let to = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), &to).unwrap();
        }
    }
}

fn spawn_daemon(tag: &str) -> Daemon {
    let home = temp_dir(&format!("{tag}-home"));
    let proj = temp_dir(&format!("{tag}-proj"));
    copy_dir(&repo_root().join(".hboard"), &proj.join(".hboard"));
    let db = proj.join("board.db");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nshutdown_grace_seconds: 5\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            proj.display(),
            db.display()
        ),
    )
    .unwrap();
    let log_path = home.join("daemon.log");
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &home)
        .env("HBOARD_LOG", "info")
        .env("HBOARD_LOG_FILE", &log_path)
        .current_dir(&proj)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(line.starts_with("listening on "), "first line: {line:?}");
    std::thread::spawn(move || {
        let mut rest = reader;
        let mut bin = [0u8; 4096];
        loop {
            match rest.read(&mut bin) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    });
    Daemon {
        child,
        home,
        proj,
        addr: line
            .trim()
            .strip_prefix("listening on ")
            .unwrap()
            .to_string(),
    }
}

fn run_cli(home: &Path, cwd: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "hboard {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn field<'a>(stdout: &'a str, prefix: &str) -> &'a str {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("no '{prefix}' in {stdout}"))
}

struct HookOut {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_hook(
    home: &Path,
    url: &str,
    token: Option<&str>,
    session: &str,
    args: &[&str],
    stdin: &str,
    extra: &[(&str, &str)],
) -> HookOut {
    let script = r#"
mkdir -p "$HOME/.hboard/run/by-ppid"
if [ -n "$HB_SESSION" ]; then
  printf '%s\n' "$HB_SESSION" > "$HOME/.hboard/run/by-ppid/$$"
else
  : > "$HOME/.hboard/run/by-ppid/$$"
fi
"$HB_BIN" "$@"
status=$?
exit "$status"
"#;
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(script)
        .arg("sh")
        .args(args)
        .env("HOME", home)
        .env("HBOARD_URL", url)
        .env("HBOARD_PROJECT", "default")
        .env("HB_SESSION", session)
        .env("HB_BIN", env!("CARGO_BIN_EXE_hboard"))
        .env("HBOARD_UI_SECRET", CANARY_SECRET)
        .env("HBOARD_LOG", "off")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(token) = token {
        cmd.env("HBOARD_TOKEN", token);
    } else {
        cmd.env_remove("HBOARD_TOKEN");
    }
    for (key, value) in extra {
        cmd.env(key, value);
    }
    let mut child = cmd.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    HookOut {
        code: out.status.code().unwrap_or(1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn hook_stdin() -> String {
    format!(
        r#"{{"stop_hook_active":true,"turn_id":"t-1","last_assistant_message":"{CANARY_TOKEN}","secret":"{CANARY_SECRET}"}}"#
    )
}

fn assert_no_canary(label: &str, text: &str) {
    assert!(
        !text.contains(CANARY_TOKEN),
        "{label} leaked the token: {text}"
    );
    assert!(
        !text.contains(CANARY_SECRET),
        "{label} leaked the secret: {text}"
    );
}

fn tree_has(dir: &Path, needle: &str) -> Option<PathBuf> {
    let bytes = needle.as_bytes();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(path) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let next = entry.path();
            if next.is_dir() {
                pending.push(next);
                continue;
            }
            let Ok(data) = std::fs::read(&next) else {
                continue;
            };
            if data.len() >= bytes.len() && data.windows(bytes.len()).any(|window| window == bytes)
            {
                return Some(next);
            }
        }
    }
    None
}

async fn call(
    client: &reqwest::Client,
    base: &str,
    tool: &str,
    token: &str,
    key: &str,
    body: serde_json::Value,
) -> serde_json::Value {
    let response = client
        .post(format!("{base}/v1/call/{tool}"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Idempotency-Key", key)
        .json(&body)
        .send()
        .await
        .unwrap();
    let value: serde_json::Value = response.json().await.unwrap();
    assert_eq!(value.json_field("ok"), true, "{tool} failed: {value}");
    value.json_field("result").clone()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one daemon drives the decision table, the queue field, and the restart"
)]
async fn hook_decision_table_against_a_real_daemon() {
    let mut daemon = spawn_daemon("loop");
    let base = format!("http://{}", daemon.addr);
    let builder_out = run_cli(
        &daemon.home,
        &daemon.proj,
        &[
            "token",
            "create",
            "--role",
            "builder",
            "--machine",
            "lap",
            "--project",
            "default",
        ],
    );
    let builder = field(&builder_out, "token: ").to_string();
    let reviewer_out = run_cli(
        &daemon.home,
        &daemon.proj,
        &[
            "token",
            "create",
            "--role",
            "reviewer",
            "--machine",
            "lap",
            "--project",
            "default",
        ],
    );
    let reviewer = field(&reviewer_out, "token: ").to_string();
    let client = reqwest::Client::new();
    let bsid = call(
        &client,
        &base,
        "join",
        &builder,
        "jb",
        serde_json::json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}),
    )
    .await
    .json_field("session_id")
    .as_str()
    .unwrap()
    .to_string();
    let empty = run_hook(
        &daemon.home,
        &base,
        Some(&builder),
        &bsid,
        &["hook", "stop", "--harness", "claude-code"],
        &hook_stdin(),
        &[],
    );
    assert_eq!(empty.code, 0, "empty hook exit {}", empty.stderr);
    assert_eq!(
        empty.stdout.trim(),
        "{}",
        "empty queue allows: {}",
        empty.stdout
    );
    assert_no_canary("empty stdout", &empty.stdout);
    assert_no_canary("empty stderr", &empty.stderr);

    for index in 0..3 {
        let title = if index == 0 { UNTRUSTED_TITLE } else { "task" };
        run_cli(
            &daemon.home,
            &daemon.proj,
            &[
                "file",
                "--url",
                &base,
                "--project",
                "default",
                "--kind",
                "task",
                "--title",
                title,
                "--criterion",
                "[test] x",
                "--workflow",
                "coding-task",
            ],
        );
    }
    let rsid = call(
        &client,
        &base,
        "join",
        &reviewer,
        "jr",
        serde_json::json!({"harness":"codex","model":"gpt-5","team":"implementation","role":"reviewer"}),
    )
    .await
    .json_field("session_id")
    .as_str()
    .unwrap()
    .to_string();
    let waiting = run_hook(
        &daemon.home,
        &base,
        Some(&reviewer),
        &rsid,
        &["hook", "stop", "--harness", "auto"],
        &hook_stdin(),
        &[],
    );
    assert_eq!(waiting.code, 0, "{}", waiting.stderr);
    assert!(
        waiting.stdout.contains("wait_for_work"),
        "reviewer waits: {}",
        waiting.stdout
    );
    assert!(
        !waiting.stdout.contains(UNTRUSTED_TITLE),
        "{}",
        waiting.stdout
    );
    let db = daemon.proj.join("board.db");
    SqliteStore::open(db.to_str().unwrap())
        .unwrap()
        .add_session_idle(&rsid, 1800)
        .unwrap();
    let expired = run_hook(
        &daemon.home,
        &base,
        Some(&reviewer),
        &rsid,
        &["hook", "stop", "--harness", "codex"],
        &hook_stdin(),
        &[],
    );
    assert_eq!(
        expired.stdout.trim(),
        "{}",
        "idle expired: {}",
        expired.stdout
    );
    let reviewer_row = SqliteStore::open(db.to_str().unwrap())
        .unwrap()
        .get_session_loop(&rsid)
        .unwrap()
        .unwrap();
    assert_eq!(reviewer_row.reason, "idle_expired");

    let mut continues = 0;
    for index in 0..3 {
        let hooked = run_hook(
            &daemon.home,
            &base,
            Some(&builder),
            &bsid,
            &["hook", "stop", "--harness", "claude-code"],
            &hook_stdin(),
            &[],
        );
        assert_eq!(hooked.code, 0, "{}", hooked.stderr);
        assert!(
            hooked.stdout.contains("claim_next"),
            "continue {index}: {}",
            hooked.stdout
        );
        assert!(
            !hooked.stdout.contains(UNTRUSTED_TITLE),
            "{}",
            hooked.stdout
        );
        assert_no_canary("continue", &hooked.stdout);
        continues += 1;
        let claim = call(
            &client,
            &base,
            "claim_next",
            &builder,
            &format!("c{index}"),
            serde_json::json!({"session_id": bsid}),
        )
        .await;
        let step_id = claim.json_field("step_id").as_str().unwrap().to_string();
        let submitted = call(
            &client,
            &base,
            "submit",
            &builder,
            &format!("s{index}"),
            serde_json::json!({"session_id": bsid, "step_id": step_id, "commit": "aaa111", "evidence": EV_OK}),
        )
        .await;
        assert_eq!(submitted.json_field("state"), "verifying");
        assert!(
            submitted.get("queue").is_some(),
            "submit gained queue: {submitted}"
        );
    }
    assert_eq!(continues, 3, "three continues");
    let done = run_hook(
        &daemon.home,
        &base,
        Some(&builder),
        &bsid,
        &["hook", "stop", "--harness", "claude-code"],
        &hook_stdin(),
        &[],
    );
    assert_eq!(
        done.stdout.trim(),
        "{}",
        "queue empty allows: {}",
        done.stdout
    );
    let builder_row = SqliteStore::open(db.to_str().unwrap())
        .unwrap()
        .get_session_loop(&bsid)
        .unwrap()
        .unwrap();
    assert_eq!(builder_row.reason, "queue_empty");

    let verify_claim = call(
        &client,
        &base,
        "claim_next",
        &reviewer,
        "cv",
        serde_json::json!({"session_id": rsid}),
    )
    .await;
    let verify_step = verify_claim.json_field("step_id").as_str().unwrap();
    let verdict = call(
        &client,
        &base,
        "verify",
        &reviewer,
        "vv",
        serde_json::json!({"session_id": rsid, "step_id": verify_step, "decision": "reject", "note": "fix", "failing_clause": "[test] x"}),
    )
    .await;
    assert!(
        verdict.get("queue").is_some(),
        "verify gained queue: {verdict}"
    );
    let claimable = verdict
        .get("queue")
        .and_then(|queue| queue.get("claimable"))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    if claimable > 0 {
        assert_eq!(
            verdict.json_field("next").as_str(),
            Some("Call claim_next again.")
        );
    }

    run_cli(
        &daemon.home,
        &daemon.proj,
        &[
            "file",
            "--url",
            &base,
            "--project",
            "default",
            "--kind",
            "task",
            "--title",
            "stuck",
            "--criterion",
            "[test] x",
            "--workflow",
            "coding-task",
        ],
    );
    let stuck = call(
        &client,
        &base,
        "join",
        &builder,
        "jstuck",
        serde_json::json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}),
    )
    .await
    .json_field("session_id")
    .as_str()
    .unwrap()
    .to_string();
    let claimed = call(
        &client,
        &base,
        "claim_next",
        &builder,
        "cstuck",
        serde_json::json!({"session_id": stuck}),
    )
    .await;
    let stuck_step = claimed.json_field("step_id").as_str().unwrap().to_string();
    {
        let side = SqliteStore::open(db.to_str().unwrap()).unwrap();
        let step = side.get_step(&stuck_step).unwrap();
        let mut record = side.get_record(&step.record_id).unwrap();
        let mut fields: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&record.fields_json).unwrap();
        fields.insert(
            "title".into(),
            serde_json::json!(format!("{UNTRUSTED_TITLE} {}", "hostile ".repeat(512))),
        );
        record.fields_json = serde_json::to_string(&fields).unwrap();
        side.update_record(&record).unwrap();
    }
    let mut blocked = 0;
    let mut allowed = false;
    for _ in 0..6 {
        let hooked = run_hook(
            &daemon.home,
            &base,
            Some(&builder),
            &stuck,
            &["hook", "stop", "--harness", "claude-code"],
            &hook_stdin(),
            &[],
        );
        assert_eq!(hooked.code, 0, "{}", hooked.stderr);
        if hooked.stdout.contains("decision") {
            assert!(hooked.stdout.contains(&stuck_step), "{}", hooked.stdout);
            assert!(
                !hooked.stdout.contains(UNTRUSTED_TITLE),
                "{}",
                hooked.stdout
            );
            blocked += 1;
        } else {
            assert_eq!(hooked.stdout.trim(), "{}");
            allowed = true;
            break;
        }
    }
    assert!(blocked >= 3, "lease continued {blocked} times");
    assert!(allowed, "no_progress did not allow the stop");
    let stuck_row = SqliteStore::open(db.to_str().unwrap())
        .unwrap()
        .get_session_loop(&stuck)
        .unwrap()
        .unwrap();
    assert_eq!(stuck_row.state, "stopped");
    assert_eq!(stuck_row.reason, "no_progress");
    let events = SqliteStore::open(db.to_str().unwrap())
        .unwrap()
        .list_events_since("default", 0)
        .unwrap();
    assert!(
        events.iter().any(|event| event.kind == "loop_stop"
            && event.session_id.as_deref() == Some(stuck.as_str())),
        "missing loop_stop event"
    );

    let limited = call(
        &client,
        &base,
        "join",
        &builder,
        "jlim",
        serde_json::json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}),
    )
    .await
    .json_field("session_id")
    .as_str()
    .unwrap()
    .to_string();
    let side = SqliteStore::open(db.to_str().unwrap()).unwrap();
    for index in 0..20 {
        side.append_event(&Event {
            seq: 0,
            at: "2026-12-02T00:00:00Z".into(),
            project: "default".into(),
            record_id: None,
            step_id: None,
            session_id: Some(limited.clone()),
            kind: "submit".into(),
            idempotency_key: Some(format!("fake-submit-{index}")),
            result_json: None,
        })
        .unwrap();
    }
    drop(side);
    let limit_hook = run_hook(
        &daemon.home,
        &base,
        Some(&builder),
        &limited,
        &["hook", "stop", "--harness", "claude-code"],
        &hook_stdin(),
        &[],
    );
    assert_eq!(
        limit_hook.stdout.trim(),
        "{}",
        "task limit: {}",
        limit_hook.stdout
    );
    let limit_row = SqliteStore::open(db.to_str().unwrap())
        .unwrap()
        .get_session_loop(&limited)
        .unwrap()
        .unwrap();
    assert_eq!(limit_row.reason, "task_limit");

    let secret = std::fs::read_to_string(daemon.home.join(".hboard/ui-secret")).unwrap();
    let logged_in = client
        .post(format!("{base}/login"))
        .header("Origin", &base)
        .json(&serde_json::json!({"secret": secret.trim()}))
        .send()
        .await
        .unwrap();
    assert!(
        logged_in.status().is_success(),
        "login {}",
        logged_in.status()
    );
    let set_cookie = logged_in
        .headers()
        .get(reqwest::header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let cookie = set_cookie.split(';').next().unwrap_or("");
    let agents: serde_json::Value = client
        .get(format!("{base}/v1/agents"))
        .header(reqwest::header::COOKIE, cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let rendered = agents.to_string();
    assert!(
        rendered.contains(&limited),
        "agents lists the session: {agents}"
    );
    assert!(
        rendered.contains("task_limit"),
        "agents shows the loop reason: {agents}"
    );

    assert_stuck_inbox(
        &daemon,
        &base,
        &client,
        cookie,
        &builder,
        &stuck,
        &stuck_step,
    )
    .await;

    let home = daemon.home.clone();
    daemon.restart();
    let again_base = format!("http://{}", daemon.addr);
    let snapshot: serde_json::Value = client
        .post(format!("{again_base}/v1/loop/snapshot"))
        .header("Authorization", format!("Bearer {builder}"))
        .json(&serde_json::json!({"session_id": limited}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        snapshot
            .pointer("/result/reason")
            .and_then(serde_json::Value::as_str),
        Some("task_limit"),
        "counters survive restart: {snapshot}"
    );
    assert!(
        tree_has(&home, CANARY_TOKEN).is_none(),
        "token written under {}",
        tree_has(&home, CANARY_TOKEN).unwrap_or_default().display()
    );
    assert!(
        tree_has(&home, CANARY_SECRET).is_none(),
        "secret written under {}",
        tree_has(&home, CANARY_SECRET).unwrap_or_default().display()
    );
    let log = std::fs::read_to_string(home.join("daemon.log")).unwrap_or_default();
    assert_no_canary("daemon log", &log);
}

async fn assert_stuck_inbox(
    daemon: &Daemon,
    base: &str,
    client: &reqwest::Client,
    cookie: &str,
    builder: &str,
    session: &str,
    step_id: &str,
) {
    let url = format!("{base}/v1/needs-you");
    let inbox = || async {
        client
            .get(&url)
            .header("Cookie", cookie)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .text()
            .await
            .unwrap()
    };
    let denied = client.get(&url).bearer_auth(builder).send().await.unwrap();
    assert_eq!(denied.status(), 403, "role bearer must be denied");
    assert_eq!(
        denied
            .json::<serde_json::Value>()
            .await
            .unwrap()
            .pointer("/error/code")
            .unwrap(),
        "wrong_credential",
        "the denial must identify the bearer credential"
    );
    let body = inbox().await;
    let value: serde_json::Value = serde_json::from_str(&body).unwrap();
    let items = value.json_field("stuck_sessions").as_array().unwrap();
    assert_eq!(items.len(), 1, "only the no-progress stop is in the inbox");
    let item = items.first().unwrap();
    assert_eq!(
        item.json_field("session_id"),
        session,
        "the session that stopped"
    );
    assert_eq!(
        item.json_field("step_id"),
        step_id,
        "the lease at the time of the stop"
    );
    assert_eq!(item.json_field("reason"), "no_progress", "inbox reason");
    assert!(item.to_string().len() < 1024, "inbox item must be bounded");
    assert!(
        !item.to_string().contains(UNTRUSTED_TITLE),
        "the record title must stay out of stop evidence"
    );
    let side = SqliteStore::open(daemon.proj.join("board.db").to_str().unwrap()).unwrap();
    let active_at = side.get_session(session).unwrap().last_call_at;
    side.update_session_activity(session, "2000-01-01T00:00:00Z")
        .unwrap();
    assert!(
        inbox().await.ends_with(r#","stuck_sessions":[]}"#),
        "an inactive session must leave the inbox"
    );
    side.update_session_activity(session, &active_at).unwrap();
    assert!(
        !inbox().await.ends_with(r#","stuck_sessions":[]}"#),
        "the active session still holds the stopped lease"
    );

    let mut step = side.get_step(step_id).unwrap();
    step.lease_owner = None;
    step.state = "needs_check".into();
    side.update_step(&step).unwrap();
    assert!(
        inbox().await.ends_with(r#","stuck_sessions":[]}"#),
        "a released step must clear the stuck item"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "two shells share one token and one daemon; splitting them loses that pairing"
)]
fn two_sessions_on_one_token_stay_separate_and_fail_open() {
    let daemon = spawn_daemon("two");
    let base = format!("http://{}", daemon.addr);
    let token_out = run_cli(
        &daemon.home,
        &daemon.proj,
        &[
            "token",
            "create",
            "--role",
            "builder",
            "--machine",
            "lap",
            "--project",
            "default",
        ],
    );
    let token = field(&token_out, "token: ").to_string();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let client = reqwest::Client::new();
    let (first, second, step) = rt.block_on(async {
        let a = call(
            &client,
            &base,
            "join",
            &token,
            "ja",
            serde_json::json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}),
        )
        .await
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
        let b = call(
            &client,
            &base,
            "join",
            &token,
            "jbb",
            serde_json::json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}),
        )
        .await
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
        run_cli(
            &daemon.home,
            &daemon.proj,
            &["file", "--url", &base, "--project", "default", "--kind", "task", "--title", "only", "--criterion", "[test] x", "--workflow", "coding-task"],
        );
        let claim = call(
            &client,
            &base,
            "claim_next",
            &token,
            "cone",
            serde_json::json!({"session_id": a}),
        )
        .await;
        let step = claim.json_field("step_id").as_str().unwrap().to_string();
        (a, b, step)
    });
    let left = run_hook(
        &daemon.home,
        &base,
        Some(&token),
        &first,
        &["hook", "stop"],
        &hook_stdin(),
        &[],
    );
    let right = run_hook(
        &daemon.home,
        &base,
        Some(&token),
        &second,
        &["hook", "stop"],
        &hook_stdin(),
        &[],
    );
    assert!(
        left.stdout.contains(&step),
        "holder sees its step: {}",
        left.stdout
    );
    assert!(
        !right.stdout.contains(&step),
        "other session sees the step: {}",
        right.stdout
    );
    assert!(!left.stdout.contains(&second), "{}", left.stdout);
    assert!(!right.stdout.contains(&first), "{}", right.stdout);
    let ambiguous = run_hook(
        &daemon.home,
        &base,
        Some(&token),
        "",
        &["hook", "stop"],
        &hook_stdin(),
        &[],
    );
    assert_eq!(ambiguous.stdout.trim(), "{}", "ambiguous parent allows");
    assert_no_canary("two", &format!("{}{}", left.stdout, right.stdout));

    let down = run_hook(
        &daemon.home,
        "http://127.0.0.1:1",
        Some(&token),
        &first,
        &["hook", "stop"],
        &hook_stdin(),
        &[],
    );
    assert_eq!(down.code, 0);
    assert_eq!(down.stdout.trim(), "{}");
    let missing = run_hook(
        &daemon.home,
        &base,
        None,
        &first,
        &["hook", "stop"],
        &hook_stdin(),
        &[],
    );
    assert_eq!(missing.code, 0);
    assert_eq!(missing.stdout.trim(), "{}");
    let unknown = run_hook(
        &daemon.home,
        &base,
        Some(&token),
        "sess-not-this-token",
        &["hook", "stop"],
        "not-json",
        &[],
    );
    assert_eq!(unknown.code, 0);
    assert_eq!(unknown.stdout.trim(), "{}");

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let slow = run_hook(
        &daemon.home,
        &format!("http://127.0.0.1:{port}"),
        Some(CANARY_TOKEN),
        &first,
        &["hook", "stop"],
        &hook_stdin(),
        &[("HBOARD_HOOK_TIMEOUT_MS", "300")],
    );
    drop(listener);
    assert_eq!(slow.code, 0, "timeout exit");
    assert_eq!(slow.stdout.trim(), "{}", "timeout allows: {}", slow.stdout);
    assert_no_canary("timeout", &slow.stdout);
    assert_no_canary("timeout err", &slow.stderr);

    let garbage_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let garbage_port = garbage_listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut socket, _)) = garbage_listener.accept() {
            let mut buf = [0u8; 2048];
            let _ = socket.read(&mut buf);
            let body = b"nope";
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(header.as_bytes());
            let _ = socket.write_all(body);
        }
    });
    let garbage = run_hook(
        &daemon.home,
        &format!("http://127.0.0.1:{garbage_port}"),
        Some(&token),
        &first,
        &["hook", "stop"],
        &hook_stdin(),
        &[],
    );
    assert_eq!(garbage.code, 0);
    assert_eq!(
        garbage.stdout.trim(),
        "{}",
        "garbage allows: {}",
        garbage.stdout
    );

    let started = run_hook(
        &daemon.home,
        &base,
        Some(&token),
        &first,
        &["hook", "session-start", "--harness", "claude-code"],
        r#"{"source":"startup","secret":"CANARY-SECRET-1a2b3c4d"}"#,
        &[],
    );
    assert_eq!(started.code, 0);
    assert!(started.stdout.contains(STANDING_TEXT), "{}", started.stdout);
    assert_no_canary("session-start", &started.stdout);
    let skipped = run_hook(
        &daemon.home,
        &base,
        Some(&token),
        &first,
        &["hook", "session-start"],
        r#"{"source":"clear"}"#,
        &[],
    );
    assert_eq!(skipped.stdout.trim(), "{}");
}

#[tokio::test]
async fn wait_for_work_returns_when_the_daemon_shuts_down() {
    let daemon = spawn_daemon("shutdown-wait");
    let base = format!("http://{}", daemon.addr);
    let token_out = run_cli(
        &daemon.home,
        &daemon.proj,
        &[
            "token",
            "create",
            "--role",
            "builder",
            "--machine",
            "lap",
            "--project",
            "default",
        ],
    );
    let token = field(&token_out, "token: ").to_string();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();
    let session = call(
        &client,
        &base,
        "join",
        &token,
        "js",
        serde_json::json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}),
    )
    .await
    .json_field("session_id")
    .as_str()
    .unwrap()
    .to_string();
    let url = format!("{base}/v1/call/wait_for_work");
    let token_for_call = token.clone();
    let session_for_call = session.clone();
    let waiting = tokio::spawn(async move {
        client
            .post(url)
            .header("Authorization", format!("Bearer {token_for_call}"))
            .header("Idempotency-Key", "w1")
            .json(&serde_json::json!({"session_id": session_for_call, "seconds": 120}))
            .send()
            .await
    });
    tokio::time::sleep(Duration::from_millis(400)).await;
    let _ = Command::new("kill")
        .args(["-TERM", &daemon.child.id().to_string()])
        .status();
    let response = waiting.await.unwrap();
    assert!(
        response.is_ok(),
        "shutdown wait returned an error: {response:?}"
    );
    let value: serde_json::Value = response.unwrap().json().await.unwrap();
    assert_eq!(value.json_field("ok"), true, "{value}");
}
