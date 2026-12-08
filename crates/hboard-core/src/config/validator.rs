//! Validator for .hboard/ configuration. Lists every problem with file and line.

use super::workflows::{BoardConfig, FlowEntry};
use crate::engine::guards;
use std::path::Path;

/// A validation problem.
#[derive(Debug, Clone)]
pub struct Problem {
    /// Path of the file the problem was found in.
    pub file: String,
    /// 1-based line in that file, or 0 when the problem is the whole file.
    pub line: usize,
    /// Catalogue code plus the human text (`E-CFG-NNN: ...`).
    pub message: String,
}

/// Run the validator over a .hboard/ directory.
///
/// # Errors
///
/// Returns the error from [`BoardConfig::load`] when a file cannot be read
/// or its YAML does not match the expected type.
pub fn validate_dir(hboard_dir: &Path) -> Result<Vec<Problem>, String> {
    let cfg = BoardConfig::load(hboard_dir)?;
    Ok(validate(&cfg))
}

/// Validate a loaded config.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one pass over the board config; splitting it splits the error catalogue"
)]
pub fn validate(cfg: &BoardConfig) -> Vec<Problem> {
    let mut problems = vec![];
    let role_names: Vec<&str> = cfg
        .roles
        .roles
        .keys()
        .map(std::string::String::as_str)
        .collect();
    let wf_names: Vec<&str> = cfg.workflows.iter().map(|w| w.name.as_str()).collect();

    // An empty roles file hides unknown-role errors once any workflow exists.
    // A project with no workflows and no roles is the minimal board.
    if cfg.roles.roles.is_empty() && !cfg.workflows.is_empty() {
        problems.push(Problem {
            file: "roles.yaml".into(),
            line: 1,
            message: "E-CFG-010: no roles defined -> run hboard domain add".into(),
        });
    }

    let workflow_file = |index: usize, name: &str| {
        cfg.workflow_files.get(index).map_or_else(
            || format!("workflows/{name}.yaml"),
            |path| path.display().to_string(),
        )
    };
    // Two workflows with the same name.
    let mut seen = std::collections::HashSet::new();
    for (index, w) in cfg.workflows.iter().enumerate() {
        if !seen.insert(&w.name) {
            problems.push(Problem {
                file: workflow_file(index, &w.name),
                line: 1,
                message: format!("E-CFG-011: duplicate workflow name '{}'", w.name),
            });
        }
    }

    for (index, wf) in cfg.workflows.iter().enumerate() {
        let file = workflow_file(index, &wf.name);
        let start = problems.len();
        // Trigger: created, or schedule: <cron> the in-tree parser accepts.
        if wf.trigger != "created" {
            match wf.trigger.strip_prefix("schedule: ") {
                Some(expr) => {
                    if crate::engine::machine::cron_next(expr, 0).is_none() {
                        problems.push(Problem {
                            file: file.clone(),
                            line: 3,
                            message: format!("E-CFG-013: trigger '{}' is not 'created' and its cron expression is invalid",
                                wf.trigger
                            ),
                        });
                    }
                }
                None => problems.push(Problem {
                    file: file.clone(),
                    line: 3,
                    message: format!(
                        "E-CFG-012: trigger '{}' must be 'created' or 'schedule: <cron>'",
                        wf.trigger
                    ),
                }),
            }
        }
        // Flow must not be empty and must end.
        if wf.flow.is_empty() {
            problems.push(Problem {
                file,
                line: 1,
                message: format!("E-CFG-014: workflow {:?}: flow is empty", wf.name),
            });
            continue;
        }
        let mut has_terminal = false;
        let mut seen_entries: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (i, entry) in wf.flow.iter().enumerate() {
            let line = i + 2;
            // B2: duplicate step names inside one flow are an error. Gates may
            // legitimately repeat (e.g. human.approve at several points), so
            // only Step entries take part in the duplicate check.
            if let FlowEntry::Step(s) = entry {
                if !seen_entries.insert(s.step.clone()) {
                    problems.push(Problem {
                        file: file.clone(),
                        line,
                        message: format!("E-CFG-015: duplicate step name '{}' in flow", s.step),
                    });
                }
            }
            match entry {
                FlowEntry::Step(s) => {
                    // Step role must exist.
                    let role = s.step.split('.').next().unwrap_or("");
                    if !role_names.contains(&role) {
                        problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: format!("E-CFG-016: step references unknown role '{role}'"),
                        });
                    }
                    // max_loops is at least 1.
                    if s.max_loops < 1 {
                        problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: format!(
                                "E-CFG-017: max_loops must be at least 1, got {}",
                                s.max_loops
                            ),
                        });
                    }
                    // on_exhausted is human or fail.
                    if let Some(oe) = &s.on_exhausted {
                        if oe != "human" && oe != "fail" {
                            problems.push(Problem {
                                file: file.clone(),
                                line,
                                message: format!(
                                    "E-CFG-018: on_exhausted must be 'human' or 'fail', got '{oe}'"
                                ),
                            });
                        }
                    }
                    // Guards must be known.
                    for g in &s.requires {
                        if !guards::is_known(g) {
                            problems.push(Problem {
                                file: file.clone(),
                                line,
                                message: format!(
                                    "E-CFG-019: unknown guard '{g}' (known: {})",
                                    guards::ALL_GUARDS.join(", ")
                                ),
                            });
                        }
                    }
                    // human.approve / verifier.accept in requires need a matching
                    // earlier gate or verification stage in the same flow.
                    for g in &s.requires {
                        if g == guards::HUMAN_APPROVE
                            && !wf.flow.get(..i).is_some_and(|earlier| {
                                earlier.iter().any(|e| {
                                    matches!(e, FlowEntry::Gate(x) if x.gate == guards::HUMAN_APPROVE)
                                })
                            })
                        {
                            problems.push(Problem {
                                file: file.clone(),
                                line,
                                message: format!("E-CFG-020: requires '{g}' but no earlier human.approve gate in this flow"
                                ),
                            });
                        }
                        if g == guards::VERIFIER_ACCEPT
                            && !wf.flow.get(..i).is_some_and(|earlier| {
                                earlier.iter().enumerate().any(|(j, e)| {
                                    j > 0
                                        && matches!(
                                            (e, earlier.get(j - 1)),
                                            (
                                                FlowEntry::Step(se),
                                                Some(FlowEntry::Step(_))
                                            ) if cfg
                                                .roles
                                                .roles
                                                .get(se.step.split('.').next().unwrap_or(""))
                                                .and_then(|r| r.independent_of.as_ref())
                                                .is_some()
                                        )
                                })
                            })
                        {
                            problems.push(Problem {
                                file: file.clone(),
                                line,
                                message: format!("E-CFG-021: requires '{g}' but no verification stage precedes this entry"
                                ),
                            });
                        }
                    }
                    // on_reject target must exist as a step in the flow.
                    if let Some(t) = &s.on_reject {
                        if wf
                            .flow
                            .iter()
                            .any(|e| matches!(e, FlowEntry::Step(x) if &x.step == t))
                        {
                            // C6: on_reject names the step entry immediately before.
                            match wf.flow.get(i.wrapping_sub(1)) {
                                Some(FlowEntry::Step(prev)) if &prev.step == t => {}
                                _ => problems.push(Problem {
                                    file: file.clone(),
                                    line,
                                    message: format!("E-CFG-023: on_reject '{t}' must name the step entry immediately before this entry"
                                    ),
                                }),
                            }
                        } else {
                            problems.push(Problem {
                                file: file.clone(),
                                line,
                                message: format!(
                                    "E-CFG-022: on_reject target '{t}' is not a step in this flow"
                                ),
                            });
                        }
                        // Bounded loop: max_loops + on_exhausted required when on_reject present.
                        if s.on_exhausted.is_none() {
                            problems.push(Problem {
                                file: file.clone(),
                                line,
                                message: "E-CFG-024: on_reject without on_exhausted makes an unbounded loop"
                                    .into(),
                            });
                        }
                    }
                    // A step whose role has independent_of must follow a step entry.
                    if cfg
                        .roles
                        .roles
                        .get(role)
                        .and_then(|r| r.independent_of.as_ref())
                        .is_some()
                    {
                        match wf.flow.get(i.wrapping_sub(1)) {
                            Some(FlowEntry::Step(_)) => {}
                            _ => problems.push(Problem {
                                file: file.clone(),
                                line,
                                message: format!("E-CFG-025: step '{}' has a role with independent_of but does not follow a step entry",
                                    s.step
                                ),
                            }),
                        }
                    }
                    // N4: uses is allowed on step entries; each name must exist
                    // in resources.yaml, no duplicates.
                    if let Some(u) = &s.uses {
                        let names: Option<Vec<&str>> = u
                            .as_array()
                            .map(|a| a.iter().filter_map(|x| x.as_str()).collect());
                        match names {
                            Some(names) if !names.is_empty() => {
                                let mut seen = std::collections::HashSet::new();
                                for n in &names {
                                    if !seen.insert(*n) {
                                        problems.push(Problem {
                                            file: file.clone(),
                                            line,
                                            message: format!(
                                                "E-CFG-026: duplicate resource '{n}' in uses"
                                            ),
                                        });
                                    }
                                    if !cfg.resources.resources.contains_key(*n) {
                                        problems.push(Problem {
                                            file: file.clone(),
                                            line,
                                            message: format!(
                                                "E-CFG-026: uses names unknown resource '{n}' (not in resources.yaml)"
                                            ),
                                        });
                                    }
                                }
                            }
                            _ => problems.push(Problem {
                                file: file.clone(),
                                line,
                                message:
                                    "E-CFG-026: 'uses' must be a non-empty list of resource names"
                                        .into(),
                            }),
                        }
                    }
                }
                FlowEntry::Gate(g) => {
                    if g.uses.is_some() {
                        problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: "E-CFG-026: 'uses' is only allowed on step entries, not gate"
                                .into(),
                        });
                    }
                    if g.gate != "human.approve" {
                        problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: format!("E-CFG-027: unknown gate '{}'", g.gate),
                        });
                    }
                    if let Some(then) = &g.then {
                        if then.status.is_empty() {
                            problems.push(Problem {
                                file: file.clone(),
                                line,
                                message: "E-CFG-028: gate then.status must not be empty".into(),
                            });
                        }
                    }
                    has_terminal = true;
                }
                FlowEntry::File(f) => {
                    if f.file.uses.is_some() {
                        problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: "E-CFG-026: 'uses' is only allowed on step entries, not file"
                                .into(),
                        });
                    }
                    // A file entry follows a step entry.
                    match wf.flow.get(i.wrapping_sub(1)) {
                        Some(FlowEntry::Step(_)) => {}
                        _ => problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: "E-CFG-029: a file entry must follow a step entry".into(),
                        }),
                    }
                    // Its into names an existing workflow whose applies_to equals
                    // the entry's kind, and that workflow belongs to a team.
                    match cfg.workflows.iter().find(|w| w.name == f.file.into) {
                        Some(target) => {
                            if !crate::engine::pm::kind_covered(&target.applies_to, &f.file.kind) {
                                problems.push(Problem {
                                    file: file.clone(),
                                    line,
                                    message: format!("E-CFG-030: file into workflow '{}' applies to '{}', not '{}'",
                                        target.name, target.applies_to, f.file.kind
                                    ),
                                });
                            }
                            if !cfg
                                .teams
                                .teams
                                .values()
                                .any(|t| t.workflows.contains(&target.name))
                            {
                                problems.push(Problem {
                                    file: file.clone(),
                                    line,
                                    message: format!("E-CFG-031: file into workflow '{}' belongs to no team in teams.yaml",
                                        target.name
                                    ),
                                });
                            }
                        }
                        None => problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: format!(
                                "E-CFG-032: file into unknown workflow '{}'",
                                f.file.into
                            ),
                        }),
                    }
                }
                FlowEntry::Land(l) => {
                    if !role_names.contains(&l.land.by.as_str()) {
                        problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: format!("E-CFG-033: land by unknown role '{}'", l.land.by),
                        });
                    }
                    if l.land.uses.is_some() {
                        problems.push(Problem {
                            file: file.clone(),
                            line,
                            message: "E-CFG-026: 'uses' is only allowed on step entries, not land"
                                .into(),
                        });
                    }
                }
            }
        }
        // N4: resource definitions are sane.
        for (name, r) in &cfg.resources.resources {
            if r.capacity < 1 {
                problems.push(Problem {
                    file: "resources.yaml".into(),
                    line: 0,
                    message: format!("E-CFG-039: resource '{name}' capacity must be at least 1"),
                });
            }
            if r.lease_minutes < 1 {
                problems.push(Problem {
                    file: "resources.yaml".into(),
                    line: 0,
                    message: format!(
                        "E-CFG-040: resource '{name}' lease_minutes must be at least 1"
                    ),
                });
            }
        }
        if !has_terminal
            && !wf
                .flow
                .iter()
                .any(|e| matches!(e, FlowEntry::Gate(_) | FlowEntry::Land(_)))
        {
            // A flow that ends on a step is allowed only if that step has on_exhausted; otherwise warn.
            if let Some(FlowEntry::Step(last)) = wf.flow.last() {
                if last.on_reject.is_none() {
                    problems.push(Problem {
                        file: file.clone(),
                        line: wf.flow.len() + 1,
                        message:
                            "E-CFG-034: flow does not end in a gate, land or loop-exhausted step"
                                .into(),
                    });
                }
            }
        }
        for problem in problems.iter_mut().skip(start) {
            if problem.file == file {
                use std::fmt::Write as _;
                let _ = write!(problem.message, " (workflow {:?})", wf.name);
            }
        }
    }

    // Teams reference known roles and workflows.
    for (tname, team) in &cfg.teams.teams {
        for r in &team.roles {
            if !role_names.contains(&r.as_str()) {
                problems.push(Problem {
                    file: "teams.yaml".into(),
                    line: 1,
                    message: format!("E-CFG-035: team '{tname}' references unknown role '{r}'"),
                });
            }
        }
        for w in &team.workflows {
            if !wf_names.contains(&w.as_str()) {
                problems.push(Problem {
                    file: "teams.yaml".into(),
                    line: 1,
                    message: format!("E-CFG-036: team '{tname}' references unknown workflow '{w}'"),
                });
            }
        }
    }

    // independent_of must name a role in the same team and not form a cycle.
    for (rname, role) in &cfg.roles.roles {
        if let Some(dep) = &role.independent_of {
            if !role_names.contains(&dep.as_str()) {
                problems.push(Problem {
                    file: "roles.yaml".into(),
                    line: 1,
                    message: format!(
                        "E-CFG-037: role '{rname}' independent_of unknown role '{dep}'"
                    ),
                });
            }
            if dep == rname {
                problems.push(Problem {
                    file: "roles.yaml".into(),
                    line: 1,
                    message: format!("E-CFG-038: role '{rname}' independent_of itself (cycle)"),
                });
            }
        }
    }

    problems
}

