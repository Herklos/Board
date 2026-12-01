//! hboard: the daemon binary crate. Thin glue over hboard-core, hboard-sqlite, hboard-mcp.

pub mod api;
pub mod app;
pub mod cli;
pub mod doctor;
pub mod export;
pub mod log;
pub mod store;
pub mod tokens;
pub mod up;
pub mod web;

/// H11: full version string, `<semver> (<git sha>[-dirty], schema <n>)`.
/// The parts come from build.rs (git sha, schema parsed from hboard-sqlite).
pub const VERSION_STRING: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " (",
    env!("HB_GIT_SHA"),
    env!("HB_GIT_DIRTY"),
    ", schema ",
    env!("HB_SCHEMA"),
    ")"
);

use hboard_core::config::daemon::ProjectConfig;
use hboard_core::config::validator::{validate, Problem};
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::SharedClock;
use hboard_core::engine::machine::{Engine, EngineConfig, FamilyMap};
use hboard_core::store::Store;
use std::path::PathBuf;
use std::sync::Arc;

/// Config load/validation failure; Display prints one `file:line: message`
/// per problem (D1).
#[derive(Debug)]
pub struct ConfigError(pub Vec<Problem>);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for p in &self.0 {
            writeln!(f, "{}:{}: {}", p.file, p.line, p.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {}

/// The .hboard/ directory of a project (D1): config_dir override, else
/// <repo_path>/.hboard/.
pub fn config_dir_of(project: &ProjectConfig) -> PathBuf {
    match &project.config_dir {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(&project.repo_path).join(".hboard"),
    }
}

/// Load and validate a project's .hboard/, then build the EngineConfig from
/// it: families from roles.yaml in file order (defaults only when the file
/// has none), independent_roles from every role with independent_of set,
/// role_tools from board_tools_for for every role, planner included (C3).
pub fn build_engine_config(project: &ProjectConfig) -> Result<EngineConfig, ConfigError> {
    let dir = config_dir_of(project);
    let board = BoardConfig::load(&dir).map_err(|e| {
        ConfigError(vec![Problem {
            file: dir.display().to_string(),
            line: 0,
            message: e,
        }])
    })?;
    let problems = validate(&board);
    if !problems.is_empty() {
        return Err(ConfigError(problems));
    }
    let roles = &board.roles;
    let families = if roles.families.is_empty() {
        FamilyMap::default()
    } else {
        FamilyMap {
            entries: roles
                .families
                .iter()
                .map(|f| (f.contains.clone(), f.family.clone()))
                .collect(),
        }
    };
    let mut role_tools = std::collections::HashMap::new();
    let mut independent_roles = vec![];
    for (name, role) in &roles.roles {
        role_tools.insert(name.clone(), board_tools_for(role));
        if role.independent_of.is_some() {
            independent_roles.push(name.clone());
        }
    }
    Ok(EngineConfig {
        project: project.name.clone(),
        families,
        role_tools,
        independent_roles,
        board,
        ..Default::default()
    })
}

/// Build an Engine for a project from its daemon config and store (C3).
pub fn build_engine(
    project: &ProjectConfig,
    store: Arc<dyn Store>,
    clock: SharedClock,
    lease: hboard_core::engine::lease::LeaseConfig,
) -> Result<Engine, ConfigError> {
    let mut cfg = build_engine_config(project)?;
    cfg.lease = lease;
    Ok(Engine::new(store, clock, cfg))
}

/// Documented mapping from a role's tool grants to board tools, using the
/// shared table in hboard-mcp (`hboard_mcp::tools::TOOLS`) so the shim's
/// tools/list and the generated grants share one source:
/// `write` -> submit, `test` -> verify, neither -> neither (planner);
/// every role gets the `All` tools. Landing tools are granted to no role today.
pub fn board_tools_for(role: &hboard_core::config::workflows::Role) -> Vec<String> {
    use hboard_mcp::tools::{ToolGate, TOOLS};
    TOOLS
        .iter()
        .filter(|t| match t.gate {
            ToolGate::All => true,
            ToolGate::Write => role.tools.iter().any(|g| g == "write"),
            ToolGate::Test => role.tools.iter().any(|g| g == "test"),
            ToolGate::Landing => false,
        })
        .map(|t| t.name.to_string())
        .collect()
}
