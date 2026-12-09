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
    /// Paths and bytes this call wrote on the live board.
    pub written: Vec<(PathBuf, Vec<u8>)>,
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

/// Replace one regular file inside `board` without following a final symlink.
///
/// # Errors
/// Returns an error when the path is a symlink or cannot be replaced.
pub fn replace_regular(board: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    atomic_write(board, path, bytes, None, None).map_err(|error| error.to_string())
}

/// Write `roles.yaml` and `teams.yaml` when those files are absent.
///
/// # Errors
/// Returns an I/O error when a directory or file cannot be created.
pub fn write_minimal(dir: &Path) -> std::io::Result<()> {
    let project = match dir.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => std::env::current_dir()?,
    };
    write_minimal_at(&project, dir)
}

/// Write the minimal files after checking `dir` against `project`.
///
/// # Errors
/// Returns an error when a path component is a symlink or a file cannot be created.
pub fn write_minimal_at(project: &Path, dir: &Path) -> std::io::Result<()> {
    guard_board(project, dir)?;
    let project = canonical_root(project)?;
    let board = anchor_board(&project, dir)?;
    let roles = board.join("roles.yaml");
    let teams = board.join("teams.yaml");
    // Check both targets before anything is created, so a dangling link on the second
    // cannot refuse the command after the first was written.
    refuse_symlink(&roles)?;
    refuse_symlink(&teams)?;
    let created = create_missing(&board)?;
    let mut wrote: Vec<PathBuf> = Vec::new();
    let result = (|| {
        if !roles.exists() {
            atomic_write(&board, &roles, b"roles: {}\n", None, None)?;
            wrote.push(roles.clone());
        }
        if !teams.exists() {
            atomic_write(&board, &teams, b"teams: {}\n", None, None)?;
            wrote.push(teams.clone());
        }
        Ok(())
    })();
    if result.is_err() {
        for path in wrote.iter().rev() {
            let _ = unlink_nofollow(path);
        }
        cleanup_created(&created);
    }
    result
}

/// Board directory and database for one project, both resolved from the same base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProject {
    /// Canonical board directory for this project only.
    pub board: PathBuf,
    /// Database path. A relative `db_path` is joined to `base`.
    pub database: PathBuf,
}

/// Resolve this project's board and database.
///
/// `config_dir` is this project's override, never another project's. The database path is
/// returned as written. The project root is canonicalized once; a symlink root is refused.
///
/// # Errors
/// Returns an error when the project root is a symlink or cannot be resolved.
pub fn resolve_board_and_db(
    repo: &Path,
    config_dir: Option<&str>,
    db_path: &str,
) -> Result<ResolvedProject, String> {
    let repo = canonical_root(repo).map_err(|error| error.to_string())?;
    let board = match config_dir {
        Some(dir) if Path::new(dir).is_absolute() => PathBuf::from(dir),
        Some(dir) => repo.join(dir),
        None => repo.join(".hboard"),
    };
    // A relative path stays as written: every command and the daemon open it from their own
    // working directory, as before this lot.
    let database = PathBuf::from(db_path);
    Ok(ResolvedProject { board, database })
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
    list_text_at(&project.join(".hboard"), None)
}

/// List templates for an explicit board directory and roles library.
///
/// # Errors
/// Returns an error when the catalogue or the project config cannot be read.
pub fn list_text_at(board_dir: &Path, library: Option<&Path>) -> Result<String, String> {
    let catalogue = load_catalogue()?;
    let activated = activated_names(board_dir)?;
    let present_roles = role_names(board_dir, library);
    let local = local_dependencies(board_dir, library);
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
    let lock = lock_board(project, board).map_err(|error| error.to_string())?;
    let result = activate_locked(&lock, project, library, request);
    if result.is_ok() {
        lock.disarm();
    }
    result
}

/// Activate while `lock` is already held for this board.
///
/// # Errors
/// Returns an error when the lock is for another board or the activation fails.
pub fn activate_locked(
    lock: &BoardLock,
    project: &Path,
    library: Option<&Path>,
    request: &Activation,
) -> Result<ActivationReport, String> {
    guard_board(project, lock.board()).map_err(|error| error.to_string())?;
    activate_inner(project, lock.board(), library, request, true)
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
    let add_roles_for_params: BTreeSet<String> = selected
        .iter()
        .filter(|name| role_is_safe(template, &catalogue, name, &selected, &existing, &local))
        .cloned()
        .collect();
    let params = resolve_params(
        template,
        &catalogue,
        &add_roles_for_params,
        &request.params,
        project,
    )?;
    let (playable, skipped) =
        classify_workflows(template, &catalogue, &selected, &existing, &local, &params)?;
    if request.roles != RoleSelection::None
        && !raw_workflows(template).is_empty()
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
    let plan = build_plan(
        &catalogue,
        template,
        &add_roles_for_params,
        &playable,
        &params,
        board,
        library,
    )?;
    let mut report = ActivationReport {
        conflicts: plan.conflicts,
        skipped,
        wrote: false,
        written: Vec::new(),
    };
    if !commit || plan.writes.is_empty() {
        return Ok(report);
    }
    apply_writes(board, library, &plan.writes)?;
    report.wrote = true;
    report.written.clone_from(&plan.writes);
    Ok(report)
}

/// Apply every request as one write. A failure leaves the board unchanged.
///
/// # Errors
/// Returns the first planning or validation error.
pub fn activate_all(
    project: &Path,
    board: &Path,
    library: Option<&Path>,
    requests: &[Activation],
) -> Result<Vec<ActivationReport>, String> {
    let lock = lock_board(project, board).map_err(|error| error.to_string())?;
    let result = activate_all_locked(&lock, project, library, requests);
    if result.is_ok() {
        lock.disarm();
    }
    result
}

/// Activate every request while `lock` is already held.
///
/// # Errors
/// Returns the first planning or validation error.
pub fn activate_all_locked(
    lock: &BoardLock,
    project: &Path,
    library: Option<&Path>,
    requests: &[Activation],
) -> Result<Vec<ActivationReport>, String> {
    let board = lock.board();
    guard_board(project, board).map_err(|error| error.to_string())?;
    sweep_stages(board);
    let stage = board.join(format!(
        ".activate-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos())
    ));
    let outcome = (|| {
        let _stage = StageDir::create(&stage)?;
        copy_tree(board, &stage)?;
        let mut reports = Vec::new();
        for request in requests {
            reports.push(activate_with(project, &stage, library, request)?);
        }
        before_apply(board);
        let writes = planned_live_writes(board, &stage, &reports)?;
        if writes.is_empty() {
            return Ok(reports);
        }
        apply_writes_locked(lock, library, &writes)?;
        if let Some(report) = reports.first_mut() {
            report.written.clone_from(&writes);
        }
        for report in reports.iter_mut().skip(1) {
            report.written.clear();
        }
        Ok(reports)
    })();
    outcome
}

fn planned_live_writes(
    board: &Path,
    stage: &Path,
    reports: &[ActivationReport],
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let mut writes = Vec::new();
    for report in reports {
        for (path, bytes) in &report.written {
            let rel = path
                .strip_prefix(stage)
                .map(Path::to_path_buf)
                .or_else(|_| {
                    let stage_canon = stage.canonicalize().unwrap_or_else(|_| stage.to_path_buf());
                    let path_canon = path.canonicalize().unwrap_or_else(|_| path.clone());
                    path_canon
                        .strip_prefix(&stage_canon)
                        .map(Path::to_path_buf)
                        .map_err(|error| error.to_string())
                })?;
            let live = board.join(rel);
            before_compare(&live);
            if std::fs::read(&live).ok().as_ref() != Some(bytes) {
                writes.push((live, bytes.clone()));
            }
        }
    }
    Ok(writes)
}

struct StageDir(PathBuf);

impl StageDir {
    fn create(path: &Path) -> Result<Self, String> {
        std::fs::create_dir(path).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(error) =
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            {
                let _ = std::fs::remove_dir(path);
                return Err(error.to_string());
            }
        }
        Ok(Self(path.to_path_buf()))
    }
}

