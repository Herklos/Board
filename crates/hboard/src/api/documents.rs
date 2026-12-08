//! Product document and canon routes.

use axum::{
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    Json,
};
use hboard_core::engine::machine::{Engine, EngineError};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use super::{gate, origin_ok, ApiState, UiBody};

fn project_engine(state: &ApiState, query: &HashMap<String, String>) -> Arc<Engine> {
    state.resolve_query(query.get("project").map(String::as_str))
}

fn tool_status(code: &str) -> StatusCode {
    match code {
        "decision_immutable" | "document_busy" => StatusCode::CONFLICT,
        "not_found" | "not_product_kind" => StatusCode::NOT_FOUND,
        "too_large" => StatusCode::PAYLOAD_TOO_LARGE,
        _ => StatusCode::BAD_REQUEST,
    }
}

fn refused(error: &EngineError) -> Response {
    match error {
        EngineError::Tool(tool) => (
            tool_status(&tool.code),
            Json(json!({
                "ok": false,
                "error": { "code": tool.code, "rule": tool.rule, "next": tool.next }
            })),
        )
            .into_response(),
        EngineError::Store(store) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "ok": false,
                "error": {
                    "code": "store",
                    "rule": store.to_string(),
                    "next": "Check daemon logs."
                }
            })),
        )
            .into_response(),
    }
}

fn idempotency_key(headers: &HeaderMap) -> String {
    headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map_or_else(
            || format!("ui-document:{}", rand::random::<u64>()),
            ToString::to_string,
        )
}

/// `propose_document` from a role-token call. The agent still claims and submits.
pub(super) fn propose_from_call(
    engine: &Engine,
    session_id: &str,
    body: &Value,
    key: &str,
) -> Result<Value, EngineError> {
    let kind = body.get("kind").and_then(Value::as_str).unwrap_or("");
    let text = body.get("body").and_then(Value::as_str).unwrap_or("");
    let fields = body.get("fields").cloned().unwrap_or_else(|| json!({}));
    let record_id = body
        .get("record_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty());
    engine.propose_document_with_domains(
        Some(session_id),
        kind,
        text,
        &fields,
        record_id,
        false,
        key,
        body.get("domains"),
    )
}

/// `GET /v1/documents` lists product documents for the selected project.
pub(super) async fn list_documents(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    uri: Uri,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(refused) = gate(&state, &headers, peer.ip()) {
        return refused;
    }
    let kind = query.get("kind").map(String::as_str);
    let engine = project_engine(&state, &query);
    let domain = match super::domain_filter(&uri, &query, &engine) {
        Ok(domain) => domain,
        Err(response) => return *response,
    };
    let tag = match super::requested_tag(&uri, &query) {
        Ok(tag) => tag,
        Err(response) => return *response,
    };
    match engine.list_domain_documents(kind, domain, tag.as_deref()) {
        Ok(value) => Json(super::DomainsLast(&value)).into_response(),
        Err(error) => refused(&error),
    }
}

/// `GET /v1/documents/{id}` returns the approved body while a later edit is pending.
pub(super) async fn get_document(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
    Path(id): Path<String>,
) -> Response {
    if let Some(refused_response) = gate(&state, &headers, peer.ip()) {
        return refused_response;
    }
    match project_engine(&state, &query).get_document(&id) {
        Ok(value) => Json(value).into_response(),
        Err(error) => refused(&error),
    }
}

/// Owner-only preview of the exact memory revision staged for a pending gate.
pub(super) async fn approval_memory(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
    Path(id): Path<String>,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    let engine = project_engine(&state, &query);
    match engine.pending_memory_preview(&id) {
        Ok(Some(preview)) => Json(preview).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"ok": false, "error": {"code": "not_found"}})),
        )
            .into_response(),
        Err(error) => refused(&error),
    }
}

/// `GET /v1/documents/{id}/revisions` returns approved history and line diffs.
pub(super) async fn document_revisions(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
    Path(id): Path<String>,
) -> Response {
    if let Some(refused_response) = gate(&state, &headers, peer.ip()) {
        return refused_response;
    }
    match project_engine(&state, &query).document_revisions(&id) {
        Ok(value) => Json(value).into_response(),
        Err(error) => refused(&error),
    }
}

/// `POST /v1/documents` files an owner draft and leaves it for the critic.
pub(super) async fn post_document(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
    body: UiBody,
) -> Response {
    if let Some(refused_response) = gate(&state, &headers, peer.ip()) {
        return refused_response;
    }
    if !origin_ok(&state, &headers) {
        return super::foreign_origin();
    }
    let kind = body.json.get("kind").and_then(Value::as_str).unwrap_or("");
    let text = body.json.get("body").and_then(Value::as_str).unwrap_or("");
    let fields = body
        .json
        .get("fields")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let record_id = body
        .json
        .get("record_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty());
    let key = idempotency_key(&headers);
    match project_engine(&state, &query).propose_document_with_domains(
        None,
        kind,
        text,
        &fields,
        record_id,
        true,
        &key,
        body.json.get("domains"),
    ) {
        Ok(result) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "result": result })),
        )
            .into_response(),
        Err(error) => refused(&error),
    }
}

/// Canon preview accepts an owner credential or this project's builder token.
pub(super) async fn canon_preview(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let owner_refusal = gate(&state, &headers, peer.ip());
    let token_preview = owner_refusal.is_some();
    let engine = if let Some(refusal) = owner_refusal {
        if !super::peer_allowed(peer.ip()) {
            return refusal;
        }
        let Some(token) = headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
        else {
            return refusal;
        };
        let project = query.get("project").map(String::as_str);
        let header = headers
            .get("x-hboard-project")
            .and_then(|value| value.to_str().ok());
        if project
            .zip(header)
            .is_some_and(|(query, header)| query != header)
        {
            return refusal;
        }
        let engine = match state.resolve_header(project.or(header)) {
            Ok(engine) => engine,
            Err(error) => return error.into_response(),
        };
        match engine.authenticate(token) {
            Ok(agent)
                if agent.role == "builder"
                    && (agent.project.is_empty() || agent.project == engine.config.project)
                    && agent.memberships.as_ref().is_none_or(|memberships| {
                        memberships
                            .get(&engine.config.project)
                            .is_some_and(|role| role == "builder")
                    }) =>
            {
                engine
            }
            Err(error @ EngineError::Store(_)) => return refused(&error),
            Ok(_) | Err(EngineError::Tool(_)) => return refusal,
        }
    } else {
        match query.get("project") {
            Some(project) => match state.resolve_header(Some(project)) {
                Ok(engine) => engine,
                Err(error) => return error.into_response(),
            },
            None => project_engine(&state, &query),
        }
    };
    let Some(id) = query.get("task").filter(|id| !id.is_empty()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"ok": false, "error": {"code": "task_required", "rule": "The task query parameter is required.", "next": "Send the id of a task or epic."}})),
        ).into_response();
    };
    match engine.canon_preview(id) {
        Ok(mut value) => {
            if token_preview {
                if let Some(canon) = value.get_mut("canon") {
                    hboard_core::engine::machine::omit_memory(canon);
                }
            }
            Json(value).into_response()
        }
        Err(error) => refused(&error),
    }
}
