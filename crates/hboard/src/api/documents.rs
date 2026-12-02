//! Owner routes for product documents.
//!
//! Canon selection is a later order. These routes file and read the
//! documents that order will inject.

use axum::{
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, StatusCode},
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
    engine.propose_document(Some(session_id), kind, text, &fields, record_id, false, key)
}

/// `GET /v1/documents` lists product documents for the selected project.
pub(super) async fn list_documents(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(refused) = gate(&state, &headers, peer.ip()) {
        return refused;
    }
    let kind = query.get("kind").map(String::as_str);
    match project_engine(&state, &query).list_documents(kind) {
        Ok(value) => Json(value).into_response(),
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
    match project_engine(&state, &query)
        .propose_document(None, kind, text, &fields, record_id, true, &key)
    {
        Ok(result) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "result": result })),
        )
            .into_response(),
        Err(error) => refused(&error),
    }
}
