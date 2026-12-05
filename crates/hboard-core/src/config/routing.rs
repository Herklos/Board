//! Content routing in `daemon.yaml` (PL-12).
//!
//! A project with no `content` map uses the SQLite content store for every
//! kind. Only the `sqlite` adapter type is built. Tests register extra types
//! on an [`AdapterCatalog`].

use std::collections::{BTreeMap, BTreeSet};

use super::daemon::{AdapterConfig, DaemonConfig, ProjectConfig};
use super::validator::Problem;
use crate::store::content::{capability_names, sqlite_content_capabilities, ContentCapabilities};

/// Kind groups from plan 03. A `content` key may be one of these or a kind name.
const GROUPS: &[(&str, &[&str])] = &[
    (
        "roadmap",
        &[
            "phase",
            "epic",
            "release",
            "milestone",
            "risk",
            "idea",
            "roadmap_phase",
        ],
    ),
    (
        "product",
        &[
            "vision",
            "decision",
            "persona",
            "design",
            "experience",
            "goal",
            "memory",
        ],
    ),
];

const CREDENTIAL_KEYS: &[&str] = &["api_key", "token", "password", "secret", "credential"];

/// Whether `key` is a content group or a content kind.
#[must_use]
pub fn known_content_key(key: &str) -> bool {
    if key == "default" || GROUPS.iter().any(|(group, _)| *group == key) {
        return true;
    }
    GROUPS.iter().any(|(_, kinds)| kinds.contains(&key))
}

/// What one adapter type claims it can do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterProfile {
    /// The type is linked into this binary.
    pub built: bool,
    /// The type can be the engine store (atomic transactions).
    pub transactions: bool,
    /// Content capabilities the type reports.
    pub capabilities: ContentCapabilities,
}

impl AdapterProfile {
    /// The built-in SQLite profile.
    #[must_use]
    pub fn sqlite() -> Self {
        Self {
            built: true,
            transactions: true,
            capabilities: sqlite_content_capabilities(),
        }
    }
}

/// Adapter types the process knows. Production uses [`AdapterCatalog::builtin`].
#[derive(Debug, Clone, Default)]
pub struct AdapterCatalog {
    types: BTreeMap<String, AdapterProfile>,
}

impl AdapterCatalog {
    /// SQLite only. Any other type is not built.
    #[must_use]
    pub fn builtin() -> Self {
        Self {
            types: BTreeMap::new(),
        }
    }

    /// Register a type for tests. `sqlite` stays the built-in profile.
    pub fn register(&mut self, type_name: impl Into<String>, profile: AdapterProfile) {
        let type_name = type_name.into();
        if type_name != "sqlite" {
            self.types.insert(type_name, profile);
        }
    }

    /// Profile for `type_name`. Unknown types are not built.
    #[must_use]
    pub fn profile(&self, type_name: &str) -> AdapterProfile {
        if type_name == "sqlite" {
            return AdapterProfile::sqlite();
        }
        self.types
            .get(type_name)
            .cloned()
            .unwrap_or_else(|| AdapterProfile {
                built: false,
                transactions: false,
                capabilities: ContentCapabilities::default(),
            })
    }
}

/// One routed content group, for settings and doctor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteView {
    /// Group or kind key. `default` is the fallback.
    pub group: String,
    /// Adapter name from the config, or `sqlite`.
    pub adapter: String,
    /// Capability names the resolved type reports.
    pub capabilities: Vec<&'static str>,
}

/// Routed groups for one project. An empty `content` map is `default` -> sqlite.
#[must_use]
pub fn route_views(project: &ProjectConfig, cfg: &DaemonConfig) -> Vec<RouteView> {
    route_views_with(project, cfg, &AdapterCatalog::builtin())
}

/// [`route_views`] against a caller-supplied catalog.
#[must_use]
pub fn route_views_with(
    project: &ProjectConfig,
    cfg: &DaemonConfig,
    catalog: &AdapterCatalog,
) -> Vec<RouteView> {
    let mut views = Vec::new();
    if !project.content.contains_key("default") {
        views.push(view_for("default", "sqlite", cfg, catalog));
    }
    for (group, adapter) in &project.content {
        views.push(view_for(group, adapter, cfg, catalog));
    }
    views
}

fn view_for(group: &str, adapter: &str, cfg: &DaemonConfig, catalog: &AdapterCatalog) -> RouteView {
    let capabilities = resolve_named(adapter, cfg, catalog)
        .map_or_default(|resolved| capability_names(resolved.profile.capabilities));
    RouteView {
        group: group.to_string(),
        adapter: adapter.to_string(),
        capabilities,
    }
}

struct Resolved {
    type_name: String,
    profile: AdapterProfile,
}

