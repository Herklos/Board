use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use hboard_core::engine::eligibility::runner_candidates;
use hboard_core::engine::machine::{Engine, EngineError};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::ApiState;

#[derive(Deserialize)]
pub(super) struct QueueQuery {
    project: String,
    role: String,
    team: String,
    domains: Option<String>,
    // The existing cap is per session ID; a fresh session has no leases
    // regardless of the advertised harness.
    #[serde(rename = "harness")]
    _harness: Option<String>,
    model_family: Option<String>,
    wait: Option<u64>,
    since: Option<String>,
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

pub(super) fn has_runner_bearer(headers: &HeaderMap) -> bool {
    bearer(headers).is_some_and(|token| token.starts_with("hb-runner-"))
}

fn refusal(status: StatusCode, code: &str, rule: &str) -> Response {
    (
        status,
        Json(json!({"ok": false, "error": {"code": code, "rule": rule}})),
    )
        .into_response()
}

pub(super) fn scope_error() -> Response {
    refusal(
        StatusCode::FORBIDDEN,
        "runner_scope",
        "Runner tokens can only read the runner queue.",
    )
}

fn snapshot(
    engine: &Engine,
    hash: &str,
    query: &QueueQuery,
    agent_hash: Option<&str>,
) -> Result<(usize, String), Box<Response>> {
    let bad_token = || {
        refusal(
            StatusCode::UNAUTHORIZED,
            "bad_token",
            "The token is not recognized.",
        )
    };
    let store_error = || {
        refusal(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store",
            "The queue could not be read.",
        )
    };
    let agent = engine
        .store
        .get_agent_by_token_hash(hash)
        .map_err(|_error| store_error())?
        .ok_or_else(bad_token)?;
    if agent.role != "runner" {
        return Err(scope_error().into());
    }
    if agent.project != engine.config.project {
        return Err(bad_token().into());
    }
    let domains = crate::tokens::domain_names(query.domains.as_slice());
    let authority = engine
        .store
        .agent_domains(&agent.id)
        .map_err(|_error| store_error())?;
    if domains.iter().any(|name| !authority.contains(name)) {
        return Err(refusal(
            StatusCode::FORBIDDEN,
            "domain_not_held",
            "The token does not hold every requested domain.",
        )
        .into());
    }
    if let Some(agent_hash) = agent_hash {
        let refuse = || {
            refusal(
                StatusCode::FORBIDDEN,
                "agent_scope_refused",
                "The agent credential does not authorize the requested role and domains.",
            )
        };
        let agent = engine
            .store
            .get_agent_by_token_hash(agent_hash)
            .map_err(|_error| store_error())?
            .filter(|agent| {
                agent.role == query.role
                    && agent.project == engine.config.project
                    && agent.role != "runner"
            })
            .ok_or_else(refuse)?;
        let allowed = engine
            .store
            .agent_domains(&agent.id)
            .map_err(|_error| store_error())?;
        if domains.is_empty() || domains.iter().any(|name| !allowed.contains(name)) {
            return Err(refuse().into());
        }
    }
    let mut ids = runner_candidates(
        engine,
        &query.role,
        &query.team,
        &domains,
        query.model_family.as_deref(),
    )
    .map_err(|error| match error {
        EngineError::Tool(error) => refusal(StatusCode::BAD_REQUEST, &error.code, &error.rule),
        EngineError::Store(_) => store_error(),
    })?;
    ids.sort_unstable();
    let mut version = Sha256::new();
    version.update(hash);
    for id in &ids {
        version.update(id.len().to_le_bytes());
        version.update(id);
    }
    Ok((ids.len(), hex::encode(version.finalize())))
}

pub(super) async fn queue(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    query: Result<Query<QueueQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let Ok(Query(query)) = query else {
        return refusal(
            StatusCode::BAD_REQUEST,
            "bad_queue_query",
            "Invalid runner queue query.",
        );
    };
    let Some(token) = bearer(&headers) else {
        return refusal(
            StatusCode::UNAUTHORIZED,
            "bad_token",
            "A runner token is required.",
        );
    };
    let hash = crate::tokens::hash_token(token);
    let agent_hash = headers
        .get("x-hboard-agent-scope-token")
        .map(|header| crate::tokens::hash_token(header.to_str().unwrap_or_default()));
    let Some(engine) = state
        .engines
        .iter()
        .find(|e| e.config.project == query.project)
    else {
        return refusal(
            StatusCode::UNAUTHORIZED,
            "bad_token",
            "The token is not recognized.",
        );
    };
    let wait = query.wait.unwrap_or(0).min(60);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(wait);
    let mut permit = None;
    let mut observed = false;
    loop {
        let wake = state.work_wake.notified();
        let (count, version) = match snapshot(engine, &hash, &query, agent_hash.as_deref()) {
            Ok(snapshot) => snapshot,
            Err(error) => return *error,
        };
        if !observed {
            state
                .runner_metadata
                .observe(engine, &query.role, &headers, wait);
            observed = true;
        }
        let now = tokio::time::Instant::now();
        if query.since.as_deref() != Some(version.as_str())
            || now >= deadline
            || state.stopping.load(std::sync::atomic::Ordering::Relaxed)
        {
            let body = if agent_hash.is_some() {
                json!({"count": count, "version": version, "agent_scope_checked": true})
            } else {
                json!({"count": count, "version": version})
            };
            return Json(body).into_response();
        }
        if permit.is_none() {
            let Ok(slot) = state.runner_waits.try_acquire() else {
                return refusal(
                    StatusCode::TOO_MANY_REQUESTS,
                    "runner_wait_limit",
                    "Too many runner queue waits.",
                );
            };
            permit = Some(slot);
        }
        tokio::select! {
            () = wake => {}
            () = tokio::time::sleep_until(deadline.min(now + Duration::from_secs(1))) => {}
        }
    }
}