impl Drop for StageDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sweep_stages(board: &Path) {
    let Ok(entries) = std::fs::read_dir(board) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(pid) = exact_stage_pid(name) else {
            continue;
        };
        if !stage_pid_alive(pid) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn exact_stage_pid(name: &str) -> Option<i32> {
    let rest = name.strip_prefix(".activate-")?;
    let (pid, nanos) = rest.split_once('-')?;
    if nanos.is_empty() || nanos.len() > 20 || !nanos.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if pid.is_empty()
        || nanos.starts_with('0')
        || pid.starts_with('0')
        || !pid.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let pid = pid.parse::<i32>().ok()?;
    (pid > 0).then_some(pid)
}

fn stage_pid_alive(pid: i32) -> bool {
    #[cfg(unix)]
    {
        let Some(pid) = rustix::process::Pid::from_raw(pid) else {
            return false;
        };
        match rustix::process::test_kill_process(pid) {
            Err(errno) if errno == rustix::io::Errno::SRCH => false,
            Ok(()) | Err(_) => true,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|error| error.to_string())?;
    let entries = std::fs::read_dir(from).map_err(|error| error.to_string())?;
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        if name
            .to_str()
            .is_some_and(|name| name.starts_with(".activate-"))
        {
            continue;
        }
        let path = entry.path();
        let dest = to.join(name);
        let meta = std::fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if meta.file_type().is_symlink() {
            let target = std::fs::read_link(&path).map_err(|error| error.to_string())?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &dest).map_err(|error| error.to_string())?;
            #[cfg(not(unix))]
            std::fs::copy(&path, &dest).map_err(|error| error.to_string())?;
        } else if meta.is_dir() {
            copy_tree(&path, &dest)?;
        } else {
            std::fs::copy(&path, &dest).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

enum Prior {
    Missing,
    Bytes(Vec<u8>),
    Link,
}

/// Remove one domain entry. Roles, skills, and workflows stay on disk.
///
/// # Errors
/// Returns an error when an open record still belongs to the domain, or the
/// catalog cannot be written.
pub fn remove_domain(
    project: &Path,
    domain: &str,
    db: &Path,
    project_name: &str,
) -> Result<Vec<String>, String> {
    remove_at(project, &project.join(".hboard"), domain, db, project_name)
}

/// Remove a domain entry from an explicit board directory.
///
/// # Errors
/// Returns an error when an open record still belongs to the domain, or the
/// catalog cannot be written.
pub fn remove_at(
    project: &Path,
    board: &Path,
    domain: &str,
    db: &Path,
    project_name: &str,
) -> Result<Vec<String>, String> {
    let lock = lock_board(project, board).map_err(|error| error.to_string())?;
    let result = remove_locked(&lock, domain, db, project_name, false);
    if result.is_ok() {
        lock.disarm();
    }
    result
}

/// Remove a domain while `lock` is already held for this board.
///
/// # Errors
/// Returns an error when the lock is for another board, an open record still
/// belongs to the domain, or the catalog cannot be written.
pub fn remove_locked(
    lock: &BoardLock,
    domain: &str,
    db: &Path,
    project_name: &str,
    count_only: bool,
) -> Result<Vec<String>, String> {
    let board = lock.board();
    guard_board(lock.project(), board).map_err(|error| error.to_string())?;
    if !board.join("domains.yaml").is_file() {
        return Err(format!("domain '{domain}' is not activated"));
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
    let unused = unused_assets(board, domain, &remaining, domains)?;
    let gate = || refuse_open_records(db, project_name, domain, count_only);
    if remaining.is_empty() {
        sync_parent(&path)?;
        #[cfg(test)]
        WRITE_PHASE.with(|phase| phase.set(1));
        gate()?;
        unlink_nofollow(&path).map_err(|error| error.to_string())?;
        #[cfg(test)]
        WRITE_PHASE.with(|phase| phase.set(2));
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
    atomic_write(board, &path, rendered.as_bytes(), Some(&gate), None)
        .map_err(|error| error.to_string())?;
    Ok(unused)
}

fn refuse_open_records(
    db: &Path,
    project_name: &str,
    domain: &str,
    count_only: bool,
) -> Result<(), String> {
    before_open_records();
    let open_ids = open_record_ids(db, project_name, domain)?;
    if open_ids.is_empty() {
        return Ok(());
    }
    if count_only {
        return Err(format!(
            "domain_in_use: domain '{domain}' still has {} open records",
            open_ids.len()
        ));
    }
    let shown: Vec<&str> = open_ids.iter().take(20).map(String::as_str).collect();
    Err(format!(
        "domain_in_use: domain '{domain}' still has open records: {}",
        shown.join(", ")
    ))
}

#[cfg(test)]
fn before_open_records() {
    let hook = BEFORE_OPEN_RECORDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(hook) = hook {
        hook();
    }
}

#[cfg(not(test))]
fn before_open_records() {}

#[cfg(test)]
thread_local! {
    static WRITE_PHASE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Returns whether `path` still holds the bytes this command wrote.
/// A test hook may change the file first; those bytes are left in place.
#[must_use]
pub fn still_ours(path: &Path, ours: &[u8]) -> bool {
    before_rollback(path);
    std::fs::read(path).ok().as_deref() == Some(ours)
}

#[cfg(test)]
static BEFORE_OPEN_RECORDS: std::sync::Mutex<Option<Box<dyn Fn() + Send>>> =
    std::sync::Mutex::new(None);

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

fn raw_workflows(template: &TemplateDoc) -> Vec<String> {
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

type Classified = (BTreeSet<String>, Vec<(String, String)>);

fn rendered_workflows(
    template: &TemplateDoc,
    params: &BTreeMap<String, String>,
) -> Result<Vec<String>, String> {
    raw_workflows(template)
        .into_iter()
        .map(|name| substitute(&name, params))
        .collect()
}

fn classify_workflows(
    template: &TemplateDoc,
    catalogue: &Catalogue,
    selected: &BTreeSet<String>,
    existing: &BTreeSet<String>,
    local: &BTreeMap<String, Option<String>>,
    params: &BTreeMap<String, String>,
) -> Result<Classified, String> {
    let mut playable = BTreeSet::new();
    let mut skipped = Vec::new();
    let available: BTreeSet<String> = selected.union(existing).cloned().collect();
    for workflow in rendered_workflows(template, params)? {
        let rel = format!("{}/workflows/{workflow}.yaml", template.name);
        let Ok(text) = file_text(catalogue, &rel) else {
            skipped.push((workflow, "template file missing".into()));
            continue;
        };
        let needed = step_roles(text);
        let mut reason = None;
        if let Some(first) = needed.first() {
            if role_dependency(catalogue, &template.name, first, local).is_some() {
                reason = Some(format!(
                    "role '{first}' has independent_of and is the first step"
                ));
            }
        }
        for role in &needed {
            if reason.is_some() {
                break;
            }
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
    Ok((playable, skipped))
}

fn playable_workflows(
    template: &TemplateDoc,
    catalogue: &Catalogue,
    present: &BTreeSet<String>,
    local: &BTreeMap<String, Option<String>>,
) -> Vec<String> {
    classify_workflows(
        template,
        catalogue,
        present,
        &BTreeSet::new(),
        local,
        &BTreeMap::new(),
    )
    .unwrap_or_default()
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
        let include = rest == "template.yaml"
            || rest.starts_with("workflows/")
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
            if let Some(after) = text.get(index + 2..) {
                if let Some(end) = after.find("}}") {
                    if let Some(name) = after.get(..end) {
                        let name = name.trim();
                        if !name.is_empty()
                            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                        {
                            names.insert(name.to_owned());
                        }
                    }
                    index += 2 + end + 2;
                    continue;
                }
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
        let Some(head) = rest.get(..start) else {
            break;
        };
        out.push_str(head);
        let Some(after) = rest.get(start + 2..) else {
            return Err("unclosed '{{' in a template".into());
        };
        let Some(end) = after.find("}}") else {
            return Err("unclosed '{{' in a template".into());
        };
        let Some(name) = after.get(..end) else {
            return Err("unclosed '{{' in a template".into());
        };
        let name = name.trim();
        let value = params
            .get(name)
            .ok_or_else(|| format!("missing parameter '{name}'"))?;
        if value.is_empty() {
            return Err(format!("parameter '{name}' is empty"));
        }
        out.push_str(value);
        rest = after.get(end + 2..).unwrap_or("");
    }
    out.push_str(rest);
    Ok(out)
}

fn build_plan(
    catalogue: &Catalogue,
    template: &TemplateDoc,
    roles: &BTreeSet<String>,
    workflows: &BTreeSet<String>,
    params: &BTreeMap<String, String>,
    board: &Path,
    library: Option<&Path>,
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
    let writable = writable_workflows(workflows, board, &mut conflicts)?;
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
    plan_teams(
        template,
        roles,
        &writable,
        params,
        board,
        library,
        &mut writes,
    )?;
    plan_domain(
        template,
        &writable,
        workflows,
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
    params: &BTreeMap<String, String>,
    board: &Path,
    library: Option<&Path>,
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
    let installed = role_names(board, library);
    let mut changed = false;
    for (name, team) in &template.teams {
        let team_roles: Vec<String> = team
            .roles
            .iter()
            .map(|role| substitute(role, params))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|role| roles.contains(role) || installed.contains(role))
            .collect();
        let team_flows: Vec<String> = team
            .workflows
            .iter()
            .map(|workflow| substitute(workflow, params))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|workflow| workflows.contains(workflow))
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
    writable: &BTreeSet<String>,
    playable: &BTreeSet<String>,
    params: &BTreeMap<String, String>,
    board: &Path,
    writes: &mut Vec<(PathBuf, Vec<u8>)>,
    conflicts: &mut Vec<String>,
) -> Result<(), String> {
    let path = board.join("domains.yaml");
    let mut domain = template.domain.clone();
    substitute_value(&mut domain, params)?;
    let on_disk = workflow_names(board)?;
    let mut fresh: Vec<String> = writable.iter().cloned().collect();
    for name in playable {
        if !fresh.contains(name) && on_disk.contains_key(name) {
            fresh.push(name.clone());
        }
    }
    fresh.sort();
    if let Some(map) = domain.as_mapping_mut() {
        let listed: Vec<serde_yaml::Value> = fresh
            .iter()
            .map(|name| serde_yaml::Value::String(name.clone()))
            .collect();
        map.insert(
            serde_yaml::Value::String("workflows".into()),
            serde_yaml::Value::Sequence(listed),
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
    if let Some(existing) = domains.get_mut(&key) {
        union_strings(
            existing,
            "workflows",
            &writable.iter().cloned().collect::<Vec<_>>(),
        );
        writes.push((path.clone(), render_yaml(&value)?.into_bytes()));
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

fn writable_workflows(
    workflows: &BTreeSet<String>,
    board: &Path,
    conflicts: &mut Vec<String>,
) -> Result<BTreeSet<String>, String> {
    let named = workflow_names(board)?;
    let mut writable = BTreeSet::new();
    for workflow in workflows {
        let path = board.join("workflows").join(format!("{workflow}.yaml"));
        if path.exists() {
            conflicts.push(format!(
                "workflow {workflow} already present ({})",
                path.display()
            ));
            continue;
        }
        if let Some(existing) = named.get(workflow) {
            conflicts.push(format!(
                "workflow {workflow} already present ({})",
                existing.display()
            ));
            continue;
        }
        writable.insert(workflow.clone());
    }
    Ok(writable)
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
        let path = board.join("workflows").join(format!("{workflow}.yaml"));
        if path.exists() {
            conflicts.push(format!(
                "workflow {workflow} already present ({})",
                path.display()
            ));
            continue;
        }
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

fn validate_board(board: &Path, library: Option<&Path>) -> Result<(), String> {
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
}

fn apply_writes(
    board: &Path,
    library: Option<&Path>,
    writes: &[(PathBuf, Vec<u8>)],
) -> Result<(), String> {
    apply_body(board, library, writes)
}

fn apply_writes_locked(
    lock: &BoardLock,
    library: Option<&Path>,
    writes: &[(PathBuf, Vec<u8>)],
) -> Result<(), String> {
    apply_body(lock.board(), library, writes)
}

/// Create the missing parent directories of `path` inside `board` and record the ones this
/// call created, so a rollback removes exactly those.
fn ensure_parent(board: &Path, path: &Path, created: &mut Vec<PathBuf>) -> Result<(), String> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    let mut cursor = parent.to_path_buf();
    let mut missing = Vec::new();
    loop {
        if cursor.symlink_metadata().is_ok() {
            break;
        }
        missing.push(cursor.clone());
        if cursor == board {
            break;
        }
        let Some(next) = cursor.parent() else { break };
        cursor = next.to_path_buf();
    }
    if parent.symlink_metadata().is_err() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    for dir in missing {
        if !created.contains(&dir) {
            created.push(dir);
        }
    }
    Ok(())
}

fn apply_body(
    board: &Path,
    library: Option<&Path>,
    writes: &[(PathBuf, Vec<u8>)],
) -> Result<(), String> {
    let mut ordered = writes.to_vec();
    ordered.sort_by(|(left, _), (right, _)| {
        let rank = |path: &Path| {
            u8::from(matches!(
                path.file_name().and_then(|name| name.to_str()),
                Some("domains.yaml" | "teams.yaml")
            ))
        };
        rank(left).cmp(&rank(right)).then(left.cmp(right))
    });
    let writes = ordered.as_slice();
    let mut backups: Vec<(PathBuf, Prior, Vec<u8>, u32)> = Vec::new();
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let result = (|| {
        for (path, bytes) in writes {
            refuse_linked_parent(board, path).map_err(|error| error.to_string())?;
            ensure_parent(board, path, &mut created_dirs)?;
            let previous = match std::fs::symlink_metadata(path) {
                Ok(meta) if meta.file_type().is_symlink() => Prior::Link,
                Ok(_) => Prior::Bytes(std::fs::read(path).map_err(|error| error.to_string())?),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Prior::Missing,
                Err(error) => return Err(error.to_string()),
            };
            let old_mode = file_mode(path);
            let renamed = std::cell::Cell::new(false);
            let written = atomic_write_tracked(board, path, bytes, None, None, &renamed);
            // Listed when the write succeeded or got as far as its rename: a failure after the
            // rename (directory sync) may have left the new bytes behind when recovery also
            // failed. A write that never reached the rename touched nothing, so a file that
            // appeared there since the snapshot is not ours to remove.
            if written.is_ok() || renamed.get() {
                backups.push((path.clone(), previous, bytes.clone(), old_mode));
            }
            if let Err(error) = written {
                if backups.len() <= 1 {
                    if let Err(problem) = validate_board(board, library) {
                        return Err(format!("{error}\n{problem}"));
                    }
                }
                return Err(error.to_string());
            }
        }
        validate_board(board, library)
    })();
    if let Err(first) = result {
        let mut problems: Vec<String> = Vec::new();
        for (path, previous, wrote, old_mode) in backups.iter().rev() {
            before_rollback(path);
            match previous {
                Prior::Bytes(bytes) => {
                    if std::fs::read(path).ok().as_ref() == Some(wrote) {
                        if let Err(error) = atomic_write(board, path, bytes, None, Some(*old_mode))
                        {
                            problems.push(format!("{}: {error}", path.display()));
                        }
                    }
                }
                Prior::Link | Prior::Missing => {
                    let meta = std::fs::symlink_metadata(path);
                    let still_ours = meta.is_ok_and(|meta| !meta.file_type().is_symlink())
                        && std::fs::read(path).ok().as_ref() == Some(wrote);
                    if still_ours {
                        if let Err(error) = unlink_nofollow(path) {
                            problems.push(format!("{}: {error}", path.display()));
                        }
                    }
                }
            }
        }
        created_dirs.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
        for dir in created_dirs {
            if let Err(error) = std::fs::remove_dir(&dir) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    problems.push(format!("{}: {error}", dir.display()));
                }
            }
        }
        if problems.is_empty() {
            return Err(first);
        }
        return Err(format!(
            "{first}\nrollback incomplete; check these files by hand: {}",
            problems.join("; ")
        ));
    }
    result
}

#[cfg(test)]
struct ArmedHook {
    path: PathBuf,
    hook: Box<dyn Fn() + Send>,
}

#[cfg(test)]
fn fire_hook(
    slot: &'static std::thread::LocalKey<std::cell::RefCell<Option<ArmedHook>>>,
    path: &Path,
) {
    let armed = slot.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|armed| same_spelling(path, &armed.path))
    });
    if armed {
        if let Some(armed) = slot.with(|slot| slot.borrow_mut().take()) {
            (armed.hook)();
        }
    }
}

#[cfg(test)]
thread_local! {
    static BEFORE_REPLACE: std::cell::RefCell<Option<ArmedHook>> = const { std::cell::RefCell::new(None) };
    static AFTER_TEMP: std::cell::RefCell<Option<ArmedHook>> = const { std::cell::RefCell::new(None) };
    static BEFORE_ROLLBACK: std::cell::RefCell<Option<ArmedHook>> = const { std::cell::RefCell::new(None) };
    static BEFORE_APPLY: std::cell::RefCell<Option<ArmedHook>> = const { std::cell::RefCell::new(None) };
    static FAIL_WRITE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

fn before_replace(path: &Path) {
    #[cfg(test)]
    fire_hook(&BEFORE_REPLACE, path);
    #[cfg(not(test))]
    let _ = path;
}

fn after_temp(path: &Path) {
    #[cfg(test)]
    fire_hook(&AFTER_TEMP, path);
    #[cfg(not(test))]
    let _ = path;
}

fn before_rollback(path: &Path) {
    #[cfg(test)]
    fire_hook(&BEFORE_ROLLBACK, path);
    #[cfg(not(test))]
    let _ = path;
}

fn before_apply(board: &Path) {
    #[cfg(test)]
    fire_hook(&BEFORE_APPLY, board);
    #[cfg(not(test))]
    let _ = board;
}

fn before_compare(path: &Path) {
    #[cfg(test)]
    fire_hook(&BEFORE_APPLY, path);
    #[cfg(not(test))]
    let _ = path;
}

fn refuse_symlink(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(std::io::Error::other(format!(
                "refusing to follow symlink {}",
                path.display()
            )));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    #[cfg(unix)]
    {
        match rustix::fs::open(
            path,
            rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::NOFOLLOW,
            rustix::fs::Mode::empty(),
        ) {
            Ok(_file) => Ok(()),
            Err(errno) if errno == rustix::io::Errno::NOENT => Ok(()),
            Err(errno) if errno == rustix::io::Errno::LOOP => Err(std::io::Error::other(format!(
                "refusing to follow symlink {}",
                path.display()
            ))),
            Err(errno) => Err(std::io::Error::from(errno)),
        }
    }
    #[cfg(not(unix))]
    {
        Ok(())
    }
}

fn file_mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path)
        .ok()
        .filter(|meta| !meta.file_type().is_symlink())
        .map_or(0o644, |meta| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o777
            }
            #[cfg(not(unix))]
            {
                let _ = meta;
                0o644
            }
        })
}

#[cfg(test)]
thread_local! {
    static FAIL_SYNC_AFTER_RENAME: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The directory sync right after a rename. Tests can make it fail once for one path.
fn sync_parent_injected(path: &Path) -> Result<(), String> {
    #[cfg(test)]
    {
        let injected = FAIL_SYNC_AFTER_RENAME.with(|slot| {
            let mut armed = slot.borrow_mut();
            if armed
                .as_ref()
                .is_some_and(|wanted| same_spelling(wanted, path))
            {
                *armed = None;
                true
            } else {
                false
            }
        });
        if injected {
            return Err("injected directory sync failure".to_owned());
        }
    }
    sync_parent(path)
}

fn sync_parent(path: &Path) -> Result<(), String> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    let dir = std::fs::File::open(parent).map_err(|error| error.to_string())?;
    dir.sync_all().map_err(|error| error.to_string())
}

fn unlink_nofollow(path: &Path) -> std::io::Result<()> {
    refuse_symlink(path)?;
    if std::fs::symlink_metadata(path).is_err() {
        return Ok(());
    }
    std::fs::remove_file(path)?;
    sync_parent(path).map_err(|error| {
        std::io::Error::other(format!(
            "directory sync after removing {}: {error}",
            path.display()
        ))
    })
}

/// True when `path` is `board` plus plain components: no `..`, no `.`, no root.
fn contained(board: &Path, path: &Path) -> bool {
    path.strip_prefix(board).is_ok_and(|relative| {
        relative
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
    })
}

/// Remove one regular file inside `board`, and sync its directory.
///
/// # Errors
/// Returns an error when the path is outside the board, is a symlink, or cannot be removed or synced.
pub fn remove_regular(board: &Path, path: &Path) -> Result<(), String> {
    if !contained(board, path) {
        return Err(format!(
            "refusing to remove {} outside the board",
            path.display()
        ));
    }
    refuse_linked_parent(board, path).map_err(|error| error.to_string())?;
    unlink_nofollow(path).map_err(|error| error.to_string())
}

fn refuse_linked_parent(board: &Path, path: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(board).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(std::io::Error::other(format!(
            "refusing to follow symlink {}",
            board.display()
        )));
    }
    let mut cursor = path.parent().map(Path::to_path_buf);
    while let Some(dir) = cursor {
        if dir == board {
            break;
        }
        if std::fs::symlink_metadata(&dir).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(std::io::Error::other(format!(
                "refusing to follow symlink {}",
                dir.display()
            )));
        }
        if !dir.starts_with(board) {
            break;
        }
        cursor = dir.parent().map(Path::to_path_buf);
    }
    Ok(())
}

/// Held while one board directory is edited. Not sendable. Drop releases the
/// lock and removes only the directories this lock created, unless disarmed.
pub struct BoardLock {
    file: Option<std::fs::File>,
    project: PathBuf,
    board: PathBuf,
    created: Vec<PathBuf>,
    lock_file_created: bool,
    cleanup: std::cell::Cell<bool>,
    _nosend: std::marker::PhantomData<*const ()>,
}

impl BoardLock {
    /// Board directory this guard covers.
    #[must_use]
    pub fn board(&self) -> &Path {
        &self.board
    }

    fn project(&self) -> &Path {
        &self.project
    }

    /// Keep directories created while this guard was held.
    pub fn disarm(&self) {
        self.cleanup.set(false);
    }

    /// Whether this guard created the board directory itself.
    #[must_use]
    pub fn created_board(&self) -> bool {
        self.created.iter().any(|path| path == &self.board)
    }
}

impl std::fmt::Debug for BoardLock {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("BoardLock")
    }
}

impl Drop for BoardLock {
    fn drop(&mut self) {
        // A lock file this guard's board creation made is removed while the lock is
        // still held, then unlocked. Another process that opened the old file waits on
        // the same inode, and `lock_board` re-checks the inode after it locks.
        if self.cleanup.get() && self.lock_file_created {
            let _ = std::fs::remove_file(self.board.join(".editor.lock"));
        }
        if let Some(file) = self.file.take() {
            #[cfg(unix)]
            {
                let _ = rustix::fs::flock(&file, rustix::fs::FlockOperation::Unlock);
            }
            drop(file);
        }
        if self.cleanup.get() {
            for path in self.created.iter().rev() {
                let _ = std::fs::remove_dir(path);
            }
        }
    }
}

fn symlink_error(path: &Path) -> std::io::Error {
    std::io::Error::other(format!("refusing to follow symlink {}", path.display()))
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

fn resolved_board(project: &Path, board: &Path) -> PathBuf {
    if board.is_absolute() {
        board.to_path_buf()
    } else {
        project.join(board)
    }
}

fn anchor_board(project: &Path, board: &Path) -> std::io::Result<PathBuf> {
    let project = canonical_root(project)?;
    let board = resolved_board(&project, board);
    let mut missing = Vec::new();
    let mut cursor = board.clone();
    while std::fs::symlink_metadata(&cursor).is_err() {
        let Some(name) = cursor.file_name() else {
            break;
        };
        missing.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            break;
        };
        if parent == cursor {
            break;
        }
        cursor = parent.to_path_buf();
    }
    if is_link(&cursor) {
        return Err(symlink_error(&cursor));
    }
    let mut anchored = if cursor.exists() {
        cursor.canonicalize()?
    } else {
        cursor
    };
    if !anchored.starts_with(&project) && anchored != project {
        return Ok(board);
    }
    for name in missing.iter().rev() {
        anchored.push(name);
    }
    Ok(anchored)
}

/// Refuse symlink escapes. A relative `board` is resolved against `project`.
/// Inside the project, every component from the project root through the board
/// is checked. Outside, the path is trusted up to its deepest existing ancestor:
/// only the board itself and links below that ancestor are refused.
///
/// # Errors
/// Returns an error when a checked component is a symlink.
fn canonical_root(project: &Path) -> std::io::Result<PathBuf> {
    if is_link(project) {
        return Err(symlink_error(project));
    }
    if project.exists() {
        return project.canonicalize();
    }
    let Some(name) = project.file_name() else {
        return Err(std::io::Error::other(format!(
            "cannot resolve {}",
            project.display()
        )));
    };
    let parent = project.parent().unwrap_or(project);
    if is_link(parent) {
        return Err(symlink_error(parent));
    }
    let parent = if parent.exists() {
        parent.canonicalize()?
    } else {
        parent.to_path_buf()
    };
    Ok(parent.join(name))
}

#[cfg(test)]
fn same_spelling(left: &Path, right: &Path) -> bool {
    fn norm(path: &Path) -> PathBuf {
        let mut missing = Vec::new();
        let mut cursor = path.to_path_buf();
        while std::fs::symlink_metadata(&cursor).is_err() {
            if let Some(name) = cursor.file_name() {
                missing.push(name.to_os_string());
            }
            let Some(parent) = cursor.parent() else {
                break;
            };
            if parent == cursor {
                break;
            }
            cursor = parent.to_path_buf();
        }
        let mut base = cursor.canonicalize().unwrap_or(cursor);
        for name in missing.into_iter().rev() {
            base.push(name);
        }
        base
    }
    left == right || norm(left) == norm(right)
}

fn absolute_spelled(path: &Path) -> std::io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

/// Refuse a symlink project root or a symlink component of the board.
///
/// # Errors
/// Returns an error naming the symlink path.
pub fn guard_board(project: &Path, board: &Path) -> std::io::Result<()> {
    if is_link(project) {
        return Err(symlink_error(project));
    }
    let project_spelled = absolute_spelled(project)?;
    let board_spelled = if board.is_absolute() {
        board.to_path_buf()
    } else {
        project_spelled.join(board)
    };
    if let Ok(relative) = board_spelled.strip_prefix(&project_spelled) {
        let mut cursor = project_spelled;
        for component in relative.components() {
            cursor.push(component);
            if is_link(&cursor) {
                return Err(symlink_error(&cursor));
            }
        }
    }
    let project = canonical_root(project)?;
    // The board may be spelled through an alias of the project root (for example
    // `/tmp` against `/private/tmp`). Find the deepest ancestor of the spelling that
    // IS the project root and check every component below it before anything is
    // canonicalized, so a link inside the board cannot be hidden by the alias.
    let mut spellings: Vec<&Path> = board_spelled.ancestors().collect();
    spellings.reverse(); // shallowest first: a link below the root is then walked, not skipped
    for ancestor in spellings {
        if ancestor
            .canonicalize()
            .is_ok_and(|canonical| canonical == project)
        {
            if let Ok(relative) = board_spelled.strip_prefix(ancestor) {
                let mut cursor = ancestor.to_path_buf();
                for component in relative.components() {
                    cursor.push(component);
                    if is_link(&cursor) {
                        return Err(symlink_error(&cursor));
                    }
                }
            }
            break;
        }
    }
    let board = anchor_board(&project, board)?;
    if is_link(&board) {
        return Err(symlink_error(&board));
    }
    if board.starts_with(&project) {
        let mut cursor = project.clone();
        let Ok(relative) = board.strip_prefix(project) else {
            return Ok(());
        };
        for component in relative.components() {
            cursor.push(component);
            if is_link(&cursor) {
                return Err(symlink_error(&cursor));
            }
        }
        return Ok(());
    }
    let mut ancestor = board.clone();
    while std::fs::symlink_metadata(&ancestor).is_err() {
        let Some(parent) = ancestor.parent() else {
            break;
        };
        if parent == ancestor {
            break;
        }
        ancestor = parent.to_path_buf();
    }
    let mut cursor = board;
    while cursor != ancestor {
        if is_link(&cursor) {
            return Err(symlink_error(&cursor));
        }
        let Some(parent) = cursor.parent() else {
            break;
        };
        cursor = parent.to_path_buf();
    }
    Ok(())
}

/// Lock the board for a restore in the CLI.
///
/// # Errors
/// Returns an error when the board or the lock file is a symlink.
pub fn lock_for_restore(project: &Path, board: &Path) -> Result<BoardLock, String> {
    lock_board(project, board).map_err(|error| error.to_string())
}

fn restore_after_sync(parent: &Path, path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("write");
    let tmp = parent.join(format!(".{name}.{}.restore", std::process::id()));
    let mut own_temp = false;
    let result = (|| {
        #[cfg(unix)]
        let mut file = {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(mode & 0o777)
                .open(&tmp)?;
            own_temp = true;
            file.set_permissions(std::fs::Permissions::from_mode(mode & 0o777))?;
            file
        };
        #[cfg(not(unix))]
        let mut file = {
            let _ = mode;
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?;
            own_temp = true;
            file
        };
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)?;
        sync_parent(path).map_err(std::io::Error::other)
    })();
    if result.is_err() && own_temp {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn open_lock_file(path: &Path, exclusive: bool) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        let mut flags = rustix::fs::OFlags::RDWR | rustix::fs::OFlags::NOFOLLOW;
        if exclusive {
            flags |= rustix::fs::OFlags::CREATE | rustix::fs::OFlags::EXCL;
        }
        rustix::fs::open(path, flags, rustix_mode(0o600))
            .map(std::fs::File::from)
            .map_err(std::io::Error::from)
    }
    #[cfg(not(unix))]
    {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true);
        if exclusive {
            options.create_new(true);
        }
        options.open(path)
    }
}

