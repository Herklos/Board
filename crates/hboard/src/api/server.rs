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

use hboard_core::engine::clock::{format_epoch, parse_epoch, SharedClock};
use hboard_core::engine::machine::{Engine, EngineError};

/// Shared API state. `engine` is the default (first) project; `engines` holds
/// every hosted project in config order (C8).
pub struct ApiState {
    pub engine: Arc<Engine>,
    pub engines: Vec<Arc<Engine>>,
    pub clock: SharedClock,
    pub ui_secret: String,
    /// H2: per-token rate buckets (token hash -> (last epoch second, tokens)).
    pub rate: std::sync::Mutex<HashMap<String, (i64, f64)>>,
    /// B7: per-request sequence for decide keys, so two concurrent decides on
    /// the same approval are distinct operations: one wins, one gets a typed
    /// already_decided conflict instead of an idempotent replay.
    pub decide_seq: std::sync::atomic::AtomicU64,
    /// B5: daemon start epoch (uptime on /v1/status).
    pub started_at: i64,
    /// B5: epoch of the last completed sweeper pass (0 = never).
    pub last_sweep: Arc<std::sync::atomic::AtomicI64>,
    /// B5: project -> database file path, for the size on /v1/status.
    pub db_paths: HashMap<String, String>,
    /// H8: the daemon's own bound address ("host:port"); every UI POST must
    /// carry an Origin (or, absent that, a Host) matching it, else 403.
    pub own_addr: String,
    /// S1: the /app/ bundle info reported by /v1/status.
    pub app: crate::app::AppInfo,
    /// S1: HBOARD_APP_DIR override folder, read from disk per request.
    pub app_dir: Option<std::path::PathBuf>,
}

impl ApiState {
    pub fn single(engine: Arc<Engine>, clock: SharedClock, ui_secret: String) -> Self {
        ApiState {
            engines: vec![engine.clone()],
            engine,
            clock,
            ui_secret,
            rate: std::sync::Mutex::new(HashMap::new()),
            decide_seq: std::sync::atomic::AtomicU64::new(0),
            started_at: hboard_core::engine::clock::real_clock().now_epoch(),
            last_sweep: Arc::new(std::sync::atomic::AtomicI64::new(0)),
            db_paths: HashMap::new(),
            own_addr: "127.0.0.1:7878".into(),
            app: crate::app::AppInfo::embedded(),
            app_dir: None,
        }
    }

    pub fn project_names(&self) -> Vec<String> {
        self.engines
            .iter()
            .map(|e| e.config.project.clone())
            .collect()
    }

    /// API resolution (C8): X-HBoard-Project header names the project; with no
    /// header and exactly one project that project is used, otherwise the
    /// error is project_required.
    pub fn resolve_header(
        &self,
        header: Option<&str>,
    ) -> Result<Arc<Engine>, (StatusCode, Json<Value>)> {
        match header {
            Some(name) => self
                .engines
                .iter()
                .find(|e| e.config.project == name)
                .cloned()
                .ok_or_else(|| {
                    (
                        StatusCode::NOT_FOUND,
                        Json(json!({ "ok": false, "error": { "code": "unknown_project", "rule": format!("No project named '{}' is hosted.", name), "next": "Check the projects in daemon.yaml." } })),
                    )
                }),
            None => {
                if self.engines.len() == 1 {
                    Ok(self.engines[0].clone())
                } else {
                    Err((
                        StatusCode::BAD_REQUEST,
                        Json(json!({ "ok": false, "error": { "code": "project_required", "rule": "This daemon hosts several projects; send X-HBoard-Project (HBOARD_PROJECT in the shim).", "next": format!("Set HBOARD_PROJECT to one of: {}", self.project_names().join(", ")) } })),
                    ))
                }
            }
        }
    }

    /// UI resolution (C8): ?project= selects the project, default the first.
    pub fn resolve_query(&self, q: Option<&str>) -> Arc<Engine> {
        match q {
            Some(name) => self
                .engines
                .iter()
                .find(|e| e.config.project == name)
                .cloned()
                .unwrap_or_else(|| self.engine.clone()),
            None => self.engine.clone(),
        }
    }
}

