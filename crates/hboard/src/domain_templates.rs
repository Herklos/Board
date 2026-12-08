//! Project domain templates. The CLI and a future daemon route share this
//! module: read the embedded catalogue, plan an activation, apply it, or
//! remove one domain entry.

use hboard_core::config::validator::validate;
use hboard_core::config::workflows::BoardConfig;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

include!(concat!(env!("OUT_DIR"), "/templates_catalog.rs"));

/// How `domain add` chooses roles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoleSelection {
    /// Every role in the template.
    All,
    /// No roles. Workflows that need a role are reported and skipped.
    None,
    /// Explicit names.
    Named(Vec<String>),
    /// Recommended roles. `init --domain` uses this.
    Recommended,
}

/// One activation of a template into a project directory.
#[derive(Debug, Clone)]
pub struct Activation {
    /// Template name.
    pub domain: String,
    /// Roles to consider.
    pub roles: RoleSelection,
    /// `{{name}}` values.
    pub params: BTreeMap<String, String>,
}

/// What an activation changed.
#[derive(Debug, Clone, Default)]
pub struct ActivationReport {
    /// Files left untouched because they already existed.
    pub conflicts: Vec<String>,
    /// Workflows not written, with the reason.
    pub skipped: Vec<(String, String)>,
    /// True when at least one file changed.
    pub wrote: bool,
}

#[derive(Debug, Deserialize)]
struct TemplateDoc {
    name: String,
    domain: serde_yaml::Value,
    #[serde(default)]
    teams: BTreeMap<String, TeamDoc>,
    #[serde(default)]
    roles: Vec<RoleDoc>,
    #[serde(default)]
    parameters: Vec<ParamDoc>,
}

