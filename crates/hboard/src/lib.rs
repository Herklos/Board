//! hboard: the daemon binary crate. Thin glue over hboard-core, hboard-sqlite, hboard-mcp.

pub mod api;
pub mod app;
pub mod cli;
pub mod design_tokens;
pub mod doctor;
pub mod domain_templates;
pub mod explain;
pub mod export;
pub mod first_run;
pub mod grants;
pub mod hook;
pub mod log;
pub mod mirror;
pub mod report;
pub mod store;
pub mod tokens;
pub mod up;
pub mod web;
pub mod work_wait;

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

/// Read an object field without indexing [`serde_json::Value`].
///
/// A missing field, or a value that is not an object, is null. Callers that
/// used to write `value["key"]` get the same null for a missing field, and a
/// non-object no longer panics.
pub trait JsonField {
    /// Field `key`, or null when this value has no such field.
    #[must_use]
    fn json_field(&self, key: &str) -> &serde_json::Value;
}

const JSON_NULL: serde_json::Value = serde_json::Value::Null;

impl JsonField for serde_json::Value {
    fn json_field(&self, key: &str) -> &serde_json::Value {
        self.get(key).unwrap_or(&JSON_NULL)
    }
}

// Keep the existing alphabetical JSON fields and append memberships.
pub(crate) struct RecordOutput<'a>(pub(crate) &'a hboard_core::store::Record);

impl serde::Serialize for RecordOutput<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap as _;

        let value = serde_json::to_value(self.0).map_err(serde::ser::Error::custom)?;
        let fields = value
            .as_object()
            .ok_or_else(|| serde::ser::Error::custom("expected a record object"))?;
        let mut map = serializer.serialize_map(None)?;
        for (key, value) in fields {
            if key != "domains" {
                map.serialize_entry(key, value)?;
            }
        }
        map.serialize_entry("domains", &self.0.domains)?;
        map.end()
    }
}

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

/// The .hboard/ directory of a project (D1): `config_dir` override, else
/// <`repo_path>/.hboard`/.
#[must_use]
pub fn config_dir_of(project: &ProjectConfig) -> PathBuf {
    match &project.config_dir {
        Some(d) if std::path::Path::new(d).is_absolute() => PathBuf::from(d),
        Some(d) => PathBuf::from(&project.repo_path).join(d),
        None => PathBuf::from(&project.repo_path).join(".hboard"),
    }
}

/// Load and validate a project's .hboard/, then build the `EngineConfig` from
/// it: families from roles.yaml in file order (defaults only when the file
/// has none), `independent_roles` from every role with `independent_of` set,
/// `role_tools` from `board_tools_for` for every role, planner included (C3).
///
/// # Errors
///
/// Returns `ConfigError` when the project's `.hboard/` directory fails to
/// load, or when validation reports one or more problems.
pub fn build_engine_config(project: &ProjectConfig) -> Result<EngineConfig, ConfigError> {
    build_engine_config_with_library(project, None)
}

/// Load and validate a project using the daemon's shared roles library.
///
/// # Errors
/// Returns configuration loading and validation errors.
pub fn build_engine_config_with_library(
    project: &ProjectConfig,
    library: Option<&std::path::Path>,
) -> Result<EngineConfig, ConfigError> {
    // The board the daemon loads is chosen by the same function activation, `validate` and
    // removal use, so a project's board has one spelling at startup too.
    let dir = crate::domain_templates::resolve_board_and_db(
        std::path::Path::new(&project.repo_path),
        project.config_dir.as_deref(),
        &project.db_path,
    )
    .map_err(|message| {
        ConfigError(vec![Problem {
            file: project.repo_path.clone(),
            line: 0,
            message,
        }])
    })?
    .board;
    let board = BoardConfig::load_with_library(&dir, library).map_err(|e| {
        ConfigError(vec![Problem {
            file: dir.display().to_string(),
            line: 0,
            message: e,
        }])
    })?;
    let problems = crate::first_run::qualify_problems(&dir, validate(&board));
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
        landing_repo: Some(hboard_core::engine::landing::LandingRepo {
            path: std::path::PathBuf::from(&project.repo_path),
            trunk: project.trunk.clone(),
        }),
        canon: project.canon,
        families,
        role_tools,
        independent_roles,
        board,
        ..Default::default()
    })
}

/// Build an Engine for a project from its daemon config and store (C3).
///
/// # Errors
///
/// Returns `ConfigError` when the project config fails to load or validate.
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
/// `test` -> verify, `coordinate` -> `answer_question` and `pass_up`,
/// product write -> `propose_document`; submit requires holding a step.
/// every role gets the `All` tools, including experimental `ask`. Landing tools
/// require an explicit `land` capability. Loop tools stay out of generated grants (DN-84).
/// The shipped examples do not list `coordinate`. Item domain grants are
/// enforced at call time and do not filter the role listing.
#[must_use]
pub fn board_tools_for(role: &hboard_core::config::workflows::Role) -> Vec<String> {
    use hboard_mcp::tools::{ToolGate, TOOLS};
    TOOLS
        .iter()
        .filter(|t| match t.gate {
            ToolGate::All => true,
            ToolGate::Test => role.tools.iter().any(|g| g == "test"),
            ToolGate::Landing => role.tools.iter().any(|g| g == "land"),
            ToolGate::Loop => false,
            ToolGate::Coordinate => role.tools.iter().any(|g| g == "coordinate"),
            ToolGate::Product => {
                role.writes
                    .iter()
                    .any(|kind| hboard_core::product::is_product_kind(kind))
                    && role.tools.iter().any(|gate| gate == "write")
            }
        })
        .map(|t| t.name.to_string())
        .collect()
}
