//! Work-loop waits and the hook's snapshot of one session.
//!
//! The wait runs here, in the daemon, so `hboard-core` stays free of tokio.
//! A `std` lock is never held across `.await`.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use hboard_core::config::workflows::EffectiveLoop;
use hboard_core::engine::eligibility::{self, Peek};
use hboard_core::engine::machine::{Engine, EngineError, ToolError};
use hboard_core::engine::work_loop::capped_wait_seconds;
use hboard_core::store::{Event, SessionLoop};
use serde_json::{json, Value};

use crate::api::server::ApiState;

/// Block until [`eligibility::peek_work`] would show claimable work, the cap
/// elapses, or `stopping` is set.
///
/// `sleeper` is the clock wait. Production passes `tokio::time::sleep`. Tests
/// pass a sleeper that advances a [`hboard_core::engine::clock::FakeClock`].
/// The configured maximum is 300 seconds, whatever the caller asks.
///
/// # Errors
///
/// Returns [`EngineError`] when the session cannot be renewed or read.
pub async fn wait_for_work<S, F>(
    engine: &Engine,
    session_id: &str,
    requested_seconds: Option<u64>,
    wake: &tokio::sync::Notify,
    stopping: &AtomicBool,
    mut sleeper: F,
) -> Result<Value, EngineError>
where
    F: FnMut(Duration) -> S,
    S: Future<Output = ()>,
{
    let session = engine.store.get_session(session_id).map_err(|_err| {
        tool(
            "no_session",
            "No session with that id. Join first.",
            "Call join first and keep the session id.",
        )
    })?;
    let limits = limits_for(engine, &session.role);
    let requested = requested_seconds.unwrap_or_else(|| u64::from(limits.wait_seconds));
    let cap = capped_wait_seconds(requested, limits.wait_seconds);
    let start = engine.clock.now_epoch();
    let deadline = start.saturating_add(i64::try_from(cap).unwrap_or(i64::MAX));
    loop {
        if stopping.load(Ordering::SeqCst) {
            let now = engine.clock.now_epoch();
            return finish(engine, session_id, 0, waited(start, now), false);
        }
        // Register before the peek so a wake that lands during the read is kept
        // only if a permit was stored. `notify_waiters` does not store one, so
        // the slice below is the fallback when the wake wins the race.
        let notified = wake.notified();
        tokio::pin!(notified);
        eligibility::renew_session(engine, session_id)?;
        let peek = eligibility::peek_work(engine, session_id)?;
        let now = engine.clock.now_epoch();
        let elapsed = waited(start, now);
        if peek.claimable > 0 || now >= deadline {
            let timed_out = peek.claimable == 0 && now >= deadline;
            return finish(engine, session_id, peek.claimable, elapsed, timed_out);
        }
        let left = deadline.saturating_sub(now).clamp(1, 5);
        let slice = u64::try_from(left).unwrap_or(5);
        tokio::select! {
            () = &mut notified => {}
            () = sleeper(Duration::from_secs(slice)) => {}
        }
    }
}

fn finish(
    engine: &Engine,
    session_id: &str,
    claimable: u32,
    waited_seconds: u64,
    timed_out: bool,
) -> Result<Value, EngineError> {
    if waited_seconds > 0 {
        let seconds = i64::try_from(waited_seconds).unwrap_or(i64::MAX);
        engine
            .store
            .add_session_idle(session_id, seconds)
            .map_err(EngineError::Store)?;
    }
    Ok(json!({
        "claimable": claimable,
        "waited_seconds": waited_seconds,
        "timed_out": timed_out,
    }))
}

fn waited(start: i64, now: i64) -> u64 {
    u64::try_from(now.saturating_sub(start)).unwrap_or(0)
}