#[derive(Debug, Deserialize)]
struct TeamDoc {
    roles: Vec<String>,
    workflows: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RoleDoc {
    name: String,
    description: String,
    recommended: bool,
}

#[derive(Debug, Deserialize)]
struct ParamDoc {
    name: String,
    description: String,
}

struct Catalogue {
    templates: BTreeMap<String, TemplateDoc>,
    files: BTreeMap<String, &'static [u8]>,
    families: String,
}

/// Write `roles.yaml` and `teams.yaml` when those files are absent.
///
/// # Errors
/// Returns an I/O error when a directory or file cannot be created.
pub fn write_minimal(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let roles = dir.join("roles.yaml");
    if !roles.exists() {
        std::fs::write(&roles, "roles: {}\n")?;
    }
    let teams = dir.join("teams.yaml");
    if !teams.exists() {
        std::fs::write(&teams, "teams: {}\n")?;
    }
    Ok(())
}

/// Names of the embedded templates, in catalogue order.
///
/// # Errors
/// Returns an error when a template document cannot be parsed.
pub fn template_names() -> Result<Vec<String>, String> {
    Ok(load_catalogue()?.templates.keys().cloned().collect())
}

/// Text for `hboard domain list`.
///
/// # Errors
/// Returns an error when the catalogue or the project config cannot be read.
pub fn list_text(project: &Path) -> Result<String, String> {
    let catalogue = load_catalogue()?;
    let board_dir = project.join(".hboard");
    let activated = activated_names(&board_dir)?;
    let present_roles = role_names(&board_dir, None);
    let local = local_dependencies(&board_dir, None);
    let mut lines = Vec::new();
    for (name, template) in &catalogue.templates {
        let on = activated.contains(name);
        let state = if on { "activated" } else { "available" };
        let roles: Vec<&str> = template
            .roles
            .iter()
            .filter(|role| present_roles.contains(&role.name))
            .map(|role| role.name.as_str())
            .collect();
        let playable = playable_workflows(template, &catalogue, &present_roles, &local);
        lines.push(format!(
            "{name}\t{state}\troles: {}\tworkflows: {}",
            join_or_dash(&roles),
            join_or_dash(&playable.iter().map(String::as_str).collect::<Vec<_>>(),)
        ));
    }
    Ok(lines.join("\n"))
}

/// Confirm an interactive reply. `None` is EOF and does not accept the proposal.
///
/// # Errors
/// Returns an error when the reply is empty or EOF.
pub fn selection_from_reply(reply: Option<&str>) -> Result<RoleSelection, String> {
    let Some(reply) = reply else {
        return Err("confirmation required; pass --roles, --all-roles, or --no-roles".into());
    };
    let trimmed = reply.trim();
    if trimmed.is_empty() {
        return Err("confirmation required; pass --roles, --all-roles, or --no-roles".into());
    }
    if trimmed.eq_ignore_ascii_case("none") {
        return Ok(RoleSelection::None);
    }
    if trimmed.eq_ignore_ascii_case("y") {
        return Ok(RoleSelection::Recommended);
    }
    let names = trimmed
        .split(',')
        .map(|part| part.trim().to_owned())
        .filter(|part| !part.is_empty())
        .collect();
    Ok(RoleSelection::Named(names))
}

/// Activate one template. On validation failure every write from this call is removed.
///
/// # Errors
/// Returns an error when the selection is unplayable, a parameter is missing,
/// or the project cannot be read or written.
pub fn activate(project: &Path, request: &Activation) -> Result<ActivationReport, String> {
    activate_with(project, &project.join(".hboard"), None, request)
}

/// Check one activation without writing.
///
/// # Errors
/// Returns the same errors as [`activate_with`] for an unknown template, an
/// unplayable role set, or a missing parameter.
pub fn preflight(
    project: &Path,
    board: &Path,
    library: Option<&Path>,
    request: &Activation,
) -> Result<(), String> {
    activate_inner(project, board, library, request, false).map(|_| ())
}

/// Activate into `board`, validating with the daemon roles library when set.
///
/// # Errors
/// Returns an error when the selection is unplayable, a parameter is missing,
/// or the project cannot be read or written.
pub fn activate_with(
    project: &Path,
    board: &Path,
    library: Option<&Path>,
    request: &Activation,
) -> Result<ActivationReport, String> {
    activate_inner(project, board, library, request, true)
}

fn activate_inner(
    project: &Path,
    board: &Path,
    library: Option<&Path>,
    request: &Activation,
    commit: bool,
) -> Result<ActivationReport, String> {
    let catalogue = load_catalogue()?;
    let template = catalogue
        .templates
        .get(&request.domain)
        .ok_or_else(|| format!("unknown domain template '{}'", request.domain))?;
    let existing = role_names(board, library);
    let local = local_dependencies(board, library);
    let selected = match &request.roles {
        RoleSelection::All => template
            .roles
            .iter()
            .map(|role| role.name.clone())
            .collect(),
        RoleSelection::None => BTreeSet::new(),
        RoleSelection::Recommended => template
            .roles
            .iter()
            .filter(|role| role.recommended)
            .map(|role| role.name.clone())
            .collect(),
        RoleSelection::Named(names) => {
            let known: BTreeSet<&str> = template
                .roles
                .iter()
                .map(|role| role.name.as_str())
                .collect();
            for name in names {
                if !known.contains(name.as_str()) {
                    return Err(format!(
                        "role '{name}' is not in template '{}'",
                        template.name
                    ));
                }
            }
            names.iter().cloned().collect()
        }
    };
    let (playable, skipped) =
        classify_workflows(template, &catalogue, &selected, &existing, &local);
    if request.roles != RoleSelection::None
        && !template_workflows(template).is_empty()
        && playable.is_empty()
    {
        let why = if skipped.is_empty() {
            "no workflow is playable with this role set".to_string()
        } else {
            skipped
                .iter()
                .map(|(name, reason)| format!("{name}: {reason}"))
                .collect::<Vec<_>>()
                .join("; ")
        };
        return Err(format!(
            "refusing role set for '{}'; workflows not added: {why}",
            template.name
        ));
    }
    let add_roles: BTreeSet<String> = selected
        .iter()
        .filter(|name| role_is_safe(template, &catalogue, name, &selected, &existing, &local))
        .cloned()
        .collect();
    let params = resolve_params(template, &catalogue, &add_roles, &request.params, project)?;
    let plan = build_plan(&catalogue, template, &add_roles, &playable, &params, board)?;
    let mut report = ActivationReport {
        conflicts: plan.conflicts,
        skipped,
        wrote: false,
    };
    if !commit || plan.writes.is_empty() {
        return Ok(report);
    }
    apply_writes(board, library, &plan.writes)?;
    report.wrote = true;
    Ok(report)
}

/// Remove one domain entry. Roles, skills, and workflows stay on disk.
///
/// # Errors
/// Returns an error when an open record still belongs to the domain, or the
/// catalog cannot be written.
pub fn remove_domain(
    project: &Path,
    domain: &str,
    open_ids: &[String],
) -> Result<Vec<String>, String> {
    remove_at(&project.join(".hboard"), domain, open_ids)
}

/// Remove a domain entry from an explicit board directory.
///
/// # Errors
/// Returns an error when an open record still belongs to the domain, or the
/// catalog cannot be written.
pub fn remove_at(board: &Path, domain: &str, open_ids: &[String]) -> Result<Vec<String>, String> {
    if !open_ids.is_empty() {
        let shown: Vec<&str> = open_ids.iter().take(20).map(String::as_str).collect();
        return Err(format!(
            "domain '{domain}' still has open records: {}",
            shown.join(", ")
        ));
    }
    let path = board.join("domains.yaml");
    let text = std::fs::read_to_string(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!("domain '{domain}' is not activated")
        } else {
            format!("E-CFG-001: {}: {error}", path.display())
        }
    })?;
    let mut value: serde_yaml::Value = serde_yaml::from_str(&text)
        .map_err(|error| format!("E-CFG-002: {}: {error}", path.display()))?;
    let Some(map) = value.as_mapping_mut() else {
        return Err(format!(
            "E-CFG-002: {}: domains.yaml is not a mapping",
            path.display()
        ));
    };
    let domains_key = serde_yaml::Value::String("domains".into());
    let Some(domains) = map
        .get_mut(&domains_key)
        .and_then(serde_yaml::Value::as_mapping_mut)
    else {
        return Err(format!("domain '{domain}' is not activated"));
    };
    let key = serde_yaml::Value::String(domain.to_owned());
    if domains.remove(&key).is_none() {
        return Err(format!("domain '{domain}' is not activated"));
    }
    let remaining: Vec<String> = domains
        .keys()
        .filter_map(serde_yaml::Value::as_str)
        .map(str::to_owned)
        .collect();
    let unused = unused_assets(board, domain, &remaining)?;
    if remaining.is_empty() {
        std::fs::remove_file(&path).map_err(|error| error.to_string())?;
        return Ok(unused);
    }
    let default_key = serde_yaml::Value::String("default_domain".into());
    let current = map
        .get(&default_key)
        .and_then(serde_yaml::Value::as_str)
        .unwrap_or("");
    if current == domain || current.is_empty() {
        if let Some(first) = remaining.first() {
            map.insert(default_key, serde_yaml::Value::String(first.clone()));
        }
    }
    let rendered = render_yaml(&value)?;
    atomic_write(&path, rendered.as_bytes()).map_err(|error| error.to_string())?;
    Ok(unused)
}

