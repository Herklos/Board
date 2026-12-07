//! `hboard hook stop` and `hboard hook session-start`.
//!
//! Both harnesses share [`hboard_core::engine::work_loop::decide`]. The hook
//! never traps a session: a missing daemon, a timeout, or a bad reply allows
//! the stop and exits 0. Tokens are read from the environment and are not
//! written to a file, a log line, an argument, or stdout.

use std::io::{Read, Write};
use std::time::Duration;

use hboard_core::engine::work_loop::{decide, DecideInput, Decision, LoopPhase, STANDING_TEXT};
use hboard_mcp::session_file;
use serde_json::{json, Value};

use crate::cli::HookAction;
use crate::up::home_dir;

/// Run one hook. The return value is the process exit code.
pub async fn run(action: HookAction, harness: &str) -> i32 {
    let body = read_stdin();
    match action {
        HookAction::SessionStart => write_stdout(&session_start_body(&body)),
        HookAction::Stop => {
            // `stop_hook_active` is parsed and ignored. Role limits are the stop.
            let _stop_hook_active = body.get("stop_hook_active");
            let harness = normalize_harness(harness, &body);
            write_stdout(&stop_body(harness).await);
        }
    }
    0
}

fn normalize_harness(flag: &str, body: &Value) -> &'static str {
    match flag {
        "claude-code" => "claude-code",
        "codex" => "codex",
        _ => {
            if body.get("turn_id").is_some() {
                "codex"
            } else {
                "claude-code"
            }
        }
    }
}

fn read_stdin() -> Value {
    let mut buf = Vec::new();
    let _ = std::io::stdin().take(1_048_576).read_to_end(&mut buf);
    serde_json::from_slice(&buf).unwrap_or_else(|_| json!({}))
}

fn session_start_body(body: &Value) -> Value {
    let source = body.get("source").and_then(Value::as_str).unwrap_or("");
    let matcher = body.get("matcher").and_then(Value::as_str).unwrap_or("");
    let wanted = matches!(source, "startup" | "resume" | "compact")
        || matches!(matcher, "startup" | "resume" | "compact");
    if !wanted {
        return json!({});
    }
    json!({
        "hookSpecificOutput": {
            "hookEventName": "SessionStart",
            "additionalContext": STANDING_TEXT,
        }
    })
}

async fn stop_body(_harness: &str) -> Value {
    // Both harnesses take `{"decision":"block","reason"}` on stdout, exit 0.
    let Some(session_id) = session_file::read_joined_session(&home_dir()) else {
        return allow_json();
    };
    let Some(token) = std::env::var("HBOARD_TOKEN").ok() else {
        return allow_json();
    };
    let url = match crate::up::resolve_url(None) {
        Ok(url) => url,
        Err(error) => {
            eprintln!("{error}");
            return allow_json();
        }
    };
    let project = std::env::var("HBOARD_PROJECT").ok();
    let budget = Duration::from_millis(hook_timeout_ms().min(9_000));
    let started = std::time::Instant::now();
    let Some(snapshot) = post_json(
        &url,
        "/v1/loop/snapshot",
        &token,
        project.as_deref(),
        &json!({ "session_id": session_id }),
        budget.saturating_sub(started.elapsed()),
    )
    .await
    else {
        return allow_json();
    };
    let Some(input) = input_from_snapshot(&snapshot) else {
        return allow_json();
    };
    let progress_seq = snapshot
        .pointer("/result/progress_seq")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let continues = input.continues_without_progress;
    let decision = decide(&input);
    let commit = commit_body(&session_id, &decision, progress_seq, continues);
    if let Some(payload) = commit {
        let left = budget.saturating_sub(started.elapsed());
        if post_json(
            &url,
            "/v1/loop/commit",
            &token,
            project.as_deref(),
            &payload,
            left,
        )
        .await
        .is_none()
        {
            return allow_json();
        }
    }
    match &decision {
        Decision::Continue { text, .. } => json!({ "decision": "block", "reason": text }),
        Decision::Allow { .. } => allow_json(),
    }
}

fn allow_json() -> Value {
    json!({})
}

fn commit_body(
    session_id: &str,
    decision: &Decision,
    progress_seq: i64,
    stored_continues: u32,
) -> Option<Value> {
    let (state, continues, reason, record_event) = match decision {
        Decision::Continue {
            phase,
            continues_without_progress,
            ..
        } => {
            let state = match phase {
                LoopPhase::Working => "working",
                LoopPhase::Waiting => "waiting",
                LoopPhase::Stopped => "stopped",
            };
            (state, *continues_without_progress, "", false)
        }
        Decision::Allow { record: false, .. } => return None,
        Decision::Allow {
            reason,
            record: true,
        } => (
            "stopped",
            stored_continues,
            reason.as_str(),
            reason.records_event(),
        ),
    };
    Some(json!({
        "session_id": session_id,
        "continues_without_progress": continues,
        "state": state,
        "reason": reason,
        "progress_seq": progress_seq,
        "record_event": record_event,
    }))
}

fn input_from_snapshot(value: &Value) -> Option<DecideInput> {
    if value.get("ok").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let result = value.get("result")?;
    if result.get("usable").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    Some(DecideInput {
        usable: true,
        leased_unsubmitted: result
            .get("leased_unsubmitted")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(str::to_string),
        claimable: u32_field(result, "claimable")?,
        progressed: result.get("progressed").and_then(Value::as_bool)?,
        tasks_submitted: u32_field(result, "tasks_submitted")?,
        continues_without_progress: u32_field(result, "continues_without_progress")?,
        idle_used_secs: u64_field(result, "idle_used_secs")?,
        max_tasks_per_session: u32_field(result, "max_tasks_per_session")?,
        max_continues_without_progress: u32_field(result, "max_continues_without_progress")?,
        idle_wait_minutes: u32_field(result, "idle_wait_minutes")?,
    })
}

fn u32_field(value: &Value, key: &str) -> Option<u32> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
}

fn u64_field(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_u64)
}

fn hook_timeout_ms() -> u64 {
    std::env::var("HBOARD_HOOK_TIMEOUT_MS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(8_000)
}

async fn post_json(
    url: &str,
    path: &str,
    token: &str,
    project: Option<&str>,
    body: &Value,
    timeout: Duration,
) -> Option<Value> {
    if timeout.is_zero() {
        return None;
    }
    let client = reqwest::Client::builder().timeout(timeout).build().ok()?;
    let mut req = client
        .post(format!("{}{}", url.trim_end_matches('/'), path))
        .bearer_auth(token)
        .header(
            "Idempotency-Key",
            format!("{:032x}", rand::random::<u128>()),
        );
    if let Some(project) = project {
        req = req.header("X-HBoard-Project", project);
    }
    let resp = req.json(body).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json().await.ok()
}

fn write_stdout(value: &Value) {
    let line = serde_json::to_string(value).unwrap_or_else(|_| "{}".to_string());
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}
