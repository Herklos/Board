#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! H4: a seeded invariant test. An in-tree xorshift generator (no rand crate)
//! drives random sequences of operations over three builders, two reviewers
//! of different families and two projects. After EVERY operation the
//! invariants I1-I15 are checked on both stores; the first failure prints the
//! seed and the operation trace.
//!
//! Defaults: 200 seeds (`HBOARD_SEEDS=n` overrides, `HBOARD_SEED=k` reruns one
//! seed). On failure the seed is printed; the test panics.

use hboard::JsonField;
use hboard_core::config::workflows::{BoardConfig, FlowEntry, ResourceDef};
use hboard_core::engine::clock::{format_epoch, parse_epoch, Clock, FakeClock};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::engine::pm::{self, LinkItem};
use hboard_core::store::{Agent, Event, RecordFilter, Session, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// xorshift64* PRNG — in-tree, no rand crate.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        let n = u64::try_from(v.len()).expect("len fits");
        let idx = usize::try_from(self.below(n)).expect("index fits");
        v.get(idx).expect("in range")
    }
}

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

const CANARY_TOKEN: &str = "CANARY-tkn-7f3a9d";
const CANARY_TEXT: &str = "CANARY-txt-51ce02";

struct Proj {
    name: String,
    engine: Engine,
    store: Arc<SqliteStore>,
    _dir: CleanDir,
}

struct CleanDir(std::path::PathBuf);
impl Drop for CleanDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct World {
    projs: Vec<Proj>,
    clock: Arc<FakeClock>,
    sessions: Vec<(usize, String)>, // (project idx, session id)
    records: Vec<(usize, String)>,
    rng: Rng,
    trace: Vec<String>,
}

fn mk_project(name: &str, clock: Arc<FakeClock>, tokens: &[(&str, &str, &str, &str)]) -> Proj {
    // tokens: (id, role, machine, raw token)
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("hboard-h4-{}-{}-{}", name, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cleanup = CleanDir(dir.clone());
    let store = Arc::new(SqliteStore::open(dir.join("board.db").to_str().unwrap()).unwrap());
    let mut board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    // N4: give the invariant world one resource used by the coding-task
    // builder step, so the random ops below acquire and release leases and
    // I10 is actually exercised.
    board.resources.resources.insert(
        "test-db".to_string(),
        ResourceDef {
            capacity: 2,
            lease_minutes: 30,
        },
    );
    if let Some(wf) = board.workflows.iter_mut().find(|w| w.name == "coding-task") {
        if let Some(FlowEntry::Step(se)) = wf.flow.first_mut() {
            se.uses = Some(serde_json::json!(["test-db"]));
        }
    }
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        clock,
        EngineConfig {
            board,
            project: name.to_string(),
            ..EngineConfig::default()
        },
    );
    for (id, role, machine, tok) in tokens {
        store
            .create_agent(&Agent {
                id: id.to_string(),
                role: role.to_string(),
                machine: machine.to_string(),
                token_hash: hash_token(tok),
                last_seen_at: None,
                project: String::new(),
                created_at: None,
                revoked_at: None,
                memberships: None,
            })
            .unwrap();
    }
    Proj {
        name: name.to_string(),
        engine,
        store,
        _dir: cleanup,
    }
}

const BUILDERS: [(&str, &str); 3] = [
    ("b0", "b0-CANARY-tkn-7f3a9d-x0"),
    ("b1", "b1-CANARY-tkn-7f3a9d-x1"),
    ("b2", "b2-CANARY-tkn-7f3a9d-x2"),
];
const REVIEWERS: [(&str, &str); 2] = [
    ("r0", "r0-CANARY-tkn-7f3a9d-y0"),
    ("r1", "r1-CANARY-tkn-7f3a9d-y1"),
];

