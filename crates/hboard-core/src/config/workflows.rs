//! Workflow / role / team configuration loaded from .hboard/.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// roles.yaml
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RolesFile {
    /// Roles keyed by name.
    #[serde(default)]
    pub roles: HashMap<String, Role>,
    /// Model-name fragments mapped to a family, in file order.
    /// The first fragment found in the lowercased model name wins.
    /// An empty list keeps the built-in defaults.
    #[serde(default)]
    pub families: Vec<FamilyEntry>,
}

/// One role in roles.yaml.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Role {
    /// Optional plain-text display title.
    #[serde(
        default,
        deserialize_with = "role_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub title: Option<String>,
    /// Optional plain-text description for the owner.
    #[serde(
        default,
        deserialize_with = "role_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<String>,
    /// Skill directory under `.hboard/skills/` this role's session follows.
    pub skill: String,
    /// Tool names granted to the role (`read`, `write`, `shell`, `test`, `spec`,
    /// `coordinate`). `write` grants submit, `test` grants verify, and
    /// `coordinate` grants `answer_question` and `pass_up`. Shipped examples
    /// leave `coordinate` unassigned.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Record kinds this role reads.
    #[serde(default)]
    pub reads: Vec<String>,
    /// Record kinds this role writes.
    #[serde(default)]
    pub writes: Vec<String>,
    /// True when this role works in a git worktree.
    #[serde(default)]
    pub worktree: bool,
    /// Role whose work this one verifies. Its model family must differ from the producer's.
    pub independent_of: Option<String>,
    /// Optional harness name kept on the role (`claude-code`, `codex`).
    pub harness: Option<String>,
    /// Optional machine name kept on the role.
    pub machine: Option<String>,
    /// The check command this role runs (used for Bash(<check>) grants).
    pub check: Option<String>,
    /// The worktree glob Edit is scoped to for roles that write.
    pub worktree_glob: Option<String>,
}

fn role_text<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    match serde_yaml::Value::deserialize(deserializer)? {
        serde_yaml::Value::Null => Ok(None),
        serde_yaml::Value::String(text) if text.chars().count() <= 400 => Ok(Some(text)),
        serde_yaml::Value::Bool(_)
        | serde_yaml::Value::Number(_)
        | serde_yaml::Value::String(_)
        | serde_yaml::Value::Sequence(_)
        | serde_yaml::Value::Mapping(_)
        | serde_yaml::Value::Tagged(_) => Err(serde::de::Error::custom(
            "E-CFG-045: role title and description must be strings of at most 400 characters",
        )),
    }
}

/// One model-family rule in roles.yaml `families`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FamilyEntry {
    /// Fragment matched against the lowercased model name.
    pub contains: String,
    /// Family assigned when the fragment matches.
    pub family: String,
}

/// teams.yaml
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TeamsFile {
    /// Teams keyed by name.
    #[serde(default)]
    pub teams: HashMap<String, Team>,
}

/// Roles and workflows that belong to one team.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Team {
    /// Role names that may join this team.
    pub roles: Vec<String>,
    /// Workflow names this team runs.
    pub workflows: Vec<String>,
}

/// One workflow file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowFile {
    /// Name other config uses to point at this workflow.
    pub name: String,
    /// Record kind this workflow runs (`task`, `spec_row`, `roadmap_phase`).
    pub applies_to: String,
    /// When a run starts: `created`, or `schedule:` plus a UTC cron expression.
    /// Defaults to `created`.
    #[serde(default = "default_trigger")]
    pub trigger: String,
    /// Entries the run walks, in order.
    pub flow: Vec<FlowEntry>,
}

fn default_trigger() -> String {
    "created".into()
}

/// A flow entry: step, gate, file or land.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FlowEntry {
    /// Work for one role, named `role.action`.
    Step(StepEntry),
    /// A person approves before the run continues.
    Gate(GateEntry),
    /// Follow-up records created from the previous step's evidence.
    File(FileEntry),
    /// Stops the run in `awaiting_landing`.
    Land(LandEntry),
}