/// S4: validate daemon.yaml itself (currently: the shape of `public_url`).
/// Returns a Display-able error string with the catalogue code, or Ok.
///
/// # Errors
///
/// Returns `E-CFG-042` when `public_url` is set and is not an http or https
/// URL with a host and no path, query, or fragment.
pub fn validate_daemon(cfg: &super::daemon::DaemonConfig) -> Result<(), String> {
    if cfg.limits.max_papercuts_per_session_per_day == 0 {
        return Err("limits.max_papercuts_per_session_per_day must be a positive integer".into());
    }
    if let Some(url) = &cfg.public_url {
        let bad = |why: &str| {
            format!(
                "E-CFG-042: public_url '{url}' in daemon.yaml is invalid: {why} (want an http or https URL with a host and no path, query or fragment)"
            )
        };
        let rest = match url.split_once("://") {
            Some((scheme, rest)) if scheme == "http" || scheme == "https" => rest,
            _ => return Err(bad("missing http:// or https:// scheme")),
        };
        // No path, query or fragment is allowed — only the authority.
        if rest.contains(['/', '?', '#']) {
            return Err(bad("no path, query or fragment allowed"));
        }
        let authority = rest;
        if authority.is_empty() || authority.contains('@') {
            return Err(bad("no host"));
        }
        // host[:port], brackets allowed for IPv6
        let hostport = authority;
        let (host, port) = if let Some(r) = hostport.strip_prefix('[') {
            match r.find(']') {
                Some(i) => {
                    let h = &r[..i];
                    let p = r[i + 1..].strip_prefix(':').unwrap_or("");
                    (h, p)
                }
                None => return Err(bad("unclosed IPv6 bracket")),
            }
        } else {
            match hostport.rfind(':') {
                Some(i) => (&hostport[..i], &hostport[i + 1..]),
                None => (hostport, ""),
            }
        };
        if host.is_empty() {
            return Err(bad("empty host"));
        }
        if !port.is_empty() && port.parse::<u16>().is_err() {
            return Err(bad("port is not a number"));
        }
    }
    // S5: device_idle_days must be at least 1 (0 would expire every device
    // session on its first check).
    if cfg.device_idle_days < 1 {
        return Err(format!(
            "E-CFG-044 device_idle_days_invalid: device_idle_days is {} in daemon.yaml; want an integer >= 1 (default 90)",
            cfg.device_idle_days
        ));
    }
    Ok(())
}