/// Open record ids for `domain` in `db_path`, at most a caller's later cap.
///
/// # Errors
/// Returns an error when the database cannot be read.
pub fn open_record_ids(db_path: &Path, project: &str, domain: &str) -> Result<Vec<String>, String> {
    hboard_sqlite::read_open_domain_records(db_path, project, domain)
        .map_err(|error| error.to_string())
}

/// Propose `check` from a project manifest.
#[must_use]
pub fn detect_check(project: &Path) -> Option<&'static str> {
    if project.join("Cargo.toml").is_file() {
        Some("cargo test")
    } else if project.join("package.json").is_file() {
        Some("npm test")
    } else if project.join("pyproject.toml").is_file() {
        Some("pytest")
    } else if project.join("go.mod").is_file() {
        Some("go test ./...")
    } else {
        None
    }
}

/// Role lines for an interactive prompt.
///
/// # Errors
/// Returns an error when the template name is unknown.
pub fn role_prompt(domain: &str) -> Result<String, String> {
    let catalogue = load_catalogue()?;
    let template = catalogue
        .templates
        .get(domain)
        .ok_or_else(|| format!("unknown domain template '{domain}'"))?;
    let mut lines = vec![format!("roles in {domain}:")];
    for role in &template.roles {
        let mark = if role.recommended {
            "recommended"
        } else {
            "optional"
        };
        lines.push(format!("  [{mark}] {} — {}", role.name, role.description));
    }
    lines.push(
        "recommended roles are proposed; nothing is added until you confirm (y) or type a comma-separated list, or 'none'"
            .into(),
    );
    Ok(lines.join("\n"))
}

/// Parameter lines that still need a value.
///
/// # Errors
/// Returns an error when the template name is unknown.
pub fn missing_param_prompts(
    domain: &str,
    provided: &BTreeMap<String, String>,
    project: &Path,
) -> Result<Vec<(String, String, Option<String>)>, String> {
    let catalogue = load_catalogue()?;
    let template = catalogue
        .templates
        .get(domain)
        .ok_or_else(|| format!("unknown domain template '{domain}'"))?;
    let mut out = Vec::new();
    for param in &template.parameters {
        if provided.contains_key(&param.name) {
            continue;
        }
        let detected = (param.name == "check")
            .then(|| detect_check(project))
            .flatten();
        out.push((
            param.name.clone(),
            param.description.clone(),
            detected.map(str::to_owned),
        ));
    }
    Ok(out)
}

struct Plan {
    writes: Vec<(PathBuf, Vec<u8>)>,
    conflicts: Vec<String>,
}

fn load_catalogue() -> Result<Catalogue, String> {
    let files: BTreeMap<String, &'static [u8]> = TEMPLATE_FILES
        .iter()
        .map(|(rel, bytes)| ((*rel).to_owned(), *bytes))
        .collect();
    let families = files
        .get("families.yaml")
        .map_or_default(|bytes| String::from_utf8_lossy(bytes).into_owned());
    let mut templates = BTreeMap::new();
    for (rel, bytes) in &files {
        if rel.ends_with("/template.yaml") {
            let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
            let doc: TemplateDoc =
                serde_yaml::from_str(text).map_err(|error| format!("template {rel}: {error}"))?;
            templates.insert(doc.name.clone(), doc);
        }
    }
    if templates.is_empty() {
        return Err("embedded domain catalogue is empty".into());
    }
    Ok(Catalogue {
        templates,
        files,
        families,
    })
}

fn activated_names(board: &Path) -> Result<BTreeSet<String>, String> {
    let path = board.join("domains.yaml");
    if !path.is_file() {
        return Ok(BTreeSet::new());
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("E-CFG-001: {}: {error}", path.display()))?;
    let value: serde_yaml::Value = serde_yaml::from_str(&text)
        .map_err(|error| format!("E-CFG-002: {}: {error}", path.display()))?;
    let Some(domains) = value.get("domains").and_then(serde_yaml::Value::as_mapping) else {
        return Ok(BTreeSet::new());
    };
    Ok(domains
        .keys()
        .filter_map(serde_yaml::Value::as_str)
        .map(str::to_owned)
        .collect())
}

fn role_names(board: &Path, library: Option<&Path>) -> BTreeSet<String> {
    BoardConfig::load_with_library(board, library)
        .map_or_default(|cfg| cfg.roles.roles.keys().cloned().collect())
}

fn local_dependencies(board: &Path, library: Option<&Path>) -> BTreeMap<String, Option<String>> {
    BoardConfig::load_with_library(board, library).map_or_default(|cfg| {
        cfg.roles
            .roles
            .into_iter()
            .map(|(name, role)| (name, role.independent_of))
            .collect()
    })
}

fn template_workflows(template: &TemplateDoc) -> Vec<String> {
    template
        .domain
        .get("workflows")
        .and_then(serde_yaml::Value::as_sequence)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(serde_yaml::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

fn file_text<'a>(catalogue: &'a Catalogue, rel: &str) -> Result<&'a str, String> {
    let bytes = catalogue
        .files
        .get(rel)
        .ok_or_else(|| format!("missing template file {rel}"))?;
    std::str::from_utf8(bytes).map_err(|error| error.to_string())
}

fn step_roles(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim().trim_start_matches("- ").trim();
        let Some(rest) = trimmed.strip_prefix("step:") else {
            continue;
        };
        let token = rest.trim().trim_matches('"');
        if let Some((role, _)) = token.split_once('.') {
            if !names.contains(&role.to_owned()) {
                names.push(role.to_owned());
            }
        }
    }
    names
}