fn new_world(seed: u64) -> World {
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let mut projs = Vec::new();
    for name in ["alpha", "beta"] {
        let mut toks: Vec<(&str, &str, &str, &str)> = Vec::new();
        for (id, tok) in BUILDERS {
            toks.push((id, "builder", "m", tok));
        }
        for (id, tok) in REVIEWERS {
            toks.push((id, "reviewer", "m", tok));
        }
        projs.push(mk_project(
            name,
            std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
            &toks,
        ));
    }
    World {
        projs,
        clock,
        sessions: Vec::new(),
        records: Vec::new(),
        rng: Rng::new(seed),
        trace: Vec::new(),
    }
}

impl World {
    fn key(&mut self, seed: u64, op: usize) -> String {
        format!("s{}-op{}-{}", seed, op, self.rng.next())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "each op is one match over the operation set"
    )]
    #[expect(
        clippy::many_single_char_names,
        reason = "the scenario uses one-letter record ids"
    )]
    fn do_op(&mut self, seed: u64, op: usize) {
        let proj = usize::try_from(
            self.rng
                .below(u64::try_from(self.projs.len()).expect("len fits")),
        )
        .expect("index fits");
        let choice = self.rng.below(14);
        let k = self.key(seed, op);
        let desc = format!("op{op} proj{proj} choice{choice} key{k}");
        self.trace.push(desc);
        let sid_opt = self.random_session(proj);
        let sid_role = self.random_session_of_role(proj, "reviewer");
        let w = self.projs.get_mut(proj).expect("project");
        let e = &w.engine;
        match choice {
            0 | 1 => {
                // join a random actor
                let (id, tok) = if self.rng.below(2) == 0 {
                    *self.rng.pick(&BUILDERS)
                } else {
                    *self.rng.pick(&REVIEWERS)
                };
                let role = if BUILDERS.iter().any(|(b, _)| *b == id) {
                    "builder"
                } else {
                    "reviewer"
                };
                let model = if role == "builder" {
                    "claude-sonnet"
                } else if id == "r0" {
                    "gpt-5"
                } else {
                    "gemini-2"
                };
                if let Ok(r) = e.join(tok, "harness", model, None, "implementation", role, &k) {
                    let sid = r.json_field("session_id").as_str().unwrap().to_string();
                    self.sessions.push((proj, sid));
                }
            }
            2 | 3 => {
                // claim with a random known session (or a bogus one: injection)
                let sid = if self.sessions.is_empty() || self.rng.below(5) == 0 {
                    "sess-bogus".to_string()
                } else {
                    let (p, s) = self.rng.pick(&self.sessions).clone();
                    if p == proj {
                        s
                    } else {
                        "sess-bogus".to_string()
                    }
                };
                let rec = if self.records.is_empty() || self.rng.below(3) == 0 {
                    None
                } else {
                    let (p, r) = self.rng.pick(&self.records).clone();
                    if p == proj {
                        Some(r)
                    } else {
                        None
                    }
                };
                let _ = e.claim_next(&sid, rec.as_deref(), &k);
            }
            4 => {
                // heartbeat on a random step of this project
                if let Some(s) = sid_opt {
                    if let Ok(steps) = w.store.list_steps_by_state(&w.name, "leased") {
                        if let Some(st) = steps.first() {
                            let _ = e.heartbeat(&s, &st.id, &k);
                        }
                    }
                }
            }
            5 => {
                // submit a step leased by a random session
                if let Ok(steps) = w.store.list_steps_by_state(&w.name, "leased") {
                    if let Some(st) = steps.first() {
                        if let Some(owner) = &st.lease_owner {
                            let ev = r#"{"check":"cargo test","exit_code":0}"#.to_string();
                            let _ = e.submit(owner, &st.id, "aaa111", &ev, &k);
                        }
                    }
                }
            }
            6 => {
                // verify with a random reviewer session
                if let Some(s) = sid_role {
                    if let Ok(steps) = w.store.list_steps_by_state(&w.name, "leased") {
                        if let Some(st) = steps.first() {
                            let decision = *self.rng.pick(&["accept", "reject", "blocked"]);
                            let fc = if decision == "reject" {
                                Some("[test] x")
                            } else {
                                None
                            };
                            let _ = e.verify(&s, &st.id, decision, Some("note"), None, fc, &k);
                        }
                    }
                }
            }
            7 => {
                // request approval on a leased step held by a random session
                if let Ok(steps) = w.store.list_steps_by_state(&w.name, "leased") {
                    if let Some(st) = steps.first() {
                        if let Some(owner) = &st.lease_owner {
                            let _ = e.request_approval(owner, &st.id, "a summary", &k);
                        }
                    }
                }
            }
            8 => {
                // decide a random pending approval
                if let Ok(aps) = w.store.list_pending_approvals(&w.name) {
                    if let Some(a) = aps.first() {
                        let d = *self.rng.pick(&["approve", "decline"]);
                        let _ = e.decide_approval(&a.id, d, Some("ok"), &k);
                    }
                }
            }
            9 => {
                // hold a random record or team
                let target = if !self.records.is_empty() && self.rng.below(2) == 0 {
                    let (p, r) = self.rng.pick(&self.records).clone();
                    if p == proj {
                        r
                    } else {
                        "team:implementation".to_string()
                    }
                } else {
                    "team:implementation".to_string()
                };
                let _ = e.hold(&target, "random hold", "tester", &k);
            }
            10 => {
                let target = if self.rng.below(2) == 0 {
                    "team:implementation".to_string()
                } else if !self.records.is_empty() {
                    let (p, r) = self.rng.pick(&self.records).clone();
                    if p == proj {
                        r
                    } else {
                        "team:implementation".to_string()
                    }
                } else {
                    "team:implementation".to_string()
                };
                let _ = e.release(&target, &k);
            }
            11 => {
                // clock advance, sometimes backwards
                let delta = i64::try_from(self.rng.below(7200)).expect("delta fits")
                    - if self.rng.below(8) == 0 { 3600 } else { 0 };
                self.clock.advance(delta);
            }
            12 => {
                let _ = e.tick();
            }
            _ => {
                // file a new record (or an invalid call: injection)
                let title = format!("T{op}");
                if let Ok(r) = e.file_record(
                    "task",
                    "coding-task",
                    &title,
                    "[test] x",
                    &[],
                    &format!("{}#src", w.name),
                    &k,
                ) {
                    if let Some(rid) = r.get("record_id").and_then(|v| v.as_str()) {
                        self.records.push((proj, rid.to_string()));
                    }
                }
            }
        }
    }

    fn random_session(&mut self, proj: usize) -> Option<String> {
        let v: Vec<&String> = self
            .sessions
            .iter()
            .filter(|(p, _)| *p == proj)
            .map(|(_, s)| s)
            .collect();
        if v.is_empty() {
            None
        } else {
            Some((*self.rng.pick(&v)).clone())
        }
    }

    fn random_session_of_role(&mut self, proj: usize, role: &str) -> Option<String> {
        // Sessions carry a role via the store.
        let w = self.projs.get(proj).expect("project");
        let mut out = Vec::new();
        for (p, s) in &self.sessions {
            if *p == proj {
                if let Ok(sess) = w.store.get_session(s) {
                    if sess.role == role {
                        out.push(s.clone());
                    }
                }
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(self.rng.pick(&out).clone())
        }
    }
}

