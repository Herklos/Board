//! Axum HTTP server: /v1/call/<tool> for sessions, UI endpoints for the person.

use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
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
        .route("/v1/records/{id}", get(record_detail))
        .route("/v1/approvals/{id}/decide", post(decide_approval))
        .route("/v1/events", get(events))
        .route("/login", get(login_form).post(login_submit))
        .route("/logout", post(logout))
        .route("/", get(index))
        .with_state(state)
}

/// CSP header value: nothing external, no inline script.
const CSP: &str = "default-src 'none'; style-src 'self'; form-action 'self'";

fn with_csp(resp: Response) -> Response {
    let (mut parts, body) = resp.into_parts();
    parts.headers.insert(
        header::CONTENT_SECURITY_POLICY,
        CSP.parse()
            .unwrap_or(header::HeaderValue::from_static("default-src 'none'")),
    );
    Response::from_parts(parts, body)
}

/// Check the UI cookie AND that the source address is loopback or in the tailnet range.
fn ui_authed(state: &ApiState, headers: &HeaderMap, remote_addr: Option<&str>) -> bool {
    let cookie = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let expected = format!("hboard_ui={}", state.ui_secret);
    if !constant_time_eq(cookie, &expected) {
        return false;
    }
    match remote_addr {
        None => true,
        Some(addr) => is_loopback_or_tailnet(addr),
    }
}

/// Loopback or tailnet range (100.64.0.0/10, fd7a:115c:a1e0::/48).
pub fn is_loopback_or_tailnet(addr: &str) -> bool {
    if addr == "127.0.0.1" || addr == "::1" || addr == "localhost" {
        return true;
    }
    let ip = addr.split(':').next().unwrap_or(addr);
    if let Some(octets) = parse_ipv4(ip) {
        return octets[0] == 100 && (octets[1] & 0xC0) == 64;
    }
    addr.to_lowercase().starts_with("fd7a:115c:a1e0:")
}

fn parse_ipv4(s: &str) -> Option<[u8; 4]> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut out = [0u8; 4];
    for (i, p) in parts.iter().enumerate() {
        out[i] = p.parse().ok()?;
    }
    Some(out)
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// The one session endpoint: POST /v1/call/<tool>. Role tokens only.
async fn call_tool(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(tool): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    let body = body.map(|b| b.0).unwrap_or(json!({}));
    // A UI cookie here is the wrong credential.
    if ui_authed(&state, &headers, None) {
        return wrong_credential();
    }
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if token.is_empty() {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": { "code": "no_token", "rule": "A role token is required.", "next": "Set Authorization: Bearer <HBOARD_TOKEN>." } }))).into_response();
    }
    let idem = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| rand::random::<u64>().to_string());

    let result = dispatch(&state.engine, &tool, token, &body, &idem);
    match result {
        Ok(v) => (StatusCode::OK, Json(json!({ "ok": true, "result": v }))).into_response(),
        Err(EngineError::Tool(e)) => (StatusCode::OK, Json(json!({ "ok": false, "error": e }))).into_response(),
        Err(EngineError::Store(e)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": { "code": "store", "rule": e.to_string(), "next": "Check daemon logs." } }))).into_response(),
    }
}

fn wrong_credential() -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": { "code": "wrong_credential", "rule": "That credential is not valid on this endpoint.", "next": "Use the right credential type for the endpoint." } }))).into_response()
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
        "add_fact" => engine.add_fact(
            sid,
            body.get("record_id").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("kind").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("text").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("supersedes").and_then(|v| v.as_str()),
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
        "landing_acquire" => engine.landing_acquire(
            sid,
            body.get("record_id").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("trunk").and_then(|v| v.as_str()).unwrap_or("main"),
            key,
        ),
        "landing_record" => engine.landing_record(
            sid,
            body.get("record_id").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("trunk").and_then(|v| v.as_str()).unwrap_or("main"),
            body.get("landed_commit")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            key,
        ),
        _ => Err(EngineError::Tool(crate::engine::machine::ToolError {
            code: "unknown_tool".into(),
            rule: format!("No tool named '{}'.", tool),
            next: "Call join to see the tools your role is granted.".into(),
        })),
    }
}

