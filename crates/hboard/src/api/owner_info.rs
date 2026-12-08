//! Allow-listed metadata for the owner settings and about screens.

use std::{
    collections::{BTreeMap, HashMap},
    net::SocketAddr,
    path::Path,
    sync::Arc,
};

use axum::{
    extract::{ConnectInfo, Query, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use hboard_core::{
    config::daemon::{ProjectConfig, TIMING_KEYS},
    config::routing::{route_views, routed_adapter_names},
    engine::{
        clock::parse_epoch,
        machine::Engine,
        telemetry::{
            agent_intervals, hour_of, merge_intervals, Interval, TokenTotals, Uptime, UsageSummary,
        },
    },
    store::content::{capability_names, sqlite_content_capabilities},
    store::{Session, StoreError},
};
use hboard_sqlite::settings::RoleTextOverride;
use serde::Serialize;
use serde_json::{json, Value};

use crate::JsonField;

use super::server::{gate, page_store_error, ApiState};

/// Settings paths captured at startup. Project paths outside the data directory are omitted.
#[derive(Debug, Default)]
pub struct SettingsPaths {
    running_timing: BTreeMap<&'static str, i64>,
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
            running_timing: BTreeMap::new(),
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

    /// Capture the effective timing configuration used by the running daemon.
    #[must_use]
    pub fn with_running_config(
        mut self,
        config: &hboard_core::config::daemon::DaemonConfig,
    ) -> Self {
        self.running_timing = TIMING_KEYS
            .iter()
            .map(|key| (key.name, (key.read)(config)))
            .collect();
        self
    }

    pub(in crate::api) fn daemon_config(&self) -> Option<&Path> {
        self.daemon_config.as_deref().map(Path::new)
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
    let timing_result = timing_settings(paths, &state.daemon_config);
    let timing_error = timing_result.is_err();
    let timing = timing_result.unwrap_or_else(|_| {
        timing_settings_from_overrides(paths, &state.daemon_config, &BTreeMap::new())
    });
    let projects: Vec<_> = state
        .engines
        .iter()
        .map(|engine| {
            let name = &engine.config.project;
            let (engine_adapter, content_adapters, content_routing) =
                project_routing(&state.daemon_config, name);
            let mut view = json!({
                "name": name,
                "engine_adapter": engine_adapter,
                "content_adapters": content_adapters,
                "content_routing": content_routing,
                "config_dir": paths.config_dirs.get(name),
                "db_path": paths.databases.get(name),
            });
            if let Some(project) = state
                .daemon_config
                .projects
                .iter()
                .find(|p| p.name == *name)
            {
                if let Some(object) = view
                    .as_object_mut()
                    .filter(|_| !project.inherits.is_empty())
                {
                    object.insert("inherits".into(), json!(project.inherits));
                }
            }
            let inherited_by = state.daemon_config.inherited_by(name, None);
            if let Some(object) = view.as_object_mut().filter(|_| !inherited_by.is_empty()) {
                object.insert("inherited_by".into(), json!(inherited_by));
            }
            view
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
        "daemon_address": super::server::daemon_address::view(&state),
        "projects": projects,
        "roles_library": roles_library(&state),
        "backup": backup,
        "timing": timing,
        "timing_error": timing_error.then_some("settings.db could not be read; showing daemon.yaml timing values"),
        "versions": versions(),
    }))
    .into_response()
}

fn timing_settings(
    paths: &SettingsPaths,
    config: &hboard_core::config::daemon::DaemonConfig,
) -> Result<BTreeMap<&'static str, Value>, StoreError> {
    let overrides = paths.data_dir().map_or_else(
        || Ok(BTreeMap::new()),
        |dir| hboard_sqlite::settings::read_saved_overrides(Path::new(dir)),
    )?;
    Ok(timing_settings_from_overrides(paths, config, &overrides))
}

fn timing_settings_from_overrides(
    paths: &SettingsPaths,
    config: &hboard_core::config::daemon::DaemonConfig,
    overrides: &BTreeMap<String, i64>,
) -> BTreeMap<&'static str, Value> {
    let mut explicit = serde_yaml::Mapping::new();
    if let Some(path) = &paths.daemon_config {
        if let Ok(text) = std::fs::read_to_string(path) {
            explicit = serde_yaml::from_str(&text).unwrap_or_default();
        }
    }
    TIMING_KEYS
        .iter()
        .map(|key| {
            let (value, source) = if let Some(&value) = overrides.get(key.name) {
                (value, "app")
            } else {
                let source = if explicit.contains_key(key.name) {
                    "file"
                } else {
                    "default"
                };
                ((key.read)(config), source)
            };
            let running_value = paths
                .running_timing
                .get(key.name)
                .copied()
                .unwrap_or_else(|| (key.read)(config));
            (
                key.name,
                json!({
                    "value": value,
                    "source": source,
                    "editable": true,
                    "min": 1,
                    "max": key.max,
                    "unit": key.unit,
                    "running_value": running_value,
                    "restart_required": value != running_value,
                }),
            )
        })
        .collect()
}

