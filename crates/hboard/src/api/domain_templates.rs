//! Owner routes for the embedded domain-template catalogue.
//!
//! Writes go through `crate::domain_templates` and stay inside the requested
//! project's config directory. The running daemon keeps its loaded config.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use hboard_core::config::daemon::ProjectConfig;
use serde_json::{json, Value};

use super::{
    foreign_origin, origin_ok, owner_auth, page_store_error, peer_allowed, source_not_allowed,
    ApiState, Owner,
};

const TEMPLATE_DOCS: &[(&str, &str)] = &[
    (
        "code",
        include_str!("../../../../templates/code/template.yaml"),
    ),
    (
        "growth",
        include_str!("../../../../templates/growth/template.yaml"),
    ),
    (
        "ops",
        include_str!("../../../../templates/ops/template.yaml"),
    ),
    (
        "product",
        include_str!("../../../../templates/product/template.yaml"),
    ),
    (
        "security",
        include_str!("../../../../templates/security/template.yaml"),
    ),
];

const ROLE_DOCS: &[(&str, &str, &str)] = &[
    (
        "code",
        "reviewer",
        include_str!("../../../../templates/code/roles/reviewer.yaml"),
    ),
    (
        "growth",
        "challenger",
        include_str!("../../../../templates/growth/roles/challenger.yaml"),
    ),
    (
        "ops",
        "challenger",
        include_str!("../../../../templates/ops/roles/challenger.yaml"),
    ),
    (
        "product",
        "critic",
        include_str!("../../../../templates/product/roles/critic.yaml"),
    ),
    (
        "security",
        "challenger",
        include_str!("../../../../templates/security/roles/challenger.yaml"),
    ),
    (
        "security",
        "reviewer",
        include_str!("../../../../templates/security/roles/reviewer.yaml"),
    ),
];

const WORKFLOW_DOCS: &[(&str, &str, &str)] = &[
    (
        "code",
        "coding-task",
        include_str!("../../../../templates/code/workflows/coding-task.yaml"),
    ),
    (
        "code",
        "spec-change",
        include_str!("../../../../templates/code/workflows/spec-change.yaml"),
    ),
    (
        "growth",
        "roadmap-change",
        include_str!("../../../../templates/growth/workflows/roadmap-change.yaml"),
    ),
    (
        "ops",
        "release-prepare",
        include_str!("../../../../templates/ops/workflows/release-prepare.yaml"),
    ),
    (
        "ops",
        "release-run",
        include_str!("../../../../templates/ops/workflows/release-run.yaml"),
    ),
    (
        "product",
        "product-change",
        include_str!("../../../../templates/product/workflows/product-change.yaml"),
    ),
    (
        "security",
        "coding-task",
        include_str!("../../../../templates/security/workflows/coding-task.yaml"),
    ),
    (
        "security",
        "roadmap-change",
        include_str!("../../../../templates/security/workflows/roadmap-change.yaml"),
    ),
];

#[expect(
    clippy::unnecessary_box_returns,
    reason = "a bare response makes every Result error variant larger than the clippy limit"
)]
fn stop(status: StatusCode, code: &str) -> Box<Response> {
    Box::new(error(status, code))
}

fn error(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({"ok": false, "error": {"code": code}}))).into_response()
}

/// `GET /v1/domain-templates?project=`
pub(super) async fn list(
    State(state): State<std::sync::Arc<ApiState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(query): Query<BTreeMap<String, String>>,
) -> Response {
    if let Some(response) = super::gate(&state, &headers, peer.ip()) {
        return response;
    }
    let Some(project) = hosted(&state, query.get("project").map(String::as_str)) else {
        return error(StatusCode::NOT_FOUND, "unknown_project");
    };
    match catalogue(&state, project) {
        Ok(body) => Json(body).into_response(),
        Err(response) => *response,
    }
}

/// `POST /v1/domain-templates/{id}/preview?project=`
pub(super) async fn preview(
    State(state): State<std::sync::Arc<ApiState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<BTreeMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let project = match write_gate(
        &state,
        peer,
        &headers,
        query.get("project").map(String::as_str),
    ) {
        Ok(project) => project,
        Err(response) => return *response,
    };
    let body = match body {
        Ok(Json(body)) => body,
        Err(rejection) => return error(rejection.status(), "invalid_json"),
    };
    let _guard = lock_board(&board_of(project));
    match plan_on_copy(&state, project, &id, &body) {
        Ok(plan) => Json(json!({"ok": true, "plan": plan})).into_response(),
        Err(response) => *response,
    }
}

/// `POST /v1/domain-templates/{id}/activate?project=`
pub(super) async fn activate(
    State(state): State<std::sync::Arc<ApiState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<BTreeMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    mutate(&state, peer, &headers, &query, &id, body, true)
}