type DomainProblem = (&'static str, &'static str, &'static str);

pub(super) fn validate_domains(cfg: &BoardConfig, dir: &Path) -> Result<(), String> {
    let domains = &cfg.domains;
    let file = dir.join("domains.yaml");
    let error = |domain: &str, (code, key, why): DomainProblem| {
        format!(
            "E-CFG-{code}: {}: domain {domain:?}, {key}: {why}",
            file.display()
        )
    };
    if !domains.domains.contains_key(&domains.default_domain) {
        return Err(error(
            &domains.default_domain,
            ("068", "default_domain", "must name a domain"),
        ));
    }
    for (name, domain) in &domains.domains {
        if name.is_empty()
            || name.len() > 64
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return Err(error(
                name,
                (
                    "069",
                    "domains",
                    "use lowercase ASCII letters, digits and hyphens (1–64 bytes)",
                ),
            ));
        }
        if let Some(workflow) = domain.workflows.iter().find(|reference| {
            !cfg.workflows
                .iter()
                .any(|workflow| &workflow.name == *reference)
        }) {
            return Err(format!(
                "E-CFG-070: {}: domain {name:?}, workflows: unknown workflow {workflow:?}",
                file.display()
            ));
        }
        validate_domain(domain, dir).map_err(|problem| error(name, problem))?;
    }
    Ok(())
}

