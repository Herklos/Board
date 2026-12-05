//! Store conformance suite, enabled with the `testing` cargo feature.
//!
//! Any storage adapter must pass `run_store_conformance` unchanged. It
//! exercises every `Store` method: the M1 record/run/step lifecycle, event
//! idempotency, lease fields and the frozen digest, plus the auxiliary
//! tables (approvals, agents, sessions, schedules, holds, facts, landing
//! leases).

use crate::store::{
    Agent, Approval, Event, Fact, Hold, LandingLease, Record, RecordFilter, Run, Schedule, Session,
    SessionLoop, Step, Store, StoreError, Verdict,
};

fn ok<T, E>(r: Result<T, E>) -> Result<T, String>
where
    E: std::fmt::Display,
{
    r.map_err(|e| e.to_string())
}

fn sample_record() -> Record {
    Record {
        id: "default#1".into(),
        project: "default".into(),
        kind: "task".into(),
        status: "open".into(),
        fields_json: r#"{"title":"Add ping endpoint"}"#.into(),
        links_json: "[]".into(),
        team: Some("implementation".into()),
        workflow: Some("coding-task".into()),
        run_id: None,
        frozen_digest: Some("abc123".into()),
        hold_json: None,
        version: 1,
        created_at: "2026-11-30T00:00:00Z".into(),
        updated_at: "2026-11-30T00:00:00Z".into(),
        domains: Vec::new(),
    }
}

fn sample_step() -> Step {
    Step {
        id: "default#1:0".into(),
        run_id: "default#1:run".into(),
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
    }
}