#[cfg(test)]
mod timing_tests {
    use super::*;
    use hboard_core::config::daemon::DaemonConfig;

    fn test_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("hboard-{label}-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn get_settings_shows_source_for_each_key() {
        let dir = test_dir("timing-sources");
        let path = dir.join("daemon.yaml");
        std::fs::write(&path, "lease_build_minutes: 120\n").unwrap();
        let config = DaemonConfig::load(&path).unwrap();
        let paths = SettingsPaths::new(&dir, &[]);
        let view = timing_settings(&paths, &config).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(view.len(), TIMING_KEYS.len());
        for key in TIMING_KEYS {
            let entry = view.get(key.name);
            assert_eq!(
                entry
                    .and_then(|entry| entry.get("value"))
                    .and_then(Value::as_i64),
                Some((key.read)(&config))
            );
            let source = if key.name == "lease_build_minutes" {
                "file"
            } else {
                "default"
            };
            assert_eq!(
                entry
                    .and_then(|entry| entry.get("source"))
                    .and_then(Value::as_str),
                Some(source)
            );
        }
    }

    #[test]
    fn timing_settings_do_not_expose_secrets_or_paths() {
        let dir = test_dir("timing-redaction");
        let path = dir.join("daemon.yaml");
        std::fs::write(&path, "token_store: /outside/secret-sentinel\n").unwrap();
        let config = DaemonConfig::load(&path).unwrap();
        let view = timing_settings(&SettingsPaths::new(&dir, &[]), &config).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let body = serde_json::to_string(&view).unwrap();
        for forbidden in ["token_store", "/outside", "secret-sentinel", "daemon.yaml"] {
            assert!(!body.contains(forbidden));
        }
    }
}

fn roles_library(state: &ApiState) -> Value {
    let Some(directory) = &state.daemon_config.roles_library else {
        return Value::Null;
    };
    let path = directory.canonicalize().ok().filter(|path| {
        state
            .settings_paths
            .data_dir()
            .is_some_and(|root| path.starts_with(root))
    });
    let mut roles = std::fs::read_to_string(directory.join("roles.yaml"))
        .ok()
        .and_then(|text| {
            serde_yaml::from_str::<hboard_core::config::workflows::RolesFile>(&text).ok()
        })
        .map_or_else(Vec::new, |file| file.roles.into_keys().collect::<Vec<_>>());
    roles.sort_unstable();
    json!({ "path": path, "roles": roles })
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
    let overrides = super::roles::role_overrides(&state);
    match agent_directory(&engine, state.clock.now_epoch(), true, &overrides) {
        Ok(mut directory) => {
            state
                .runner_metadata
                .annotate(directory.project, &mut directory.roles);
            Json(directory).into_response()
        }
        Err(_) => page_store_error(),
    }
}

