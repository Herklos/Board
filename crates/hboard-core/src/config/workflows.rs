//! Workflow / role / team configuration loaded from .hboard/.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// roles.yaml
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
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

/// A role's purpose, independent of its authorization identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleClass {
    /// Plans or coordinates work.
    Manager,
    /// Produces work.
    Executor,
    /// Checks work.
    Validator,
}

fn deserialize_role_class<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<RoleClass>, D::Error> {
    Option::<RoleClass>::deserialize(deserializer).map_err(|error| {
        serde::de::Error::custom(format_args!(
            "E-CFG-078: role class must be manager, executor, or validator; omit class to leave the role unclassified ({error})"
        ))
    })
}

/// Return the declared classification, if any.
#[must_use]
pub const fn role_class(role: &Role) -> Option<RoleClass> {
    role.class
}

/// One role in roles.yaml.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// Optional classification; never grants permissions.
    #[serde(default, deserialize_with = "deserialize_role_class")]
    pub class: Option<RoleClass>,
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
    /// Optional work-loop limits. Absent means the role-kind defaults.
    #[serde(
        default,
        rename = "loop",
        deserialize_with = "deserialize_work_loop",
        skip_serializing_if = "Option::is_none"
    )]
    pub work_loop: Option<WorkLoop>,
}

/// Limits for the harness Stop hook. Every field is optional.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct WorkLoop {
    /// Submits before the hook allows a stop. Default 20. Range 1..=1000.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tasks_per_session: Option<u32>,
    /// Continues with no claim, submit, verdict, or heartbeat. Default 3. Range 1..=100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_continues_without_progress: Option<u32>,
    /// Minutes of idle waiting. Default 30 for a role with `independent_of`, otherwise 0.
    /// Range 0..=10080. Explicit 0 turns waiting off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle_wait_minutes: Option<u32>,
    /// Seconds one `wait_for_work` call may block. Default 120. Range 1..=300.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_seconds: Option<u32>,
}

/// Loop limits after defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveLoop {
    /// Submits before the hook allows a stop.
    pub max_tasks_per_session: u32,
    /// Continues with no progress before the hook allows a stop.
    pub max_continues_without_progress: u32,
    /// Idle-wait budget in minutes.
    pub idle_wait_minutes: u32,
    /// Cap for one `wait_for_work` call, in seconds.
    pub wait_seconds: u32,
}

impl Role {
    /// Limits the Stop hook uses. Omitted fields take the role-kind defaults.
    #[must_use]
    pub fn effective_loop(&self) -> EffectiveLoop {
        let set = self.work_loop.as_ref();
        let idle_default = if self.independent_of.is_some() { 30 } else { 0 };
        EffectiveLoop {
            max_tasks_per_session: set
                .and_then(|loop_| loop_.max_tasks_per_session)
                .unwrap_or(20),
            max_continues_without_progress: set
                .and_then(|loop_| loop_.max_continues_without_progress)
                .unwrap_or(3),
            idle_wait_minutes: set
                .and_then(|loop_| loop_.idle_wait_minutes)
                .unwrap_or(idle_default),
            wait_seconds: set.and_then(|loop_| loop_.wait_seconds).unwrap_or(120),
        }
    }
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "only YAML null means the loop block is absent; every other value is parsed"
)]
fn deserialize_work_loop<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<WorkLoop>, D::Error> {
    let value = serde_yaml::Value::deserialize(deserializer)?;
    match value {
        serde_yaml::Value::Null => Ok(None),
        other => parse_work_loop(&other)
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

fn parse_work_loop(value: &serde_yaml::Value) -> Result<WorkLoop, String> {
    let Some(map) = value.as_mapping() else {
        return Err("E-CFG-060: loop must be a mapping".into());
    };
    for key in map.keys() {
        let name = key.as_str().unwrap_or("");
        if !matches!(
            name,
            "max_tasks_per_session"
                | "max_continues_without_progress"
                | "idle_wait_minutes"
                | "wait_seconds"
        ) {
            return Err(format!("E-CFG-060: unknown loop field '{name}'"));
        }
    }
    Ok(WorkLoop {
        max_tasks_per_session: loop_int(value, "max_tasks_per_session", 1, 1000, "E-CFG-056")?,
        max_continues_without_progress: loop_int(
            value,
            "max_continues_without_progress",
            1,
            100,
            "E-CFG-057",
        )?,
        idle_wait_minutes: loop_int(value, "idle_wait_minutes", 0, 10_080, "E-CFG-058")?,
        wait_seconds: loop_int(value, "wait_seconds", 1, 300, "E-CFG-059")?,
    })
}

fn loop_int(
    value: &serde_yaml::Value,
    key: &str,
    min: i64,
    max: i64,
    code: &str,
) -> Result<Option<u32>, String> {
    let Some(raw) = value.get(key) else {
        return Ok(None);
    };
    let Some(number) = raw.as_i64() else {
        return Err(format!(
            "{code}: loop.{key} must be an integer from {min} to {max}"
        ));
    };
    if !(min..=max).contains(&number) {
        return Err(format!(
            "{code}: loop.{key} must be an integer from {min} to {max}"
        ));
    }
    u32::try_from(number)
        .map(Some)
        .map_err(|_err| format!("{code}: loop.{key} must be an integer from {min} to {max}"))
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
#[serde(deny_unknown_fields)]
pub struct FamilyEntry {
    /// Fragment matched against the lowercased model name.
    pub contains: String,
    /// Family assigned when the fragment matches.
    pub family: String,
}

/// teams.yaml
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct TeamsFile {
    /// Teams keyed by name.
    #[serde(default)]
    pub teams: HashMap<String, Team>,
}

/// Roles and workflows that belong to one team.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Team {
    /// Role names that may join this team.
    pub roles: Vec<String>,
    /// Workflow names this team runs.
    pub workflows: Vec<String>,
}

/// One workflow file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
    #[serde(deserialize_with = "deserialize_flow")]
    pub flow: Vec<FlowEntry>,
}

fn default_trigger() -> String {
    "created".into()
}

fn deserialize_flow<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<FlowEntry>, D::Error> {
    Vec::<serde_yaml::Value>::deserialize(deserializer)?
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            serde_yaml::from_value(entry)
                .map_err(|error| serde::de::Error::custom(format_args!("flow[{index}]: {error}")))
        })
        .collect()
}