/// `POST /v1/domain-templates/{id}/deactivate?project=`
pub(super) async fn deactivate(
    State(state): State<std::sync::Arc<ApiState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<BTreeMap<String, String>>,
    body: axum::body::Bytes,
) -> Response {
    let parsed = if body.is_empty() {
        Ok(Json(Value::Object(serde_json::Map::new())))
    } else {
        match serde_json::from_slice::<Value>(&body) {
            Ok(value) => Ok(Json(value)),
            Err(_redacted) => Err(()),
        }
    };
    let Ok(parsed) = parsed else {
        return error(StatusCode::BAD_REQUEST, "invalid_json");
    };
    mutate(&state, peer, &headers, &query, &id, Ok(parsed), false)
}

fn mutate(
    state: &ApiState,
    peer: SocketAddr,
    headers: &HeaderMap,
    query: &BTreeMap<String, String>,
    id: &str,
    body: Result<Json<Value>, JsonRejection>,
    activating: bool,
) -> Response {
    let project = match write_gate(
        state,
        peer,
        headers,
        query.get("project").map(String::as_str),
    ) {
        Ok(project) => project,
        Err(response) => return *response,
    };
    let Some(key) = idempotency_key(headers) else {
        return error(StatusCode::BAD_REQUEST, "bad_idempotency_key");
    };
    let body = match body {
        Ok(Json(body)) => body,
        Err(rejection) => return error(rejection.status(), "invalid_json"),
    };
    let Some(dir) = state.settings_paths.data_dir() else {
        return page_store_error();
    };
    let fingerprint = crate::tokens::hash_token(&format!(
        "{}\n{id}\n{}\n{}",
        if activating { "activate" } else { "deactivate" },
        project.name,
        body
    ));
    let request_hash = crate::tokens::hash_token(&format!("domain-template\n{key}"));
    let board = board_of(project);
    let _guard = lock_board(&board);
    let settings = Path::new(dir).join("settings.db");
    if !settings.is_file() {
        if let Err(response) = precheck(state, project, id, &body, activating) {
            return *response;
        }
        if activating {
            let request = match request_of(id, &body) {
                Ok(request) => request,
                Err(response) => return *response,
            };
            if let Err(failure) = activation_payload(state, project, &request) {
                // The copy failed the same way the live edit will. Run L8 on the
                // project tree so its own rollback runs there, before the settings
                // store is opened.
                let _ = crate::domain_templates::activate_with(
                    &repo_of(project),
                    &board,
                    library(state),
                    &request,
                );
                return match failure {
                    Fail::Http(response) => *response,
                    Fail::Store => page_store_error(),
                };
            }
        } else if !domain_activated(&board, id) {
            return error(StatusCode::NOT_FOUND, "not_activated");
        }
    }
    let result = hboard_sqlite::settings::apply_address_change(
        &Path::new(dir).join("settings.db"),
        state.clock.now_epoch(),
        (&request_hash, &fingerprint),
        || prepare_mutation(state, project, id, &body, activating),
    );
    if result.is_ok() {
        hboard_core::failpoint!("domain_template_replay_committed");
    }
    match result {
        Ok(Some(saved)) => {
            let parsed = serde_json::from_str::<Value>(&saved).unwrap_or(Value::Null);
            Json(parsed).into_response()
        }
        Ok(None) => error(StatusCode::CONFLICT, "idempotency_conflict"),
        Err(Fail::Store) => page_store_error(),
        Err(Fail::Http(response)) => *response,
    }
}

enum Fail {
    Store,
    Http(Box<Response>),
}

impl From<hboard_core::store::StoreError> for Fail {
    fn from(_redacted: hboard_core::store::StoreError) -> Self {
        Self::Store
    }
}

#[expect(
    clippy::type_complexity,
    reason = "the settings helper returns the commit callback inline"
)]
fn prepare_mutation(
    state: &ApiState,
    project: &ProjectConfig,
    id: &str,
    body: &Value,
    activating: bool,
) -> Result<
    hboard_sqlite::settings::PreparedAddressChange<
        impl FnOnce(&dyn Fn() -> Result<(), Fail>) -> Result<(), Fail>,
    >,
    Fail,
> {
    if config_is_linked(&board_of(project)) {
        return Err(Fail::Http(stop(
            StatusCode::UNPROCESSABLE_ENTITY,
            "template_failed",
        )));
    }
    let (text, job) = if activating {
        let request = request_of(id, body).map_err(Fail::Http)?;
        let payload = activation_payload(state, project, &request)?;
        (
            payload.to_string(),
            Edit::Activate {
                repo: repo_of(project),
                board: board_of(project),
                library: library(state).map(Path::to_path_buf),
                request: clone_activation(&request),
            },
        )
    } else {
        if !known_template(id) {
            return Err(Fail::Http(stop(
                StatusCode::UNPROCESSABLE_ENTITY,
                "unknown_template",
            )));
        }
        let payload = removal_payload(state, project, id)?;
        (
            payload.to_string(),
            Edit::Remove {
                repo: repo_of(project),
                board: board_of(project),
                name: id.to_owned(),
                db: database_of(state, project)?,
                project: project.name.clone(),
            },
        )
    };
    let port = listener_port(&state.own_addr);
    Ok((
        text,
        (port, port),
        move |commit: &dyn Fn() -> Result<(), Fail>| job.apply(commit),
    ))
}