const OPEN_STATES: [&str; 4] = ["queued", "leased", "awaiting_approval", "needs_check"];
const ALL_STATES: [&str; 10] = [
    "queued",
    "leased",
    "awaiting_approval",
    "accepted",
    "rejected",
    "needs_check",
    "held",
    "done",
    "blocked",
    "failed",
];

fn all_steps(store: &SqliteStore, project: &str) -> Vec<hboard_core::store::Step> {
    let mut out = Vec::new();
    for st in ALL_STATES {
        if let Ok(mut v) = store.list_steps_by_state(project, st) {
            out.append(&mut v);
        }
    }
    out
}

fn all_events(store: &SqliteStore, project: &str) -> Vec<hboard_core::store::Event> {
    let mut out = Vec::new();
    let mut since = 0i64;
    loop {
        let batch = store.list_events_since(project, since).unwrap();
        if batch.is_empty() {
            break;
        }
        since = batch.last().unwrap().seq + 1;
        out.extend(batch);
    }
    out
}

/// Resources named by the pinned flow entry at `flow_index`.
fn step_uses(engine: &Engine, workflow: &str, flow_index: i64) -> Vec<String> {
    let Some(wf) = engine
        .config
        .board
        .workflows
        .iter()
        .find(|w| w.name == workflow)
    else {
        return Vec::new();
    };
    let Ok(idx) = usize::try_from(flow_index) else {
        return Vec::new();
    };
    let Some(FlowEntry::Step(entry)) = wf.flow.get(idx) else {
        return Vec::new();
    };
    entry
        .uses
        .as_ref()
        .and_then(|uses| uses.as_array())
        .map_or_else(Vec::new, |items| {
            items
                .iter()
                .filter_map(|value| value.as_str().map(ToString::to_string))
                .collect()
        })
}