/// What the Stop hook needs. `usable` is false when the session is not this token's.
///
/// # Errors
///
/// Returns [`EngineError::Tool`] when the token is refused and
/// [`EngineError::Store`] when a read fails.
pub fn snapshot(engine: &Engine, token: &str, session_id: &str) -> Result<Value, EngineError> {
    let agent = engine.authenticate(token)?;
    let Ok(session) = engine.store.get_session(session_id) else {
        return Ok(json!({ "usable": false }));
    };
    if session.agent_id != agent.id {
        return Ok(json!({ "usable": false }));
    }
    let peek = eligibility::peek_work(engine, session_id)?;
    let tasks = engine
        .store
        .session_submit_count(session_id)
        .map_err(EngineError::Store)?;
    let progress = engine
        .store
        .session_progress_seq(session_id)
        .map_err(EngineError::Store)?;
    let row = engine
        .store
        .get_session_loop(session_id)
        .map_err(EngineError::Store)?;
    let stored_seq = row.as_ref().map_or(0, |item| item.progress_seq);
    let limits = limits_for(engine, &session.role);
    Ok(json!({
        "usable": true,
        "leased_unsubmitted": peek.unsubmitted_step_id,
        "claimable": peek.claimable,
        "held_back": peek.held_back,
        "leased": leased_json(&peek),
        "tasks_submitted": tasks.max(0),
        "continues_without_progress": row.as_ref().map_or(0, |item| item.continues_without_progress),
        "idle_used_secs": row.as_ref().map_or(0, |item| item.idle_used_secs),
        "progressed": progress > stored_seq,
        "progress_seq": progress,
        "max_tasks_per_session": limits.max_tasks_per_session,
        "max_continues_without_progress": limits.max_continues_without_progress,
        "idle_wait_minutes": limits.idle_wait_minutes,
        "wait_seconds": limits.wait_seconds,
        "state": row.as_ref().map_or("working", |item| item.state.as_str()),
        "reason": row.as_ref().map_or("", |item| item.reason.as_str()),
    }))
}

fn leased_json(peek: &Peek) -> Vec<Value> {
    peek.leased
        .iter()
        .map(|item| {
            json!({
                "step_id": item.step_id,
                "record_id": item.record_id,
                "title": item.title,
            })
        })
        .collect()
}

/// Store the hook's decision. Does not change `idle_used_secs`.
///
/// # Errors
///
/// Returns [`EngineError::Tool`] when the token, session, or body is refused.
pub fn commit(engine: &Engine, token: &str, body: &Value) -> Result<Value, EngineError> {
    let session_id = body.get("session_id").and_then(Value::as_str).unwrap_or("");
    engine.authenticate_call(token, session_id)?;
    let continues = req_i64(body, "continues_without_progress")?;
    let progress_seq = req_i64(body, "progress_seq")?;
    let state = req_str(body, "state")?;
    let reason = req_str(body, "reason")?;
    if !matches!(state, "working" | "waiting" | "stopped") {
        return Err(tool(
            "bad_loop",
            "Loop state must be working, waiting, or stopped.",
            "Send the state the hook decided.",
        ));
    }
    if !matches!(
        reason,
        "" | "queue_empty" | "task_limit" | "no_progress" | "idle_expired"
    ) {
        return Err(tool(
            "bad_loop",
            "Loop reason is not one of the fixed reasons.",
            "Send a reason from the decision table.",
        ));
    }
    if continues < 0 || progress_seq < 0 {
        return Err(tool(
            "bad_loop",
            "Loop counters must be zero or greater.",
            "Send the counters from the snapshot.",
        ));
    }
    let existing = engine
        .store
        .get_session_loop(session_id)
        .map_err(EngineError::Store)?;
    let idle = existing.as_ref().map_or(0, |item| item.idle_used_secs);
    engine
        .store
        .upsert_session_loop(&SessionLoop {
            session_id: session_id.to_string(),
            continues_without_progress: continues,
            idle_used_secs: idle,
            state: state.to_string(),
            reason: reason.to_string(),
            progress_seq,
        })
        .map_err(EngineError::Store)?;
    let record_event = body
        .get("record_event")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if record_event && matches!(reason, "no_progress" | "task_limit") {
        write_stop_event(engine, session_id, reason, continues, progress_seq)?;
    }
    Ok(json!({ "ok": true }))
}