/// One `step` in a workflow flow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepEntry {
    /// Step name, `role.action`. The role is the text before the first dot.
    pub step: String,
    /// Guard names that must pass before the step is accepted.
    #[serde(default)]
    pub requires: Vec<String>,
    /// Step to return to on reject. It must be the step entry immediately before.
    pub on_reject: Option<String>,
    /// Reject count that exhausts the loop (default 3, at least 1).
    #[serde(default = "default_max_loops")]
    pub max_loops: i64,
    /// What happens at the loop limit: `human` holds for a person,
    /// `fail` fails the step, run, and record.
    #[serde(default)]
    pub on_exhausted: Option<String>,
    /// Optional time limit for the step. The engine does not enforce it.
    pub timeout: Option<i64>,
    /// N4: resource names this step holds while leased.
    pub uses: Option<serde_json::Value>,
}

fn default_max_loops() -> i64 {
    3
}

/// A `gate: human.approve` entry. Reaching it waits for a person.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateEntry {
    /// Gate name. Only `human.approve` is accepted.
    pub gate: String,
    /// Record status written when the person approves, when set.
    pub then: Option<GateThen>,
    /// N4: refused on gate entries (validator).
    #[serde(default)]
    pub uses: Option<serde_json::Value>,
}

/// Status applied to the record when a gate is approved.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateThen {
    /// Record status, such as `approved`. Empty is refused.
    pub status: String,
}

/// A `file` entry. It creates follow-up records from the previous step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    /// Kind to create and the workflow those records enter.
    pub file: FileSpec,
}

/// The `file` value of a flow entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileSpec {
    /// Record kind to create. It must match the target workflow's `applies_to`.
    pub kind: String,
    /// Workflow the new records start under.
    pub into: String,
    /// N4: refused on file entries (validator).
    #[serde(default)]
    pub uses: Option<serde_json::Value>,
}

/// A `land` entry. Reaching it sets the run to `awaiting_landing`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LandEntry {
    /// Role asked to land the run.
    pub land: LandSpec,
}

/// The `land` value of a flow entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LandSpec {
    /// Role that lands the run. It must name a role in roles.yaml.
    pub by: String,
    /// N4: refused on land entries (validator).
    #[serde(default)]
    pub uses: Option<serde_json::Value>,
}

/// One resource in .hboard/resources.yaml (N4).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceDef {
    /// How many steps may hold it at once (>= 1).
    pub capacity: i64,
    /// Lease length in minutes.
    #[serde(default = "default_lease_minutes")]
    pub lease_minutes: i64,
}

fn default_lease_minutes() -> i64 {
    30
}

/// .hboard/resources.yaml (N4, optional).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResourcesFile {
    /// Named resources and their capacity (N4).
    #[serde(default)]
    pub resources: std::collections::BTreeMap<String, ResourceDef>,
}

/// The whole .hboard/ configuration.
#[derive(Debug, Clone, Default)]
pub struct BoardConfig {
    /// Loaded roles.yaml. Stays empty when that file is absent.
    pub roles: RolesFile,
    /// Loaded teams.yaml. Stays empty when that file is absent.
    pub teams: TeamsFile,
    /// Workflow files loaded from `.hboard/workflows/`.
    pub workflows: Vec<WorkflowFile>,
    /// N4: optional resources.yaml.
    pub resources: ResourcesFile,
}

impl BoardConfig {
    /// Load from a .hboard/ directory.
    ///
    /// # Errors
    ///
    /// Returns `E-CFG-001` when a file cannot be read and `E-CFG-002` when
    /// YAML does not match the type. Invalid role display text returns `E-CFG-045`.
    pub fn load(dir: &Path) -> Result<Self, String> {
        Self::load_with_library(dir, None)
    }

