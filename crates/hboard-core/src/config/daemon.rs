//! Daemon configuration: ~/.hboard/daemon.yaml

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// One timing key that can be overridden by the owner.
#[derive(Debug)]
pub struct TimingKey {
    /// Name in daemon.yaml and the settings API.
    pub name: &'static str,
    /// Unit displayed by the settings UI.
    pub unit: &'static str,
    /// Inclusive upper bound for app overrides.
    pub max: i64,
    /// Read the corresponding baseline configuration value.
    pub read: fn(&DaemonConfig) -> i64,
    /// Update the corresponding effective configuration value.
    pub write: fn(&mut DaemonConfig, i64),
}

/// The complete owner-editable timing allow-list. Every minimum is one.
pub const TIMING_KEYS: [TimingKey; 6] = [
    TimingKey {
        name: "lease_build_minutes",
        unit: "minutes",
        max: 10_080,
        read: |cfg| cfg.lease_build_minutes,
        write: |cfg, value| cfg.lease_build_minutes = value,
    },
    TimingKey {
        name: "lease_review_minutes",
        unit: "minutes",
        max: 10_080,
        read: |cfg| cfg.lease_review_minutes,
        write: |cfg, value| cfg.lease_review_minutes = value,
    },
    TimingKey {
        name: "inactivity_minutes",
        unit: "minutes",
        max: 10_080,
        read: |cfg| cfg.inactivity_minutes,
        write: |cfg, value| cfg.inactivity_minutes = value,
    },
    TimingKey {
        name: "max_leased_per_harness",
        unit: "leases",
        max: 100,
        read: |cfg| cfg.max_leased_per_harness,
        write: |cfg, value| cfg.max_leased_per_harness = value,
    },
    TimingKey {
        name: "approval_reminder_hours",
        unit: "hours",
        max: 8_760,
        read: |cfg| cfg.approval_reminder_hours,
        write: |cfg, value| cfg.approval_reminder_hours = value,
    },
    TimingKey {
        name: "device_idle_days",
        unit: "days",
        max: 365,
        read: |cfg| cfg.device_idle_days,
        write: |cfg, value| cfg.device_idle_days = value,
    },
];

#[cfg(test)]
mod timing_tests {
    use super::{DaemonConfig, TIMING_KEYS};

    #[test]
    fn owner_timing_allow_list_matches_daemon_defaults() {
        let defaults = DaemonConfig::default();
        assert_eq!(
            TIMING_KEYS.map(|key| (key.name, (key.read)(&defaults))),
            [
                ("lease_build_minutes", 120),
                ("lease_review_minutes", 30),
                ("inactivity_minutes", 40),
                ("max_leased_per_harness", 2),
                ("approval_reminder_hours", 24),
                ("device_idle_days", 90),
            ]
        );
    }
}

/// Daemon configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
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
    /// Named content adapters. `sqlite` is available when the map omits it.
    #[serde(default)]
    pub adapters: BTreeMap<String, AdapterConfig>,
    /// Scheduled backup mirror. Empty targets disable it.
    #[serde(default)]
    pub backup: BackupConfig,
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
            adapters: BTreeMap::new(),
            backup: BackupConfig::default(),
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
    /// Max papercut reports per session per UTC day (20).
    pub max_papercuts_per_session_per_day: usize,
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
            max_papercuts_per_session_per_day: 20,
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
    /// Kind group or kind name to content adapter name. Absent means SQLite
    /// for every content kind.
    #[serde(default)]
    pub content: BTreeMap<String, String>,
    /// Selection defaults for this project's product canon.
    #[serde(default)]
    pub canon: CanonConfig,
    /// Explicit, direct sources of approved product documents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inherits: Vec<Inheritance>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
/// A direct source and its selected product kinds.
pub struct Inheritance {
    /// Hosted project name.
    pub from: String,
    /// Whole product kinds eligible for inheritance.
    pub kinds: Vec<String>,
}

/// Project settings for the block delivered to builders and reviewers.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CanonConfig {
    /// Maximum estimated tokens for extract text. Zero keeps only diagnostics.
    pub budget_tokens: usize,
    /// Include approved vision principles and non-goals on every task and epic.
    pub vision_always_on: bool,
}

impl Default for CanonConfig {
    fn default() -> Self {
        Self {
            budget_tokens: 4_000,
            vision_always_on: false,
        }
    }
}

/// One named content adapter in `daemon.yaml`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AdapterConfig {
    /// Adapter type, such as `sqlite`. Written as `type` in YAML.
    #[serde(rename = "type", default)]
    pub type_name: String,
    /// Base URL for a remote adapter.
    #[serde(default)]
    pub base_url: Option<String>,
    /// Remote space or workspace id.
    #[serde(default)]
    pub space: Option<String>,
    /// Environment variable that holds the credential. The value is a name, not a secret.
    #[serde(default)]
    pub api_key_env: Option<String>,
    /// Remote API version string.
    #[serde(default)]
    pub api_version: Option<String>,
    /// Unrecognised keys. A credential written here is refused.
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, serde_yaml::Value>,
}

/// Backup mirror configuration under `backup:`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupConfig {
    /// Destinations. One failure does not cancel the others.
    pub targets: Vec<BackupTarget>,
    /// Cron expression for snapshots, UTC, five fields. Absent means manual only.
    pub schedule: Option<String>,
    /// Minutes between NDJSON tail refreshes. 0 disables the tail schedule.
    pub tail_every_minutes: i64,
    /// How many daily and weekly sets to keep.
    pub keep: BackupKeep,
    /// `projects` is always snapshotted. `devices` and `tokens` are opt-in.
    #[serde(default = "default_backup_include")]
    pub include: Vec<String>,
}

