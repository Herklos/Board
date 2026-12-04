//! Owner role text: `GET /v1/roles/{name}` and `PATCH /v1/roles/{name}`.
//!
//! Only the display `title` and `description` can be edited. Tools, reads, writes,
//! independence and teams are an access boundary: they change through the project
//! config and a restart, never through this route.

use std::{collections::BTreeMap, net::SocketAddr, path::Path, sync::Arc};

use axum::{
    extract::{ConnectInfo, Path as UrlPath, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use hboard_core::engine::machine::Engine;
use hboard_sqlite::settings::RoleTextOverride;
use serde_json::{json, Value};

use super::owner_info::role_view;
use super::server::{
    foreign_origin, gate, origin_ok, owner_auth, page_store_error, peer_allowed,
    source_not_allowed, ApiState, Owner,
};

/// Longest title, in characters.
pub(super) const TITLE_MAX: usize = 120;
/// Longest description, in characters. Matches the roles.yaml limit.
pub(super) const DESCRIPTION_MAX: usize = 400;

/// Fields that describe an access boundary. Every key but `title` and `description`
/// is refused with the same code; the list names the ones the tests pin.
#[cfg(test)]
const ACCESS_FIELDS: &[&str] = &["tools", "reads", "writes", "independent_of", "teams"];

/// A refused field value: the error code and the HTTP status.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct FieldError {
    pub code: &'static str,
    pub status: StatusCode,
}

const fn field_error(code: &'static str) -> FieldError {
    FieldError {
        code,
        status: StatusCode::UNPROCESSABLE_ENTITY,
    }
}

/// Check one body entry. `Ok(None)` removes the override, `Ok(Some(text))` sets it.
pub(super) fn validate_field(field: &str, value: &Value) -> Result<Option<String>, FieldError> {
    let max = match field {
        "title" => TITLE_MAX,
        "description" => DESCRIPTION_MAX,
        _ => return Err(field_error("role_field_not_editable")),
    };
    let text = match value {
        Value::Null => return Ok(None),
        Value::String(text) => text,
        Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_) => {
            return Err(field_error("role_field_type"))
        }
    };
    let trimmed = text.trim();
    if text.chars().count() > max || (field == "title" && trimmed.is_empty()) {
        return Err(field_error("role_field_length"));
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(field_error("role_field_invalid"));
    }
    Ok(Some(trimmed.to_owned()))
}

/// Saved overrides, or none when the settings database cannot be read.
pub(super) fn role_overrides(state: &ApiState) -> BTreeMap<String, RoleTextOverride> {
    state
        .settings_paths
        .data_dir()
        .and_then(|dir| hboard_sqlite::settings::read_role_overrides(Path::new(dir)).ok())
        .unwrap_or_default()
}

/// The engine whose config defines the role: the named project, else the first with it.
fn engine_for_role(state: &ApiState, name: &str, project: Option<&str>) -> Option<Arc<Engine>> {
    let has_role = |engine: &Arc<Engine>| engine.config.board.roles.roles.contains_key(name);
    match project {
        Some(project) => state
            .engines
            .iter()
            .find(|engine| engine.config.project == project && has_role(engine))
            .cloned(),
        None => state
            .engines
            .iter()
            .find(|engine| has_role(engine))
            .cloned(),
    }
}

fn effective_role(state: &ApiState, engine: &Engine, name: &str) -> Option<Value> {
    let overrides = role_overrides(state);
    let role = engine.config.board.roles.roles.get(name)?;
    let live = engine.store.list_sessions().map_or(0, |sessions| {
        sessions
            .iter()
            .filter(|session| session.role == name)
            .count()
    });
    let mut view = role_view(&engine.config.board, name, role, live, overrides.get(name));
    if let Some(object) = view.as_object_mut() {
        object.insert("editable_fields".into(), json!(["title", "description"]));
        object.insert("restart_required".into(), json!(false));
    }
    Some(view)
}

pub(super) async fn get_role(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    UrlPath(name): UrlPath<String>,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    let Some(engine) = engine_for_role(&state, &name, query.get("project").map(String::as_str))
    else {
        return role_not_found(&name);
    };
    match effective_role(&state, &engine, &name) {
        Some(view) => Json(view).into_response(),
        None => role_not_found(&name),
    }
}