/// A flow entry: step, gate, file or land.
#[derive(Debug, Clone, Serialize)]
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

impl<'de> Deserialize<'de> for FlowEntry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entry = serde_yaml::Value::deserialize(deserializer)?;
        let text = serde_yaml::to_string(&entry).map_err(serde::de::Error::custom)?;
        let parsed = if entry.get("step").is_some() {
            serde_yaml::from_str(&text).map(Self::Step)
        } else if entry.get("gate").is_some() {
            serde_yaml::from_str(&text).map(Self::Gate)
        } else if entry.get("file").is_some() {
            serde_yaml::from_str(&text).map(Self::File)
        } else if entry.get("land").is_some() {
            serde_yaml::from_str(&text).map(Self::Land)
        } else if let Some(key) = entry.as_mapping().and_then(|map| map.keys().next()) {
            return Err(serde::de::Error::custom(format_args!(
                "unknown field {key:?}, expected step, gate, file, or land"
            )));
        } else {
            return Err(serde::de::Error::custom(
                "expected a step, gate, file, or land mapping",
            ));
        };
        parsed.map_err(|error| {
            // The outer document supplies the real source location.
            let message = error.to_string();
            serde::de::Error::custom(without_yaml_location(&message))
        })
    }
}

/// One `step` in a workflow flow.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
pub struct GateThen {
    /// Record status, such as `approved`. Empty is refused.
    pub status: String,
}

/// A `file` entry. It creates follow-up records from the previous step.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileEntry {
    /// Kind to create and the workflow those records enter.
    pub file: FileSpec,
}

/// The `file` value of a flow entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
pub struct LandEntry {
    /// Role asked to land the run.
    pub land: LandSpec,
}

/// The `land` value of a flow entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
    /// Source files in workflow order, relative to the project config directory.
    /// Leave empty when constructing a board in memory.
    pub workflow_files: Vec<std::path::PathBuf>,
    /// N4: optional resources.yaml.
    pub resources: ResourcesFile,
    /// Optional domain catalog.
    pub domains: super::domains::DomainsFile,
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
                .map_err(|e| yaml_error(&teams_path, &e, "E-CFG-002"))?;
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
            let read_error = |e| format!("E-CFG-001: {}: {e}", wf_dir.display());
            for entry in std::fs::read_dir(&wf_dir).map_err(read_error)? {
                let entry = entry.map_err(read_error)?;
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "yaml") {
                    let text = std::fs::read_to_string(&path)
                        .map_err(|e| format!("E-CFG-001: {}: {}", path.display(), e))?;
                    let wf: WorkflowFile = serde_yaml::from_str(&text)
                        .map_err(|e| workflow_parse_error(&path, &text, &e))?;
                    cfg.workflows.push(wf);
                    cfg.workflow_files
                        .push(Path::new("workflows").join(entry.file_name()));
                }
            }
        }
        cfg.domains = super::domains::DomainsFile::load(dir)?;
        super::validator::validate_domains(&cfg, dir)?;
        Ok(cfg)
    }
}

fn workflow_parse_error(path: &Path, text: &str, error: &serde_yaml::Error) -> String {
    let diagnostic = yaml_error(path, error, "E-CFG-002");
    let name = serde_yaml::from_str::<serde_yaml::Value>(text)
        .ok()
        .and_then(|value| value.get("name")?.as_str().map(str::to_owned));
    match name {
        Some(name) => format!("{diagnostic} (workflow {name:?})"),
        None => diagnostic,
    }
}

