//! `enroll`, `launch`, `restart` and `stop`. Printing stays on stdout helpers
//! in `main`. The token is shown once and is never placed in argv.

use hboard::JsonField;
use hboard_core::config::workflows::Role;
use std::path::{Path, PathBuf};

/// Arguments of `hboard enroll`.
pub(crate) struct EnrollArgs {
    pub role: Option<String>,
    pub all: bool,
    pub machine: String,
    pub project: Vec<String>,
    pub domain: Vec<String>,
    pub harness: String,
    pub dir: Option<String>,
    pub rotate: bool,
    pub env_file: Option<String>,
    pub json: bool,
    pub shell: Option<String>,
}

struct OneEnroll {
    role: String,
    token: String,
    project: String,
    written: Vec<String>,
    kept: Vec<String>,
}

enum Step {
    Ready(OneEnroll),
    Stop(i32),
}

struct EnrollCtx<'a> {
    client: &'a reqwest::Client,
    url: &'a str,
    cookie: &'a str,
    machine: &'a str,
    projects: &'a [String],
    domains: Option<&'a [String]>,
    shim_domains: Option<&'a str>,
    harness: &'a str,
    dir: &'a str,
    rotate: bool,
    shell: hboard::first_run::Shell,
}

/// One command: token, harness files, grants file, and the caller's shell.
///
/// # Errors
///
/// Returns an error when config cannot be read or a file cannot be written.
fn project_has_no_roles() -> Result<bool, Box<dyn std::error::Error>> {
    let daemon = hboard::up::home_dir().join(".hboard/daemon.yaml");
    let library = hboard_core::config::daemon::DaemonConfig::load(&daemon)
        .ok()
        .and_then(|cfg| cfg.roles_library);
    let board = hboard_core::config::workflows::BoardConfig::load_with_library(
        &super::hboard_dir(),
        library.as_deref(),
    )?;
    if board.roles.roles.is_empty() {
        eprintln!("roles.yaml defines no roles; run hboard domain add");
        return Ok(true);
    }
    Ok(false)
}

pub(crate) async fn cmd_enroll(a: EnrollArgs) -> Result<i32, Box<dyn std::error::Error>> {
    if a.all && a.role.is_some() {
        eprintln!("pass a role or --all, not both");
        return Ok(2);
    }
    if !a.all && a.role.is_none() {
        eprintln!("pass a role, or --all with --machine and --harness");
        return Ok(2);
    }
    if a.all && a.harness == "none" {
        eprintln!("--all needs --harness claude-code or codex");
        return Ok(2);
    }
    if a.all && a.env_file.is_some() {
        eprintln!(
            "--env-file applies to one role; omit it with --all (each role is written under ~/.hboard/env/)"
        );
        return Ok(2);
    }
    if !matches!(a.harness.as_str(), "none" | "claude-code" | "codex") {
        return Err(format!("unsupported harness '{}'", a.harness).into());
    }
    if a.project.len() > 1 && a.rotate {
        eprintln!("multi-project identities use hboard token revoke --name before re-enrollment");
        return Ok(2);
    }
    validate_projects(&a)?;
    if a.project.len() > 1 && a.machine.trim().is_empty() {
        return Err("--machine must be nonempty".into());
    }
    let shell = match hboard::first_run::detect_shell(a.shell.as_deref()) {
        Ok(shell) => shell,
        Err(err) => {
            eprintln!("hboard: {err}");
            return Ok(2);
        }
    };
    if project_has_no_roles()? {
        return Ok(2);
    }
    let url = hboard::up::resolve_url(None)?;
    if !hboard::up::url_answers(&url) {
        super::exit_no_daemon(&url);
    }
    let daemon = hboard::up::home_dir().join(".hboard/daemon.yaml");
    let library = hboard_core::config::daemon::DaemonConfig::load(&daemon)
        .ok()
        .and_then(|cfg| cfg.roles_library);
    let board = hboard_core::config::workflows::BoardConfig::load_with_library(
        &super::hboard_dir(),
        library.as_deref(),
    )?;
    let mut names: Vec<String> = if a.all {
        board.roles.roles.keys().cloned().collect()
    } else {
        vec![a.role.clone().unwrap_or_default()]
    };
    names.sort();
    let roles_path = hboard::first_run::absolute_config_file(&super::hboard_dir(), "roles.yaml");
    for name in &names {
        if name != "runner" && !board.roles.roles.contains_key(name) {
            return Err(format!("unknown role '{name}' in {}", roles_path.display()).into());
        }
    }
    let secret = super::read_ui_secret()?;
    let client = reqwest::Client::new();
    let cookie = format!("hboard_ui={secret}");
    let dir = a.dir.clone().unwrap_or_else(|| "./.hboard/harness".into());
    let normalized = hboard::tokens::domain_names(&a.domain);
    let joined = (normalized.len() > 1).then(|| normalized.join(","));
    let ctx = EnrollCtx {
        client: &client,
        url: &url,
        cookie: &cookie,
        machine: &a.machine,
        projects: &a.project,
        domains: (!a.domain.is_empty()).then_some(&a.domain),
        shim_domains: joined.as_deref(),
        harness: &a.harness,
        dir: &dir,
        rotate: a.rotate,
        shell,
    };
    let mut done = Vec::new();
    for name in &names {
        let role = (name != "runner")
            .then(|| board.roles.roles.get(name))
            .flatten();
        match enroll_one(&ctx, name, role).await? {
            Step::Stop(code) => return Ok(code),
            Step::Ready(one) => {
                finish_enrollment(&a, &ctx, &one)?;
                done.push(one);
            }
        }
    }
    if a.json {
        print_enroll_json(&a, &url, &done);
    }
    if a.harness == "codex" {
        eprintln!("Review and trust the HBoard hooks in Codex with /hooks.");
    }
    Ok(0)
}

