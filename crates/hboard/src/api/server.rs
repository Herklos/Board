//! Axum HTTP server: /v1/call/<tool> for sessions, UI endpoints for the person.

use axum::{
    extract::{ConnectInfo, Path, Query, State},
    http::{header, HeaderMap, StatusCode, Uri},
    response::{Html, IntoResponse, Response},
    routing::{get, post, MethodRouter},
    Json, Router,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use hboard_core::engine::clock::{format_epoch, parse_epoch, SharedClock};
use hboard_core::engine::machine::{Engine, EngineError};
use hboard_core::engine::pm::{self, LinkItem};
use hboard_core::engine::telemetry::HostReport;
use hboard_core::store::{Approval, DomainInbox, Record, RecordFilter, Step, Store, StoreError};

use crate::hlog;

use super::owner_info;
use super::roles;

#[path = "daemon_address.rs"]
pub(super) mod daemon_address;
#[path = "documents.rs"]
mod documents;
#[path = "domain_templates.rs"]
pub(super) mod domain_templates;
#[path = "runner_queue.rs"]
mod runner_queue;

/// Shared API state. `engine` is the default (first) project; `engines` holds
/// every hosted project in config order (C8).
pub struct ApiState {
    /// Default engine, the first hosted project.
    pub engine: Arc<Engine>,
    /// Hosted project engines in config order.
    pub engines: Vec<Arc<Engine>>,
    /// Clock shared by the daemon and its engines.
    pub clock: SharedClock,
    /// UI file secret checked against the login form.
    pub ui_secret: String,
    /// H2: per-token rate buckets (token hash -> (last epoch second, tokens)).
    pub rate: std::sync::Mutex<HashMap<String, (i64, f64)>>,
    /// B7: per-request sequence for decide keys, so two concurrent decides on
    /// the same approval are distinct operations: one wins, one gets a typed
    /// `already_decided` conflict instead of an idempotent replay.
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
    /// Whether daemon configuration allows binding to all interfaces.
    pub listen_all_interfaces: bool,
    /// Owner-visible paths, limited to the daemon data directory.
    pub settings_paths: super::SettingsPaths,
    /// S1: the /app/ bundle info reported by /v1/status.
    pub app: crate::app::AppInfo,
    /// S1: `HBOARD_APP_DIR` override folder, read from disk per request.
    pub app_dir: Option<std::path::PathBuf>,
    /// S4: optional public URL (daemon.yaml `public_url`); its host is also
    /// accepted by the Origin/Host check, and https makes the cookie Secure.
    pub public_url: Option<String>,
    /// S4: failed-login attempts per peer address (5 per 60 s -> 429).
    pub login_attempts: LoginLimiter,
    /// S5: the device store (~/.hboard/devices.db).
    pub devices: Arc<dyn hboard_core::store::devices::DeviceStore>,
    /// S5: in-memory set of active device token hashes -> (device id, last
    /// seen epoch). Updated synchronously on create/revoke, so a revoked
    /// device is refused on its very next call.
    pub active_devices: Arc<std::sync::Mutex<HashMap<String, (String, i64)>>>,
    /// S5: idle expiry for device sessions (daemon.yaml `device_idle_days`).
    pub device_idle_secs: i64,
    /// Daemon configuration captured at startup, for settings and routing.
    pub daemon_config: hboard_core::config::daemon::DaemonConfig,
    /// Wakes `wait_for_work` when a submit, file, release, or approval can
    /// create claimable work. Also notified on shutdown.
    pub work_wake: Arc<tokio::sync::Notify>,
    /// Bounds concurrent runner queue waits across projects.
    pub runner_waits: tokio::sync::Semaphore,
    /// Advisory runner observations, never persisted.
    pub runner_metadata: super::RunnerMetadata,
    /// Set when the daemon is shutting down so a wait returns promptly.
    pub stopping: Arc<std::sync::atomic::AtomicBool>,
}

impl std::fmt::Debug for ApiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiState")
            .field("engine", &self.engine)
            .field("engines", &self.engines)
            .field("ui_secret", &self.ui_secret)
            .field("rate", &self.rate)
            .field("decide_seq", &self.decide_seq)
            .field("started_at", &self.started_at)
            .field("last_sweep", &self.last_sweep)
            .field("db_paths", &self.db_paths)
            .field("own_addr", &self.own_addr)
            .field("app", &(self.app.source.as_str(), self.app.hash.as_str()))
            .field("app_dir", &self.app_dir)
            .field("public_url", &self.public_url)
            .field("login_attempts", &self.login_attempts)
            .field("active_devices", &self.active_devices)
            .field("device_idle_secs", &self.device_idle_secs)
            .finish_non_exhaustive()
    }
}

impl ApiState {
    /// Builds one-project API state with an in-memory device store.
    ///
    /// # Panics
    ///
    /// Panics when the in-memory devices database cannot be opened.
    pub fn single(engine: Arc<Engine>, clock: SharedClock, ui_secret: String) -> Self {
        ApiState {
            engines: vec![Arc::clone(&engine)],
            engine,
            clock,
            ui_secret,
            rate: std::sync::Mutex::new(HashMap::new()),
            decide_seq: std::sync::atomic::AtomicU64::new(0),
            started_at: hboard_core::engine::clock::real_clock().now_epoch(),
            last_sweep: Arc::new(std::sync::atomic::AtomicI64::new(0)),
            db_paths: HashMap::new(),
            own_addr: "127.0.0.1:7878".into(),
            listen_all_interfaces: false,
            settings_paths: super::SettingsPaths::default(),
            app: crate::app::AppInfo::embedded(),
            app_dir: None,
            public_url: None,
            login_attempts: LoginLimiter::default(),
            devices: match hboard_sqlite::devices::DevicesDb::in_memory() {
                Ok(d) => Arc::new(d),
                Err(e) => panic!("in-memory devices db: {e}"),
            },
            active_devices: Arc::new(std::sync::Mutex::new(HashMap::new())),
            device_idle_secs: 90 * 86_400,
            daemon_config: hboard_core::config::daemon::DaemonConfig::default(),
            work_wake: crate::work_wait::new_wake(),
            runner_waits: tokio::sync::Semaphore::new(32),
            runner_metadata: super::RunnerMetadata::default(),
            stopping: crate::work_wait::new_stopping(),
        }
    }

    /// S4: the UI cookie carries Secure when `public_url` is https.
    pub fn secure_cookie(&self) -> bool {
        self.public_url
            .as_deref()
            .is_some_and(|u| u.starts_with("https://"))
    }

    /// Returns hosted project names in config order.
    pub fn project_names(&self) -> Vec<String> {
        self.engines
            .iter()
            .map(|e| e.config.project.clone())
            .collect()
    }

    /// API resolution (C8): X-HBoard-Project header names the project; with no
    /// header and exactly one project that project is used, otherwise the
    /// error is `project_required`.
    ///
    /// # Errors
    ///
    /// Returns 404 `unknown_project` when `header` names a project that is not
    /// hosted, and 400 `project_required` when `header` is absent and the
    /// daemon does not host exactly one project.
    pub fn resolve_header(
        &self,
        header: Option<&str>,
    ) -> Result<Arc<Engine>, (StatusCode, Json<Value>)> {
        if let Some(name) = header {
            return self
                .engines
                .iter()
                .find(|e| e.config.project == name)
                .cloned()
                .ok_or_else(|| {
                    (
                        StatusCode::NOT_FOUND,
                        Json(json!({ "ok": false, "error": { "code": "unknown_project", "rule": format!("No project named '{}' is hosted.", name), "next": "Check the projects in daemon.yaml." } })),
                    )
                });
        }
        if self.engines.len() == 1 {
            if let Some(engine) = self.engines.first() {
                return Ok(Arc::clone(engine));
            }
        }
        Err((
            StatusCode::BAD_REQUEST,
            Json(
                json!({ "ok": false, "error": { "code": "project_required", "rule": "This daemon hosts several projects; send X-HBoard-Project (HBOARD_PROJECT in the shim).", "next": format!("Set HBOARD_PROJECT to one of: {}", self.project_names().join(", ")) } }),
            ),
        ))
    }

    /// UI resolution (C8): ?project= selects the project, default the first.
    pub fn resolve_query(&self, q: Option<&str>) -> Arc<Engine> {
        match q {
            Some(name) => self
                .engines
                .iter()
                .find(|e| e.config.project == name)
                .cloned()
                .unwrap_or_else(|| Arc::clone(&self.engine)),
            None => Arc::clone(&self.engine),
        }
    }
}

/// Build the router. H8: every response carries the security header set.
/// S4: every owner/UI route that the peer check and the owner credential
/// gate — one table, used to build the router and by the route-table test.
/// `/app/` is excluded (static, public); `/v1/call/{tool}` is excluded (role
/// tokens only, not peer-gated — the listen rule keeps it on private
/// networks; see `docs/THREAT_MODEL.md`).
pub const OWNER_ROUTES: &[(&str, &[&str])] = &[
    ("/", &["GET"]),
    ("/login", &["GET", "POST"]),
    ("/logout", &["POST"]),
    ("/v1/needs-you", &["GET"]),
    ("/v1/needs-you/all", &["GET"]),
    ("/v1/board", &["GET"]),
    ("/v1/domain-templates", &["GET"]),
    ("/v1/domain-templates/{id}/preview", &["POST"]),
    ("/v1/domain-templates/{id}/activate", &["POST"]),
    ("/v1/domain-templates/{id}/deactivate", &["POST"]),
    ("/v1/domains", &["GET"]),
    ("/v1/tags", &["GET"]),
    ("/v1/domains/usage", &["GET"]),
    ("/v1/domains/validator-metrics", &["GET"]),
    ("/v1/settings", &["GET", "PATCH"]),
    ("/v1/settings/address", &["PATCH"]),
    ("/v1/roles/{name}", &["GET", "PATCH"]),
    ("/v1/about", &["GET"]),
    ("/v1/agents", &["GET"]),
    ("/v1/agents/all", &["GET"]),
    ("/v1/records", &["POST"]),
    ("/v1/records/{id}", &["GET"]),
    ("/v1/records/{id}/links-tags", &["PATCH"]),
    ("/v1/documents", &["GET", "POST"]),
    ("/v1/canon/preview", &["GET"]),
    ("/v1/documents/{id}", &["GET"]),
    ("/v1/documents/{id}/revisions", &["GET"]),
    ("/v1/documents/{id}/drift", &["POST"]),
    ("/v1/records/{id}/proposals", &["POST"]),
    ("/v1/roadmap", &["GET"]),
    ("/v1/releases", &["GET"]),
    ("/v1/releases/{id}", &["GET"]),
    ("/v1/approvals/{id}/memory", &["GET"]),
    ("/v1/approvals/{id}/decide", &["POST"]),
    ("/v1/holds/{target}/release", &["POST"]),
    ("/v1/holds/{target}/reopen", &["POST"]),
    ("/v1/holds/{target}/withdraw", &["POST"]),
    ("/v1/events", &["GET"]),
    ("/v1/status", &["GET"]),
    ("/v1/owner/tokens", &["GET", "POST"]),
    ("/v1/owner/tokens/revoke", &["POST"]),
    ("/v1/owner/tokens/rotate", &["POST"]),
    // S5: device sessions — pair-code minting and device management.
    ("/v1/owner/pair-codes", &["POST"]),
    ("/v1/owner/devices", &["GET"]),
    ("/v1/owner/devices/{id}/revoke", &["POST"]),
    ("/v1/owner/questions", &["GET"]),
    ("/v1/owner/questions/answer", &["POST"]),
];

/// The `MethodRouter` for one (path, method) entry of `OWNER_ROUTES`.
fn owner_method_router(path: &str, method: &str) -> MethodRouter<Arc<ApiState>> {
    match (path, method) {
        ("/", "GET") => get(root),
        ("/login", "GET") => get(login_form),
        ("/login", "POST") => post(login_submit),
        ("/logout", "POST") => post(logout),
        ("/v1/needs-you", "GET") => get(needs_you),
        ("/v1/needs-you/all", "GET") => get(needs_you_all),
        ("/v1/board", "GET") => get(board),
        ("/v1/domain-templates", "GET") => get(domain_templates::list),
        ("/v1/domain-templates/{id}/preview", "POST") => post(domain_templates::preview),
        ("/v1/domain-templates/{id}/activate", "POST") => post(domain_templates::activate),
        ("/v1/domain-templates/{id}/deactivate", "POST") => post(domain_templates::deactivate),
        ("/v1/domains", "GET") => get(domain_catalog),
        ("/v1/tags", "GET") => get(list_tags),
        ("/v1/domains/usage", "GET") => get(domain_usage),
        ("/v1/domains/validator-metrics", "GET") => get(domain_validator_metrics),
        ("/v1/settings", "GET") => get(owner_info::settings),
        ("/v1/settings", "PATCH") => axum::routing::patch(patch_settings),
        ("/v1/settings/address", "PATCH") => axum::routing::patch(daemon_address::patch),
        ("/v1/roles/{name}", "GET") => get(roles::get_role),
        ("/v1/roles/{name}", "PATCH") => axum::routing::patch(roles::patch_role),
        ("/v1/about", "GET") => get(owner_info::about),
        ("/v1/agents", "GET") => get(owner_info::agents),
        ("/v1/agents/all", "GET") => get(owner_info::agents_all),
        ("/v1/records", "POST") => post(create_record),
        ("/v1/records/{id}", "GET") => get(record_detail),
        ("/v1/records/{id}/links-tags", "PATCH") => axum::routing::patch(patch_links_tags),
        ("/v1/canon/preview", "GET") => get(documents::canon_preview),
        ("/v1/documents", "GET") => get(documents::list_documents),
        ("/v1/documents", "POST") => post(documents::post_document),
        ("/v1/documents/{id}", "GET") => get(documents::get_document),
        ("/v1/documents/{id}/revisions", "GET") => get(documents::document_revisions),
        ("/v1/documents/{id}/drift", "POST") => post(choose_drift),
        ("/v1/records/{id}/proposals", "POST") => post(propose_record),
        ("/v1/roadmap", "GET") => get(roadmap),
        ("/v1/releases", "GET") => get(releases),
        ("/v1/releases/{id}", "GET") => get(release_detail),
        ("/v1/approvals/{id}/memory", "GET") => get(documents::approval_memory),
        ("/v1/approvals/{id}/decide", "POST") => post(decide_approval),
        ("/v1/holds/{target}/release", "POST") => post(hold_release),
        ("/v1/holds/{target}/reopen", "POST") => post(hold_reopen),
        ("/v1/holds/{target}/withdraw", "POST") => post(hold_withdraw),
        ("/v1/events", "GET") => get(events),
        ("/v1/status", "GET") => get(status),
        ("/v1/owner/tokens", "GET") => get(owner_list_tokens),
        ("/v1/owner/tokens", "POST") => post(owner_create_token),
        ("/v1/owner/tokens/revoke", "POST") => post(owner_revoke_token),
        ("/v1/owner/tokens/rotate", "POST") => post(owner_rotate_token),
        ("/v1/owner/pair-codes", "POST") => post(owner_create_pair_code),
        ("/v1/owner/devices", "GET") => get(owner_list_devices),
        ("/v1/owner/devices/{id}/revoke", "POST") => post(owner_revoke_device),
        ("/v1/owner/questions", "GET") => get(owner_list_questions),
        ("/v1/owner/questions/answer", "POST") => post(owner_answer_question),
        other => unreachable!("OWNER_ROUTES entry without a handler: {:?}", other),
    }
}

/// Public icon. Redirect only when the served bundle holds the icon: the
/// fallback bundle has none, and a redirect to a 404 helps nobody.
async fn favicon(State(state): State<Arc<ApiState>>) -> Response {
    if crate::app::has_file(&state, "assets/favicon-32.png") {
        axum::response::Redirect::temporary("/app/assets/favicon-32.png").into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

/// Builds the axum router for call, app, owner, and pair routes.
pub fn router(state: Arc<ApiState>) -> Router {
    let mut r = Router::new()
        // Role-token endpoint: not peer-gated (S4), never the UI cookie.
        .route("/v1/call/{tool}", post(call_tool))
        .route("/v1/runner/queue", get(runner_queue::queue))
        .route("/v1/loop/snapshot", post(loop_snapshot))
        .route("/v1/loop/commit", post(loop_commit))
        .route("/v1/loop/policy", post(loop_policy))
        // S1: the static app bundle on its own origin path, no login.
        // Browsers ask for /favicon.ico before the shell.
        .route("/favicon.ico", get(favicon))
        .route("/app", get(crate::app::app_redirect))
        .route("/app/", get(crate::app::app_file))
        .route("/app/{*path}", get(crate::app::app_file));
    // S4: owner/UI routes come from the OWNER_ROUTES table.
    for (path, methods) in OWNER_ROUTES {
        let Some((first, rest)) = methods.split_first() else {
            continue;
        };
        let mut mr: MethodRouter<Arc<ApiState>> = owner_method_router(path, first);
        for m in rest {
            mr = mr.merge(owner_method_router(path, m));
        }
        r = r.route(path, mr);
    }
    // S5: /pair is the one cookie-less flow — the pairing code itself is the
    // credential, so it sits outside OWNER_ROUTES (no owner cookie needed).
    r = r.route("/pair", get(pair_page).post(pair_submit));
    r.layer(axum::middleware::from_fn(security_headers_mw))
        .with_state(state)
}

/// H8 CSP: nothing external, no frames, no base tag; inline styles allowed
/// (the pages use style attributes), scripts never; images from this origin
/// only (the login and pairing pages show the favicon).
pub const CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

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
    // Keep the browser's real Origin on native form POSTs without sending
    // the referrer's path or query, which can contain a pairing code.
    ins(header::REFERRER_POLICY, "origin");
    ins(header::CACHE_CONTROL, "no-store");
    Response::from_parts(parts, body)
}

/// Header fields one request may carry. Repeated names count separately,
/// the same way the HTTP/1 parser counts lines (DN-42).
const MAX_HEADER_FIELDS: usize = 100;

/// Cookie pairs one request may carry, across every `Cookie` header.
/// An empty segment does not count. A value that is not UTF-8 is a flood.
const MAX_COOKIE_PAIRS: usize = 64;

/// F-001: too many header fields or cookie pairs. Checked before any handler,
/// so the flood is not a login attempt.
fn header_flood(headers: &HeaderMap) -> bool {
    if headers.iter().count() > MAX_HEADER_FIELDS {
        return true;
    }
    let mut pairs = 0usize;
    for value in headers.get_all(header::COOKIE) {
        let Ok(text) = value.to_str() else {
            return true;
        };
        for part in text.split(';') {
            if part.trim().is_empty() {
                continue;
            }
            pairs += 1;
            if pairs > MAX_COOKIE_PAIRS {
                return true;
            }
        }
    }
    false
}

/// 431 with a short JSON body and `Connection: close`. The body does not
/// echo any header.
fn headers_too_large() -> Response {
    let resp = (
        StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
        Json(json!({
            "ok": false,
            "error": {
                "code": "headers_too_large",
                "rule": "A request may carry at most 100 header fields and 64 cookies.",
                "next": "Send a smaller request."
            }
        })),
    )
        .into_response();
    let mut resp = add_security_headers(resp);
    resp.headers_mut().insert(
        header::CONNECTION,
        header::HeaderValue::from_static("close"),
    );
    resp
}

async fn security_headers_mw(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if header_flood(req.headers()) {
        return headers_too_large();
    }
    let path = req.uri().path().to_string();
    if (path != "/v1/runner/queue" || req.method() != axum::http::Method::GET)
        && runner_queue::has_runner_bearer(req.headers())
    {
        return add_security_headers(runner_queue::scope_error());
    }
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

/// (host, port) of a URL/Host/Origin value, filling the scheme's default
/// port so `https://host` and `https://host:443` compare equal — and a right
/// host on a wrong port does not (S4).
fn host_port_of(s: &str) -> (String, u16) {
    let scheme_port = if s.starts_with("https://") {
        443
    } else if s.starts_with("http://") {
        80
    } else {
        0 // no scheme: the value must carry an explicit port
    };
    let hp = host_of(s);
    if let Some(rest) = hp.strip_prefix('[') {
        // [::1]:7878
        if let Some(close) = rest.find(']') {
            let host = &rest[..close];
            let port = rest[close + 1..]
                .strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok())
                .unwrap_or(scheme_port);
            return (host.to_string(), port);
        }
    }
    match hp.rfind(':') {
        Some(i) if hp[i + 1..].parse::<u16>().is_ok() => (
            hp[..i].to_string(),
            hp[i + 1..].parse().unwrap_or(scheme_port),
        ),
        _ => (hp, scheme_port),
    }
}

/// W4-1: when the daemon listens on a wildcard host (0.0.0.0, ::, empty), the
/// loopback names on the SAME port are also accepted, so a loopback browser or
/// `hboard pair` on the host (which sends Host/Origin 127.0.0.1:<port>, never
/// 0.0.0.0:<port>) works. No other host is added: DNS rebinding keeps the
/// attacker's name in the Host header.
fn wildcard_loopback_ok(own_host: &str, own_port: u16, host: &str, port: u16) -> bool {
    matches!(own_host, "0.0.0.0" | "::" | "")
        && port == own_port
        && matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// H8+S4+W4-1: every UI POST must come from the daemon's own address, from
/// the `public_url` host, or — on a wildcard listen — from a loopback name on
/// the same port: an Origin header matching one of them, or, when Origin is
/// absent, a Host header matching one of them. Host AND port must match.
pub(super) fn origin_ok(state: &ApiState, headers: &HeaderMap) -> bool {
    let (own_host, own_port) = host_port_of(&state.own_addr);
    let candidates = |v: &str| {
        let (h, p) = host_port_of(v);
        (h == own_host && p == own_port)
            || state.public_url.as_deref().is_some_and(|pu| {
                let (ph, pp) = host_port_of(pu);
                h == ph && p == pp
            })
            || wildcard_loopback_ok(&own_host, own_port, &h, p)
    };
    match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        Some(o) => candidates(o),
        None => headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .is_some_and(candidates),
    }
}

pub(super) fn foreign_origin() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({"ok":false,"error":{"code":"foreign_origin","rule":"POSTs must come from the daemon's own address.","next":"Open the UI at the daemon's address."}})),
    )
        .into_response()
}