fn resolve_named(name: &str, cfg: &DaemonConfig, catalog: &AdapterCatalog) -> Option<Resolved> {
    if let Some(adapter) = cfg.adapters.get(name) {
        let type_name = adapter_type_name(name, adapter);
        return Some(Resolved {
            profile: catalog.profile(&type_name),
            type_name,
        });
    }
    if name == "sqlite" {
        return Some(Resolved {
            type_name: "sqlite".into(),
            profile: catalog.profile("sqlite"),
        });
    }
    None
}

fn adapter_type_name(name: &str, adapter: &AdapterConfig) -> String {
    if !adapter.type_name.is_empty() {
        return adapter.type_name.clone();
    }
    adapter
        .extra
        .get("type")
        .and_then(serde_yaml::Value::as_str)
        .filter(|value| !value.is_empty())
        .map_or_else(|| name.to_string(), ToString::to_string)
}

fn line_of(text: &str, needle: &str) -> usize {
    text.lines()
        .position(|line| line.contains(needle))
        .map_or(0, |index| index.saturating_add(1))
}

fn problem(file: &str, text: &str, needle: &str, message: String) -> Problem {
    Problem {
        file: file.to_string(),
        line: line_of(text, needle),
        message,
    }
}

fn missing_capability(caps: ContentCapabilities) -> Option<&'static str> {
    if !caps.durable_write {
        return Some("durable_write");
    }
    if !caps.markdown_body {
        return Some("markdown_body");
    }
    if !caps.typed_links {
        return Some("typed_links");
    }
    None
}

/// Validate content routes, the engine adapter, and credentials in `cfg`.
///
/// `file` is the path printed in `file:line: message`. `text` is the YAML
/// source used for line numbers. `catalog` supplies types beyond SQLite.
#[must_use]
pub fn validate_routing(
    file: &str,
    text: &str,
    cfg: &DaemonConfig,
    catalog: &AdapterCatalog,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    for adapter in cfg.adapters.values() {
        for key in adapter.extra.keys() {
            if CREDENTIAL_KEYS.contains(&key.as_str()) {
                problems.push(problem(
                    file,
                    text,
                    &format!("{key}:"),
                    format!(
                        "E-CFG-053: credential '{key}' is written in the file; use an environment variable name"
                    ),
                ));
            }
        }
    }
    for project in &cfg.projects {
        problems.extend(validate_engine(file, text, project, cfg, catalog));
        problems.extend(validate_content(file, text, project, cfg, catalog));
    }
    problems
}

fn validate_engine(
    file: &str,
    text: &str,
    project: &ProjectConfig,
    cfg: &DaemonConfig,
    catalog: &AdapterCatalog,
) -> Vec<Problem> {
    let name = project.adapter.as_str();
    let needle = format!("adapter: {name}");
    let Some(resolved) = resolve_named(name, cfg, catalog) else {
        return vec![problem(
            file,
            text,
            &needle,
            format!("E-CFG-050: unknown adapter '{name}'"),
        )];
    };
    if !resolved.profile.built {
        let type_needle = format!("type: {}", resolved.type_name);
        return vec![problem(
            file,
            text,
            &type_needle,
            format!(
                "E-CFG-055: adapter type '{}' is not built",
                resolved.type_name
            ),
        )];
    }
    if !resolved.profile.transactions {
        return vec![problem(
            file,
            text,
            &needle,
            format!("E-CFG-052: engine adapter '{name}' does not report transactions"),
        )];
    }
    Vec::new()
}

fn validate_content(
    file: &str,
    text: &str,
    project: &ProjectConfig,
    cfg: &DaemonConfig,
    catalog: &AdapterCatalog,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (group, adapter_name) in &project.content {
        if !known_content_key(group) {
            problems.push(problem(
                file,
                text,
                &format!("{group}:"),
                format!("E-CFG-054: content group '{group}' names a kind that does not exist"),
            ));
            continue;
        }
        let Some(resolved) = resolve_named(adapter_name, cfg, catalog) else {
            problems.push(problem(
                file,
                text,
                &format!("{group}:"),
                format!("E-CFG-050: unknown adapter '{adapter_name}'"),
            ));
            continue;
        };
        if !resolved.profile.built {
            problems.push(problem(
                file,
                text,
                &format!("type: {}", resolved.type_name),
                format!(
                    "E-CFG-055: adapter type '{}' is not built",
                    resolved.type_name
                ),
            ));
            continue;
        }
        if let Some(cap) = missing_capability(resolved.profile.capabilities) {
            problems.push(problem(
                file,
                text,
                &format!("{group}:"),
                format!("E-CFG-051: adapter '{adapter_name}' lacks {cap} required by '{group}'"),
            ));
        }
    }
    problems
}

/// Adapter names used by one project's content routes, in name order.
#[must_use]
pub fn routed_adapter_names(project: &ProjectConfig, cfg: &DaemonConfig) -> Vec<String> {
    let mut names = BTreeSet::new();
    for view in route_views(project, cfg) {
        names.insert(view.adapter);
    }
    names.into_iter().collect()
}