fn validate_domain(domain: &super::domains::Domain, dir: &Path) -> Result<(), DomainProblem> {
    for (key, text) in [
        ("title", &domain.title),
        ("summary", &domain.summary),
        ("ready", &domain.ready),
        ("done", &domain.done),
    ] {
        if text.chars().count() > 400 || text.chars().any(char::is_control) {
            return Err(("074", key, "use plain text of at most 400 characters"));
        }
    }
    if !super::domains::DOMAIN_ICONS.contains(&domain.icon.as_str()) {
        return Err(("073", "icon", "unknown glyph"));
    }
    for (key, skill) in [
        ("skills.manager", &domain.skills.manager),
        ("skills.executor", &domain.skills.executor),
        ("skills.validator", &domain.skills.validator),
    ] {
        if skill
            .as_deref()
            .is_some_and(|skill| !valid_domain_skill(dir, skill))
        {
            return Err(("071", key, "unknown skill directory under skills/"));
        }
    }
    if let Some(grants) = &domain.grants {
        validate_domain_grants(grants)?;
    }
    if domain
        .credentials
        .iter()
        .any(|entry| !credential_name(entry))
    {
        return Err((
            "075",
            "credentials",
            "use credential names of at most 64 ASCII characters",
        ));
    }
    Ok(())
}