/// HTML-escape untrusted text.
pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

async fn needs_you(State(state): State<Arc<ApiState>>) -> Response {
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
    Json(json!({ "approvals": approvals, "needs_check": needs_check })).into_response()
}

async fn board(State(state): State<Arc<ApiState>>) -> Response {
    let records = state
        .engine
        .store
        .list_records(&crate::store::RecordFilter::default())
        .unwrap_or_default();
    Json(json!({ "records": records })).into_response()
}

async fn record_detail(State(state): State<Arc<ApiState>>, Path(id): Path<String>) -> Response {
    match state.engine.store.get_record(&id) {
        Ok(rec) => {
            let verdicts = state
                .engine
                .store
                .list_verdicts_for_record(&id)
                .unwrap_or_default();
            Json(json!({ "record": rec, "verdicts": verdicts })).into_response()
        }
        Err(_) => (StatusCode::NOT_FOUND, Json(json!({"error":"not found"}))).into_response(),
    }
}

/// POST /v1/approvals/{id}/decide — the ONLY way a step gets approved. UI cookie required.
async fn decide_approval(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    let body = body.map(|b| b.0).unwrap_or(json!({}));
    // Role token on this endpoint is refused.
    let has_token = headers.get("authorization").is_some();
    if has_token {
        return wrong_credential();
    }
    if !ui_authed(&state, &headers, None) {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": { "code": "no_ui_cookie", "rule": "The UI cookie is required.", "next": "Log in with the UI secret." } }))).into_response();
    }
    let decision = body.get("decision").and_then(|v| v.as_str()).unwrap_or("");
    let note = body.get("note").and_then(|v| v.as_str());
    if decision != "approve" && decision != "decline" {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": { "code": "bad_decision", "rule": "decision must be approve or decline.", "next": "Send approve or decline." } }))).into_response();
    }
    // Summary hash check: refuse if the summary changed since shown.
    let mut appr = match state.engine.store.get_approval(&id) {
        Ok(a) => a,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"ok":false,"error":{"code":"no_approval"}})),
            )
                .into_response()
        }
    };
    if appr.state != "pending" {
        return (StatusCode::CONFLICT, Json(json!({ "ok": false, "error": { "code": "already_decided", "rule": "This approval was already decided.", "next": "Check the needs-you list." } }))).into_response();
    }
    let seen_hash = body
        .get("summary_hash")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if seen_hash != appr.summary_hash {
        return (StatusCode::CONFLICT, Json(json!({ "ok": false, "error": { "code": "summary_changed", "rule": "The summary changed since it was shown.", "next": "Re-read the approval and decide on the current text." } }))).into_response();
    }
    let now = state.clock.now_string();
    appr.state = if decision == "approve" {
        "approved".into()
    } else {
        "declined".into()
    };
    appr.decided_by = Some("person".into());
    appr.decided_at = Some(now.clone());
    appr.note = note.map(|s| s.to_string());
    if let Err(e) = state.engine.store.update_approval(&appr) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok":false,"error":{"code":"store","rule":e.to_string()}})),
        )
            .into_response();
    }
    // Move the step: approved -> queued next step; declined -> queued with attempt+1.
    if let Ok(mut step) = state.engine.store.get_step(&appr.step_id) {
        if decision == "approve" {
            step.state = "queued".into();
            step.lease_owner = None;
        } else {
            step.state = "queued".into();
            step.attempt += 1;
            step.lease_owner = None;
        }
        let _ = state.engine.store.update_step(&step);
    }
    Json(json!({ "ok": true, "approval_id": id, "state": appr.state })).into_response()
}

async fn events(
    State(state): State<Arc<ApiState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let since: i64 = q.get("since").and_then(|s| s.parse().ok()).unwrap_or(0);
    let evs = state
        .engine
        .store
        .list_events_since(&state.engine.config.project, since)
        .unwrap_or_default();
    Json(json!({ "events": evs })).into_response()
}