/// Build the router. H8: every response carries the security header set.
pub fn router(state: Arc<ApiState>) -> Router {
    Router::new()
        .route("/v1/call/{tool}", post(call_tool))
        .route("/v1/needs-you", get(needs_you))
        .route("/v1/board", get(board))
        .route("/v1/records", post(create_record))
        .route("/v1/records/{id}", get(record_detail))
        .route("/v1/approvals/{id}/decide", post(decide_approval))
        .route("/v1/holds/{target}/release", post(hold_release))
        .route("/v1/holds/{target}/reopen", post(hold_reopen))
        .route("/v1/holds/{target}/withdraw", post(hold_withdraw))
        .route("/v1/events", get(events))
        .route("/v1/status", get(status))
        // S3: owner token routes (UI cookie only; a role token gets wrong_credential).
        .route(
            "/v1/owner/tokens",
            post(owner_create_token).get(owner_list_tokens),
        )
        .route("/v1/owner/tokens/revoke", post(owner_revoke_token))
        .route("/v1/owner/tokens/rotate", post(owner_rotate_token))
        .route("/login", get(login_form).post(login_submit))
        .route("/logout", post(logout))
        .route("/", get(index))
        // S1: the static app bundle on its own origin path, no login.
        .route("/app", get(crate::app::app_redirect))
        .route("/app/", get(crate::app::app_file))
        .route("/app/{*path}", get(crate::app::app_file))
        .layer(axum::middleware::from_fn(security_headers_mw))
        .with_state(state)
}

/// H8 CSP: nothing external, no frames, no base tag; inline styles allowed
/// (the pages use style attributes), scripts never.
pub const CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

/// H8: add the full security header set to a response.
fn add_security_headers(resp: Response) -> Response {
    let (mut parts, body) = resp.into_parts();
    let mut ins = |name: header::HeaderName, val: &'static str| {
        parts
            .headers
            .insert(name, header::HeaderValue::from_static(val));
    };
    ins(header::CONTENT_SECURITY_POLICY, CSP);
    ins(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    ins(header::REFERRER_POLICY, "no-referrer");
    ins(header::CACHE_CONTROL, "no-store");
    Response::from_parts(parts, body)
}

async fn security_headers_mw(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = req.uri().path().to_string();
    let resp = next.run(req).await;
    // S1: /app/ carries its own header set (its own CSP, its own
    // Cache-Control rules), set by the app route — leave those alone by an
    // explicit path-prefix check, not by a global change.
    if path == "/app" || path.starts_with("/app/") {
        return resp;
    }
    add_security_headers(resp)
}

fn with_csp(resp: Response) -> Response {
    add_security_headers(resp)
}

/// host:port of a URL or Host header value.
fn host_of(s: &str) -> String {
    let no_scheme = s.split("://").last().unwrap_or(s);
    let no_path = no_scheme.split('/').next().unwrap_or(no_scheme);
    let no_userinfo = no_path.rsplit('@').next().unwrap_or(no_path);
    no_userinfo.to_string()
}

/// H8: every UI POST must come from the daemon's own address — an Origin
/// header matching it, or, when Origin is absent, a Host header matching it.
fn origin_ok(state: &ApiState, headers: &HeaderMap) -> bool {
    match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        Some(o) => host_of(o) == state.own_addr,
        None => headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(|h| host_of(h) == state.own_addr)
            .unwrap_or(false),
    }
}