    /// Load project config, resolving shared roles from the daemon library.
    ///
    /// # Errors
    /// Returns stable configuration codes for unreadable or invalid configuration.
    pub fn load_with_library(dir: &Path, library: Option<&Path>) -> Result<Self, String> {
        let mut cfg = BoardConfig::default();
        let roles_path = dir.join("roles.yaml");
        if roles_path.exists() {
            let text = std::fs::read_to_string(&roles_path)
                .map_err(|e| format!("E-CFG-001: {}: {}", roles_path.display(), e))?;
            cfg.roles = resolve_roles(&text, &roles_path, library)?;
        }
        let teams_path = dir.join("teams.yaml");
        if teams_path.exists() {
            let text = std::fs::read_to_string(&teams_path)
                .map_err(|e| format!("E-CFG-001: {}: {}", teams_path.display(), e))?;
            cfg.teams = serde_yaml::from_str(&text)
                .map_err(|e| format!("E-CFG-002: {}: {}", teams_path.display(), e))?;
        }
        let res_path = dir.join("resources.yaml");
        if res_path.exists() {
            let text = std::fs::read_to_string(&res_path)
                .map_err(|e| format!("E-CFG-001: {}: {}", res_path.display(), e))?;
            cfg.resources = serde_yaml::from_str(&text)
                .map_err(|e| format!("E-CFG-002: {}: {}", res_path.display(), e))?;
        }
        let wf_dir = dir.join("workflows");
        if wf_dir.exists() {
            for entry in std::fs::read_dir(&wf_dir).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "yaml") {
                    let text = std::fs::read_to_string(&path)
                        .map_err(|e| format!("E-CFG-001: {}: {}", path.display(), e))?;
                    let wf: WorkflowFile = serde_yaml::from_str(&text)
                        .map_err(|e| format!("E-CFG-002: {}: {}", path.display(), e))?;
                    cfg.workflows.push(wf);
                }
            }
        }
        Ok(cfg)
    }
}

fn resolve_roles(text: &str, path: &Path, directory: Option<&Path>) -> Result<RolesFile, String> {
    use serde_yaml::Value;
    let parse_error = |e| roles_parse_error(path, &e);
    let mut document: Value = serde_yaml::from_str(text).map_err(parse_error)?;
    let has_reference = document
        .get("roles")
        .and_then(Value::as_mapping)
        .is_some_and(|roles| roles.values().any(|role| role.get("use").is_some()));
    if !has_reference {
        return serde_yaml::from_str(text).map_err(parse_error);
    }
    let mut library = None;
    if let Some(roles) = document.get_mut("roles").and_then(Value::as_mapping_mut) {
        for local in roles.values_mut().filter_map(Value::as_mapping_mut) {
            let Some(reference) = local.remove("use") else {
                continue;
            };
            let name = reference
                .as_str()
                .ok_or_else(|| format!("E-CFG-002: {}: use must be a role name", path.display()))?;
            if library.is_none() {
                library = Some(load_roles_library(directory)?);
            }
            let role = library
                .as_ref()
                .and_then(|roles: &RolesFile| roles.roles.get(name))
                .ok_or_else(|| format!("E-CFG-047: unknown library role '{name}'"))?;
            let mut merged = serde_yaml::to_value(role).map_err(parse_error)?;
            for (key, value) in local.iter() {
                let allowed = match key.as_str() {
                    Some("tools" | "reads" | "writes") => {
                        let base = merged.get(key).and_then(Value::as_sequence);
                        value
                            .as_sequence()
                            .zip(base)
                            .is_some_and(|(requested, base)| {
                                requested.iter().all(|entry| base.contains(entry))
                            })
                    }
                    Some("independent_of") => value.as_str().is_some_and(|v| {
                        role.independent_of.as_deref().is_none_or(|base| base == v)
                    }),
                    Some("description" | "title") => value.as_str().is_some(),
                    _ => false,
                };
                if !allowed {
                    return Err(format!(
                        "E-CFG-046: override of {key:?} is forbidden for library role '{name}'"
                    ));
                }
                if let Some(mapping) = merged.as_mapping_mut() {
                    mapping.insert(key.clone(), value.clone());
                }
            }
            if let Value::Mapping(merged) = merged {
                *local = merged;
            }
        }
    }
    serde_yaml::from_value(document).map_err(parse_error)
}

fn load_roles_library(directory: Option<&Path>) -> Result<RolesFile, String> {
    let directory = directory
        .filter(|p| p.is_dir())
        .ok_or("E-CFG-048: use requires an existing roles_library directory")?;
    let path = directory.join("roles.yaml");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("E-CFG-001: {}: {e}", path.display()))?;
    let roles: RolesFile = serde_yaml::from_str(&text).map_err(|e| roles_parse_error(&path, &e))?;
    for (name, role) in &roles.roles {
        if role
            .description
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
        {
            return Err(format!(
                "E-CFG-049: library role '{name}' needs a description"
            ));
        }
    }
    Ok(roles)
}

fn roles_parse_error(path: &Path, error: &serde_yaml::Error) -> String {
    let message = error.to_string();
    let code = if message.contains("E-CFG-045: role title and description") {
        "E-CFG-045"
    } else {
        "E-CFG-002"
    };
    format!("{code}: {}: {message}", path.display())
}