/// Epoch seconds for a daemon timestamp. `None` when it does not parse.
fn stamp(value: &str) -> Option<i64> {
    if !value.ends_with('Z') {
        return None;
    }
    let epoch = parse_epoch(value);
    if epoch == 0 {
        None
    } else {
        Some(epoch)
    }
}

/// Sequence of the record's `file` event. That order matches `steps.rowid`
/// for the step created when the record is filed. `Step` does not carry `rowid`.
fn file_seq(events: &[Event], record_id: &str) -> Option<i64> {
    events
        .iter()
        .find(|event| event.kind == "file" && event.record_id.as_deref() == Some(record_id))
        .map(|event| event.seq)
}

/// I12 (DN-92): an active lease is not newer than a still-reserved waiter
/// on the same resource.
///
/// Newer means a later `file` event and a strictly later `created_at`.
/// Equal timestamps are not a violation. A session of the waiter's role and
/// team reserves it with no timeout. With no such session the reservation
/// lasts until `created_at` plus that resource's `lease_minutes`.
fn i12_older_reserved_waiter(
    store: &SqliteStore,
    engine: &Engine,
    project: &str,
    now: &str,
    sessions: &[Session],
    events: &[Event],
) -> Vec<String> {
    let mut violations = Vec::new();
    let now_epoch = parse_epoch(now);
    let queued = store.list_steps_by_state(project, "queued").unwrap();
    let verifying = store.list_steps_by_state(project, "verifying").unwrap();
    for (name, def) in &engine.config.board.resources.resources {
        let leases = store.list_resource_leases(name).unwrap();
        for lease in leases
            .iter()
            .filter(|lease| lease.expires_at.as_str() > now)
        {
            let Ok(holder) = store.get_step(&lease.step_id) else {
                continue;
            };
            let Ok(holder_rec) = store.get_record(&holder.record_id) else {
                continue;
            };
            if holder_rec.project != project {
                continue;
            }
            let Some(holder_at) = stamp(&holder_rec.created_at) else {
                continue;
            };
            let Some(holder_seq) = file_seq(events, &holder.record_id) else {
                continue;
            };
            for waiter in queued.iter().chain(verifying.iter()) {
                if waiter.id == holder.id
                    || (waiter.state == "verifying" && waiter.lease_owner.is_some())
                {
                    continue;
                }
                let Ok(rec) = store.get_record(&waiter.record_id) else {
                    continue;
                };
                if rec.project != project {
                    continue;
                }
                let Some(workflow) = rec.workflow.as_deref() else {
                    continue;
                };
                let overlaps = step_uses(engine, workflow, waiter.flow_index)
                    .iter()
                    .any(|used| used == name);
                if !overlaps {
                    continue;
                }
                let Some(waiter_at) = stamp(&rec.created_at) else {
                    continue;
                };
                let Some(waiter_seq) = file_seq(events, &waiter.record_id) else {
                    continue;
                };
                if waiter_at >= holder_at || waiter_seq >= holder_seq {
                    continue;
                }
                let claimable = sessions
                    .iter()
                    .any(|session| session.role == waiter.role && session.team == waiter.team);
                let window = def.lease_minutes.saturating_mul(60);
                let reserved = claimable || waiter_at.saturating_add(window) > now_epoch;
                if reserved {
                    violations.push(format!(
                        "I12: resource {name} is leased by step {} while older waiter {} is still reserved",
                        holder.id, waiter.id
                    ));
                }
            }
        }
    }
    violations
}

