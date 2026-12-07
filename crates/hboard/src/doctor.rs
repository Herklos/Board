//! H7: `hboard doctor`. One line per check (ok/warn/fail/info, subject,
//! remedy); exit 0 clean, 1 on warnings, 2 on failures. `--json` prints an
//! array. Works offline: it opens the project databases directly.

use hboard_core::config::daemon::DaemonConfig;
use hboard_core::config::{
    validator::validate,
    workflows::{role_class, BoardConfig},
};
use hboard_core::engine::clock::{format_epoch, parse_epoch};
use hboard_core::store::devices::DeviceStore;
use hboard_core::store::Store;
use hboard_sqlite::{SqliteStore, SCHEMA_VERSION};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

const STATES: [&str; 10] = [
    "queued",
    "leased",
    "awaiting_approval",
    "accepted",
    "rejected",
    "needs_check",
    "held",
    "done",
    "blocked",
    "failed",
];

/// Severity of one doctor check.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// The check passed.
    Ok,
    /// The check found a problem that does not fail the run.
    Warn,
    /// The check found a problem that fails the run.
    Fail,
    /// The check reports a fact, not a pass or a failure.
    Info,
}

/// One doctor finding: a level, a subject, and an optional remedy.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Check {
    /// Whether this check passed, warned, failed, or is informational.
    pub level: Level,
    /// What was checked, in one line.
    pub subject: String,
    /// How to fix it, or empty when there is nothing to do.
    pub remedy: String,
}

impl Check {
    fn ok(subject: impl Into<String>) -> Self {
        Check {
            level: Level::Ok,
            subject: subject.into(),
            remedy: String::new(),
        }
    }
    fn warn(subject: impl Into<String>, remedy: impl Into<String>) -> Self {
        Check {
            level: Level::Warn,
            subject: subject.into(),
            remedy: remedy.into(),
        }
    }
    fn fail(subject: impl Into<String>, remedy: impl Into<String>) -> Self {
        Check {
            level: Level::Fail,
            subject: subject.into(),
            remedy: remedy.into(),
        }
    }
    fn info(subject: impl Into<String>) -> Self {
        Check {
            level: Level::Info,
            subject: subject.into(),
            remedy: String::new(),
        }
    }
    /// Formats this check as `level subject` or `level subject -- remedy`.
    #[must_use]
    pub fn line(&self) -> String {
        let lvl = match self.level {
            Level::Ok => "ok",
            Level::Warn => "warn",
            Level::Fail => "fail",
            Level::Info => "info",
        };
        let subject = crate::explain::doctor_subject(&self.subject);
        if self.remedy.is_empty() {
            format!("{lvl} {subject}")
        } else {
            format!("{lvl} {subject} -- {}", self.remedy)
        }
    }
    /// Returns this check as JSON with keys `level`, `subject`, and `remedy`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "level": match self.level {
                Level::Ok => "ok",
                Level::Warn => "warn",
                Level::Fail => "fail",
                Level::Info => "info",
            },
            "subject": self.subject,
            "remedy": self.remedy,
        })
    }
}

/// Exit code: 0 clean, 1 warnings, 2 failures.
#[must_use]
pub fn exit_code(checks: &[Check]) -> i32 {
    if checks.iter().any(|c| c.level == Level::Fail) {
        2
    } else {
        i32::from(checks.iter().any(|c| c.level == Level::Warn))
    }
}

fn mode_of(p: &Path) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p)
            .ok()
            .map(|m| m.permissions().mode() & 0o777)
    }
    #[cfg(not(unix))]
    {
        let _ = p;
        None
    }
}

fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(bin).exists()))
}

fn check_board_roles(project: &str, dir: &Path, board: &BoardConfig, out: &mut Vec<Check>) {
    let problems = crate::first_run::qualify_problems(dir, validate(board));
    if problems.is_empty() {
        out.push(Check::ok(format!("project {project}: .hboard validates")));
    }
    for problem in problems {
        out.push(Check::fail(
            format!(
                "project {project}: {}:{}: {}",
                problem.file, problem.line, problem.message
            ),
            "fix the config file named; see docs/CONFIG_ERRORS.md",
        ));
    }
    let mut missing: Vec<_> = board
        .roles
        .roles
        .iter()
        .filter(|(_, role)| {
            role.description
                .as_deref()
                .is_none_or(|text| text.trim().is_empty())
        })
        .map(|(name, _)| name)
        .collect();
    missing.sort_unstable();
    for role in missing {
        out.push(Check::warn(
            format!("project {project}: role {role} has no description"),
            "add a plain-text description in roles.yaml",
        ));
    }
    let mut unclassified: Vec<_> = board
        .roles
        .roles
        .iter()
        .filter(|(_, role)| role_class(role).is_none())
        .map(|(name, _)| name)
        .collect();
    unclassified.sort_unstable();
    for role in unclassified {
        out.push(Check::warn(
            format!("project {project}: role {role} has no class"),
            "set class to manager, executor, or validator to classify this role",
        ));
    }
    let mut undrafted = std::collections::BTreeSet::new();
    for workflow in &board.workflows {
        for raw in workflow.applies_to.split(',') {
            let kind = raw.trim();
            if !matches!(kind, "epic" | "release" | "milestone" | "risk" | "idea") {
                continue;
            }
            let drafted = board
                .roles
                .roles
                .values()
                .any(|role| role.writes.iter().any(|write| write == kind));
            if !drafted {
                undrafted.insert(kind.to_string());
            }
        }
    }
    if !undrafted.is_empty() {
        let kinds = undrafted.into_iter().collect::<Vec<_>>().join(", ");
        out.push(Check::warn(
            format!("project {project}: PM items have no drafter ({kinds})"),
            "add a role that writes each project-management kind",
        ));
    }
}