fn resolve_roles(text: &str, path: &Path, directory: Option<&Path>) -> Result<RolesFile, String> {
    use serde_yaml::Value;
    let parse_error = |e| roles_parse_error(path, &e, true);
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
        for (local_name, local) in roles {
            let Some(local) = local.as_mapping_mut() else {
                continue;
            };
            let Some(reference) = local.remove("use") else {
                continue;
            };
            let local_name = local_name.as_str().unwrap_or("?");
            let name = reference.as_str().ok_or_else(|| {
                format!(
                    "E-CFG-002: {}: roles.{local_name}.use must be a role name",
                    path.display()
                )
            })?;
            if library.is_none() {
                let directory = directory.filter(|p| p.is_dir()).ok_or_else(|| {
                    format!("E-CFG-048: {}: roles.{local_name}.use requires an existing roles_library directory", path.display())
                })?;
                library = Some(load_roles_library(directory)?);
            }
            let role = library
                .as_ref()
                .and_then(|roles: &RolesFile| roles.roles.get(name))
                .ok_or_else(|| format!("E-CFG-047: {}: role {local_name:?} references unknown library role '{name}'", path.display()))?;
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
                    Some("loop") => value.as_mapping().is_some(),
                    Some("class") => true,
                    Some(
                        "skill" | "worktree" | "worktree_glob" | "harness" | "machine" | "check",
                    ) => false,
                    _ => {
                        return Err(format!(
                            "E-CFG-079: {}: roles.{local_name}.{}: unknown field",
                            path.display(),
                            key.as_str().unwrap_or("?")
                        ));
                    }
                };
                if !allowed {
                    return Err(format!(
                        "E-CFG-046: {}: role {local_name:?}: override of {key:?} is forbidden for library role '{name}'", path.display()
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
    // Deserialize the resolved document as text to preserve serde_yaml's key
    // path for errors. The generated line numbers do not refer to source YAML.
    let resolved = serde_yaml::to_string(&document).map_err(parse_error)?;
    serde_yaml::from_str(&resolved).map_err(|error| roles_parse_error(path, &error, false))
}

fn load_roles_library(directory: &Path) -> Result<RolesFile, String> {
    let path = directory.join("roles.yaml");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("E-CFG-001: {}: {e}", path.display()))?;
    let roles: RolesFile =
        serde_yaml::from_str(&text).map_err(|e| roles_parse_error(&path, &e, true))?;
    for (name, role) in &roles.roles {
        if role
            .description
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
        {
            return Err(format!(
                "E-CFG-049: {}: library role '{name}' needs a description",
                path.display()
            ));
        }
    }
    Ok(roles)
}

fn roles_parse_error(path: &Path, error: &serde_yaml::Error, source_lines: bool) -> String {
    let message = error.to_string();
    let code = if message.contains("E-CFG-045: role title and description") {
        "E-CFG-045"
    } else if message.contains("E-CFG-056") {
        "E-CFG-056"
    } else if message.contains("E-CFG-057") {
        "E-CFG-057"
    } else if message.contains("E-CFG-058") {
        "E-CFG-058"
    } else if message.contains("E-CFG-059") {
        "E-CFG-059"
    } else if message.contains("E-CFG-060") {
        "E-CFG-060"
    } else if message.contains("E-CFG-078: role class") {
        "E-CFG-078"
    } else {
        "E-CFG-002"
    };
    if source_lines
        && matches!(
            code,
            "E-CFG-056" | "E-CFG-057" | "E-CFG-058" | "E-CFG-059" | "E-CFG-060"
        )
    {
        let line = error.location().map_or(1, |loc| loc.line());
        return format!("{code}: {}:{}: {message}", path.display(), line);
    }
    let message = if source_lines {
        &message
    } else {
        without_yaml_location(&message)
    };
    yaml_diagnostic(path, message, code)
}

// serde_yaml includes the parent path and the expected fields for unknown keys.
pub(super) fn yaml_error(path: &Path, error: &serde_yaml::Error, fallback: &str) -> String {
    yaml_diagnostic(path, &error.to_string(), fallback)
}

fn yaml_diagnostic(path: &Path, message: &str, fallback: &str) -> String {
    let code = if message.contains("unknown field") {
        "E-CFG-079"
    } else {
        fallback
    };
    let mut diagnostic = format!("{code}: {}: {message}", path.display());
    if let Some((_, fields)) = message.split_once("unknown field `") {
        let mut fields = fields.split('`').step_by(2);
        if let Some(candidate) = fields
            .next()
            .and_then(|key| fields.find(|candidate| one_edit_apart(key, candidate)))
        {
            use std::fmt::Write as _;
            let _ = write!(diagnostic, "; did you mean `{candidate}`?");
        }
    }
    diagnostic
}

fn one_edit_apart(key: &str, candidate: &str) -> bool {
    let (short, long) = if key.len() <= candidate.len() {
        (key.as_bytes(), candidate.as_bytes())
    } else {
        (candidate.as_bytes(), key.as_bytes())
    };
    if long.len() - short.len() > 1 {
        return false;
    }
    let common = short.iter().zip(long).take_while(|(a, b)| a == b).count();
    if short.len() == long.len() {
        common < short.len() && short.get(common + 1..) == long.get(common + 1..)
    } else {
        short.get(common..) == long.get(common + 1..)
    }
}

fn without_yaml_location(message: &str) -> &str {
    message
        .rsplit_once(" at line ")
        .map_or(message, |(text, _)| text)
}
