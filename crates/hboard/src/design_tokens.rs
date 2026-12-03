//! `hboard tokens export` reads the approved design mirror offline.

use hboard_core::config::{self, DaemonConfig};
use std::path::Path;

/// Export one project's approved design tokens.
///
/// The text already ends with a newline. `format` is `json`, `css`, or `dtcg`.
///
/// # Errors
///
/// Returns an error when `daemon.yaml` has no such project, the database
/// cannot be opened, or no approved design revision matches.
pub fn export_approved(
    home: &Path,
    project: &str,
    format: &str,
    revision: Option<&str>,
) -> Result<String, Box<dyn std::error::Error>> {
    let cfg = DaemonConfig::load(&home.join(".hboard/daemon.yaml"))
        .map_err(|error| format!("daemon.yaml: {error}"))?;
    let projects = daemon_projects(home, &cfg);
    let selected = projects
        .into_iter()
        .find(|item| item.name == project)
        .ok_or_else(|| format!("no project '{project}' in daemon.yaml"))?;
    let store = hboard_sqlite::SqliteStore::open(&selected.db_path)?;
    hboard_core::product::export_approved_tokens(&store, project, revision, format)
        .map_err(|error| format!("{}: {} {}", error.code, error.rule, error.next).into())
}

fn daemon_projects(home: &Path, cfg: &DaemonConfig) -> Vec<config::daemon::ProjectConfig> {
    if cfg.projects.is_empty() {
        vec![config::daemon::ProjectConfig {
            name: "default".into(),
            repo_path: ".".into(),
            git_remote: None,
            trunk: "main".into(),
            adapter: "sqlite".into(),
            db_path: format!("{}/.hboard/default/board.db", home.display()),
            config_dir: None,
            content: std::collections::BTreeMap::new(),
            canon: hboard_core::config::daemon::CanonConfig::default(),
            inherits: Vec::new(),
        }]
    } else {
        cfg.projects.clone()
    }
}