fn write_stop_event(
    engine: &Engine,
    session_id: &str,
    reason: &str,
    continues: i64,
    progress_seq: i64,
) -> Result<(), EngineError> {
    let mut key = format!("loop-stop:{session_id}:{reason}:{continues}");
    if reason == "no_progress" {
        use std::fmt::Write as _;
        let _ = write!(key, ":{progress_seq}");
    }
    if engine
        .store
        .get_event_by_key(&key)
        .map_err(EngineError::Store)?
        .is_some()
    {
        return Ok(());
    }
    let mut lease = None;
    if reason == "no_progress" {
        for state in ["leased", "verifying"] {
            let steps = engine
                .store
                .list_steps_by_state(&engine.config.project, state)
                .map_err(EngineError::Store)?;
            lease = steps
                .into_iter()
                .find(|step| step.lease_owner.as_deref() == Some(session_id));
            if lease.is_some() {
                break;
            }
        }
    }
    let result = json!({ "reason": reason, "continues": continues }).to_string();
    engine
        .store
        .append_event(&Event {
            seq: 0,
            at: engine.clock.now_string(),
            project: engine.config.project.clone(),
            record_id: lease.as_ref().map(|step| step.record_id.clone()),
            step_id: lease.map(|step| step.id),
            session_id: Some(session_id.to_string()),
            kind: "loop_stop".into(),
            idempotency_key: Some(key),
            result_json: Some(result),
        })
        .map_err(EngineError::Store)?;
    Ok(())
}

/// Loop limits for the token's role. An unknown role does not wait.
///
/// # Errors
///
/// Returns [`EngineError::Tool`] when the token is refused.
pub fn policy(engine: &Engine, token: &str) -> Result<Value, EngineError> {
    let agent = engine.authenticate(token)?;
    let limits = limits_for(engine, &agent.role);
    Ok(json!({
        "idle_wait_minutes": limits.idle_wait_minutes,
        "wait_seconds": limits.wait_seconds,
        "max_tasks_per_session": limits.max_tasks_per_session,
        "max_continues_without_progress": limits.max_continues_without_progress,
    }))
}

fn limits_for(engine: &Engine, role: &str) -> EffectiveLoop {
    engine.config.board.roles.roles.get(role).map_or(
        EffectiveLoop {
            max_tasks_per_session: 20,
            max_continues_without_progress: 3,
            idle_wait_minutes: 0,
            wait_seconds: 120,
        },
        hboard_core::config::workflows::Role::effective_loop,
    )
}

fn req_i64(body: &Value, key: &str) -> Result<i64, EngineError> {
    body.get(key).and_then(Value::as_i64).ok_or_else(|| {
        tool(
            "bad_loop",
            "A loop counter is missing.",
            "Send the snapshot counters.",
        )
    })
}

fn req_str<'a>(body: &'a Value, key: &str) -> Result<&'a str, EngineError> {
    body.get(key).and_then(Value::as_str).ok_or_else(|| {
        tool(
            "bad_loop",
            "A loop field is missing.",
            "Send the fields the hook decided.",
        )
    })
}

fn tool(code: &str, rule: &str, next: &str) -> EngineError {
    EngineError::Tool(ToolError {
        code: code.to_string(),
        rule: rule.to_string(),
        next: next.to_string(),
        key: None,
    })
}

/// HTTP body of `wait_for_work` after the caller has authenticated.
///
/// # Errors
///
/// Returns [`EngineError`] from [`wait_for_work`].
pub async fn run_wait_call(
    state: &ApiState,
    engine: &Engine,
    session_id: &str,
    requested_seconds: Option<u64>,
) -> Result<Value, EngineError> {
    wait_for_work(
        engine,
        session_id,
        requested_seconds,
        &state.work_wake,
        &state.stopping,
        tokio::time::sleep,
    )
    .await
}

/// Shared wake handle. Cloned into API state and the shutdown future.
#[must_use]
pub fn new_wake() -> Arc<tokio::sync::Notify> {
    Arc::new(tokio::sync::Notify::new())
}

/// Shared shutdown flag. Cloned into API state and the shutdown future.
#[must_use]
pub fn new_stopping() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}
