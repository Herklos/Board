//! Allow-listed metadata for the owner settings and about screens.

use std::{collections::HashMap, net::SocketAddr, path::Path, sync::Arc};

use axum::{
    extract::{ConnectInfo, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use hboard_core::config::daemon::ProjectConfig;
use serde_json::{json, Value};

use super::server::{gate, ApiState};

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
            json!({
                "name": name,
                "engine_adapter": "sqlite",
                "content_adapters": ["sqlite"],
                "config_dir": paths.config_dirs.get(name),
                "db_path": paths.databases.get(name),
            })
        })
        .collect();
    Json(json!({
        "editable": false,
        "listen": state.own_addr,
        "public_url": state.public_url,
        "listen_all_interfaces": state.listen_all_interfaces,
        "data_dir": paths.data_dir,
        "daemon_config": paths.daemon_config,
        "projects": projects,
        "versions": versions(),
    }))
    .into_response()
}