fn default_backup_include() -> Vec<String> {
    vec!["projects".into()]
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self {
            targets: Vec::new(),
            schedule: None,
            tail_every_minutes: 0,
            keep: BackupKeep::default(),
            include: default_backup_include(),
        }
    }
}

impl BackupConfig {
    /// Whether `name` is listed in `include`.
    #[must_use]
    pub fn includes(&self, name: &str) -> bool {
        self.include.iter().any(|item| item == name)
    }
}

/// One backup destination. `command` takes `argv`, not a shell string.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupTarget {
    /// Name shown in status and settings.
    pub name: String,
    /// `dir` or `command`. Written as `type` in YAML.
    #[serde(rename = "type")]
    pub type_name: String,
    /// Directory for a `dir` target.
    #[serde(default)]
    pub path: Option<String>,
    /// Argument vector for a `command` target. The daemon does not pass it through a shell.
    #[serde(default)]
    pub argv: Vec<String>,
}

/// Retention counts. The newest set and the newest verified set are always kept.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupKeep {
    /// Newest set of each of this many distinct UTC days.
    pub daily: u32,
    /// Newest set of each of this many distinct ISO weeks.
    pub weekly: u32,
}

impl Default for BackupKeep {
    fn default() -> Self {
        Self {
            daily: 7,
            weekly: 4,
        }
    }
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
        Self::load_checked(path, false)
    }

    /// Load for offline diagnostics, allowing references to absent projects.
    ///
    /// # Errors
    ///
    /// Returns configuration errors other than absent inheritance sources.
    pub fn load_for_doctor(path: &Path) -> Result<Self, String> {
        Self::load_checked(path, true)
    }

    fn load_checked(path: &Path, allow_missing: bool) -> Result<Self, String> {
        if !path.exists() {
            return Ok(DaemonConfig::default());
        }
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("E-CFG-001: read {}: {}", path.display(), e))?;
        let mut cfg: Self = serde_yaml::from_str(&text).map_err(|e| {
            let message = e.to_string();
            if message.starts_with("unknown field `") {
                return format!(
                    "E-CFG-082: {}: {message}; correct or remove the top-level key",
                    path.display()
                );
            }
            let code = if message.contains(".inherits[") && message.contains("unknown field") {
                "E-CFG-067"
            } else {
                "E-CFG-002"
            };
            format!("{code}: parse {}: {message}", path.display())
        })?;
        cfg.validate_inheritance(path, &text, allow_missing)?;
        if let (Some(parent), Some(library)) = (path.parent(), &mut cfg.roles_library) {
            *library = parent.join(&*library);
        }
        Ok(cfg)
    }

    /// Projects configured to inherit a source, optionally filtered by kind.
    #[must_use]
    pub fn inherited_by(&self, source: &str, kind: Option<&str>) -> Vec<serde_json::Value> {
        self.projects
            .iter()
            .filter_map(|project| {
                let rule = project.inherits.iter().find(|rule| {
                    rule.from == source
                        && kind.is_none_or(|kind| rule.kinds.iter().any(|entry| entry == kind))
                })?;
                Some(serde_json::json!({"project": project.name, "kinds": rule.kinds}))
            })
            .collect()
    }

    fn validate_inheritance(
        &self,
        path: &Path,
        text: &str,
        allow_missing: bool,
    ) -> Result<(), String> {
        use std::collections::BTreeSet;
        let mut projects: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for project in &self.projects {
            projects
                .entry(&project.name)
                .or_default()
                .extend(project.inherits.iter().map(|rule| rule.from.as_str()));
        }
        for project in &self.projects {
            let mut seen = BTreeSet::new();
            for rule in &project.inherits {
                let error = if rule.from == project.name {
                    Some(("E-CFG-062", "project inherits itself"))
                } else if !allow_missing && !projects.contains_key(rule.from.as_str()) {
                    Some(("E-CFG-061", "source project is unknown"))
                } else if !seen.insert(&rule.from) {
                    Some(("E-CFG-066", "source project is listed twice"))
                } else if rule.kinds.is_empty() {
                    Some(("E-CFG-065", "kinds must be non-empty"))
                } else if rule
                    .kinds
                    .iter()
                    .any(|kind| kind == "memory" || !crate::product::is_product_kind(kind))
                {
                    Some((
                        "E-CFG-064",
                        "kinds must contain only vision, decision, persona, design, experience or goal",
                    ))
                } else if reaches(&projects, &rule.from, &project.name) {
                    Some(("E-CFG-063", "inheritance cycle"))
                } else {
                    None
                };
                if let Some((code, message)) = error {
                    let line = text
                        .lines()
                        .position(|line| {
                            line.split_once("from:").is_some_and(|(_, source)| {
                                source.split('#').next().is_some_and(|source| {
                                    source.trim().trim_matches(['\'', '"']) == rule.from
                                })
                            })
                        })
                        .map_or(1, |index| index + 1);
                    return Err(format!(
                        "{code}: {}:{line}: project {} inherits {}: {message}",
                        path.display(),
                        project.name,
                        rule.from
                    ));
                }
            }
        }
        Ok(())
    }
}

fn reaches(projects: &BTreeMap<&str, Vec<&str>>, source: &str, target: &str) -> bool {
    let mut pending = vec![source];
    let mut visited = std::collections::BTreeSet::new();
    while let Some(name) = pending.pop() {
        if name == target {
            return true;
        }
        if visited.insert(name) {
            if let Some(sources) = projects.get(name) {
                pending.extend(sources.iter().copied());
            }
        }
    }
    false
}