fn foreign_origin() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({"ok":false,"error":{"code":"foreign_origin","rule":"POSTs must come from the daemon's own address.","next":"Open the UI at the daemon's address."}})),
    )
        .into_response()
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
    body: axum::body::Bytes,
) -> Response {
    // H2: request body size limit -> 413 with a JSON tool error.
    let max_body = state.engine.config.limits.max_body_bytes;
    if body.len() > max_body {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({ "ok": false, "error": { "code": "too_large", "rule": format!("Request body is over the {} byte limit.", max_body), "next": "Shrink the call and retry." } })),
        )
            .into_response();
    }
    let body: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(_) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "error": { "code": "bad_json", "rule": "Body must be a JSON object.", "next": "Send application/json." } })),
                )
                    .into_response()
            }
        }
    };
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
    // H2: per-token rate limit (token bucket on the daemon's clock).
    {
        let mut h = Sha256::new();
        h.update(token.as_bytes());
        let th = hex::encode(h.finalize());
        let lim = &state.engine.config.limits;
        let now = state.clock.now_epoch();
        let mut rate = match state.rate.lock() {
            Ok(g) => g,
            Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"ok":false,"error":{"code":"store","rule":"rate lock poisoned","next":"Retry."}}))).into_response(),
        };
        let entry = rate.entry(th).or_insert((now, lim.rate_limit_burst));
        let elapsed = (now - entry.0).max(0) as f64;
        entry.1 = (entry.1 + elapsed * lim.rate_limit_rps).min(lim.rate_limit_burst);
        entry.0 = now;
        if entry.1 < 1.0 {
            let retry_after_ms = ((1.0 - entry.1) / lim.rate_limit_rps * 1000.0).ceil() as u64;
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({ "ok": false, "error": { "code": "rate_limited", "rule": format!("Over {} requests/second for this token (burst {}).", lim.rate_limit_rps, lim.rate_limit_burst as u64), "next": "Slow down.", "retry_after_ms": retry_after_ms } })),
            )
                .into_response();
        }
        entry.1 -= 1.0;
    }
    let idem = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| rand::random::<u64>().to_string());

    // C8: resolve the project from the X-HBoard-Project header.
    let header_project = headers
        .get("x-hboard-project")
        .and_then(|v| v.to_str().ok());
    let engine = match state.resolve_header(header_project) {
        Ok(e) => e,
        Err((status, body)) => return (status, body).into_response(),
    };

    let started = std::time::Instant::now();
    let result = dispatch(&engine, &tool, token, &body, &idem);
    // H1: the move is committed in the store; the HTTP response is not written yet.
    hboard_core::failpoint!("http_after_commit");
    // H5: one info line per tool call — ids and codes only, never bodies or tokens.
    let (code, ok) = match &result {
        Ok(_) => ("ok".to_string(), true),
        Err(EngineError::Tool(t)) => (t.code.clone(), false),
        Err(EngineError::Store(_)) => ("store".to_string(), false),
    };
    crate::hlog!(
        Info,
        "tool_call",
        json!({ "tool": tool, "project": engine.config.project, "code": code, "ok": ok, "duration_ms": started.elapsed().as_millis() as u64 })
    );
    match result {
        Ok(v) => (StatusCode::OK, Json(json!({ "ok": true, "result": v }))).into_response(),
        Err(EngineError::Tool(e)) => {
            // H2: limit errors get their HTTP status, not a 200.
            let status = match e.code.as_str() {
                "too_large" => StatusCode::PAYLOAD_TOO_LARGE,
                "rate_limited" => StatusCode::TOO_MANY_REQUESTS,
                _ => StatusCode::OK,
            };
            (status, Json(json!({ "ok": false, "error": e }))).into_response()
        }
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
    // B8: every call authenticates the role token, so a revoked or
    // rotated-out token is refused on its next call with bad_token.
    engine.authenticate_call(token, sid)?;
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
        _ => Err(EngineError::Tool(hboard_core::engine::machine::ToolError {
            code: "unknown_tool".into(),
            rule: format!("No tool named '{}'.", tool),
            next: "Call join to see the tools your role is granted.".into(),
        })),
    }
}

async fn needs_you(
    State(state): State<Arc<ApiState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let engine = state.resolve_query(q.get("project").map(|s| s.as_str()));
    let project = engine.config.project.clone();
    let approvals = engine
        .store
        .list_pending_approvals(&project)
        .unwrap_or_default();
    let needs_check = engine
        .store
        .list_steps_by_state(&project, "needs_check")
        .unwrap_or_default();
    // C9: holds of this project (record ids carry the project prefix).
    let prefix = format!("{}#", project);
    let holds = engine
        .store
        .list_holds()
        .unwrap_or_default()
        .into_iter()
        .filter(|h| h.target.starts_with(&prefix) || h.target.starts_with("team:"))
        .collect::<Vec<_>>();
    // Spec rows waiting for approval (not yet approved).
    let waiting_spec = engine
        .store
        .list_records(&hboard_core::store::RecordFilter {
            kind: Some("spec_row".into()),
            status: None,
            team: None,
            limit: None,
        })
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.status != "approved")
        .collect::<Vec<_>>();
    Json(json!({ "approvals": approvals, "needs_check": needs_check, "holds": holds, "waiting_spec_rows": waiting_spec })).into_response()
}

/// POST /v1/holds/{target}/release — the person releases a hold. UI cookie only.
async fn hold_release(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    Path(target): Path<String>,
    body: UiBody,
) -> Response {
    hold_action(
        state,
        headers,
        q,
        target,
        "release",
        body.is_form,
        |e, t, key| e.release(t, key),
    )
    .await
}

/// POST /v1/holds/{target}/reopen — reopen a held record. UI cookie only.
async fn hold_reopen(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    Path(target): Path<String>,
    body: UiBody,
) -> Response {
    let reason = body
        .json
        .get("reason")
        .and_then(|r| r.as_str())
        .map(|s| s.to_string())
        .unwrap_or_default();
    hold_action(
        state,
        headers,
        q,
        target,
        "reopen",
        body.is_form,
        |e, t, key| e.reopen(t, &reason, key),
    )
    .await
}