/// Run the full conformance suite against any `Store` implementation.
///
/// # Errors
///
/// Returns a string naming the first `Store` behavior that does not match
/// the suite.
#[expect(
    clippy::too_many_lines,
    reason = "one sequence covers every Store method; splitting it hides a skipped table"
)]
pub fn run_store_conformance<S: Store>(store: &S) -> Result<(), String> {
    // Records: create, get, update (including frozen digest), filter.
    let mut rec = sample_record();
    ok(store.create_record(&rec))?;
    let got = ok(store.get_record("default#1"))?;
    if !got.fields_json.contains("Add ping endpoint") {
        return Err("record fields mismatch".into());
    }
    if got.frozen_digest.as_deref() != Some("abc123") {
        return Err("frozen digest not persisted".into());
    }
    rec.status = "in_progress".into();
    rec.frozen_digest = Some("def456".into());
    ok(store.update_record(&rec))?;
    let got = ok(store.get_record("default#1"))?;
    if got.status != "in_progress" || got.frozen_digest.as_deref() != Some("def456") {
        return Err("record update not persisted".into());
    }
    let list = ok(store.list_records(&RecordFilter {
        kind: Some("task".into()),
        status: Some("in_progress".into()),
        team: None,
        limit: None,
    }))?;
    if list.len() != 1 {
        return Err(format!("record filter returned {} rows", list.len()));
    }

    // Runs.
    let run = Run {
        id: "default#1:run".into(),
        record_id: "default#1".into(),
        workflow: "coding-task".into(),
        yaml_snapshot: "steps: []".into(),
        yaml_hash: "hash".into(),
        state: "running".into(),
        created_at: "2026-11-30T00:00:00Z".into(),
    };
    ok(store.create_run(&run))?;
    ok(store.update_run_state("default#1:run", "done"))?;
    if ok(store.get_run("default#1:run"))?.state != "done" {
        return Err("run state not persisted".into());
    }

    // Steps: lifecycle, lease fields, queued listing.
    let mut step = sample_step();
    ok(store.create_step(&step))?;
    let queued = ok(store.list_queued_steps("default", "builder", "implementation"))?;
    if queued.len() != 1 {
        return Err("queued step not listed".into());
    }
    step.state = "claimed".into();
    step.lease_owner = Some("sess-1".into());
    step.lease_expires_at = Some("2026-11-30T01:00:00Z".into());
    ok(store.update_step(&step))?;
    let got = ok(store.get_step("default#1:0"))?;
    if got.lease_owner.as_deref() != Some("sess-1") {
        return Err("lease owner not persisted".into());
    }
    let by_state = ok(store.list_steps_by_state("default", "claimed"))?;
    if by_state.len() != 1 {
        return Err("step state listing wrong".into());
    }

    // Verdicts.
    let verdict = Verdict {
        id: "v1".into(),
        step_id: "default#1:0".into(),
        record_id: "default#1".into(),
        decision: "accept".into(),
        reason_code: None,
        failing_clause: None,
        note: None,
        commit_sha: "c0ffee".into(),
        digest: "def456".into(),
        verifier_session: "sess-2".into(),
        created_at: "2026-11-30T00:01:00Z".into(),
    };
    ok(store.create_verdict(&verdict))?;
    let found = ok(store.find_verdict("default#1:0", "c0ffee", "accept"))?;
    if found.is_none() {
        return Err("verdict not found".into());
    }
    if ok(store.list_verdicts_for_record("default#1"))?.len() != 1 {
        return Err("verdict listing wrong".into());
    }

    // Events: append and idempotent lookup by key.
    let ev = Event {
        seq: 0,
        at: "2026-11-30T00:00:01Z".into(),
        project: "default".into(),
        record_id: Some("default#1".into()),
        step_id: Some("default#1:0".into()),
        session_id: Some("sess-1".into()),
        kind: "claim".into(),
        idempotency_key: Some("key-1".into()),
        result_json: Some("{}".into()),
    };
    let seq = ok(store.append_event(&ev))?;
    let Some(again) = ok(store.get_event_by_key("key-1"))? else {
        return Err("event idempotency key lookup failed".into());
    };
    if again.seq != seq {
        return Err("event idempotency key lookup failed".into());
    }
    if ok(store.list_events_since("default", 0))?.len() != 1 {
        return Err("event listing wrong".into());
    }

    // Approvals.
    let approval = Approval {
        id: "appr-1".into(),
        step_id: "default#1:0".into(),
        summary: "spec change".into(),
        summary_hash: "hash".into(),
        state: "pending".into(),
        decided_by: None,
        decided_at: None,
        note: None,
        created_at: None,
    };
    ok(store.create_approval(&approval))?;
    if ok(store.list_pending_approvals("default"))?.len() != 1 {
        return Err("pending approvals wrong".into());
    }

    // Agents (role tokens).
    let agent = Agent {
        id: "builder-laptop".into(),
        role: "builder".into(),
        machine: "laptop".into(),
        token_hash: "hash-of-token".into(),
        last_seen_at: None,
        project: String::new(),
        created_at: None,
        revoked_at: None,
        memberships: None,
    };
    ok(store.create_agent(&agent))?;
    if ok(store.get_agent_by_token_hash("hash-of-token"))?.is_none() {
        return Err("agent token lookup failed".into());
    }
    ok(store.update_agent_seen("builder-laptop", "2026-11-30T00:02:00Z"))?;
    ok(store.delete_agent("builder", "laptop"))?;
    if ok(store.get_agent_by_token_hash("hash-of-token"))?.is_some() {
        return Err("agent delete failed".into());
    }
    // S3: soft revoke hides the token from auth but keeps the row visible to
    // the owner list.
    ok(store.create_agent(&Agent {
        id: "reviewer-desktop".into(),
        role: "reviewer".into(),
        machine: "desktop".into(),
        token_hash: "hash-of-token-2".into(),
        last_seen_at: None,
        project: String::new(),
        created_at: Some("1700000000".into()),
        revoked_at: None,
        memberships: None,
    }))?;
    ok(store.revoke_agent("reviewer", "desktop", "1700000100"))?;
    if ok(store.get_agent_by_token_hash("hash-of-token-2"))?.is_some() {
        return Err("revoked token still authenticates".into());
    }
    if !ok(store.list_agents())?.is_empty() {
        return Err("revoked agent still listed as active".into());
    }
    // Adapters with soft revoke list the row with its stamp; adapters whose
    // default revoke is a hard delete simply do not list it. Both are valid.
    let all = ok(store.list_agents_with_revoked())?;
    if all
        .iter()
        .any(|a| a.id == "reviewer-desktop" && a.revoked_at.is_none())
    {
        return Err("revoked agent listed without a revoked stamp".into());
    }

    // Sessions.
    let session = Session {
        id: "sess-1".into(),
        agent_id: "builder-laptop".into(),
        role: "builder".into(),
        team: "implementation".into(),
        harness: "claude-code".into(),
        model: "model-x".into(),
        model_family: "family-x".into(),
        machine: "laptop".into(),
        joined_at: "2026-11-30T00:00:00Z".into(),
        last_call_at: "2026-11-30T00:00:00Z".into(),
        skill: None,
    };
    ok(store.create_session(&session))?;
    ok(store.update_session_activity("sess-1", "2026-11-30T00:03:00Z"))?;
    if ok(store.list_sessions())?.len() != 1 {
        return Err("session listing wrong".into());
    }

    // Schedules.
    let sch = Schedule {
        id: "sched-1".into(),
        workflow: "coding-task".into(),
        cron: "0 9 * * *".into(),
        next_fire_at: "2026-11-30T09:00:00Z".into(),
        catch_up: "skip".into(),
    };
    ok(store.create_schedule(&sch))?;
    if ok(store.list_due_schedules("2026-11-30T10:00:00Z"))?.len() != 1 {
        return Err("due schedule not listed".into());
    }
    ok(store.update_schedule_fire("sched-1", "2026-12-01T09:00:00Z"))?;

    // Holds.
    let hold = Hold {
        target: "default#1".into(),
        reason: "review".into(),
        who: "owner".into(),
        since: "2026-11-30T00:00:00Z".into(),
    };
    ok(store.set_hold(&hold))?;
    if ok(store.get_hold("default#1"))?.is_none() {
        return Err("hold not set".into());
    }
    ok(store.remove_hold("default#1"))?;
    if ok(store.get_hold("default#1"))?.is_some() {
        return Err("hold not removed".into());
    }

    // Facts.
    let fact = Fact {
        id: "fact-1".into(),
        record_id: "default#1".into(),
        kind: "judgement".into(),
        author_session: "sess-1".into(),
        text: "looks good".into(),
        supersedes: None,
        created_at: "2026-11-30T00:04:00Z".into(),
    };
    ok(store.create_fact(&fact))?;
    if ok(store.list_facts_for_record("default#1"))?.len() != 1 {
        return Err("fact listing wrong".into());
    }

    // Landing leases.
    let lease = LandingLease {
        project: "default".into(),
        trunk: "main".into(),
        holder_session: Some("sess-1".into()),
        lease_expires_at: Some("2026-11-30T01:00:00Z".into()),
    };
    ok(store.set_landing_lease(&lease))?;
    let got = ok(store.get_landing_lease("default", "main"))?;
    match got {
        Some(lease) if lease.holder_session.as_deref() == Some("sess-1") => {}
        _ => return Err("landing lease not persisted".into()),
    }

    Ok(())
}