/// S4: the source-address check for every owner/UI route. Canonicalise
/// IPv4-mapped IPv6 first, so `::ffff:127.0.0.1` is loopback and
/// `::ffff:8.8.8.8` is not. Loopback (all of 127.0.0.0/8 and `::1`), tailnet
/// 100.64.0.0/10 and tailnet `fd7a:115c:a1e0::/48` pass; everything else does not.
#[must_use]
pub fn peer_allowed(ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        IpAddr::V4(v4) => IpAddr::V4(v4),
    };
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_loopback() {
                return true;
            }
            let o = v4.octets();
            // 100.64.0.0/10
            o[0] == 100 && (o[1] & 0xC0) == 0x40
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                return true;
            }
            let seg = v6.segments();
            // fd7a:115c:a1e0::/48
            seg[0] == 0xfd7a && seg[1] == 0x115c && seg[2] == 0xa1e0
        }
    }
}

/// Loopback or tailnet range (100.64.0.0/10, `fd7a:115c:a1e0::/48`), string
/// form; kept for the M6/F1 tests. Names count as loopback.
#[must_use]
pub fn is_loopback_or_tailnet(addr: &str) -> bool {
    if addr == "localhost" {
        return true;
    }
    if let Ok(ip) = addr.parse::<IpAddr>() {
        return peer_allowed(ip);
    }
    // host:port form (IPv4 with port): strip the port and retry.
    if let Some((host, _)) = addr.rsplit_once(':') {
        if let Ok(ip) = host.parse::<IpAddr>() {
            return peer_allowed(ip);
        }
    }
    false
}

/// S4: the listen rule, decided before binding. Loopback or tailnet
/// addresses are accepted; `0.0.0.0/::` and any other address need
/// `listen_all_interfaces: true`. The error carries the catalogue code
/// E-CFG-043 (`listen_not_private`).
///
/// # Errors
///
/// Returns `E-CFG-080` for malformed addresses, or
/// `E-CFG-043` `listen_not_private` when `allow_all` is false and
/// `addr` is not a loopback or tailnet address.
pub fn check_listen(addr: &str, allow_all: bool) -> Result<(), String> {
    let hostname_and_port = addr.rsplit_once(':').is_some_and(|(host, port)| {
        !host.is_empty()
            && host.bytes().any(|byte| byte.is_ascii_alphabetic())
            && host
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
            && port.parse::<u16>().is_ok()
    });
    if addr.parse::<std::net::SocketAddr>().is_err() && !hostname_and_port {
        return Err(format!(
            "E-CFG-080: invalid listen address '{addr}'; use HOST:PORT"
        ));
    }
    if allow_all {
        return Ok(());
    }
    let (host, _port) = host_port_of(addr);
    if host == "localhost" {
        return Ok(());
    }
    if host == "0.0.0.0" || host == "::" || host.is_empty() {
        return Err(format!(
            "E-CFG-043 listen_not_private: '{addr}' binds every interface; set listen_all_interfaces: true in daemon.yaml to accept that, or listen on a loopback/tailnet address"
        ));
    }
    match host.parse::<IpAddr>() {
        Ok(ip) if peer_allowed(ip) => Ok(()),
        _ => Err(format!(
            "E-CFG-043 listen_not_private: '{addr}' is not a loopback or tailnet address; set listen_all_interfaces: true in daemon.yaml to accept that, or listen on 127.0.0.0, ::1, 100.64.0.0/10 or fd7a:115c:a1e0::/48"
        )),
    }
}

/// Value of cookie `name` in the Cookie header, if present.
fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookies = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookies.split(';') {
        let part = part.trim();
        if let Some(v) = part.strip_prefix(name).and_then(|r| r.strip_prefix('=')) {
            return Some(v.to_string());
        }
    }
    None
}

/// S5: an owner credential is either a paired-device token (cookie
/// `hboard_ui=<device token>` or `Authorization: Bearer <device token>`) or
/// the file secret in the cookie — the file secret counts from loopback
/// peers only (DN-25: a tailnet peer must pair instead).
#[derive(Debug, Clone, PartialEq)]
pub enum Owner {
    /// Paired device, carrying its device id.
    Device(String),
    /// File secret presented by a loopback peer.
    FileSecret,
}

enum DeviceFail {
    Expired,
    Unknown,
}

/// S5: resolve a device token hash to an active device. Refuses a revoked or
/// idle-expired device; records activity at most once per 60 s per device.
/// On an in-memory miss the store is consulted once, so a revoked device is
/// reported as Expired (403 `device_expired`) and not as a wrong credential.
fn device_session(state: &ApiState, hash: &str) -> Result<String, DeviceFail> {
    let now = state.clock.now_epoch();
    let Ok(mut map) = state.active_devices.lock() else {
        return Err(DeviceFail::Unknown);
    };
    if let Some((id, last_seen)) = map.get(hash).cloned() {
        if now - last_seen > state.device_idle_secs {
            map.remove(hash);
            return Err(DeviceFail::Expired);
        }
        if now - last_seen >= 60 {
            map.insert(hash.to_string(), (id.clone(), now));
            let at = hboard_core::engine::clock::format_epoch(now);
            let _ = state.devices.touch_device(&id, &at);
        }
        Ok(id)
    } else {
        drop(map);
        match state.devices.get_device_by_token_hash(hash) {
            Ok(Some(d)) => {
                // A cache miss can also follow idle expiry. Recheck the
                // persisted last activity before accepting the session.
                let last_seen = d
                    .last_seen
                    .as_deref()
                    .map_or_else(|| parse_epoch(&d.created_at), parse_epoch);
                if now.saturating_sub(last_seen) > state.device_idle_secs {
                    return Err(DeviceFail::Expired);
                }
                if let Ok(mut map) = state.active_devices.lock() {
                    map.insert(hash.to_string(), (d.id.clone(), last_seen));
                }
                Ok(d.id)
            }
            Ok(None) => {
                // Either never issued, or revoked: both are refused; the
                // caller maps Unknown to wrong_credential (bearer) or
                // no_ui_cookie (cookie), Expired to device_expired.
                if state
                    .devices
                    .list_devices()
                    .is_ok_and(|l| l.iter().any(|x| x.token_hash == hash))
                {
                    Err(DeviceFail::Expired)
                } else {
                    Err(DeviceFail::Unknown)
                }
            }
            Err(_) => Err(DeviceFail::Unknown),
        }
    }
}

fn device_expired() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({ "ok": false, "error": { "code": "device_expired", "rule": "This device session was revoked or expired after inactivity.", "next": "Pair again: run `hboard pair` on the daemon host and open the link on this device." } })),
    )
        .into_response()
}

/// S5: resolve the owner credential of a request. `Authorization` always
/// means a device token here (role tokens are rejected with
/// `wrong_credential`); without it the UI cookie carries either a device token
/// or, from loopback only, the file secret.
pub(super) fn owner_auth(
    state: &ApiState,
    headers: &HeaderMap,
    peer: IpAddr,
) -> Result<Owner, Box<Response>> {
    if let Some(a) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        let tok = a.strip_prefix("Bearer ").unwrap_or(a);
        let h = crate::tokens::hash_token(tok);
        return match device_session(state, &h) {
            Ok(id) => Ok(Owner::Device(id)),
            Err(DeviceFail::Expired) => Err(Box::new(device_expired())),
            Err(DeviceFail::Unknown) => Err(Box::new(wrong_credential())),
        };
    }
    if let Some(val) = cookie_value(headers, "hboard_ui") {
        let h = crate::tokens::hash_token(&val);
        match device_session(state, &h) {
            Ok(id) => return Ok(Owner::Device(id)),
            Err(DeviceFail::Expired) => return Err(Box::new(device_expired())),
            Err(DeviceFail::Unknown) => {}
        }
        if constant_time_eq(&val, &state.ui_secret) && peer.is_loopback() {
            return Ok(Owner::FileSecret);
        }
    }
    Err(Box::new(no_ui_cookie()))
}

/// Check for any owner credential in the UI cookie (used to reject owner
/// credentials on the role-token endpoint /v1/call). S5: a device cookie
/// counts too.
fn ui_authed(state: &ApiState, headers: &HeaderMap) -> bool {
    match cookie_value(headers, "hboard_ui") {
        Some(val) => {
            device_session(state, &crate::tokens::hash_token(&val)).is_ok()
                || constant_time_eq(&val, &state.ui_secret)
        }
        None => false,
    }
}

fn no_ui_cookie() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "ok": false, "error": { "code": "no_ui_cookie", "rule": "The UI cookie is required.", "next": "Log in with the UI secret." } })),
    )
        .into_response()
}

pub(super) fn source_not_allowed() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({ "ok": false, "error": { "code": "source_not_allowed", "rule": "This endpoint answers loopback and tailnet peers only.", "next": "Reach the daemon over the tailnet or from the same machine." } })),
    )
        .into_response()
}

/// S4+S5: the shared gate for every owner/UI route: a refused peer gets 403
/// `source_not_allowed`, a role token gets 403 `wrong_credential`, a revoked or
/// idle-expired device gets 403 `device_expired`, no credential gets 401
/// `no_ui_cookie`. Checked in this order (DN-21).
pub(super) fn gate(state: &ApiState, headers: &HeaderMap, peer: IpAddr) -> Option<Response> {
    if !peer_allowed(peer) {
        return Some(source_not_allowed());
    }
    owner_auth(state, headers, peer).err().map(|r| *r)
}

fn settings_request_key(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.trim().is_empty() && value.len() <= 128)
}

async fn patch_settings(
    State(state): State<Arc<ApiState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Result<Json<Value>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if !peer_allowed(peer.ip()) {
        return source_not_allowed();
    }
    let actor = match owner_auth(&state, &headers, peer.ip()) {
        Ok(Owner::FileSecret) => "local-ui".to_owned(),
        Ok(Owner::Device(id)) => format!("device:{id}"),
        Err(response) => return *response,
    };
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let error = |status: StatusCode, code: &str, key: Option<&str>| {
        (
            status,
            Json(json!({"ok": false, "error": {"code": code, "key": key}})),
        )
            .into_response()
    };
    let Some(request_key) = settings_request_key(&headers) else {
        return error(StatusCode::BAD_REQUEST, "bad_idempotency_key", None);
    };
    let body = match body {
        Ok(Json(body)) => body,
        Err(rejection) => return error(rejection.status(), "invalid_json", None),
    };
    let Some(object) = body.as_object().filter(|object| !object.is_empty()) else {
        return error(StatusCode::BAD_REQUEST, "invalid_settings_object", None);
    };
    let mut changes = Vec::new();
    for (name, value) in object {
        let Some(key) = hboard_core::config::daemon::TIMING_KEYS
            .iter()
            .find(|key| key.name == name)
        else {
            return error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "setting_not_editable",
                Some(name),
            );
        };
        let value = if value.is_null() {
            None
        } else if let Some(value) = value.as_i64() {
            if !(1..=key.max).contains(&value) {
                return error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "setting_range",
                    Some(name),
                );
            }
            Some(value)
        } else {
            return error(StatusCode::UNPROCESSABLE_ENTITY, "setting_type", Some(name));
        };
        changes.push((key.name, value, (key.read)(&state.daemon_config)));
    }
    let Some(dir) = state.settings_paths.data_dir() else {
        return page_store_error();
    };
    let path = std::path::Path::new(dir).join("settings.db");
    let request_hash = crate::tokens::hash_token(request_key);
    let fingerprint = crate::tokens::hash_token(&body.to_string());
    match hboard_sqlite::settings::apply_changes(
        &path,
        &actor,
        state.clock.now_epoch(),
        (&request_hash, &fingerprint),
        &changes,
    ) {
        Ok(true) => Json(json!({"ok": true})).into_response(),
        Ok(false) => error(StatusCode::CONFLICT, "idempotency_conflict", None),
        Err(_) => page_store_error(),
    }
}

/// S4: failed /login attempts per peer: 5 within 60 s -> 429 with
/// Retry-After; a success resets the peer; the table is bounded at 1024
/// addresses, evicting the one with the oldest attempt. Uses the injected
/// clock (DN-22: the H2 token-bucket limiter does not fit a sliding window
/// with reset-on-success, so this is a small dedicated table).
#[derive(Debug, Default)]
pub struct LoginLimiter {
    map: std::sync::Mutex<std::collections::BTreeMap<IpAddr, std::collections::VecDeque<i64>>>,
}

impl LoginLimiter {
    const WINDOW_SECS: i64 = 60;
    const MAX_FAILS: usize = 5;
    const MAX_PEERS: usize = 1024;

    /// A failed attempt at `now`: None to record it (401), `Some(retry_after)`
    /// when the peer is already over the limit (429).
    pub fn failed(&self, peer: IpAddr, now: i64) -> Option<i64> {
        let mut map = self.map.lock().ok()?;
        let entry = map.entry(peer).or_default();
        while entry.front().is_some_and(|t| now - t >= Self::WINDOW_SECS) {
            entry.pop_front();
        }
        if entry.len() >= Self::MAX_FAILS {
            let oldest = *entry.front().unwrap_or(&now);
            return Some(Self::WINDOW_SECS - (now - oldest));
        }
        entry.push_back(now);
        if map.len() > Self::MAX_PEERS {
            // Evict the peer whose oldest attempt is the oldest.
            let oldest_peer = map
                .iter()
                .min_by_key(|(_, q)| q.front().copied().unwrap_or(i64::MAX))
                .map(|(p, _)| *p);
            if let Some(p) = oldest_peer {
                if p != peer {
                    map.remove(&p);
                }
            }
        }
        None
    }

    /// A successful login resets the peer's counter.
    pub fn succeeded(&self, peer: IpAddr) {
        if let Ok(mut map) = self.map.lock() {
            map.remove(&peer);
        }
    }

    /// Returns the number of tracked peer addresses.
    pub fn len(&self) -> usize {
        self.map.lock().map_or(0, |m| m.len())
    }

    /// Returns true when no peer addresses are tracked.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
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

/// S5: rebuild the in-memory active-device set at daemon start: every device
/// row that is not revoked, keyed by token hash, with its last-seen epoch.
pub fn load_active_devices(
    devices: &dyn hboard_core::store::devices::DeviceStore,
) -> HashMap<String, (String, i64)> {
    let mut map = HashMap::new();
    if let Ok(list) = devices.list_devices() {
        for d in list {
            if d.revoked_at.is_none() {
                let seen = d.last_seen.as_deref().map_or_else(
                    || hboard_core::engine::clock::parse_epoch(&d.created_at),
                    hboard_core::engine::clock::parse_epoch,
                );
                map.insert(d.token_hash, (d.id, seen));
            }
        }
    }
    map
}

/// S5: create a device session: random id and 256-bit token, only the
/// SHA-256 hash stored, and the in-memory set updated synchronously so the
/// token works at once (and a later revoke refuses it at once).
fn create_device_session(
    state: &ApiState,
    label: &str,
) -> Result<(hboard_core::store::devices::Device, String), Box<Response>> {
    let id = format!("dev-{}", hex::encode(rand::random::<[u8; 8]>()));
    let token = hex::encode(rand::random::<[u8; 32]>());
    let hash = crate::tokens::hash_token(&token);
    let now = state.clock.now_epoch();
    let at = hboard_core::engine::clock::format_epoch(now);
    let dev = hboard_core::store::devices::Device {
        id: id.clone(),
        label: label.to_string(),
        token_hash: hash.clone(),
        created_at: at.clone(),
        last_seen: Some(at),
        revoked_at: None,
    };
    if let Err(e) = state.devices.create_device(&dev) {
        return Err(Box::new(
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": { "code": "device_store", "rule": format!("Could not store the device: {e}") } })),
            )
                .into_response(),
        ));
    }
    if let Ok(mut map) = state.active_devices.lock() {
        map.insert(hash, (id, now));
    }
    Ok((dev, token))
}

/// Process-local mark for a device session minted by loopback `/login`.
/// The key is not a token hash, so device lookup never treats it as a session.
fn local_owner_key(device_id: &str) -> String {
    format!("local-owner:{device_id}")
}

fn mark_local_owner(state: &ApiState, device_id: &str) {
    if let Ok(mut map) = state.active_devices.lock() {
        map.insert(
            local_owner_key(device_id),
            (device_id.to_string(), state.clock.now_epoch()),
        );
    }
}

pub(super) fn local_login_session(state: &ApiState, device_id: &str) -> bool {
    state
        .active_devices
        .lock()
        .is_ok_and(|map| map.contains_key(&local_owner_key(device_id)))
}

/// S5: the Set-Cookie value for a device session cookie.
fn device_cookie(state: &ApiState, token: &str) -> String {
    let secure = if state.secure_cookie() {
        "; Secure"
    } else {
        ""
    };
    format!("hboard_ui={token}; HttpOnly; SameSite=Strict; Path=/{secure}")
}