/// POST /v1/holds/{target}/withdraw — withdraw a held record. UI cookie only.
async fn hold_withdraw(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    Path(target): Path<String>,
    body: UiBody,
) -> Response {
    let reason = body
        .json
        .get("reason")
        .and_then(|r| r.as_str())
        .map(|s| s.to_string())
        .unwrap_or_default();
    hold_action(
        state,
        headers,
        q,
        target,
        "withdraw",
        body.is_form,
        |e, t, key| e.withdraw(t, &reason, key),
    )
    .await
}

async fn hold_action<F>(
    state: Arc<ApiState>,
    headers: HeaderMap,
    q: HashMap<String, String>,
    target: String,
    action: &'static str,
    is_form: bool,
    f: F,
) -> Response
where
    F: FnOnce(&Engine, &str, &str) -> Result<Value, EngineError>,
{
    if headers.get("authorization").is_some() {
        return wrong_credential();
    }
    if !ui_authed(&state, &headers, None) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": { "code": "no_ui_cookie", "rule": "The UI cookie is required.", "next": "Log in with the UI secret." } })),
        )
            .into_response();
    }
    // H8: every UI POST must originate at the daemon's own address.
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let engine = state.resolve_query(q.get("project").map(|s| s.as_str()));
    let project = engine.config.project.clone();
    let key = format!("ui-hold:{}:{}", action, target);
    match f(&engine, &target, &key) {
        Ok(result) => maybe_redirect(
            is_form,
            &format!("/?project={}", project),
            Json(json!({ "ok": true, "action": action, "target": target, "result": result }))
                .into_response(),
        ),
        Err(EngineError::Tool(t)) => (
            StatusCode::CONFLICT,
            Json(
                json!({ "ok": false, "error": { "code": t.code, "rule": t.rule, "next": t.next } }),
            ),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok":false,"error":{"code":"store","rule":format!("{:?}", e)}})),
        )
            .into_response(),
    }
}

async fn board(
    State(state): State<Arc<ApiState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let engine = state.resolve_query(q.get("project").map(|s| s.as_str()));
    let records = engine
        .store
        .list_records(&hboard_core::store::RecordFilter::default())
        .unwrap_or_default();
    Json(json!({ "records": records })).into_response()
}

/// C12: shared body extractor for the UI endpoints. Accepts JSON (the CLI and
/// tests) and `application/x-www-form-urlencoded` (browser forms, which the
/// served HTML uses). `is_form` tells the handler to answer a form post with
/// a 303 redirect back to the board instead of a JSON body.
pub struct UiBody {
    pub json: Value,
    pub is_form: bool,
}

impl<S: Send + Sync> axum::extract::FromRequest<S> for UiBody {
    type Rejection = Response;

    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        let is_form = req
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .contains("application/x-www-form-urlencoded");
        let bytes = axum::body::Bytes::from_request(req, state)
            .await
            .map_err(|r| r.into_response())?;
        let json = if bytes.is_empty() {
            json!({})
        } else if is_form {
            Value::Object(
                parse_urlencoded(&bytes)
                    .into_iter()
                    .map(|(k, v)| (k, Value::String(v)))
                    .collect(),
            )
        } else {
            serde_json::from_slice(&bytes).map_err(|_| {
                (
                    StatusCode::UNSUPPORTED_MEDIA_TYPE,
                    Json(json!({ "ok": false, "error": { "code": "bad_json", "rule": "Body must be JSON or a urlencoded form.", "next": "Send application/json or application/x-www-form-urlencoded." } })),
                )
                    .into_response()
            })?
        };
        Ok(UiBody { json, is_form })
    }
}

/// C12: answer a browser form post with a 303 redirect; JSON callers keep the
/// JSON response.
fn maybe_redirect(is_form: bool, location: &str, resp: Response) -> Response {
    if is_form {
        (
            StatusCode::SEE_OTHER,
            [(header::LOCATION, location.to_string())],
        )
            .into_response()
    } else {
        resp
    }
}

/// Decode an `application/x-www-form-urlencoded` body into a string map.
fn parse_urlencoded(body: &[u8]) -> HashMap<String, String> {
    fn decode(s: &str) -> String {
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'+' => {
                    out.push(b' ');
                    i += 1;
                }
                b'%' if i + 2 < bytes.len() => {
                    let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                    match u8::from_str_radix(hex, 16) {
                        Ok(b) => {
                            out.push(b);
                            i += 3;
                        }
                        Err(_) => {
                            out.push(b'%');
                            i += 1;
                        }
                    }
                }
                b => {
                    out.push(b);
                    i += 1;
                }
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    let text = String::from_utf8_lossy(body);
    text.split('&')
        .filter(|kv| !kv.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (decode(k), decode(v))
        })
        .collect()
}