pub(super) async fn agents_all(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    if let Some(response) = gate(&state, &headers, peer.ip()) {
        return response;
    }
    let now = state.clock.now_epoch();
    let overrides = super::roles::role_overrides(&state);
    let mut identities = BTreeMap::<String, AllIdentity>::new();
    for engine in &state.engines {
        let Ok(directory) = agent_directory(engine, now, false, &overrides) else {
            return page_store_error();
        };
        for row in directory.identities {
            identities.entry(row.id).or_default().add(
                row.live_session_count,
                row.projects,
                row.machines,
                (row.intervals, row.usage_summary, row.token_totals),
            );
        }
    }
    let rows: Vec<_> = identities
        .into_iter()
        .map(|(id, row)| {
            let skill_usage =
                group_skill_usage(row.projects.iter().flat_map(|project| &project.sessions));
            let mut identity = json!({
                "id": id,
                "machines": row.machines.into_values().collect::<Vec<_>>(),
                "projects": row.projects,
                "total_live_sessions": row.total_live_sessions,
                "usage": row.usage.to_json(),
                "uptime": Uptime::from_intervals(
                    &merge_intervals(row.intervals, now, None),
                    now,
                )
                .to_json(),
            });
            if let (Some(tokens), Some(object)) = (row.tokens.to_json(), identity.as_object_mut()) {
                object.insert("tokens".into(), tokens);
            }
            if let Some(object) = identity.as_object_mut().filter(|_| !skill_usage.is_empty()) {
                object.insert("usage_by_skill".into(), json!(skill_usage));
            }
            identity
        })
        .collect();
    Json(json!({ "identities": rows })).into_response()
}

#[derive(Default)]
struct AllIdentity {
    machines: BTreeMap<String, Value>,
    projects: Vec<AgentProject>,
    total_live_sessions: usize,
    intervals: Vec<Interval>,
    usage: UsageSummary,
    tokens: TokenTotals,
}