fn validate_projects(a: &EnrollArgs) -> Result<(), Box<dyn std::error::Error>> {
    let projects = &a.project;
    if a.role.as_deref() == Some("runner") && (a.harness != "none" || projects.len() > 1) {
        return Err("runner enrollment takes one project and no harness".into());
    }
    if projects.len() < 2 {
        return Ok(());
    }
    let mut unique = std::collections::BTreeSet::new();
    for project in projects {
        if project.is_empty()
            || project.trim() != project
            || !project.bytes().all(|byte| (b' '..=b'~').contains(&byte))
            || project.contains("${")
            || project.contains('\'')
        {
            return Err(
                format!("invalid project name for harness configuration: {project:?}").into(),
            );
        }
        if !unique.insert(project) {
            return Err(format!("duplicate project '{project}'").into());
        }
    }
    Ok(())
}

async fn enroll_one(
    ctx: &EnrollCtx<'_>,
    role_name: &str,
    role: Option<&Role>,
) -> Result<Step, Box<dyn std::error::Error>> {
    let files = role
        .map(|role| {
            hboard::grants::HarnessFiles::prepare(
                role_name,
                role,
                ctx.harness,
                Path::new(ctx.dir),
                ctx.projects,
                ctx.shim_domains,
            )
        })
        .transpose()?;
    let multi = ctx.projects.len() > 1;
    let body = if multi {
        let memberships: hboard::tokens::Memberships = ctx
            .projects
            .iter()
            .map(|project| (project.clone(), role_name.to_string()))
            .collect();
        serde_json::json!({"machine": format!("{role_name}/{}", ctx.machine), "memberships": memberships, "domains": ctx.domains})
    } else {
        serde_json::json!({"role": role_name, "machine": ctx.machine, "project": ctx.projects.first(), "domains": ctx.domains})
    };
    let resp =
        match super::owner_post(ctx.client, ctx.url, ctx.cookie, "/v1/owner/tokens", &body).await {
            Ok(resp) => resp,
            Err(err) => super::exit_no_daemon_err(ctx.url, &err),
        };
    let status = resp.status();
    let value: serde_json::Value = resp.json().await?;
    let (token, project) = if status == 200 && value.json_field("ok").as_bool() == Some(true) {
        let (token, project) = token_of(&value)?;
        (
            token,
            ctx.projects
                .first()
                .filter(|_| multi)
                .cloned()
                .unwrap_or(project),
        )
    } else if status == 409 && ctx.rotate {
        let resp = match super::owner_post(
            ctx.client,
            ctx.url,
            ctx.cookie,
            "/v1/owner/tokens/rotate",
            &body,
        )
        .await
        {
            Ok(resp) => resp,
            Err(err) => super::exit_no_daemon_err(ctx.url, &err),
        };
        let value: serde_json::Value = resp.json().await?;
        if value.json_field("ok").as_bool() == Some(true) {
            token_of(&value)?
        } else {
            print_api_error(&value);
            return Ok(Step::Stop(1));
        }
    } else if status == 409 {
        let next = if multi {
            "revoke the named identity before re-enrollment"
        } else {
            "pass --rotate to replace it"
        };
        eprintln!(
            "exists: a token already exists for {role_name}/{}; {next}",
            ctx.machine
        );
        return Ok(Step::Stop(4));
    } else {
        print_api_error(&value);
        return Ok(Step::Stop(1));
    };
    let (written, kept) = if let Some(files) = files {
        let placed = files.write()?;
        (placed.written, placed.kept)
    } else {
        (Vec::new(), Vec::new())
    };
    let one = OneEnroll {
        role: role_name.to_string(),
        token,
        project,
        written,
        kept,
    };
    let pairs = env_pairs(ctx, &one);
    let block = hboard::first_run::env_assignments(&pairs)?;
    hboard::first_run::write_private_file(
        &hboard::first_run::launch_env_path(role_name),
        block.as_bytes(),
    )?;
    Ok(Step::Ready(one))
}