/// Minimal HTML escaping for server-rendered pages.
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The one session endpoint: POST /v1/call/<tool>. Role tokens only.
#[expect(
    clippy::too_many_lines,
    reason = "rate-limit casts stay inline beside the token bucket"
)]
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
    if ui_authed(&state, &headers) {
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
        let Ok(mut rate) = state.rate.lock() else {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"ok":false,"error":{"code":"store","rule":"rate lock poisoned","next":"Retry."}})),
            )
                .into_response();
        };
        let entry = rate.entry(th).or_insert((now, lim.rate_limit_burst));
        #[expect(
            clippy::as_conversions,
            reason = "elapsed seconds is a small non-negative rate-limit quantity"
        )]
        #[expect(
            clippy::cast_precision_loss,
            reason = "elapsed seconds is a small non-negative rate-limit quantity"
        )]
        let elapsed = (now - entry.0).max(0) as f64;
        entry.1 = (entry.1 + elapsed * lim.rate_limit_rps).min(lim.rate_limit_burst);
        entry.0 = now;
        if entry.1 < 1.0 {
            #[expect(
                clippy::as_conversions,
                reason = "retry delay is a small non-negative rate-limit quantity"
            )]
            #[expect(
                clippy::cast_possible_truncation,
                reason = "retry delay is a small non-negative rate-limit quantity"
            )]
            #[expect(
                clippy::cast_sign_loss,
                reason = "retry delay is a small non-negative rate-limit quantity"
            )]
            let retry_after_ms = ((1.0 - entry.1) / lim.rate_limit_rps * 1000.0).ceil() as u64;
            #[expect(
                clippy::as_conversions,
                reason = "burst size is a small non-negative rate-limit quantity"
            )]
            #[expect(
                clippy::cast_possible_truncation,
                reason = "burst size is a small non-negative rate-limit quantity"
            )]
            #[expect(
                clippy::cast_sign_loss,
                reason = "burst size is a small non-negative rate-limit quantity"
            )]
            let burst = lim.rate_limit_burst as u64;
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({ "ok": false, "error": { "code": "rate_limited", "rule": format!("Over {} requests/second for this token (burst {}).", lim.rate_limit_rps, burst), "next": "Slow down.", "retry_after_ms": retry_after_ms } })),
            )
                .into_response();
        }
        entry.1 -= 1.0;
    }
    let idem = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map_or_else(
            || rand::random::<u64>().to_string(),
            std::string::ToString::to_string,
        );

    // C8: resolve the project from the X-HBoard-Project header.
    let header_project = headers
        .get("x-hboard-project")
        .and_then(|v| v.to_str().ok());
    let engine = match state.resolve_header(header_project) {
        Ok(e) => e,
        Err((status, body)) => return (status, body).into_response(),
    };

    if tool == "wait_for_work" {
        let started = std::time::Instant::now();
        let sid = body
            .get("session_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let requested = body.get("seconds").and_then(serde_json::Value::as_u64);
        let result = if let Err(error) = engine.authenticate_call(token, sid) {
            Err(error)
        } else {
            engine.note_call(sid, "wait_for_work");
            crate::work_wait::run_wait_call(&state, &engine, sid, requested).await
        };
        return finish_call(&engine, &tool, started, result);
    }

    let started = std::time::Instant::now();
    let mut result = if tool == "landing_record" {
        let engine = std::sync::Arc::clone(&engine);
        let token = token.to_owned();
        let body = body.clone();
        tokio::task::spawn_blocking(move || {
            dispatch(&engine, "landing_record", &token, &body, &idem)
        })
        .await
        .unwrap_or_else(|_| {
            Err(EngineError::Store(hboard_core::store::StoreError::Backend(
                "Landing proof worker did not finish.".into(),
            )))
        })
    } else {
        dispatch(&engine, &tool, token, &body, &idem)
    };
    if tool == "join"
        && matches!(&result, Err(EngineError::Tool(error)) if error.code == "bad_token")
        && state.engines.iter().any(|other| {
            other.config.project != engine.config.project
                && other.authenticate(token).is_ok_and(|agent| {
                    agent
                        .memberships
                        .as_ref()
                        .is_none_or(|memberships| !memberships.contains_key(&engine.config.project))
                })
        })
    {
        result = Err(EngineError::Tool(hboard_core::engine::machine::ToolError {
            code: "wrong_project".into(),
            rule: "This token belongs to another project.".into(),
            next: "Set HBOARD_PROJECT to an assigned project.".into(),
            key: None,
        }));
    }
    // H1: the move is committed in the store; the HTTP response is not written yet.
    if matches!(tool.as_str(), "submit" | "verify") {
        if let Ok(value) = result.as_mut() {
            annotate_queue(&engine, &body, value);
            state.work_wake.notify_waiters();
        }
    }
    if matches!(tool.as_str(), "landing_record" | "report_papercut") && result.is_ok() {
        state.work_wake.notify_waiters();
    }
    hboard_core::failpoint!("http_after_commit");
    finish_call(&engine, &tool, started, result)
}

fn finish_call(
    engine: &Engine,
    tool: &str,
    started: std::time::Instant,
    result: Result<Value, EngineError>,
) -> Response {
    let (code, ok) = match &result {
        Ok(_) => ("ok".to_string(), true),
        Err(EngineError::Tool(t)) => (t.code.clone(), false),
        Err(EngineError::Store(_)) => ("store".to_string(), false),
    };
    crate::hlog!(
        Info,
        "tool_call",
        json!({ "tool": tool, "project": engine.config.project, "code": code, "ok": ok, "duration_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX) })
    );
    match result {
        Ok(v) => (StatusCode::OK, Json(json!({ "ok": true, "result": v }))).into_response(),
        Err(EngineError::Tool(e)) => {
            // H2: limit errors get their HTTP status, not a 200.
            let status = match e.code.as_str() {
                "too_large" => StatusCode::PAYLOAD_TOO_LARGE,
                "rate_limited" => StatusCode::TOO_MANY_REQUESTS,
                "tags_owner_only" => StatusCode::FORBIDDEN,
                _ => StatusCode::OK,
            };
            (status, Json(json!({ "ok": false, "error": e }))).into_response()
        }
        Err(EngineError::Store(e)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": { "code": "store", "rule": e.to_string(), "next": "Check daemon logs." } }))).into_response(),
    }
}

fn annotate_queue(engine: &Engine, body: &Value, value: &mut Value) {
    let Some(session_id) = body.get("session_id").and_then(|item| item.as_str()) else {
        return;
    };
    let Ok(peek) = hboard_core::engine::eligibility::peek_work(engine, session_id) else {
        return;
    };
    let Some(obj) = value.as_object_mut() else {
        return;
    };
    obj.insert("queue".to_string(), json!({ "claimable": peek.claimable }));
    if peek.claimable > 0 {
        obj.insert("next".to_string(), json!("Call claim_next again."));
    }
}

async fn loop_snapshot(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    loop_route(
        &state,
        &headers,
        &body,
        "snapshot",
        |engine, token, body| {
            let sid = body
                .get("session_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            crate::work_wait::snapshot(engine, token, sid)
        },
    )
}

async fn loop_commit(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    loop_route(&state, &headers, &body, "commit", |engine, token, body| {
        crate::work_wait::commit(engine, token, body)
    })
}

async fn loop_policy(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    loop_route(&state, &headers, &body, "policy", |engine, token, _body| {
        crate::work_wait::policy(engine, token)
    })
}

fn loop_route(
    state: &ApiState,
    headers: &HeaderMap,
    body: &[u8],
    name: &str,
    run: impl FnOnce(&Engine, &str, &Value) -> Result<Value, EngineError>,
) -> Response {
    if ui_authed(state, headers) {
        return wrong_credential();
    }
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if token.is_empty() {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": { "code": "no_token", "rule": "A role token is required.", "next": "Set Authorization: Bearer <HBOARD_TOKEN>." } })),
        )
            .into_response();
    }
    let body: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(body) {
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
    let header_project = headers
        .get("x-hboard-project")
        .and_then(|v| v.to_str().ok());
    let engine = match state.resolve_header(header_project) {
        Ok(engine) => engine,
        Err((status, body)) => return (status, body).into_response(),
    };
    // A multi-project enroll has one inherited shell environment. Its joined
    // session may belong to a different shim than the shell's default project.
    let engine = body
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|session_id| !session_id.is_empty() && state.engines.len() > 1)
        .and_then(|session_id| {
            if engine.authenticate_call(token, session_id).is_ok() {
                return None;
            }
            state
                .engines
                .iter()
                .find(|candidate| {
                    candidate.config.project != engine.config.project
                        && candidate.authenticate_call(token, session_id).is_ok()
                })
                .cloned()
        })
        .unwrap_or(engine);
    let result = run(&engine, token, &body);
    let ok = result.is_ok();
    crate::hlog!(
        Info,
        "loop_route",
        json!({ "route": name, "project": engine.config.project, "ok": ok })
    );
    match result {
        Ok(v) => (StatusCode::OK, Json(json!({ "ok": true, "result": v }))).into_response(),
        Err(EngineError::Tool(e)) => {
            (StatusCode::OK, Json(json!({ "ok": false, "error": e }))).into_response()
        }
        Err(EngineError::Store(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": { "code": "store", "rule": e.to_string(), "next": "Check daemon logs." } })),
        )
            .into_response(),
    }
}

fn wrong_credential() -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": { "code": "wrong_credential", "rule": "That credential is not valid on this endpoint.", "next": "Use the right credential type for the endpoint." } }))).into_response()
}

#[expect(
    clippy::too_many_lines,
    reason = "tool dispatch is one match arm per tool"
)]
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
    let agent = engine.authenticate_call(token, sid)?;
    hboard_core::engine::machine::validate_client_key(key)?;
    if matches!(tool, "submit" | "propose_document" | "file_record") {
        pm::reject_role_tags(body).map_err(|failure| {
            EngineError::Tool(hboard_core::engine::machine::ToolError {
                code: failure.code,
                rule: failure.rule,
                next: failure.next,
                key: failure.key,
            })
        })?;
    }
    // WO-37: counted in memory only, and only after authentication, so an
    // unauthenticated caller cannot grow the counters.
    if tool != "join" && tool != "claim_next" {
        engine.note_call(sid, tool);
    }
    if matches!(tool, "landing_acquire" | "landing_record")
        && (!hboard_mcp::tools::experimental_enabled()
            || !engine
                .config
                .role_tools
                .get(&agent.role)
                .is_some_and(|tools| tools.iter().any(|granted| granted == tool)))
    {
        return Err(EngineError::Tool(hboard_core::engine::machine::ToolError {
            code: "landing_not_granted".into(),
            rule: "Landing requires an experimental tool grant.".into(),
            next: "Enable experimental tools and use a role with the land capability.".into(),
            key: None,
        }));
    }
    match tool {
        "join" => {
            let result = engine.join_with_skill(
                token,
                body.get("harness").and_then(|v| v.as_str()).unwrap_or(""),
                body.get("model").and_then(|v| v.as_str()).unwrap_or(""),
                body.get("model_family").and_then(|v| v.as_str()),
                body.get("team").and_then(|v| v.as_str()).unwrap_or(""),
                body.get("role").and_then(|v| v.as_str()).unwrap_or(""),
                key,
                body.get("domains"),
                body.get("skill"),
            )?;
            // WO-37: self-reported host details and token totals are advisory; a
            // failure to store them never fails the join.
            if let Some(new_sid) = result.get("session_id").and_then(Value::as_str) {
                engine.note_call(new_sid, "join");
                let _ = engine.report_host(new_sid, &HostReport::from_body(body));
            }
            Ok(result)
        }
        "claim_next" => {
            let result =
                engine.claim_next(sid, body.get("record_id").and_then(|v| v.as_str()), key);
            if !matches!(&result, Err(EngineError::Tool(error)) if error.code == "domain_grant_denied")
            {
                engine.note_call(sid, tool);
            }
            result
        }
        "heartbeat" => {
            // Token totals may ride on a heartbeat; host details belong to the join.
            let report = HostReport {
                os: None,
                arch: None,
                harness_version: None,
                ..HostReport::from_body(body)
            };
            let _ = engine.report_host(sid, &report);
            engine.heartbeat(
                sid,
                body.get("step_id").and_then(|v| v.as_str()).unwrap_or(""),
                key,
            )
        }
        "submit" => engine.submit(
            sid,
            body.get("step_id").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("commit").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("evidence").and_then(|v| v.as_str()).unwrap_or(""),
            key,
        ),
        "propose_document" => documents::propose_from_call(engine, sid, body, key),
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
        "report_papercut" => engine.report_papercut(sid, body, key),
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
        "ask" => engine.ask(
            sid,
            body.get("step_id").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("question").and_then(|v| v.as_str()).unwrap_or(""),
            key,
        ),
        "answer_question" => engine.answer_question(
            sid,
            body.get("question_id")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            body.get("answer").and_then(|v| v.as_str()).unwrap_or(""),
            key,
        ),
        "pass_up" => engine.pass_up(
            sid,
            body.get("question_id")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            body.get("note").and_then(|v| v.as_str()).unwrap_or(""),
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
            body.get("limit").and_then(serde_json::Value::as_i64),
        ),
        "landing_acquire" => engine.landing_acquire(
            sid,
            body.get("record_id").and_then(|v| v.as_str()).unwrap_or(""),
            body.get("trunk")
                .and_then(Value::as_str)
                .unwrap_or_else(|| engine.landing_trunk()),
            key,
        ),
        "peek_work" => {
            let peek = hboard_core::engine::eligibility::peek_work(engine, sid)?;
            Ok(peek.to_tool_json())
        }
        "landing_record" => {
            let check = body.get("check");
            let proof = hboard_core::engine::machine::LandingProof {
                step_id: body.get("step_id").and_then(Value::as_str).unwrap_or(""),
                trunk_sha: body.get("trunk_sha").and_then(Value::as_str).unwrap_or(""),
                tree_sha: body.get("tree_sha").and_then(Value::as_str).unwrap_or(""),
                check_command: check
                    .and_then(|c| c.get("command"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                check_exit_code: check
                    .and_then(|c| c.get("exit_code"))
                    .and_then(Value::as_i64)
                    .unwrap_or(-1),
                result: body.get("result").and_then(Value::as_str).unwrap_or(""),
                detail: body.get("detail").and_then(Value::as_str),
            };
            engine.landing_record(sid, &proof, key)
        }
        _ => Err(EngineError::Tool(hboard_core::engine::machine::ToolError {
            code: "unknown_tool".into(),
            rule: format!("No tool named '{tool}'."),
            next: "Call join to see the tools your role is granted.".into(),
            key: None,
        })),
    }
}

fn insert_field(value: &mut Value, key: &str, field: Value) {
    if let Some(obj) = value.as_object_mut() {
        obj.insert(key.to_string(), field);
    }
}

/// Step context for a passed question. Same fields as an approval's slim step.
fn slim_step(step: &Step) -> Value {
    json!({
        "id": step.id,
        "name": step.name,
        "role": step.role,
        "flow_index": step.flow_index,
        "state": step.state,
    })
}

/// Keep the existing order of JSON object keys and put the added field last.
struct DomainsLast<'a>(&'a Value);

impl serde::Serialize for DomainsLast<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{SerializeMap as _, SerializeSeq as _};
        match self.0 {
            Value::Object(fields) => {
                let mut map = serializer.serialize_map(Some(fields.len()))?;
                for (key, value) in fields.iter().filter(|(key, _)| key.as_str() != "domains") {
                    map.serialize_entry(key, &Self(value))?;
                }
                if let Some(domains) = fields.get("domains") {
                    map.serialize_entry("domains", domains)?;
                }
                map.end()
            }
            Value::Array(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(&Self(item))?;
                }
                seq.end()
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
                self.0.serialize(serializer)
            }
        }
    }
}

/// Record context for the inbox. Omit title and workflow when unavailable.
fn slim_record(rec: &Record) -> Value {
    let mut v = json!({ "id": rec.id, "kind": rec.kind, "status": rec.status });
    if !rec.domains.is_empty() {
        insert_field(&mut v, "domains", json!(rec.domains));
    }
    if let Some(w) = &rec.workflow {
        insert_field(&mut v, "workflow", json!(w));
    }
    if let Some(title) = record_title(rec) {
        insert_field(&mut v, "title", json!(title));
    }
    v
}

/// Serde reference for the inbox body. The handler writes the bytes itself.
/// The unit test compares those bytes to this struct.
#[cfg(test)]
#[derive(serde::Serialize)]
struct NeedsYouResponse<'a> {
    approvals: Vec<NeedsYouApproval<'a>>,
    needs_check: Vec<Step>,
    holds: Vec<Value>,
    waiting_spec_rows: Vec<Record>,
    drift: Vec<Value>,
    questions: Vec<Value>,
    stuck_sessions: Vec<Value>,
}

/// Inbox approval. Field order matches `serde_json::Value` (sorted keys).
#[derive(serde::Serialize)]
struct NeedsYouApproval<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    created_at: Option<&'a str>,
    decided_at: Option<&'a str>,
    decided_by: Option<&'a str>,
    id: &'a str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    inherited_by: Vec<Value>,
    note: Option<&'a str>,
    /// Planning gates only: the diff of the captured proposal against the
    /// approved revision (see `hboard_core::engine::pm::pm_diff`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pm_diff: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    record: Option<NeedsYouRecord<'a>>,
    state: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    step: Option<NeedsYouStep<'a>>,
    step_id: &'a str,
    summary: &'a str,
    summary_hash: &'a str,
}

/// Slim record nested on an approval. Keys stay in sorted order.
#[derive(serde::Serialize)]
struct NeedsYouRecord<'a> {
    id: &'a str,
    kind: &'a str,
    status: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    workflow: Option<&'a str>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    domains: &'a [String],
}

/// Slim step nested on an approval. Keys stay in sorted order.
#[derive(serde::Serialize)]
struct NeedsYouStep<'a> {
    flow_index: i64,
    id: &'a str,
    name: &'a str,
    role: &'a str,
    state: &'a str,
}

/// GET /v1/needs-you. Approvals past `approval_reminder_hours` come first,
/// oldest first; the rest follow, newest first. Equal timestamps break ties
/// by approval id. Holds, `needs_check` steps and waiting spec rows keep the
/// store order.
async fn needs_you(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    uri: Uri,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
    }
    let engine = state.resolve_query(q.get("project").map(std::string::String::as_str));
    let domain = match domain_filter(&uri, &q, &engine) {
        Ok(domain) => domain,
        Err(response) => return *response,
    };
    let tag = match requested_tag(&uri, &q) {
        Ok(tag) => tag,
        Err(response) => return *response,
    };
    match project_inbox(&state, &engine, domain, tag.as_deref()) {
        Ok((bytes, _)) => json_bytes(bytes),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Default)]
struct InboxRead {
    failed: bool,
}

impl InboxRead {
    fn section<T: Default>(&mut self, result: Result<T, StoreError>) -> T {
        result.unwrap_or_else(|_| {
            self.failed = true;
            T::default()
        })
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one inbox read keeps the section order in a single function"
)]
fn project_inbox(
    state: &ApiState,
    engine: &Engine,
    domain: Option<&str>,
    tag: Option<&str>,
) -> Result<(Vec<u8>, bool), StoreError> {
    let project = &engine.config.project;
    let store = engine.store.as_ref();
    let mut read = InboxRead::default();
    let DomainInbox {
        mut approvals,
        mut needs_check,
        holds,
        drift,
    } = match domain {
        Some(domain) => store.domain_inbox(project, domain)?,
        None => DomainInbox {
            approvals: read.section(store.list_pending_approvals(project)),
            needs_check: read.section(store.list_steps_by_state(project, "needs_check")),
            holds: read.section(store.list_holds()),
            drift: read.section(store.list_open_drift()),
        },
    };
    let holds = hold_items(store, project, &mut read, holds);
    let waiting_spec = read
        .section(match domain {
            Some(domain) => store.list_domain_records(project, domain, None, None),
            None => store.list_records(&RecordFilter {
                kind: Some("spec_row".into()),
                ..RecordFilter::default()
            }),
        })
        .into_iter()
        .filter(|r| r.kind == "spec_row" && r.status != "approved")
        .collect::<Vec<_>>();
    // W8-1: expand steps and records with one batched query each, not one
    // get_step + get_record per pending approval. Missing associations leave
    // the approval and its decision hash intact.
    let step_ids: Vec<String> = approvals.iter().map(|a| a.step_id.clone()).collect();
    let steps = read.section(engine.store.list_steps_by_ids(&step_ids));
    let step_by_id: HashMap<&str, &Step> = steps.iter().map(|s| (s.id.as_str(), s)).collect();
    let record_ids: Vec<String> = steps
        .iter()
        .chain(&needs_check)
        .map(|s| s.record_id.clone())
        .collect();
    let records = read.section(engine.store.list_records_by_ids(&record_ids));
    let record_by_id: HashMap<&str, &Record> = records.iter().map(|r| (r.id.as_str(), r)).collect();
    for step in &mut needs_check {
        if record_by_id
            .get(step.record_id.as_str())
            .is_none_or(|record| record.kind == "memory")
        {
            step.payload_json = None;
        }
    }
    let titles: HashMap<&str, String> = records
        .iter()
        .filter_map(|rec| record_title(rec).map(|title| (rec.id.as_str(), title)))
        .collect();
    // DN-37: aged approvals first (oldest first), then the rest (newest first).
    // Each created_at is parsed once (DN-91).
    let reminder_secs = engine
        .config
        .lease
        .approval_reminder_hours
        .saturating_mul(3600);
    order_pending_approvals(&mut approvals, state.clock.now_epoch(), reminder_secs);
    let mut approval_rows: Vec<NeedsYouApproval<'_>> = approvals
        .iter()
        .map(|approval| {
            let mut view = project_approval(approval, project, &step_by_id, &record_by_id, &titles);
            if let Some(record) = &view.record {
                view.inherited_by = state.daemon_config.inherited_by(project, Some(record.kind));
            }
            view
        })
        .collect();
    for row in &mut approval_rows {
        let Some((doc_id, kind)) = row.record.as_ref().map(|rec| (rec.id, rec.kind)) else {
            continue;
        };
        row.pm_diff = planning_pm_diff(engine.store.as_ref(), row.id, doc_id, kind);
    }
    let drift = drift_items(drift);
    let questions = read.section(passed_question_items(engine, domain));
    let stuck_sessions = stuck_session_items(engine, domain).ok();
    if let Some(tag) = tag {
        return tagged_inbox(
            engine,
            domain,
            tag,
            approval_rows,
            needs_check,
            holds,
            waiting_spec,
            drift,
            questions,
            stuck_sessions,
            read.failed,
        );
    }
    let bytes = write_needs_you_body(
        &approval_rows,
        &needs_check,
        &holds,
        &waiting_spec,
        &drift,
        &questions,
        stuck_sessions.as_deref(),
    )
    .map_err(StoreError::Json)?;
    Ok((bytes, read.failed))
}