fn independent_of(catalogue: &Catalogue, template: &str, role: &str) -> Option<String> {
    let rel = format!("{template}/roles/{role}.yaml");
    let text = file_text(catalogue, &rel).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("independent_of:") {
            let value = rest.trim().trim_matches('"');
            if !value.is_empty() && value != "null" {
                return Some(value.to_owned());
            }
        }
    }
    None
}

fn classify_workflows(
    template: &TemplateDoc,
    catalogue: &Catalogue,
    selected: &BTreeSet<String>,
    existing: &BTreeSet<String>,
    local: &BTreeMap<String, Option<String>>,
) -> (BTreeSet<String>, Vec<(String, String)>) {
    let mut playable = BTreeSet::new();
    let mut skipped = Vec::new();
    let available: BTreeSet<String> = selected.union(existing).cloned().collect();
    for workflow in template_workflows(template) {
        let rel = format!("{}/workflows/{workflow}.yaml", template.name);
        let Ok(text) = file_text(catalogue, &rel) else {
            skipped.push((workflow, "template file missing".into()));
            continue;
        };
        let needed = step_roles(text);
        let mut reason = None;
        for role in &needed {
            if !available.contains(role) {
                reason = Some(format!("role '{role}' is absent"));
                break;
            }
            if let Some(dep) = role_dependency(catalogue, &template.name, role, local) {
                if !available.contains(&dep) {
                    reason = Some(format!(
                        "role '{role}' independent_of '{dep}' cannot be satisfied"
                    ));
                    break;
                }
            }
        }
        match reason {
            Some(reason) => skipped.push((workflow, reason)),
            None => {
                playable.insert(workflow);
            }
        }
    }
    (playable, skipped)
}

fn playable_workflows(
    template: &TemplateDoc,
    catalogue: &Catalogue,
    present: &BTreeSet<String>,
    local: &BTreeMap<String, Option<String>>,
) -> Vec<String> {
    classify_workflows(template, catalogue, present, &BTreeSet::new(), local)
        .0
        .into_iter()
        .collect()
}

fn role_dependency(
    catalogue: &Catalogue,
    template: &str,
    role: &str,
    local: &BTreeMap<String, Option<String>>,
) -> Option<String> {
    if let Some(dependency) = local.get(role) {
        return dependency.clone();
    }
    independent_of(catalogue, template, role)
}

fn role_is_safe(
    template: &TemplateDoc,
    catalogue: &Catalogue,
    role: &str,
    selected: &BTreeSet<String>,
    existing: &BTreeSet<String>,
    local: &BTreeMap<String, Option<String>>,
) -> bool {
    let available: BTreeSet<String> = selected.union(existing).cloned().collect();
    role_dependency(catalogue, &template.name, role, local)
        .is_none_or(|dep| available.contains(&dep))
}

fn resolve_params(
    template: &TemplateDoc,
    catalogue: &Catalogue,
    roles: &BTreeSet<String>,
    provided: &BTreeMap<String, String>,
    project: &Path,
) -> Result<BTreeMap<String, String>, String> {
    let mut needed = BTreeSet::new();
    let prefix = format!("{}/", template.name);
    for (rel, bytes) in &catalogue.files {
        let Some(rest) = rel.strip_prefix(&prefix) else {
            continue;
        };
        let include = rest.starts_with("workflows/")
            || rest.starts_with("skills/")
            || roles
                .iter()
                .any(|role| rest == format!("roles/{role}.yaml"));
        if !include {
            continue;
        }
        if let Ok(text) = std::str::from_utf8(bytes) {
            needed.extend(placeholders(text));
        }
    }
    let known: BTreeSet<&str> = template
        .parameters
        .iter()
        .map(|param| param.name.as_str())
        .collect();
    let mut resolved: BTreeMap<String, String> = provided
        .iter()
        .filter(|(key, _)| known.contains(key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    for name in &needed {
        if resolved.contains_key(name) {
            continue;
        }
        if name == "check" {
            if let Some(detected) = detect_check(project) {
                resolved.insert(name.clone(), detected.to_owned());
                continue;
            }
        }
        return Err(format!(
            "missing parameter '{name}' for template '{}'; pass --param {name}=VALUE",
            template.name
        ));
    }
    Ok(resolved)
}

fn placeholders(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let bytes = text.as_bytes();
    let mut index = 0;
    while index + 4 < bytes.len() {
        if bytes.get(index) == Some(&b'{') && bytes.get(index + 1) == Some(&b'{') {
            if let Some(end) = text[index + 2..].find("}}") {
                let name = text[index + 2..index + 2 + end].trim();
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    names.insert(name.to_owned());
                }
                index += 2 + end + 2;
                continue;
            }
        }
        index += 1;
    }
    names
}

fn substitute(text: &str, params: &BTreeMap<String, String>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err("unclosed '{{' in a template".into());
        };
        let name = after[..end].trim();
        let value = params
            .get(name)
            .ok_or_else(|| format!("missing parameter '{name}'"))?;
        if value.is_empty() {
            return Err(format!("parameter '{name}' is empty"));
        }
        out.push_str(value);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    if out.contains("{{") {
        return Err("unsubstituted parameter remains".into());
    }
    Ok(out)
}