fn token_of(value: &serde_json::Value) -> Result<(String, String), Box<dyn std::error::Error>> {
    let token = value
        .json_field("result")
        .json_field("token")
        .as_str()
        .unwrap_or("")
        .to_string();
    let project = value
        .json_field("result")
        .json_field("project")
        .as_str()
        .unwrap_or("")
        .to_string();
    if token.is_empty() {
        return Err("daemon answer without a token".into());
    }
    Ok((token, project))
}

fn print_api_error(value: &serde_json::Value) {
    let err = value.json_field("error");
    eprintln!(
        "{}: {} Next: {}",
        err.json_field("code").as_str().unwrap_or("error"),
        err.json_field("rule").as_str().unwrap_or(""),
        err.json_field("next").as_str().unwrap_or("")
    );
}

fn finish_enrollment(
    args: &EnrollArgs,
    ctx: &EnrollCtx<'_>,
    one: &OneEnroll,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(path) = &args.env_file {
        let block = hboard::first_run::env_assignments(&env_pairs(ctx, one))?;
        hboard::first_run::write_secret_file(Path::new(path), block.as_bytes())?;
    }
    if !args.json {
        emit_human(ctx, one, args.env_file.as_deref())?;
    }
    Ok(())
}

fn emit_human(
    ctx: &EnrollCtx<'_>,
    one: &OneEnroll,
    env_file: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let multi = ctx.projects.len() > 1;
    let path = env_file.map_or_else(
        || hboard::first_run::launch_env_path(&one.role),
        PathBuf::from,
    );
    if env_file.is_some() {
        super::stdout_println(format_args!("env file: {}", path.display()));
    }
    super::stdout_println(format_args!(
        "enrolled {}/{} in project {}",
        one.role,
        ctx.machine,
        if multi {
            ctx.projects.join(", ")
        } else {
            one.project.clone()
        }
    ));
    for path in &one.written {
        super::stdout_println(format_args!("wrote {path}"));
    }
    for path in &one.kept {
        super::stdout_println(format_args!("kept {path}"));
    }
    let load = hboard::first_run::env_load_line(ctx.shell, &path);
    super::stdout_println(format_args!("{load}"));
    if let Some(line) = launch_line(ctx.harness, &one.role, ctx.dir)? {
        super::stdout_println(format_args!("{line}"));
    }
    Ok(())
}