#[expect(
    clippy::too_many_arguments,
    reason = "the inbox sections stay separate so the tag filter does not rebuild them"
)]
fn tagged_inbox(
    engine: &Engine,
    domain: Option<&str>,
    tag: &str,
    mut approval_rows: Vec<NeedsYouApproval<'_>>,
    mut needs_check: Vec<Step>,
    mut holds: Vec<Value>,
    mut waiting_spec: Vec<Record>,
    drift: Vec<Value>,
    questions: Vec<Value>,
    mut stuck_sessions: Option<Vec<Value>>,
    failed: bool,
) -> Result<(Vec<u8>, bool), StoreError> {
    let allowed: HashSet<String> = engine
        .store
        .list_filtered_records(&engine.config.project, domain, Some(tag), None, None)?
        .into_iter()
        .map(|rec| rec.id)
        .collect();
    let keep = |id: &str| allowed.contains(id);
    approval_rows.retain(|row| row.record.as_ref().is_some_and(|rec| keep(rec.id)));
    needs_check.retain(|step| keep(&step.record_id));
    holds.retain(|hold| {
        hold.get("record")
            .and_then(|rec| rec.get("id"))
            .and_then(Value::as_str)
            .is_some_and(keep)
    });
    waiting_spec.retain(|rec| keep(&rec.id));
    let drift: Vec<Value> = drift
        .into_iter()
        .filter(|item| item.get("doc_id").and_then(Value::as_str).is_some_and(keep))
        .collect();
    let questions: Vec<Value> = questions
        .into_iter()
        .filter(|item| {
            item.get("record_id")
                .and_then(Value::as_str)
                .is_some_and(keep)
        })
        .collect();
    if let Some(rows) = stuck_sessions.as_mut() {
        rows.retain(|item| {
            item.get("record_id")
                .and_then(Value::as_str)
                .is_some_and(keep)
        });
    }
    let bytes = write_needs_you_body(
        &approval_rows,
        &needs_check,
        &holds,
        &waiting_spec,
        &drift,
        &questions,
        stuck_sessions.as_deref(),
    )
    .map_err(StoreError::Json)?;
    Ok((bytes, failed))
}

const INBOX_SECTIONS: [&str; 7] = [
    "approvals",
    "needs_check",
    "holds",
    "waiting_spec_rows",
    "drift",
    "questions",
    "stuck_sessions",
];

async fn needs_you_all(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    uri: Uri,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    let query = match Query::<HashMap<String, String>>::try_from_uri(&uri) {
        Ok(Query(query)) => query,
        Err(error) => return error.into_response(),
    };
    let domain = match requested_domain(&uri, &query) {
        Ok(domain) => domain,
        Err(response) => return *response,
    };
    let tag = match requested_tag(&uri, &query) {
        Ok(tag) => tag,
        Err(response) => return *response,
    };
    if domain.is_some_and(|name| {
        !state
            .engines
            .iter()
            .any(|engine| domain_defined(engine, name))
    }) {
        return unknown_domain();
    }
    let names = if state.daemon_config.projects.is_empty() {
        state
            .engines
            .iter()
            .map(|engine| engine.config.project.as_str())
            .collect::<Vec<_>>()
    } else {
        state
            .daemon_config
            .projects
            .iter()
            .map(|project| project.name.as_str())
            .collect()
    };
    let mut totals: HashMap<&str, usize> = INBOX_SECTIONS.into_iter().map(|key| (key, 0)).collect();
    let projects: Vec<_> = names
        .into_iter()
        .map(|name| {
            let engine = state
                .engines
                .iter()
                .find(|engine| engine.config.project == name);
            if domain.is_some_and(|name| engine.is_some_and(|engine| !domain_defined(engine, name)))
            {
                return json!({"project": name, "approvals": [], "needs_check": [], "holds": [],
                    "waiting_spec_rows": [], "drift": [], "questions": [], "stuck_sessions": []});
            }
            match engine
                .and_then(|engine| project_inbox(&state, engine, domain, tag.as_deref()).ok())
            {
                Some((bytes, false)) => {
                    match serde_json::from_slice::<serde_json::Map<String, Value>>(&bytes) {
                        Ok(mut inbox) => {
                            for section in INBOX_SECTIONS {
                                if let Some(items) =
                                    inbox.get_mut(section).and_then(Value::as_array_mut)
                                {
                                    *totals.entry(section).or_default() += items.len();
                                    for item in items {
                                        if let Some(fields) = item.as_object_mut() {
                                            fields.entry("project").or_insert_with(|| json!(name));
                                        }
                                    }
                                }
                            }
                            inbox.insert("project".into(), json!(name));
                            Value::Object(inbox)
                        }
                        Err(_) => json!({"project": name, "error": "store_error"}),
                    }
                }
                _ => json!({"project": name, "error": "store_error"}),
            }
        })
        .collect();
    Json(DomainsLast(
        &json!({"projects": projects, "totals": totals}),
    ))
    .into_response()
}

/// C9: holds of this project (record ids carry the project prefix).
/// G3: a record hold expands with the record identified by the project and
/// ID in target; team holds and unresolved targets omit "record" and keep
/// the original target for hold actions.
fn hold_items(
    store: &dyn Store,
    project: &str,
    read: &mut InboxRead,
    holds: Vec<hboard_core::store::Hold>,
) -> Vec<Value> {
    let prefix = format!("{project}#");
    let holds_all = holds
        .into_iter()
        .filter(|hold| hold.target.starts_with(&prefix) || hold.target.starts_with("team:"))
        .collect::<Vec<_>>();
    // W8-1: expand record targets with one batched query, not one get_record
    // per hold. Record ids carry the project prefix, so the target IS the id.
    let hold_record_ids: Vec<String> = holds_all
        .iter()
        .filter(|hold| hold.target.starts_with(&prefix))
        .map(|hold| hold.target.clone())
        .collect();
    let hold_records = read.section(store.list_records_by_ids(&hold_record_ids));
    let hold_record_by_id: HashMap<&str, &Record> = hold_records
        .iter()
        .map(|rec| (rec.id.as_str(), rec))
        .collect();
    holds_all
        .iter()
        .map(|hold| {
            let mut value = serde_json::to_value(hold).unwrap_or_else(|_| json!({}));
            if let Some(rec) = hold_record_by_id.get(hold.target.as_str()) {
                if rec.project == project {
                    insert_field(&mut value, "record", slim_record(rec));
                }
            }
            value
        })
        .collect()
}

fn drift_items(drift: Vec<hboard_core::store::ContentDrift>) -> Vec<Value> {
    drift
        .into_iter()
        .map(|item| {
            json!({
                "doc_id": item.doc_id,
                "external_digest": item.external_digest,
                "detected_at": item.detected_at,
                "choices": ["adopt", "overwrite"],
            })
        })
        .collect()
}