/// Transaction semantics every adapter must satisfy (C2).
///
/// # Errors
///
/// Returns a string naming the first transaction behavior that does not match
/// the suite.
///
/// # Panics
///
/// Panics inside a `catch_unwind` to prove a panic rolls the transaction back.
/// That panic is caught. A panic that escapes the catch is a failed suite, not
/// an adapter error.
pub fn run_transaction_conformance<S: Store>(store: &S) -> Result<(), String> {
    // Commit is visible.
    let v = store
        .transact(&mut |tx| {
            tx.create_record(&sample_record())
                .map_err(|e| serde_json::json!({"err": e.to_string()}))?;
            Ok(serde_json::json!({"done": true}))
        })
        .map_err(|e| e.to_string())?;
    if v.get("done").and_then(serde_json::Value::as_bool) != Some(true) {
        return Err("commit did not return the closure value".into());
    }
    if store.get_record("default#1").is_err() {
        return Err("committed write not visible".into());
    }
    // Rollback on closure error is invisible.
    let before = store
        .list_records(&RecordFilter::default())
        .map_err(|e| e.to_string())?
        .len();
    let r = store.transact(&mut |tx| {
        tx.create_record(&Record {
            id: "default#rollback".into(),
            ..sample_record()
        })
        .map_err(|e| serde_json::json!({"err": e.to_string()}))?;
        Err(serde_json::json!({"err": "boom"}))
    });
    match r {
        Err(StoreError::Closure(m)) if m.contains("boom") => {}
        other => return Err(format!("expected Closure(boom), got {:?}", other.is_ok())),
    }
    if store.get_record("default#rollback").is_ok() {
        return Err("rolled-back write is visible".into());
    }
    let after = store
        .list_records(&RecordFilter::default())
        .map_err(|e| e.to_string())?
        .len();
    if before != after {
        return Err("rollback changed the record count".into());
    }
    // Nesting is refused.
    let nested = store.transact(&mut |tx| {
        let inner = tx.transact(&mut |_t2| Ok(serde_json::json!({})));
        match inner {
            Err(StoreError::Conflict(m)) if m.contains("nested_transaction") => {
                Ok(serde_json::json!({"nested_refused": true}))
            }
            _ => Err(serde_json::json!({"err": "nesting not refused"})),
        }
    });
    match nested {
        Ok(v) if v.get("nested_refused").and_then(serde_json::Value::as_bool) == Some(true) => {}
        _ => return Err("nested transaction was not refused".into()),
    }
    // Work-loop counters survive as their own rows. This stays before the
    // panic check: a panic inside transact poisons the connection mutex.
    if ok(store.get_session_loop("sess-1"))?.is_some() {
        return Err("missing session loop should be none".into());
    }
    ok(store.upsert_session_loop(&SessionLoop {
        session_id: "sess-1".into(),
        continues_without_progress: 2,
        idle_used_secs: 0,
        state: "working".into(),
        reason: String::new(),
        progress_seq: 4,
    }))?;
    ok(store.add_session_idle("sess-1", 15))?;
    let row = ok(store.get_session_loop("sess-1"))?.ok_or("session loop missing")?;
    if row.continues_without_progress != 2 || row.idle_used_secs != 15 || row.progress_seq != 4 {
        return Err(format!("session loop roundtrip failed: {row:?}"));
    }
    if ok(store.session_submit_count("sess-1"))? != 0 {
        return Err("submit count should start at 0".into());
    }
    if ok(store.session_progress_seq("sess-1"))? != 0 {
        return Err("progress seq should start at 0".into());
    }
    // Panic rolls back.
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = store.transact(&mut |tx| {
            tx.create_record(&Record {
                id: "default#panic".into(),
                ..sample_record()
            })
            .map_err(|e| serde_json::json!({"err": e.to_string()}))?;
            panic!("injected");
        });
    }));
    if r.is_ok() {
        return Err("panic was not propagated".into());
    }
    if store.get_record("default#panic").is_ok() {
        return Err("panic did not roll back".into());
    }
    Ok(())
}