fn build_plan(
    catalogue: &Catalogue,
    template: &TemplateDoc,
    roles: &BTreeSet<String>,
    workflows: &BTreeSet<String>,
    params: &BTreeMap<String, String>,
    board: &Path,
) -> Result<Plan, String> {
    let mut writes = Vec::new();
    let mut conflicts = Vec::new();
    plan_roles(
        catalogue,
        template,
        roles,
        params,
        board,
        &mut writes,
        &mut conflicts,
    )?;
    plan_teams(template, roles, workflows, board, &mut writes)?;
    plan_domain(template, workflows, board, &mut writes, &mut conflicts)?;
    plan_workflows(
        catalogue,
        template,
        workflows,
        params,
        board,
        &mut writes,
        &mut conflicts,
    )?;
    plan_skills(
        catalogue,
        template,
        params,
        board,
        &mut writes,
        &mut conflicts,
    )?;
    Ok(Plan { writes, conflicts })
}

fn plan_roles(
    catalogue: &Catalogue,
    template: &TemplateDoc,
    roles: &BTreeSet<String>,
    params: &BTreeMap<String, String>,
    board: &Path,
    writes: &mut Vec<(PathBuf, Vec<u8>)>,
    conflicts: &mut Vec<String>,
) -> Result<(), String> {
    let path = board.join("roles.yaml");
    let current = std::fs::read_to_string(&path).unwrap_or_else(|_| "roles: {}\n".into());
    let mut value: serde_yaml::Value = serde_yaml::from_str(&current)
        .map_err(|error| format!("E-CFG-002: {}: {error}", path.display()))?;
    let present: BTreeSet<String> = value
        .get("roles")
        .and_then(serde_yaml::Value::as_mapping)
        .map_or_default(|map| {
            map.keys()
                .filter_map(serde_yaml::Value::as_str)
                .map(str::to_owned)
                .collect()
        });
    let roles_key = serde_yaml::Value::String("roles".into());
    if value
        .get(&roles_key)
        .and_then(serde_yaml::Value::as_mapping)
        .is_none()
    {
        if let Some(map) = value.as_mapping_mut() {
            map.insert(
                roles_key.clone(),
                serde_yaml::Value::Mapping(serde_yaml::Mapping::new()),
            );
        }
    }
    let Some(role_map) = value
        .get_mut(&roles_key)
        .and_then(serde_yaml::Value::as_mapping_mut)
    else {
        return Err(format!("{} has no roles mapping", path.display()));
    };
    let mut added = false;
    for role in roles {
        if present.contains(role) {
            conflicts.push(format!("role {role} already present ({})", path.display()));
            continue;
        }
        let rel = format!("{}/roles/{role}.yaml", template.name);
        let mut body: serde_yaml::Value = serde_yaml::from_str(file_text(catalogue, &rel)?)
            .map_err(|error| format!("template {rel}: {error}"))?;
        substitute_value(&mut body, params)?;
        role_map.insert(serde_yaml::Value::String(role.clone()), body);
        added = true;
    }
    if !added {
        return Ok(());
    }
    let families_key = serde_yaml::Value::String("families".into());
    if value.get(&families_key).is_none() {
        let families: serde_yaml::Value = serde_yaml::from_str(&catalogue.families)
            .map_err(|error| format!("families.yaml: {error}"))?;
        if let Some(map) = value.as_mapping_mut() {
            if let Some(entries) = families.get(&families_key) {
                map.insert(families_key, entries.clone());
            }
        }
    }
    writes.push((path, render_yaml(&value)?.into_bytes()));
    Ok(())
}

fn substitute_value(
    value: &mut serde_yaml::Value,
    params: &BTreeMap<String, String>,
) -> Result<(), String> {
    match value {
        serde_yaml::Value::String(text) => {
            *text = substitute(text, params)?;
        }
        serde_yaml::Value::Sequence(items) => {
            for item in items {
                substitute_value(item, params)?;
            }
        }
        serde_yaml::Value::Mapping(map) => {
            for item in map.values_mut() {
                substitute_value(item, params)?;
            }
        }
        serde_yaml::Value::Tagged(tagged) => substitute_value(&mut tagged.value, params)?,
        serde_yaml::Value::Null | serde_yaml::Value::Bool(_) | serde_yaml::Value::Number(_) => {}
    }
    Ok(())
}

fn plan_teams(
    template: &TemplateDoc,
    roles: &BTreeSet<String>,
    workflows: &BTreeSet<String>,
    board: &Path,
    writes: &mut Vec<(PathBuf, Vec<u8>)>,
) -> Result<(), String> {
    let path = board.join("teams.yaml");
    let current = std::fs::read_to_string(&path).unwrap_or_else(|_| "teams: {}\n".into());
    let mut value: serde_yaml::Value = serde_yaml::from_str(&current)
        .map_err(|error| format!("E-CFG-002: {}: {error}", path.display()))?;
    let teams_key = serde_yaml::Value::String("teams".into());
    if value
        .get(&teams_key)
        .and_then(serde_yaml::Value::as_mapping)
        .is_none()
    {
        if let Some(map) = value.as_mapping_mut() {
            map.insert(
                teams_key.clone(),
                serde_yaml::Value::Mapping(serde_yaml::Mapping::new()),
            );
        }
    }
    let mut changed = false;
    for (name, team) in &template.teams {
        let team_roles: Vec<String> = team
            .roles
            .iter()
            .filter(|role| roles.contains(*role))
            .cloned()
            .collect();
        let team_flows: Vec<String> = team
            .workflows
            .iter()
            .filter(|workflow| workflows.contains(*workflow))
            .cloned()
            .collect();
        if team_roles.is_empty() || team_flows.is_empty() {
            continue;
        }
        let Some(teams) = value
            .get_mut(&teams_key)
            .and_then(serde_yaml::Value::as_mapping_mut)
        else {
            return Err(format!("{} has no teams mapping", path.display()));
        };
        let key = serde_yaml::Value::String(name.clone());
        if let Some(existing) = teams.get_mut(&key) {
            union_strings(existing, "roles", &team_roles);
            union_strings(existing, "workflows", &team_flows);
        } else {
            let mut entry = serde_yaml::Mapping::new();
            entry.insert(
                serde_yaml::Value::String("roles".into()),
                serde_yaml::Value::Sequence(
                    team_roles
                        .into_iter()
                        .map(serde_yaml::Value::String)
                        .collect(),
                ),
            );
            entry.insert(
                serde_yaml::Value::String("workflows".into()),
                serde_yaml::Value::Sequence(
                    team_flows
                        .into_iter()
                        .map(serde_yaml::Value::String)
                        .collect(),
                ),
            );
            teams.insert(key, serde_yaml::Value::Mapping(entry));
        }
        changed = true;
    }
    if changed {
        writes.push((path, render_yaml(&value)?.into_bytes()));
    }
    Ok(())
}