fn env_pairs<'a>(ctx: &'a EnrollCtx<'_>, one: &'a OneEnroll) -> Vec<(&'a str, &'a str)> {
    let mut pairs = vec![
        ("HBOARD_TOKEN", one.token.as_str()),
        ("HBOARD_URL", ctx.url),
        ("HBOARD_PROJECT", one.project.as_str()),
    ];
    if ctx.harness != "none" {
        pairs.push(("HBOARD_HARNESS", ctx.harness));
    }
    if ctx.projects.len() > 1 && ctx.harness == "claude-code" {
        pairs.push(("HBOARD_MULTI_PROJECT", "1"));
    }
    pairs
}

fn launch_line(
    harness: &str,
    role: &str,
    dir: &str,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    match harness {
        "none" => Ok(None),
        "claude-code" => {
            let settings = Path::new(dir).join(format!("{role}.settings.json"));
            if !settings.exists() {
                return Err(format!("hboard: {} was not written", settings.display()).into());
            }
            let argv = claude_launch_argv(role, &settings, true)?;
            Ok(Some(format!("{} -- go", hboard::grants::shell_join(&argv))))
        }
        "codex" => {
            let profile = hboard::grants::codex_profile_path(role);
            if !profile.exists() {
                return Err(format!("hboard: {} was not written", profile.display()).into());
            }
            let argv = hboard::grants::launch_argv(harness, role, "")
                .map_err(|err| -> Box<dyn std::error::Error> { err.into() })?;
            Ok(Some(format!("{} go", hboard::grants::shell_join(&argv))))
        }
        other => Err(format!("unsupported harness '{other}'").into()),
    }
}

fn print_enroll_json(args: &EnrollArgs, url: &str, done: &[OneEnroll]) {
    let objects: Vec<serde_json::Value> = done
        .iter()
        .map(|one| {
            let mut result = serde_json::json!({
                "env_file": args.env_file.as_ref().map_or_else(
                    || hboard::first_run::launch_env_path(&one.role),
                    PathBuf::from,
                ),
                "role": one.role,
                "machine": args.machine,
                "project": one.project,
                "url": url,
                "written": one.written,
                "kept": one.kept,
            });
            if args.project.len() > 1 {
                if let Some(fields) = result.as_object_mut() {
                    fields.insert("projects".into(), serde_json::json!(args.project));
                }
            }
            result
        })
        .collect();
    if args.all {
        super::stdout_println(format_args!(
            "{}",
            serde_json::json!({ "enrolled": objects })
        ));
    } else if let Some(one) = objects.first() {
        super::stdout_println(format_args!("{one}"));
    }
}

/// Read the mode-600 env file and exec the harness. The token stays in the
/// child environment.
///
/// # Errors
///
/// Returns an error when the env file cannot be parsed. Refusals exit.
pub(crate) fn cmd_launch(
    role: &str,
    harness: Option<&str>,
    env_file: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let path = match env_file {
        Some(path) => PathBuf::from(path),
        None => hboard::first_run::launch_env_path(role),
    };
    if !path.exists() {
        eprintln!(
            "hboard: {} does not exist; run hboard enroll {role} --harness claude-code or codex",
            path.display()
        );
        std::process::exit(1);
    }
    let mode = hboard::first_run::private_mode(&path);
    if mode != Some(0o600) {
        eprintln!(
            "{} is not mode 600; refusing to read a token from it",
            path.display()
        );
        std::process::exit(1);
    }
    let Some(parent) = path.parent() else {
        eprintln!(
            "{} is not mode 700; refusing to read a token from it",
            path.display()
        );
        std::process::exit(1);
    };
    if hboard::first_run::private_mode(parent) != Some(0o700) {
        eprintln!(
            "{} is not mode 700; refusing to read a token from it",
            parent.display()
        );
        std::process::exit(1);
    }
    let text = std::fs::read_to_string(&path)?;
    let pairs = hboard::first_run::parse_env_assignments(&text)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    if pair_value(&pairs, "HBOARD_TOKEN").is_none() {
        eprintln!("hboard: {} has no HBOARD_TOKEN assignment", path.display());
        std::process::exit(1);
    }
    let recorded = pair_value(&pairs, "HBOARD_HARNESS");
    let chosen = match resolve_harness(role, harness, recorded.as_deref()) {
        Ok(chosen) => chosen,
        Err(code) => std::process::exit(code),
    };
    prepare_harness_files(role, &chosen)?;
    let argv = if chosen == "claude-code" {
        let settings = Path::new("./.hboard/harness").join(format!("{role}.settings.json"));
        claude_launch_argv(
            role,
            &settings,
            pair_value(&pairs, "HBOARD_MULTI_PROJECT").is_some(),
        )?
    } else {
        hboard::grants::launch_argv(&chosen, role, "")?
    };
    let program = argv.first().cloned().unwrap_or_else(|| chosen.clone());
    let mut cmd = std::process::Command::new(&program);
    if let Some(rest) = argv.get(1..) {
        cmd.args(rest);
    }
    for (key, value) in &pairs {
        cmd.env(key, value);
    }
    if recorded.is_none() {
        cmd.env("HBOARD_HARNESS", &chosen);
    }
    exec_harness(cmd, &program)
}