/// `application/json` body. Same header `Json` would set.
fn json_bytes(bytes: Vec<u8>) -> Response {
    match Response::builder()
        .header(header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(bytes))
    {
        Ok(response) => response,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn stuck_session_items(engine: &Engine, domain: Option<&str>) -> Result<Vec<Value>, StoreError> {
    let project = &engine.config.project;
    let active_after = engine
        .clock
        .plus_seconds(-engine.config.lease.inactivity_secs.max(1));
    #[cfg(feature = "failpoints")]
    if std::env::var("HBOARD_FAILPOINT").as_deref() == Ok("stuck_sessions_read") {
        return Err(StoreError::Backend(
            "injected stuck-session read failure".into(),
        ));
    }
    let rows = match domain {
        Some(domain) => engine
            .store
            .domain_stuck_sessions(project, domain, &active_after)?,
        None => engine.store.list_stuck_sessions(project, &active_after)?,
    };
    Ok(rows
        .into_iter()
        .map(|row| {
            let step = row.step_id.as_deref().map_or_else(
                || "no leased step".into(),
                |id| {
                    let bounded: String = id.chars().take(64).collect();
                    format!("step {bounded}")
                },
            );
            let evidence = format!(
                "{} continues without progress; {step}; last call at {}.",
                row.continues, row.last_call_at
            );
            json!({
                "id": row.id,
                "kind": "stuck_session",
                "project": project,
                "session_id": row.id,
                "identity": row.identity,
                "role": row.role,
                "harness": row.harness,
                "machine": row.machine,
                "step_id": row.step_id,
                "record_id": row.record_id,
                "reason": "no_progress",
                "continues": row.continues,
                "stopped_at": row.stopped_at,
                "last_call_at": row.last_call_at,
                "evidence": evidence,
            })
        })
        .collect())
}

/// Passed questions for the inbox, oldest `created_at` then id.
/// One questions query, then at most one steps batch and one records batch.
fn passed_question_items(engine: &Engine, domain: Option<&str>) -> Result<Vec<Value>, StoreError> {
    let project = engine.config.project.clone();
    let questions = match domain {
        Some(domain) => engine.store.domain_questions(&project, domain)?,
        None => engine.store.list_questions_by_state(&project, "passed")?,
    };
    let step_ids: Vec<String> = questions.iter().map(|q| q.step_id.clone()).collect();
    let steps = engine.store.list_steps_by_ids(&step_ids)?;
    let step_by_id: HashMap<&str, &Step> = steps.iter().map(|s| (s.id.as_str(), s)).collect();
    let record_ids: Vec<String> = questions.iter().map(|q| q.record_id.clone()).collect();
    let records = engine.store.list_records_by_ids(&record_ids)?;
    let record_by_id: HashMap<&str, &Record> = records.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut items = Vec::with_capacity(questions.len());
    for q in questions {
        let mut item = json!({
            "id": q.id,
            "kind": "question",
            "project": q.project,
            "record_id": q.record_id,
            "step_id": q.step_id,
            "state": "passed",
            "question": q.question,
            "asked_by_session": q.asked_by_session,
            "created_at": q.created_at,
        });
        if let Some(role) = q.asked_by_role {
            insert_field(&mut item, "asked_by_role", json!(role));
        }
        if let Some(note) = q.pass_up_note {
            insert_field(&mut item, "pass_up_note", json!(note));
        }
        if let Some(step) = step_by_id.get(q.step_id.as_str()) {
            insert_field(&mut item, "step", slim_step(step));
        }
        if let Some(rec) = record_by_id.get(q.record_id.as_str()) {
            if rec.project == project {
                insert_field(&mut item, "record", slim_record(rec));
            }
        }
        items.push(item);
    }
    Ok(items)
}

/// Epoch seconds of an approval row. `0` means missing or unparseable.
fn approval_epoch(row: &Approval) -> i64 {
    row.created_at
        .as_deref()
        .map(parse_epoch)
        .filter(|epoch| *epoch > 0)
        .unwrap_or(0)
}

/// One pending approval plus the timestamp parsed for DN-37 ordering.
struct RankedApproval {
    epoch: i64,
    approval: Approval,
}

/// DN-37 order, parsing each `created_at` once.
///
/// Rows older than `reminder_secs` come first, oldest first. The rest follow,
/// newest first. An equal timestamp breaks the tie by id, ascending. A missing
/// or unparseable `created_at` is not aged and sorts as the oldest of the
/// newer group.
fn order_pending_approvals(rows: &mut Vec<Approval>, now: i64, reminder_secs: i64) {
    let mut ranked = Vec::with_capacity(rows.len());
    for approval in std::mem::take(rows) {
        let epoch = approval_epoch(&approval);
        ranked.push(RankedApproval { epoch, approval });
    }
    let aged = |epoch: i64| epoch > 0 && epoch.saturating_add(reminder_secs) < now;
    ranked.sort_by(|left, right| match (aged(left.epoch), aged(right.epoch)) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        (true, true) => left
            .epoch
            .cmp(&right.epoch)
            .then_with(|| left.approval.id.cmp(&right.approval.id)),
        (false, false) => right
            .epoch
            .cmp(&left.epoch)
            .then_with(|| left.approval.id.cmp(&right.approval.id)),
    });
    rows.extend(ranked.into_iter().map(|row| row.approval));
}

/// Title stored in `fields_json`, when that object has a string `title`.
fn record_title(rec: &Record) -> Option<String> {
    if rec.kind == "memory" {
        return None;
    }
    serde_json::from_str::<Value>(&rec.fields_json)
        .ok()
        .and_then(|fields| {
            fields
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
}

/// The `pm_diff` of a planning gate: the proposal captured when the gate
/// opened, against the approved revision. A new item diffs against empty
/// content. `None` for every other kind, and when no proposal is bound.
pub fn planning_pm_diff(
    store: &dyn hboard_core::store::Store,
    approval_id: &str,
    doc_id: &str,
    kind: &str,
) -> Option<String> {
    if !hboard_core::engine::pm::is_pm_content_kind(kind) {
        return None;
    }
    let proposed = store.staged_proposal(approval_id).ok()??;
    let before = match store.document_pointer(doc_id).ok()? {
        Some(pointer) => Some(
            store
                .read_approved_revision(doc_id, &pointer.revision_id)
                .ok()?,
        ),
        None => None,
    };
    Some(hboard_core::engine::pm::pm_diff(before.as_ref(), &proposed))
}

/// Project one approval the way `/v1/needs-you` has always written it.
fn project_approval<'a>(
    approval: &'a Approval,
    project: &str,
    step_by_id: &HashMap<&str, &'a Step>,
    record_by_id: &HashMap<&str, &'a Record>,
    titles: &'a HashMap<&str, String>,
) -> NeedsYouApproval<'a> {
    let step = step_by_id.get(approval.step_id.as_str()).copied();
    let record = step.and_then(|step| {
        record_by_id
            .get(step.record_id.as_str())
            .copied()
            .filter(|rec| rec.project == project)
    });
    NeedsYouApproval {
        created_at: approval.created_at.as_deref(),
        decided_at: approval.decided_at.as_deref(),
        decided_by: approval.decided_by.as_deref(),
        id: approval.id.as_str(),
        inherited_by: Vec::new(),
        note: approval.note.as_deref(),
        pm_diff: None,
        record: record.map(|rec| NeedsYouRecord {
            id: rec.id.as_str(),
            kind: rec.kind.as_str(),
            status: rec.status.as_str(),
            title: titles.get(rec.id.as_str()).map(String::as_str),
            workflow: rec.workflow.as_deref(),
            domains: &rec.domains,
        }),
        state: approval.state.as_str(),
        step: step.map(|step| NeedsYouStep {
            flow_index: step.flow_index,
            id: step.id.as_str(),
            name: step.name.as_str(),
            role: step.role.as_str(),
            state: step.state.as_str(),
        }),
        step_id: approval.step_id.as_str(),
        summary: approval.summary.as_str(),
        summary_hash: approval.summary_hash.as_str(),
    }
}

fn push_json_str(out: &mut Vec<u8>, raw: &str) {
    out.push(b'"');
    for byte in raw.bytes() {
        match byte {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0c => out.extend_from_slice(b"\\f"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            control if control < 0x20 => {
                out.extend_from_slice(b"\\u00");
                out.push(json_hex(control >> 4));
                out.push(json_hex(control & 0x0f));
            }
            other => out.push(other),
        }
    }
    out.push(b'"');
}

fn json_hex(nibble: u8) -> u8 {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    HEX.get(usize::from(nibble)).copied().unwrap_or(b'0')
}

fn push_sep(out: &mut Vec<u8>, first: &mut bool) {
    if *first {
        *first = false;
    } else {
        out.push(b',');
    }
}

fn push_key(out: &mut Vec<u8>, first: &mut bool, key: &[u8]) {
    push_sep(out, first);
    out.extend_from_slice(key);
}

fn write_record(out: &mut Vec<u8>, rec: &NeedsYouRecord<'_>) -> serde_json::Result<()> {
    out.push(b'{');
    let mut first = true;
    push_key(out, &mut first, br#""id":"#);
    push_json_str(out, rec.id);
    push_key(out, &mut first, br#""kind":"#);
    push_json_str(out, rec.kind);
    push_key(out, &mut first, br#""status":"#);
    push_json_str(out, rec.status);
    if let Some(title) = rec.title {
        push_key(out, &mut first, br#""title":"#);
        push_json_str(out, title);
    }
    if let Some(workflow) = rec.workflow {
        push_key(out, &mut first, br#""workflow":"#);
        push_json_str(out, workflow);
    }
    if !rec.domains.is_empty() {
        push_key(out, &mut first, br#""domains":"#);
        serde_json::to_writer(&mut *out, rec.domains)?;
    }
    out.push(b'}');
    Ok(())
}

fn write_step(out: &mut Vec<u8>, step: &NeedsYouStep<'_>) {
    out.push(b'{');
    out.extend_from_slice(br#""flow_index":"#);
    out.extend_from_slice(step.flow_index.to_string().as_bytes());
    out.extend_from_slice(br#","id":"#);
    push_json_str(out, step.id);
    out.extend_from_slice(br#","name":"#);
    push_json_str(out, step.name);
    out.extend_from_slice(br#","role":"#);
    push_json_str(out, step.role);
    out.extend_from_slice(br#","state":"#);
    push_json_str(out, step.state);
    out.push(b'}');
}

fn write_opt_str(out: &mut Vec<u8>, value: Option<&str>) {
    match value {
        Some(text) => push_json_str(out, text),
        None => out.extend_from_slice(b"null"),
    }
}

fn write_approval(out: &mut Vec<u8>, row: &NeedsYouApproval<'_>) -> Result<(), serde_json::Error> {
    out.push(b'{');
    let mut first = true;
    if let Some(created_at) = row.created_at {
        push_key(out, &mut first, br#""created_at":"#);
        push_json_str(out, created_at);
    }
    push_key(out, &mut first, br#""decided_at":"#);
    write_opt_str(out, row.decided_at);
    push_key(out, &mut first, br#""decided_by":"#);
    write_opt_str(out, row.decided_by);
    push_key(out, &mut first, br#""id":"#);
    push_json_str(out, row.id);
    if !row.inherited_by.is_empty() {
        push_key(out, &mut first, br#""inherited_by":"#);
        serde_json::to_writer(&mut *out, &row.inherited_by)?;
    }
    push_key(out, &mut first, br#""note":"#);
    write_opt_str(out, row.note);
    if let Some(diff) = &row.pm_diff {
        push_key(out, &mut first, br#""pm_diff":"#);
        push_json_str(out, diff);
    }
    if let Some(record) = &row.record {
        push_key(out, &mut first, br#""record":"#);
        write_record(out, record)?;
    }
    push_key(out, &mut first, br#""state":"#);
    push_json_str(out, row.state);
    if let Some(step) = &row.step {
        push_key(out, &mut first, br#""step":"#);
        write_step(out, step);
    }
    push_key(out, &mut first, br#""step_id":"#);
    push_json_str(out, row.step_id);
    push_key(out, &mut first, br#""summary":"#);
    push_json_str(out, row.summary);
    push_key(out, &mut first, br#""summary_hash":"#);
    push_json_str(out, row.summary_hash);
    out.push(b'}');
    Ok(())
}

/// Inbox JSON. Approval rows are written directly. The other sections use
/// serde so their field order stays the struct order. The keys are
/// `approvals`, `needs_check`, `holds`, `waiting_spec_rows`, `drift`, `questions`, then `stuck_sessions`.
/// WO-31: `stuck_sessions` is JSON null when the stuck-session read failed,
/// so a store error never looks like an empty list.
fn write_needs_you_body(
    approvals: &[NeedsYouApproval<'_>],
    needs_check: &[Step],
    holds: &[Value],
    waiting_spec_rows: &[Record],
    drift: &[Value],
    questions: &[Value],
    stuck_sessions: Option<&[Value]>,
) -> Result<Vec<u8>, serde_json::Error> {
    let mut out = Vec::with_capacity(approvals.len().saturating_mul(384).saturating_add(256));
    out.extend_from_slice(br#"{"approvals":["#);
    for (index, row) in approvals.iter().enumerate() {
        if index > 0 {
            out.push(b',');
        }
        write_approval(&mut out, row)?;
    }
    out.extend_from_slice(br#"],"needs_check":"#);
    serde_json::to_writer(&mut out, needs_check)?;
    out.extend_from_slice(br#","holds":"#);
    serde_json::to_writer(&mut out, &holds.iter().map(DomainsLast).collect::<Vec<_>>())?;
    out.extend_from_slice(br#","waiting_spec_rows":"#);
    serde_json::to_writer(&mut out, waiting_spec_rows)?;
    out.extend_from_slice(br#","drift":"#);
    serde_json::to_writer(&mut out, drift)?;
    out.extend_from_slice(br#","questions":"#);
    serde_json::to_writer(
        &mut out,
        &questions.iter().map(DomainsLast).collect::<Vec<_>>(),
    )?;
    out.extend_from_slice(br#","stuck_sessions":"#);
    serde_json::to_writer(&mut out, &stuck_sessions)?;
    out.push(b'}');
    Ok(out)
}

/// POST /v1/holds/{target}/release — the person releases a hold. UI cookie only.
async fn hold_release(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    Path(target): Path<String>,
) -> Response {
    hold_action(
        HoldReq {
            state,
            headers,
            peer: peer.ip(),
            q,
            target,
            action: "release",
        },
        hboard_core::engine::Engine::release,
    )
}

/// POST /v1/holds/{target}/reopen — reopen a held record. UI cookie only.
async fn hold_reopen(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    Path(target): Path<String>,
    body: UiBody,
) -> Response {
    let peer = peer.ip();
    let reason = body
        .json
        .get("reason")
        .and_then(|r| r.as_str())
        .map_or_default(std::string::ToString::to_string);
    hold_action(
        HoldReq {
            state,
            headers,
            peer,
            q,
            target,
            action: "reopen",
        },
        |e, t, key| e.reopen(t, &reason, key),
    )
}

/// POST /v1/holds/{target}/withdraw — withdraw a held record. UI cookie only.
async fn hold_withdraw(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    Path(target): Path<String>,
    body: UiBody,
) -> Response {
    let peer = peer.ip();
    let reason = body
        .json
        .get("reason")
        .and_then(|r| r.as_str())
        .map_or_default(std::string::ToString::to_string);
    hold_action(
        HoldReq {
            state,
            headers,
            peer,
            q,
            target,
            action: "withdraw",
        },
        |e, t, key| e.withdraw(t, &reason, key),
    )
}

/// The shared body of the three hold POST routes (bundled to stay under the
/// argument limit).
struct HoldReq {
    state: Arc<ApiState>,
    headers: HeaderMap,
    peer: IpAddr,
    q: HashMap<String, String>,
    target: String,
    action: &'static str,
}

fn hold_action<F>(req: HoldReq, f: F) -> Response
where
    F: FnOnce(&Engine, &str, &str) -> Result<Value, EngineError>,
{
    let HoldReq {
        state,
        headers,
        peer,
        q,
        target,
        action,
    } = req;
    if let Some(r) = gate(&state, &headers, peer) {
        return r;
    }
    // H8: every UI POST must originate at the daemon.s own address.
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let engine = state.resolve_query(q.get("project").map(std::string::String::as_str));
    let key = format!("ui-hold:{action}:{target}");
    match f(&engine, &target, &key) {
        Ok(result) => {
            if matches!(action, "release" | "reopen") {
                state.work_wake.notify_waiters();
            }
            Json(json!({ "ok": true, "action": action, "target": target, "result": result }))
                .into_response()
        }
        Err(EngineError::Tool(t)) => {
            (StatusCode::CONFLICT, Json(tool_error_body(&t))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok":false,"error":{"code":"store","rule":format!("{:?}", e)}})),
        )
            .into_response(),
    }
}

struct Pagination<'a> {
    limit: Option<i64>,
    after: Option<&'a str>,
}

impl<'a> Pagination<'a> {
    fn parse(query: &'a HashMap<String, String>) -> Result<Self, Box<Response>> {
        let limit = query
            .get("limit")
            .map(|s| {
                s.trim()
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| {
                        Box::new(pagination_error(
                            "bad_limit",
                            "limit must be a positive integer.",
                            "Omit limit or send limit >= 1.",
                        ))
                    })
            })
            .transpose()?;
        Ok(Self {
            limit,
            after: query.get("after").map(String::as_str),
        })
    }

    fn is_requested(&self) -> bool {
        self.limit.is_some() || self.after.is_some()
    }

    fn fetch_limit(&self) -> Option<i64> {
        self.limit.map(|limit| limit.saturating_add(1))
    }

    fn response<T: serde::Serialize>(
        &self,
        key: &str,
        mut rows: Vec<T>,
        cursor: impl FnOnce(&T) -> String,
    ) -> Response {
        let next_after = self.trim(&mut rows, cursor);
        let mut body = json!({ key: rows });
        if self.is_requested() {
            insert_field(&mut body, "next_after", json!(next_after));
        }
        Json(body).into_response()
    }

    fn trim<T>(&self, rows: &mut Vec<T>, cursor: impl FnOnce(&T) -> String) -> Option<String> {
        if let Some(limit) = self.limit.and_then(|n| usize::try_from(n).ok()) {
            if rows.len() > limit {
                rows.truncate(limit);
                rows.last().map(cursor)
            } else {
                None
            }
        } else {
            None
        }
    }
}

fn tool_error_body(tool: &hboard_core::engine::machine::ToolError) -> Value {
    let mut error = serde_json::Map::new();
    error.insert("code".into(), json!(tool.code));
    error.insert("rule".into(), json!(tool.rule));
    error.insert("next".into(), json!(tool.next));
    if let Some(key) = &tool.key {
        error.insert("key".into(), json!(key));
    }
    json!({ "ok": false, "error": error })
}

fn pagination_error(code: &str, rule: &str, next: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "ok": false, "error": { "code": code, "rule": rule, "next": next } })),
    )
        .into_response()
}

fn bad_cursor(endpoint: &str) -> Response {
    pagination_error(
        "bad_cursor",
        "after must be a cursor issued by this endpoint.",
        &format!("Re-read /v1/{endpoint} without after, or use next_after from the previous page."),
    )
}

pub(super) fn page_store_error() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({ "ok": false, "error": { "code": "store", "rule": "Could not read the page." } })),
    )
        .into_response()
}

struct FilteredCursor {
    endpoint: &'static str,
    scope: String,
}

impl FilteredCursor {
    fn new(endpoint: &'static str, project: &str, domain: Option<&str>, tag: Option<&str>) -> Self {
        Self {
            endpoint,
            scope: hex::encode(json!([project, domain, tag]).to_string()),
        }
    }

    fn encode(&self, id: &str) -> String {
        format!("{}:v2:{}:{id}", self.endpoint, self.scope)
    }

    fn id<'a>(&self, cursor: &'a str) -> Result<&'a str, Box<Response>> {
        let (scope, id) = cursor
            .strip_prefix(self.endpoint)
            .and_then(|suffix| suffix.strip_prefix(":v2:"))
            .and_then(|suffix| suffix.split_once(':'))
            .filter(|(_, id)| !id.is_empty())
            .ok_or_else(|| Box::new(bad_cursor(self.endpoint)))?;
        if scope != self.scope {
            return Err(Box::new(pagination_error(
                "invalid_cursor",
                "The cursor belongs to a different project or filter.",
                "Use a cursor issued with these filters.",
            )));
        }
        Ok(id)
    }
}

fn requested_domain<'a>(
    uri: &Uri,
    query: &'a HashMap<String, String>,
) -> Result<Option<&'a str>, Box<Response>> {
    let Some(domain) = query.get("domain") else {
        return Ok(None);
    };
    let pairs = Query::<Vec<(String, String)>>::try_from_uri(uri)
        .map_err(|error| Box::new(error.into_response()))?;
    if pairs
        .iter()
        .filter(|(key, _)| key == "domain")
        .nth(1)
        .is_some()
        || domain.contains(',')
    {
        return Err(Box::new(pagination_error(
            "invalid_domain_filter",
            "Supply exactly one domain name.",
            "Use one domain parameter.",
        )));
    }
    Ok(Some(domain))
}

fn requested_tag(
    uri: &Uri,
    query: &HashMap<String, String>,
) -> Result<Option<String>, Box<Response>> {
    let Some(tag) = query.get("tag") else {
        return Ok(None);
    };
    let pairs = Query::<Vec<(String, String)>>::try_from_uri(uri)
        .map_err(|error| Box::new(error.into_response()))?;
    if pairs
        .iter()
        .filter(|(key, _)| key == "tag")
        .nth(1)
        .is_some()
        || tag.contains(',')
    {
        return Err(Box::new(pagination_error(
            "invalid_tag_filter",
            "Supply exactly one tag.",
            "Use one tag parameter.",
        )));
    }
    Ok(Some(pm::normalize_tag_text(tag)))
}

fn domain_defined(engine: &Engine, domain: &str) -> bool {
    engine.config.board.domains.domains.contains_key(domain)
}

fn unknown_domain() -> Response {
    (StatusCode::NOT_FOUND, Json(json!({
        "ok": false,
        "error": {"code": "unknown_domain", "rule": "Unknown domain. Edit .hboard/domains.yaml to define it."}
    }))).into_response()
}

fn domain_filter<'a>(
    uri: &Uri,
    query: &'a HashMap<String, String>,
    engine: &Engine,
) -> Result<Option<&'a str>, Box<Response>> {
    let domain = requested_domain(uri, query)?;
    if domain.is_some_and(|name| !domain_defined(engine, name)) {
        return Err(Box::new(unknown_domain()));
    }
    Ok(domain)
}

#[path = "domain_usage.rs"]
mod domain_usage;

async fn domain_usage(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    uri: Uri,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    let engine = state.resolve_query(query.get("project").map(String::as_str));
    let domain = match domain_filter(&uri, &query, &engine) {
        Ok(domain) => domain.unwrap_or(&engine.config.board.domains.default_domain),
        Err(response) => return *response,
    };
    match domain_usage::read(&engine, domain) {
        Ok(usage) => Json(usage).into_response(),
        Err(_) => page_store_error(),
    }
}

#[path = "validator_metrics.rs"]
mod validator_metrics;

async fn domain_validator_metrics(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    uri: Uri,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    let engine = state.resolve_query(query.get("project").map(String::as_str));
    let domain = match domain_filter(&uri, &query, &engine) {
        Ok(domain) => domain.unwrap_or(&engine.config.board.domains.default_domain),
        Err(response) => return *response,
    };
    match validator_metrics::read(&engine, domain) {
        Ok(metrics) => Json(metrics).into_response(),
        Err(_) => page_store_error(),
    }
}

async fn domain_catalog(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    let engine = state.resolve_query(query.get("project").map(String::as_str));
    let now = engine.clock.now_epoch();
    let active_after = format_epoch(now.saturating_sub(engine.config.lease.inactivity_secs.max(1)));
    let Ok(mut counts) =
        engine
            .store
            .domain_counts(&engine.config.project, &active_after, &format_epoch(now))
    else {
        return page_store_error();
    };
    let catalog = &engine.config.board.domains;
    let domains: Vec<_> = catalog.ordered().map(|(name, domain)| {
        let counts = counts.remove(name).unwrap_or_default();
        let skills: HashMap<_, _> = [
            ("manager", &domain.skills.manager),
            ("executor", &domain.skills.executor),
            ("validator", &domain.skills.validator),
        ].into_iter().filter_map(|(role, skill)| skill.as_ref().map(|skill| (role, skill))).collect();
        json!({
            "name": name, "title": domain.title, "summary": domain.summary,
            "icon": domain.icon, "workflows": domain.workflows,
            "ready": domain.ready, "done": domain.done, "skills": skills,
            "grants": {
                "tools": domain.grants.as_ref().map_or(&[][..], |grants| grants.tools.as_slice()),
                "reads": domain.grants.as_ref().map_or(&[][..], |grants| grants.reads.as_slice()),
                "writes": domain.grants.as_ref().map_or(&[][..], |grants| grants.writes.as_slice()),
            },
            "mcp": domain.mcp, "credentials": domain.credentials,
            "items_open": counts.items_open, "items_total": counts.items_total,
            "waiting_approvals": counts.waiting_approvals, "sessions_live": counts.sessions_live,
            "papercuts_open": counts.papercuts_open,
        })
    }).collect();
    Json(json!({"default_domain": catalog.default_domain, "domains": domains})).into_response()
}

async fn board(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    uri: Uri,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
    }
    let pagination = match Pagination::parse(&q) {
        Ok(pagination) => pagination,
        Err(r) => return *r,
    };
    let engine = state.resolve_query(q.get("project").map(String::as_str));
    let domain = match domain_filter(&uri, &q, &engine) {
        Ok(domain) => domain,
        Err(response) => return *response,
    };
    let tag = match requested_tag(&uri, &q) {
        Ok(tag) => tag,
        Err(response) => return *response,
    };
    let project = &engine.config.project;
    if domain.is_none() && tag.is_none() && !pagination.is_requested() {
        let Ok(mut records) = engine.store.list_records_page(project, None, None) else {
            return page_store_error();
        };
        return board_records(&engine, &mut records, false, None);
    }

    let cursor_scope = FilteredCursor::new("board", project, domain, tag.as_deref());
    let anchor = if let Some(cursor) = pagination.after {
        let id = match cursor_scope.id(cursor) {
            Ok(id) => id,
            Err(r) => return *r,
        };
        let mut record = match engine.store.get_record(id) {
            Ok(record) if &record.project == project => record,
            Ok(_) | Err(StoreError::NotFound(_)) => return bad_cursor("board"),
            Err(_) => return page_store_error(),
        };
        if record.kind == "memory" {
            match Engine::project_memory(engine.store.as_ref(), &mut record) {
                Ok(Some(_)) => {}
                Ok(None) => return bad_cursor("board"),
                Err(_) => return page_store_error(),
            }
        }
        if domain.is_some_and(|name| !record.domains.iter().any(|member| member == name))
            || tag
                .as_deref()
                .is_some_and(|name| !record_has_tag(&record, name))
        {
            return bad_cursor("board");
        }
        Some(record)
    } else {
        None
    };
    let after = anchor
        .as_ref()
        .map(|r| (r.created_at.as_str(), r.id.as_str()));
    let records = engine.store.list_filtered_records(
        project,
        domain,
        tag.as_deref(),
        after,
        pagination.fetch_limit(),
    );
    match records {
        Ok(mut records) => {
            let next_after = pagination.trim(&mut records, |r| cursor_scope.encode(&r.id));
            board_records(&engine, &mut records, pagination.is_requested(), next_after)
        }
        Err(_) => page_store_error(),
    }
}

fn board_records(
    engine: &Engine,
    records: &mut [Record],
    paged: bool,
    next_after: Option<String>,
) -> Response {
    #[derive(serde::Serialize)]
    struct BoardRecords {
        #[serde(flatten)]
        pagination: std::collections::BTreeMap<&'static str, Option<String>>,
        records: Vec<Value>,
    }
    let Ok(catalog) = visible_project_catalog(engine) else {
        return page_store_error();
    };
    let Ok(accepted) = accepted_task_ids(engine) else {
        return page_store_error();
    };
    let mut visible = Vec::with_capacity(records.len());
    for record in records {
        if record.kind == "memory" {
            match Engine::project_memory(engine.store.as_ref(), record) {
                Ok(Some(_)) => {}
                Ok(None) => continue,
                Err(_) => return page_store_error(),
            }
        }
        match shown_record(record, &catalog, &accepted) {
            Ok(value) => visible.push(value),
            Err(_) => return page_store_error(),
        }
    }
    Json(BoardRecords {
        pagination: if paged {
            std::collections::BTreeMap::from([("next_after", next_after)])
        } else {
            std::collections::BTreeMap::new()
        },
        records: visible,
    })
    .into_response()
}

/// C12: shared body extractor for the UI endpoints. Accepts JSON (the CLI and
/// tests) and `application/x-www-form-urlencoded` (browser forms, which the
/// served HTML uses). `is_form` tells the handler to answer a form post with
/// a 303 redirect back to the board instead of a JSON body.
#[derive(Debug)]
pub struct UiBody {
    /// Decoded body as a JSON object.
    pub json: Value,
    /// Whether the request was an HTML form post.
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
            .map_err(axum::response::IntoResponse::into_response)?;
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
            serde_json::from_slice(&bytes).map_err(|_err| {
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

/// Decode an `application/x-www-form-urlencoded` body into a string map.
fn parse_urlencoded(body: &[u8]) -> HashMap<String, String> {
    fn decode(s: &str) -> String {
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            let Some(byte) = bytes.get(i).copied() else {
                break;
            };
            match byte {
                b'+' => {
                    out.push(b' ');
                    i += 1;
                }
                b'%' if i + 2 < bytes.len() => {
                    let hex = bytes
                        .get(i + 1..i + 3)
                        .and_then(|slice| std::str::from_utf8(slice).ok())
                        .unwrap_or("");
                    if let Ok(b) = u8::from_str_radix(hex, 16) {
                        out.push(b);
                        i += 3;
                    } else {
                        out.push(b'%');
                        i += 1;
                    }
                }
                other => {
                    out.push(other);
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
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    body: UiBody,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
    }
    // H8: every UI POST must originate at the daemon's own address.
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let fields: HashMap<String, String> = match &body.json {
        Value::Object(m) => m
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    v.as_str()
                        .map_or_else(|| v.to_string(), std::string::ToString::to_string),
                )
            })
            .collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_) => {
            HashMap::new()
        }
    };
    let get = |k: &str| fields.get(k).cloned().unwrap_or_default();
    let mut kind = get("kind");
    if kind.is_empty() {
        kind = "task".to_string();
    }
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
    let engine = state.resolve_query(q.get("project").map(std::string::String::as_str));
    // H1: a client-supplied Idempotency-Key makes a retried file a replay;
    // browser forms send none and get a fresh key per post.
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map_or_else(
            || format!("ui-file:{}", rand::random::<u64>()),
            std::string::ToString::to_string,
        );
    let normalized = pm::normalize_kind(&kind);
    let file = pm::OwnerFile {
        kind: normalized,
        workflow: get("workflow"),
        title,
        criterion,
        fields: body.json.get("fields").cloned(),
        links: body.json.get("links").cloned(),
        domains: body.json.get("domains").cloned(),
        key,
    };
    let filed = file_owner_record(&engine, &file, &cited, &get("source"));
    match filed {
        Ok(result) => {
            state.work_wake.notify_waiters();
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "result": result })),
            )
                .into_response()
        }
        Err(EngineError::Tool(t)) => {
            (StatusCode::CONFLICT, Json(tool_error_body(&t))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok":false,"error":{"code":"store","rule":format!("{:?}", e)}})),
        )
            .into_response(),
    }
}

fn file_owner_record(
    engine: &Engine,
    file: &pm::OwnerFile,
    cited: &[String],
    source: &str,
) -> Result<Value, EngineError> {
    if pm::is_pm_content_kind(&file.kind) {
        engine.file_owner_proposal(file)
    } else if file.kind == "spec_row" {
        engine.file_spec_row(file, cited, source)
    } else if file.kind == "task" && (file.fields.is_some() || file.links.is_some()) {
        engine.file_task_with_canon(file, cited, source)
    } else {
        let observed = serde_json::json!([file.fields, file.links]);
        engine.file_record_observing(
            &file.kind,
            &file.workflow,
            &file.title,
            &file.criterion,
            cited,
            source,
            &[],
            &file.key,
            file.domains.as_ref(),
            Some(&observed),
        )
    }
}

#[derive(serde::Serialize)]
struct RecordDetail {
    drifted: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    inherited_by: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    questions: Vec<Value>,
    record: Value,
    steps: Value,
    verdicts: Value,
}

async fn record_detail(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    Path(id): Path<String>,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
    }
    let engine = state.resolve_query(q.get("project").map(std::string::String::as_str));
    let show_record = |record: &Record| {
        let catalog = visible_project_catalog(&engine)?;
        let accepted = accepted_task_ids(&engine)?;
        shown_record(record, &catalog, &accepted)
    };
    match engine.store.get_record(&id) {
        Ok(mut rec) if rec.kind == "memory" && rec.project == engine.config.project => {
            match Engine::project_memory(engine.store.as_ref(), &mut rec) {
                Ok(Some(_)) => Json(RecordDetail {
                    drifted: false,
                    inherited_by: Vec::new(),
                    questions: Vec::new(),
                    record: match show_record(&rec) {
                        Ok(value) => value,
                        Err(_) => return page_store_error(),
                    },
                    steps: json!([]),
                    verdicts: json!([]),
                })
                .into_response(),
                Ok(None) => {
                    (StatusCode::NOT_FOUND, Json(json!({"error":"not found"}))).into_response()
                }
                Err(_) => page_store_error(),
            }
        }
        Ok(rec) if rec.kind != "memory" && rec.project == engine.config.project => {
            let verdicts = engine
                .store
                .list_verdicts_for_record(&id)
                .unwrap_or_default();
            // G4: the record's steps in run/flow order; [] when none exist.
            // The record, verdicts and missing-record responses are unchanged.
            let steps = engine.store.list_steps_for_record(&id).unwrap_or_default();
            let _ = engine
                .store
                .reconcile_document(&id, state.clock.now_epoch());
            let drifted = engine.store.document_drifted(&id).unwrap_or(false);
            let inherited_by = state
                .daemon_config
                .inherited_by(&rec.project, Some(&rec.kind));
            let Ok(questions) = engine
                .store
                .list_questions_for_record(&engine.config.project, &id)
            else {
                return question_store_error();
            };
            Json(RecordDetail {
                drifted,
                inherited_by,
                questions: questions
                    .into_iter()
                    .map(|question| json!(question))
                    .collect(),
                record: match show_record(&rec) {
                    Ok(value) => value,
                    Err(_) => return page_store_error(),
                },
                steps: json!(steps),
                verdicts: json!(verdicts),
            })
            .into_response()
        }
        Ok(_) | Err(_) => {
            (StatusCode::NOT_FOUND, Json(json!({"error":"not found"}))).into_response()
        }
    }
}

/// POST /v1/documents/{id}/drift — adopt or overwrite an open drift item.
async fn choose_drift(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    Path(id): Path<String>,
    body: UiBody,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let choice = body
        .json
        .get("choice")
        .and_then(Value::as_str)
        .unwrap_or("");
    if choice != "adopt" && choice != "overwrite" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": { "code": "bad_choice", "rule": "choice must be adopt or overwrite.", "next": "Send adopt or overwrite." } })),
        )
            .into_response();
    }
    let engine = state.resolve_query(q.get("project").map(std::string::String::as_str));
    match engine
        .store
        .choose_drift(&id, choice, state.clock.now_epoch())
    {
        Ok(()) => Json(json!({ "ok": true, "doc_id": id, "choice": choice })).into_response(),
        Err(StoreError::NotFound(_)) => (
            StatusCode::NOT_FOUND,
            Json(json!({"ok": false, "error": {"code": "not_found", "rule": "No open drift item for this document.", "next": "Refresh the needs-you list."}})),
        )
            .into_response(),
        Err(StoreError::Conflict(code)) => (
            StatusCode::CONFLICT,
            Json(json!({"ok": false, "error": {"code": code, "rule": "The drift choice was refused.", "next": "Refresh the needs-you list."}})),
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok": false, "error": {"code": "store", "rule": error.to_string()}})),
        )
            .into_response(),
    }
}

/// PATCH /v1/records/{id}/links-tags — owner replacement of tags and links.
async fn patch_links_tags(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    Path(id): Path<String>,
    body: UiBody,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let Some(key) = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": { "code": "bad_fields", "rule": "Idempotency-Key is required.", "next": "Send a stable Idempotency-Key." } })),
        )
            .into_response();
    };
    let tags = body.json.get("tags");
    let links = body.json.get("links");
    if tags.is_none() && links.is_none() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": { "code": "bad_fields", "rule": "Send tags or links.", "next": "Include tags, links, or both." } })),
        )
            .into_response();
    }
    let engine = state.resolve_query(q.get("project").map(std::string::String::as_str));
    match engine.replace_links_and_tags(&id, tags, links, key) {
        Ok(result) => Json(json!({ "ok": true, "result": result })).into_response(),
        Err(EngineError::Tool(tool)) => {
            (StatusCode::CONFLICT, Json(tool_error_body(&tool))).into_response()
        }
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok":false,"error":{"code":"store","rule":format!("{error:?}")}})),
        )
            .into_response(),
    }
}

/// POST /v1/records/{id}/proposals — an owner change or restore. It enters
/// after the draft step. A missing record is 404. A refused proposal is 409.
async fn propose_record(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    Path(id): Path<String>,
    body: UiBody,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
    }
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let engine = state.resolve_query(q.get("project").map(String::as_str));
    if engine.store.get_record(&id).is_err() {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))).into_response();
    }
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map_or_else(
            || format!("ui-propose:{}", rand::random::<u64>()),
            ToString::to_string,
        );
    let text = |key: &str| {
        body.json
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let change = pm::RecordChange {
        record_id: id,
        workflow: text("workflow"),
        title: text("title"),
        criterion: text("criterion"),
        fields: body
            .json
            .get("fields")
            .filter(|value| value.is_object())
            .cloned(),
        links: body.json.get("links").cloned(),
        restore_revision: body
            .json
            .get("restore")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        key,
    };
    match engine.propose_record_change(&change) {
        Ok(result) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "result": result })),
        )
            .into_response(),
        Err(EngineError::Tool(t)) => {
            (StatusCode::CONFLICT, Json(tool_error_body(&t))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok":false,"error":{"code":"store","rule":format!("{e:?}")}})),
        )
            .into_response(),
    }
}

fn field_text(fields: &Value, key: &str) -> String {
    fields
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn parsed_fields(rec: &Record) -> Value {
    serde_json::from_str(&rec.fields_json).unwrap_or(Value::Null)
}

fn owner_list_records(engine: &Engine, domain: Option<&str>) -> Result<Vec<Record>, StoreError> {
    let project = &engine.config.project;
    match domain {
        Some(domain) => engine
            .store
            .list_domain_records(project, domain, None, None),
        None => Ok(project_records(engine.store.as_ref(), project)),
    }
}

fn project_records(store: &dyn Store, project: &str) -> Vec<Record> {
    store
        .list_records(&RecordFilter::default())
        .unwrap_or_default()
        .into_iter()
        .filter(|rec| rec.project == project)
        .collect()
}

fn visible_project_catalog(engine: &Engine) -> Result<Vec<Record>, StoreError> {
    let store = engine.store.as_ref();
    let mut records = Vec::new();
    for mut record in store.list_records_page(&engine.config.project, None, None)? {
        if record.kind != "memory" || Engine::project_memory(store, &mut record)?.is_some() {
            records.push(record);
        }
    }
    Ok(records)
}

fn typed_target(rec: &Record, link_type: &str) -> Option<String> {
    pm::parse_links(&rec.links_json)
        .into_iter()
        .find_map(|link| match link {
            LinkItem::Typed {
                link_type: found,
                target,
            } if found == link_type => Some(target),
            LinkItem::Typed { .. } | LinkItem::Bare(_) => None,
        })
}

fn has_typed(rec: &Record, link_type: &str, target: &str) -> bool {
    pm::parse_links(&rec.links_json)
        .iter()
        .any(|link| match link {
            LinkItem::Typed {
                link_type: found,
                target: id,
            } => found == link_type && id == target,
            LinkItem::Bare(_) => false,
        })
}

fn target_settled(store: &dyn Store, rec: &Record) -> bool {
    pm::target_settled(store, rec)
}

fn record_has_tag(rec: &Record, tag: &str) -> bool {
    pm::stored_tags(&rec.fields_json)
        .iter()
        .any(|item| item == tag)
}

fn link_label(rec: &Record) -> String {
    let fields = parsed_fields(rec);
    for key in ["title", "name", "statement", "goal", "pitch", "version"] {
        if let Some(text) = fields.get(key).and_then(Value::as_str) {
            if !text.is_empty() {
                return text.to_string();
            }
        }
    }
    String::new()
}

fn accepted_task_ids(engine: &Engine) -> Result<std::collections::HashSet<String>, StoreError> {
    Ok(engine
        .store
        .list_steps_by_state(&engine.config.project, "accepted")?
        .into_iter()
        .map(|step| step.record_id)
        .collect())
}

fn shown_record(
    rec: &Record,
    catalog: &[Record],
    accepted: &std::collections::HashSet<String>,
) -> Result<Value, StoreError> {
    let mut value = serde_json::to_value(crate::RecordOutput(rec)).map_err(StoreError::Json)?;
    let Some(map) = value.as_object_mut() else {
        return Ok(value);
    };
    let by_id: HashMap<&str, &Record> = catalog
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect();
    let blocked_by: Vec<String> = pm::parse_links(&rec.links_json)
        .into_iter()
        .filter_map(|link| match link {
            LinkItem::Typed { link_type, target }
                if link_type == "depends_on"
                    && by_id.get(target.as_str()).is_none_or(|record| {
                        !matches!(record.status.as_str(), "done" | "approved")
                            || (record.kind == "task" && !accepted.contains(&record.id))
                    }) =>
            {
                Some(target)
            }
            LinkItem::Typed { .. } | LinkItem::Bare(_) => None,
        })
        .collect();
    let mut blocks = std::collections::BTreeSet::new();
    let mut related = std::collections::BTreeSet::new();
    let mut links = Vec::new();
    for link in pm::parse_links(&rec.links_json) {
        let pm::LinkItem::Typed { link_type, target } = link else {
            continue;
        };
        if link_type == "related_to" {
            related.insert(target.clone());
        }
        let (title, status) = by_id
            .get(target.as_str())
            .map_or((String::new(), String::new()), |other| {
                (link_label(other), other.status.clone())
            });
        links.push(json!({
            "type": link_type,
            "target": target,
            "direction": "out",
            "title": title,
            "status": status,
        }));
    }
    for other in catalog {
        if other.id == rec.id {
            continue;
        }
        for link in pm::parse_links(&other.links_json) {
            let pm::LinkItem::Typed { link_type, target } = link else {
                continue;
            };
            if target != rec.id {
                continue;
            }
            if link_type == "depends_on" && blocks.insert(other.id.as_str()) {
                links.push(json!({
                    "type": "blocks",
                    "target": other.id,
                    "direction": "in",
                    "title": link_label(other),
                    "status": other.status,
                }));
            } else if link_type == "related_to" {
                related.insert(other.id.clone());
                links.push(json!({
                    "type": "related_to",
                    "target": other.id,
                    "direction": "in",
                    "title": link_label(other),
                    "status": other.status,
                }));
            }
        }
    }
    map.insert("blocked_by".into(), json!(blocked_by));
    map.insert("blocks_count".into(), json!(blocks.len()));
    map.insert(
        "related_count".into(),
        json!(i64::try_from(related.len()).unwrap_or(i64::MAX)),
    );
    map.insert("links".into(), json!(links));
    Ok(value)
}

async fn list_tags(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    uri: Uri,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    let engine = state.resolve_query(query.get("project").map(String::as_str));
    let domain = match domain_filter(&uri, &query, &engine) {
        Ok(domain) => domain,
        Err(response) => return *response,
    };
    match engine.store.list_tag_counts(&engine.config.project, domain) {
        Ok(rows) => {
            let tags: Vec<Value> = rows
                .into_iter()
                .map(|(name, count)| json!({ "name": name, "count": count }))
                .collect();
            Json(json!({ "tags": tags })).into_response()
        }
        Err(_) => page_store_error(),
    }
}

fn epic_blockers(store: &dyn Store, epic: &Record, by_id: &HashMap<String, &Record>) -> Vec<Value> {
    let mut out = Vec::new();
    for link in pm::parse_links(&epic.links_json) {
        let LinkItem::Typed { link_type, target } = link else {
            continue;
        };
        if link_type != "depends_on" {
            continue;
        }
        let blocked = match by_id.get(&target) {
            Some(rec) => !target_settled(store, rec),
            None => true,
        };
        if blocked {
            let kind = by_id.get(&target).map_or("", |rec| rec.kind.as_str());
            out.push(json!({ "id": target, "kind": kind }));
        }
    }
    out
}

fn epic_progress(store: &dyn Store, epic_id: &str, records: &[Record]) -> (i64, i64) {
    let mut done = 0_i64;
    let mut total = 0_i64;
    for rec in records {
        if rec.kind == "task" && has_typed(rec, "part_of", epic_id) {
            total += 1;
            if pm::task_accepted(store, rec).unwrap_or(false) {
                done += 1;
            }
        }
    }
    (done, total)
}

fn epic_phase_id(epic: &Record, phases: &HashMap<String, &Record>) -> Option<String> {
    if let Some(target) = typed_target(epic, "part_of") {
        if phases.contains_key(&target) {
            return Some(target);
        }
    }
    let named = field_text(&parsed_fields(epic), "phase");
    phases.contains_key(&named).then_some(named)
}

fn epic_json(
    store: &dyn Store,
    epic: &Record,
    records: &[Record],
    by_id: &HashMap<String, &Record>,
) -> Value {
    let fields = parsed_fields(epic);
    let (done, total) = epic_progress(store, &epic.id, records);
    let finished = pm::epic_is_done(store, &epic.id).unwrap_or(false);
    json!({
        "id": epic.id,
        "goal": field_text(&fields, "goal"),
        "status": epic.status,
        "done": finished,
        "progress": { "done": done, "total": total },
        "blockers": epic_blockers(store, epic, by_id),
        "domains": epic.domains,
    })
}

fn phase_json(
    store: &dyn Store,
    phase: &Record,
    records: &[Record],
    by_id: &HashMap<String, &Record>,
    phases: &HashMap<String, &Record>,
) -> Value {
    let fields = parsed_fields(phase);
    let mut epics: Vec<Value> = records
        .iter()
        .filter(|rec| epic_phase_id(rec, phases).as_deref() == Some(phase.id.as_str()))
        .map(|rec| epic_json(store, rec, records, by_id))
        .collect();
    epics.sort_by(|left, right| {
        left.get("id")
            .and_then(Value::as_str)
            .cmp(&right.get("id").and_then(Value::as_str))
    });
    json!({
        "id": phase.id,
        "goal": field_text(&fields, "goal"),
        "horizon": field_text(&fields, "horizon"),
        "order": fields.get("order").cloned().unwrap_or_else(|| json!(0)),
        "epics": epics,
        "domains": phase.domains,
    })
}

fn cursor_id<'a>(cursor: &'a str, prefix: &str, project: &str) -> Result<&'a str, Box<Response>> {
    let endpoint = prefix.trim_end_matches(':');
    let Some(rest) = cursor.strip_prefix(prefix) else {
        return Err(Box::new(bad_cursor(endpoint)));
    };
    let Some((owner, id)) = rest.split_once(':') else {
        return Err(Box::new(bad_cursor(endpoint)));
    };
    let Ok(owner) = hex::decode(owner) else {
        return Err(Box::new(bad_cursor(endpoint)));
    };
    if id.is_empty() {
        return Err(Box::new(bad_cursor(endpoint)));
    }
    if owner.as_slice() != project.as_bytes() {
        return Err(Box::new(pagination_error(
            "wrong_project_cursor",
            "The cursor belongs to a different project.",
            "Use a cursor issued for this project.",
        )));
    }
    Ok(id)
}

fn page_records<'a>(
    mut rows: Vec<Record>,
    pagination: &Pagination<'a>,
    endpoint: &str,
    decode: impl FnOnce(&'a str) -> Result<&'a str, Box<Response>>,
    encode: impl FnOnce(&str) -> String,
) -> Result<(Vec<Record>, Option<String>), Box<Response>> {
    rows.sort_by(|left, right| (&left.created_at, &left.id).cmp(&(&right.created_at, &right.id)));
    if let Some(cursor) = pagination.after {
        let id = decode(cursor)?;
        let Some(pos) = rows.iter().position(|rec| rec.id == id) else {
            return Err(Box::new(bad_cursor(endpoint)));
        };
        rows = rows.split_off(pos.saturating_add(1));
    }
    let next_after = pagination.trim(&mut rows, |rec| encode(&rec.id));
    Ok((rows, next_after))
}

fn grouped_roadmap(
    store: &dyn Store,
    phases: &[Record],
    records: &[Record],
    catalog: &[Record],
    include_orphans: bool,
) -> Value {
    let by_id: HashMap<String, &Record> = catalog.iter().map(|rec| (rec.id.clone(), rec)).collect();
    let all_phases: HashMap<String, &Record> = records
        .iter()
        .filter(|rec| rec.kind == pm::PHASE_KIND)
        .map(|rec| (rec.id.clone(), rec))
        .collect();
    let mut now = Vec::new();
    let mut next = Vec::new();
    let mut later = Vec::new();
    let mut ordered = phases.to_vec();
    ordered.sort_by(|left, right| {
        let left_order = parsed_fields(left)
            .get("order")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let right_order = parsed_fields(right)
            .get("order")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        (left_order, &left.id).cmp(&(right_order, &right.id))
    });
    for phase in &ordered {
        let view = phase_json(store, phase, records, &by_id, &all_phases);
        match field_text(&parsed_fields(phase), "horizon").as_str() {
            "now" => now.push(view),
            "next" => next.push(view),
            _ => later.push(view),
        }
    }
    if include_orphans {
        let mut orphans: Vec<Value> = records
            .iter()
            .filter(|rec| rec.kind == "epic" && epic_phase_id(rec, &all_phases).is_none())
            .map(|rec| epic_json(store, rec, records, &by_id))
            .collect();
        if !orphans.is_empty() {
            orphans.sort_by(|left, right| {
                left.get("id")
                    .and_then(Value::as_str)
                    .cmp(&right.get("id").and_then(Value::as_str))
            });
            later.push(json!({
                "id": Value::Null,
                "goal": "",
                "horizon": "later",
                "order": 0,
                "epics": orphans,
            }));
        }
    }
    json!({ "now": now, "next": next, "later": later })
}

async fn roadmap(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    uri: Uri,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
    }
    let pagination = match Pagination::parse(&q) {
        Ok(pagination) => pagination,
        Err(r) => return *r,
    };
    let engine = state.resolve_query(q.get("project").map(String::as_str));
    let domain = match domain_filter(&uri, &q, &engine) {
        Ok(domain) => domain,
        Err(response) => return *response,
    };
    let tag = match requested_tag(&uri, &q) {
        Ok(tag) => tag,
        Err(response) => return *response,
    };
    let project = engine.config.project.clone();
    let Ok(mut records) = owner_list_records(&engine, domain) else {
        return page_store_error();
    };
    if let Some(tag) = tag.as_deref() {
        records.retain(|rec| record_has_tag(rec, tag));
    }
    let phases: Vec<Record> = records
        .iter()
        .filter(|rec| rec.kind == pm::PHASE_KIND)
        .cloned()
        .collect();
    let cursor_scope = FilteredCursor::new("roadmap", &project, domain, tag.as_deref());
    let (page, next_after) = match page_records(
        phases,
        &pagination,
        "roadmap",
        |cursor| cursor_scope.id(cursor),
        |id| cursor_scope.encode(id),
    ) {
        Ok(page) => page,
        Err(r) => return *r,
    };
    let catalog = if domain.is_some() || tag.is_some() {
        let Ok(all) = engine
            .store
            .list_filtered_records(&project, None, None, None, None)
        else {
            return page_store_error();
        };
        Some(all)
    } else {
        None
    };
    let mut body = grouped_roadmap(
        engine.store.as_ref(),
        &page,
        &records,
        catalog.as_deref().unwrap_or(&records),
        !pagination.is_requested(),
    );
    if pagination.is_requested() {
        insert_field(&mut body, "next_after", json!(next_after));
    }
    Json(DomainsLast(&body)).into_response()
}

fn checklist_progress(store: &dyn Store, fields: &Value) -> (i64, i64) {
    if let Some(items) = fields.get("checklist").and_then(Value::as_array) {
        let total = i64::try_from(items.len()).unwrap_or(i64::MAX);
        let done = items
            .iter()
            .filter(|item| item.get("done").and_then(Value::as_bool) == Some(true))
            .count();
        return (i64::try_from(done).unwrap_or(total), total);
    }
    let Some(reference) = fields
        .get("checklist_ref")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
    else {
        return (0, 0);
    };
    match store.get_record(reference) {
        Ok(rec) if rec.status == "done" || rec.status == "approved" => (1, 1),
        Ok(_) | Err(_) => (0, 1),
    }
}

fn release_state(rec: &Record, fields: &Value) -> String {
    if rec.status == "frozen" || rec.status == "released" {
        rec.status.clone()
    } else {
        field_text(fields, "state")
    }
}

fn release_json(store: &dyn Store, rec: &Record, records: &[Record]) -> Value {
    let fields = parsed_fields(rec);
    let tasks: Vec<Value> = records
        .iter()
        .filter(|item| item.kind == "task" && has_typed(item, "ships_in", &rec.id))
        .map(|item| json!({ "id": item.id, "status": item.status }))
        .collect();
    let epics: Vec<Value> = records
        .iter()
        .filter(|item| item.kind == "epic" && has_typed(item, "targets", &rec.id))
        .map(|item| json!({ "id": item.id, "status": item.status }))
        .collect();
    let (done, total) = checklist_progress(store, &fields);
    json!({
        "id": rec.id,
        "version": field_text(&fields, "version"),
        "state": release_state(rec, &fields),
        "target_date": field_text(&fields, "target_date"),
        "notes_ref": field_text(&fields, "notes_ref"),
        "checklist": { "done": done, "total": total },
        "content": { "tasks": tasks, "epics": epics },
    })
}

async fn releases(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    uri: Uri,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
    }
    let pagination = match Pagination::parse(&q) {
        Ok(pagination) => pagination,
        Err(r) => return *r,
    };
    let engine = state.resolve_query(q.get("project").map(String::as_str));
    let domain = match domain_filter(&uri, &q, &engine) {
        Ok(domain) => domain,
        Err(response) => return *response,
    };
    let project = engine.config.project.clone();
    let Ok(records) = owner_list_records(&engine, domain) else {
        return page_store_error();
    };
    let rows: Vec<Record> = records
        .iter()
        .filter(|rec| rec.kind == "release")
        .cloned()
        .collect();
    let (page, next_after) = match page_records(
        rows,
        &pagination,
        "releases",
        |cursor| cursor_id(cursor, "releases:", &project),
        |id| format!("releases:{}:{id}", hex::encode(project.as_bytes())),
    ) {
        Ok(page) => page,
        Err(r) => return *r,
    };
    let body_rows: Vec<Value> = page
        .iter()
        .map(|rec| release_json(engine.store.as_ref(), rec, &records))
        .collect();
    let mut body = json!({ "releases": body_rows });
    if pagination.is_requested() {
        insert_field(&mut body, "next_after", json!(next_after));
    }
    Json(body).into_response()
}