/// POST /v1/records — file a new item (C11). UI cookie only: a role token is
/// refused, and so is a missing cookie. Accepts a JSON body (the `hboard file`
/// CLI) or a urlencoded form (the New item form on the board page); a form
/// post gets a 303 redirect back to the board.
async fn create_record(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    body: UiBody,
) -> Response {
    if headers.get("authorization").is_some() {
        return wrong_credential();
    }
    if !ui_authed(&state, &headers, None) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": { "code": "no_ui_cookie", "rule": "The UI cookie is required.", "next": "Log in with the UI secret." } })),
        )
            .into_response();
    }
    // H8: every UI POST must originate at the daemon's own address.
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let is_form = body.is_form;
    let fields: HashMap<String, String> = match &body.json {
        Value::Object(m) => m
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    v.as_str()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| v.to_string()),
                )
            })
            .collect(),
        _ => HashMap::new(),
    };
    let get = |k: &str| fields.get(k).cloned().unwrap_or_default();
    let kind = get("kind");
    let kind = if kind.is_empty() {
        "task".to_string()
    } else {
        kind
    };
    let title = get("title");
    let criterion = get("criterion");
    if title.is_empty() || criterion.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": { "code": "bad_fields", "rule": "title and criterion are required.", "next": "Fill both fields." } })),
        )
            .into_response();
    }
    let cited: Vec<String> = get("cited")
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let engine = state.resolve_query(q.get("project").map(|s| s.as_str()));
    let project = engine.config.project.clone();
    // H1: a client-supplied Idempotency-Key makes a retried file a replay;
    // browser forms send none and get a fresh key per post.
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("ui-file:{}", rand::random::<u64>()));
    match engine.file_record(
        &kind,
        &get("workflow"),
        &title,
        &criterion,
        &cited,
        &get("source"),
        &key,
    ) {
        Ok(result) => {
            if is_form {
                (
                    StatusCode::SEE_OTHER,
                    [(header::LOCATION, format!("/?project={}", project))],
                )
                    .into_response()
            } else {
                (
                    StatusCode::OK,
                    Json(json!({ "ok": true, "result": result })),
                )
                    .into_response()
            }
        }
        Err(EngineError::Tool(t)) => (
            StatusCode::CONFLICT,
            Json(
                json!({ "ok": false, "error": { "code": t.code, "rule": t.rule, "next": t.next } }),
            ),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok":false,"error":{"code":"store","rule":format!("{:?}", e)}})),
        )
            .into_response(),
    }
}