/// Check I1-I15 on one project store. Returns violations.
#[expect(clippy::too_many_lines, reason = "I1 through I15 are checked together")]
fn check(store: &SqliteStore, engine: &Engine, project: &str, now: &str) -> Vec<String> {
    let mut v = Vec::new();
    let steps = all_steps(store, project);
    let events = all_events(store, project);
    let records = store
        .list_records(&RecordFilter::default())
        .unwrap()
        .into_iter()
        .filter(|r| r.project == project)
        .collect::<Vec<_>>();
    let sessions = store.list_sessions().unwrap();

    // I1: a run has at most one open step.
    let mut open_per_run: std::collections::HashMap<&str, i64> = std::collections::HashMap::new();
    for s in &steps {
        if OPEN_STATES.contains(&s.state.as_str()) {
            *open_per_run.entry(&s.run_id).or_insert(0) += 1;
        }
    }
    for (run, n) in &open_per_run {
        if *n > 1 {
            v.push(format!("I1: run {run} has {n} open steps"));
        }
    }

    // I2: a lease owner exists only while leased, and at most one (by construction).
    for s in &steps {
        if s.state == "leased" {
            if s.lease_owner.is_none() || s.lease_expires_at.is_none() {
                v.push(format!("I2: leased step {} missing owner/expiry", s.id));
            }
        } else if s.lease_owner.is_some() {
            v.push(format!("I2: step {} in {} has an owner", s.id, s.state));
        }
    }

    // I3: every accepted step has an accept verdict from a session that is not
    // the submitter, and (independent role) of another family.
    for s in &steps {
        if s.state != "accepted" {
            continue;
        }
        let verdicts = store.list_verdicts_for_record(&s.record_id).unwrap();
        let acc = verdicts
            .iter()
            .find(|x| x.step_id == s.id && x.decision == "accept");
        let Some(verd) = acc else {
            v.push(format!("I3: accepted step {} has no accept verdict", s.id));
            continue;
        };
        let submit_ev = events
            .iter()
            .find(|e| e.kind == "submit" && e.step_id.as_deref() == Some(&s.id));
        if let Some(se) = submit_ev {
            if se.session_id.as_deref() == Some(&verd.verifier_session) {
                v.push(format!(
                    "I3: step {} accepted by its own submitter {}",
                    s.id, verd.verifier_session
                ));
            }
        }
        if engine.config.independent_roles.contains(&s.role) {
            let vf = sessions
                .iter()
                .find(|x| x.id == verd.verifier_session)
                .map(|x| x.model_family.clone());
            let sf = submit_ev
                .and_then(|e| e.session_id.clone())
                .and_then(|sid| {
                    sessions
                        .iter()
                        .find(|x| x.id == sid)
                        .map(|x| x.model_family.clone())
                });
            if let (Some(a), Some(b)) = (vf, sf) {
                if a == b {
                    v.push(format!("I3: step {} verified by same family {a}", s.id));
                }
            }
        }
    }

    // I4: loop counts never exceed max_loops.
    for s in &steps {
        if s.attempt > s.max_attempts {
            v.push(format!(
                "I4: step {} attempt {} > max {}",
                s.id, s.attempt, s.max_attempts
            ));
        }
    }

    // I5: event idempotency keys are unique.
    let mut keys: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for e in &events {
        if let Some(k) = &e.idempotency_key {
            if !keys.insert(k.as_str()) {
                v.push(format!("I5: duplicate event key {k}"));
            }
        }
    }

    // I6: a run is done exactly when its last flow entry is accepted.
    for rec in &records {
        let Some(run_id) = &rec.run_id else { continue };
        let Ok(run) = store.get_run(run_id) else {
            continue;
        };
        let mut run_steps: Vec<&hboard_core::store::Step> =
            steps.iter().filter(|s| &s.run_id == run_id).collect();
        run_steps.sort_by_key(|s| s.flow_index);
        if let Some(last) = run_steps.last() {
            let should_be_done = last.state == "accepted";
            if (run.state == "done") != should_be_done {
                v.push(format!(
                    "I6: run {} state {} but last step {} is {}",
                    run_id, run.state, last.id, last.state
                ));
            }
        }
    }

    // I7: no step is leased on a record/team that has a hold predating the
    // claim. Compared by event seq (monotonic), not by timestamp, because the
    // clock may legitimately jump backwards (B6).
    let holds = store.list_holds().unwrap();
    for h in &holds {
        for s in &steps {
            if s.state != "leased" {
                continue;
            }
            let on_record = s.record_id == h.target;
            let on_team = h.target == format!("team:{}", s.team);
            if !(on_record || on_team) {
                continue;
            }
            // The current hold corresponds to the LAST hold event for the
            // target (earlier ones may have been released).
            let hold_ev = events
                .iter()
                .rev()
                .find(|e| e.kind == "hold" && e.record_id.as_deref() == Some(&h.target));
            let claim_ev = events
                .iter()
                .find(|e| e.kind == "claim" && e.step_id.as_deref() == Some(&s.id));
            if let (Some(he), Some(ce)) = (hold_ev, claim_ev) {
                if he.seq < ce.seq {
                    v.push(format!(
                        "I7: step {} claimed at seq {} under hold on {} from seq {}",
                        s.id, ce.seq, h.target, he.seq
                    ));
                }
            }
        }
    }

    // I8: a verdict's digest equals the record's frozen digest.
    for rec in &records {
        if let Some(frozen) = &rec.frozen_digest {
            for verd in store.list_verdicts_for_record(&rec.id).unwrap() {
                if verd.digest != *frozen {
                    v.push(format!(
                        "I8: verdict {} digest mismatch on {}",
                        verd.id, rec.id
                    ));
                }
            }
        }
    }

    // I9: no canary (token or text) appears in any text column.
    let canaries = [CANARY_TOKEN, CANARY_TEXT];
    let mut scan = String::new();
    for rec in &records {
        scan.push_str(&rec.fields_json);
        scan.push_str(&rec.links_json);
    }
    for e in &events {
        if let Some(r) = &e.result_json {
            scan.push_str(r);
        }
    }
    for a in store.list_pending_approvals(project).unwrap() {
        scan.push_str(&a.summary);
        if let Some(n) = &a.note {
            scan.push_str(n);
        }
    }
    for rec in &records {
        for f in store.list_facts_for_record(&rec.id).unwrap() {
            scan.push_str(&f.text);
        }
    }
    for h in &holds {
        scan.push_str(&h.reason);
    }
    for c in canaries {
        if scan.contains(c) {
            v.push(format!("I9: canary {c} leaked into a text column"));
        }
    }

    // I10 (N4): active resource leases per resource never exceed capacity.
    for (name, def) in &engine.config.board.resources.resources {
        let leases = store.list_resource_leases(name).unwrap();
        let active = i64::try_from(
            leases
                .iter()
                .filter(|l| l.expires_at.as_str() > now)
                .count(),
        )
        .expect("count fits");
        if active > def.capacity {
            v.push(format!(
                "I10: resource {name} has {active} active leases > capacity {}",
                def.capacity
            ));
        }
    }

    // I11 (W10-1): a withdrawn record has no open hold on itself.
    for rec in &records {
        if rec.status == "withdrawn" && holds.iter().any(|h| h.target == rec.id) {
            v.push(format!(
                "I11: withdrawn record {} still has an open hold",
                rec.id
            ));
        }
    }

    v.extend(i12_older_reserved_waiter(
        store, engine, project, now, &sessions, &events,
    ));
    // I13 (PL-20): every stored ships_in target is a record.
    for rec in &records {
        for link in pm::parse_links(&rec.links_json) {
            let LinkItem::Typed { link_type, target } = link else {
                continue;
            };
            if link_type == "ships_in" && !records.iter().any(|other| other.id == target) {
                v.push(format!("I13: {} ships_in missing target {target}", rec.id));
            }
        }
    }

    // I14 (PL-23): an approved revision still matches the pointer.
    for rec in &records {
        match store.content_pointer_verifies(&rec.id) {
            Ok(true) => {}
            Ok(false) => v.push(format!(
                "I14: approved revision of {} does not verify",
                rec.id
            )),
            Err(error) => v.push(format!("I14: pointer check failed for {}: {error}", rec.id)),
        }
    }

    // I15: an answered question has an answer and an answerer. A withdrawn
    // question is not on a leased step that still has a lease owner.
    // I12 is the resource-waiter reservation (DN-92). I13 is ships_in. I14 is the pointer.
    match store.list_questions(project) {
        Ok(questions) => {
            for q in questions {
                let has_answer = q.answer.as_ref().is_some_and(|s| !s.is_empty());
                let has_answerer = q.answered_by.as_ref().is_some_and(|s| !s.is_empty());
                if q.state == "answered" && !(has_answer && has_answerer) {
                    v.push(format!(
                        "I15: answered question {} has no answer or answerer",
                        q.id
                    ));
                }
                if q.state == "withdrawn" {
                    if let Ok(step) = store.get_step(&q.step_id) {
                        if step.state == "leased" && step.lease_owner.is_some() {
                            v.push(format!(
                                "I15: withdrawn question {} is on leased step {}",
                                q.id, step.id
                            ));
                        }
                    }
                }
            }
        }
        Err(e) => v.push(format!("list_questions: {e}")),
    }
    v
}