async fn release_detail(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    Path(id): Path<String>,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
    }
    let engine = state.resolve_query(q.get("project").map(String::as_str));
    let project = &engine.config.project;
    match engine.store.get_record(&id) {
        Ok(rec) if rec.kind == "release" && &rec.project == project => {
            let records = project_records(engine.store.as_ref(), project);
            Json(json!({ "release": release_json(engine.store.as_ref(), &rec, &records) }))
                .into_response()
        }
        Ok(_) | Err(_) => {
            (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))).into_response()
        }
    }
}

/// POST /v1/approvals/{id}/decide — the ONLY way a step gets approved. UI cookie required.
async fn decide_approval(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    Path(id): Path<String>,
    body: UiBody,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
    }
    let engine = state.resolve_query(q.get("project").map(std::string::String::as_str));
    let body = body.json;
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
    let Ok(appr) = engine.store.get_approval(&id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"ok":false,"error":{"code":"no_approval"}})),
        )
            .into_response();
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
    let key = format!("ui-decide:{id}:{seq}");
    match engine.decide_approval(&id, decision, note, &key) {
        Ok(result) => {
            state.work_wake.notify_waiters();
            Json(json!({ "ok": true, "approval_id": id, "state": result.get("state").cloned().unwrap_or(Value::Null), "step_state": result.get("step_state").cloned().unwrap_or(Value::Null) })).into_response()
        }
        Err(hboard_core::engine::machine::EngineError::Tool(t)) => {
            (StatusCode::CONFLICT, Json(tool_error_body(&t))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok":false,"error":{"code":"store","rule":format!("{:?}", e)}})),
        )
            .into_response(),
    }
}

