//! Axum HTTP server: /v1/call/<tool> for sessions, UI endpoints for the person.

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::engine::clock::SharedClock;
use crate::engine::machine::{Engine, EngineError};

/// Shared API state.
pub struct ApiState {
    pub engine: Arc<Engine>,
    pub clock: SharedClock,
    pub ui_secret: String,
}

/// Build the router.
pub fn router(state: Arc<ApiState>) -> Router {
    Router::new()
        .route("/v1/call/{tool}", post(call_tool))
        .route("/v1/needs-you", get(needs_you))
        .route("/v1/board", get(board))
        .route("/v1/events", get(events))
        .route("/", get(index))
        .with_state(state)
}

/// The one session endpoint: POST /v1/call/<tool>
async fn call_tool(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(tool): Path<String>,
    body: Option<Json<Value>>,
) -> impl IntoResponse {
    let body = body.map(|b| b.0).unwrap_or(json!({}));
    // Auth: role token only.
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if token.is_empty() {
        return (
            StatusCode::UNAUTHORIZED,
            Json(
                json!({ "ok": false, "error": { "code": "no_token", "rule": "A role token is required.", "next": "Set Authorization: Bearer <HBOARD_TOKEN>." } }),
            ),
        );
    }
    let idem = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| rand::random::<u64>().to_string());

    let result = dispatch(&state.engine, &tool, token, &body, &idem);
    match result {
        Ok(v) => (StatusCode::OK, Json(json!({ "ok": true, "result": v }))),
        Err(EngineError::Tool(e)) => (StatusCode::OK, Json(json!({ "ok": false, "error": e }))),
        Err(EngineError::Store(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(
                json!({ "ok": false, "error": { "code": "store", "rule": e.to_string(), "next": "Check daemon logs." } }),
            ),
        ),
    }
}

fn dispatch(
    engine: &Engine,
    tool: &str,
    token: &str,
    body: &Value,
    key: &str,
) -> Result<Value, EngineError> {
    let sid = body
        .get("session_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    match tool {
        "join" => engine.join(
            token,
            body.get("harness").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("model").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("model_family").and_then(|v| v.as_str()),
            body.get("team").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("role").and_then(|v| v.as_str()).unwrap_or(""),
            key,
        ),
        "claim_next" => engine.claim_next(sid, body.get("record_id").and_then(|v| v.as_str()), key),
        "heartbeat" => engine.heartbeat(
            sid,
            body.get("step_id").and_then(|v| v.as_str()).unwrap_or(""),
            key,
        ),
        "submit" => engine.submit(
            sid,
            body.get("step_id").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("commit").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("evidence").and_then(|v| v.as_str()).unwrap_or(""),
            key,
        ),
        "verify" => engine.verify(
            sid,
            body.get("step_id").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("decision").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("note").and_then(|v| v.as_str()),
            body.get("reason_code").and_then(|v| v.as_str()),
            body.get("failing_clause").and_then(|v| v.as_str()),
            key,
        ),
        "request_approval" => engine.request_approval(
            sid,
            body.get("step_id").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("summary").and_then(|v| v.as_str()).unwrap_or(""),
            key,
        ),
        "record_learning" => engine.record_learning(
            sid,
            body.get("text").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("record_id").and_then(|v| v.as_str()),
            key,
        ),
        "read_item" => engine.read_item(
            sid,
            body.get("record_id").and_then(|v| v.as_str()).unwrap_or(""),
        ),
        "list_items" => engine.list_items(
            sid,
            body.get("kind").and_then(|v| v.as_str()),
            body.get("status").and_then(|v| v.as_str()),
            body.get("team").and_then(|v| v.as_str()),
            body.get("limit").and_then(|v| v.as_i64()),
        ),
        _ => Err(EngineError::Tool(crate::engine::machine::ToolError {
            code: "unknown_tool".into(),
            rule: format!("No tool named '{}'.", tool),
            next: "Call join to see the tools your role is granted.".into(),
        })),
    }
}

async fn needs_you(State(state): State<Arc<ApiState>>) -> impl IntoResponse {
    let approvals = state
        .engine
        .store
        .list_pending_approvals(&state.engine.config.project)
        .unwrap_or_default();
    let needs_check = state
        .engine
        .store
        .list_steps_by_state(&state.engine.config.project, "needs_check")
        .unwrap_or_default();
    Json(json!({ "approvals": approvals, "needs_check": needs_check }))
}

async fn board(State(state): State<Arc<ApiState>>) -> impl IntoResponse {
    let records = state
        .engine
        .store
        .list_records(&crate::store::RecordFilter::default())
        .unwrap_or_default();
    Json(json!({ "records": records }))
}

async fn events(
    State(state): State<Arc<ApiState>>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> impl IntoResponse {
    let since: i64 = q.get("since").and_then(|s| s.parse().ok()).unwrap_or(0);
    let evs = state
        .engine
        .store
        .list_events_since(&state.engine.config.project, since)
        .unwrap_or_default();
    Json(json!({ "events": evs }))
}

async fn index() -> impl IntoResponse {
    axum::response::Html("<h1>HBoard v0</h1><p>Board UI arrives in M2.</p>")
}