async fn record_detail(
    State(state): State<Arc<ApiState>>,
    Query(q): Query<HashMap<String, String>>,
    Path(id): Path<String>,
) -> Response {
    let engine = state.resolve_query(q.get("project").map(|s| s.as_str()));
    match engine.store.get_record(&id) {
        Ok(rec) => {
            let verdicts = engine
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
    Query(q): Query<HashMap<String, String>>,
    Path(id): Path<String>,
    body: UiBody,
) -> Response {
    let engine = state.resolve_query(q.get("project").map(|s| s.as_str()));
    let project = engine.config.project.clone();
    let is_form = body.is_form;
    let body = body.json;
    // Role token on this endpoint is refused.
    let has_token = headers.get("authorization").is_some();
    if has_token {
        return wrong_credential();
    }
    if !ui_authed(&state, &headers, None) {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": { "code": "no_ui_cookie", "rule": "The UI cookie is required.", "next": "Log in with the UI secret." } }))).into_response();
    }
    // H8: every UI POST must originate at the daemon's own address.
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let decision = body.get("decision").and_then(|v| v.as_str()).unwrap_or("");
    let note = body.get("note").and_then(|v| v.as_str());
    if decision != "approve" && decision != "decline" {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": { "code": "bad_decision", "rule": "decision must be approve or decline.", "next": "Send approve or decline." } }))).into_response();
    }
    // Summary hash check: refuse if the summary changed since shown.
    let appr = match engine.store.get_approval(&id) {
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
    // The decision itself goes through the engine (one transaction): gate
    // steps follow D10, other steps keep the request_approval behavior.
    // The key is unique per request (B7): a replayed click must not silently
    // return the winner's result — a concurrent second decide gets a typed
    // already_decided conflict from the engine's in-transaction state check.
    let seq = state
        .decide_seq
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let key = format!("ui-decide:{}:{}", id, seq);
    match engine.decide_approval(&id, decision, note, &key) {
        Ok(result) => maybe_redirect(
            is_form,
            &format!("/?project={}", project),
            Json(json!({ "ok": true, "approval_id": id, "state": result["state"], "step_state": result["step_state"] })).into_response(),
        ),
        Err(hboard_core::engine::machine::EngineError::Tool(t)) => (
            StatusCode::CONFLICT,
            Json(json!({ "ok": false, "error": { "code": t.code, "rule": t.rule, "next": t.next } })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok":false,"error":{"code":"store","rule":format!("{:?}", e)}})),
        )
            .into_response(),
    }
}

async fn events(
    State(state): State<Arc<ApiState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let since: i64 = q.get("since").and_then(|s| s.parse().ok()).unwrap_or(0);
    let engine = state.resolve_query(q.get("project").map(|s| s.as_str()));
    let evs = engine
        .store
        .list_events_since(&engine.config.project, since)
        .unwrap_or_default();
    Json(json!({ "events": evs })).into_response()
}

/// S3: shared gate for the /v1/owner/* routes — a role token is the wrong
/// credential, the UI cookie is required, and POSTs pass the H8 origin check.
fn owner_gate(state: &ApiState, headers: &HeaderMap, is_post: bool) -> Option<Response> {
    if headers.get(header::AUTHORIZATION).is_some() {
        return Some(wrong_credential());
    }
    if !ui_authed(state, headers, None) {
        return Some(
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "ok": false, "error": { "code": "no_ui_cookie", "rule": "The UI cookie is required.", "next": "Log in with the UI secret." } })),
            )
                .into_response(),
        );
    }
    if is_post && !origin_ok(state, headers) {
        return Some(foreign_origin());
    }
    None
}

fn token_err(e: crate::tokens::TokenError) -> Response {
    let status = match e.code() {
        "exists" => StatusCode::CONFLICT,
        "unknown_role" | "project_required" => StatusCode::BAD_REQUEST,
        "unknown_project" => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (
        status,
        Json(json!({ "ok": false, "error": { "code": e.code(), "rule": e.message(), "next": "Check roles.yaml and daemon.yaml." } })),
    )
        .into_response()
}

/// S3: resolve the project for a token operation — an explicit project name,
/// else the only hosted project, else 400 project_required.
fn owner_token_engine(
    state: &ApiState,
    project: Option<&str>,
) -> Result<Arc<Engine>, Box<Response>> {
    match project {
        Some(name) => state
            .engines
            .iter()
            .find(|e| e.config.project == name)
            .cloned()
            .ok_or_else(|| {
                Box::new(token_err(crate::tokens::TokenError::UnknownProject(
                    name.to_string(),
                )))
            }),
        None if state.engines.len() == 1 => Ok(state.engines[0].clone()),
        None => Err(Box::new(token_err(
            crate::tokens::TokenError::ProjectRequired,
        ))),
    }
}

fn owner_now(state: &ApiState) -> String {
    format_epoch(state.clock.now_epoch())
}

/// S3: POST /v1/owner/tokens {role, machine, project?} -> {token, role,
/// machine, project}. The token appears in this response only.
async fn owner_create_token(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, true) {
        return r;
    }
    let role = body["role"].as_str().unwrap_or("");
    let machine = body["machine"].as_str().unwrap_or("");
    if role.is_empty() || machine.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": { "code": "bad_request", "rule": "role and machine are required.", "next": "Pass both." } })),
        )
            .into_response();
    }
    let engine = match owner_token_engine(&state, body["project"].as_str()) {
        Ok(e) => e,
        Err(r) => return *r,
    };
    if !engine.config.board.roles.roles.contains_key(role) {
        return token_err(crate::tokens::TokenError::UnknownRole(role.to_string()));
    }
    match crate::tokens::create_token(
        &*engine.store,
        role,
        machine,
        &engine.config.project,
        &owner_now(&state),
    ) {
        Ok((token, a)) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "result": { "token": token, "role": a.role, "machine": a.machine, "project": a.project } })),
        )
            .into_response(),
        Err(e) => token_err(e),
    }
}