#[test]
fn seeded_invariants() {
    let seeds: Vec<u64> = if let Ok(one) = std::env::var("HBOARD_SEED") {
        vec![one.parse().unwrap()]
    } else {
        let n: u64 = std::env::var("HBOARD_SEEDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(200);
        (1..=n).collect()
    };
    let t0 = std::time::Instant::now();
    for seed in &seeds {
        let mut w = new_world(*seed);
        for op in 0..100 {
            w.do_op(*seed, op);
            let now = format_epoch(w.clock.now_epoch());
            for p in &w.projs {
                let v = check(&p.store, &p.engine, &p.name, &now);
                if !v.is_empty() {
                    eprintln!("SEED {seed} FAILED at op {op}");
                    eprintln!(
                        "trace: {:?}",
                        w.trace.get(..w.trace.len().min(20)).expect("in range")
                    );
                    panic!("seed {seed} op {op}: {v:?}");
                }
            }
        }
    }
    // Wall-clock is printed, not asserted: the seed count is the contract, and
    // elapsed time varies with the machine (a 2-core box needs ~40s for 200
    // seeds). Larger HBOARD_SEEDS runs take proportionally longer.
    eprintln!(
        "seeded_invariants: {} seeds, {} ops each, all invariants held ({:.1?} wall-clock)",
        seeds.len(),
        100,
        t0.elapsed()
    );
}