fn union_strings(entry: &mut serde_yaml::Value, key: &str, extra: &[String]) {
    let Some(map) = entry.as_mapping_mut() else {
        return;
    };
    let yaml_key = serde_yaml::Value::String(key.to_owned());
    let mut values = map
        .get(&yaml_key)
        .and_then(serde_yaml::Value::as_sequence)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(serde_yaml::Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        });
    for item in extra {
        if !values.contains(item) {
            values.push(item.clone());
        }
    }
    map.insert(
        yaml_key,
        serde_yaml::Value::Sequence(values.into_iter().map(serde_yaml::Value::String).collect()),
    );
}

fn plan_domain(
    template: &TemplateDoc,
    workflows: &BTreeSet<String>,
    board: &Path,
    writes: &mut Vec<(PathBuf, Vec<u8>)>,
    conflicts: &mut Vec<String>,
) -> Result<(), String> {
    let path = board.join("domains.yaml");
    let mut domain = template.domain.clone();
    if let Some(map) = domain.as_mapping_mut() {
        let names: Vec<serde_yaml::Value> = workflows
            .iter()
            .map(|name| serde_yaml::Value::String(name.clone()))
            .collect();
        map.insert(
            serde_yaml::Value::String("workflows".into()),
            serde_yaml::Value::Sequence(names),
        );
    }
    if !path.exists() {
        let mut root = serde_yaml::Mapping::new();
        root.insert(
            serde_yaml::Value::String("default_domain".into()),
            serde_yaml::Value::String(template.name.clone()),
        );
        let mut domains = serde_yaml::Mapping::new();
        domains.insert(serde_yaml::Value::String(template.name.clone()), domain);
        root.insert(
            serde_yaml::Value::String("domains".into()),
            serde_yaml::Value::Mapping(domains),
        );
        let rendered = render_yaml(&serde_yaml::Value::Mapping(root))?;
        writes.push((path, rendered.into_bytes()));
        return Ok(());
    }
    let current = std::fs::read_to_string(&path)
        .map_err(|error| format!("E-CFG-001: {}: {error}", path.display()))?;
    let mut value: serde_yaml::Value = serde_yaml::from_str(&current)
        .map_err(|error| format!("E-CFG-002: {}: {error}", path.display()))?;
    let Some(root) = value.as_mapping_mut() else {
        return Err(format!("{} is not a mapping", path.display()));
    };
    let domains_key = serde_yaml::Value::String("domains".into());
    if root.get(&domains_key).is_none() {
        root.insert(
            domains_key.clone(),
            serde_yaml::Value::Mapping(serde_yaml::Mapping::new()),
        );
    }
    let Some(domains) = root
        .get_mut(&domains_key)
        .and_then(serde_yaml::Value::as_mapping_mut)
    else {
        return Err(format!("{} has no domains mapping", path.display()));
    };
    let key = serde_yaml::Value::String(template.name.clone());
    if domains.contains_key(&key) {
        conflicts.push(format!(
            "domain {} already present ({})",
            template.name,
            path.display()
        ));
        return Ok(());
    }
    let first = domains.is_empty();
    domains.insert(key, domain);
    if first {
        let default_key = serde_yaml::Value::String("default_domain".into());
        let missing = root
            .get(&default_key)
            .and_then(serde_yaml::Value::as_str)
            .is_none_or(str::is_empty);
        if missing {
            root.insert(
                default_key,
                serde_yaml::Value::String(template.name.clone()),
            );
        }
    }
    writes.push((path, render_yaml(&value)?.into_bytes()));
    Ok(())
}

fn plan_workflows(
    catalogue: &Catalogue,
    template: &TemplateDoc,
    workflows: &BTreeSet<String>,
    params: &BTreeMap<String, String>,
    board: &Path,
    writes: &mut Vec<(PathBuf, Vec<u8>)>,
    conflicts: &mut Vec<String>,
) -> Result<(), String> {
    let named = workflow_names(board)?;
    for workflow in workflows {
        let rel = format!("{}/workflows/{workflow}.yaml", template.name);
        let bytes = catalogue
            .files
            .get(&rel)
            .ok_or_else(|| format!("missing template file {rel}"))?;
        if let Some(existing) = named.get(workflow) {
            conflicts.push(format!(
                "workflow {workflow} already present ({})",
                existing.display()
            ));
            continue;
        }
        let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let body = if placeholders(text).is_empty() {
            bytes.to_vec()
        } else {
            let mut value: serde_yaml::Value =
                serde_yaml::from_str(text).map_err(|error| format!("template {rel}: {error}"))?;
            substitute_value(&mut value, params)?;
            render_yaml(&value)?.into_bytes()
        };
        writes.push((
            board.join("workflows").join(format!("{workflow}.yaml")),
            body,
        ));
    }
    Ok(())
}

