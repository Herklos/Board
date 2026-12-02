//! Daemon configuration: ~/.hboard/daemon.yaml

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Daemon configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DaemonConfig {
    /// Address the daemon binds, as `host:port` (default `127.0.0.1:7878`).
    pub listen: String,
    /// Projects this daemon hosts. Empty means the single default project.
    pub projects: Vec<ProjectConfig>,
    /// Shared roles directory, relative to daemon.yaml when not absolute.
    pub roles_library: Option<std::path::PathBuf>,
    /// Minutes a builder step stays leased (default 120).
    pub lease_build_minutes: i64,
    /// Minutes a non-builder step stays leased (default 30).
    pub lease_review_minutes: i64,
    /// Minutes of silence before a leased step moves to `needs_check` (default 40).
    pub inactivity_minutes: i64,
    /// Most steps one harness may hold leased at the same time (default 2).
    pub max_leased_per_harness: i64,
    /// Hours a pending approval may age before doctor warns (default 24).
    pub approval_reminder_hours: i64,
    /// Path of the token store file (default `~/.hboard/tokens.db`).
    pub token_store: String,
    /// H2: limits and rate control.
    #[serde(default)]
    pub limits: LimitsConfig,
    /// H3: seconds to wait for in-flight requests on SIGTERM/SIGINT (default 10).
    #[serde(default = "default_shutdown_grace_seconds")]
    pub shutdown_grace_seconds: i64,
    /// S4: optional public URL (http or https, host only, no path or query).
    /// Its host is also accepted by the Origin/Host check; https makes the
    /// UI cookie Secure.
    #[serde(default)]
    pub public_url: Option<String>,
    /// S4: allow listen on 0.0.0.0 or :: (otherwise refused before binding).
    #[serde(default)]
    pub listen_all_interfaces: bool,
    /// S5: days a paired device session stays valid without activity
    /// (default 90). 0 or negative is refused with E-CFG-044.
    #[serde(default = "default_device_idle_days")]
    pub device_idle_days: i64,
    /// H1: sweeper interval in seconds (default 60). Tests set it to 1.
    #[serde(default = "default_sweep_interval_secs")]
    pub sweep_interval_secs: u64,
}

fn default_sweep_interval_secs() -> u64 {
    60
}

fn default_shutdown_grace_seconds() -> i64 {
    10
}

fn default_device_idle_days() -> i64 {
    90
}

impl Default for DaemonConfig {
    fn default() -> Self {
        DaemonConfig {
            listen: "127.0.0.1:7878".into(),
            projects: vec![],
            roles_library: None,
            lease_build_minutes: 120,
            lease_review_minutes: 30,
            inactivity_minutes: 40,
            max_leased_per_harness: 2,
            approval_reminder_hours: 24,
            token_store: "~/.hboard/tokens.db".into(),
            limits: LimitsConfig::default(),
            shutdown_grace_seconds: default_shutdown_grace_seconds(),
            sweep_interval_secs: default_sweep_interval_secs(),
            public_url: None,
            listen_all_interfaces: false,
            device_idle_days: default_device_idle_days(),
        }
    }
}

/// H2: limits and rate control. All fields have the documented defaults.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LimitsConfig {
    /// Max HTTP request body in bytes (1 MiB).
    pub max_body_bytes: usize,
    /// Max bytes for summary, evidence and note (16 KiB).
    pub max_text_bytes: usize,
    /// Max bytes for criterion and fact/learning text (8 KiB).
    pub max_criterion_bytes: usize,
    /// Max characters for a title (200).
    pub max_title_chars: usize,
    /// Max items one `list_items` call returns (200).
    pub max_list_items: i64,
    /// Max open sessions per agent (8).
    pub max_sessions_per_agent: i64,
    /// Max pending approvals per project (200).
    pub max_pending_approvals: i64,
    /// Per-token sustained rate (requests per second).
    pub rate_limit_rps: f64,
    /// Per-token burst capacity.
    pub rate_limit_burst: f64,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        LimitsConfig {
            max_body_bytes: 1024 * 1024,
            max_text_bytes: 16 * 1024,
            max_criterion_bytes: 8 * 1024,
            max_title_chars: 200,
            max_list_items: 200,
            max_sessions_per_agent: 8,
            max_pending_approvals: 200,
            rate_limit_rps: 50.0,
            rate_limit_burst: 100.0,
        }
    }
}

/// One hosted project.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    /// Project name. The shim sends it as `X-HBoard-Project`.
    pub name: String,
    /// Path of the git working tree for this project.
    pub repo_path: String,
    /// Optional git remote URL for this repository.
    pub git_remote: Option<String>,
    /// Git branch name of this project's trunk.
    pub trunk: String,
    /// Storage adapter name. The daemon opens `sqlite`.
    pub adapter: String,
    /// Path of this project's SQLite database.
    pub db_path: String,
    /// Optional override for the .hboard/ directory (D1); defaults to
    /// <`repo_path>/.hboard`/.
    #[serde(default)]
    pub config_dir: Option<String>,
}

impl DaemonConfig {
    /// Load from a YAML file, or return defaults if missing.
    ///
    /// # Errors
    ///
    /// Returns `E-CFG-001` when the file cannot be read and `E-CFG-002` when
    /// YAML does not match the type. A missing file is not an error: the
    /// defaults are returned.
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(DaemonConfig::default());
        }
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("E-CFG-001: read {}: {}", path.display(), e))?;
        let mut cfg: Self = serde_yaml::from_str(&text)
            .map_err(|e| format!("E-CFG-002: parse {}: {}", path.display(), e))?;
        if let (Some(parent), Some(library)) = (path.parent(), &mut cfg.roles_library) {
            *library = parent.join(&*library);
        }
        Ok(cfg)
    }
}
