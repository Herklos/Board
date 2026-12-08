//! Project domain templates. The CLI and a future daemon route share this
//! module: read the embedded catalogue, plan an activation, apply it, or
//! remove one domain entry.

use hboard_core::config::validator::validate;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::store::Store;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

include!(concat!(env!("OUT_DIR"), "/templates_catalog.rs"));

const CLOSED: &[&str] = &[
    "done",
    "failed",
    "withdrawn",
    "approved",
    "rejected",
    "released",
    "landed",
    "superseded",
];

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
    let present_roles = role_names(&board_dir);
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
        let playable = playable_workflows(template, &catalogue, &present_roles);
        lines.push(format!(
            "{name}\t{state}\troles: {}\tworkflows: {}",
            join_or_dash(&roles),
            join_or_dash(&playable.iter().map(String::as_str).collect::<Vec<_>>(),)
        ));
    }
    Ok(lines.join("\n"))
}

/// Activate one template. On validation failure every write from this call is removed.
///
/// # Errors
/// Returns an error when the selection is unplayable, a parameter is missing,
/// or the project cannot be read or written.
pub fn activate(project: &Path, request: &Activation) -> Result<ActivationReport, String> {
    let catalogue = load_catalogue()?;
    let template = catalogue
        .templates
        .get(&request.domain)
        .ok_or_else(|| format!("unknown domain template '{}'", request.domain))?;
    let board = project.join(".hboard");
    let existing = role_names(&board);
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
    let (playable, skipped) = classify_workflows(template, &catalogue, &selected, &existing);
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
        .filter(|name| role_is_safe(template, &catalogue, name, &selected, &existing))
        .cloned()
        .collect();
    let params = resolve_params(template, &catalogue, &add_roles, &request.params, project)?;
    let plan = build_plan(&catalogue, template, &add_roles, &playable, &params, &board)?;
    let mut report = ActivationReport {
        conflicts: plan.conflicts,
        skipped,
        wrote: false,
    };
    if plan.writes.is_empty() {
        return Ok(report);
    }
    write_minimal(&board).map_err(|error| error.to_string())?;
    apply_writes(&board, &plan.writes)?;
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
    if !open_ids.is_empty() {
        let shown: Vec<&str> = open_ids.iter().take(20).map(String::as_str).collect();
        return Err(format!(
            "domain '{domain}' still has open records: {}",
            shown.join(", ")
        ));
    }
    let board = project.join(".hboard");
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
    let unused = unused_assets(domain, &remaining)?;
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
pub fn open_record_ids(db_path: &Path, domain: &str) -> Result<Vec<String>, String> {
    if !db_path.is_file() {
        return Ok(Vec::new());
    }
    let store = hboard_sqlite::SqliteStore::open(
        db_path
            .to_str()
            .ok_or_else(|| format!("non-utf8 database path {}", db_path.display()))?,
    )
    .map_err(|error| error.to_string())?;
    let records = store
        .list_records(&hboard_core::store::RecordFilter::default())
        .map_err(|error| error.to_string())?;
    Ok(records
        .into_iter()
        .filter(|record| record.domains.iter().any(|item| item == domain))
        .filter(|record| !CLOSED.contains(&record.status.as_str()))
        .map(|record| record.id)
        .collect())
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

fn role_names(board: &Path) -> BTreeSet<String> {
    BoardConfig::load(board).map_or_default(|cfg| cfg.roles.roles.keys().cloned().collect())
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
            if let Some(dep) = independent_of(catalogue, &template.name, role) {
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
) -> Vec<String> {
    classify_workflows(template, catalogue, present, &BTreeSet::new())
        .0
        .into_iter()
        .collect()
}

fn role_is_safe(
    template: &TemplateDoc,
    catalogue: &Catalogue,
    role: &str,
    selected: &BTreeSet<String>,
    existing: &BTreeSet<String>,
) -> bool {
    let available: BTreeSet<String> = selected.union(existing).cloned().collect();
    independent_of(catalogue, &template.name, role).is_none_or(|dep| available.contains(&dep))
}

fn resolve_params(
    template: &TemplateDoc,
    catalogue: &Catalogue,
    roles: &BTreeSet<String>,
    provided: &BTreeMap<String, String>,
    project: &Path,
) -> Result<BTreeMap<String, String>, String> {
    let mut needed = BTreeSet::new();
    for role in roles {
        let rel = format!("{}/roles/{role}.yaml", template.name);
        if let Ok(text) = file_text(catalogue, &rel) {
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
    plan_teams(
        template,
        roles,
        workflows,
        board,
        &mut writes,
        &mut conflicts,
    )?;
    plan_domain(template, workflows, board, &mut writes, &mut conflicts)?;
    plan_workflows(
        catalogue,
        template,
        workflows,
        board,
        &mut writes,
        &mut conflicts,
    )?;
    plan_skills(catalogue, template, board, &mut writes, &mut conflicts);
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
    let value: serde_yaml::Value = serde_yaml::from_str(&current)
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
    let mut blocks = Vec::new();
    for role in roles {
        if present.contains(role) {
            conflicts.push(format!("role {role} already present ({})", path.display()));
            continue;
        }
        let rel = format!("{}/roles/{role}.yaml", template.name);
        let body = substitute(file_text(catalogue, &rel)?, params)?;
        blocks.push(role_block(role, &body));
    }
    if blocks.is_empty() {
        return Ok(());
    }
    let mut text = if current.trim() == "roles: {}" || current.trim().is_empty() {
        "roles:\n".to_string()
    } else if let Some(stripped) = current.strip_suffix('\n') {
        format!("{stripped}\n")
    } else {
        current
    };
    if text.trim() == "roles: {}" {
        text = "roles:\n".into();
    }
    let insertion = blocks.join("");
    if let Some(index) = text.find("\nfamilies:") {
        text.insert_str(index + 1, &insertion);
    } else {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&insertion);
        if !text.contains("\nfamilies:") && !text.starts_with("families:") {
            text.push_str(&catalogue.families);
            if !text.ends_with('\n') {
                text.push('\n');
            }
        }
    }
    writes.push((path, text.into_bytes()));
    Ok(())
}

fn role_block(name: &str, body: &str) -> String {
    let mut out = format!("  {name}:\n");
    for line in body.lines() {
        if line.is_empty() {
            out.push('\n');
        } else {
            out.push_str("    ");
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn plan_teams(
    template: &TemplateDoc,
    roles: &BTreeSet<String>,
    workflows: &BTreeSet<String>,
    board: &Path,
    writes: &mut Vec<(PathBuf, Vec<u8>)>,
    conflicts: &mut Vec<String>,
) -> Result<(), String> {
    let path = board.join("teams.yaml");
    let current = std::fs::read_to_string(&path).unwrap_or_else(|_| "teams: {}\n".into());
    let value: serde_yaml::Value = serde_yaml::from_str(&current)
        .map_err(|error| format!("E-CFG-002: {}: {error}", path.display()))?;
    let present: BTreeSet<String> = value
        .get("teams")
        .and_then(serde_yaml::Value::as_mapping)
        .map_or_default(|map| {
            map.keys()
                .filter_map(serde_yaml::Value::as_str)
                .map(str::to_owned)
                .collect()
        });
    let mut blocks = Vec::new();
    for (name, team) in &template.teams {
        let team_roles: Vec<&str> = team
            .roles
            .iter()
            .filter(|role| roles.contains(*role))
            .map(String::as_str)
            .collect();
        let team_flows: Vec<&str> = team
            .workflows
            .iter()
            .filter(|workflow| workflows.contains(*workflow))
            .map(String::as_str)
            .collect();
        if team_roles.is_empty() || team_flows.is_empty() {
            continue;
        }
        if present.contains(name) {
            conflicts.push(format!("team {name} already present ({})", path.display()));
            continue;
        }
        blocks.push(format!(
            "  {name}: {{ roles: [{}], workflows: [{}] }}\n",
            team_roles.join(", "),
            team_flows.join(", ")
        ));
    }
    if blocks.is_empty() {
        return Ok(());
    }
    let mut text = if current.trim() == "teams: {}" || current.trim().is_empty() {
        "teams:\n".to_string()
    } else if current.ends_with('\n') {
        current
    } else {
        format!("{current}\n")
    };
    text.push_str(&blocks.join(""));
    writes.push((path, text.into_bytes()));
    Ok(())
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
    board: &Path,
    writes: &mut Vec<(PathBuf, Vec<u8>)>,
    conflicts: &mut Vec<String>,
) -> Result<(), String> {
    for workflow in workflows {
        let rel = format!("{}/workflows/{workflow}.yaml", template.name);
        let bytes = catalogue
            .files
            .get(&rel)
            .ok_or_else(|| format!("missing template file {rel}"))?;
        let path = board.join("workflows").join(format!("{workflow}.yaml"));
        if path.exists() {
            conflicts.push(format!(
                "workflow {workflow} already present ({})",
                path.display()
            ));
            continue;
        }
        writes.push((path, bytes.to_vec()));
    }
    Ok(())
}

fn plan_skills(
    catalogue: &Catalogue,
    template: &TemplateDoc,
    board: &Path,
    writes: &mut Vec<(PathBuf, Vec<u8>)>,
    conflicts: &mut Vec<String>,
) {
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
        writes.push((path, bytes.to_vec()));
    }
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

fn apply_writes(board: &Path, writes: &[(PathBuf, Vec<u8>)]) -> Result<(), String> {
    let mut backups: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let result = (|| {
        for (path, bytes) in writes {
            if let Some(parent) = path.parent() {
                if !parent.exists() {
                    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                    let mut cursor = parent.to_path_buf();
                    loop {
                        if cursor == board {
                            break;
                        }
                        if !created_dirs.contains(&cursor) {
                            created_dirs.push(cursor.clone());
                        }
                        let Some(next) = cursor.parent() else { break };
                        cursor = next.to_path_buf();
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
        let cfg = BoardConfig::load(board)?;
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

fn unused_assets(removed: &str, remaining: &[String]) -> Result<Vec<String>, String> {
    let catalogue = load_catalogue()?;
    let removed_template = catalogue
        .templates
        .get(removed)
        .ok_or_else(|| format!("unknown domain template '{removed}'"))?;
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
    for role in &removed_template.roles {
        let label = format!("role {}", role.name);
        if !still.contains(&label) {
            unused.push(label);
        }
    }
    for workflow in template_workflows(removed_template) {
        let label = format!("workflow {workflow}");
        if !still.contains(&label) {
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
        if !still.contains(&label) {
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

        std::fs::create_dir_all(project.join(".hboard/workflows")).unwrap();
        std::fs::write(project.join(".hboard/workflows/coding-task.yaml"), ":\n").unwrap();
        let mut params = BTreeMap::new();
        params.insert("check".into(), "cargo test".into());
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
        let roles = std::fs::read_to_string(project.join(".hboard/roles.yaml")).unwrap_or_default();
        assert!(
            roles.trim().is_empty() || roles.trim() == "roles: {}",
            "{roles}"
        );
        assert!(!project.join(".hboard/domains.yaml").exists());
        assert!(project.join(".hboard/workflows/coding-task.yaml").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }
}