fn lock_board(project: &Path, board: &Path) -> std::io::Result<BoardLock> {
    guard_board(project, board)?;
    let project = canonical_root(project)?;
    let board = anchor_board(&project, board)?;
    let created = create_missing(&board)?;
    let path = board.join(".editor.lock");
    if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        cleanup_created(&created);
        return Err(std::io::Error::other(format!(
            "refusing to follow symlink {}",
            path.display()
        )));
    }
    // Ownership comes from an exclusive create: only the call whose `O_EXCL` open succeeded made
    // the file, so only it may remove it on rollback. A lost race opens the peer's file instead.
    let mut lock_file_created = false;
    let opened: std::io::Result<std::fs::File> = {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let exclusive = open_lock_file(&path, true);
            match exclusive {
                Ok(file) => {
                    lock_file_created = true;
                    break Ok(file);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    match open_lock_file(&path, false) {
                        Err(gone) if gone.kind() == std::io::ErrorKind::NotFound && attempt < 5 => {
                        }
                        other => break other,
                    }
                }
                Err(error) => break Err(error),
            }
        }
    };
    let file = match opened {
        Ok(file) => file,
        Err(error) => {
            cleanup_created(&created);
            return Err(error);
        }
    };
    #[cfg(unix)]
    if let Err(error) =
        rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive)
    {
        cleanup_created(&created);
        return Err(std::io::Error::other(format!(
            "config directory is being edited: {error}"
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let same = match (file.metadata(), std::fs::symlink_metadata(&path)) {
            (Ok(held), Ok(current)) => held.dev() == current.dev() && held.ino() == current.ino(),
            _ => false,
        };
        if !same {
            cleanup_created(&created);
            return Err(std::io::Error::other(
                "config directory is being edited: the lock file was replaced, try again",
            ));
        }
    }
    Ok(BoardLock {
        file: Some(file),
        project,
        board,
        created,
        lock_file_created,
        cleanup: std::cell::Cell::new(true),
        _nosend: std::marker::PhantomData,
    })
}

fn cleanup_created(created: &[PathBuf]) {
    for path in created.iter().rev() {
        let _ = std::fs::remove_dir(path);
    }
}

fn rustix_mode(mode: u32) -> rustix::fs::Mode {
    // Built from named bits: the raw mode type is u16 on macOS and u32 on Linux, so no cast fits both.
    let mut bits = rustix::fs::Mode::empty();
    for (flag, mask) in [
        (rustix::fs::Mode::RUSR, 0o400),
        (rustix::fs::Mode::WUSR, 0o200),
        (rustix::fs::Mode::XUSR, 0o100),
        (rustix::fs::Mode::RGRP, 0o040),
        (rustix::fs::Mode::WGRP, 0o020),
        (rustix::fs::Mode::XGRP, 0o010),
        (rustix::fs::Mode::ROTH, 0o004),
        (rustix::fs::Mode::WOTH, 0o002),
        (rustix::fs::Mode::XOTH, 0o001),
    ] {
        if mode & mask != 0 {
            bits |= flag;
        }
    }
    bits
}

fn create_missing(board: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut existing = board.to_path_buf();
    while std::fs::symlink_metadata(&existing).is_err() {
        let Some(parent) = existing.parent() else {
            break;
        };
        if parent == existing {
            break;
        }
        existing = parent.to_path_buf();
    }
    let mut created = Vec::new();
    let mut cursor = existing;
    if cursor == board {
        return Ok(created);
    }
    let relative = board
        .strip_prefix(&cursor)
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    for component in relative.components() {
        cursor.push(component);
        let step = if is_link(&cursor) {
            Err(symlink_error(&cursor))
        } else {
            match std::fs::create_dir(&cursor) {
                Ok(()) => {
                    created.push(cursor.clone());
                    Ok(())
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
                Err(error) => Err(error),
            }
        };
        if let Err(error) = step {
            cleanup_created(&created);
            return Err(error);
        }
    }
    Ok(created)
}

#[cfg(test)]
fn take_injected_write_failure(path: &Path) -> bool {
    FAIL_WRITE.with(|slot| {
        let mut armed = slot.borrow_mut();
        if armed
            .as_ref()
            .is_some_and(|wanted| same_spelling(wanted, path))
        {
            *armed = None;
            true
        } else {
            false
        }
    })
}

fn atomic_write(
    board: &Path,
    path: &Path,
    bytes: &[u8],
    gate: Option<&dyn Fn() -> Result<(), String>>,
    mode_override: Option<u32>,
) -> std::io::Result<()> {
    atomic_write_tracked(
        board,
        path,
        bytes,
        gate,
        mode_override,
        &std::cell::Cell::new(false),
    )
}

/// `renamed` becomes true once the new bytes are in place, so a caller can tell a write
/// that never touched the target from one that may have left its bytes behind.
fn atomic_write_tracked(
    board: &Path,
    path: &Path,
    bytes: &[u8],
    gate: Option<&dyn Fn() -> Result<(), String>>,
    mode_override: Option<u32>,
    renamed: &std::cell::Cell<bool>,
) -> std::io::Result<()> {
    #[cfg(test)]
    if take_injected_write_failure(path) {
        return Err(std::io::Error::other("injected write failure"));
    }
    if !contained(board, path) {
        return Err(std::io::Error::other(format!(
            "refusing to write {} outside the board",
            path.display()
        )));
    }
    refuse_linked_parent(board, path)?;
    let parent = path.parent().unwrap_or(board);
    if parent.symlink_metadata().is_err() {
        std::fs::create_dir_all(parent)?;
    }
    refuse_symlink(path)?;
    before_replace(path);
    refuse_symlink(path)?;
    let replace_mode = mode_override.or_else(|| {
        std::fs::symlink_metadata(path)
            .ok()
            .filter(|meta| !meta.file_type().is_symlink() && meta.is_file())
            .map(|_| file_mode(path))
    });
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("write");
    let tmp = parent.join(format!(".{name}.{}.tmp", std::process::id()));
    let mut created = false;
    let result = (|| {
        let mut file = {
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(replace_mode.unwrap_or(0o600))
                    .open(&tmp)?;
                created = true;
                if let Some(mode) = replace_mode {
                    use std::os::unix::fs::PermissionsExt;
                    // The mode above is filtered by umask; set it exactly, on the open file.
                    file.set_permissions(std::fs::Permissions::from_mode(mode & 0o777))?;
                }
                file
            }
            #[cfg(not(unix))]
            {
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp)?
            }
        };
        created = true;
        file.write_all(bytes)?;
        after_temp(path);
        refuse_symlink(path)?;
        file.sync_all()?;
        #[cfg(test)]
        WRITE_PHASE.with(|phase| phase.set(1));
        let previous = std::fs::read(path).ok();
        let previous_mode = file_mode(path);
        #[cfg(test)]
        WRITE_PHASE.with(|phase| phase.set(3));
        if let Some(gate) = gate {
            gate().map_err(std::io::Error::other)?;
        }
        std::fs::rename(&tmp, path)?;
        renamed.set(true);
        #[cfg(test)]
        WRITE_PHASE.with(|phase| phase.set(2));
        if let Err(error) = sync_parent_injected(path) {
            let recovered = if let Some(bytes) = previous {
                restore_after_sync(parent, path, &bytes, previous_mode)
            } else {
                std::fs::remove_file(path)
                    .and_then(|()| sync_parent(path).map_err(std::io::Error::other))
            };
            return Err(std::io::Error::other(match recovered {
                Ok(()) => error,
                Err(problem) => format!(
                    "{error}; the previous contents of {} could not be restored: {problem}",
                    path.display()
                ),
            }));
        }
        Ok(())
    })();
    if result.is_err() && created {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn unused_assets(
    board: &Path,
    removed: &str,
    remaining: &[String],
    remaining_domains: &serde_yaml::Mapping,
) -> Result<Vec<String>, String> {
    let catalogue = load_catalogue()?;
    let Some(removed_template) = catalogue.templates.get(removed) else {
        return Ok(Vec::new());
    };
    let mut still = BTreeSet::new();
    for domain in remaining_domains.values() {
        if let Some(workflows) = domain
            .get("workflows")
            .and_then(serde_yaml::Value::as_sequence)
        {
            for workflow in workflows.iter().filter_map(serde_yaml::Value::as_str) {
                still.insert(format!("workflow {workflow}"));
            }
        }
        if let Some(skills) = domain.get("skills").and_then(serde_yaml::Value::as_mapping) {
            for skill in skills.values().filter_map(serde_yaml::Value::as_str) {
                still.insert(format!("skill {skill}"));
            }
        }
    }
    for name in remaining {
        if let Some(template) = catalogue.templates.get(name) {
            for role in &template.roles {
                still.insert(format!("role {role}", role = role.name));
            }
            for workflow in raw_workflows(template) {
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
    for workflow in raw_workflows(removed_template) {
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
    use hboard_core::store::Store as _;

    #[test]
    fn staging_is_inside_the_board_and_removed_on_every_path() {
        let root = std::env::temp_dir().join(format!("hboard-l8-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        let board = project.join(".hboard");
        std::fs::create_dir_all(&board).unwrap();
        let stale = board.join(".activate-stale");
        std::fs::create_dir_all(stale.join("secrets")).unwrap();
        std::fs::write(stale.join("secrets/prompt"), "role prompt\n").unwrap();
        std::fs::write(board.join("skills"), "not a directory\n").unwrap();
        std::fs::write(board.join("roles.yaml"), "roles: {}\n").unwrap();
        std::fs::write(board.join("teams.yaml"), "teams: {}\n").unwrap();
        let err = activate_all(
            &project,
            &board,
            None,
            &[
                Activation {
                    domain: "code".into(),
                    roles: RoleSelection::Recommended,
                    params: BTreeMap::from([("check".into(), "cargo test".into())]),
                },
                Activation {
                    domain: "product".into(),
                    roles: RoleSelection::Recommended,
                    params: BTreeMap::new(),
                },
            ],
        )
        .unwrap_err();
        assert!(
            err.contains("Not a directory") || err.contains("os error 20"),
            "{err}"
        );
        assert!(stale.join("secrets/prompt").is_file());
        assert!(
            stage_names(&board)
                .iter()
                .all(|name| name == ".activate-stale"),
            "{:?}",
            stage_names(&board)
        );

        let fresh = root.join("fresh");
        let fresh_board = fresh.join(".hboard");
        let mode = std::sync::Arc::new(std::sync::Mutex::new(0u32));
        let recorded = std::sync::Arc::clone(&mode);
        let watch = fresh_board.clone();
        BEFORE_APPLY.with(|slot| {
            *slot.borrow_mut() = Some(ArmedHook {
                path: fresh_board.clone(),
                hook: Box::new(move || {
                    let mut found = 0u32;
                    if let Ok(entries) = std::fs::read_dir(&watch) {
                        for entry in entries.flatten() {
                            let name = entry.file_name();
                            if name
                                .to_str()
                                .is_some_and(|name| name.starts_with(".activate-"))
                            {
                                #[cfg(unix)]
                                {
                                    use std::os::unix::fs::PermissionsExt;
                                    found = entry.metadata().unwrap().permissions().mode() & 0o777;
                                }
                            }
                        }
                    }
                    *recorded
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = found;
                }),
            });
        });
        activate_all(
            &fresh,
            &fresh_board,
            None,
            &[Activation {
                domain: "product".into(),
                roles: RoleSelection::Recommended,
                params: BTreeMap::new(),
            }],
        )
        .unwrap();
        assert_eq!(
            *mode
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            0o700
        );
        assert!(
            stage_names(&fresh_board).is_empty(),
            "{:?}",
            stage_names(&fresh_board)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn second_domain_fails_during_the_real_write() {
        let root = std::env::temp_dir().join(format!("hboard-l8-real-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        let board = project.join(".hboard");
        std::fs::create_dir_all(&board).unwrap();
        std::fs::write(board.join("roles.yaml"), "roles: {}\n").unwrap();
        std::fs::write(board.join("teams.yaml"), "teams: {}\n").unwrap();
        let before = tree_bytes(&board);
        FAIL_WRITE.with(|slot| {
            *slot.borrow_mut() = Some(board.join("workflows/product-change.yaml"));
        });
        let err = activate_all(
            &project,
            &board,
            None,
            &[
                Activation {
                    domain: "code".into(),
                    roles: RoleSelection::Recommended,
                    params: BTreeMap::from([("check".into(), "cargo test".into())]),
                },
                Activation {
                    domain: "product".into(),
                    roles: RoleSelection::Recommended,
                    params: BTreeMap::new(),
                },
            ],
        )
        .unwrap_err();
        assert!(err.contains("injected write failure"), "{err}");
        assert!(!board.join(".editor.lock").exists());
        assert_eq!(tree_bytes(&board), before);
        assert!(stage_names(&board).is_empty(), "{:?}", stage_names(&board));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn symlink_board_is_refused_before_staging() {
        let root = std::env::temp_dir().join(format!("hboard-l8-linkboard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o555)).unwrap();
        }
        let project = root.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        std::os::unix::fs::symlink(&outside, project.join(".hboard")).unwrap();
        let err = activate_all(
            &project,
            &project.join(".hboard"),
            None,
            &[Activation {
                domain: "product".into(),
                roles: RoleSelection::Recommended,
                params: BTreeMap::new(),
            }],
        )
        .unwrap_err();
        assert!(err.contains("refusing to follow symlink"), "{err}");
        assert!(
            stage_names(&outside).is_empty(),
            "{:?}",
            stage_names(&outside)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sweep_keeps_a_live_stage_and_drops_a_dead_one() {
        let root = std::env::temp_dir().join(format!("hboard-l8-sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        let board = project.join(".hboard");
        std::fs::create_dir_all(&board).unwrap();
        let live = board.join(format!(".activate-{}-1", std::process::id()));
        std::fs::create_dir_all(&live).unwrap();
        std::fs::write(live.join("kept"), "live\n").unwrap();
        let stale = board.join(".activate-2147483646-1");
        std::fs::create_dir_all(&stale).unwrap();
        std::fs::write(stale.join("old"), "stale\n").unwrap();
        let malformed = board.join(".activate-stale");
        std::fs::create_dir_all(&malformed).unwrap();
        std::fs::write(malformed.join("keep"), "name\n").unwrap();
        let collide = board.join(format!(".activate-{}-1", std::process::id()));
        assert_eq!(collide, live);
        let Err(err) = StageDir::create(&live) else {
            panic!("existing stage is not replaced");
        };
        assert!(
            err.contains("File exists") || err.contains("os error 17"),
            "{err}"
        );
        assert_eq!(
            std::fs::read_to_string(live.join("kept")).unwrap(),
            "live\n"
        );
        activate_all(
            &project,
            &board,
            None,
            &[Activation {
                domain: "product".into(),
                roles: RoleSelection::Recommended,
                params: BTreeMap::new(),
            }],
        )
        .unwrap();
        assert!(live.join("kept").is_file());
        assert!(!stale.exists());
        assert!(malformed.join("keep").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_refuses_a_symlinked_board_and_a_lock_symlink() {
        let root = std::env::temp_dir().join(format!("hboard-l8-rmlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let catalog = "default_domain: custom\ndomains:\n  custom:\n    title: Custom\n    summary: s\n    icon: box\n";
        std::fs::write(outside.join("domains.yaml"), catalog).unwrap();
        let project = root.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        std::os::unix::fs::symlink(&outside, project.join(".hboard")).unwrap();
        let err = remove_at(
            &project,
            &project.join(".hboard"),
            "custom",
            &root.join("none.db"),
            "proj",
        )
        .unwrap_err();
        assert!(err.contains("refusing to follow symlink"), "{err}");
        assert_eq!(
            std::fs::read_to_string(outside.join("domains.yaml")).unwrap(),
            catalog
        );
        let board = root.join("real");
        std::fs::create_dir_all(&board).unwrap();
        std::fs::write(board.join("domains.yaml"), catalog).unwrap();
        let target = root.join("lock-target");
        std::fs::write(&target, "locked\n").unwrap();
        std::os::unix::fs::symlink(&target, board.join(".editor.lock")).unwrap();
        let err = remove_at(&root, &board, "custom", &root.join("none.db"), "proj").unwrap_err();
        assert!(err.contains("refusing to follow symlink"), "{err}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "locked\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn external_board_refuses_a_symlinked_ancestor() {
        let root = std::env::temp_dir().join(format!("hboard-l8-anc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let real = root.join("real");
        std::fs::create_dir_all(real.join("board")).unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let project = root.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        activate_all(
            &project,
            &link.join("board"),
            None,
            &[Activation {
                domain: "product".into(),
                roles: RoleSelection::Recommended,
                params: BTreeMap::new(),
            }],
        )
        .unwrap();
        assert!(real.join("board/domains.yaml").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn template_only_parameter_names_the_workflow() {
        let template_yaml = "\
name: demo
domain:
  title: Demo
  summary: A fixture
  icon: box
  workflows: [\"{{flow}}\"]
teams:
  work:
    roles: [builder]
    workflows: [\"{{flow}}\"]
roles:
  - name: builder
    description: Builds the named workflow
    recommended: true
parameters:
  - name: flow
    description: Workflow name
";
        let workflow = "\
name: ship
applies_to: task
flow:
  - step: builder.do
  - gate: human.approve
    then: { status: approved }
";
        let role = "class: executor\ndescription: Builds the named workflow\nskill: build\n";
        let catalogue = Catalogue {
            templates: BTreeMap::new(),
            files: BTreeMap::from([
                ("demo/template.yaml".into(), template_yaml.as_bytes()),
                ("demo/workflows/ship.yaml".into(), workflow.as_bytes()),
                ("demo/roles/builder.yaml".into(), role.as_bytes()),
            ]),
            families: "families: []\n".into(),
        };
        let template: TemplateDoc = serde_yaml::from_str(template_yaml).unwrap();
        let root = std::env::temp_dir().join(format!("hboard-l8-flow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let selected = BTreeSet::from([String::from("builder")]);
        let err = resolve_params(&template, &catalogue, &selected, &BTreeMap::new(), &project)
            .unwrap_err();
        assert!(err.contains("missing parameter 'flow'"), "{err}");
        assert!(std::fs::read_dir(&project).unwrap().next().is_none());
        let params = BTreeMap::from([("flow".into(), "ship".into())]);
        let resolved = resolve_params(&template, &catalogue, &selected, &params, &project).unwrap();
        let (playable, skipped) = classify_workflows(
            &template,
            &catalogue,
            &selected,
            &BTreeSet::new(),
            &BTreeMap::new(),
            &resolved,
        )
        .unwrap();
        assert!(skipped.is_empty(), "{skipped:?}");
        assert!(playable.contains("ship"), "{playable:?}");
        let board = project.join(".hboard");
        let plan = build_plan(
            &catalogue, &template, &selected, &playable, &resolved, &board, None,
        )
        .unwrap();
        apply_writes(&board, None, &plan.writes).unwrap();
        let workflow_path = board.join("workflows/ship.yaml");
        let written = std::fs::read_to_string(&workflow_path).unwrap();
        assert!(written.contains("name: ship"), "{written}");
        assert!(!board.join("workflows/{{flow}}.yaml").exists());
        let domains = std::fs::read_to_string(board.join("domains.yaml")).unwrap();
        assert!(domains.contains("ship"), "{domains}");
        assert!(!domains.contains("{{flow}}"), "{domains}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn symlink_between_repo_and_board_is_refused() {
        let root = std::env::temp_dir().join(format!("hboard-l8-deep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let outside = root.join("outside");
        std::fs::create_dir_all(outside.join("b")).unwrap();
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("a")).unwrap();
        let board = repo.join("a/b/.hboard");
        let err = activate_all(
            &repo,
            &board,
            None,
            &[Activation {
                domain: "product".into(),
                roles: RoleSelection::Recommended,
                params: BTreeMap::new(),
            }],
        )
        .unwrap_err();
        assert!(err.contains("refusing to follow symlink"), "{err}");
        let removed = remove_at(&repo, &board, "product", &root.join("none.db"), "p");
        assert!(removed.is_err(), "{removed:?}");
        assert!(write_minimal_at(&repo, &board).is_err());
        assert!(!outside.join("b/.hboard").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn live_database_is_not_replaced_by_staging() {
        let root = std::env::temp_dir().join(format!("hboard-l8-db-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        let board = project.join(".hboard");
        std::fs::create_dir_all(&board).unwrap();
        std::fs::write(board.join("board.db"), b"old").unwrap();
        BEFORE_APPLY.with(|slot| {
            *slot.borrow_mut() = Some(ArmedHook {
                path: board.clone(),
                hook: Box::new({
                    let db = board.join("board.db");
                    move || {
                        std::fs::write(&db, b"new").unwrap();
                    }
                }),
            });
        });
        activate_all(
            &project,
            &board,
            None,
            &[Activation {
                domain: "product".into(),
                roles: RoleSelection::Recommended,
                params: BTreeMap::new(),
            }],
        )
        .unwrap();
        assert_eq!(std::fs::read(board.join("board.db")).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn stage_names(board: &Path) -> Vec<String> {
        std::fs::read_dir(board)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".activate-"))
            .collect()
    }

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
        let workflow = "name: coding-task\napplies_to: task\nflow:\n  - step: missing.role\n";
        std::fs::write(board.join("workflows/coding-task.yaml"), workflow).unwrap();
        let roles = board.join("roles.yaml");
        std::fs::write(&roles, "roles: {}\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&roles, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let before = tree_bytes(&board);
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
        assert!(err.contains("E-CFG-016"), "{err}");
        assert_eq!(std::fs::read(&roles).unwrap(), b"roles: {}\n");
        assert!(!board.join(".editor.lock").exists());
        assert_eq!(tree_bytes(&board), before);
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
        let domains = std::fs::read_to_string(project.join(".hboard/domains.yaml")).unwrap();
        assert!(domains.contains("release-prepare"), "{domains}");
        assert!(domains.contains("roadmap-change"), "{domains}");
        assert!(teams.contains("roadmap-change"), "{teams}");
        let missing = root.join("missing.db");
        let unused = remove_domain(&project, "ops", &missing, "proj").unwrap();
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
        let unused = remove_domain(&bare, "custom", &missing, "proj").unwrap();
        assert!(unused.is_empty(), "{unused:?}");
        assert!(!bare.join(".hboard/domains.yaml").exists());
        let db = root.join("records.db");
        let store = hboard_sqlite::SqliteStore::open(db.to_str().unwrap()).unwrap();
        for n in 0..21 {
            insert_open(&store, &format!("rec-{n:02}"));
        }
        let err = remove_domain(&project, "growth", &db, "proj").unwrap_err();
        assert!(err.contains("domain_in_use"), "{err}");
        assert!(err.contains("still has open records"), "{err}");
        assert!(!err.contains("rec-20"), "{err}");
        assert!(err.contains("rec-00"), "{err}");
        assert!(project.join(".hboard/domains.yaml").is_file());
        drop(store);
        let late = root.join("late.db");
        *BEFORE_OPEN_RECORDS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new({
            let late = late.clone();
            let catalog_path = project.join(".hboard/domains.yaml");
            move || {
                assert_eq!(
                    WRITE_PHASE.with(std::cell::Cell::get),
                    1,
                    "hook must run after the last read and before rename"
                );
                let catalog = std::fs::read_to_string(&catalog_path).unwrap();
                assert!(catalog.contains("growth"), "{catalog}");
                let store = hboard_sqlite::SqliteStore::open(late.to_str().unwrap()).unwrap();
                insert_open(&store, "rec-late");
            }
        }));
        let err = remove_domain(&project, "growth", &late, "proj").unwrap_err();
        assert_eq!(WRITE_PHASE.with(std::cell::Cell::get), 1);
        assert!(err.contains("rec-late"), "{err}");
        assert!(err.contains("domain_in_use"), "{err}");
        assert!(project.join(".hboard/domains.yaml").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn peer_edit_between_snapshot_and_rollback_keeps_peer_bytes() {
        let root = std::env::temp_dir().join(format!("hboard-l8-peer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("roles.yaml");
        std::fs::write(&path, b"ours").unwrap();
        let hooked = path.clone();
        BEFORE_ROLLBACK.with(|slot| {
            *slot.borrow_mut() = Some(ArmedHook {
                path: path.clone(),
                hook: Box::new(move || {
                    let _ = std::fs::write(&hooked, b"peer");
                }),
            });
        });
        let owned = still_ours(&path, b"ours");
        assert!(!owned);
        let restored = if still_ours(&path, b"ours") {
            atomic_write(&root, &path, b"snap", None, None)
        } else {
            Ok(())
        };
        restored.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"peer");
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

    #[test]
    fn existing_workflow_path_is_not_overwritten() {
        let root = std::env::temp_dir().join(format!("hboard-l8-path-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        let workflows = project.join(".hboard/workflows");
        std::fs::create_dir_all(&workflows).unwrap();
        let path = workflows.join("release-run.yaml");
        std::fs::write(
            &path,
            "name: local-workflow\napplies_to: release\nflow:\n  - step: releaser.checklist\n  - gate: human.approve\n    then: { status: approved }\n",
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
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("name: local-workflow"), "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn brace_literal_in_check_is_kept() {
        let root = std::env::temp_dir().join(format!("hboard-l8-brace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let mut params = BTreeMap::new();
        params.insert("check".into(), "echo {{literal}}".into());
        activate(
            &project,
            &Activation {
                domain: "code".into(),
                roles: RoleSelection::Named(vec!["builder".into(), "reviewer".into()]),
                params,
            },
        )
        .unwrap();
        let text = std::fs::read_to_string(project.join(".hboard/roles.yaml")).unwrap();
        let value: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
        let check = value
            .get("roles")
            .and_then(|roles| roles.get("builder"))
            .and_then(|role| role.get("check"))
            .and_then(serde_yaml::Value::as_str)
            .unwrap();
        assert_eq!(check, "echo {{literal}}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn symlink_writes_are_refused_and_the_temp_file_is_removed() {
        let root = std::env::temp_dir().join(format!("hboard-l8-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        let board = project.join(".hboard");
        std::fs::create_dir_all(&board).unwrap();
        let target = board.join("roles-target.yaml");
        std::fs::write(&target, "roles: {}\n").unwrap();
        std::os::unix::fs::symlink("roles-target.yaml", board.join("roles.yaml")).unwrap();
        let inode = {
            use std::os::unix::fs::MetadataExt;
            board.join("roles.yaml").symlink_metadata().unwrap().ino()
        };
        let err = activate(
            &project,
            &Activation {
                domain: "product".into(),
                roles: RoleSelection::All,
                params: BTreeMap::new(),
            },
        )
        .unwrap_err();
        assert!(err.contains("refusing to follow symlink"), "{err}");
        assert_eq!(
            {
                use std::os::unix::fs::MetadataExt;
                board.join("roles.yaml").symlink_metadata().unwrap().ino()
            },
            inode
        );

        let planted = root.join("planted");
        let planted_board = planted.join(".hboard");
        std::fs::create_dir_all(&planted_board).unwrap();
        let roles = planted_board.join("roles.yaml");
        std::fs::write(&roles, "roles: {}\n").unwrap();
        BEFORE_REPLACE.with(|slot| {
            *slot.borrow_mut() = Some(ArmedHook {
                path: roles.clone(),
                hook: Box::new({
                    let roles = roles.clone();
                    let target = planted_board.join("elsewhere.yaml");
                    move || {
                        std::fs::write(&target, "roles: {}\n").unwrap();
                        std::fs::remove_file(&roles).unwrap();
                        std::os::unix::fs::symlink("elsewhere.yaml", &roles).unwrap();
                    }
                }),
            });
        });
        let err = activate(
            &planted,
            &Activation {
                domain: "product".into(),
                roles: RoleSelection::All,
                params: BTreeMap::new(),
            },
        )
        .unwrap_err();
        assert!(err.contains("refusing to follow symlink"), "{err}");
        assert!(roles.symlink_metadata().unwrap().file_type().is_symlink());
        assert!(
            temp_names(&planted_board).is_empty(),
            "{:?}",
            temp_names(&planted_board)
        );

        let timed = root.join("timed");
        let timed_board = timed.join(".hboard");
        std::fs::create_dir_all(&timed_board).unwrap();
        let roles = timed_board.join("roles.yaml");
        std::fs::write(&roles, "roles: {}\n").unwrap();
        AFTER_TEMP.with(|slot| {
            *slot.borrow_mut() = Some(ArmedHook {
                path: roles.clone(),
                hook: Box::new({
                    let target = timed_board.join("elsewhere.yaml");
                    move || {
                        std::fs::write(&target, "roles: {}\n").unwrap();
                        std::fs::remove_file(&roles).unwrap();
                        std::os::unix::fs::symlink("elsewhere.yaml", &roles).unwrap();
                    }
                }),
            });
        });
        let err = activate(
            &timed,
            &Activation {
                domain: "product".into(),
                roles: RoleSelection::All,
                params: BTreeMap::new(),
            },
        )
        .unwrap_err();
        assert!(err.contains("refusing to follow symlink"), "{err}");
        assert!(
            temp_names(&timed_board).is_empty(),
            "{:?}",
            temp_names(&timed_board)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn insert_open(store: &hboard_sqlite::SqliteStore, id: &str) {
        store
            .create_record(&hboard_core::store::Record {
                id: id.to_owned(),
                project: "proj".into(),
                kind: "task".into(),
                status: "open".into(),
                fields_json: r#"{"title":"t"}"#.into(),
                links_json: "[]".into(),
                team: None,
                workflow: None,
                run_id: None,
                frozen_digest: None,
                hold_json: None,
                version: 1,
                created_at: "2026-12-08T00:00:00Z".into(),
                updated_at: "2026-12-08T00:00:00Z".into(),
                domains: vec!["growth".into()],
            })
            .unwrap();
    }

    fn temp_names(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp"))
            .collect()
    }

    fn tree_bytes(root: &Path) -> BTreeMap<String, Vec<u8>> {
        let mut out = BTreeMap::new();
        walk_tree(root, root, &mut out);
        out
    }

    fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
        let mut out = BTreeMap::new();
        walk_tree(root, root, &mut out);
        out
    }

    fn walk_tree(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            let mode = {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    meta.permissions().mode() & 0o777
                }
                #[cfg(not(unix))]
                {
                    0
                }
            };
            if meta.file_type().is_symlink() {
                let target = std::fs::read_link(&path).unwrap();
                out.insert(
                    rel,
                    format!("link:{mode:o}:{}", target.display()).into_bytes(),
                );
            } else if meta.is_dir() {
                out.insert(rel, format!("dir:{mode:o}").into_bytes());
                walk_tree(root, &path, out);
            } else {
                let mut body = format!("file:{mode:o}\n").into_bytes();
                body.extend(std::fs::read(&path).unwrap());
                out.insert(rel, body);
            }
        }
    }

    #[test]
    fn alias_spelled_board_with_a_symlink_inside_is_refused() {
        // The same project reached through an alias of its root (like /tmp and /private/tmp):
        // a link inside the board must still be found, not hidden by canonicalizing the alias.
        let root = std::env::temp_dir().join(format!("hboard-l8-alias-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let real = root.join("real");
        let outside = root.join("outside");
        std::fs::create_dir_all(real.join("proj")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&real, root.join("alias")).unwrap();
        std::os::unix::fs::symlink(&outside, real.join("proj/.hboard")).unwrap();
        let project = real.join("proj");
        let spelled = root.join("alias/proj/.hboard");
        let err = guard_board(&project, &spelled).unwrap_err();
        assert!(
            err.to_string().contains("refusing to follow symlink"),
            "{err}"
        );
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn replace_regular_refuses_a_destination_outside_the_board() {
        let root = std::env::temp_dir().join(format!("hboard-l8-outside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let board = root.join("board");
        std::fs::create_dir_all(&board).unwrap();
        let elsewhere = root.join("elsewhere.yaml");
        let err = replace_regular(&board, &elsewhere, b"x").unwrap_err();
        assert!(err.contains("outside the board"), "{err}");
        assert!(!elsewhere.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn minimal_init_with_a_dangling_teams_link_creates_nothing() {
        let root = std::env::temp_dir().join(format!("hboard-l8-minimal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        let board = project.join(".hboard");
        std::fs::create_dir_all(&board).unwrap();
        std::os::unix::fs::symlink(root.join("missing"), board.join("teams.yaml")).unwrap();
        let before = tree(&project);
        let err = write_minimal_at(&project, &board).unwrap_err();
        assert!(
            err.to_string().contains("refusing to follow symlink"),
            "{err}"
        );
        assert_eq!(tree(&project), before, "roles.yaml must not be left behind");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_directory_sync_after_rename_restores_bytes_and_mode_and_leaves_no_temp() {
        let root = std::env::temp_dir().join(format!("hboard-l8-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let board = root.join("board");
        std::fs::create_dir_all(&board).unwrap();
        let path = board.join("domains.yaml");
        std::fs::write(&path, b"old: 1\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        }
        FAIL_SYNC_AFTER_RENAME.with(|slot| *slot.borrow_mut() = Some(path.clone()));
        let err = atomic_write(&board, &path, b"new: 2\n", None, None).unwrap_err();
        assert!(
            err.to_string().contains("injected directory sync failure"),
            "{err}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"old: 1\n");
        assert_eq!(file_mode(&path), 0o640, "the original mode comes back");
        let names: Vec<String> = std::fs::read_dir(&board)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec!["domains.yaml".to_owned()],
            "no .tmp or .restore left: {names:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_lock_file_made_by_a_peer_is_never_removed_by_this_call() {
        let root = std::env::temp_dir().join(format!("hboard-l8-peerlock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let board = root.join(".hboard");
        std::fs::create_dir_all(&board).unwrap();
        // The peer created the lock file after the board existed; this call only opens it.
        std::fs::write(board.join(".editor.lock"), b"").unwrap();
        let lock = lock_board(&root, &board).unwrap();
        lock.cleanup.set(true);
        drop(lock);
        assert!(board.join(".editor.lock").exists());
        let lock = lock_board(&root, &board).unwrap();
        drop(lock);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_edit_that_created_its_board_leaves_no_lock_file_behind() {
        let root = std::env::temp_dir().join(format!("hboard-l8-lockgone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let board = project.join(".hboard");
        {
            let lock = lock_board(&project, &board).unwrap();
            assert!(lock.created_board());
            // a second writer while the first holds the lock is refused
            let busy = lock_board(&project, &board).unwrap_err();
            assert!(busy.to_string().contains("being edited"), "{busy}");
            assert!(board.join(".editor.lock").exists());
        }
        assert!(
            !board.exists(),
            "the board and its lock file are gone: {:?}",
            tree(&project)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dot_dot_paths_never_leave_the_board() {
        let root = std::env::temp_dir().join(format!("hboard-l8-dotdot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let board = root.join("board");
        std::fs::create_dir_all(&board).unwrap();
        let sibling = root.join("sibling.yaml");
        std::fs::write(&sibling, b"keep\n").unwrap();
        let sneaky = board.join("../sibling.yaml");
        let err = remove_regular(&board, &sneaky).unwrap_err();
        assert!(err.contains("outside the board"), "{err}");
        let err = replace_regular(&board, &sneaky, b"x").unwrap_err();
        assert!(err.contains("outside the board"), "{err}");
        assert_eq!(std::fs::read(&sibling).unwrap(), b"keep\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn alias_spelling_plus_a_link_to_the_project_root_is_refused() {
        let root = std::env::temp_dir().join(format!("hboard-l8-rootlink2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let real = root.join("real");
        let project = real.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        std::os::unix::fs::symlink(&real, root.join("alias")).unwrap();
        // proj/loop points back at proj itself: below the root, so it must be walked, not skipped.
        std::os::unix::fs::symlink(&project, project.join("loop")).unwrap();
        let spelled = root.join("alias/proj/loop/.hboard");
        let err = guard_board(&project, &spelled).unwrap_err();
        assert!(
            err.to_string().contains("refusing to follow symlink"),
            "{err}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_backup_is_read_before_the_removal_gate_runs() {
        let root = std::env::temp_dir().join(format!("hboard-l8-order-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let board = root.join("board");
        std::fs::create_dir_all(&board).unwrap();
        let path = board.join("domains.yaml");
        std::fs::write(&path, b"old: 1\n").unwrap();
        let seen = std::cell::Cell::new(0_u8);
        let gate = || {
            seen.set(WRITE_PHASE.with(std::cell::Cell::get));
            Err("stop here".to_owned())
        };
        let err = atomic_write(&board, &path, b"new: 2\n", Some(&gate), None).unwrap_err();
        assert!(err.to_string().contains("stop here"), "{err}");
        assert_eq!(
            seen.get(),
            3,
            "the gate ran before the previous bytes were read"
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"old: 1\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn symlink_project_root_is_refused_and_not_followed() {
        let root = std::env::temp_dir().join(format!("hboard-l8-rootlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let real = root.join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let err = write_minimal_at(&link, &link.join(".hboard")).unwrap_err();
        assert!(
            err.to_string().contains("refusing to follow symlink"),
            "{err}"
        );
        let shown = link.display().to_string();
        assert!(err.to_string().contains(&shown), "{err}");
        assert!(!real.join(".hboard").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reactivation_keeps_the_domain_workflow_list() {
        let root = std::env::temp_dir().join(format!("hboard-l8-react-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        activate(
            &project,
            &Activation {
                domain: "product".into(),
                roles: RoleSelection::Recommended,
                params: BTreeMap::new(),
            },
        )
        .unwrap();
        let path = project.join(".hboard/domains.yaml");
        let source =
            std::fs::read_to_string(project.join(".hboard/workflows/product-change.yaml")).unwrap();
        std::fs::write(
            project.join(".hboard/workflows/local-extra.yaml"),
            source.replace("product-change", "local-extra"),
        )
        .unwrap();
        // The person's list names only their own workflow. `product-change.yaml` is still on
        // disk, so reactivation must not take it over and add it back: an existing file is a
        // conflict, never newly installable.
        let list = |path: &Path| -> BTreeSet<String> {
            let value: serde_yaml::Value =
                serde_yaml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            value
                .get("domains")
                .and_then(|domains| domains.get("product"))
                .and_then(|product| product.get("workflows"))
                .and_then(serde_yaml::Value::as_sequence)
                .unwrap()
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        };
        let reactivate = || {
            activate(
                &project,
                &Activation {
                    domain: "product".into(),
                    roles: RoleSelection::Recommended,
                    params: BTreeMap::new(),
                },
            )
            .unwrap();
        };
        let mut value: serde_yaml::Value =
            serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        *value
            .get_mut("domains")
            .and_then(|domains| domains.get_mut("product"))
            .and_then(|product| product.get_mut("workflows"))
            .unwrap() = serde_yaml::from_str("[local-extra]").unwrap();
        std::fs::write(&path, serde_yaml::to_string(&value).unwrap()).unwrap();
        reactivate();
        assert_eq!(list(&path), BTreeSet::from(["local-extra".to_owned()]));
        // Once the file is really gone the workflow is installable again and is listed with the
        // person's own entry, which stays.
        std::fs::remove_file(project.join(".hboard/workflows/product-change.yaml")).unwrap();
        reactivate();
        assert_eq!(
            list(&path),
            BTreeSet::from(["local-extra".to_owned(), "product-change".to_owned()])
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn two_projects_resolve_their_own_board_and_the_same_relative_database() {
        let root = std::env::temp_dir().join(format!("hboard-l8-resolve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let one = root.join("one");
        let two = root.join("two");
        std::fs::create_dir_all(&one).unwrap();
        std::fs::create_dir_all(&two).unwrap();
        let first = resolve_board_and_db(&one, None, "data/board.db").unwrap();
        let second = resolve_board_and_db(&two, Some("nested"), "data/board.db").unwrap();
        assert_eq!(first.board, one.canonicalize().unwrap().join(".hboard"));
        assert_eq!(second.board, two.canonicalize().unwrap().join("nested"));
        assert_eq!(first.database, PathBuf::from("data/board.db"));
        assert_eq!(second.database, first.database);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn relative_board_and_library_entries_refuse_an_ancestor_symlink() {
        let root = std::env::temp_dir().join(format!("hboard-l8-rel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        let outside = root.join("out");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::os::unix::fs::symlink(&outside, project.join("a")).unwrap();
        let relative = Path::new("a/board");
        let err = activate_with(
            &project,
            relative,
            None,
            &Activation {
                domain: "product".into(),
                roles: RoleSelection::Recommended,
                params: BTreeMap::new(),
            },
        )
        .unwrap_err();
        assert!(err.contains("refusing to follow symlink"), "{err}");
        let err = remove_at(&project, relative, "product", &root.join("none.db"), "p").unwrap_err();
        assert!(err.contains("refusing to follow symlink"), "{err}");
        assert!(!outside.join("board").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn live_non_plan_files_keep_bytes_changed_before_compare() {
        let root = std::env::temp_dir().join(format!("hboard-l8-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let project = root.join("proj");
        let board = project.join(".hboard");
        std::fs::create_dir_all(board.join("workflows")).unwrap();
        std::fs::create_dir_all(board.join("roles")).unwrap();
        std::fs::write(board.join("workflows/x.sqlite3"), b"old-db").unwrap();
        std::fs::write(board.join("roles/y.bin"), b"old-bin").unwrap();
        let db = board.join("workflows/x.sqlite3");
        let bin = board.join("roles/y.bin");
        BEFORE_APPLY.with(|slot| {
            *slot.borrow_mut() = Some(ArmedHook {
                path: board.clone(),
                hook: Box::new({
                    let db = db.clone();
                    let bin = bin.clone();
                    move || {
                        std::fs::write(&db, b"live-db").unwrap();
                        std::fs::write(&bin, b"live-bin").unwrap();
                    }
                }),
            });
        });
        activate_all(
            &project,
            &board,
            None,
            &[Activation {
                domain: "product".into(),
                roles: RoleSelection::Recommended,
                params: BTreeMap::new(),
            }],
        )
        .unwrap();
        assert_eq!(std::fs::read(&db).unwrap(), b"live-db");
        assert_eq!(std::fs::read(&bin).unwrap(), b"live-bin");
        let _ = std::fs::remove_dir_all(&root);
    }
}