fn projects_of(cfg: &DaemonConfig, home: &Path) -> Vec<hboard_core::config::daemon::ProjectConfig> {
    if cfg.projects.is_empty() {
        vec![hboard_core::config::daemon::ProjectConfig {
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

/// Bytes of a SQLite database plus its WAL file, when that file exists.
#[must_use]
pub fn database_bytes(path: &std::path::Path) -> u64 {
    fn len(path: &std::path::Path) -> u64 {
        std::fs::metadata(path).map_or(0, |meta| meta.len())
    }
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    len(path).saturating_add(len(std::path::Path::new(&wal)))
}

/// One duration for status. `1s` stays `1s` instead of `1s (1s)`.
#[must_use]
pub fn uptime_phrase(seconds: i64) -> String {
    if seconds >= 60 {
        format!("{}m{}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

/// Reports whether the embedded UI bundle is the real build or the placeholder.
#[must_use]
pub fn embedded_app_check(source: &str) -> Check {
    let subject = format!("embedded app bundle: {source}");
    if source == "placeholder" {
        Check::warn(
            subject,
            "build the UI with bash app/scripts/setup.sh and bash app/scripts/build.sh, then rebuild the binary with cargo build --release",
        )
    } else {
        Check::info(subject)
    }
}

const CANON_SNAPSHOT_WARNING_BYTES: i64 = 64 * 1024 * 1024;

fn check_inheritance(
    project: &hboard_core::config::daemon::ProjectConfig,
    cfg: &DaemonConfig,
    out: &mut Vec<Check>,
) {
    for rule in &project.inherits {
        let source = cfg.projects.iter().find(|source| source.name == rule.from);
        let readable = source.is_some_and(|source| {
            hboard_sqlite::inspect_canon_snapshots(Path::new(&source.db_path), &source.name).is_ok()
        });
        if !readable {
            out.push(Check::warn(
                format!(
                    "project {}: inherited source {} is unavailable",
                    project.name, rule.from
                ),
                "host the source project with a readable database to use its canon in new claims",
            ));
        }
    }
}

fn check_canon_snapshots(path: &Path, project: &str, out: &mut Vec<Check>) {
    match hboard_sqlite::inspect_canon_snapshots(path, project) {
        Ok((count, bytes)) => {
            let subject = format!("project {project}: {count} canon snapshots ({bytes} bytes)");
            if bytes > CANON_SNAPSHOT_WARNING_BYTES {
                out.push(Check::warn(
                    subject,
                    "canon snapshots exceed 64 MiB; review disk and backup capacity",
                ));
            } else {
                out.push(Check::info(subject));
            }
        }
        Err(error) => out.push(Check::warn(
            format!("project {project}: canon snapshot size unavailable"),
            error.to_string(),
        )),
    }
}

fn check_domain_scopes(
    store: &dyn Store,
    project: &str,
    catalog: &hboard_core::config::domains::DomainsFile,
    live_since: i64,
    out: &mut Vec<Check>,
) -> Result<(), hboard_core::store::StoreError> {
    let sessions = store.list_sessions()?;
    for agent in store.list_agents_with_revoked()? {
        let allowed = store.agent_domains(&agent.id)?;
        let subject = format!(
            "project {project}: token {} allowed domains [{}]",
            agent.id,
            allowed.join(", ")
        );
        let missing: Vec<_> = allowed
            .iter()
            .filter(|name| !catalog.domains.contains_key(*name))
            .map(String::as_str)
            .collect();
        if missing.is_empty() {
            out.push(Check::info(subject));
        } else {
            out.push(Check::warn(
                subject,
                format!("missing from domains.yaml: {}", missing.join(", ")),
            ));
        }
        for session in sessions.iter().filter(|session| {
            agent.revoked_at.is_none()
                && session.agent_id == agent.id
                && session.role == agent.role
                && parse_epoch(&session.last_call_at) > live_since
        }) {
            let domains = store.session_domains(&session.id)?;
            let skill = session.skill.as_ref().map_or_else(String::new, |skill| {
                format!(" skill {}@{}", skill.name, skill.digest)
            });
            out.push(Check::info(format!(
                "project {project}: token {} live session {} domains [{}]{skill}",
                agent.id,
                session.id,
                domains.join(", ")
            )));
        }
    }
    Ok(())
}

/// Run all checks against the daemon home `home` (the directory that holds
/// `.hboard/`). `project` filters to one project's checks where applicable.
#[expect(
    clippy::too_many_lines,
    reason = "each check stays inline so the report order is the source order"
)]
#[must_use]
pub fn run_doctor(home: &Path, project: Option<&str>) -> Vec<Check> {
    let mut out = vec![embedded_app_check(crate::app::EMBEDDED_SOURCE)];
    let daemon_yaml = home.join(".hboard/daemon.yaml");
    let cfg = match DaemonConfig::load_for_doctor(&daemon_yaml) {
        Ok(c) => {
            out.push(Check::ok("daemon.yaml parses"));
            c
        }
        Err(e) => {
            out.push(Check::fail(
                "daemon.yaml parses",
                format!("fix the file: {e}"),
            ));
            return out;
        }
    };

    let mut inactivity_minutes = cfg.inactivity_minutes;
    match hboard_sqlite::settings::timing_differences(&home.join(".hboard"), &cfg) {
        Ok(differences) => {
            for difference in differences {
                if difference.key == "inactivity_minutes" {
                    inactivity_minutes = difference.value;
                }
                out.push(Check::warn(
                    format!(
                        "timing override {} = {} (file/default {})",
                        difference.key, difference.value, difference.file_value
                    ),
                    "review owner timing settings",
                ));
            }
        }
        Err(_) => out.push(Check::warn(
            "settings.db could not be read",
            "check the settings database",
        )),
    }

    let loopback = cfg.listen.starts_with("localhost:")
        || cfg
            .listen
            .parse::<SocketAddr>()
            .is_ok_and(|addr| addr.ip().is_loopback());
    if loopback {
        out.push(Check::ok(format!("listen {} is loopback", cfg.listen)));
    } else {
        out.push(Check::warn(
            format!("listen {} is not loopback", cfg.listen),
            "bind 127.0.0.1 or a tailnet address; HBoard is tailnet-only",
        ));
    }
    if let Err(e) = crate::api::server::check_listen(&cfg.listen, cfg.listen_all_interfaces) {
        out.push(Check::fail("listen is allowed", e));
    }
    if cfg.public_url.is_none() && !loopback {
        if crate::up::is_wildcard_listen(&cfg.listen) {
            out.push(Check::warn(
                format!("listen {} is a wildcard address and public_url is not set", cfg.listen),
                "set public_url in daemon.yaml to give hboard up a usable address and allow UI POSTs from that address",
            ));
        } else {
            out.push(Check::warn(
                "public_url is not set and listen is not loopback",
                "set public_url in daemon.yaml to the http(s) URL the tailnet peers use, or UI POSTs from that name are refused by the Origin check",
            ));
        }
    }
    if let Err(e) = hboard_core::config::validator::validate_daemon(&cfg) {
        out.push(Check::fail("daemon.yaml public_url", e));
    }
    let daemon_text = std::fs::read_to_string(&daemon_yaml).unwrap_or_default();
    for problem in hboard_core::config::routing::validate_routing(
        &daemon_yaml.display().to_string(),
        &daemon_text,
        &cfg,
        &hboard_core::config::routing::AdapterCatalog::builtin(),
    ) {
        out.push(Check::fail(
            format!("{}:{}: {}", problem.file, problem.line, problem.message),
            "fix the content routing in daemon.yaml",
        ));
    }

    // UI secret mode (created on first daemon start / login).
    let secret = home.join(".hboard/ui-secret");
    if secret.exists() {
        match mode_of(&secret) {
            Some(m) if m.trailing_zeros() >= 6 => {
                out.push(Check::ok("ui-secret mode is 0600 or stricter"));
            }
            Some(m) => out.push(Check::fail(
                format!("ui-secret mode is {m:04o}"),
                format!("chmod 600 {}", secret.display()),
            )),
            None => out.push(Check::warn("ui-secret mode unreadable", "check the file")),
        }
    } else {
        out.push(Check::warn(
            "ui-secret missing (created on first daemon start)",
            "start the daemon once or log in to the web UI",
        ));
    }

    // S5: the devices database (paired devices + pairing codes, hashes only).
    let devices_db = home.join(".hboard/devices.db");
    if devices_db.exists() {
        match mode_of(&devices_db) {
            Some(m) if m.trailing_zeros() >= 6 => {
                out.push(Check::ok("devices.db mode is 0600 or stricter"));
            }
            Some(m) => out.push(Check::fail(
                format!("devices.db mode is {m:04o}"),
                format!("chmod 600 {}", devices_db.display()),
            )),
            None => out.push(Check::warn("devices.db mode unreadable", "check the file")),
        }
        match hboard_sqlite::devices::DevicesDb::open(&devices_db.to_string_lossy()) {
            Ok(db) => {
                let active = db
                    .list_devices()
                    .map_or(0, |l| l.iter().filter(|d| d.revoked_at.is_none()).count());
                out.push(Check::info(format!(
                    "devices.db schema {} with {active} active device(s)",
                    db.schema_version().unwrap_or(0)
                )));
            }
            Err(e) => out.push(Check::fail(
                "devices.db opens",
                format!("{e}; move it aside and restart the daemon to recreate it"),
            )),
        }
    } else {
        out.push(Check::warn(
            "devices.db missing (created on first daemon start)",
            "pairing needs it; start the daemon once",
        ));
    }

    // System clock sanity: leases and cron read it; anything before 2025 is wrong.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().cast_signed());
    if now > 1_735_689_600 {
        out.push(Check::ok("system clock is past 2025-01-01"));
    } else {
        out.push(Check::warn(
            "system clock looks wrong (before 2025-01-01)",
            "fix the machine clock; leases and cron depend on it",
        ));
    }
    for (subject, remedy) in crate::mirror::mirror_warnings(&home.join(".hboard"), &cfg.backup, now)
    {
        out.push(Check::warn(subject, remedy));
    }

    // Harnesses on PATH (info); hboard itself must be (warn if not).
    for h in ["claude", "codex"] {
        if on_path(h) {
            out.push(Check::info(format!("{h} found on PATH")));
        } else {
            out.push(Check::info(format!("{h} not on PATH")));
        }
    }
    if on_path("hboard") {
        out.push(Check::ok("hboard found on PATH"));
    } else {
        out.push(Check::warn(
            "hboard not on PATH",
            "install the binary or add it to PATH so harnesses can start the shim",
        ));
    }

    // Per project.
    let projects = projects_of(&cfg, home);
    let selected: Vec<_> = projects
        .iter()
        .filter(|p| project.is_none_or(|n| n == p.name))
        .cloned()
        .collect();
    if selected.is_empty() {
        out.push(Check::fail(
            format!("project '{}' listed in daemon.yaml", project.unwrap_or("")),
            "add it under projects: or drop --project",
        ));
        return out;
    }
    let mut reported_adapters = std::collections::BTreeSet::new();
    for project_cfg in &selected {
        for view in hboard_core::config::routing::route_views(project_cfg, &cfg) {
            if reported_adapters.insert(view.adapter.clone()) {
                out.push(Check::info(format!(
                    "adapter {} capabilities: {}",
                    view.adapter,
                    view.capabilities.join(", ")
                )));
            }
        }
    }
    for p in &selected {
        check_inheritance(p, &cfg, &mut out);
    }
    for p in &selected {
        let name = &p.name;
        // Config validates (D1: config_dir override, else <repo_path>/.hboard/).
        let hb = crate::config_dir_of(p);
        let catalog = match BoardConfig::load_with_library(&hb, cfg.roles_library.as_deref()) {
            Ok(board) => {
                check_board_roles(name, &hb, &board, &mut out);
                Some(board.domains)
            }
            Err(e) => {
                out.push(Check::fail(format!("project {name}: .hboard loads"), e));
                None
            }
        };
        // Database file mode first (SqliteStore::open tightens it to 0600,
        // so check what is on disk before opening).
        let db = PathBuf::from(&p.db_path);
        if db.exists() {
            match mode_of(&db) {
                Some(m) if m.trailing_zeros() >= 6 => out.push(Check::ok(format!(
                    "project {name}: db mode (and the role tokens inside, C8) is 0600 or stricter"
                ))),
                Some(m) => out.push(Check::fail(
                    format!("project {name}: db mode is {m:04o}"),
                    format!("chmod 600 {}", db.display()),
                )),
                None => {}
            }
        }
        // Database opens, integrity, schema version.
        match SqliteStore::open(db.to_str().unwrap_or("")) {
            Ok(store) => {
                check_canon_snapshots(&db, name, &mut out);
                if let Some(catalog) = &catalog {
                    let live_since = now.saturating_sub(inactivity_minutes.saturating_mul(60));
                    if let Err(error) =
                        check_domain_scopes(&store, name, catalog, live_since, &mut out)
                    {
                        out.push(Check::warn(
                            format!("project {name}: token domain scopes unavailable"),
                            error.to_string(),
                        ));
                    }
                }
                match store.integrity_check() {
                    Ok(ic) if ic == "ok" => {
                        out.push(Check::ok(format!("project {name}: db integrity ok")));
                    }
                    Ok(ic) => out.push(Check::fail(
                        format!("project {name}: db integrity"),
                        format!(
                            "integrity_check said {ic}; restore from a backup (hboard restore)"
                        ),
                    )),
                    Err(e) => out.push(Check::fail(
                        format!("project {name}: db integrity"),
                        e.to_string(),
                    )),
                }
                // W4-2: pre-migration backup copies next to the db are info rows.
                if let (Some(parent), Some(fname)) = (db.parent(), db.file_name()) {
                    let prefix = format!("{}.pre-v", fname.to_string_lossy());
                    if let Ok(rd) = std::fs::read_dir(parent) {
                        for e in rd.flatten() {
                            let en = e.file_name().to_string_lossy().into_owned();
                            if en.starts_with(&prefix)
                                && Path::new(&en)
                                    .extension()
                                    .is_some_and(|ext| ext.eq_ignore_ascii_case("bak"))
                            {
                                out.push(Check::info(format!(
                                    "project {name}: pre-migration backup {en} (consistent copy made before the upgrade; delete it when you are satisfied)"
                                )));
                            }
                        }
                    }
                }
                match store.schema_version() {
                    Ok(v) if v <= SCHEMA_VERSION => out.push(Check::ok(format!(
                        "project {name}: schema version {v} <= binary {SCHEMA_VERSION}"
                    ))),
                    Ok(v) => out.push(Check::fail(
                        format!(
                            "project {name}: schema version {v} newer than binary {SCHEMA_VERSION}"
                        ),
                        "upgrade the hboard binary before touching this database",
                    )),
                    Err(e) => out.push(Check::fail(
                        format!("project {name}: schema version"),
                        e.to_string(),
                    )),
                }
                // Stale leases: leased steps whose lease_expires_at is in the past.
                let now_s = format_epoch(now);
                let stale = store
                    .list_steps_by_state(name, "leased")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|s| s.lease_expires_at.as_deref().is_some_and(|e| *e < *now_s))
                    .count();
                if stale > 0 {
                    out.push(Check::warn(
                        format!("project {name}: {stale} lease(s) past expiry"),
                        "the sweeper moves them to needs_check; if it does not, restart the daemon",
                    ));
                } else {
                    out.push(Check::ok(format!("project {name}: no stale leases")));
                }
                // Orphan steps (run missing) and orphan verdicts (step missing).
                let mut orphan_steps = 0i64;
                for st in STATES {
                    for s in store.list_steps_by_state(name, st).unwrap_or_default() {
                        if store.get_run(&s.run_id).is_err() {
                            orphan_steps += 1;
                        }
                    }
                }
                let mut orphan_verdicts = 0i64;
                for v in store.list_all_verdicts().unwrap_or_default() {
                    if store.get_step(&v.step_id).is_err() {
                        orphan_verdicts += 1;
                    }
                }
                if orphan_steps + orphan_verdicts > 0 {
                    out.push(Check::fail(
                        format!(
                            "project {name}: {orphan_steps} orphan step(s), {orphan_verdicts} orphan verdict(s)"
                        ),
                        "restore from a backup; the event log is the source of truth",
                    ));
                } else {
                    out.push(Check::ok(format!(
                        "project {name}: no orphan steps or verdicts"
                    )));
                }
                // Holds, with reasons.
                let holds = store.list_holds().unwrap_or_default();
                if holds.is_empty() {
                    out.push(Check::ok(format!("project {name}: no holds")));
                } else {
                    for h in &holds {
                        out.push(Check::warn(
                            format!("project {name}: hold on {} since {}", h.target, h.since),
                            format!("reason: {} -- release it in the UI when done", h.reason),
                        ));
                    }
                }
                // Pending approvals: over the configured limit, or pending past
                // approval_reminder_hours (measured on the step's last activity).
                let pending = store.list_pending_approvals(name).unwrap_or_default();
                if i64::try_from(pending.len()).unwrap_or(i64::MAX)
                    > cfg.limits.max_pending_approvals
                {
                    out.push(Check::warn(
                        format!(
                            "project {name}: {} pending approvals over the limit {}",
                            pending.len(),
                            cfg.limits.max_pending_approvals
                        ),
                        "decide them in the needs-you list",
                    ));
                }
                let reminder_secs = cfg.approval_reminder_hours * 3600;
                let old = pending
                    .iter()
                    .filter(|a| {
                        store
                            .get_step(&a.step_id)
                            .ok()
                            .and_then(|s| s.last_activity_at)
                            .is_some_and(|t| {
                                let e = parse_epoch(&t);
                                e > 0 && e + reminder_secs < now
                            })
                    })
                    .count();
                if old > 0 {
                    out.push(Check::warn(
                        format!(
                            "project {name}: {old} approval(s) pending over {}h",
                            cfg.approval_reminder_hours
                        ),
                        "decide them in the needs-you list",
                    ));
                } else {
                    out.push(Check::ok(format!(
                        "project {name}: no long-pending approvals"
                    )));
                }
            }
            Err(_) if !secret.exists() && matches!(db.try_exists(), Ok(false)) => {
                out.push(Check::warn(
                    format!("project {name}: daemon has never been started"),
                    "run hboard up",
                ));
            }
            Err(e) => out.push(Check::fail(
                format!("project {name}: db opens"),
                format!("{e}; check db_path in daemon.yaml"),
            )),
        }
        // Git: repo_path is a repository and the trunk branch exists.
        let repo = PathBuf::from(&p.repo_path);
        let git_ok = std::process::Command::new("git")
            .args(["-C", repo.to_str().unwrap_or("."), "rev-parse", "--git-dir"])
            .output()
            .is_ok_and(|o| o.status.success());
        if git_ok {
            out.push(Check::ok(format!(
                "project {name}: repo_path is a git repository"
            )));
            let trunk_ok = std::process::Command::new("git")
                .args([
                    "-C",
                    repo.to_str().unwrap_or("."),
                    "show-ref",
                    "--verify",
                    &format!("refs/heads/{}", p.trunk),
                ])
                .output()
                .is_ok_and(|o| o.status.success());
            if trunk_ok {
                out.push(Check::ok(format!(
                    "project {name}: trunk branch '{}' exists",
                    p.trunk
                )));
            } else {
                out.push(Check::warn(
                    format!("project {name}: trunk branch '{}' missing", p.trunk),
                    format!(
                        "git branch {} <trunk-base> or fix trunk in daemon.yaml",
                        p.trunk
                    ),
                ));
            }
        } else {
            out.push(Check::warn(
                format!(
                    "project {name}: repo_path {} is not a git repository",
                    repo.display()
                ),
                "git init / clone the project repo, or fix repo_path in daemon.yaml",
            ));
        }
        harness_file_checks(name, &hb, cfg.roles_library.as_deref(), &mut out);
    }
    check_identity_memberships(&projects, &mut out);
    out
}

fn harness_file_checks(name: &str, hb: &Path, library: Option<&Path>, out: &mut Vec<Check>) {
    let Ok(board) = BoardConfig::load_with_library(hb, library) else {
        return;
    };
    let harness_dir = hb.join("harness");
    let mut codex_hooks_checked = false;
    for (role_name, role) in &board.roles.roles {
        let settings = harness_dir.join(format!("{role_name}.settings.json"));
        let claude_hooks = crate::grants::has_loop_hooks(&settings, false);
        if settings.is_file() {
            let projects = claude_config_projects(&harness_dir.join(".mcp.json"));
            let (_, expected) = crate::grants::claude_project_files(role, &projects);
            // WO-32: enroll merges its hooks into this file. Compare with the
            // same merge only when the file has them, so a pre-hook enroll
            // still compares without hooks and any hook change still differs.
            let expected = if claude_hooks {
                crate::grants::with_loop_hooks(expected, false)
            } else {
                Ok(expected)
            }
            .and_then(|value| serde_json::to_string_pretty(&value).map_err(|e| e.to_string()));
            match expected {
                Ok(expected) => compare_harness(out, name, &settings, &expected),
                Err(err) => out.push(Check::fail(
                    format!("project {name}: harness {}", settings.display()),
                    err,
                )),
            }
        }
        let toml_path = harness_dir.join(format!("{role_name}.toml"));
        let codex_hooks = crate::grants::codex_profile_path(role_name).with_file_name("hooks.json");
        let codex_has_hooks =
            toml_path.is_file() && crate::grants::has_loop_hooks(&codex_hooks, true);
        if claude_hooks || codex_has_hooks {
            out.push(hook_path_check(name, role_name));
        }
        if codex_has_hooks && !codex_hooks_checked {
            codex_hooks_checked = true;
            out.push(codex_hooks_check(name, &codex_hooks));
        }
        if toml_path.is_file() {
            let (projects, domains) = codex_config_binding(&toml_path);
            let expected =
                crate::grants::codex_project_config(role, role_name, &projects, domains.as_deref());
            compare_harness(out, name, &toml_path, &expected);
        }
    }
}

/// WO-32: the Codex `hooks.json` is shared with the user's own hooks, so it is
/// compared as JSON with the enroll merge applied to itself. The merge drops
/// every form of the enrolled commands and appends one of each, so a wrong,
/// duplicated, or misplaced enrolled hook changes the value. Matcher groups
/// are compared in any order, since the user may add hooks after enroll.
fn codex_hooks_check(project: &str, path: &Path) -> Check {
    fn unordered(mut hooks: Value) -> Value {
        if let Some(events) = hooks.get_mut("hooks").and_then(Value::as_object_mut) {
            for groups in events.values_mut().filter_map(Value::as_array_mut) {
                groups.sort_by_cached_key(Value::to_string);
            }
        }
        hooks
    }
    let subject = format!("project {project}: harness {}", path.display());
    let actual = std::fs::read_to_string(path)
        .map_err(|err| err.to_string())
        .and_then(|text| serde_json::from_str::<Value>(&text).map_err(|err| err.to_string()));
    match actual.and_then(|actual| {
        crate::grants::with_loop_hooks(actual.clone(), true)
            .map(|merged| unordered(actual) == unordered(merged))
    }) {
        Ok(true) => Check::ok(format!("{subject} matches the hooks hboard enroll writes")),
        Ok(false) => Check::warn(
            format!("{subject} does not match the hooks hboard enroll writes"),
            "remove the hboard hook handlers from the file and re-run hboard enroll",
        ),
        Err(err) => Check::warn(format!("{subject} unreadable"), err),
    }
}

/// WO-31: the enrolled hooks run `hboard` from the harness PATH (DN-98).
/// Warn when the PATH the doctor sees has no executable `hboard`, or when
/// the first one is not the running binary. Reads only; writes nothing.
fn hook_path_check(project: &str, role: &str) -> Check {
    use std::os::unix::fs::PermissionsExt as _;

    let subject = format!("project {project}: role {role} hook PATH");
    let running = std::env::current_exe().and_then(std::fs::canonicalize);
    let found = std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join("hboard"))
            .find(|candidate| {
                candidate
                    .metadata()
                    .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            })
    });
    let problem = match (&running, &found) {
        (Ok(exe), Some(found)) if std::fs::canonicalize(found).is_ok_and(|path| path == *exe) => {
            return Check::ok(format!("{subject} resolves to the running hboard"));
        }
        (_, None) => "does not find hboard".to_string(),
        (_, Some(found)) => format!("finds a different hboard at {}", found.display()),
    };
    // fish and POSIX sh both read a single-quoted string literally, except
    // that fish also escapes backslash and quote inside it. Without a running
    // path, fall back to the N7 install directory, left to the shell to expand.
    let (fish, bash) = if let Some(dir) = running.as_deref().ok().and_then(Path::parent) {
        let dir = dir.display().to_string();
        (
            format!("'{}'", dir.replace('\\', "\\\\").replace('\'', "\\'")),
            format!("'{}'", dir.replace('\'', "'\\''")),
        )
    } else {
        let home = r#""$HOME/.local/bin""#.to_string();
        (home.clone(), home)
    };
    Check::warn(
        format!("{subject} {problem}"),
        format!(
            "put the running hboard first on the harness PATH (fish: fish_add_path --move -- {fish}; bash: export PATH={bash}:\"$PATH\")"
        ),
    )
}

fn claude_config_projects(path: &Path) -> Vec<String> {
    let Some(config) = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return Vec::new();
    };
    let Some(servers) = config.get("mcpServers").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut projects: Vec<_> = servers
        .values()
        .filter_map(|server| server.get("env")?.get("HBOARD_PROJECT")?.as_str())
        .map(ToOwned::to_owned)
        .collect();
    projects.sort();
    projects
}