/// GET /login: the login form.
async fn login_form() -> Response {
    with_csp(Html(
        "<!doctype html><html><head><meta charset='utf-8'><title>HBoard login</title></head><body><h1>HBoard</h1><form method='post' action='/login'><input type='password' name='secret' placeholder='UI secret'><button>Log in</button></form></body></html>",
    ).into_response())
}

/// POST /login: check the secret in constant time, set the cookie.
async fn login_submit(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    body: Option<Json<Value>>,
) -> Response {
    let body = body.map(|b| b.0).unwrap_or(json!({}));
    let secret = body.get("secret").and_then(|v| v.as_str()).unwrap_or("");
    if !constant_time_eq(secret, &state.ui_secret) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"ok":false,"error":{"code":"bad_secret"}})),
        )
            .into_response();
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) {
            if !origin.ends_with(host) && !origin.contains(host) {
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({"ok":false,"error":{"code":"foreign_origin"}})),
                )
                    .into_response();
            }
        }
    }
    let cookie = format!(
        "hboard_ui={}; HttpOnly; SameSite=Strict; Path=/",
        state.ui_secret
    );
    (
        StatusCode::OK,
        [(header::SET_COOKIE, cookie)],
        Json(json!({"ok":true})),
    )
        .into_response()
}

/// POST /logout: clear the cookie.
async fn logout() -> Response {
    (
        StatusCode::OK,
        [(
            header::SET_COOKIE,
            "hboard_ui=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0",
        )],
        Json(json!({"ok":true})),
    )
        .into_response()
}

/// The board page: needs-you first, then records. Server-rendered, escaped.
async fn index(State(state): State<Arc<ApiState>>, headers: HeaderMap) -> Response {
    if !ui_authed(&state, &headers, None) {
        return with_csp(
            Html("<h1>HBoard</h1><p><a href='/login'>Log in</a> with the UI secret.</p>")
                .into_response(),
        );
    }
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
    let records = state
        .engine
        .store
        .list_records(&crate::store::RecordFilter::default())
        .unwrap_or_default();

    let mut html = String::from("<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>HBoard</title></head><body><h1>HBoard</h1>");
    html.push_str("<section><h2>Needs you</h2>");
    if approvals.is_empty() && needs_check.is_empty() {
        html.push_str("<p>Nothing needs you right now.</p>");
    }
    for a in &approvals {
        let summary = escape_html(&a.summary);
        let id = escape_html(&a.id);
        let hash = escape_html(&a.summary_hash);
        html.push_str(&format!(
            "<div class='appr'><b>Approval</b> <code>{}</code><p>{}</p>
             <form method='post' action='/v1/approvals/{}/decide'>
             <input type='hidden' name='summary_hash' value='{}'>
             <input name='note' placeholder='note'>
             <button name='decision' value='approve'>Approve</button>
             <button name='decision' value='decline'>Decline</button></form></div>",
            id, summary, id, hash
        ));
    }
    for s in &needs_check {
        html.push_str(&format!("<div class='appr'><b>needs_check</b> step <code>{}</code> record <code>{}</code></div>", escape_html(&s.id), escape_html(&s.record_id)));
    }
    html.push_str("</section><section><h2>Board</h2>");
    for r in &records {
        let fields: Value = serde_json::from_str(&r.fields_json).unwrap_or(json!({}));
        let title = fields.get("title").and_then(|v| v.as_str()).unwrap_or("");
        html.push_str(&format!(
            "<div><b>{}</b> — {} / {} / team {} / status {}</div>",
            escape_html(&r.id),
            escape_html(&r.kind),
            escape_html(title),
            escape_html(r.team.as_deref().unwrap_or("")),
            escape_html(&r.status)
        ));
    }
    html.push_str("</section></body></html>");
    with_csp(Html(html).into_response())
}

/// Helper for tests: hash a summary.
pub fn summary_hash(summary: &str) -> String {
    let mut h = Sha256::new();
    h.update(summary.as_bytes());
    hex::encode(h.finalize())
}