impl AllIdentity {
    fn add(
        &mut self,
        count: usize,
        projects: [AgentProject; 1],
        [machine]: [Value; 1],
        (intervals, usage, tokens): (Vec<Interval>, UsageSummary, TokenTotals),
    ) {
        self.total_live_sessions += count;
        self.intervals.extend(intervals);
        self.usage.merge(&usage);
        self.tokens.add(tokens.input, tokens.output);
        self.projects.extend(projects);
        let name = machine.json_field("name").as_str().unwrap_or_default();
        let existing = self
            .machines
            .entry(name.to_owned())
            .or_insert_with(|| machine.clone());
        for key in ["os", "arch", "harness_version"] {
            if existing.get(key).is_none() {
                if let (Some(value), Some(object)) = (machine.get(key), existing.as_object_mut()) {
                    object.insert(key.into(), value.clone());
                }
            }
        }
        for key in ["created_at", "last_seen_at", "revoked_at"] {
            let current = existing.json_field(key).as_str();
            let incoming = machine.json_field(key).as_str();
            let value = match key {
                "created_at" => current.min(incoming),
                "last_seen_at" => current.max(incoming),
                _ if current.is_some() && incoming.is_some() => current.max(incoming),
                _ => None,
            };
            let value = json!(value);
            if let Some(object) = existing.as_object_mut() {
                object.insert(key.into(), value);
            }
        }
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

// These fields follow the original JSON map order on the wire.
#[derive(Serialize)]
struct AgentDirectory<'a> {
    identities: Vec<AgentIdentity>,
    project: &'a str,
    quiet_after_secs: i64,
    roles: Vec<Value>,
}

#[derive(Serialize)]
struct AgentIdentity {
    id: String,
    live_session_count: usize,
    machines: [Value; 1],
    projects: [AgentProject; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    tokens: Option<Value>,
    uptime: Value,
    usage: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    usage_by_skill: Vec<SkillUsage>,
    #[serde(skip)]
    intervals: Vec<Interval>,
    #[serde(skip)]
    usage_summary: UsageSummary,
    #[serde(skip)]
    token_totals: TokenTotals,
}

#[derive(Serialize)]
struct SkillUsage {
    skill: Option<hboard_core::store::SessionSkill>,
    calls: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    tokens: Option<Value>,
}

#[derive(Serialize)]
struct AgentProject {
    project: String,
    role: String,
    sessions: Vec<AgentSession>,
    unknown_role: bool,
    allowed_domains: Vec<String>,
}

#[derive(Serialize)]
struct AgentSession {
    harness: String,
    health: &'static str,
    id: String,
    last_seen_at: String,
    #[serde(rename = "loop")]
    work_loop: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_adapter: Option<hboard_core::engine::session_adapter::SessionAdapter>,
    machine: String,
    model: String,
    model_family: String,
    started_at: String,
    // WO-37 additions follow the original keys, so older readers see the same prefix.
    calls: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    tokens: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    os: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    arch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    harness_version: Option<String>,
    domains: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skill: Option<hboard_core::store::SessionSkill>,
}

fn group_skill_usage<'a>(sessions: impl IntoIterator<Item = &'a AgentSession>) -> Vec<SkillUsage> {
    let mut groups = BTreeMap::<_, (i64, TokenTotals)>::new();
    for session in sessions {
        let (calls, totals) = groups.entry(session.skill.as_ref()).or_default();
        *calls = calls.saturating_add(session.calls);
        if let Some(tokens) = &session.tokens {
            totals.add(tokens["input"].as_i64(), tokens["output"].as_i64());
        }
    }
    if groups.keys().all(Option::is_none) {
        return Vec::new();
    }
    groups
        .into_iter()
        .map(|(skill, (calls, tokens))| SkillUsage {
            skill: skill.cloned(),
            calls,
            tokens: tokens.to_json(),
        })
        .collect()
}

fn agent_directory<'a>(
    engine: &'a Engine,
    now: i64,
    include_adapter: bool,
    overrides: &BTreeMap<String, RoleTextOverride>,
) -> Result<AgentDirectory<'a>, StoreError> {
    let board = &engine.config.board;
    let project = &engine.config.project;
    // Advisory: bring presence up to date; a failure leaves the history as stored.
    let _ = engine.presence_sync();
    let presence = engine.store.list_presence().unwrap_or_default();
    // Counts noted since the last sweep are written first so the figures are current.
    let _ = engine.flush_usage();
    let telemetry: HashMap<_, _> = engine
        .store
        .list_session_telemetry()
        .unwrap_or_default()
        .into_iter()
        .map(|row| (row.session_id.clone(), row))
        .collect();
    let usage_rows = engine
        .store
        .list_usage_hours(&hour_of(now.saturating_sub(167 * 3600)))
        .unwrap_or_default();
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
        let mut token_totals = TokenTotals::default();
        let owned = sessions_by_identity.remove(&agent.id).unwrap_or_default();
        let host = latest_host(&owned, &telemetry);
        let sessions: Vec<_> = owned
            .into_iter()
            .filter(|session| agent.revoked_at.is_none() && session.role == agent.role)
            .map(|session| {
                let domains = engine.store.session_domains(&session.id)?;
                let reported = telemetry.get(&session.id).cloned().unwrap_or_default();
                token_totals.add(reported.tokens_input, reported.tokens_output);
                let session_tokens = TokenTotals {
                    input: reported.tokens_input,
                    output: reported.tokens_output,
                };
                Ok(AgentSession {
                    calls: reported.calls,
                    tokens: session_tokens.to_json(),
                    os: reported.os,
                    arch: reported.arch,
                    harness_version: reported.harness_version,
                    health: session_status(&session, now, inactivity_secs),
                    work_loop: session_loop(engine, &session.id),
                    session_adapter: include_adapter.then(|| session.adapter()),
                    harness: session.harness,
                    id: session.id,
                    last_seen_at: session.last_call_at,
                    machine: session.machine,
                    model: session.model,
                    model_family: session.model_family,
                    started_at: session.joined_at,
                    domains,
                    skill: session.skill,
                })
            })
            .collect::<Result<_, StoreError>>()?;
        let count = sessions.len();
        *session_counts.entry(agent.role.clone()).or_insert(0) += count;
        let revoked = agent
            .revoked_at
            .as_deref()
            .map(parse_epoch)
            .filter(|epoch| *epoch > 0);
        let intervals = agent_intervals(&presence, &agent.id, now, revoked);
        let usage_summary = UsageSummary::from_rows(&usage_rows, &agent.id, now);
        let machine = machine_view(&agent, host);
        let allowed_domains = engine.store.agent_domains(&agent.id)?;
        identities.push(AgentIdentity {
            uptime: Uptime::from_intervals(&intervals, now).to_json(),
            intervals,
            usage: usage_summary.to_json(),
            usage_by_skill: group_skill_usage(&sessions),
            usage_summary,
            tokens: token_totals.to_json(),
            token_totals,
            id: agent.id,
            live_session_count: count,
            machines: [machine],
            projects: [AgentProject {
                project: project.clone(),
                unknown_role: !board.roles.roles.contains_key(&agent.role),
                allowed_domains,
                role: agent.role,
                sessions,
            }],
        });
    }

    let roles = role_views(board, &session_counts, overrides);
    Ok(AgentDirectory {
        project,
        quiet_after_secs: inactivity_secs / 2,
        roles,
        identities,
    })
}