fn listener_port(addr: &str) -> u16 {
    addr.rsplit_once(':')
        .and_then(|(_, port)| port.parse().ok())
        .unwrap_or(0)
}

enum Edit {
    Activate {
        repo: PathBuf,
        board: PathBuf,
        library: Option<PathBuf>,
        request: crate::domain_templates::Activation,
    },
    Remove {
        repo: PathBuf,
        board: PathBuf,
        name: String,
        db: PathBuf,
        project: String,
    },
}

impl Edit {
    fn apply(self, commit: &dyn Fn() -> Result<(), Fail>) -> Result<(), Fail> {
        match self {
            Self::Activate {
                repo,
                board,
                library,
                request,
            } => {
                crate::domain_templates::activate_with(&repo, &board, library.as_deref(), &request)
                    .map(|_| ())
                    .map_err(|err| Fail::Http(stop_mapped(&err)))?;
                commit()
            }
            Self::Remove {
                repo,
                board,
                name,
                db,
                project,
            } => {
                #[cfg(feature = "failpoints")]
                removal_race_window();
                let open = crate::domain_templates::open_record_ids(&db, &project, &name).map_err(
                    |_redacted| {
                        Fail::Http(stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"))
                    },
                )?;
                if !open.is_empty() {
                    return Err(Fail::Http(Box::new(domain_in_use(&open))));
                }
                crate::domain_templates::remove_at(&repo, &board, &name, &db, &project)
                    .map(|_| ())
                    .map_err(|err| Fail::Http(stop_mapped(&err)))?;
                commit()
            }
        }
    }
}

#[cfg(feature = "failpoints")]
fn removal_race_window() {
    let Ok(gate) = std::env::var("HBOARD_REMOVE_RACE") else {
        return;
    };
    let ready = format!("{gate}.ready");
    if std::fs::write(&ready, "ready").is_err() {
        return;
    }
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(5) {
        match std::fs::read_to_string(&gate) {
            Ok(text) if text.trim() == "go" => return,
            _ => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
}

fn clone_activation(
    request: &crate::domain_templates::Activation,
) -> crate::domain_templates::Activation {
    crate::domain_templates::Activation {
        domain: request.domain.clone(),
        roles: request.roles.clone(),
        params: request.params.clone(),
    }
}

fn write_gate<'a>(
    state: &'a ApiState,
    peer: SocketAddr,
    headers: &HeaderMap,
    project: Option<&str>,
) -> Result<&'a ProjectConfig, Box<Response>> {
    if !peer_allowed(peer.ip()) {
        return Err(Box::new(source_not_allowed()));
    }
    match owner_auth(state, headers, peer.ip()) {
        Ok(Owner::FileSecret) => {}
        Ok(Owner::Device(_)) => {
            return Err(stop(StatusCode::FORBIDDEN, "local_owner_required"));
        }
        Err(response) if response.status() == StatusCode::FORBIDDEN => return Err(response),
        _ => return Err(stop(StatusCode::FORBIDDEN, "local_owner_required")),
    }
    if !origin_ok(state, headers) {
        return Err(Box::new(foreign_origin()));
    }
    hosted(state, project).ok_or_else(|| stop(StatusCode::NOT_FOUND, "unknown_project"))
}

fn hosted<'a>(state: &'a ApiState, name: Option<&str>) -> Option<&'a ProjectConfig> {
    let projects = &state.daemon_config.projects;
    let name = name?;
    projects.iter().find(|project| project.name == name)
}

fn precheck(
    state: &ApiState,
    project: &ProjectConfig,
    id: &str,
    body: &Value,
    activating: bool,
) -> Result<(), Box<Response>> {
    let board = board_of(project);
    if config_is_linked(&board) {
        return Err(stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"));
    }
    if activating {
        let request = request_of(id, body)?;
        crate::domain_templates::preflight(&repo_of(project), &board, library(state), &request)
            .map_err(|err| stop_mapped(&err))?;
        return Ok(());
    }
    if !known_template(id) {
        return Err(stop(StatusCode::UNPROCESSABLE_ENTITY, "unknown_template"));
    }
    Ok(())
}

fn known_template(id: &str) -> bool {
    crate::domain_templates::template_names().is_ok_and(|names| names.iter().any(|name| name == id))
}

fn config_is_linked(board: &Path) -> bool {
    let temp = std::env::temp_dir();
    let mut path = board.to_path_buf();
    loop {
        if path != board && temp.starts_with(&path) {
            break;
        }
        if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return true;
        }
        let Some(parent) = path.parent() else {
            break;
        };
        if parent == path {
            break;
        }
        path = parent.to_path_buf();
    }
    directory_has_symlink(board)
}