fn pair_value(pairs: &[(String, String)], key: &str) -> Option<String> {
    pairs
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
}

fn resolve_harness(
    role: &str,
    explicit: Option<&str>,
    recorded: Option<&str>,
) -> Result<String, i32> {
    if let Some(harness) = explicit.or(recorded) {
        return known_harness(harness);
    }
    let claude = Path::new("./.hboard/harness")
        .join(format!("{role}.settings.json"))
        .is_file();
    let codex = Path::new("./.hboard/harness")
        .join(format!("{role}.toml"))
        .is_file();
    match (claude, codex) {
        (true, false) => Ok("claude-code".to_string()),
        (false, true) => Ok("codex".to_string()),
        (true, true) => {
            eprintln!("both harness files exist for {role}; pass --harness claude-code or codex");
            Err(2)
        }
        (false, false) => {
            eprintln!("no harness recorded for {role}; pass --harness claude-code or codex");
            Err(2)
        }
    }
}

fn known_harness(harness: &str) -> Result<String, i32> {
    match harness {
        "claude-code" | "codex" => Ok(harness.to_string()),
        other => {
            eprintln!("unsupported harness '{other}'; use claude-code or codex");
            Err(2)
        }
    }
}

fn prepare_harness_files(role: &str, harness: &str) -> Result<(), Box<dyn std::error::Error>> {
    match harness {
        "claude-code" => {
            let settings = Path::new("./.hboard/harness").join(format!("{role}.settings.json"));
            if !settings.is_file() {
                eprintln!(
                    "hboard: {} does not exist; run: hboard enroll {role} --harness claude-code",
                    hboard::grants::display_path(&settings)
                );
                std::process::exit(1);
            }
        }
        "codex" => {
            ensure_codex_profile(role)?;
        }
        other => {
            eprintln!("unsupported harness '{other}'");
            std::process::exit(2);
        }
    }
    Ok(())
}

fn ensure_codex_profile(role: &str) -> Result<(), Box<dyn std::error::Error>> {
    let profile = hboard::grants::codex_profile_path(role);
    if profile.is_file() {
        return Ok(());
    }
    let toml = Path::new("./.hboard/harness").join(format!("{role}.toml"));
    if !toml.is_file() {
        eprintln!(
            "hboard: {} does not exist; run: hboard enroll {role} --harness codex",
            profile.display()
        );
        std::process::exit(1);
    }
    if let Some(parent) = profile.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(&toml, &profile)?;
    Ok(())
}

fn claude_launch_argv(
    role: &str,
    settings: &Path,
    multi: bool,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let display = hboard::grants::display_path(settings);
    let mut argv = hboard::grants::launch_argv("claude-code", role, &display)?;
    if multi {
        let path = settings.with_file_name(".mcp.json");
        if !path.is_file() {
            return Err(format!("hboard: {} does not exist", path.display()).into());
        }
        argv.extend(["--mcp-config".into(), hboard::grants::display_path(&path)]);
    }
    Ok(argv)
}