/// S3: GET /v1/owner/tokens?project= — role, machine, project, created, last
/// seen, revoked. Never a token, never a hash.
async fn owner_list_tokens(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, false) {
        return r;
    }
    let engines: Vec<Arc<Engine>> = match q.get("project").map(|s| s.as_str()) {
        Some(name) => match state.engines.iter().find(|e| e.config.project == name) {
            Some(e) => vec![e.clone()],
            None => return token_err(crate::tokens::TokenError::UnknownProject(name.to_string())),
        },
        None => state.engines.clone(),
    };
    let mut out: Vec<Value> = vec![];
    for e in &engines {
        match crate::tokens::list_tokens_with_revoked(&*e.store) {
            Ok(agents) => {
                for a in agents {
                    out.push(json!({
                        "id": a.id,
                        "role": a.role,
                        "machine": a.machine,
                        "project": a.project,
                        "created": a.created_at,
                        "last_seen": a.last_seen_at,
                        "revoked": a.revoked_at,
                    }));
                }
            }
            Err(e) => return token_err(e),
        }
    }
    (StatusCode::OK, Json(json!({ "ok": true, "result": out }))).into_response()
}

/// S3: POST /v1/owner/tokens/revoke {role, machine, project?}. With no
/// project the token is revoked in every hosted project (B8 CLI semantics).
/// A lease the token holds is NOT freed at once — it expires normally.
async fn owner_revoke_token(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, true) {
        return r;
    }
    let role = body["role"].as_str().unwrap_or("");
    let machine = body["machine"].as_str().unwrap_or("");
    if role.is_empty() || machine.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": { "code": "bad_request", "rule": "role and machine are required.", "next": "Pass both." } })),
        )
            .into_response();
    }
    let engines: Vec<Arc<Engine>> = match body["project"].as_str() {
        Some(name) => match state.engines.iter().find(|e| e.config.project == name) {
            Some(e) => vec![e.clone()],
            None => return token_err(crate::tokens::TokenError::UnknownProject(name.to_string())),
        },
        None => state.engines.clone(),
    };
    let at = owner_now(&state);
    for e in &engines {
        if let Err(err) = crate::tokens::revoke_token(&*e.store, role, machine, &at) {
            return token_err(err);
        }
    }
    (
        StatusCode::OK,
        Json(json!({ "ok": true, "result": { "revoked": format!("{role}/{machine}") } })),
    )
        .into_response()
}

/// S3: POST /v1/owner/tokens/rotate {role, machine, project?} -> {token, ...}.
/// The old token is refused on its next call.
async fn owner_rotate_token(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, true) {
        return r;
    }
    let role = body["role"].as_str().unwrap_or("");
    let machine = body["machine"].as_str().unwrap_or("");
    if role.is_empty() || machine.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": { "code": "bad_request", "rule": "role and machine are required.", "next": "Pass both." } })),
        )
            .into_response();
    }
    let engine = match owner_token_engine(&state, body["project"].as_str()) {
        Ok(e) => e,
        Err(r) => return *r,
    };
    if !engine.config.board.roles.roles.contains_key(role) {
        return token_err(crate::tokens::TokenError::UnknownRole(role.to_string()));
    }
    match crate::tokens::rotate_token(
        &*engine.store,
        role,
        machine,
        &engine.config.project,
        &owner_now(&state),
    ) {
        Ok(token) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "result": { "token": token, "role": role, "machine": machine, "project": engine.config.project } })),
        )
            .into_response(),
        Err(e) => token_err(e),
    }
}