async fn events(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
    }
    let since: i64 = q.get("since").and_then(|s| s.parse().ok()).unwrap_or(0);
    let pagination = match Pagination::parse(&q) {
        Ok(pagination) => pagination,
        Err(r) => return *r,
    };
    let lower = match pagination.after {
        Some(after) => {
            let Some(seq) = after
                .strip_prefix("events-")
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|seq| *seq >= 0)
            else {
                return bad_cursor("events");
            };
            since.max(seq)
        }
        None => since,
    };
    let engine = state.resolve_query(q.get("project").map(String::as_str));
    let mut events =
        match engine
            .store
            .list_events_page(&engine.config.project, lower, pagination.fetch_limit())
        {
            Ok(events) => events,
            Err(_) if !pagination.is_requested() => Vec::new(),
            Err(_) => return page_store_error(),
        };
    let fingerprinted: HashSet<_> = events
        .iter()
        .filter(|event| crate::export::memory_event_fingerprint(&event.kind).is_some())
        .filter_map(|event| event.record_id.clone())
        .collect();
    if !fingerprinted.is_empty() {
        let fingerprinted: Vec<_> = fingerprinted.into_iter().collect();
        let mut public = HashSet::new();
        // The unpaginated endpoint can return more events than SQLite allows
        // bind parameters in one statement.
        for batch in fingerprinted.chunks(500) {
            let Ok(records) = engine.store.list_records_by_ids(batch) else {
                return page_store_error();
            };
            public.extend(
                records
                    .into_iter()
                    .filter(|record| record.kind != "memory")
                    .map(|record| record.id),
            );
        }
        for event in &mut events {
            if !event
                .record_id
                .as_deref()
                .is_some_and(|id| public.contains(id))
            {
                crate::export::redact_memory_event(event);
            }
        }
    }
    pagination.response("events", events, |e| format!("events-{}", e.seq))
}

/// S3+S4: shared gate for the /v1/owner/* routes — the S4 gate (peer,
/// role token, cookie) plus, for POSTs, the H8 origin check.
fn owner_gate(
    state: &ApiState,
    headers: &HeaderMap,
    peer: IpAddr,
    is_post: bool,
) -> Option<Response> {
    if let Some(r) = gate(state, headers, peer) {
        return Some(r);
    }
    if is_post && !origin_ok(state, headers) {
        return Some(foreign_origin());
    }
    None
}

/// GET /v1/owner/questions. Passed questions only, oldest first.
async fn owner_list_questions(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    uri: Uri,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, peer.ip(), false) {
        return r;
    }
    let engine = state.resolve_query(q.get("project").map(String::as_str));
    let domain = match domain_filter(&uri, &q, &engine) {
        Ok(domain) => domain,
        Err(response) => return *response,
    };
    match passed_question_items(&engine, domain) {
        Ok(questions) => {
            Json(DomainsLast(&json!({"ok": true, "questions": questions}))).into_response()
        }
        Err(_) => question_store_error(),
    }
}

/// POST /v1/owner/questions/answer. UI secret or device cookie only.
/// The gate runs before a bad JSON body is rejected.
async fn owner_answer_question(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
    body: Result<Json<Value>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, peer.ip(), true) {
        return r;
    }
    let Ok(Json(body)) = body else {
        return question_tool_error(
            "bad_answer",
            "The answer is empty.",
            "Write the answer and retry.",
        );
    };
    let question_id = body
        .get("question_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let answer = body.get("answer").and_then(Value::as_str).unwrap_or("");
    let engine = state.resolve_query(q.get("project").map(String::as_str));
    match engine.answer_question_as_person(question_id, answer) {
        Ok(result) => {
            let mut out = json!({"ok": true});
            if let (Some(obj), Some(src)) = (out.as_object_mut(), result.as_object()) {
                for (key, value) in src {
                    obj.insert(key.clone(), value.clone());
                }
            }
            Json(out).into_response()
        }
        Err(EngineError::Tool(t)) => question_tool_error(&t.code, &t.rule, &t.next),
        Err(EngineError::Store(_)) => question_store_error(),
    }
}

fn question_tool_error(code: &str, rule: &str, next: &str) -> Response {
    let status = match code {
        "too_large" => StatusCode::PAYLOAD_TOO_LARGE,
        "no_question" => StatusCode::NOT_FOUND,
        "wrong_state" => StatusCode::CONFLICT,
        _ => StatusCode::BAD_REQUEST,
    };
    (
        status,
        Json(json!({"ok": false, "error": {"code": code, "rule": rule, "next": next}})),
    )
        .into_response()
}

fn question_store_error() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"ok": false, "error": {"code": "store", "rule": "The store failed.", "next": "Check daemon logs."}})),
    )
        .into_response()
}

fn token_err(e: &crate::tokens::TokenError) -> Response {
    let status = match e.code() {
        "exists" => StatusCode::CONFLICT,
        "unknown_role" | "project_required" | "unknown_domain" | "invalid_domains" => {
            StatusCode::BAD_REQUEST
        }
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
/// else the only hosted project, else 400 `project_required`.
fn owner_token_engine(
    state: &ApiState,
    project: Option<&str>,
) -> Result<Arc<Engine>, Box<Response>> {
    if let Some(name) = project {
        return state
            .engines
            .iter()
            .find(|e| e.config.project == name)
            .cloned()
            .ok_or_else(|| {
                Box::new(token_err(&crate::tokens::TokenError::UnknownProject(
                    name.to_string(),
                )))
            });
    }
    if state.engines.len() == 1 {
        if let Some(engine) = state.engines.first() {
            return Ok(Arc::clone(engine));
        }
    }
    Err(Box::new(token_err(
        &crate::tokens::TokenError::ProjectRequired,
    )))
}

fn owner_now(state: &ApiState) -> String {
    format_epoch(state.clock.now_epoch())
}

fn token_domains_request(body: &Value) -> Result<Option<Vec<String>>, crate::tokens::TokenError> {
    body.get("domains")
        .map(|value| {
            serde_json::from_value(value.clone())
                .map_err(|_error| crate::tokens::TokenError::InvalidDomains)
        })
        .transpose()
        .map(Option::flatten)
}

/// S3: POST /v1/owner/tokens {role, machine, project?} -> {token, role,
/// machine, project}. The token appears in this response only.
async fn owner_create_token(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, peer.ip(), true) {
        return r;
    }
    let role = body.get("role").and_then(Value::as_str).unwrap_or("");
    let machine = body.get("machine").and_then(Value::as_str).unwrap_or("");
    let requested = match token_domains_request(&body) {
        Ok(requested) => requested,
        Err(e) => return token_err(&e),
    };
    if let Some(value) = body.get("memberships") {
        return owner_create_identity(&state, machine, value, requested.as_deref());
    }
    if role.is_empty() || machine.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": { "code": "bad_request", "rule": "role and machine are required.", "next": "Pass both." } })),
        )
            .into_response();
    }
    let engine = match owner_token_engine(&state, body.get("project").and_then(Value::as_str)) {
        Ok(e) => e,
        Err(r) => return *r,
    };
    if role != "runner" && !engine.config.board.roles.roles.contains_key(role) {
        return token_err(&crate::tokens::TokenError::UnknownRole(role.to_string()));
    }
    let domains =
        match crate::tokens::resolve_domains(&engine.config.board.domains, requested.as_deref()) {
            Ok(domains) => domains,
            Err(e) => return token_err(&e),
        };
    match crate::tokens::create_token(
        &*engine.store,
        role,
        machine,
        &engine.config.project,
        &owner_now(&state),
        &domains,
    ) {
        Ok((token, a)) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "result": { "token": token, "role": a.role, "machine": a.machine, "project": a.project } })),
        )
            .into_response(),
        Err(e) => token_err(&e),
    }
}

fn owner_create_identity(
    state: &ApiState,
    name: &str,
    value: &Value,
    requested: Option<&[String]>,
) -> Response {
    use crate::tokens::{create_scoped_identity, resolve_domains, Memberships, TokenError};
    let Ok(memberships) = serde_json::from_value::<Memberships>(value.clone()) else {
        return token_err(&TokenError::ProjectRequired);
    };
    if name.trim().is_empty() || memberships.is_empty() {
        return token_err(&TokenError::ProjectRequired);
    }
    let mut scopes = std::collections::BTreeMap::new();
    for (project, role) in &memberships {
        let engine = match owner_token_engine(state, Some(project)) {
            Ok(engine) => engine,
            Err(response) => return *response,
        };
        if role == "runner" || !engine.config.board.roles.roles.contains_key(role) {
            return token_err(&TokenError::UnknownRole(role.clone()));
        }
        match resolve_domains(&engine.config.board.domains, requested) {
            Ok(scope) => {
                scopes.insert(project.clone(), scope);
            }
            Err(e) => return token_err(&e),
        }
    }
    let _guard = match owner_identity_lock(state) {
        Ok(guard) => guard,
        Err(e) => return token_err(&e),
    };
    match create_scoped_identity(&identity_stores(&state.engines), name, &memberships, &owner_now(state), &scopes) {
        Ok(token) => Json(json!({ "ok": true, "result": { "token": token, "machine": name, "memberships": memberships } })).into_response(),
        Err(e) => token_err(&e),
    }
}

fn identity_stores(engines: &[Arc<Engine>]) -> Vec<(&str, &dyn hboard_core::store::Store)> {
    engines
        .iter()
        .map(|e| (e.config.project.as_str(), &*e.store))
        .collect()
}

fn owner_identity_lock(
    state: &ApiState,
) -> Result<Option<std::fs::File>, crate::tokens::TokenError> {
    state
        .engines
        .first()
        .and_then(|e| state.db_paths.get(&e.config.project))
        .map(|path| crate::tokens::lock_identities(path))
        .transpose()
}

/// S3: GET /v1/owner/tokens?project= — role, machine, project, created, last
/// seen, revoked. Never a token, never a hash.
async fn owner_list_tokens(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, peer.ip(), false) {
        return r;
    }
    let engines: Vec<Arc<Engine>> = match q.get("project").map(std::string::String::as_str) {
        Some(name) => match state.engines.iter().find(|e| e.config.project == name) {
            Some(e) => vec![Arc::clone(e)],
            None => return token_err(&crate::tokens::TokenError::UnknownProject(name.to_string())),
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
            Err(e) => return token_err(&e),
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
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, peer.ip(), true) {
        return r;
    }
    let role = body.get("role").and_then(Value::as_str).unwrap_or("");
    let machine = body.get("machine").and_then(Value::as_str).unwrap_or("");
    if machine.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": { "code": "bad_request", "rule": "machine is required.", "next": "Pass a machine or identity name." } })),
        )
            .into_response();
    }
    let project = body.get("project").and_then(Value::as_str);
    if let Some(name) = project {
        if !state.engines.iter().any(|e| e.config.project == name) {
            return token_err(&crate::tokens::TokenError::UnknownProject(name.to_string()));
        }
    }
    let _guard = match owner_identity_lock(&state) {
        Ok(guard) => guard,
        Err(e) => return token_err(&e),
    };
    let revoked = crate::tokens::revoke_across(
        &identity_stores(&state.engines),
        role,
        machine,
        &owner_now(&state),
        project,
    );
    state.work_wake.notify_waiters();
    if let Err(e) = revoked {
        return token_err(&e);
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
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, peer.ip(), true) {
        return r;
    }
    let role = body.get("role").and_then(Value::as_str).unwrap_or("");
    let machine = body.get("machine").and_then(Value::as_str).unwrap_or("");
    if role.is_empty() || machine.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": { "code": "bad_request", "rule": "role and machine are required.", "next": "Pass both." } })),
        )
            .into_response();
    }
    let engine = match owner_token_engine(&state, body.get("project").and_then(Value::as_str)) {
        Ok(e) => e,
        Err(r) => return *r,
    };
    if role != "runner" && !engine.config.board.roles.roles.contains_key(role) {
        return token_err(&crate::tokens::TokenError::UnknownRole(role.to_string()));
    }
    let catalog = &engine.config.board.domains;
    let domains = match token_domains_request(&body).and_then(|requested| {
        if requested.is_some() || body.get("domains").is_some() {
            crate::tokens::resolve_domains(catalog, requested.as_deref()).map(Some)
        } else {
            Ok(None)
        }
    }) {
        Ok(domains) => domains,
        Err(e) => return token_err(&e),
    };
    match crate::tokens::rotate_token(
        &*engine.store,
        role,
        machine,
        &engine.config.project,
        &owner_now(&state),
        domains.as_deref(),
        &catalog.default_domain,
    ) {
        Ok(token) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "result": { "token": token, "role": role, "machine": machine, "project": engine.config.project } })),
        )
            .into_response(),
        Err(e) => token_err(&e),
    }
}

/// B5: GET /v1/status — owner-only. A role token (Authorization header) is
/// refused; the UI cookie is required. One summary object for the whole
/// daemon: version, uptime, last sweeper run, and per project the record
/// counts, open approvals, holds with reasons, active leases, db size and
/// schema version.
async fn status(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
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
            let approvals = i64::try_from(
                e.store
                    .list_pending_approvals(&p)
                    .unwrap_or_default()
                    .len(),
            )
            .unwrap_or(i64::MAX);
            // Same project filter as needs_you (C9): record ids carry the
            // project prefix, team holds start with "team:".
            let prefix = format!("{p}#");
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
                    let started = s.last_activity_at.as_deref().map_or(0, parse_epoch);
                    json!({
                        "step_id": s.id,
                        "holder": s.lease_owner,
                        "expires_at": s.lease_expires_at,
                        "age_secs": if started > 0 { now - started } else { 0 },
                    })
                })
                .collect();
            let db_bytes = state.db_paths.get(&p).map_or(0, |path| {
                crate::doctor::database_bytes(std::path::Path::new(path))
            });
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
        "commit": concat!(env!("HB_GIT_SHA"), env!("HB_GIT_DIRTY")),
        "pid": std::process::id(),
        "listen": state.own_addr,
        "app": {
            "source": state.app.source,
            "hash": state.app.hash,
            "embedded_source": crate::app::EMBEDDED_SOURCE,
        },
        "started_at": format_epoch(state.started_at),
        "uptime_secs": now - state.started_at,
        "last_sweep_at": if last_sweep > 0 { Value::String(format_epoch(last_sweep)) } else { Value::Null },
        "now": format_epoch(now),
        "timing_overrides": status_timing_overrides(&state),
        "projects": projects,
    }))
    .into_response()
}

fn status_timing_overrides(
    state: &ApiState,
) -> Option<Vec<hboard_sqlite::settings::TimingDifference>> {
    state.settings_paths.data_dir().map_or_else(
        || Some(Vec::new()),
        |dir| {
            hboard_sqlite::settings::timing_differences(
                std::path::Path::new(dir),
                &state.daemon_config,
            )
            .ok()
        },
    )
}

/// GET /login: the login form.
async fn login_form(ConnectInfo(peer): ConnectInfo<SocketAddr>) -> Response {
    if !peer_allowed(peer.ip()) {
        return source_not_allowed();
    }
    with_csp(Html(
        "<!doctype html><html><head><meta charset='utf-8'><title>HBoard login</title><link rel='icon' type='image/svg+xml' href='/app/assets/favicon.svg'><link rel='icon' type='image/png' sizes='32x32' href='/app/assets/favicon-32.png'><link rel='apple-touch-icon' sizes='180x180' href='/app/assets/apple-touch-icon.png'></head><body><h1>HBoard</h1><form method='post' action='/login'><input type='password' name='secret' placeholder='UI secret'><button>Log in</button></form></body></html>",
    ).into_response())
}

/// POST /login: check the secret in constant time, set the cookie.
async fn login_submit(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: UiBody,
) -> Response {
    // S4: peer check first, then the failed-login limiter, then the secret.
    if !peer_allowed(peer.ip()) {
        return source_not_allowed();
    }
    if headers.get(header::AUTHORIZATION).is_some() {
        return wrong_credential();
    }
    let secret = body
        .json
        .get("secret")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !constant_time_eq(secret, &state.ui_secret) {
        // S4: the limiter gates failed attempts only; a correct secret always
        // works and resets the counter (DN-22).
        if let Some(retry_after) = state
            .login_attempts
            .failed(peer.ip(), state.clock.now_epoch())
        {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, retry_after.to_string())],
                Json(json!({"ok":false,"error":{"code":"rate_limited","rule":format!("Too many failed logins from this address; retry after {} s.", retry_after),"next":"Wait, then try again."}})),
            )
                .into_response();
        }
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"ok":false,"error":{"code":"bad_secret"}})),
        )
            .into_response();
    }
    state.login_attempts.succeeded(peer.ip());
    // H8: every UI POST must originate at the daemon's own address.
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    // S5: the file secret is accepted from loopback only; any other peer must
    // pair a device with `hboard pair` (DN-25).
    if !peer.ip().is_loopback() {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"ok":false,"error":{"code":"pair_required","rule":"The UI secret is accepted from the same machine only.","next":"Run `hboard pair` on the daemon host and open the printed link on this device."}})),
        )
            .into_response();
    }
    // S5: a successful login mints a device session; the cookie carries the
    // device token, never the file secret.
    let (dev, token) = match create_device_session(&state, "this browser") {
        Ok(x) => x,
        Err(r) => return *r,
    };
    // The cookie is a device token (DN-25). Remember that this one was minted
    // by the file secret on loopback so the address endpoint can accept it.
    mark_local_owner(&state, &dev.id);
    let cookie = device_cookie(&state, &token);
    if body.is_form {
        signed_in_redirect(cookie)
    } else {
        (
            StatusCode::OK,
            [(header::SET_COOKIE, cookie)],
            Json(json!({"ok":true})),
        )
            .into_response()
    }
}

fn signed_in_redirect(cookie: String) -> Response {
    (
        StatusCode::SEE_OTHER,
        [
            (header::LOCATION, "/app/".to_string()),
            (header::SET_COOKIE, cookie),
        ],
    )
        .into_response()
}

/// POST /logout: clear the cookie.
async fn logout(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    if let Some(r) = gate(&state, &headers, peer.ip()) {
        return r;
    }
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let secure = if state.secure_cookie() {
        "; Secure"
    } else {
        ""
    };
    (
        StatusCode::OK,
        [(
            header::SET_COOKIE,
            format!("hboard_ui=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0{secure}"),
        )],
        Json(json!({"ok":true})),
    )
        .into_response()
}