fn exec_harness(mut cmd: std::process::Command, program: &str) -> ! {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = cmd.exec();
        eprintln!("hboard: could not exec {program}: {err}");
        std::process::exit(1);
    }
    #[cfg(not(unix))]
    {
        match cmd.status() {
            Ok(status) => std::process::exit(status.code().unwrap_or(1)),
            Err(err) => {
                eprintln!("hboard: could not exec {program}: {err}");
                std::process::exit(1);
            }
        }
    }
}

enum Listener {
    Absent,
    Refuse { code: i32, message: String },
    Ready { pid: u32 },
}

struct Supervisor {
    program: &'static str,
    target: String,
}

impl Supervisor {
    fn detect(pid: u32) -> Option<Self> {
        let uid = hboard::first_run::current_uid()?;
        let target = format!("gui/{uid}/dev.hboard.daemon");
        let output = std::process::Command::new("launchctl")
            .args(["print", &target])
            .output();
        if Self::reports_pid(output, "pid = ", pid) {
            return Some(Self {
                program: "launchctl",
                target,
            });
        }
        let target = "hboard.service";
        let output = std::process::Command::new("systemctl")
            .args(["--user", "show", "--property=MainPID", target])
            .output();
        Self::reports_pid(output, "MainPID=", pid).then(|| Self {
            program: "systemctl",
            target: target.to_owned(),
        })
    }

    fn reports_pid(output: std::io::Result<std::process::Output>, prefix: &str, pid: u32) -> bool {
        output.is_ok_and(|output| {
            output.status.success()
                && String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .find_map(|line| line.trim().strip_prefix(prefix))
                    .and_then(|value| value.parse::<u32>().ok())
                    == Some(pid)
        })
    }

    fn run(&self, args: &[&str]) -> std::io::Result<bool> {
        std::process::Command::new(self.program)
            .args(args)
            .arg(&self.target)
            .status()
            .map(|status| status.success())
    }

