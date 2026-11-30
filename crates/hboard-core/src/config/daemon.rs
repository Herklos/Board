//! Daemon configuration: ~/.hboard/daemon.yaml

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Daemon configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DaemonConfig {
    pub listen: String,
    pub projects: Vec<ProjectConfig>,
    pub lease_build_minutes: i64,
    pub lease_review_minutes: i64,
    pub inactivity_minutes: i64,
    pub max_leased_per_harness: i64,
    pub approval_reminder_hours: i64,
    pub token_store: String,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        DaemonConfig {
            listen: "127.0.0.1:7878".into(),
            projects: vec![],
            lease_build_minutes: 120,
            lease_review_minutes: 30,
            inactivity_minutes: 40,
            max_leased_per_harness: 2,
            approval_reminder_hours: 24,
            token_store: "~/.hboard/tokens.db".into(),
        }
    }
}

/// One hosted project.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub name: String,
    pub repo_path: String,
    pub git_remote: Option<String>,
    pub trunk: String,
    pub adapter: String,
    pub db_path: String,
    /// Optional override for the .hboard/ directory (D1); defaults to
    /// <repo_path>/.hboard/.
    #[serde(default)]
    pub config_dir: Option<String>,
}

impl DaemonConfig {
    /// Load from a YAML file, or return defaults if missing.
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(DaemonConfig::default());
        }
        let text =
            std::fs::read_to_string(path).map_err(|e| format!("read {}: {}", path.display(), e))?;
        serde_yaml::from_str(&text).map_err(|e| format!("parse {}: {}", path.display(), e))
    }
}