/// Role entries of the agent directory, sorted by name, with owner text applied.
fn role_views(
    board: &hboard_core::config::workflows::BoardConfig,
    session_counts: &HashMap<String, usize>,
    overrides: &BTreeMap<String, RoleTextOverride>,
) -> Vec<Value> {
    let mut role_names: Vec<_> = board.roles.roles.iter().collect();
    role_names.sort_unstable_by_key(|(name, _)| *name);
    role_names
        .into_iter()
        .map(|(name, role)| {
            let count = session_counts.get(name).copied().unwrap_or_default();
            role_view(board, name, role, count, overrides.get(name))
        })
        .collect()
}

/// One role as the owner sees it. The access boundary comes from the project config;
/// only `title` and `description` may come from an owner override, and `sources` says which.
pub(super) fn role_view(
    board: &hboard_core::config::workflows::BoardConfig,
    name: &str,
    role: &hboard_core::config::workflows::Role,
    live_session_count: usize,
    text: Option<&RoleTextOverride>,
) -> Value {
    let mut teams: Vec<_> = board
        .teams
        .teams
        .iter()
        .filter(|(_, team)| team.roles.iter().any(|role| role == name))
        .map(|(name, _)| name)
        .collect();
    teams.sort_unstable();
    let title_override = text.and_then(|text| text.title.as_deref());
    let description_override = text.and_then(|text| text.description.as_deref());
    let title = title_override.unwrap_or_else(|| role.title.as_deref().unwrap_or(name));
    let description = description_override.or(role.description.as_deref());
    let source = |overridden: bool| if overridden { "override" } else { "config" };
    json!({
        "name": name,
        "title": title,
        "description": description,
        "class": hboard_core::config::workflows::role_class(role),
        "tools": role.tools,
        "reads": role.reads,
        "writes": role.writes,
        "independent_of": role.independent_of,
        "teams": teams,
        "live_session_count": live_session_count,
        "health": {
            "missing_description": description.is_none_or(|text| text.trim().is_empty()),
            "no_live_session": live_session_count == 0,
        },
        "sources": {
            "title": source(title_override.is_some()),
            "description": source(description_override.is_some()),
        },
    })
}

#[cfg(test)]
#[test]
fn role_view_serializes_configured_and_absent_classes() {
    use hboard_core::config::workflows::{BoardConfig, Role};

    for (yaml, expected) in [
        ("skill: build", Value::Null),
        ("skill: build\nclass: executor", json!("executor")),
    ] {
        let role: Role = serde_yaml::from_str(yaml).unwrap();
        let view = role_view(&BoardConfig::default(), "builder", &role, 0, None);
        assert_eq!(view.get("class"), Some(&expected));
        assert_eq!(view.get("name").and_then(Value::as_str), Some("builder"));
    }
}

type HostFields = [Option<String>; 3];

/// The newest host details any session of the agent reported, field by field.
/// Sessions arrive oldest first, so a later report wins and a missing one never erases.
fn latest_host(
    sessions: &[Session],
    telemetry: &HashMap<String, hboard_core::store::telemetry::SessionTelemetry>,
) -> HostFields {
    let mut host: HostFields = [None, None, None];
    for row in sessions
        .iter()
        .filter_map(|session| telemetry.get(&session.id))
    {
        for (slot, value) in host
            .iter_mut()
            .zip([&row.os, &row.arch, &row.harness_version])
        {
            if value.is_some() {
                slot.clone_from(value);
            }
        }
    }
    host
}

fn machine_view(agent: &hboard_core::store::Agent, host: HostFields) -> Value {
    let mut machine = json!({
        "name": agent.machine,
        "created_at": agent.created_at,
        "last_seen_at": agent.last_seen_at,
        "revoked_at": agent.revoked_at,
    });
    if let Some(object) = machine.as_object_mut() {
        for (key, value) in ["os", "arch", "harness_version"].into_iter().zip(host) {
            if let Some(value) = value {
                object.insert(key.into(), json!(value));
            }
        }
    }
    machine
}