    async fn restart(&self, old_pid: u32) -> Result<i32, Box<dyn std::error::Error>> {
        let args: &[&str] = if self.program == "launchctl" {
            &["kickstart", "-k"]
        } else {
            &["--user", "restart"]
        };
        if !self.run(args)? {
            return Ok(1);
        }
        let deadline = tokio::time::Instant::now()
            + std::time::Duration::from_secs(hboard::first_run::stop_wait_secs(grace_secs()));
        loop {
            if let Listener::Ready { pid } = classify_listener().await? {
                if pid != old_pid {
                    let shown = shown_url(&hboard::up::resolve_url(None)?);
                    super::stdout_println(format_args!(
                        "hboard: restarted the daemon at {shown} (pid {pid})"
                    ));
                    return Ok(0);
                }
            }
            if tokio::time::Instant::now() >= deadline {
                eprintln!(
                    "hboard: no replacement daemon answered after restarting {}",
                    self.target
                );
                return Ok(1);
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    fn stop(&self) -> Result<i32, std::io::Error> {
        if self.program == "launchctl" {
            eprintln!(
                "hboard: launchd KeepAlive would undo stop; use launchctl bootout {}, then bootstrap the daemon's plist to start it again",
                self.target
            );
            return Ok(1);
        }
        if !self.run(&["--user", "stop"])? {
            return Ok(1);
        }
        super::stdout_println(format_args!(
            "hboard: stopped {}; start again with systemctl --user start {}",
            self.target, self.target
        ));
        Ok(0)
    }
}

/// Stop the running daemon after proving it is this user's hboard.
/// Nothing listening is exit 0.
///
/// # Errors
///
/// Returns an error when the probe client cannot be built.
pub(crate) async fn cmd_stop() -> Result<i32, Box<dyn std::error::Error>> {
    match classify_listener().await? {
        Listener::Absent => {
            super::stdout_println(format_args!(
                "hboard: no daemon is listening; stop is a no-op"
            ));
            Ok(0)
        }
        Listener::Refuse { code, message } => {
            eprintln!("{message}");
            Ok(code)
        }
        Listener::Ready { pid } => {
            if let Some(supervisor) = Supervisor::detect(pid) {
                return Ok(supervisor.stop()?);
            }
            let code = signal_and_wait(pid).await?;
            if code != 0 {
                return Ok(code);
            }
            super::stdout_println(format_args!("hboard: stopped daemon pid {pid}"));
            Ok(0)
        }
    }
}

/// Prove, stop, then start a daemon the way `hboard up` does.
///
/// # Errors
///
/// Returns an error when the replacement daemon cannot be spawned.
pub(crate) async fn cmd_restart() -> Result<i32, Box<dyn std::error::Error>> {
    hboard::first_run::ensure_project_cwd();
    match classify_listener().await? {
        Listener::Absent => start_line(false).await,
        Listener::Refuse { code, message } => {
            eprintln!("{message}");
            Ok(code)
        }
        Listener::Ready { pid } => {
            if let Some(supervisor) = Supervisor::detect(pid) {
                return supervisor.restart(pid).await;
            }
            let code = signal_and_wait(pid).await?;
            if code != 0 {
                return Ok(code);
            }
            start_line(true).await
        }
    }
}

async fn signal_and_wait(pid: u32) -> Result<i32, Box<dyn std::error::Error>> {
    if !hboard::first_run::signal_term(pid) {
        eprintln!("hboard: could not signal pid {pid}; refusing to continue");
        return Ok(1);
    }
    if !wait_dead(pid).await {
        return Ok(1);
    }
    Ok(0)
}

async fn start_line(replaced: bool) -> Result<i32, Box<dyn std::error::Error>> {
    match super::start_background(&super::home_dir()).await? {
        super::Started::Failed(code) => Ok(code),
        super::Started::Running { url, pid, .. } => {
            let shown = shown_url(&url);
            if replaced {
                super::stdout_println(format_args!(
                    "hboard: restarted the daemon at {shown} (pid {pid})"
                ));
            } else {
                super::stdout_println(format_args!(
                    "hboard: no daemon was listening; started one at {shown} (pid {pid})"
                ));
            }
            Ok(0)
        }
    }
}

fn shown_url(bound_url: &str) -> String {
    let public =
        hboard_core::config::DaemonConfig::load(&super::home_dir().join(".hboard/daemon.yaml"))
            .ok()
            .and_then(|cfg| cfg.public_url);
    hboard::up::display_url(bound_url, public.as_deref())
        .map_or_else(|_| bound_url.to_string(), ToOwned::to_owned)
}

async fn wait_dead(pid: u32) -> bool {
    let wait = hboard::first_run::stop_wait_secs(grace_secs());
    let start = std::time::Instant::now();
    let limit = std::time::Duration::from_secs(wait);
    loop {
        if !hboard::first_run::pid_alive(pid) {
            return true;
        }
        if start.elapsed() >= limit {
            eprintln!(
                "hboard: pid {pid} did not exit within {wait}s after SIGTERM; not starting another daemon"
            );
            return false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

fn grace_secs() -> i64 {
    hboard_core::config::DaemonConfig::load(&super::home_dir().join(".hboard/daemon.yaml"))
        .map_or(10, |cfg| cfg.shutdown_grace_seconds)
}

async fn classify_listener() -> Result<Listener, Box<dyn std::error::Error>> {
    let url = hboard::up::resolve_url(None)?;
    let probe = hboard::up::local_probe_url(&url);
    let probe = probe.trim_end_matches('/').to_string();
    let secret = std::fs::read_to_string(super::home_dir().join(".hboard/ui-secret"))
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()?;
    let mut request = client.get(format!("{probe}/v1/status"));
    if let Some(secret) = secret.as_deref() {
        request = request.header(reqwest::header::COOKIE, format!("hboard_ui={secret}"));
    }
    let resp = match request.send().await {
        Ok(resp) => resp,
        Err(err) if err.is_connect() => return Ok(Listener::Absent),
        Err(err) => {
            return Ok(Listener::Refuse {
                code: 1,
                message: format!("hboard: could not probe {probe} ({err}); refusing to signal"),
            });
        }
    };
    if secret.is_none() {
        return Ok(Listener::Refuse {
            code: 1,
            message: format!(
                "hboard: {probe} answers but there is no UI secret to prove it is an hboard daemon; refusing to signal"
            ),
        });
    }
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Ok(Listener::Refuse {
            code: 1,
            message: format!("hboard: {probe} refused our secret; refusing to signal"),
        });
    }
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    let parsed = serde_json::from_str::<serde_json::Value>(&body).ok();
    let ok = status == reqwest::StatusCode::OK
        && parsed
            .as_ref()
            .is_some_and(|value| value.json_field("ok").as_bool() == Some(true));
    if !ok {
        return Ok(Listener::Refuse {
            code: 3,
            message: format!(
                "hboard: {probe} answers but is not an hboard daemon; refusing to signal"
            ),
        });
    }
    let status_pid = parsed.as_ref().and_then(json_pid);
    match prove_pid(status_pid, super::lock_pid(&super::home_dir()), &probe) {
        Ok(pid) => Ok(Listener::Ready { pid }),
        Err((code, message)) => Ok(Listener::Refuse { code, message }),
    }
}

fn json_pid(value: &serde_json::Value) -> Option<u32> {
    let number = value.json_field("pid").as_u64()?;
    u32::try_from(number).ok()
}

fn prove_pid(
    status_pid: Option<u32>,
    lock_pid: Option<u32>,
    probe: &str,
) -> Result<u32, (i32, String)> {
    if let (Some(status), Some(lock)) = (status_pid, lock_pid) {
        if status != lock {
            return Err((
                1,
                format!(
                    "hboard: pid {status} from /v1/status does not match the lock file pid {lock}; refusing to signal"
                ),
            ));
        }
    }
    let Some(pid) = status_pid.or(lock_pid) else {
        return Err((
            1,
            "hboard: the daemon did not report a pid and the lock file has none; refusing to signal"
                .to_string(),
        ));
    };
    if !hboard::first_run::pid_alive(pid) {
        return Err((
            1,
            format!("hboard: pid {pid} is not alive; refusing to signal"),
        ));
    }
    match (
        hboard::first_run::current_uid(),
        hboard::first_run::pid_uid(pid),
    ) {
        (Some(ours), Some(theirs)) if ours == theirs => {}
        (_, Some(theirs)) => {
            return Err((
                1,
                format!(
                    "hboard: pid {pid} is owned by uid {theirs}, not the current user; refusing to signal"
                ),
            ));
        }
        _ => {
            return Err((
                1,
                format!("hboard: cannot read the owner of pid {pid}; refusing to signal"),
            ));
        }
    }
    if let Some(port) = port_of(probe) {
        if let Some(pids) = hboard::first_run::listening_pids(port) {
            if !pids.contains(&pid) {
                return Err((
                    1,
                    format!(
                        "hboard: pid {pid} is not listening on port {port}; refusing to signal"
                    ),
                ));
            }
        }
    }
    Ok(pid)
}

fn port_of(url: &str) -> Option<u16> {
    reqwest::Url::parse(url).ok()?.port_or_known_default()
}

/// `/v1/status` when our secret gets HTTP 200 and `ok: true`. Anything else
/// is skipped so doctor does not treat a foreign listener as this daemon.
pub(crate) async fn fetch_status_ok(url: &str) -> Option<serde_json::Value> {
    let secret = super::read_ui_secret().ok()?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(2))
        .build()
        .ok()?;
    let probe = hboard::up::local_probe_url(url);
    let resp = client
        .get(format!("{}/v1/status", probe.trim_end_matches('/')))
        .header(reqwest::header::COOKIE, format!("hboard_ui={secret}"))
        .send()
        .await
        .ok()?;
    if resp.status() != reqwest::StatusCode::OK {
        return None;
    }
    let value: serde_json::Value = resp.json().await.ok()?;
    if value.json_field("ok").as_bool() == Some(true) {
        Some(value)
    } else {
        None
    }
}