fn pair_holding_cookie(state: &ApiState, code: &str) -> String {
    let secure = if state.secure_cookie() {
        "; Secure"
    } else {
        ""
    };
    format!("hboard_pair={code}; HttpOnly; SameSite=Strict; Path=/pair; Max-Age=300{secure}")
}

/// Append a deletion of `hboard_pair`. A session cookie on the same response stays.
fn finish_pair(state: &ApiState, mut response: Response) -> Response {
    let clear = if state.secure_cookie() {
        "hboard_pair=; HttpOnly; SameSite=Strict; Path=/pair; Max-Age=0; Secure"
    } else {
        "hboard_pair=; HttpOnly; SameSite=Strict; Path=/pair; Max-Age=0"
    };
    response
        .headers_mut()
        .append(header::SET_COOKIE, header::HeaderValue::from_static(clear));
    response
}

/// Missing-code page. The three refusals share a different sentence (DN-40).
const PAIR_LINK_INCOMPLETE: &str = "This pairing link is incomplete.";
/// Unknown, used and expired codes. One sentence, so the body does not say which.
const PAIR_LINK_SPENT: &str =
    "This pairing link was already used or has expired. Ask for a new one with hboard pair.";

/// Owner-facing pairing page: same head as the confirmation page, one sentence,
/// and a 44 px link. `sentence` is a fixed string, never the code or the label.
fn pair_notice(status: StatusCode, sentence: &str) -> Response {
    let html = format!(
        "<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>Pairing link</title>{}</head><body>\
         <h1>Pairing link</h1><p>{sentence}</p><nav><a href=\"/app/\">Open HBoard</a></nav></body></html>",
        crate::web::TOUCH_TARGET_CSS
    );
    (status, Html(html)).into_response()
}

/// A browser form, or a client that asks for HTML, gets a page. JSON stays JSON.
fn pair_wants_html(body: &UiBody, headers: &HeaderMap) -> bool {
    body.is_form
        || headers
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|a| a.contains("text/html"))
}

/// S5: GET /pair. A live `?code=` answers 303 to `/pair` (DN-39). The page
/// never consumes the code and never logs it.
async fn pair_page(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !peer_allowed(peer.ip()) {
        return source_not_allowed();
    }
    let queried = q.get("code").cloned().filter(|code| !code.is_empty());
    let code = queried
        .clone()
        .or_else(|| cookie_value(&headers, "hboard_pair"))
        .unwrap_or_default();
    if code.is_empty() {
        return pair_notice(StatusCode::BAD_REQUEST, PAIR_LINK_INCOMPLETE);
    }
    let hash = crate::tokens::hash_token(&code);
    let now = format_epoch(state.clock.now_epoch());
    match state.devices.pair_code_label(&hash, &now) {
        Ok(Some(_)) if queried.is_some() => (
            StatusCode::SEE_OTHER,
            [
                (header::LOCATION, "/pair".to_string()),
                (header::SET_COOKIE, pair_holding_cookie(&state, &code)),
            ],
        )
            .into_response(),
        Ok(Some(label)) => Html(format!(
            "<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>Pair this device</title>{}</head><body>\
             <h1>Pair this device</h1>\
             <p>Pair <strong>{}</strong> with this board?</p>\
             <form method=\"post\" action=\"/pair\">\
             <input type=\"hidden\" name=\"code\" value=\"{}\">\
             <button type=\"submit\">Pair</button>\
             </form></body></html>",
            crate::web::TOUCH_TARGET_CSS,
            esc(&label),
            esc(&code)
        ))
        .into_response(),
        Ok(None) => pair_notice(StatusCode::FORBIDDEN, PAIR_LINK_SPENT),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": { "code": "device_store", "rule": format!("Could not read the pairing code: {e}") } })),
        )
            .into_response(),
    }
}

/// S5: POST /pair — consume the code exactly once (atomic), mint a device
/// session, and answer with a session cookie (browser form) or the token
/// once (JSON). Bad codes share the /login limiter. Every answer clears
/// `hboard_pair`.
async fn pair_submit(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: UiBody,
) -> Response {
    let response = pair_submit_inner(&state, &headers, peer, &body);
    finish_pair(&state, response)
}

fn pair_submit_inner(
    state: &ApiState,
    headers: &HeaderMap,
    peer: SocketAddr,
    body: &UiBody,
) -> Response {
    if !peer_allowed(peer.ip()) {
        return source_not_allowed();
    }
    if headers.get(header::AUTHORIZATION).is_some() {
        return wrong_credential();
    }
    // H8: a cross-site POST to /pair must not pair anything.
    if !origin_ok(state, headers) {
        return foreign_origin();
    }
    let code = body
        .json
        .get("code")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let hash = crate::tokens::hash_token(&code);
    let now_e = state.clock.now_epoch();
    let now = format_epoch(now_e);
    // Label first: after a successful consume the code is no longer usable.
    let label = state
        .devices
        .pair_code_label(&hash, &now)
        .ok()
        .flatten()
        .unwrap_or_else(|| "device".to_string());
    let consumed = match state.devices.consume_pair_code(&hash, &now) {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": { "code": "device_store", "rule": format!("Could not consume the pairing code: {e}") } })),
            )
                .into_response()
        }
    };
    if !consumed {
        if let Some(retry_after) = state.login_attempts.failed(peer.ip(), now_e) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, retry_after.to_string())],
                Json(json!({"ok":false,"error":{"code":"rate_limited","rule":format!("Too many pairing attempts from this address; retry after {} s.", retry_after),"next":"Wait, then try again."}})),
            )
                .into_response();
        }
        if pair_wants_html(body, headers) {
            return pair_notice(StatusCode::FORBIDDEN, PAIR_LINK_SPENT);
        }
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"ok":false,"error":{"code":"bad_code","rule":"This pairing code is invalid, used or expired.","next":"Run `hboard pair` again on the daemon host."}})),
        )
            .into_response();
    }
    state.login_attempts.succeeded(peer.ip());
    let (dev, token) = match create_device_session(state, &label) {
        Ok(x) => x,
        Err(r) => return *r,
    };
    hlog!(
        Info,
        "device_paired",
        json!({ "device_id": dev.id, "label": dev.label })
    );
    let wants_html = pair_wants_html(body, headers);
    if wants_html {
        signed_in_redirect(device_cookie(state, &token))
    } else {
        // The token is shown exactly once, here.
        (
            StatusCode::OK,
            Json(json!({ "ok": true, "token": token, "device_id": dev.id })),
        )
            .into_response()
    }
}

/// S5: POST /v1/owner/pair-codes {label?} — mint a 128-bit pairing code,
/// valid 300 s, shown once. Owner credential required.
async fn owner_create_pair_code(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    body: UiBody,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, peer.ip(), true) {
        return r;
    }
    let label = body
        .json
        .get("label")
        .and_then(|v| v.as_str())
        .unwrap_or("device")
        .to_string();
    let code = hex::encode(rand::random::<[u8; 16]>());
    let hash = crate::tokens::hash_token(&code);
    let now_e = state.clock.now_epoch();
    let pc = hboard_core::store::devices::PairCode {
        code_hash: hash,
        label,
        created_at: format_epoch(now_e),
        expires_at: format_epoch(now_e + 300),
        used_at: None,
    };
    if let Err(e) = state.devices.create_pair_code(&pc) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": { "code": "device_store", "rule": format!("Could not store the pairing code: {e}") } })),
        )
            .into_response();
    }
    hlog!(
        Info,
        "pair_code_created",
        json!({ "expires_at": pc.expires_at })
    );
    (
        StatusCode::OK,
        Json(json!({ "ok": true, "code": code, "expires_at": pc.expires_at })),
    )
        .into_response()
}

/// S5: GET /v1/owner/devices — every device incl. revoked ones; never the
/// token hash.
async fn owner_list_devices(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, peer.ip(), false) {
        return r;
    }
    match state.devices.list_devices() {
        Ok(list) => {
            let out: Vec<Value> = list
                .iter()
                .map(|d| {
                    json!({
                        "id": d.id,
                        "label": d.label,
                        "created": d.created_at,
                        "last_seen": d.last_seen,
                        "revoked": d.revoked_at,
                    })
                })
                .collect();
            (StatusCode::OK, Json(json!({ "ok": true, "result": out }))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": { "code": "device_store", "rule": format!("Could not list devices: {e}") } })),
        )
            .into_response(),
    }
}

/// S5: POST /v1/owner/devices/{id}/revoke — soft-revoke and drop the session
/// from the in-memory set synchronously, so the next call is refused.
async fn owner_revoke_device(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    if let Some(r) = owner_gate(&state, &headers, peer.ip(), true) {
        return r;
    }
    let now = format_epoch(state.clock.now_epoch());
    let hash = state
        .devices
        .list_devices()
        .ok()
        .and_then(|l| l.into_iter().find(|d| d.id == id).map(|d| d.token_hash));
    match state.devices.revoke_device(&id, &now) {
        Ok(true) => {
            if let (Some(h), Ok(mut map)) = (hash, state.active_devices.lock()) {
                map.remove(&h);
                map.remove(&local_owner_key(&id));
            }
            hlog!(Info, "device_revoked", json!({ "device_id": id }));
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "revoked": id })),
            )
                .into_response()
        }
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": { "code": "unknown_device", "rule": "No active device with this id.", "next": "List devices with: hboard devices list" } })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": { "code": "device_store", "rule": format!("Could not revoke the device: {e}") } })),
        )
            .into_response(),
    }
}

/// Send allowed peers to the app. The app handles sign-in itself.
async fn root(ConnectInfo(peer): ConnectInfo<SocketAddr>, uri: Uri) -> Response {
    if !peer_allowed(peer.ip()) {
        return source_not_allowed();
    }
    let location = match uri.query() {
        Some(query) => format!("/app/?{query}"),
        None => "/app/".to_string(),
    };
    (StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response()
}

/// Helper for tests: hash a summary.
#[must_use]
pub fn summary_hash(summary: &str) -> String {
    let mut h = Sha256::new();
    h.update(summary.as_bytes());
    hex::encode(h.finalize())
}

#[cfg(test)]
mod needs_you_order {
    use super::{order_pending_approvals, project_approval};
    use hboard_core::engine::clock::{format_epoch, parse_epoch};
    use hboard_core::store::{Approval, Record, Step};
    use serde_json::{json, Value};
    use std::collections::HashMap;

    fn approval(id: &str, created_at: Option<String>) -> Approval {
        Approval {
            id: id.to_string(),
            step_id: format!("step-{id}"),
            summary: format!("sum {id}"),
            summary_hash: format!("hash {id}"),
            state: "pending".to_string(),
            decided_by: None,
            decided_at: None,
            note: None,
            created_at,
        }
    }

    fn step(id: &str, record_id: &str, name: &str) -> Step {
        Step {
            id: id.to_string(),
            run_id: "run".to_string(),
            record_id: record_id.to_string(),
            flow_index: 3,
            name: name.to_string(),
            role: "builder".to_string(),
            team: "implementation".to_string(),
            state: "awaiting_approval".to_string(),
            attempt: 1,
            max_attempts: 3,
            lease_owner: None,
            lease_expires_at: None,
            last_activity_at: None,
            next_run_at: None,
            commit_sha: None,
            payload_json: None,
        }
    }

    fn record(id: &str, project: &str, fields_json: &str, workflow: Option<&str>) -> Record {
        Record {
            id: id.to_string(),
            project: project.to_string(),
            kind: "task".to_string(),
            status: "open".to_string(),
            fields_json: fields_json.to_string(),
            links_json: "[]".to_string(),
            team: None,
            workflow: workflow.map(str::to_owned),
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: "2026-06-01T00:00:00Z".to_string(),
            updated_at: "2026-06-01T00:00:00Z".to_string(),
            domains: Vec::new(),
        }
    }

    /// The pre-DN-91 projection: one `serde_json::Value` per approval.
    fn slim_step(step: &Step) -> Value {
        json!({
            "id": step.id,
            "name": step.name,
            "role": step.role,
            "flow_index": step.flow_index,
            "state": step.state,
        })
    }

    fn approval_row_id(row: &Value) -> &str {
        row.get("id").and_then(Value::as_str).unwrap_or("")
    }

    /// Reference DN-37 sort. It parses `created_at` again on every comparison.
    fn order_needs_you_approvals(rows: &mut [Value], now: i64, reminder_secs: i64) {
        let epoch_of = |row: &Value| -> i64 {
            row.get("created_at")
                .and_then(Value::as_str)
                .map(parse_epoch)
                .filter(|epoch| *epoch > 0)
                .unwrap_or(0)
        };
        let aged = |row: &Value| {
            let epoch = epoch_of(row);
            epoch > 0 && epoch.saturating_add(reminder_secs) < now
        };
        rows.sort_by(|left, right| match (aged(left), aged(right)) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (true, true) => epoch_of(left)
                .cmp(&epoch_of(right))
                .then_with(|| approval_row_id(left).cmp(approval_row_id(right))),
            (false, false) => epoch_of(right)
                .cmp(&epoch_of(left))
                .then_with(|| approval_row_id(left).cmp(approval_row_id(right))),
        });
    }

    fn old_bytes(
        approval: &Approval,
        project: &str,
        step: Option<&Step>,
        record: Option<&Record>,
    ) -> String {
        let mut value = serde_json::to_value(approval).unwrap();
        if let Some(step) = step {
            super::insert_field(&mut value, "step", slim_step(step));
            if let Some(rec) = record {
                if rec.project == project {
                    super::insert_field(&mut value, "record", super::slim_record(rec));
                }
            }
        }
        serde_json::to_string(&value).unwrap()
    }

    fn new_bytes(
        approval: &Approval,
        project: &str,
        step: Option<&Step>,
        record: Option<&Record>,
    ) -> String {
        let mut steps = HashMap::new();
        if let Some(step) = step {
            steps.insert(step.id.as_str(), step);
        }
        let mut records = HashMap::new();
        let mut titles = HashMap::new();
        if let Some(rec) = record {
            if let Some(title) = super::record_title(rec) {
                titles.insert(rec.id.as_str(), title);
            }
            records.insert(rec.id.as_str(), rec);
        }
        let view = project_approval(approval, project, &steps, &records, &titles);
        serde_json::to_string(&view).unwrap()
    }

    fn mix(state: &mut u64) -> u64 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        *state
    }

    #[test]
    fn pending_order_matches_the_value_sort_on_a_random_set() {
        let now = 1_700_000_000_i64;
        let reminder = 86_400_i64;
        let mut state = 0x0d37_u64;
        let mut rows = Vec::new();
        for index in 0..240 {
            let roll = mix(&mut state) % 10;
            let created_at = match roll {
                0 => None,
                1 => Some("not-a-time".to_string()),
                2 => Some(String::new()),
                3 => Some("2026-13-40T99:99:99Z".to_string()),
                4 => Some(format_epoch(0)),
                9 => Some(format_epoch(now - 50_000)),
                _ => {
                    let span = mix(&mut state) % 400_000;
                    let delta = i64::try_from(span).unwrap_or(0);
                    let epoch = if roll < 7 {
                        now - 100_000 - delta
                    } else {
                        now - delta / 4
                    };
                    Some(format_epoch(epoch))
                }
            };
            rows.push(approval(&format!("a{index:04}"), created_at));
        }
        let mut values: Vec<Value> = rows
            .iter()
            .map(|row| serde_json::to_value(row).unwrap())
            .collect();
        order_needs_you_approvals(&mut values, now, reminder);
        let mut pending = rows.clone();
        order_pending_approvals(&mut pending, now, reminder);
        let old_ids: Vec<String> = values
            .iter()
            .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_owned))
            .collect();
        let new_ids: Vec<String> = pending.into_iter().map(|row| row.id).collect();
        assert_eq!(old_ids, new_ids, "DN-37 order diverged on the random set");
        assert_eq!(old_ids.len(), rows.len(), "every approval id is kept");
    }

    #[test]
    fn approval_projection_matches_the_value_bytes() {
        let fields = serde_json::to_string(&json!({"title": "say \"hi\"\n<script> é"})).unwrap();
        let full_step = step("step-full", "rec-full", "builder.\"implement\"");
        let full_record = record("rec-full", "default", &fields, Some("coding-task"));
        let mut full = approval("full", Some("2026-06-01T00:00:00Z".to_string()));
        full.note = Some("a\\b".to_string());
        let bare = approval("bare", Some("2026-06-02T00:00:00Z".to_string()));
        let foreign = approval("foreign", Some(format_epoch(10)));
        let foreign_step = step("step-foreign", "rec-foreign", "review");
        let foreign_record = record("rec-foreign", "other", r#"{"title":"no"}"#, Some("wf"));
        let blank = approval("blank", Some(format_epoch(20)));
        let blank_step = step("step-blank", "rec-blank", "review");
        let blank_record = record("rec-blank", "default", "{}", None);
        let bad = approval("bad", Some(format_epoch(30)));
        let bad_step = step("step-bad", "rec-bad", "review");
        let bad_record = record("rec-bad", "default", "not-json", Some("wf"));
        let numeric = approval("num", Some(format_epoch(40)));
        let number_step = step("step-num", "rec-num", "review");
        let number_record = record("rec-num", "default", r#"{"title":1}"#, None);
        let mut decided = approval("decided", None);
        decided.decided_by = Some("owner".to_string());
        decided.decided_at = Some("2026-06-03T00:00:00Z".to_string());
        decided.note = Some(String::new());
        let cases = [
            ("full", &full, Some(&full_step), Some(&full_record)),
            ("no-step", &bare, None, None),
            (
                "other-project",
                &foreign,
                Some(&foreign_step),
                Some(&foreign_record),
            ),
            ("no-title", &blank, Some(&blank_step), Some(&blank_record)),
            ("bad-fields", &bad, Some(&bad_step), Some(&bad_record)),
            (
                "numeric-title",
                &numeric,
                Some(&number_step),
                Some(&number_record),
            ),
            ("no-created-at", &decided, None, None),
        ];
        for (name, row, row_step, row_record) in cases {
            assert_eq!(
                new_bytes(row, "default", row_step, row_record),
                old_bytes(row, "default", row_step, row_record),
                "{name} bytes diverged"
            );
        }
    }

    #[test]
    fn hand_written_inbox_matches_serde() {
        let mut row = approval("full", Some("2026-06-01T00:00:00Z".to_string()));
        row.summary =
            "line\nquote\"slash\\tab\tcr\rbs\u{0008}ff\u{000c}soh\u{0001}del\u{7f}é".to_string();
        let fields = serde_json::to_string(&json!({"title": "a\u{0001}b"})).unwrap();
        let row_step = step("step-full", "rec-full", "name\t");
        let row_record = record("rec-full", "default", &fields, Some("wf"));
        let mut steps = HashMap::new();
        steps.insert(row_step.id.as_str(), &row_step);
        let mut records = HashMap::new();
        records.insert(row_record.id.as_str(), &row_record);
        let mut titles = HashMap::new();
        if let Some(title) = super::record_title(&row_record) {
            titles.insert(row_record.id.as_str(), title);
        }
        let view = project_approval(&row, "default", &steps, &records, &titles);
        let needs_check = vec![step("nc", "rec", "check")];
        let holds = vec![json!({"reason": "h", "target": "default#x"})];
        let waiting = vec![record("spec", "default", "{}", None)];
        let drift = vec![json!({"choices": ["adopt", "overwrite"], "doc_id": "default#1"})];
        let questions = vec![json!({"id": "q1", "kind": "question", "state": "passed"})];
        let hand = super::write_needs_you_body(
            std::slice::from_ref(&view),
            &needs_check,
            &holds,
            &waiting,
            &drift,
            &questions,
            Some(&[]),
        )
        .unwrap();
        let expected = serde_json::to_vec(&super::NeedsYouResponse {
            approvals: vec![view],
            needs_check,
            holds,
            waiting_spec_rows: waiting,
            drift,
            questions,
            stuck_sessions: vec![],
        })
        .unwrap();
        assert_eq!(hand, expected, "hand-written inbox diverged from serde");
        let empty = super::write_needs_you_body(&[], &[], &[], &[], &[], &[], Some(&[])).unwrap();
        let empty_expected = serde_json::to_vec(&super::NeedsYouResponse {
            approvals: vec![],
            needs_check: vec![],
            holds: vec![],
            waiting_spec_rows: vec![],
            drift: vec![],
            questions: vec![],
            stuck_sessions: vec![],
        })
        .unwrap();
        assert_eq!(empty, empty_expected, "empty inbox diverged from serde");
        let failed = super::write_needs_you_body(&[], &[], &[], &[], &[], &[], None).unwrap();
        assert_eq!(
            failed,
            br#"{"approvals":[],"needs_check":[],"holds":[],"waiting_spec_rows":[],"drift":[],"questions":[],"stuck_sessions":null}"#,
            "a failed stuck-session read must be null, not an empty list"
        );
    }
}