fn domain_activated(board: &Path, id: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(board.join("domains.yaml")) else {
        return false;
    };
    let Ok(value) = serde_yaml::from_str::<Value>(&text) else {
        return false;
    };
    value
        .get("domains")
        .and_then(|domains| domains.get(id))
        .is_some()
}

fn directory_has_symlink(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || (meta.is_dir() && directory_has_symlink(&path)) {
            return true;
        }
    }
    false
}

fn domain_in_use(open: &[String]) -> Response {
    let shown: Vec<&str> = open.iter().take(20).map(String::as_str).collect();
    (
        StatusCode::CONFLICT,
        Json(json!({"ok": false, "error": {"code": "domain_in_use", "open_records": shown, "count": open.len()}})),
    )
        .into_response()
}

fn board_of(project: &ProjectConfig) -> PathBuf {
    crate::config_dir_of(project)
}

fn database_of(state: &ApiState, project: &ProjectConfig) -> Result<PathBuf, Fail> {
    let Some(base) = state.settings_paths.data_dir() else {
        return Err(Fail::Store);
    };
    crate::domain_templates::resolve_board_and_db(
        Path::new(&project.repo_path),
        project.config_dir.as_deref(),
        &project.db_path,
        Path::new(base),
    )
    .map(|resolved| resolved.database)
    .map_err(|_redacted| Fail::Http(stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed")))
}

fn repo_of(project: &ProjectConfig) -> PathBuf {
    PathBuf::from(&project.repo_path)
}

fn library(state: &ApiState) -> Option<&Path> {
    state.daemon_config.roles_library.as_deref()
}

fn lock_board(_board: &Path) -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    match LOCK.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn idempotency_key(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.trim().is_empty() && value.len() <= 128)
}

fn catalogue(state: &ApiState, project: &ProjectConfig) -> Result<Value, Box<Response>> {
    let names = crate::domain_templates::template_names()
        .map_err(|_redacted| stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"))?;
    let board = board_of(project);
    let listed = crate::domain_templates::list_text_at(&board, library(state))
        .map_err(|_redacted| stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"))?;
    let mut templates = Vec::new();
    for name in names {
        let doc = TEMPLATE_DOCS
            .iter()
            .find(|(id, _)| *id == name)
            .map(|(_, text)| *text);
        let parsed = doc.and_then(|text| serde_yaml::from_str::<Value>(text).ok());
        let domain = parsed.as_ref().and_then(|value| value.get("domain"));
        let roles = roles_of(parsed.as_ref(), &board, library(state));
        let parameters = parameters_of(parsed.as_ref(), &repo_of(project));
        let workflows = workflows_of(&name);
        let activated = listed.lines().any(|line| {
            line.split('\t').next().is_some_and(|id| id == name) && line.contains("\tactivated\t")
        });
        templates.push(json!({
            "id": name,
            "title": text_field(domain, "title"),
            "summary": text_field(domain, "summary"),
            "icon": text_field(domain, "icon"),
            "activated": activated,
            "roles": roles,
            "parameters": parameters,
            "workflows": workflows,
        }));
    }
    Ok(json!({"templates": templates}))
}

fn text_field(domain: Option<&Value>, key: &str) -> String {
    domain
        .and_then(|value| value.get(key))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn roles_of(doc: Option<&Value>, board: &Path, library: Option<&Path>) -> Vec<Value> {
    let installed = installed_roles(board, library);
    let Some(roles) = doc
        .and_then(|value| value.get("roles"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    roles
        .iter()
        .filter_map(|role| {
            let id = role.get("name")?.as_str()?;
            Some(json!({
                "id": id,
                "description": role.get("description").and_then(Value::as_str).unwrap_or(""),
                "recommended": role.get("recommended").and_then(Value::as_bool).unwrap_or(false),
                "installed": installed.contains(id),
            }))
        })
        .collect()
}

fn installed_roles(board: &Path, library: Option<&Path>) -> BTreeSet<String> {
    hboard_core::config::workflows::BoardConfig::load_with_library(board, library)
        .map_or_default(|cfg| cfg.roles.roles.keys().cloned().collect())
}

fn suggested_check(repo: &Path) -> Option<&'static str> {
    for (file, command) in [
        ("Cargo.toml", "cargo test"),
        ("package.json", "npm test"),
        ("pyproject.toml", "pytest"),
        ("go.mod", "go test ./..."),
    ] {
        let path = repo.join(file);
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_file() && !meta.file_type().is_symlink() {
            return Some(command);
        }
    }
    None
}

fn parameters_of(doc: Option<&Value>, repo: &Path) -> Vec<Value> {
    let suggested = suggested_check(repo);
    let Some(params) = doc
        .and_then(|value| value.get("parameters"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    params
        .iter()
        .filter_map(|param| {
            let name = param.get("name")?.as_str()?;
            let suggested = (name == "check").then_some(suggested).flatten();
            Some(json!({
                "name": name,
                "description": param.get("description").and_then(Value::as_str).unwrap_or(""),
                "required": true,
                "suggested": suggested,
            }))
        })
        .collect()
}

fn workflows_of(template: &str) -> Vec<Value> {
    WORKFLOW_DOCS
        .iter()
        .filter(|(owner, _, _)| *owner == template)
        .map(|(_, id, text)| {
            json!({
                "id": id,
                "playable_with": step_roles(text),
            })
        })
        .collect()
}

fn step_roles(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim().trim_start_matches("- ").trim();
        let Some(rest) = trimmed.strip_prefix("step:") else {
            continue;
        };
        let token = rest.trim().trim_matches('"');
        if let Some((role, _)) = token.split_once('.') {
            if !names.iter().any(|known| known == role) {
                names.push(role.to_owned());
            }
        }
    }
    names
}

fn selection(body: &Value) -> Result<crate::domain_templates::RoleSelection, Box<Response>> {
    let Some(roles) = body.get("roles") else {
        return Err(stop(StatusCode::UNPROCESSABLE_ENTITY, "invalid_body"));
    };
    if let Some(name) = roles.as_str() {
        return match name {
            "all" => Ok(crate::domain_templates::RoleSelection::All),
            "none" => Ok(crate::domain_templates::RoleSelection::None),
            _ => Err(stop(StatusCode::UNPROCESSABLE_ENTITY, "unknown_role")),
        };
    }
    let Some(list) = roles.as_array() else {
        return Err(stop(StatusCode::UNPROCESSABLE_ENTITY, "invalid_body"));
    };
    let mut names = Vec::new();
    for item in list {
        let Some(name) = item.as_str().filter(|name| !name.is_empty()) else {
            return Err(stop(StatusCode::UNPROCESSABLE_ENTITY, "unknown_role"));
        };
        names.push(name.to_owned());
    }
    Ok(crate::domain_templates::RoleSelection::Named(names))
}

fn params_of(body: &Value) -> Result<BTreeMap<String, String>, Box<Response>> {
    let Some(params) = body.get("params") else {
        return Ok(BTreeMap::new());
    };
    let Some(object) = params.as_object() else {
        return Err(stop(StatusCode::UNPROCESSABLE_ENTITY, "invalid_body"));
    };
    let mut map = BTreeMap::new();
    for (key, value) in object {
        let Some(text) = value.as_str() else {
            return Err(stop(StatusCode::UNPROCESSABLE_ENTITY, "invalid_body"));
        };
        map.insert(key.clone(), text.to_owned());
    }
    Ok(map)
}

fn request_of(
    id: &str,
    body: &Value,
) -> Result<crate::domain_templates::Activation, Box<Response>> {
    Ok(crate::domain_templates::Activation {
        domain: id.to_owned(),
        roles: selection(body)?,
        params: params_of(body)?,
    })
}

fn plan_on_copy(
    state: &ApiState,
    project: &ProjectConfig,
    id: &str,
    body: &Value,
) -> Result<Value, Box<Response>> {
    let request = request_of(id, body)?;
    let repo = repo_of(project);
    let board = board_of(project);
    if config_is_linked(&board) {
        return Err(stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"));
    }
    let before = snapshot(&board);
    crate::domain_templates::preflight(&repo, &board, library(state), &request)
        .map_err(|err| stop_mapped(&err))?;
    if snapshot(&board) != before {
        return Err(stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"));
    }
    let scratch = PrivateDir::create("preview")
        .map_err(|_redacted| stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"))?;
    let scratch_dir = scratch.0.clone();
    if board.is_dir() {
        copy_tree(&board, &scratch_dir)
            .map_err(|_redacted| stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"))?;
    }
    let report =
        crate::domain_templates::activate_with(&repo, &scratch_dir, library(state), &request);
    let plan = report.map(|mut report| {
        rebase_conflicts(&mut report, &scratch_dir, &board);
        describe_plan(&repo, &board, &before, &snapshot(&scratch_dir), id, &report)
    });
    let _ = std::fs::remove_dir_all(&scratch_dir);
    plan.map_err(|err| stop_mapped(&err))
}

fn activation_payload(
    state: &ApiState,
    project: &ProjectConfig,
    request: &crate::domain_templates::Activation,
) -> Result<Value, Fail> {
    let repo = repo_of(project);
    let board = board_of(project);
    let before = snapshot(&board);
    let scratch = PrivateDir::create("activate").map_err(|_redacted| {
        Fail::Http(stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"))
    })?;
    let scratch_dir = scratch.0.clone();
    if board.is_dir() {
        copy_tree(&board, &scratch_dir).map_err(|_redacted| {
            Fail::Http(stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"))
        })?;
    }
    let report =
        crate::domain_templates::activate_with(&repo, &scratch_dir, library(state), request);
    let planned = report.map(|mut report| {
        rebase_conflicts(&mut report, &scratch_dir, &board);
        let after = snapshot(&scratch_dir);
        let plan = describe_plan(&repo, &board, &before, &after, &request.domain, &report);
        let written = changed_rels(&repo, &board, &before, &after);
        (plan, written)
    });
    let _ = std::fs::remove_dir_all(&scratch_dir);
    let (plan, written) = planned.map_err(|err| Fail::Http(stop_mapped(&err)))?;
    Ok(json!({
        "ok": true,
        "restart_required": true,
        "restart_command": "hboard restart",
        "result": {
            "writes": plan.get("writes").cloned().unwrap_or(Value::Array(Vec::new())),
            "roles_added": plan.get("roles_added").cloned().unwrap_or(Value::Array(Vec::new())),
            "roles_kept": plan.get("roles_kept").cloned().unwrap_or(Value::Array(Vec::new())),
            "workflows_playable": plan.get("workflows_playable").cloned().unwrap_or(Value::Array(Vec::new())),
            "workflows_not_playable": plan.get("workflows_not_playable").cloned().unwrap_or(Value::Array(Vec::new())),
            "conflicts": plan.get("conflicts").cloned().unwrap_or(Value::Array(Vec::new())),
            "default_domain_becomes": plan.get("default_domain_becomes").cloned().unwrap_or(Value::Null),
            "written": written,
        }
    }))
}

fn removal_payload(state: &ApiState, project: &ProjectConfig, id: &str) -> Result<Value, Fail> {
    let repo = repo_of(project);
    let board = board_of(project);
    let db = database_of(state, project)?;
    let open =
        crate::domain_templates::open_record_ids(&db, &project.name, id).map_err(|_redacted| {
            Fail::Http(stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"))
        })?;
    if !open.is_empty() {
        return Err(Fail::Http(Box::new(domain_in_use(&open))));
    }
    let before = snapshot(&board);
    let scratch = PrivateDir::create("remove").map_err(|_redacted| {
        Fail::Http(stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"))
    })?;
    let scratch_dir = scratch.0.clone();
    if board.is_dir() {
        copy_tree(&board, &scratch_dir).map_err(|_redacted| {
            Fail::Http(stop(StatusCode::UNPROCESSABLE_ENTITY, "template_failed"))
        })?;
    }
    let unused = crate::domain_templates::remove_at(&repo, &scratch_dir, id, &db, &project.name)
        .map_err(|err| Fail::Http(stop_mapped(&err)));
    let after = snapshot(&scratch_dir);
    let _ = std::fs::remove_dir_all(&scratch_dir);
    let unused = unused?;
    let removed = deleted_rels(&repo, &board, &before, &after);
    let kept = kept_paths(&repo, &board, &unused);
    Ok(json!({
        "ok": true,
        "restart_required": true,
        "removed": removed,
        "kept": kept,
    }))
}

#[expect(
    clippy::unnecessary_box_returns,
    reason = "a bare response makes every Result error variant larger than the clippy limit"
)]
fn stop_mapped(err: &str) -> Box<Response> {
    Box::new(mapped(err))
}

fn mapped(err: &str) -> Response {
    let code = if err.contains("unknown domain template") {
        "unknown_template"
    } else if err.contains("is not in template") {
        "unknown_role"
    } else if err.contains("refusing role set") || err.contains("no workflow is playable") {
        "no_playable_workflow"
    } else if err.contains("missing parameter") {
        "missing_parameter"
    } else if err.contains("still has open records") {
        "domain_in_use"
    } else if err.contains("is not activated") {
        "not_activated"
    } else {
        "template_failed"
    };
    let status = match code {
        "domain_in_use" => StatusCode::CONFLICT,
        "not_activated" => StatusCode::NOT_FOUND,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    };
    if code == "domain_in_use" {
        return (status, Json(json!({"ok": false, "error": {"code": code}}))).into_response();
    }
    error(status, code)
}

#[derive(Clone, PartialEq, Eq)]
enum Snap {
    File(Vec<u8>),
    Link(PathBuf),
    Dir,
}

fn snapshot(board: &Path) -> BTreeMap<String, Snap> {
    let mut out = BTreeMap::new();
    if board.exists() {
        walk(board, board, &mut out);
    }
    out
}

fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Snap>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let key = rel.to_string_lossy().into_owned();
        if meta.file_type().is_symlink() {
            if let Ok(target) = std::fs::read_link(&path) {
                out.insert(key, Snap::Link(target));
            }
        } else if meta.is_dir() {
            out.insert(key, Snap::Dir);
            walk(root, &path, out);
        } else if let Ok(bytes) = std::fs::read(&path) {
            out.insert(key, Snap::File(bytes));
        }
    }
}

fn deleted_rels(
    repo: &Path,
    board: &Path,
    before: &BTreeMap<String, Snap>,
    after: &BTreeMap<String, Snap>,
) -> Vec<String> {
    let mut paths = Vec::new();
    for rel in before.keys() {
        if !after.contains_key(rel) && !is_editor_lock(rel) {
            paths.push(display_rel(repo, board, rel));
        }
    }
    paths.sort();
    paths.dedup();
    paths
}

fn kept_paths(repo: &Path, board: &Path, unused: &[String]) -> Vec<Value> {
    let mut paths = Vec::new();
    for label in unused {
        let Some(rel) = unused_path(board, label) else {
            continue;
        };
        let shown = display_rel(repo, board, &rel);
        if paths.iter().any(|item| item == &shown) {
            continue;
        }
        if repo.join(&shown).exists() || board.join(&shown).exists() {
            paths.push(shown);
        }
    }
    paths
        .into_iter()
        .map(|path| json!({"path": path, "reason": "unused, left on disk"}))
        .collect()
}

fn unused_path(board: &Path, label: &str) -> Option<String> {
    let (kind, name) = label.split_once(' ')?;
    let rel = match kind {
        "role" => "roles.yaml".to_owned(),
        "workflow" => format!("workflows/{name}.yaml"),
        "skill" => format!("skills/{name}"),
        _ => return None,
    };
    board.join(&rel).exists().then_some(rel)
}

fn changed_rels(
    repo: &Path,
    board: &Path,
    before: &BTreeMap<String, Snap>,
    after: &BTreeMap<String, Snap>,
) -> Vec<String> {
    let mut paths = Vec::new();
    for (rel, snap) in after {
        if !is_editor_lock(rel) && before.get(rel) != Some(snap) {
            paths.push(display_rel(repo, board, rel));
        }
    }
    for rel in before.keys() {
        if !after.contains_key(rel) && !is_editor_lock(rel) {
            paths.push(display_rel(repo, board, rel));
        }
    }
    paths.sort();
    paths.dedup();
    paths
}

fn is_editor_lock(rel: &str) -> bool {
    rel == ".editor.lock" || rel.ends_with("/.editor.lock")
}

fn display_rel(repo: &Path, board: &Path, rel: &str) -> String {
    let full = board.join(rel);
    let repo = std::fs::canonicalize(repo).unwrap_or_else(|_| repo.to_path_buf());
    full.strip_prefix(&repo).map_or_else(
        |_| rel.replace('\\', "/"),
        |path| path.to_string_lossy().replace('\\', "/"),
    )
}

fn rebase_conflicts(
    report: &mut crate::domain_templates::ActivationReport,
    scratch: &Path,
    board: &Path,
) {
    let from = scratch.display().to_string();
    let onto = board.display().to_string();
    for conflict in &mut report.conflicts {
        *conflict = conflict.replace(&from, &onto);
    }
}

struct PrivateDir(PathBuf);

impl PrivateDir {
    fn create(label: &str) -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!(
            "hboard-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos())
        ));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path)
                .map_err(|error| error.to_string())?
                .permissions()
                .mode()
                & 0o777;
            if mode != 0o700 {
                let _ = std::fs::remove_dir(&path);
                return Err("temp directory mode".into());
            }
        }
        Ok(Self(path))
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|error| error.to_string())?;
    restrict(to);
    let entries = std::fs::read_dir(from).map_err(|error| error.to_string())?;
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        let dest = to.join(entry.file_name());
        let meta = std::fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if meta.file_type().is_symlink() {
            return Err("symlink".into());
        } else if meta.is_dir() {
            copy_tree(&path, &dest)?;
        } else {
            std::fs::copy(&path, &dest).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn describe_plan(
    repo: &Path,
    board: &Path,
    before_files: &BTreeMap<String, Snap>,
    after_files: &BTreeMap<String, Snap>,
    template: &str,
    report: &crate::domain_templates::ActivationReport,
) -> Value {
    let before_roles = role_keys(file_bytes(before_files, "roles.yaml"));
    let after_roles = role_keys(file_bytes(after_files, "roles.yaml"));
    let mut roles_added = Vec::new();
    let mut roles_kept = Vec::new();
    for name in &after_roles {
        if before_roles.contains(name) {
            roles_kept.push(name.clone());
        } else {
            roles_added.push(name.clone());
        }
    }
    let mut writes = Vec::new();
    for (rel, snap) in after_files {
        let action = match before_files.get(rel) {
            None => "create",
            Some(previous) if previous == snap => "keep",
            Some(_) => "merge",
        };
        if action == "keep" {
            continue;
        }
        writes.push(json!({
            "path": display_rel(repo, board, rel),
            "action": action,
            "reason": action,
        }));
    }
    for conflict in &report.conflicts {
        let path = conflict_path(repo, board, conflict);
        if path != "config" {
            writes.push(json!({
                "path": path,
                "action": "keep",
                "reason": "already present",
            }));
        }
    }
    let playable = domain_workflows(file_bytes(after_files, "domains.yaml"), template);
    let mut not_playable: Vec<Value> = report
        .skipped
        .iter()
        .map(|(id, _reason)| {
            json!({
                "id": id,
                "missing": absent_roles(template, id, &after_roles),
            })
        })
        .collect();
    for (owner, id, _) in WORKFLOW_DOCS {
        if *owner != template || playable.iter().any(|name| name == id) {
            continue;
        }
        if not_playable
            .iter()
            .any(|item| item.get("id").and_then(Value::as_str) == Some(*id))
        {
            continue;
        }
        not_playable.push(json!({
            "id": id,
            "missing": absent_roles(template, id, &after_roles),
        }));
    }
    let default_domain = yaml_string(file_bytes(after_files, "domains.yaml"), "default_domain");
    let previous_default = yaml_string(file_bytes(before_files, "domains.yaml"), "default_domain");
    let becomes = default_domain.filter(|value| previous_default.as_ref() != Some(value));
    json!({
        "writes": writes,
        "roles_added": roles_added,
        "roles_kept": roles_kept,
        "workflows_playable": playable,
        "workflows_not_playable": not_playable,
        "conflicts": report.conflicts.iter().map(|item| conflict_json(repo, board, item)).collect::<Vec<_>>(),
        "default_domain_becomes": becomes,
    })
}

fn file_bytes<'a>(files: &'a BTreeMap<String, Snap>, rel: &str) -> Option<&'a [u8]> {
    match files.get(rel) {
        Some(Snap::File(bytes)) => Some(bytes),
        Some(Snap::Link(_) | Snap::Dir) | None => None,
    }
}

fn role_keys(bytes: Option<&[u8]>) -> BTreeSet<String> {
    let Some(bytes) = bytes else {
        return BTreeSet::new();
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return BTreeSet::new();
    };
    let Ok(value) = serde_yaml::from_str::<Value>(text) else {
        return BTreeSet::new();
    };
    value
        .get("roles")
        .and_then(Value::as_object)
        .map_or_default(|roles| roles.keys().cloned().collect())
}

fn domain_workflows(bytes: Option<&[u8]>, template: &str) -> Vec<String> {
    let Some(text) = bytes.and_then(|bytes| std::str::from_utf8(bytes).ok()) else {
        return Vec::new();
    };
    let Ok(value) = serde_yaml::from_str::<Value>(text) else {
        return Vec::new();
    };
    value
        .get("domains")
        .and_then(|domains| domains.get(template))
        .and_then(|domain| domain.get("workflows"))
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

fn yaml_string(bytes: Option<&[u8]>, key: &str) -> Option<String> {
    let text = std::str::from_utf8(bytes?).ok()?;
    let value: Value = serde_yaml::from_str(text).ok()?;
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn role_dependency(template: &str, role: &str) -> Option<&'static str> {
    let text = ROLE_DOCS
        .iter()
        .find(|(owner, name, _)| *owner == template && *name == role)
        .map(|(_, _, text)| *text)?;
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("independent_of:") else {
            continue;
        };
        let value = rest.trim().trim_matches('"');
        if !value.is_empty() && value != "null" {
            return Some(value);
        }
    }
    None
}

fn absent_roles(template: &str, workflow: &str, present: &BTreeSet<String>) -> Vec<String> {
    let mut missing = Vec::new();
    let required = WORKFLOW_DOCS
        .iter()
        .find(|(owner, id, _)| *owner == template && *id == workflow)
        .map_or_default(|(_, _, text)| step_roles(text));
    for role in required {
        if !present.contains(&role) && !missing.iter().any(|known| known == &role) {
            missing.push(role.clone());
        }
        if let Some(dependency) = role_dependency(template, &role) {
            if !present.contains(dependency) && !missing.iter().any(|known| known == dependency) {
                missing.push(dependency.to_owned());
            }
        }
    }
    missing
}

fn conflict_path(repo: &Path, board: &Path, text: &str) -> String {
    let Some(inside) = text
        .rsplit_once(" already present (")
        .and_then(|(_, rest)| rest.strip_suffix(')'))
    else {
        return "config".to_owned();
    };
    let path = Path::new(inside);
    if let Ok(rel) = path.strip_prefix(repo) {
        return rel.to_string_lossy().replace('\\', "/");
    }
    if let Ok(rel) = path.strip_prefix(board) {
        return rel.to_string_lossy().replace('\\', "/");
    }
    "config".to_owned()
}

fn conflict_json(repo: &Path, board: &Path, text: &str) -> Value {
    let mut words = text.split_whitespace();
    let kind = words.next().unwrap_or("file");
    let name = words.next().unwrap_or("");
    json!({
        "kind": kind,
        "name": name,
        "path": conflict_path(repo, board, text),
    })
}
