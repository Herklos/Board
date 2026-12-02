//! Allow-listed metadata for the owner settings and about screens.

use std::{collections::HashMap, net::SocketAddr, path::Path, sync::Arc};

use axum::{
    extract::{ConnectInfo, Query, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use hboard_core::{
    config::daemon::ProjectConfig,
    config::routing::{route_views, routed_adapter_names},
    engine::{clock::parse_epoch, machine::Engine},
    store::content::{capability_names, sqlite_content_capabilities},
    store::{Session, StoreError},
};
use serde_json::{json, Value};

use super::server::{gate, page_store_error, ApiState};

/// Settings paths captured at startup. Project paths outside the data directory are omitted.
#[derive(Debug, Default)]
pub struct SettingsPaths {
    data_dir: Option<String>,
    daemon_config: Option<String>,
    config_dirs: HashMap<String, String>,
    databases: HashMap<String, String>,
}

impl SettingsPaths {
    /// Capture canonical paths confined to the daemon's data directory.
    #[must_use]
    pub fn new(data_dir: &Path, projects: &[ProjectConfig]) -> Self {
        let Ok(root) = data_dir.canonicalize() else {
            return Self::default();
        };
        let within_root = |path: &Path| {
            let path = path.canonicalize().ok()?;
            path.starts_with(&root)
                .then(|| path.to_string_lossy().into_owned())
        };
        Self {
            data_dir: Some(root.to_string_lossy().into_owned()),
            daemon_config: within_root(&data_dir.join("daemon.yaml")),
            config_dirs: projects
                .iter()
                .filter_map(|p| Some((p.name.clone(), within_root(&crate::config_dir_of(p))?)))
                .collect(),
            databases: projects
                .iter()
                .filter_map(|p| Some((p.name.clone(), within_root(Path::new(&p.db_path))?)))
                .collect(),
        }
    }

    /// Canonical data directory, when it could be resolved.
    #[must_use]
    pub fn data_dir(&self) -> Option<&str> {
        self.data_dir.as_deref()
    }
}

fn versions() -> Value {
    json!({
        "binary_version": env!("CARGO_PKG_VERSION"),
        "commit": env!("HB_GIT_SHA"),
        "schema_version": hboard_sqlite::SCHEMA_VERSION,
    })
}

pub(super) async fn about(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    Json(json!({
        "versions": versions(),
        "started_at": state.started_at,
        "app_source": state.app.source,
    }))
    .into_response()
}

pub(super) async fn settings(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    let paths = &state.settings_paths;
    let projects: Vec<_> = state
        .engines
        .iter()
        .map(|engine| {
            let name = &engine.config.project;
            let (engine_adapter, content_adapters, content_routing) =
                project_routing(&state.daemon_config, name);
            json!({
                "name": name,
                "engine_adapter": engine_adapter,
                "content_adapters": content_adapters,
                "content_routing": content_routing,
                "config_dir": paths.config_dirs.get(name),
                "db_path": paths.databases.get(name),
            })
        })
        .collect();
    let backup = match paths.data_dir() {
        Some(dir) => crate::mirror::backup_settings(
            Path::new(dir),
            &state.daemon_config.backup,
            state.clock.now_epoch(),
        ),
        None => crate::mirror::backup_settings(
            Path::new(""),
            &state.daemon_config.backup,
            state.clock.now_epoch(),
        ),
    };
    Json(json!({
        "editable": false,
        "listen": state.own_addr,
        "public_url": state.public_url,
        "listen_all_interfaces": state.listen_all_interfaces,
        "data_dir": paths.data_dir,
        "daemon_config": paths.daemon_config,
        "projects": projects,
        "backup": backup,
        "versions": versions(),
    }))
    .into_response()
}

fn project_routing(
    cfg: &hboard_core::config::DaemonConfig,
    name: &str,
) -> (String, Vec<String>, Vec<Value>) {
    if let Some(project) = cfg.projects.iter().find(|project| project.name == name) {
        let routing = route_views(project, cfg)
            .into_iter()
            .map(|view| {
                json!({
                    "group": view.group,
                    "adapter": view.adapter,
                    "capabilities": view.capabilities,
                })
            })
            .collect();
        return (
            project.adapter.clone(),
            routed_adapter_names(project, cfg),
            routing,
        );
    }
    let capabilities = capability_names(sqlite_content_capabilities());
    (
        "sqlite".into(),
        vec!["sqlite".into()],
        vec![json!({
            "group": "default",
            "adapter": "sqlite",
            "capabilities": capabilities,
        })],
    )
}

pub(super) async fn agents(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    let engine = state.resolve_query(query.get("project").map(String::as_str));
    match agent_directory(&engine, state.clock.now_epoch()) {
        Ok(directory) => Json(directory).into_response(),
        Err(_) => page_store_error(),
    }
}

fn session_status(session: &Session, now: i64, inactivity_secs: i64) -> &'static str {
    let elapsed = now.saturating_sub(parse_epoch(&session.last_call_at));
    if elapsed >= inactivity_secs {
        "at_risk"
    } else if elapsed > inactivity_secs / 2 {
        "quiet"
    } else {
        "active"
    }
}

fn session_loop(engine: &Engine, session_id: &str) -> Value {
    let row = engine.store.get_session_loop(session_id).ok().flatten();
    let tasks = engine.store.session_submit_count(session_id).unwrap_or(0);
    json!({
        "state": row.as_ref().map_or("working", |item| item.state.as_str()),
        "reason": row.as_ref().map_or("", |item| item.reason.as_str()),
        "tasks": tasks,
        "continues": row.as_ref().map_or(0, |item| item.continues_without_progress),
        "idle_used_secs": row.as_ref().map_or(0, |item| item.idle_used_secs),
    })
}

fn agent_directory(engine: &Engine, now: i64) -> Result<Value, StoreError> {
    let board = &engine.config.board;
    let project = &engine.config.project;
    let inactivity_secs = engine.config.lease.inactivity_secs.max(1);
    let mut sessions_by_identity: HashMap<_, Vec<_>> = HashMap::new();
    for session in engine.store.list_sessions()? {
        sessions_by_identity
            .entry(session.agent_id.clone())
            .or_default()
            .push(session);
    }

    let mut session_counts = HashMap::new();
    let mut identities = Vec::new();
    for agent in engine.store.list_agents_with_revoked()? {
        let sessions: Vec<_> = sessions_by_identity
            .remove(&agent.id)
            .unwrap_or_default()
            .into_iter()
            .filter(|session| agent.revoked_at.is_none() && session.role == agent.role)
            .map(|session| {
                json!({
                    "id": session.id,
                    "harness": session.harness,
                    "model": session.model,
                    "model_family": session.model_family,
                    "machine": session.machine,
                    "started_at": session.joined_at,
                    "last_seen_at": session.last_call_at,
                    "health": session_status(&session, now, inactivity_secs),
                    "loop": session_loop(engine, &session.id),
                })
            })
            .collect();
        let count = sessions.len();
        *session_counts.entry(agent.role.clone()).or_insert(0) += count;
        identities.push(json!({
            "id": agent.id,
            "live_session_count": count,
            "machines": [{
                "name": agent.machine,
                "created_at": agent.created_at,
                "last_seen_at": agent.last_seen_at,
                "revoked_at": agent.revoked_at,
            }],
            "projects": [{
                "project": project,
                "role": agent.role,
                "unknown_role": !board.roles.roles.contains_key(&agent.role),
                "sessions": sessions,
            }],
        }));
    }

    let mut role_names: Vec<_> = board.roles.roles.iter().collect();
    role_names.sort_unstable_by_key(|(name, _)| *name);
    let roles: Vec<_> = role_names.into_iter().map(|(name, role)| {
        let mut teams: Vec<_> = board.teams.teams.iter()
            .filter(|(_, team)| team.roles.contains(name))
            .map(|(name, _)| name)
            .collect();
        teams.sort_unstable();
        let count = session_counts.get(name).copied().unwrap_or_default();
        json!({
            "name": name,
            "title": role.title.as_ref().unwrap_or(name),
            "description": role.description,
            "tools": role.tools,
            "reads": role.reads,
            "writes": role.writes,
            "independent_of": role.independent_of,
            "teams": teams,
            "live_session_count": count,
            "health": {
                "missing_description": role.description.as_deref().is_none_or(|text| text.trim().is_empty()),
                "no_live_session": count == 0,
            },
        })
    }).collect();
    Ok(json!({
        "project": project,
        "quiet_after_secs": inactivity_secs / 2,
        "roles": roles,
        "identities": identities,
    }))
}