fn codex_config_binding(path: &Path) -> (Vec<String>, Option<String>) {
    let Ok(config) = std::fs::read_to_string(path) else {
        return (Vec::new(), None);
    };
    // Read the optional project and domain bindings. The full comparison
    // still detects any other change to the profile.
    let mut projects = Vec::new();
    let mut domains = None;
    for line in config.lines() {
        let Some(binding) = line
            .strip_prefix("env = { ")
            .and_then(|line| line.strip_suffix(" }"))
        else {
            continue;
        };
        let (project, scope) = if let Some(scope) = binding.strip_prefix("HBOARD_DOMAINS = ") {
            (None, Some(scope))
        } else if let Some(project) = binding.strip_prefix("HBOARD_PROJECT = ") {
            match project.rsplit_once(", HBOARD_DOMAINS = ") {
                Some((project, scope)) => (Some(project), Some(scope)),
                None => (Some(project), None),
            }
        } else {
            continue;
        };
        if let Some(project) = project.and_then(|value| serde_json::from_str(value).ok()) {
            projects.push(project);
        }
        if let Some(scope) = scope {
            domains = serde_json::from_str(scope).ok();
        }
    }
    projects.sort();
    (projects, domains)
}

fn compare_harness(out: &mut Vec<Check>, name: &str, path: &Path, expected: &str) {
    match std::fs::read_to_string(path) {
        Ok(actual) if actual.trim() == expected.trim() => {
            out.push(Check::ok(format!(
                "project {name}: harness {} matches roles.yaml",
                path.display()
            )));
        }
        Ok(_) => out.push(Check::warn(
            format!(
                "project {name}: harness {} does not match roles.yaml",
                path.display()
            ),
            "remove the file and re-run hboard enroll",
        )),
        Err(err) => out.push(Check::warn(
            format!("project {name}: harness {} unreadable", path.display()),
            err.to_string(),
        )),
    }
}