fn valid_domain_skill(dir: &Path, skill: &str) -> bool {
    let path = Path::new(skill);
    if path.as_os_str().is_empty()
        || !path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        return false;
    }
    let root = dir.join("skills");
    dir.canonicalize()
        .ok()
        .zip(root.canonicalize().ok())
        .zip(root.join(path).canonicalize().ok())
        .is_some_and(|((dir, root), path)| {
            root.starts_with(dir) && path.starts_with(root) && path.is_dir()
        })
}

fn credential_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    if name.len() > 64
        || !bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        || !bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    let key_prefixes = [
        "akia",
        "asia",
        "aiza",
        "xox",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "sk_",
    ];
    !(name.len() >= 16 && key_prefixes.iter().any(|prefix| lower.starts_with(prefix))
        || name.len() >= 24 && name.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn validate_domain_grants(grants: &super::domains::DomainGrants) -> Result<(), DomainProblem> {
    const TOOLS: &[&str] = &[
        "read",
        "write",
        "shell",
        "test",
        "spec",
        "coordinate",
        "land",
    ];
    if grants
        .tools
        .iter()
        .any(|tool| !TOOLS.contains(&tool.as_str()))
    {
        return Err(("072", "grants.tools", "unknown role tool"));
    }
    for (key, kinds) in [
        ("grants.reads", &grants.reads),
        ("grants.writes", &grants.writes),
    ] {
        if kinds.iter().any(|kind| !known_domain_kind(kind)) {
            return Err(("072", key, "unknown record kind"));
        }
    }
    Ok(())
}

fn known_domain_kind(kind: &str) -> bool {
    matches!(
        kind,
        "task" | "spec_row" | "roadmap_phase" | "learning" | "papercut"
    ) || crate::engine::pm::NEW_KINDS.contains(&kind)
        || crate::product::is_product_kind(kind)
}