fn workflow_names(board: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut names = BTreeMap::new();
    let dir = board.join("workflows");
    if !dir.is_dir() {
        return Ok(names);
    }
    let entries = std::fs::read_dir(&dir)
        .map_err(|error| format!("E-CFG-001: {}: {error}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("E-CFG-001: {}: {error}", dir.display()))?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "yaml") {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("E-CFG-001: {}: {error}", path.display()))?;
        let value: serde_yaml::Value = serde_yaml::from_str(&text)
            .map_err(|error| format!("E-CFG-002: {}: {error}", path.display()))?;
        if let Some(name) = value.get("name").and_then(serde_yaml::Value::as_str) {
            names.insert(name.to_owned(), path);
        }
    }
    Ok(names)
}

fn plan_skills(
    catalogue: &Catalogue,
    template: &TemplateDoc,
    params: &BTreeMap<String, String>,
    board: &Path,
    writes: &mut Vec<(PathBuf, Vec<u8>)>,
    conflicts: &mut Vec<String>,
) -> Result<(), String> {
    let prefix = format!("{}/skills/", template.name);
    for (rel, bytes) in &catalogue.files {
        let Some(rest) = rel.strip_prefix(&prefix) else {
            continue;
        };
        let path = board.join("skills").join(rest);
        if path.exists() {
            conflicts.push(format!("skill {rest} already present ({})", path.display()));
            continue;
        }
        let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let body = if placeholders(text).is_empty() {
            bytes.to_vec()
        } else {
            substitute(text, params)?.into_bytes()
        };
        writes.push((path, body));
    }
    Ok(())
}

fn render_yaml(value: &serde_yaml::Value) -> Result<String, String> {
    let mut text = serde_yaml::to_string(value).map_err(|error| error.to_string())?;
    if let Some(stripped) = text.strip_prefix("---\n") {
        text = stripped.to_owned();
    }
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

fn apply_writes(
    board: &Path,
    library: Option<&Path>,
    writes: &[(PathBuf, Vec<u8>)],
) -> Result<(), String> {
    let mut backups: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let result = (|| {
        for (path, bytes) in writes {
            if let Some(parent) = path.parent() {
                let mut cursor = parent.to_path_buf();
                let mut missing = Vec::new();
                loop {
                    if cursor.exists() {
                        break;
                    }
                    missing.push(cursor.clone());
                    if cursor == board {
                        break;
                    }
                    let Some(next) = cursor.parent() else { break };
                    cursor = next.to_path_buf();
                }
                if !parent.exists() {
                    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                for dir in missing {
                    if !created_dirs.contains(&dir) {
                        created_dirs.push(dir);
                    }
                }
            }
            let previous = if path.exists() {
                Some(std::fs::read(path).map_err(|error| error.to_string())?)
            } else {
                None
            };
            backups.push((path.clone(), previous));
            atomic_write(path, bytes).map_err(|error| error.to_string())?;
        }
        let cfg = BoardConfig::load_with_library(board, library)?;
        let problems = validate(&cfg);
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems
                .iter()
                .map(|problem| format!("{}:{}: {}", problem.file, problem.line, problem.message))
                .collect::<Vec<_>>()
                .join("\n"))
        }
    })();
    if result.is_err() {
        for (path, previous) in backups.iter().rev() {
            match previous {
                Some(bytes) => {
                    let _ = std::fs::write(path, bytes);
                }
                None => {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
        created_dirs.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
        for dir in created_dirs {
            let _ = std::fs::remove_dir(dir);
        }
    }
    result
}

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("write")
    ));
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn unused_assets(board: &Path, removed: &str, remaining: &[String]) -> Result<Vec<String>, String> {
    let catalogue = load_catalogue()?;
    let Some(removed_template) = catalogue.templates.get(removed) else {
        return Ok(Vec::new());
    };
    let mut still = BTreeSet::new();
    for name in remaining {
        if let Some(template) = catalogue.templates.get(name) {
            for role in &template.roles {
                still.insert(format!("role {role}", role = role.name));
            }
            for workflow in template_workflows(template) {
                still.insert(format!("workflow {workflow}"));
            }
            let prefix = format!("{name}/skills/");
            for rel in catalogue.files.keys() {
                if let Some(rest) = rel.strip_prefix(&prefix) {
                    if let Some(skill) = rest.split('/').next() {
                        still.insert(format!("skill {skill}"));
                    }
                }
            }
        }
    }
    let mut unused = Vec::new();
    let installed_roles = role_names(board, None);
    for role in &removed_template.roles {
        let label = format!("role {}", role.name);
        if installed_roles.contains(&role.name) && !still.contains(&label) {
            unused.push(label);
        }
    }
    for workflow in template_workflows(removed_template) {
        let label = format!("workflow {workflow}");
        let present = workflow_names(board)?.contains_key(&workflow);
        if present && !still.contains(&label) {
            unused.push(label);
        }
    }
    let prefix = format!("{removed}/skills/");
    let mut skills = BTreeSet::new();
    for rel in catalogue.files.keys() {
        if let Some(rest) = rel.strip_prefix(&prefix) {
            if let Some(skill) = rest.split('/').next() {
                skills.insert(skill.to_owned());
            }
        }
    }
    for skill in skills {
        let label = format!("skill {skill}");
        if board.join("skills").join(&skill).is_dir() && !still.contains(&label) {
            unused.push(label);
        }
    }
    unused.sort();
    unused.dedup();
    Ok(unused)
}

fn join_or_dash(items: &[&str]) -> String {
    if items.is_empty() {
        "-".into()
    } else {
        items.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_parameter_is_an_error_and_a_failed_validate_rolls_back() {
        let root = std::env::temp_dir().join(format!("hboard-l8-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let project = root.join("proj");
        std::fs::create_dir(&project).unwrap();
        let err = activate(
            &project,
            &Activation {
                domain: "code".into(),
                roles: RoleSelection::All,
                params: BTreeMap::new(),
            },
        )
        .unwrap_err();
        assert!(err.contains("missing parameter 'check'"), "{err}");
        assert!(!project.join(".hboard/domains.yaml").exists());

        let board = project.join(".hboard");
        std::fs::create_dir_all(board.join("workflows")).unwrap();
        std::fs::create_dir_all(board.join("keep")).unwrap();
        std::fs::write(board.join("workflows/coding-task.yaml"), ":\n").unwrap();
        let before = std::fs::read_dir(&board)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<Vec<_>>();
        let mut params = BTreeMap::new();
        params.insert("check".into(), "echo \"quoted\"".into());
        let err = activate(
            &project,
            &Activation {
                domain: "code".into(),
                roles: RoleSelection::All,
                params,
            },
        )
        .unwrap_err();
        assert!(
            err.contains("E-CFG") || err.contains("coding-task"),
            "{err}"
        );
        assert!(
            !board.join("roles.yaml").exists(),
            "roles.yaml must be rolled back"
        );
        assert!(!board.join("teams.yaml").exists());
        assert!(!board.join("domains.yaml").exists());
        assert!(board.join("workflows").is_dir());
        assert!(board.join("keep").is_dir());
        assert_eq!(
            std::fs::read_to_string(board.join("workflows/coding-task.yaml")).unwrap(),
            ":\n"
        );
        let after = std::fs::read_dir(&board)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<Vec<_>>();
        assert_eq!(before.len(), after.len());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn quoted_check_round_trips_and_commented_roles_stay_yaml() {
        let root = std::env::temp_dir().join(format!("hboard-l8-yaml-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        std::fs::create_dir_all(project.join(".hboard")).unwrap();
        let roles = project.join(".hboard/roles.yaml");
        std::fs::write(&roles, "roles: {} # comment\n").unwrap();
        let mut params = BTreeMap::new();
        params.insert("check".into(), "echo \"quoted\"".into());
        activate(
            &project,
            &Activation {
                domain: "code".into(),
                roles: RoleSelection::Named(vec!["builder".into(), "reviewer".into()]),
                params,
            },
        )
        .unwrap();
        let text = std::fs::read_to_string(&roles).unwrap();
        let value: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
        let check = value
            .get("roles")
            .and_then(|roles| roles.get("builder"))
            .and_then(|role| role.get("check"))
            .and_then(serde_yaml::Value::as_str)
            .unwrap();
        assert_eq!(check, "echo \"quoted\"");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ops_after_growth_extends_planning_and_remove_lists_only_installed_assets() {
        let root = std::env::temp_dir().join(format!("hboard-l8-ops-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        activate(
            &project,
            &Activation {
                domain: "growth".into(),
                roles: RoleSelection::All,
                params: BTreeMap::new(),
            },
        )
        .unwrap();
        activate(
            &project,
            &Activation {
                domain: "ops".into(),
                roles: RoleSelection::All,
                params: BTreeMap::new(),
            },
        )
        .unwrap();
        let teams = std::fs::read_to_string(project.join(".hboard/teams.yaml")).unwrap();
        assert!(teams.contains("release-prepare"), "{teams}");
        assert!(teams.contains("roadmap-change"), "{teams}");
        let unused = remove_domain(&project, "ops", &[]).unwrap();
        assert!(unused.iter().any(|item| item.contains("releaser")));
        let roles = std::fs::read_to_string(project.join(".hboard/roles.yaml")).unwrap();
        assert!(roles.contains("releaser"), "{roles}");
        let bare = root.join("bare");
        std::fs::create_dir_all(bare.join(".hboard")).unwrap();
        std::fs::write(
            bare.join(".hboard/domains.yaml"),
            "default_domain: custom\ndomains:\n  custom:\n    title: Custom\n    summary: s\n    icon: box\n",
        )
        .unwrap();
        let unused = remove_domain(&bare, "custom", &[]).unwrap();
        assert!(unused.is_empty(), "{unused:?}");
        assert!(!bare.join(".hboard/domains.yaml").exists());
        let mut ids: Vec<String> = (0..21).map(|n| format!("rec-{n}")).collect();
        let err = remove_domain(&project, "growth", &ids).unwrap_err();
        assert!(!err.contains("rec-20"), "{err}");
        assert!(err.contains("rec-0"), "{err}");
        ids.pop();
        let err = remove_domain(&project, "growth", &ids).unwrap_err();
        assert!(err.contains("rec-19"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn eof_does_not_accept_recommended_roles() {
        let err = selection_from_reply(None).unwrap_err();
        assert!(err.contains("confirmation required"), "{err}");
        let _ = selection_from_reply(Some("")).unwrap_err();
        assert_eq!(
            selection_from_reply(Some("y")).unwrap(),
            RoleSelection::Recommended
        );
    }
}