/// B5: GET /v1/status — owner-only. A role token (Authorization header) is
/// refused; the UI cookie is required. One summary object for the whole
/// daemon: version, uptime, last sweeper run, and per project the record
/// counts, open approvals, holds with reasons, active leases, db size and
/// schema version.
async fn status(State(state): State<Arc<ApiState>>, headers: HeaderMap) -> Response {
    if headers.get(header::AUTHORIZATION).is_some() {
        return wrong_credential();
    }
    if !ui_authed(&state, &headers, None) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": { "code": "no_ui_cookie", "rule": "The UI cookie is required.", "next": "Log in with the UI secret." } })),
        )
            .into_response();
    }
    let now = state.clock.now_epoch();
    let last_sweep = state.last_sweep.load(std::sync::atomic::Ordering::SeqCst);
    let projects: Vec<Value> = state
        .engines
        .iter()
        .map(|e| {
            let p = e.config.project.clone();
            let recs = e
                .store
                .list_records(&hboard_core::store::RecordFilter {
                    kind: None,
                    status: None,
                    team: None,
                    limit: None,
                })
                .unwrap_or_default();
            let mut by_status: std::collections::BTreeMap<String, i64> =
                std::collections::BTreeMap::new();
            for r in &recs {
                *by_status.entry(r.status.clone()).or_insert(0) += 1;
            }
            let approvals = e
                .store
                .list_pending_approvals(&p)
                .unwrap_or_default()
                .len() as i64;
            // Same project filter as needs_you (C9): record ids carry the
            // project prefix, team holds start with "team:".
            let prefix = format!("{}#", p);
            let holds: Vec<Value> = e
                .store
                .list_holds()
                .unwrap_or_default()
                .into_iter()
                .filter(|h| h.target.starts_with(&prefix) || h.target.starts_with("team:"))
                .map(|h| {
                    json!({ "target": h.target, "reason": h.reason, "who": h.who, "since": h.since })
                })
                .collect();
            let leases: Vec<Value> = e
                .store
                .list_steps_by_state(&p, "leased")
                .unwrap_or_default()
                .iter()
                .map(|s| {
                    let started = s.last_activity_at.as_deref().map(parse_epoch).unwrap_or(0);
                    json!({
                        "step_id": s.id,
                        "holder": s.lease_owner,
                        "expires_at": s.lease_expires_at,
                        "age_secs": if started > 0 { now - started } else { 0 },
                    })
                })
                .collect();
            let db_bytes = state
                .db_paths
                .get(&p)
                .and_then(|d| std::fs::metadata(d).ok().map(|m| m.len()))
                .unwrap_or(0);
            let schema = e.store.schema_version().unwrap_or(0);
            json!({
                "name": p,
                "records": by_status,
                "open_approvals": approvals,
                "holds": holds,
                "leases": leases,
                "db_bytes": db_bytes,
                "schema_version": schema,
            })
        })
        .collect();
    Json(json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "app": { "source": state.app.source, "hash": state.app.hash },
        "started_at": format_epoch(state.started_at),
        "uptime_secs": now - state.started_at,
        "last_sweep_at": if last_sweep > 0 { Value::String(format_epoch(last_sweep)) } else { Value::Null },
        "now": format_epoch(now),
        "projects": projects,
    }))
    .into_response()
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
    body: UiBody,
) -> Response {
    let secret = body
        .json
        .get("secret")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !constant_time_eq(secret, &state.ui_secret) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"ok":false,"error":{"code":"bad_secret"}})),
        )
            .into_response();
    }
    // H8: every UI POST must originate at the daemon's own address.
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let cookie = format!(
        "hboard_ui={}; HttpOnly; SameSite=Strict; Path=/",
        state.ui_secret
    );
    // C12: a browser form post gets a 303 to the board, keeping the cookie.
    if body.is_form {
        (
            StatusCode::SEE_OTHER,
            [
                (header::LOCATION, "/".to_string()),
                (header::SET_COOKIE, cookie),
            ],
        )
            .into_response()
    } else {
        (
            StatusCode::OK,
            [(header::SET_COOKIE, cookie)],
            Json(json!({"ok":true})),
        )
            .into_response()
    }
}

/// POST /logout: clear the cookie.
async fn logout(State(state): State<Arc<ApiState>>, headers: HeaderMap) -> Response {
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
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
async fn index(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    // B4: a protected page redirects to /login when there is no UI cookie.
    if !ui_authed(&state, &headers, None) {
        return (
            StatusCode::SEE_OTHER,
            [(header::LOCATION, "/login".to_string())],
        )
            .into_response();
    }
    let engine = state.resolve_query(q.get("project").map(|s| s.as_str()));
    let approvals = engine
        .store
        .list_pending_approvals(&engine.config.project)
        .unwrap_or_default();
    let needs_check = engine
        .store
        .list_steps_by_state(&engine.config.project, "needs_check")
        .unwrap_or_default();
    let records = engine
        .store
        .list_records(&hboard_core::store::RecordFilter::default())
        .unwrap_or_default();
    let project = engine.config.project.clone();
    let prefix = format!("{}#", project);
    let holds = engine
        .store
        .list_holds()
        .unwrap_or_default()
        .into_iter()
        .filter(|h| h.target.starts_with(&prefix) || h.target.starts_with("team:"))
        .collect::<Vec<_>>();
    let waiting_spec: Vec<hboard_core::store::Record> = records
        .iter()
        .filter(|r| r.kind == "spec_row" && r.status != "approved")
        .cloned()
        .collect();
    let html = crate::web::render_index(
        &approvals,
        &needs_check,
        &records,
        &holds,
        &waiting_spec,
        &project,
        &state.project_names(),
    );
    with_csp(Html(html).into_response())
}

/// Helper for tests: hash a summary.
pub fn summary_hash(summary: &str) -> String {
    let mut h = Sha256::new();
    h.update(summary.as_bytes());
    hex::encode(h.finalize())
}
