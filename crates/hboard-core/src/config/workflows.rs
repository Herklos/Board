//! Workflow / role / team configuration loaded from .hboard/.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// roles.yaml
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RolesFile {
    #[serde(default)]
    pub roles: HashMap<String, Role>,
    #[serde(default)]
    pub families: Vec<FamilyEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Role {
    pub skill: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub reads: Vec<String>,
    #[serde(default)]
    pub writes: Vec<String>,
    #[serde(default)]
    pub worktree: bool,
    pub independent_of: Option<String>,
    pub harness: Option<String>,
    pub machine: Option<String>,
    /// The check command this role runs (used for Bash(<check>) grants).
    pub check: Option<String>,
    /// The worktree glob Edit is scoped to for roles that write.
    pub worktree_glob: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FamilyEntry {
    pub contains: String,
    pub family: String,
}

/// teams.yaml
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TeamsFile {
    #[serde(default)]
    pub teams: HashMap<String, Team>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Team {
    pub roles: Vec<String>,
    pub workflows: Vec<String>,
}

/// One workflow file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowFile {
    pub name: String,
    pub applies_to: String,
    #[serde(default = "default_trigger")]
    pub trigger: String,
    pub flow: Vec<FlowEntry>,
}

fn default_trigger() -> String {
    "created".into()
}

/// A flow entry: step, gate, file or land.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FlowEntry {
    Step(StepEntry),
    Gate(GateEntry),
    File(FileEntry),
    Land(LandEntry),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepEntry {
    pub step: String,
    #[serde(default)]
    pub requires: Vec<String>,
    pub on_reject: Option<String>,
    #[serde(default = "default_max_loops")]
    pub max_loops: i64,
    #[serde(default)]
    pub on_exhausted: Option<String>,
    pub timeout: Option<i64>,
    pub uses: Option<serde_json::Value>,
}

fn default_max_loops() -> i64 {
    3
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateEntry {
    pub gate: String,
    pub then: Option<GateThen>,
    /// N4: refused on gate entries (validator).
    #[serde(default)]
    pub uses: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateThen {
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub file: FileSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileSpec {
    pub kind: String,
    pub into: String,
    /// N4: refused on file entries (validator).
    #[serde(default)]
    pub uses: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LandEntry {
    pub land: LandSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LandSpec {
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
    #[serde(default)]
    pub resources: std::collections::BTreeMap<String, ResourceDef>,
}

/// The whole .hboard/ configuration.
#[derive(Debug, Clone, Default)]
pub struct BoardConfig {
    pub roles: RolesFile,
    pub teams: TeamsFile,
    pub workflows: Vec<WorkflowFile>,
    /// N4: optional resources.yaml.
    pub resources: ResourcesFile,
}

impl BoardConfig {
    /// Load from a .hboard/ directory.
    pub fn load(dir: &Path) -> Result<Self, String> {
        let mut cfg = BoardConfig::default();
        let roles_path = dir.join("roles.yaml");
        if roles_path.exists() {
            let text = std::fs::read_to_string(&roles_path)
                .map_err(|e| format!("E-CFG-001: {}: {}", roles_path.display(), e))?;
            cfg.roles = serde_yaml::from_str(&text)
                .map_err(|e| format!("E-CFG-002: {}: {}", roles_path.display(), e))?;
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
                if path.extension().map(|e| e == "yaml").unwrap_or(false) {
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