/// H1/H4 board invariants I1 through I4, I11, and I15, checked against any Store after a crash or a
/// random sequence of calls. Returns one string per violated invariant.
#[expect(
    clippy::too_many_lines,
    reason = "each invariant is one block in a single pass over the store"
)]
pub fn check_invariants<S: Store>(store: &S, project: &str) -> Vec<String> {
    let mut violations = Vec::new();
    let states = [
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
    let mut steps: Vec<Step> = Vec::new();
    for st in states {
        match store.list_steps_by_state(project, st) {
            Ok(mut v) => steps.append(&mut v),
            Err(e) => violations.push(format!("list_steps_by_state({st}): {e}")),
        }
    }
    let records: Vec<Record> = match store.list_records(&RecordFilter::default()) {
        Ok(r) => r.into_iter().filter(|r| r.project == project).collect(),
        Err(e) => {
            violations.push(format!("list_records: {e}"));
            return violations;
        }
    };
    // I1: one holder per step — a leased step always has exactly one owner
    // and an expiry (lease_owner is a single Option by construction).
    for s in &steps {
        if s.state == "leased" {
            if s.lease_owner.is_none() {
                violations.push(format!("I1: step {} leased without owner", s.id));
            }
            if s.lease_expires_at.is_none() {
                violations.push(format!("I1: step {} leased without expiry", s.id));
            }
        }
    }
    // I2: no accepted step without an independent accepting verdict.
    for s in &steps {
        if s.state == "accepted" {
            let verdicts = match store.list_verdicts_for_record(&s.record_id) {
                Ok(v) => v,
                Err(e) => {
                    violations.push(format!("list_verdicts: {e}"));
                    continue;
                }
            };
            let accepting = verdicts
                .iter()
                .any(|v| v.step_id == s.id && v.decision == "accept");
            if !accepting {
                violations.push(format!(
                    "I2: step {} accepted without an accepting verdict",
                    s.id
                ));
            }
        }
    }
    // I3: no verdict on a stale commit — a verdict's digest must match the
    // record's frozen digest when one is frozen.
    for rec in &records {
        if let Some(frozen) = &rec.frozen_digest {
            let Ok(verdicts) = store.list_verdicts_for_record(&rec.id) else {
                continue;
            };
            for v in verdicts {
                if v.digest != *frozen {
                    violations.push(format!(
                        "I3: verdict {} on stale digest for {} (want {frozen})",
                        v.id, rec.id
                    ));
                }
            }
        }
    }
    // I4: event count equals the number of distinct idempotency keys.
    let mut events: Vec<Event> = Vec::new();
    let mut since = 0i64;
    loop {
        match store.list_events_since(project, since) {
            Ok(batch) => {
                if batch.is_empty() {
                    break;
                }
                since = batch.last().map_or(since, |e| e.seq) + 1;
                events.extend(batch);
            }
            Err(e) => {
                violations.push(format!("list_events_since: {e}"));
                break;
            }
        }
    }
    let mut keys: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut keyed = 0i64;
    for e in &events {
        if let Some(k) = &e.idempotency_key {
            keyed += 1;
            keys.insert(k.as_str());
        }
    }
    if i64::try_from(keys.len()).ok() != Some(keyed) {
        violations.push(format!(
            "I4: {keyed} events carry keys but only {} distinct keys",
            keys.len()
        ));
    }
    // I11: a withdrawn record has no open hold on itself. Successor holds
    // (predecessor_failed) live on the other record and stay.
    if let Ok(holds) = store.list_holds() {
        for rec in &records {
            if rec.status == "withdrawn" && holds.iter().any(|h| h.target == rec.id) {
                violations.push(format!(
                    "I11: withdrawn record {} still has an open hold",
                    rec.id
                ));
            }
        }
    }
    // I15: an answered question has an answer and an answerer. A withdrawn
    // question is not sitting on a leased step that still has a lease owner.
    // A verifying step may still carry lease_owner; that is not a holder.
    // I13 is ships_in and I14 is the content pointer; those live in the seeded checker.
    match store.list_questions(project) {
        Ok(questions) => {
            for q in questions {
                let answered = q.state == "answered";
                let has_answer = q.answer.as_ref().is_some_and(|s| !s.is_empty());
                let has_answerer = q.answered_by.as_ref().is_some_and(|s| !s.is_empty());
                if answered && !(has_answer && has_answerer) {
                    violations.push(format!(
                        "I15: answered question {} has no answer or answerer",
                        q.id
                    ));
                }
                if q.state == "withdrawn" {
                    if let Ok(step) = store.get_step(&q.step_id) {
                        if step.state == "leased" && step.lease_owner.is_some() {
                            violations.push(format!(
                                "I15: withdrawn question {} is on leased step {}",
                                q.id, step.id
                            ));
                        }
                    }
                }
            }
        }
        Err(e) => violations.push(format!("list_questions: {e}")),
    }
    violations
}

/// Check the durable immutable-write and verified-read content contract.
///
/// # Errors
///
/// Propagates adapter failures for operations required to succeed.
///
/// # Panics
///
/// Panics if the adapter violates the content contract.
pub fn content_conformance(
    store: &dyn crate::store::content::ContentStore,
) -> Result<(), StoreError> {
    use crate::store::content::{content_digest, Revision};

    let fields = serde_json::json!({"rank": 1, "decimal": 8.971_135_692_166_839e-150});
    let mut revision = Revision {
        doc_id: "content-suite-doc".into(),
        revision_id: "first".into(),
        digest: content_digest("hello", &fields),
        kind: "fixture".into(),
        body: "hello".into(),
        fields,
        links: serde_json::json!([{"kind": "cites", "target": "other"}]),
        author: "author".into(),
        created_at: "2026-12-02T00:00:00Z".into(),
    };
    assert!(
        store.content_capabilities().durable_write,
        "writes must be durable"
    );
    assert!(
        matches!(
            store.read_revision(&revision.doc_id, &revision.revision_id, &revision.digest),
            Err(StoreError::NotFound(_))
        ),
        "a missing revision must be reported"
    );
    store.put_revision(&revision)?;
    store.put_revision(&revision)?;
    assert_eq!(
        store.read_revision(&revision.doc_id, &revision.revision_id, &revision.digest)?,
        revision,
        "round trips preserve the complete revision"
    );
    assert!(
        matches!(
            store.read_revision(&revision.doc_id, &revision.revision_id, "wrong"),
            Err(StoreError::Conflict(_))
        ),
        "an unexpected digest must be refused"
    );
    let mut same_content = revision.clone();
    same_content.doc_id = "content-suite-other-doc".into();
    same_content.revision_id = "second".into();
    same_content.digest = content_digest(&same_content.body, &same_content.fields);
    store.put_revision(&same_content)?;
    assert_eq!(
        store.read_revision(
            &same_content.doc_id,
            &same_content.revision_id,
            &revision.digest
        )?,
        same_content,
        "identical content must have the same digest across document and revision IDs"
    );
    revision.body = "changed".into();
    assert!(
        matches!(store.put_revision(&revision), Err(StoreError::Conflict(_))),
        "content must match the supplied digest"
    );
    revision.digest = content_digest(&revision.body, &revision.fields);
    assert!(
        matches!(store.put_revision(&revision), Err(StoreError::Conflict(_))),
        "an existing revision cannot be replaced"
    );
    Ok(())
}