/// Live checks against a daemon that answered `/v1/status` with our secret.
#[must_use]
pub fn live_daemon_checks(
    status: &Value,
    configured_listen: &str,
    public_url: Option<&str>,
) -> Vec<Check> {
    let mut out = Vec::new();
    let version = status
        .get("version")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let commit = status
        .get("commit")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    if crate::first_run::daemon_is_stale(version, commit) {
        out.push(Check::warn(
            crate::first_run::stale_line(version, commit),
            "hboard restart",
        ));
    }
    if let Some(bound) = status.get("listen").and_then(|value| value.as_str()) {
        for warning in crate::first_run::bind_warnings(public_url, configured_listen, bound) {
            out.push(Check::warn(
                warning,
                "edit ~/.hboard/daemon.yaml, then run hboard restart",
            ));
        }
    }
    out
}

fn check_identity_memberships(
    projects: &[hboard_core::config::daemon::ProjectConfig],
    out: &mut Vec<Check>,
) {
    use std::collections::{BTreeMap, BTreeSet};

    let mut agents = BTreeMap::<String, BTreeMap<String, hboard_core::store::Agent>>::new();
    let mut unavailable = BTreeSet::new();
    for p in projects {
        if !Path::new(&p.db_path).is_file() {
            continue;
        }
        let result = hboard_sqlite::inspect_identity_agents(Path::new(&p.db_path));
        match result {
            Ok(rows) => {
                for agent in rows {
                    agents
                        .entry(agent.token_hash.clone())
                        .or_default()
                        .insert(p.name.clone(), agent);
                }
            }
            Err(_) => {
                unavailable.insert(p.name.as_str());
            }
        }
    }
    for rows in agents.values() {
        let mut missing = BTreeSet::new();
        for agent in rows.values() {
            if let Some(expected) = &agent.memberships {
                for (project, role) in expected {
                    if rows.get(project).is_none_or(|row| {
                        row.role != *role
                            || row.project != *project
                            || row.memberships.as_ref() != Some(expected)
                    }) {
                        missing.insert(project.as_str());
                    }
                }
            }
        }
        if let Some(agent) = rows.values().next() {
            for project in missing {
                let reason = if unavailable.contains(project) {
                    "project database unreadable"
                } else {
                    "matching active membership missing"
                };
                out.push(Check::warn(
                    format!(
                        "incomplete identity '{}': project '{project}'",
                        agent.machine
                    ),
                    reason,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_bytes_include_the_wal_and_uptime_is_not_repeated() {
        let dir = std::env::temp_dir().join(format!("hboard-bytes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("board.db");
        std::fs::write(&db, [1, 2, 3, 4]).unwrap();
        std::fs::write(dir.join("board.db-wal"), [9, 9]).unwrap();
        assert_eq!(database_bytes(&db), 6);
        assert_eq!(uptime_phrase(1), "1s");
        assert_eq!(uptime_phrase(61), "1m1s");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parse_epoch_known_values() {
        assert_eq!(parse_epoch("1970-01-01T00:00:00Z"), 0);
        assert_eq!(parse_epoch("2026-11-30T00:00:00Z"), 1_795_996_800);
        assert_eq!(parse_epoch("garbage"), 0);
        assert_eq!(parse_epoch("2026-13-01T00:00:00Z"), 0);
        // round trip through format_epoch
        assert_eq!(parse_epoch(&format_epoch(1_700_000_000)), 1_700_000_000);
    }

    #[test]
    fn exit_code_rules() {
        assert_eq!(exit_code(&[Check::ok("a")]), 0);
        assert_eq!(exit_code(&[Check::ok("a"), Check::warn("b", "fix")]), 1);
        assert_eq!(
            exit_code(&[Check::warn("b", "fix"), Check::fail("c", "fix")]),
            2
        );
    }
}