fn role_not_found(name: &str) -> Response {
    error(StatusCode::NOT_FOUND, "role_not_found", Some(name))
}

fn error(status: StatusCode, code: &str, key: Option<&str>) -> Response {
    (
        status,
        Json(json!({"ok": false, "error": {"code": code, "key": key}})),
    )
        .into_response()
}

pub(super) async fn patch_role(
    State(state): State<Arc<ApiState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    UrlPath(name): UrlPath<String>,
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
    let Some(engine) = engine_for_role(&state, &name, None) else {
        return role_not_found(&name);
    };
    let Some(request_key) = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.trim().is_empty() && value.len() <= 128)
    else {
        return error(StatusCode::BAD_REQUEST, "bad_idempotency_key", None);
    };
    let body = match body {
        Ok(Json(body)) => body,
        Err(rejection) => return error(rejection.status(), "invalid_json", None),
    };
    let Some(object) = body.as_object().filter(|object| !object.is_empty()) else {
        return error(StatusCode::BAD_REQUEST, "invalid_role_object", None);
    };
    let mut changes = Vec::new();
    for (field, value) in object {
        match validate_field(field, value) {
            Ok(text) => changes.push((field.as_str(), text)),
            Err(refused) => return error(refused.status, refused.code, Some(field)),
        }
    }
    let Some(dir) = state.settings_paths.data_dir() else {
        return page_store_error();
    };
    let path = Path::new(dir).join("settings.db");
    let request_hash = crate::tokens::hash_token(request_key);
    let fingerprint = crate::tokens::hash_token(&format!("role:{name}:{body}"));
    let borrowed: Vec<(&str, Option<&str>)> = changes
        .iter()
        .map(|(field, text)| (*field, text.as_deref()))
        .collect();
    match hboard_sqlite::settings::apply_role_changes(
        &path,
        &actor,
        state.clock.now_epoch(),
        (&request_hash, &fingerprint),
        &name,
        &borrowed,
    ) {
        Ok(true) => {
            let role = effective_role(&state, &engine, &name);
            Json(json!({"ok": true, "restart_required": false, "role": role})).into_response()
        }
        Ok(false) => error(StatusCode::CONFLICT, "idempotency_conflict", None),
        Err(_) => page_store_error(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_fields_are_refused_by_name() {
        for field in ACCESS_FIELDS {
            assert_eq!(
                validate_field(field, &json!(["x"])),
                Err(field_error("role_field_not_editable"))
            );
        }
        assert_eq!(
            validate_field("name", &json!("x")),
            Err(field_error("role_field_not_editable"))
        );
    }

    #[test]
    fn text_is_trimmed_capped_and_typed() {
        assert_eq!(
            validate_field("title", &json!("  Builder ")),
            Ok(Some("Builder".into()))
        );
        assert_eq!(
            validate_field("description", &json!("")),
            Ok(Some(String::new()))
        );
        assert_eq!(validate_field("description", &Value::Null), Ok(None));
        assert_eq!(
            validate_field("title", &json!("   ")),
            Err(field_error("role_field_length"))
        );
        assert_eq!(
            validate_field("title", &json!("x".repeat(TITLE_MAX + 1))),
            Err(field_error("role_field_length"))
        );
        assert_eq!(
            validate_field("title", &json!("x".repeat(TITLE_MAX))).map(|v| v.is_some()),
            Ok(true)
        );
        assert_eq!(
            validate_field("description", &json!("é".repeat(DESCRIPTION_MAX))).map(|v| v.is_some()),
            Ok(true)
        );
        assert_eq!(
            validate_field("title", &json!(5)),
            Err(field_error("role_field_type"))
        );
        assert_eq!(
            validate_field("description", &json!(true)),
            Err(field_error("role_field_type"))
        );
        assert_eq!(
            validate_field("title", &json!("a\u{1b}[31m")),
            Err(field_error("role_field_invalid"))
        );
        assert_eq!(
            validate_field("description", &json!("line one\nline two\tok")).map(|v| v.is_some()),
            Ok(true)
        );
    }
}
