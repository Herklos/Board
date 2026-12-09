//! hboard: the `HBoard` v0 binary. Subcommands: daemon, mcp, init, validate, token, grants, status.

use hboard::api;
use hboard::cli::{
    Cli, Commands, DevicesAction, DomainAction, ExportAction, MirrorAction, TokenAction,
    TokensAction,
};

mod config_preflight;
mod mcp_env;
mod questions;
mod session_cmd;
use hboard::hlog;
use hboard::JsonField;
use hboard_core::{config, engine, engine::machine::Engine};

use clap::Parser;
use engine::clock::real_clock;
use engine::lease::LeaseConfig;

use hboard_core::store::Store;
use hboard_sqlite::SqliteStore;
use std::sync::Arc;
use std::time::Duration;

/// Missing object fields read as null, the same value `Value`'s index operator yields.
const JSON_NULL: serde_json::Value = serde_json::Value::Null;

fn stdout_println(args: std::fmt::Arguments<'_>) {
    stdout_print(format_args!("{args}\n"));
}

fn stdout_print(args: std::fmt::Arguments<'_>) {
    use std::io::Write as _;
    if let Err(error) = std::io::stdout().lock().write_fmt(args) {
        if error.kind() == std::io::ErrorKind::BrokenPipe {
            std::process::exit(0);
        }
        eprintln!("stdout: {error}");
        std::process::exit(1);
    }
}

fn runner_command() -> std::io::Result<std::process::Command> {
    Ok(std::process::Command::new(
        std::env::current_exe()?
            .with_file_name(format!("hboard-runner{}", std::env::consts::EXE_SUFFIX)),
    ))
}

fn runner_doctor() -> Vec<hboard::doctor::Check> {
    use hboard::doctor::{Check, Level};
    let (level, subject) = match runner_command()
        .and_then(|mut command| command.args(["doctor", "--json"]).output())
    {
        Ok(output) => {
            if let Ok(checks) = serde_json::from_slice(&output.stdout) {
                return checks;
            }
            (
                Level::Warn,
                "E-RUN-027: runner doctor returned no usable report",
            )
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            (Level::Info, "runner not installed")
        }
        Err(_) => (Level::Warn, "E-RUN-027: runner doctor could not start"),
    };
    vec![Check {
        level,
        subject: subject.into(),
        remedy: String::new(),
    }]
}

#[tokio::main]
async fn main() {
    if let Err(err) = cli_main().await {
        eprintln!("{}", hboard::report::render(err.as_ref()));
        std::process::exit(1);
    }
}

#[expect(clippy::too_many_lines, reason = "subcommand dispatch is one match")]
async fn cli_main() -> Result<(), Box<dyn std::error::Error>> {
    hboard::log::init();

    let cli = Cli::parse();
    // H11: hboard --version prints <name> <semver> (<sha>[-dirty], schema <n>).
    if cli.version {
        stdout_println(format_args!("hboard {}", hboard::VERSION_STRING));
        return Ok(());
    }
    let Some(command) = cli.command else {
        use clap::CommandFactory as _;
        let mut cmd = Cli::command();
        if let Err(error) = cmd.print_help() {
            let closed = std::error::Error::source(&error).is_some_and(|source| {
                source
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe)
            });
            if !closed {
                return Err(error.into());
            }
        }
        stdout_println(format_args!(""));
        std::process::exit(2);
    };
    match command {
        Commands::Runner { action } => {
            let mut runner = runner_command()?;
            #[cfg(unix)]
            if matches!(action, Some(hboard::cli::RunnerAction::Run)) {
                use std::os::unix::process::CommandExt as _;
                return Err(runner.arg("run").exec().into());
            }
            if let Some(action) = action {
                runner.arg(match action {
                    hboard::cli::RunnerAction::Stop => "stop",
                    hboard::cli::RunnerAction::Resume => "resume",
                    hboard::cli::RunnerAction::Run => "run",
                });
            }
            std::process::exit(runner.status()?.code().unwrap_or(1));
        }
        Commands::Daemon { check } => {
            hboard::first_run::ensure_project_cwd();
            run_daemon(check, None).await?;
        }
        Commands::Up { foreground, json } => {
            hboard::first_run::ensure_project_cwd();
            let code = cmd_up(foreground, json).await?;
            std::process::exit(code);
        }
        Commands::Restart => {
            let code = session_cmd::cmd_restart().await?;
            std::process::exit(code);
        }
        Commands::Stop => {
            let code = session_cmd::cmd_stop().await?;
            std::process::exit(code);
        }
        Commands::Demo {
            action: hboard::cli::DemoAction::Stop { home },
        } => {
            let home = home.canonicalize()?;
            if !home.join(".hboard/demo-home").is_file() {
                return Err("not an isolated demo home; use the path printed by the demo".into());
            }
            let status = std::process::Command::new(std::env::current_exe()?)
                .arg("stop")
                .env("HOME", home)
                .env_remove("HBOARD_URL")
                .env_remove("HBOARD_TOKEN")
                .status()?;
            std::process::exit(status.code().unwrap_or(1));
        }
        Commands::Mcp { env_file } => {
            if let Some(path) = env_file {
                mcp_env::run(&path).await?;
            } else {
                let url = hboard::up::resolve_url(None)?;
                hboard_mcp::run_shim_at(&url).await?;
            }
        }
        Commands::Hook { action, harness } => {
            let code = hboard::hook::run(action, &harness).await;
            std::process::exit(code);
        }
        Commands::Domain { project, action } => {
            if project.is_none() {
                hboard::first_run::ensure_project_cwd();
            }
            cmd_domain(project.as_deref(), action)?;
        }
        Commands::Init {
            port,
            domain,
            param,
            project,
        } => {
            if project.is_none() {
                hboard::first_run::ensure_project_cwd();
            }
            cmd_init(port, &domain, &param, project.as_deref())?;
        }
        Commands::Validate => {
            // With projects configured, validation never looks at the caller's directory.
            if !daemon_has_projects() {
                hboard::first_run::ensure_project_cwd();
            }
            cmd_validate()?;
        }
        Commands::Token { action } => {
            let code = cmd_token(action).await?;
            std::process::exit(code);
        }
        Commands::Enroll {
            role,
            all,
            machine,
            project,
            domain,
            harness,
            dir,
            rotate,
            env_file,
            json,
            shell,
        } => {
            hboard::first_run::ensure_project_cwd();
            let code = session_cmd::cmd_enroll(session_cmd::EnrollArgs {
                role,
                all,
                machine,
                project,
                domain,
                harness,
                dir,
                rotate,
                env_file,
                json,
                shell,
            })
            .await?;
            std::process::exit(code);
        }
        Commands::Launch {
            role,
            harness,
            env_file,
        } => session_cmd::cmd_launch(&role, harness.as_deref(), env_file.as_deref())?,
        Commands::Grants { role, harness, out } => {
            hboard::first_run::ensure_project_cwd();
            cmd_grants(&role, &harness, out.as_deref())?;
        }
        Commands::McpConfig { harness } => cmd_mcp_config(&harness)?,
        Commands::File {
            title,
            criterion,
            kind,
            workflow,
            cited,
            source,
            project,
            url,
        } => {
            cmd_file(FileArgs {
                title,
                criterion,
                kind,
                workflow,
                cited,
                source,
                project,
                url,
            })
            .await?;
        }
        Commands::Status { json, url } => cmd_status(json, url.as_deref()).await?,
        Commands::Usage {
            domain,
            project,
            url,
        } => cmd_usage(domain.as_deref(), project.as_deref(), url.as_deref()).await?,
        Commands::ValidatorMetrics {
            domain,
            project,
            url,
        } => cmd_validator_metrics(domain.as_deref(), project.as_deref(), url.as_deref()).await?,
        Commands::Explain { code } => match hboard::explain::lookup(&code) {
            Some(entry) => {
                stdout_println(format_args!("{}: {}", entry.code, entry.meaning));
                if !entry.next.is_empty() {
                    stdout_println(format_args!("-> {}", entry.next));
                }
            }
            None => {
                return Err(hboard::report::line(
                    "-",
                    "E-CLI-001",
                    &format!("unknown error code {code}"),
                    "see docs/CONFIG_ERRORS.md",
                )
                .into());
            }
        },
        Commands::Doctor { project, json } => {
            hboard::first_run::ensure_project_cwd();
            let home = home_dir();
            let mut checks = hboard::doctor::run_doctor(&home, project.as_deref());
            match hboard::up::load_probe_config(&home) {
                Ok(cfg) => {
                    checks.extend(runner_doctor());
                    let url = hboard::up::resolve_validated_url(&home, &cfg, None);
                    if let Some(status) = session_cmd::fetch_status_ok(&url).await {
                        checks.extend(hboard::doctor::live_daemon_checks(
                            &status,
                            &cfg.listen,
                            cfg.public_url.as_deref(),
                        ));
                    }
                }
                Err(error) if !checks.iter().any(|check| check.remedy.contains(&error)) => {
                    checks.push(hboard::doctor::Check {
                        level: hboard::doctor::Level::Fail,
                        subject: "daemon probe skipped".into(),
                        remedy: error,
                    });
                }
                Err(_) => {}
            }
            if json {
                let arr: Vec<serde_json::Value> =
                    checks.iter().map(hboard::doctor::Check::to_json).collect();
                stdout_println(format_args!("{}", serde_json::to_string_pretty(&arr)?));
            } else {
                for c in &checks {
                    stdout_println(format_args!("{}", c.line()));
                }
            }
            std::process::exit(hboard::doctor::exit_code(&checks));
        }
        Commands::Tokens { action } => match action {
            TokensAction::Export {
                project,
                format,
                revision,
            } => {
                let text = hboard::design_tokens::export_approved(
                    &home_dir(),
                    &project,
                    &format,
                    revision.as_deref(),
                )?;
                stdout_print(format_args!("{text}"));
            }
        },
        Commands::Export {
            action,
            project,
            out,
            since,
        } => match action {
            Some(ExportAction::Evals {
                domain,
                since,
                include_papercuts,
            }) => cmd_export_evals(&domain, since.as_deref(), include_papercuts)?,
            None => {
                let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))?;
                let projects = daemon_projects(&cfg);
                let names: Vec<&str> = projects.iter().map(|p| p.name.as_str()).collect();
                let name = hboard::report::select_project(&names, project.as_deref())?;
                cmd_export(name, out.as_deref().ok_or("--out is required")?, since)?;
            }
        },
        Commands::Pair {
            label,
            qr,
            no_qr,
            url,
        } => cmd_pair(label, qr, no_qr, url.as_deref()).await?,
        Commands::Questions { action, url } => {
            questions::cmd_questions(action, url.as_deref()).await?;
        }
        Commands::Devices { action, url } => cmd_devices(action, url.as_deref()).await?,
        Commands::Backup { project, all, out } => {
            let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))?;
            if all {
                return backup_all(&cfg, std::path::Path::new(&out));
            }
            let projects = daemon_projects(&cfg);
            let names: Vec<&str> = projects.iter().map(|p| p.name.as_str()).collect();
            let project = hboard::report::select_project(&names, project.as_deref())?.to_string();
            let p = projects
                .into_iter()
                .find(|p| p.name == project)
                .ok_or_else(|| format!("no project '{project}' in daemon.yaml"))?;
            let (sha, schema) = hboard_sqlite::snapshot(
                std::path::Path::new(&p.db_path),
                std::path::Path::new(&out),
            )?;
            stdout_println(format_args!("backup: {out}"));
            stdout_println(format_args!("sha256: {sha}"));
            stdout_println(format_args!("schema_version: {schema}"));
        }
        Commands::Restore {
            project,
            from,
            from_mirror,
            force,
        } => cmd_restore(&project, from.as_deref(), from_mirror.as_deref(), force)?,
        Commands::Mirror { action } => cmd_mirror(&action)?,
    }
    Ok(())
}

fn backup_all(
    cfg: &config::DaemonConfig,
    out: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(out)?;
    let result = (|| {
        let mut entries = Vec::new();
        for project in daemon_projects(cfg) {
            if project.name.contains(['/', '\\']) || project.name == "devices" {
                return Err(format!("invalid project name for backup: {}", project.name).into());
            }
            let file = format!("{}.db", project.name);
            let (sha, schema) =
                hboard_sqlite::snapshot(std::path::Path::new(&project.db_path), &out.join(&file))?;
            entries.push(serde_json::json!({
                "project": project.name, "file": file, "sha256": sha, "schema_version": schema
            }));
        }
        let devices = home_dir().join(".hboard/devices.db");
        if devices.try_exists()? {
            let (sha, schema) = hboard_sqlite::snapshot(&devices, &out.join("devices.db"))?;
            entries.push(serde_json::json!({
                "file": "devices.db", "sha256": sha, "schema_version": schema
            }));
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(out.join("manifest.json"))?;
        serde_json::to_writer_pretty(
            &file,
            &serde_json::json!({
                "commit": hboard::first_run::our_commit(), "stores": entries
            }),
        )?;
        file.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(out);
    } else {
        stdout_println(format_args!("backup: {}", out.display()));
    }
    result
}

fn cmd_export_evals(
    domain: &str,
    since: Option<&str>,
    include_papercuts: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write as _;

    let since = since.map(hboard::export::evals_since).transpose()?;
    let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))?;
    let mut projects = Vec::new();
    for project in daemon_projects(&cfg) {
        let board = config::workflows::BoardConfig::load_with_library(
            &hboard::config_dir_of(&project),
            cfg.roles_library.as_deref(),
        )?;
        if board.domains.domains.contains_key(domain) {
            projects.push(project);
        }
    }
    if projects.is_empty() {
        return Err(format!("Unknown domain {domain:?}: no configured project defines it.").into());
    }
    projects.sort_by(|a, b| a.name.cmp(&b.name));

    let mut rows = Vec::new();
    for project in projects {
        let store = SqliteStore::open(&project.db_path)?;
        rows.extend(hboard::export::eval_rows(
            &store,
            &project.name,
            domain,
            since.as_deref(),
            include_papercuts,
        )?);
    }
    if rows.is_empty() {
        writeln!(
            std::io::stderr().lock(),
            "No evaluation examples for domain {domain:?}."
        )?;
    }
    let mut stdout = std::io::stdout().lock();
    for row in rows {
        let write = serde_json::to_writer(&mut stdout, &row)
            .map_err(|error| {
                std::io::Error::new(
                    error.io_error_kind().unwrap_or(std::io::ErrorKind::Other),
                    error,
                )
            })
            .and_then(|()| stdout.write_all(b"\n"));
        hboard::report::ignore_closed_pipe(write)?;
    }
    stdout.flush()?;
    Ok(())
}

/// H10: export one project's board as NDJSON. Works offline (opens the
/// project database directly, no daemon needed).
fn cmd_export(
    project: &str,
    out: &str,
    since: Option<i64>,
) -> Result<(), Box<dyn std::error::Error>> {
    let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))?;
    let p = daemon_projects(&cfg)
        .into_iter()
        .find(|p| p.name == project)
        .ok_or_else(|| format!("no project '{project}' in daemon.yaml"))?;
    let store = hboard_sqlite::SqliteStore::open(&p.db_path)?;
    let schema = store.schema_version()?;
    let clock = hboard_core::engine::clock::real_clock();
    let m = hboard::export::export_with_clock(
        &store,
        project,
        std::path::Path::new(out),
        since,
        clock.as_ref(),
        schema,
    )?;
    stdout_println(format_args!("exported {} files to {}", m.files.len(), out));
    for (name, n, _) in &m.files {
        stdout_println(format_args!("  {name} {n} rows"));
    }
    Ok(())
}

fn hboard_dir() -> std::path::PathBuf {
    hboard::up::hboard_dir()
}

/// True when `~/.hboard/daemon.yaml` loads and lists at least one project.
fn daemon_has_projects() -> bool {
    config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))
        .is_ok_and(|cfg| !cfg.projects.is_empty())
}

fn board_has_no_domain() -> bool {
    let dir = hboard_dir();
    if dir.join("domains.yaml").is_file() {
        return false;
    }
    hboard_core::config::workflows::BoardConfig::load(&dir)
        .is_ok_and(|cfg| cfg.roles.roles.is_empty())
}

fn home_dir() -> std::path::PathBuf {
    hboard::up::home_dir()
}

/// S2: `hboard up [--foreground] [--json]`. Returns the exit code.
#[expect(
    clippy::too_many_lines,
    reason = "foreground and background startup share one probe"
)]
async fn cmd_up(foreground: bool, json: bool) -> Result<i32, Box<dyn std::error::Error>> {
    let version = env!("CARGO_PKG_VERSION");
    hboard::up::init_missing()?;
    if board_has_no_domain() {
        eprintln!("no domain is activated; run hboard domain add");
    }
    let home = home_dir();
    let cfg = hboard::up::load_probe_config(&home)?;
    // A daemon that is already running opened its own relative paths from its own directory.
    config_preflight::check(&cfg, &daemon_projects(&cfg), false)?;
    if foreground {
        config_preflight::check(&cfg, &daemon_projects(&cfg), true)?;
        let (tx, rx) = tokio::sync::oneshot::channel::<String>();
        let task =
            tokio::spawn(
                async move { run_daemon(false, Some(tx)).await.map_err(|e| e.to_string()) },
            );
        let Ok(addr) = rx.await else {
            task.await.map_err(|e| e.to_string())??;
            return Err("daemon exited before listening".into());
        };
        let url = format!("http://{addr}");
        print_up_display(&UpView {
            url: &url,
            pid: Some(std::process::id()),
            started: true,
            version,
            json,
            home: &home,
            stale: false,
            bound: Some(addr),
        });
        task.await.map_err(|e| e.to_string())??;
        return Ok(0);
    }
    // Probe the resolved URL with the file secret.
    let url = hboard::up::resolve_validated_url(&home, &cfg, None);
    let secret = std::fs::read_to_string(home.join(".hboard/ui-secret")).unwrap_or_default();
    let secret = secret.trim().to_string();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(2))
        .build()?;
    let probe_url = hboard::up::local_probe_url(&url);
    let probe = client
        .get(format!("{}/v1/status", probe_url.trim_end_matches('/')))
        .header(reqwest::header::COOKIE, format!("hboard_ui={secret}"))
        .send()
        .await;
    match probe {
        Ok(resp) => {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            let is_hboard = status == 200
                && serde_json::from_str::<serde_json::Value>(&body)
                    .is_ok_and(|v| v.json_field("ok").as_bool() == Some(true));
            if is_hboard {
                let parsed = serde_json::from_str::<serde_json::Value>(&body).ok();
                let remote_version = parsed
                    .as_ref()
                    .and_then(|v| v.json_field("version").as_str())
                    .unwrap_or("");
                let remote_commit = parsed
                    .as_ref()
                    .and_then(|v| v.json_field("commit").as_str())
                    .unwrap_or("");
                let stale = hboard::first_run::daemon_is_stale(remote_version, remote_commit);
                if stale {
                    eprintln!(
                        "{}",
                        hboard::first_run::stale_line(remote_version, remote_commit)
                    );
                }
                let bound = parsed
                    .as_ref()
                    .and_then(|v| v.json_field("listen").as_str())
                    .map(str::to_string)
                    .or_else(|| bound_from_addr_file(&home));
                print_up_display(&UpView {
                    url: &url,
                    pid: lock_pid(&home),
                    started: false,
                    version,
                    json,
                    home: &home,
                    stale,
                    bound,
                });
                return Ok(0);
            }
            eprintln!(
                "{url} answers (HTTP {status}) but is not this HBoard daemon, or refuses our secret; starting nothing"
            );
            return Ok(3);
        }
        Err(e) if e.is_connect() => {}
        Err(e) => {
            eprintln!("could not probe {url}: {e}; starting nothing");
            return Ok(3);
        }
    }
    config_preflight::check(&cfg, &daemon_projects(&cfg), true)?;
    match start_background(&home).await? {
        Started::Failed(code) => Ok(code),
        Started::Running {
            url,
            pid,
            bound,
            started,
        } => {
            print_up_display(&UpView {
                url: &url,
                pid: Some(pid),
                started,
                version,
                json,
                home: &home,
                stale: false,
                bound: Some(bound),
            });
            Ok(0)
        }
    }
}

/// A daemon this process started, or a start that already printed its failure.
enum Started {
    /// Bound address and the daemon pid. `started` is false when this
    /// process lost the database lock and attached to the daemon that won it.
    Running {
        url: String,
        pid: u32,
        bound: String,
        started: bool,
    },
    /// Exit code. The failure line is already on stderr.
    Failed(i32),
}

struct StartFile(std::path::PathBuf);

impl Drop for StartFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn with_start_file(
    action: impl FnOnce(std::fs::File) -> std::io::Result<()>,
) -> Result<(), String> {
    if let Some(path) = std::env::var_os("HBOARD_START_FILE") {
        let path = std::path::Path::new(&path);
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(action)
            .map_err(|error| {
                hboard::report::path_failure(
                    &path.display().to_string(),
                    &error,
                    "check the path and permissions",
                )
            })?;
    }
    Ok(())
}

fn note_start(text: &str) -> Result<(), String> {
    use std::io::Write as _;
    with_start_file(|mut file| writeln!(file, "{text}"))
}

fn note_start_error(text: &str) {
    let _ = note_start(text);
}

fn start_record(bytes: &[u8]) -> Option<String> {
    let addr = std::str::from_utf8(bytes)
        .ok()?
        .strip_suffix('\n')?
        .strip_prefix("listening on ")?;
    addr.parse::<std::net::SocketAddr>().ok()?;
    Some(addr.to_owned())
}

/// Start `hboard daemon` the way `up` does: own process group, log mode 600.
async fn start_background(home: &std::path::Path) -> Result<Started, Box<dyn std::error::Error>> {
    let log_path = home.join(".hboard/daemon.log");
    #[cfg(unix)]
    let log_file = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&log_path)?
    };
    #[cfg(not(unix))]
    let log_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    let log_len = std::fs::metadata(&log_path).map_or(0, |m| m.len());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let path = home.join(format!(
        ".hboard/daemon.start.{}.{nanos}",
        std::process::id()
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(&path)?;
    let start_file = StartFile(path);
    let output = || {
        std::fs::read_to_string(&start_file.0)
            .ok()
            .filter(|text| text.ends_with('\n'))
            .map_or_else(
                || new_log_lines(&log_path, log_len, 20),
                |text| text.trim().to_owned(),
            )
    };
    let log_err = log_file.try_clone()?;
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    cmd.arg("daemon")
        .env("HOME", home)
        .env("HBOARD_START_FILE", &start_file.0)
        .current_dir(std::env::current_dir()?)
        .stdout(std::process::Stdio::from(log_file))
        .stderr(std::process::Stdio::from(log_err));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0); // Ctrl-C in the terminal must not stop the daemon
    }
    let mut child = cmd.spawn()?;
    let start = std::time::Instant::now();
    let addr = loop {
        if let Some(st) = child.try_wait()? {
            // The child lost the database lock after this process had already
            // spawned it. The winner may still be starting; attach to it
            // instead of reporting that child's exit as a failed `up`.
            if st.code() == Some(3) && lock_owner_maybe_alive(home) {
                if let Some(attached) = wait_for_database_owner(home, &log_path, log_len).await {
                    return Ok(attached);
                }
            }
            eprintln!(
                "daemon exited with {:?} before listening; its output:\n{}",
                st.code(),
                output()
            );
            return Ok(Started::Failed(1));
        }
        if let Some(a) = std::fs::read(&start_file.0)
            .ok()
            .and_then(|bytes| start_record(&bytes))
        {
            break a;
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            eprintln!(
                "daemon did not print 'listening on' within 10 s; its output:\n{}",
                output()
            );
            return Ok(Started::Failed(1));
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    Ok(Started::Running {
        url: format!("http://{addr}"),
        pid: child.id(),
        bound: addr,
        started: true,
    })
}

/// Poll until the daemon that holds the database lock is listening.
///
/// A concurrent `hboard up` can spawn a child that exits 3 because another
/// child already holds `*.db.lock`. That winner publishes `daemon.addr` and
/// a `listening on` line only after migrations, so the loser has to wait.
async fn wait_for_database_owner(
    home: &std::path::Path,
    log_path: &std::path::Path,
    log_len: u64,
) -> Option<Started> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(found) = database_owner(home, log_path, log_len) {
            return Some(found);
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

fn database_owner(
    home: &std::path::Path,
    log_path: &std::path::Path,
    log_len: u64,
) -> Option<Started> {
    let pid = lock_pid(home)?;
    if !hboard::first_run::pid_alive(pid) {
        return None;
    }
    let from_log = std::fs::read(log_path)
        .ok()
        .and_then(|bytes| scan_new_listening(&bytes, log_len));
    let bound = from_log.clone().or_else(|| bound_from_addr_file(home))?;
    // A line appended during this start is the winner. A pre-existing
    // daemon.addr is trusted only once that address accepts a connection.
    if from_log.is_none() && !hboard::up::url_answers(&format!("http://{bound}")) {
        return None;
    }
    Some(Started::Running {
        url: format!("http://{bound}"),
        pid,
        bound,
        started: false,
    })
}

/// What `hboard up` prints. `bound` is `host:port` of the listening socket.
struct UpView<'a> {
    url: &'a str,
    pid: Option<u32>,
    started: bool,
    version: &'a str,
    json: bool,
    home: &'a std::path::Path,
    stale: bool,
    bound: Option<String>,
}

fn print_up_display(view: &UpView<'_>) {
    let cfg = config::DaemonConfig::load(&view.home.join(".hboard/daemon.yaml")).ok();
    let public_url = cfg.as_ref().and_then(|c| c.public_url.as_deref());
    let next = "set public_url in ~/.hboard/daemon.yaml to the address other devices use, then run hboard up again";
    match hboard::up::display_url(view.url, public_url) {
        Ok(shown) => print_up_lines(shown, view),
        Err(why) => {
            if view.json {
                stdout_println(format_args!(
                    "{}",
                    serde_json::json!({
                        "url": null, "pid": view.pid, "started": view.started,
                        "version": view.version, "stale": view.stale,
                        "error": why,
                        "next": next
                    })
                ));
            } else {
                stdout_println(format_args!(
                    "HBoard {} is running, but no usable address can be printed",
                    view.version
                ));
                stdout_println(format_args!("{why}; next: {next}"));
            }
        }
    }
    print_up_context(view, cfg.as_ref());
}

fn print_up_lines(url: &str, view: &UpView<'_>) {
    if view.json {
        stdout_println(format_args!(
            "{}",
            serde_json::json!({
                "url": url,
                "pid": view.pid,
                "started": view.started,
                "version": view.version,
                "stale": view.stale
            })
        ));
        return;
    }
    stdout_println(format_args!("HBoard {} is running at {url}/", view.version));
    stdout_println(format_args!(
        "log: {}",
        view.home.join(".hboard/daemon.log").display()
    ));
    stdout_println(format_args!(
        "sign in: open the address; on this machine the secret in {} works",
        view.home.join(".hboard/ui-secret").display()
    ));
    stdout_println(format_args!(
        "pair another device (phone, tablet): hboard pair"
    ));
}

fn print_up_context(view: &UpView<'_>, cfg: Option<&config::DaemonConfig>) {
    let Some(cfg) = cfg else {
        return;
    };
    for line in hboard::first_run::project_report_lines(cfg) {
        if view.json {
            eprintln!("{line}");
        } else {
            stdout_println(format_args!("{line}"));
        }
    }
    let Some(bound) = view.bound.as_deref() else {
        return;
    };
    for warning in hboard::first_run::bind_warnings(cfg.public_url.as_deref(), &cfg.listen, bound) {
        eprintln!("{warning}");
    }
    eprintln!(
        "{}",
        hboard::first_run::reachability_line(bound, cfg.public_url.as_deref())
    );
}

fn bound_from_addr_file(home: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(hboard::up::daemon_addr_path(home)).ok()?;
    let trimmed = text.trim().trim_end_matches('/');
    let host = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

fn database_lock_path(home: &std::path::Path) -> Option<String> {
    let cfg = config::DaemonConfig::load(&home.join(".hboard/daemon.yaml")).ok()?;
    let projects = daemon_projects(&cfg);
    let p = projects.first()?;
    Some(format!("{}.lock", p.db_path))
}

/// The pid of the daemon holding the first project's database lock, if any.
fn lock_pid(home: &std::path::Path) -> Option<u32> {
    std::fs::read_to_string(database_lock_path(home)?)
        .ok()?
        .lines()
        .next()?
        .trim()
        .parse()
        .ok()
}

fn lock_owner_maybe_alive(home: &std::path::Path) -> bool {
    database_lock_path(home)
        .and_then(|path| std::fs::read(path).ok())
        .is_some_and(|bytes| {
            String::from_utf8_lossy(&bytes)
                .lines()
                .next()
                .and_then(|line| line.trim().parse().ok())
                .is_none_or(hboard::first_run::pid_alive)
        })
}

/// The last valid readiness address whose marker starts at or after `from`.
fn scan_new_listening(bytes: &[u8], from: u64) -> Option<String> {
    let start = usize::try_from(from).ok()?;
    // The offset can fall inside a line. Keep its earlier bytes as quote
    // context, while considering only new markers.
    let prefix = bytes.get(..start)?;
    let line_start = prefix
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    let mut quoted = false;
    let mut escaped = false;
    let mut last = None;

    for (index, &byte) in bytes.iter().enumerate().skip(line_start) {
        match byte {
            b'\n' => {
                quoted = false;
                escaped = false;
            }
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'l' if !quoted && index >= start => {
                let Some(after_marker) = bytes
                    .get(index..)
                    .and_then(|tail| tail.strip_prefix(b"listening on "))
                else {
                    continue;
                };
                let text = String::from_utf8_lossy(after_marker);
                let Some(token) = text.split(char::is_whitespace).next() else {
                    continue;
                };
                if token.parse::<std::net::SocketAddr>().is_ok() {
                    last = Some(token.to_owned());
                }
            }
            _ => {}
        }
    }

    last
}

/// The last `n` lines the daemon wrote after offset `from`, so earlier
/// attempts in the append-only log are not replayed.
fn new_log_lines(path: &std::path::Path, from: u64, n: usize) -> String {
    let bytes = std::fs::read(path).unwrap_or_default();
    let tail = usize::try_from(from)
        .ok()
        .and_then(|start| bytes.get(start..));
    let text = String::from_utf8_lossy(tail.unwrap_or(&bytes));
    let lines: Vec<&str> = text.lines().collect();
    lines
        .get(lines.len().saturating_sub(n)..)
        .unwrap_or(&[])
        .join("\n")
}

fn port_not_applied(port: u16) -> String {
    format!(
        "daemon.yaml already exists, so --port {port} was not applied. To change the port, edit the listen line in ~/.hboard/daemon.yaml, then run hboard restart."
    )
}

/// Refused before anything is written: a `--port` that cannot apply must not leave an
/// activation committed behind an error.
fn refuse_port_over_daemon(port: Option<u16>) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(port) = port {
        if home_dir().join(".hboard/daemon.yaml").exists() {
            return Err(port_not_applied(port).into());
        }
    }
    Ok(())
}

fn cmd_init(
    port: Option<u16>,
    domains: &[String],
    params: &[String],
    project: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    // The binary carries the template catalogue. A bare init writes a minimal
    // project and never overwrites files that already exist. Named domains are
    // checked before any project file is created, and a later failure restores
    // the project tree from before this command.
    let parsed = if domains.is_empty() {
        std::collections::BTreeMap::new()
    } else {
        parse_params(params)?
    };
    refuse_port_over_daemon(port)?;
    let root = project_root(project)?;
    let (board, library) = resolve_board(&root, project)?;
    let (created, _) = if !domains.is_empty() {
        let lock = hboard::domain_templates::lock_for_restore(&root, &board)?;
        let board = lock.board().to_path_buf();
        let outcome = (|| {
            for domain in domains {
                hboard::domain_templates::preflight(
                    &root,
                    &board,
                    library.as_deref(),
                    &hboard::domain_templates::Activation {
                        domain: domain.clone(),
                        roles: hboard::domain_templates::RoleSelection::Recommended,
                        params: parsed.clone(),
                    },
                )?;
            }
            let snapshot = snapshot_board(&board);
            let requests: Vec<_> = domains
                .iter()
                .map(|domain| hboard::domain_templates::Activation {
                    domain: domain.clone(),
                    roles: hboard::domain_templates::RoleSelection::Recommended,
                    params: parsed.clone(),
                })
                .collect();
            let reports = hboard::domain_templates::activate_all_locked(
                &lock,
                &root,
                library.as_deref(),
                &requests,
            )?;
            let written = written_paths(&reports);
            let (created, daemon_exists) = match hboard::up::init_daemon_only(port) {
                Ok(created) => created,
                Err(error) => {
                    restore_board(&board, &snapshot, &written)?;
                    return Err(error);
                }
            };
            if let (Some(port), true) = (port, daemon_exists) {
                // Another init created daemon.yaml between the early check and now: this
                // edit must not stay committed behind a port that was not applied.
                restore_board(&board, &snapshot, &written)?;
                return Err(port_not_applied(port).into());
            }
            if let Err(error) = activation_matches_validate(&root, &board, library.as_deref()) {
                restore_board(&board, &snapshot, &written)?;
                if !daemon_exists {
                    let _ = std::fs::remove_file(home_dir().join(".hboard/daemon.yaml"));
                }
                return Err(error.into());
            }
            for (domain, report) in domains.iter().zip(reports.iter()) {
                print_activation(domain, report);
            }
            if lock.created_board() {
                stdout_println(format_args!("Created {}", board.display()));
            }
            stdout_println(format_args!("restart required: hboard restart"));
            Ok((created, daemon_exists))
        })();
        if outcome.is_ok() {
            lock.disarm();
        }
        outcome?
    } else if project.is_some() || board != root.join(".hboard") {
        let created_board = !board.join("roles.yaml").is_file();
        hboard::domain_templates::write_minimal_at(&root, &board)?;
        if created_board {
            stdout_println(format_args!("Created {}", board.display()));
        }
        hboard::up::init_daemon_only(port)?
    } else {
        hboard::up::init_with_port(port)?
    };
    for created in &created {
        if created == ".hboard/" {
            stdout_println(format_args!(
                "Created .hboard/ with no domain; run hboard domain add"
            ));
        } else {
            stdout_println(format_args!("Created {created}"));
        }
    }
    stdout_println(format_args!("hboard up"));
    let url = hboard::up::resolve_url(None)?;
    stdout_println(format_args!("Open: {url}/app/"));
    stdout_println(format_args!("hboard enroll"));
    Ok(())
}

fn cmd_domain(
    project: Option<&str>,
    action: DomainAction,
) -> Result<(), Box<dyn std::error::Error>> {
    let root = project_root(project)?;
    match action {
        DomainAction::List => {
            let (board, library) = resolve_board(&root, project)?;
            stdout_println(format_args!(
                "{}",
                hboard::domain_templates::list_text_at(&board, library.as_deref())?
            ));
        }
        DomainAction::Add {
            name,
            roles,
            all_roles,
            no_roles,
            param,
        } => {
            let (board, library) = resolve_board(&root, project)?;
            let lock = hboard::domain_templates::lock_for_restore(&root, &board)?;
            let board = lock.board().to_path_buf();
            let selection = domain_role_selection(&name, roles, all_roles, no_roles);
            let params = parse_params(&param);
            let planned = match (selection, params) {
                (Ok(selection), Ok(mut params)) => {
                    if let Err(error) = fill_missing_params(&root, &name, &mut params) {
                        Err(error)
                    } else {
                        Ok((selection, params))
                    }
                }
                (Err(error), _) | (_, Err(error)) => Err(error),
            };
            let (selection, params) = planned?;
            let snapshot = snapshot_board(&board);
            let report = hboard::domain_templates::activate_locked(
                &lock,
                &root,
                library.as_deref(),
                &hboard::domain_templates::Activation {
                    domain: name.clone(),
                    roles: selection,
                    params,
                },
            )?;
            if let Err(error) = activation_matches_validate(&root, &board, library.as_deref()) {
                restore_board(&board, &snapshot, &report.written)?;
                return Err(error.into());
            }
            lock.disarm();
            print_activation(&name, &report);
            stdout_println(format_args!("restart required: hboard restart"));
        }
        DomainAction::Remove { name } => {
            let (board, _) = resolve_board(&root, project)?;
            let lock = hboard::domain_templates::lock_for_restore(&root, &board)?;
            let Some((db, project_name, count_only)) = project_db(&root, project)? else {
                return Err("cannot read daemon.yaml".into());
            };
            let unused = hboard::domain_templates::remove_locked(
                &lock,
                &name,
                &db,
                &project_name,
                count_only,
            )?;
            lock.disarm();
            stdout_println(format_args!("removed domain {name}"));
            if unused.is_empty() {
                stdout_println(format_args!("no unused roles, skills, or workflows"));
            } else {
                stdout_println(format_args!("unused (kept): {}", unused.join(", ")));
            }
            stdout_println(format_args!("restart required: hboard restart"));
        }
    }
    Ok(())
}

fn domain_role_selection(
    domain: &str,
    roles: Option<Vec<String>>,
    all_roles: bool,
    no_roles: bool,
) -> Result<hboard::domain_templates::RoleSelection, Box<dyn std::error::Error>> {
    let flags = [roles.is_some(), all_roles, no_roles]
        .into_iter()
        .filter(|on| *on)
        .count();
    if flags > 1 {
        return Err("pass only one of --roles, --all-roles, or --no-roles".into());
    }
    if let Some(roles) = roles {
        return Ok(hboard::domain_templates::RoleSelection::Named(roles));
    }
    if all_roles {
        return Ok(hboard::domain_templates::RoleSelection::All);
    }
    if no_roles {
        return Ok(hboard::domain_templates::RoleSelection::None);
    }
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        return Err(
            "non-interactive domain add requires --roles, --all-roles, or --no-roles".into(),
        );
    }
    stdout_println(format_args!(
        "{}",
        hboard::domain_templates::role_prompt(domain)?
    ));
    let line = read_stdin_line()?;
    Ok(hboard::domain_templates::selection_from_reply(
        line.as_deref(),
    )?)
}

fn fill_missing_params(
    project: &std::path::Path,
    domain: &str,
    params: &mut std::collections::BTreeMap<String, String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let missing = hboard::domain_templates::missing_param_prompts(domain, params, project)?;
    if missing.is_empty() {
        return Ok(());
    }
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        return Ok(());
    }
    for (name, description, detected) in missing {
        match &detected {
            Some(value) => stdout_println(format_args!(
                "parameter {name} ({description}); proposed {value}"
            )),
            None => stdout_println(format_args!("parameter {name} ({description})")),
        }
        let line = read_stdin_line()?.ok_or("confirmation required for parameter '{name}'")?;
        let trimmed = line.trim();
        let value = if trimmed.is_empty() {
            detected.unwrap_or_default()
        } else {
            trimmed.to_owned()
        };
        if value.is_empty() {
            return Err(format!("missing parameter '{name}'").into());
        }
        params.insert(name, value);
    }
    Ok(())
}

fn read_stdin_line() -> Result<Option<String>, Box<dyn std::error::Error>> {
    let mut line = String::new();
    let read = std::io::stdin().read_line(&mut line)?;
    if read == 0 {
        return Ok(None);
    }
    Ok(Some(line))
}

fn parse_params(
    params: &[String],
) -> Result<std::collections::BTreeMap<String, String>, Box<dyn std::error::Error>> {
    let mut map = std::collections::BTreeMap::new();
    for item in params {
        let Some((key, value)) = item.split_once('=') else {
            return Err("--param must be key=value".into());
        };
        if key.is_empty() || value.is_empty() {
            return Err("--param must be a non-empty key=value".into());
        }
        map.insert(key.to_owned(), value.to_owned());
    }
    Ok(map)
}

fn print_activation(domain: &str, report: &hboard::domain_templates::ActivationReport) {
    stdout_println(format_args!("activated {domain}"));
    for (workflow, reason) in &report.skipped {
        stdout_println(format_args!("workflow not added: {workflow}: {reason}"));
    }
    for conflict in &report.conflicts {
        stdout_println(format_args!("conflict: {conflict}"));
    }
}

fn project_root(project: Option<&str>) -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    let Some(name) = project else {
        return Ok(std::env::current_dir()?);
    };
    let daemon = home_dir().join(".hboard/daemon.yaml");
    let cfg = config::DaemonConfig::load(&daemon)?;
    let found = cfg
        .projects
        .iter()
        .find(|item| item.name == name)
        .ok_or_else(|| format!("no project '{name}' in {}", daemon.display()))?;
    Ok(std::path::PathBuf::from(&found.repo_path))
}

fn relative_to(project: &std::path::Path, text: &str) -> String {
    let prefix = project.display().to_string();
    if let Some(rest) = text.strip_prefix(&prefix) {
        return rest.trim_start_matches('/').to_string();
    }
    std::path::Path::new(text).file_name().map_or_else(
        || text.to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

type ProjectDatabase = (std::path::PathBuf, String, bool);

/// A relative `db_path` is opened from the daemon's own working directory, which this command
/// cannot know. Removing a domain must see the records of the database the daemon opens, so a
/// relative path is refused rather than guessed.
fn absolute_database(
    database: std::path::PathBuf,
) -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    if database.is_absolute() {
        Ok(database)
    } else {
        Err(format!(
            "db_path '{}' is relative; set an absolute db_path in daemon.yaml to remove a domain, because the daemon opens a relative path from its own working directory",
            database.display()
        )
        .into())
    }
}

fn project_db(
    root: &std::path::Path,
    project: Option<&str>,
) -> Result<Option<ProjectDatabase>, Box<dyn std::error::Error>> {
    let daemon = home_dir().join(".hboard/daemon.yaml");
    if !daemon.is_file() {
        return Err("cannot read daemon.yaml".into());
    }
    let cfg = config::DaemonConfig::load(&daemon)?;
    if let Some(name) = project {
        let found = cfg
            .projects
            .iter()
            .find(|item| item.name == name)
            .ok_or_else(|| format!("no project '{name}' in {}", daemon.display()))?;
        let count_only = cfg.projects.is_empty();
        return Ok(Some((
            absolute_database(
                hboard::domain_templates::resolve_board_and_db(
                    std::path::Path::new(&found.repo_path),
                    found.config_dir.as_deref(),
                    &found.db_path,
                )?
                .database,
            )?,
            found.name.clone(),
            count_only,
        )));
    }
    let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let count_only = cfg.projects.is_empty();
    for item in &cfg.projects {
        let repo = std::path::PathBuf::from(&item.repo_path);
        let repo = repo.canonicalize().unwrap_or(repo);
        if repo == root_canon {
            return Ok(Some((
                absolute_database(
                    hboard::domain_templates::resolve_board_and_db(
                        std::path::Path::new(&item.repo_path),
                        item.config_dir.as_deref(),
                        &item.db_path,
                    )?
                    .database,
                )?,
                item.name.clone(),
                count_only,
            )));
        }
    }
    if cfg.projects.is_empty() {
        return Ok(Some((
            std::path::PathBuf::from(format!("{}/.hboard/default/board.db", home_dir().display())),
            "default".into(),
            true,
        )));
    }
    Err("this directory is not a project in daemon.yaml; pass --project".into())
}

fn resolve_board(
    root: &std::path::Path,
    project: Option<&str>,
) -> Result<(std::path::PathBuf, Option<std::path::PathBuf>), Box<dyn std::error::Error>> {
    let daemon = home_dir().join(".hboard/daemon.yaml");
    let cfg = config::DaemonConfig::load(&daemon).ok();
    let library = cfg.as_ref().and_then(|cfg| cfg.roles_library.clone());
    if let Some(name) = project {
        let found = cfg
            .as_ref()
            .and_then(|cfg| cfg.projects.iter().find(|item| item.name == name))
            .ok_or_else(|| format!("no project '{name}' in {}", daemon.display()))?;
        return Ok((
            hboard::domain_templates::resolve_board_and_db(
                std::path::Path::new(&found.repo_path),
                found.config_dir.as_deref(),
                &found.db_path,
            )?
            .board,
            library,
        ));
    }
    if let Some(cfg) = &cfg {
        let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        for item in &cfg.projects {
            let repo = std::path::PathBuf::from(&item.repo_path);
            let repo = repo.canonicalize().unwrap_or(repo);
            if repo == root_canon {
                return Ok((
                    hboard::domain_templates::resolve_board_and_db(
                        std::path::Path::new(&item.repo_path),
                        item.config_dir.as_deref(),
                        &item.db_path,
                    )?
                    .board,
                    library,
                ));
            }
        }
    }
    Ok((root.join(".hboard"), library))
}

enum Snap {
    File(Vec<u8>),
    Link(std::path::PathBuf),
    Dir,
}

fn snapshot_board(board: &std::path::Path) -> Vec<(std::path::PathBuf, Snap)> {
    let mut files = Vec::new();
    snapshot_into(board, board, &mut files);
    files
}

fn inside_board(board: &std::path::Path, path: &std::path::Path) -> bool {
    path == board || path.starts_with(board)
}

fn snapshot_into(
    board: &std::path::Path,
    dir: &std::path::Path,
    files: &mut Vec<(std::path::PathBuf, Snap)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.file_name().is_some_and(|name| name == ".editor.lock") {
            continue;
        }
        if !inside_board(board, &path) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            if let Ok(target) = std::fs::read_link(&path) {
                files.push((path, Snap::Link(target)));
            }
        } else if meta.is_dir() {
            files.push((path.clone(), Snap::Dir));
            snapshot_into(board, &path, files);
        } else if let Ok(bytes) = std::fs::read(&path) {
            files.push((path, Snap::File(bytes)));
        }
    }
}

fn written_paths(
    reports: &[hboard::domain_templates::ActivationReport],
) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    reports
        .iter()
        .flat_map(|report| report.written.iter().cloned())
        .collect()
}

fn restore_board(
    board: &std::path::Path,
    snapshot: &[(std::path::PathBuf, Snap)],
    wrote: &[(std::path::PathBuf, Vec<u8>)],
) -> Result<(), String> {
    let mut problems: Vec<String> = Vec::new();
    for (path, ours) in wrote {
        if !inside_board(board, path) {
            continue;
        }
        if !hboard::domain_templates::still_ours(path, ours) {
            eprintln!("left peer bytes at {}", diagnostic_path(path));
            continue;
        }
        if let Some((_, snap)) = snapshot.iter().find(|(saved, _)| saved == path) {
            match snap {
                Snap::Dir => {}
                Snap::File(bytes) => {
                    if let Err(error) =
                        hboard::domain_templates::replace_regular(board, path, bytes)
                    {
                        problems.push(format!("{}: {error}", diagnostic_path(path)));
                    }
                }
                Snap::Link(target) => {
                    if !std::fs::symlink_metadata(path)
                        .is_ok_and(|meta| meta.file_type().is_symlink())
                    {
                        if let Err(error) = std::fs::remove_file(path) {
                            if error.kind() != std::io::ErrorKind::NotFound {
                                problems.push(format!("{}: {error}", diagnostic_path(path)));
                            }
                        }
                        #[cfg(unix)]
                        if let Err(error) = std::os::unix::fs::symlink(target, path) {
                            problems.push(format!("{}: {error}", diagnostic_path(path)));
                        }
                    }
                }
            }
        } else if std::fs::symlink_metadata(path)
            .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_file())
        {
            if let Err(error) = hboard::domain_templates::remove_regular(board, path) {
                problems.push(format!("{}: {error}", diagnostic_path(path)));
            }
        }
    }
    for (path, _) in wrote {
        let mut cursor = path.parent();
        while let Some(dir) = cursor {
            if dir == board || snapshot.iter().any(|(saved, _)| saved == dir) {
                break;
            }
            match std::fs::remove_dir(dir) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => break, // not empty: something else is in it
            }
            cursor = dir.parent();
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "rollback incomplete; check these files by hand: {}",
            problems.join("; ")
        ))
    }
}

fn diagnostic_path(path: &std::path::Path) -> String {
    if let Ok(cwd) = std::env::current_dir() {
        if let Ok(relative) = path.strip_prefix(&cwd) {
            return relative.display().to_string();
        }
    }
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The boards `hboard validate` and activation both check: the boards the command itself
/// names (the one being edited, the current directory's) and each configured project's own
/// board. One function, so the two cannot disagree. A project that names another board with
/// `config_dir` is checked at that board only: its default `.hboard` is not what the daemon
/// loads. A board that cannot be resolved is an error, never skipped.
fn validation_boards(
    named: Vec<std::path::PathBuf>,
    cfg: Option<&config::DaemonConfig>,
) -> Result<Vec<std::path::PathBuf>, String> {
    let mut boards = named;
    if let Some(cfg) = cfg {
        for item in cfg
            .projects
            .iter()
            .filter(|item| std::path::Path::new(&item.repo_path).is_dir())
        {
            let resolved = hboard::domain_templates::resolve_board_and_db(
                std::path::Path::new(&item.repo_path),
                item.config_dir.as_deref(),
                &item.db_path,
            )
            .map_err(|error| format!("project '{}': {error}", item.name))?;
            boards.push(resolved.board);
        }
    }
    Ok(boards)
}

fn activation_matches_validate(
    project: &std::path::Path,
    board: &std::path::Path,
    library: Option<&std::path::Path>,
) -> Result<(), String> {
    let daemon_path = home_dir().join(".hboard/daemon.yaml");
    let cfg = config::DaemonConfig::load(&daemon_path)?;
    // The board being edited and each configured project's own board. The caller's own
    // `.hboard`, when it is none of those, is not part of this edit.
    let boards = validation_boards(vec![board.to_path_buf()], Some(&cfg))?;
    let mut seen = std::collections::HashSet::new();
    for dir in boards {
        let dir = dir.canonicalize().unwrap_or(dir);
        if !seen.insert(dir.clone()) {
            continue;
        }
        if !dir.try_exists().unwrap_or(false) {
            continue;
        }
        let cfg = hboard_core::config::workflows::BoardConfig::load_with_library(&dir, library)?;
        let problems = hboard_core::config::validator::validate(&cfg);
        if !problems.is_empty() {
            return Err(problems
                .iter()
                .map(|problem| {
                    format!(
                        "{}:{}: {}",
                        relative_to(project, &problem.file),
                        problem.line,
                        problem.message
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"));
        }
    }
    let daemon_path = home_dir().join(".hboard/daemon.yaml");
    {
        let cfg = config::DaemonConfig::load(&daemon_path)?;
        config_preflight::check(&cfg, &daemon_projects(&cfg), false)?;
        let text = std::fs::read_to_string(&daemon_path).unwrap_or_default();
        let routing = config::routing::validate_routing(
            &daemon_path.display().to_string(),
            &text,
            &cfg,
            &config::routing::AdapterCatalog::builtin(),
        );
        if !routing.is_empty() {
            return Err(routing
                .iter()
                .map(|problem| format!("{}:{}: {}", problem.file, problem.line, problem.message))
                .collect::<Vec<_>>()
                .join("\n"));
        }
    }
    Ok(())
}

fn cmd_validate() -> Result<(), Box<dyn std::error::Error>> {
    let daemon_path = home_dir().join(".hboard/daemon.yaml");
    let daemon = config::DaemonConfig::load(&daemon_path);
    let daemon_err = match daemon.as_ref() {
        Err(error) => Some(error.clone()),
        Ok(cfg) => config_preflight::check(cfg, &daemon_projects(cfg), false)
            .err()
            .map(|error| format!("{}: {error}", daemon_path.display())),
    };
    let dir = hboard_dir();
    let configured = daemon.as_ref().is_ok_and(|cfg| !cfg.projects.is_empty());
    // With projects configured the caller's `.hboard` is never read, not even its existence.
    let dir_exists = !configured && dir.try_exists()?;
    if !dir_exists && !configured {
        if let Some(error) = daemon_err
            .as_ref()
            .filter(|error| error.contains("E-CFG-081"))
        {
            return Err(error.clone().into());
        }
        return Err(".hboard/ not found; run hboard init".into());
    }
    let library = daemon
        .as_ref()
        .ok()
        .and_then(|cfg| cfg.roles_library.as_deref());
    let dirs = validation_boards(
        // The daemon never reads the caller's `.hboard` once projects are configured, so a
        // stale one beside valid project boards is not an error.
        if dir_exists { vec![dir] } else { Vec::new() },
        daemon.as_ref().ok(),
    )?;
    let mut seen = std::collections::HashSet::new();
    let mut project_ok = true;
    for dir in dirs {
        let dir = dir.canonicalize().unwrap_or(dir);
        if seen.insert(dir.clone()) {
            project_ok &= print_board_problems(&dir, library);
        }
    }
    let routing = daemon.as_ref().map_or_else(
        |_| Vec::new(),
        |cfg| {
            let text = std::fs::read_to_string(&daemon_path).unwrap_or_default();
            config::routing::validate_routing(
                &daemon_path.display().to_string(),
                &text,
                cfg,
                &config::routing::AdapterCatalog::builtin(),
            )
        },
    );
    if project_ok && daemon_err.is_none() && routing.is_empty() {
        stdout_println(format_args!("OK"));
        if !configured && board_has_no_domain() {
            eprintln!("no domain is activated; run hboard domain add");
        }
        stdout_println(format_args!(
            "Not checked here: address resolution and binding, database locks and SQLite startup, and runtime state."
        ));
    } else {
        for p in routing {
            eprintln!("{}:{}: {}", p.file, p.line, p.message);
        }
        if let Some(e) = daemon_err {
            eprintln!("{e}");
        }
        std::process::exit(1);
    }
    Ok(())
}

fn print_board_problems(dir: &std::path::Path, library: Option<&std::path::Path>) -> bool {
    match config::workflows::BoardConfig::load_with_library(dir, library) {
        Ok(board) => {
            let problems =
                hboard::first_run::qualify_problems(dir, config::validator::validate(&board));
            for p in &problems {
                eprintln!("{}:{}: {}", p.file, p.line, p.message);
            }
            problems.is_empty()
        }
        Err(error) => {
            eprintln!("{error}");
            false
        }
    }
}

fn cmd_restore(
    project: &str,
    from: Option<&str>,
    from_mirror: Option<&str>,
    force: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))?;
    let p = daemon_projects(&cfg)
        .into_iter()
        .find(|p| p.name == project)
        .ok_or_else(|| format!("no project '{project}' in daemon.yaml"))?;
    match (from, from_mirror) {
        (Some(from), None) => {
            hboard_sqlite::restore(
                std::path::Path::new(&p.db_path),
                std::path::Path::new(from),
                force,
            )?;
            stdout_println(format_args!("restored {} from {from}", p.db_path));
        }
        (None, Some(target)) => {
            hboard::mirror::restore_from_mirror(
                &home_dir().join(".hboard"),
                project,
                target,
                std::path::Path::new(&p.db_path),
                force,
            )?;
            stdout_println(format_args!("restored {} from mirror {target}", p.db_path));
        }
        _ => return Err("restore needs exactly one of --from or --from-mirror".into()),
    }
    Ok(())
}

fn cmd_mirror(action: &MirrorAction) -> Result<(), Box<dyn std::error::Error>> {
    let home = home_dir();
    let data_dir = home.join(".hboard");
    let cfg = config::DaemonConfig::load(&data_dir.join("daemon.yaml"))?;
    let projects = daemon_projects(&cfg);
    let dbs: Vec<hboard::mirror::ProjectDb> = projects
        .iter()
        .map(|project| hboard::mirror::ProjectDb {
            name: project.name.clone(),
            db_path: project.db_path.clone(),
        })
        .collect();
    let now = hboard_core::engine::clock::real_clock().now_epoch();
    let request = hboard::mirror::MirrorRequest {
        data_dir: &data_dir,
        home: &home,
        projects: &dbs,
        backup: &cfg.backup,
        token_store: &cfg.token_store,
        now,
    };
    match action {
        MirrorAction::Status => {
            stdout_println(format_args!(
                "{}",
                hboard::mirror::status_text(&data_dir, &cfg.backup, now)
            ));
        }
        MirrorAction::Run => hboard::mirror::run_mirror(&request)?,
        MirrorAction::Verify => hboard::mirror::verify_mirror(&data_dir)?,
    }
    Ok(())
}

async fn cmd_usage(
    domain: Option<&str>,
    project: Option<&str>,
    url: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let url = hboard::up::resolve_url(url)?;
    let secret = std::fs::read_to_string(home_dir().join(".hboard/ui-secret"))?;
    let query: Vec<_> = [("domain", domain), ("project", project)]
        .into_iter()
        .filter_map(|(key, value)| value.map(|value| (key, value)))
        .collect();
    let response = reqwest::Client::new()
        .get(format!("{url}/v1/domains/usage"))
        .query(&query)
        .header(
            reqwest::header::COOKIE,
            format!("hboard_ui={}", secret.trim()),
        )
        .send()
        .await?;
    let status = response.status();
    let body: serde_json::Value = response.json().await?;
    if !status.is_success() {
        return Err(format!("domain usage: {status}: {body}").into());
    }
    stdout_println(format_args!("{}", serde_json::to_string_pretty(&body)?));
    Ok(())
}

async fn cmd_validator_metrics(
    domain: Option<&str>,
    project: Option<&str>,
    url: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let url = hboard::up::resolve_url(url)?;
    let secret = read_ui_secret()?;
    let query: Vec<_> = [("domain", domain), ("project", project)]
        .into_iter()
        .filter_map(|(key, value)| value.map(|value| (key, value)))
        .collect();
    let response = reqwest::Client::new()
        .get(format!("{url}/v1/domains/validator-metrics"))
        .query(&query)
        .header(reqwest::header::COOKIE, format!("hboard_ui={secret}"))
        .send()
        .await?;
    let status = response.status();
    let body: serde_json::Value = response.json().await?;
    if !status.is_success() {
        return Err(format!("validator metrics: {status}: {body}").into());
    }
    stdout_println(format_args!("{}", serde_json::to_string_pretty(&body)?));
    Ok(())
}

/// S3: read the UI secret (cookie value) from ~/.hboard/ui-secret, mode 600.
fn read_ui_secret() -> Result<String, Box<dyn std::error::Error>> {
    let secret_path = home_dir().join(".hboard/ui-secret");
    if !secret_path.exists() {
        return Err(format!(
            "{} not found; start the daemon once or log in to the web UI first",
            secret_path.display()
        )
        .into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&secret_path)?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(format!(
                "{} is readable by group/others (mode {:o}). Fix with: chmod 600 {}",
                secret_path.display(),
                mode,
                secret_path.display()
            )
            .into());
        }
    }
    Ok(std::fs::read_to_string(&secret_path)?.trim().to_string())
}

/// W8-2: the one documented "no daemon" exit — exit 2 with the start hint,
/// whether the pre-check or the request itself found nothing listening.
fn exit_no_daemon(url: &str) -> ! {
    eprintln!("no daemon answers at {url}; start it with: hboard up");
    std::process::exit(2);
}

/// W8-2: same exit when the request fails because the daemon vanished
/// between the pre-check and the send.
fn exit_no_daemon_err(url: &str, err: &reqwest::Error) -> ! {
    eprintln!("no daemon answers at {url} ({err}); start it with: hboard up");
    std::process::exit(2);
}

/// One owner-route POST with the UI cookie.
async fn owner_post(
    client: &reqwest::Client,
    url: &str,
    cookie: &str,
    path: &str,
    body: &serde_json::Value,
) -> Result<reqwest::Response, reqwest::Error> {
    client
        .post(format!("{url}{path}"))
        .header("Cookie", cookie)
        .json(body)
        .send()
        .await
}

/// The operation behind a `token` subcommand, without the --direct flag.
enum TokenOp {
    Create {
        role: String,
        machine: String,
        project: Option<String>,
        domains: Option<Vec<String>>,
    },
    CreateIdentity {
        name: String,
        memberships: hboard::tokens::Memberships,
        domains: Option<Vec<String>>,
    },
    Revoke {
        role: String,
        machine: String,
    },
    List {
        project: Option<String>,
    },
    Rotate {
        role: String,
        machine: String,
        project: Option<String>,
    },
}

/// S3: `hboard token ...` — when a daemon answers at the resolved URL (S2),
/// the CLI is a client of its owner routes and prints exactly what it printed
/// before; otherwise it uses the database directly. The direct path emits one
/// {"`event":"direct_db`"} line on stderr. `--direct` forces the database path,
/// with a warning when a daemon answers. Returns the process exit code.
async fn cmd_token(action: TokenAction) -> Result<i32, Box<dyn std::error::Error>> {
    let (direct, op) = match action {
        TokenAction::Create {
            role,
            machine,
            project,
            domain,
            direct,
        } => (direct, token_create_op(role, machine, project, domain)?),
        TokenAction::Revoke {
            role,
            machine,
            direct,
        } => (
            direct,
            TokenOp::Revoke {
                role: role.unwrap_or_default(),
                machine,
            },
        ),
        TokenAction::List { project, direct } => (direct, TokenOp::List { project }),
        TokenAction::Rotate {
            role,
            machine,
            project,
            direct,
        } => (
            direct,
            TokenOp::Rotate {
                role,
                machine,
                project,
            },
        ),
    };
    let url = hboard::up::resolve_url(None)?;
    let daemon_up = hboard::up::url_answers(&url);
    if !direct && daemon_up {
        // The daemon stopped answering mid-call: fall through to direct.
        if let Some(code) = cmd_token_client(&url, &op).await? {
            return Ok(code);
        }
    }
    if direct && daemon_up {
        eprintln!("warning: a daemon answers at {url}; --direct uses the database anyway");
    }
    hboard::report::write_direct_db(std::io::stderr())?;
    cmd_token_direct(&op)
}

fn token_create_op(
    role: Option<String>,
    machine: String,
    projects: Vec<String>,
    domain: Vec<String>,
) -> Result<TokenOp, Box<dyn std::error::Error>> {
    let domains = (!domain.is_empty()).then_some(domain);
    if let Some(role) = role {
        if projects.len() > 1 {
            return Err("use --project name:role for each membership, without --role".into());
        }
        return Ok(TokenOp::Create {
            role,
            machine,
            project: projects.into_iter().next(),
            domains,
        });
    }
    if machine.trim().is_empty() || projects.is_empty() {
        return Err("pass --role or provide a name and at least one --project name:role".into());
    }
    let mut memberships = hboard::tokens::Memberships::new();
    for value in &projects {
        let (project, role) = value
            .split_once(':')
            .filter(|(p, r)| !p.is_empty() && !r.is_empty())
            .ok_or("expected --project name:role")?;
        if memberships
            .insert(project.to_owned(), role.to_owned())
            .is_some()
        {
            return Err(format!("exists: duplicate membership for project '{project}'").into());
        }
    }
    Ok(TokenOp::CreateIdentity {
        name: machine,
        memberships,
        domains,
    })
}

/// S3: the client path — call the daemon's owner routes and print exactly the
/// lines the direct path prints. Ok(Some(code)) when the exchange finished
/// (route errors included, as a printed message and a non-zero code);
/// Ok(None) on a transport failure, so the caller can fall back to direct.
#[expect(
    clippy::too_many_lines,
    reason = "each token operation prints the same lines as the direct path"
)]
async fn cmd_token_client(
    url: &str,
    op: &TokenOp,
) -> Result<Option<i32>, Box<dyn std::error::Error>> {
    // No UI secret: behave as if no daemon.
    let Ok(secret) = read_ui_secret() else {
        return Ok(None);
    };
    let client = reqwest::Client::new();
    let cookie = format!("hboard_ui={secret}");
    match op {
        TokenOp::Create {
            role,
            machine,
            project,
            domains,
        } => {
            let body = serde_json::json!({"role": role, "machine": machine, "project": project, "domains": domains});
            let Ok(resp) = owner_post(&client, url, &cookie, "/v1/owner/tokens", &body).await
            else {
                return Ok(None);
            };
            let status = resp.status();
            let v: serde_json::Value = resp.json().await?;
            if status == 200 && v.json_field("ok").as_bool() == Some(true) {
                stdout_println(format_args!(
                    "token: {}",
                    v.json_field("result")
                        .json_field("token")
                        .as_str()
                        .unwrap_or("")
                ));
                stdout_println(format_args!(
                    "project: {}",
                    v.json_field("result")
                        .json_field("project")
                        .as_str()
                        .unwrap_or("")
                ));
                Ok(Some(0))
            } else {
                let e = v.json_field("error");
                eprintln!(
                    "{} — {} Next: {}",
                    e.json_field("code").as_str().unwrap_or("error"),
                    e.json_field("rule").as_str().unwrap_or(""),
                    e.json_field("next").as_str().unwrap_or("")
                );
                Ok(Some(1))
            }
        }
        TokenOp::CreateIdentity {
            name,
            memberships,
            domains,
        } => {
            let body = serde_json::json!({"machine": name, "memberships": memberships, "domains": domains});
            let Ok(resp) = owner_post(&client, url, &cookie, "/v1/owner/tokens", &body).await
            else {
                return Ok(None);
            };
            let v: serde_json::Value = resp.json().await?;
            if let Some(token) = v.json_field("result").json_field("token").as_str() {
                print_identity_token(token, memberships);
                Ok(Some(0))
            } else {
                let error = v.json_field("error");
                eprintln!("{}: {}", error.json_field("code"), error.json_field("rule"));
                Ok(Some(1))
            }
        }
        TokenOp::Revoke { role, machine } => {
            let body = serde_json::json!({"role": role, "machine": machine});
            let Ok(resp) =
                owner_post(&client, url, &cookie, "/v1/owner/tokens/revoke", &body).await
            else {
                return Ok(None);
            };
            let v: serde_json::Value = resp.json().await?;
            if v.json_field("ok").as_bool() == Some(true) {
                print_revoked(role, machine);
                Ok(Some(0))
            } else {
                let e = v.json_field("error");
                eprintln!(
                    "{} — {} Next: {}",
                    e.json_field("code").as_str().unwrap_or("error"),
                    e.json_field("rule").as_str().unwrap_or(""),
                    e.json_field("next").as_str().unwrap_or("")
                );
                Ok(Some(1))
            }
        }
        TokenOp::List { project } => {
            let mut link = format!("{url}/v1/owner/tokens");
            if let Some(p) = project {
                link.push_str("?project=");
                link.push_str(p);
            }
            let Ok(resp) = client.get(&link).header("Cookie", &cookie).send().await else {
                return Ok(None);
            };
            let v: serde_json::Value = resp.json().await?;
            if v.json_field("ok").as_bool() == Some(true) {
                // Today's line, for active tokens only (revoked rows are not
                // printed; the hash and the token never leave the daemon).
                if let Some(arr) = v.json_field("result").as_array() {
                    for a in arr {
                        if a.json_field("revoked").is_null() {
                            stdout_println(format_args!(
                                "{} role={} machine={} project={} last_seen={}",
                                a.json_field("id").as_str().unwrap_or(""),
                                a.json_field("role").as_str().unwrap_or(""),
                                a.json_field("machine").as_str().unwrap_or(""),
                                a.json_field("project").as_str().unwrap_or(""),
                                a.json_field("last_seen").as_str().unwrap_or("never")
                            ));
                        }
                    }
                }
                Ok(Some(0))
            } else {
                let e = v.json_field("error");
                eprintln!(
                    "{} — {} Next: {}",
                    e.json_field("code").as_str().unwrap_or("error"),
                    e.json_field("rule").as_str().unwrap_or(""),
                    e.json_field("next").as_str().unwrap_or("")
                );
                Ok(Some(1))
            }
        }
        TokenOp::Rotate {
            role,
            machine,
            project,
        } => {
            let body = serde_json::json!({"role": role, "machine": machine, "project": project});
            let Ok(resp) =
                owner_post(&client, url, &cookie, "/v1/owner/tokens/rotate", &body).await
            else {
                return Ok(None);
            };
            let v: serde_json::Value = resp.json().await?;
            if v.json_field("ok").as_bool() == Some(true) {
                stdout_println(format_args!(
                    "token: {}",
                    v.json_field("result")
                        .json_field("token")
                        .as_str()
                        .unwrap_or("")
                ));
                stdout_println(format_args!(
                    "rotated {}/{} in project {}",
                    role,
                    machine,
                    v.json_field("result")
                        .json_field("project")
                        .as_str()
                        .unwrap_or("")
                ));
                Ok(Some(0))
            } else {
                let e = v.json_field("error");
                eprintln!(
                    "{} — {} Next: {}",
                    e.json_field("code").as_str().unwrap_or("error"),
                    e.json_field("rule").as_str().unwrap_or(""),
                    e.json_field("next").as_str().unwrap_or("")
                );
                Ok(Some(1))
            }
        }
    }
}

fn direct_token_catalog(
    project: &config::daemon::ProjectConfig,
    library: Option<&std::path::Path>,
) -> Result<config::domains::DomainsFile, Box<dyn std::error::Error>> {
    // Direct token commands also serve projects before their first daemon start.
    let path = hboard::config_dir_of(project).join("domains.yaml");
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(hboard::build_engine_config_with_library(project, library)?
            .board
            .domains),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(config::domains::DomainsFile::default())
        }
        Err(error) => Err(error.into()),
    }
}

/// S3: the direct database path — what `hboard token ...` did before the
/// daemon routes existed (B8 semantics), now sharing `hboard::tokens`.
#[expect(
    clippy::too_many_lines,
    reason = "create, revoke, list, and rotate share one database path"
)]
fn cmd_token_direct(op: &TokenOp) -> Result<i32, Box<dyn std::error::Error>> {
    let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))?;
    let projects = daemon_projects(&cfg);
    let now = engine::clock::format_epoch(real_clock().now_epoch());
    match op {
        TokenOp::Create {
            role,
            machine,
            project,
            domains,
        } => {
            let p = match project {
                Some(name) => projects
                    .iter()
                    .find(|p| &p.name == name)
                    .cloned()
                    .ok_or_else(|| format!("unknown_project '{name}': not in daemon.yaml"))?,
                None if projects.len() == 1 => projects
                    .first()
                    .cloned()
                    .ok_or("internal: project list was empty")?,
                None => {
                    return Err(
                        "project_required: pass --project <name> (daemon.yaml lists several)"
                            .into(),
                    )
                }
            };
            let catalog = direct_token_catalog(&p, cfg.roles_library.as_deref())?;
            let domains = hboard::tokens::resolve_domains(&catalog, domains.as_deref())
                .map_err(|e| format!("{}: {}", e.code(), e.message()))?;
            if let Some(parent) = std::path::Path::new(&p.db_path).parent() {
                std::fs::create_dir_all(parent)?;
            }
            let store = SqliteStore::open(&p.db_path)?;
            let (token, _) =
                hboard::tokens::create_token(&store, role, machine, &p.name, &now, &domains)
                    .map_err(|e| format!("{}: {}", e.code(), e.message()))?;
            stdout_println(format_args!("token: {token}"));
            stdout_println(format_args!("project: {}", p.name));
        }
        TokenOp::CreateIdentity {
            name,
            memberships,
            domains,
        } => {
            let mut scopes = std::collections::BTreeMap::new();
            for (project, role) in memberships {
                let p = projects
                    .iter()
                    .find(|p| &p.name == project)
                    .ok_or_else(|| format!("unknown_project '{project}'"))?;
                let board =
                    hboard::build_engine_config_with_library(p, cfg.roles_library.as_deref())?
                        .board;
                if role == "runner" || !board.roles.roles.contains_key(role) {
                    return Err(format!("unknown_role '{role}' in project '{project}'").into());
                }
                let scope = hboard::tokens::resolve_domains(&board.domains, domains.as_deref())
                    .map_err(|e| format!("{}: {}", e.code(), e.message()))?;
                scopes.insert(project.clone(), scope);
            }
            let _guard = identity_lock(&projects)?;
            let stores = open_identity_stores(&projects)?;
            let token = hboard::tokens::create_scoped_identity(
                &store_refs(&stores),
                name,
                memberships,
                &now,
                &scopes,
            )
            .map_err(|e| format!("{}: {}", e.code(), e.message()))?;
            print_identity_token(&token, memberships);
        }
        TokenOp::Revoke { role, machine } => {
            let _guard = identity_lock(&projects)?;
            let mut failures = Vec::new();
            let stores = projects
                .iter()
                .filter_map(|p| match SqliteStore::open(&p.db_path) {
                    Ok(store) => Some((p.name.as_str(), store)),
                    Err(e) => {
                        failures.push(format!("{}: {e}", p.name));
                        None
                    }
                })
                .collect::<Vec<_>>();
            if let Err(e) =
                hboard::tokens::revoke_across(&store_refs(&stores), role, machine, &now, None)
            {
                failures.push(e.message());
            }
            if !failures.is_empty() {
                return Err(failures.join(", ").into());
            }
            print_revoked(role, machine);
        }
        TokenOp::List { project } => {
            // B8: list never prints a secret — only id/role/machine/project/
            // last_seen. The token and its hash stay in the database.
            let mut any = false;
            for p in &projects {
                if let Some(name) = project {
                    if &p.name != name {
                        continue;
                    }
                }
                any = true;
                let store = SqliteStore::open(&p.db_path)?;
                for a in hboard::tokens::list_tokens(&store).map_err(|e| e.message())? {
                    stdout_println(format_args!(
                        "{} role={} machine={} project={} last_seen={}",
                        a.id,
                        a.role,
                        a.machine,
                        a.project,
                        a.last_seen_at.unwrap_or_else(|| "never".into())
                    ));
                }
            }
            if !any {
                return Err(format!(
                    "unknown_project '{}': not in daemon.yaml",
                    project.clone().unwrap_or_default()
                )
                .into());
            }
        }
        TokenOp::Rotate {
            role,
            machine,
            project,
        } => {
            let p = match project {
                Some(name) => projects
                    .iter()
                    .find(|p| &p.name == name)
                    .cloned()
                    .ok_or_else(|| format!("unknown_project '{name}': not in daemon.yaml"))?,
                None if projects.len() == 1 => projects
                    .first()
                    .cloned()
                    .ok_or("internal: project list was empty")?,
                None => {
                    return Err(
                        "project_required: pass --project <name> (daemon.yaml lists several)"
                            .into(),
                    )
                }
            };
            let catalog = direct_token_catalog(&p, cfg.roles_library.as_deref())?;
            if let Some(parent) = std::path::Path::new(&p.db_path).parent() {
                std::fs::create_dir_all(parent)?;
            }
            let store = SqliteStore::open(&p.db_path)?;
            let new_token = hboard::tokens::rotate_token(
                &store,
                role,
                machine,
                &p.name,
                &now,
                None,
                &catalog.default_domain,
            )
            .map_err(|e| format!("{}: {}", e.code(), e.message()))?;
            // Printed exactly once, after the commit.
            stdout_println(format_args!("token: {new_token}"));
            stdout_println(format_args!(
                "rotated {}/{} in project {}",
                role, machine, p.name
            ));
        }
    }
    Ok(0)
}

fn identity_lock(
    projects: &[config::daemon::ProjectConfig],
) -> Result<std::fs::File, Box<dyn std::error::Error>> {
    let first = projects.first().ok_or("no projects configured")?;
    if let Some(parent) = std::path::Path::new(&first.db_path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    hboard::tokens::lock_identities(&first.db_path).map_err(|e| e.message().into())
}

fn open_identity_stores(
    projects: &[config::daemon::ProjectConfig],
) -> Result<Vec<(&str, SqliteStore)>, Box<dyn std::error::Error>> {
    projects
        .iter()
        .map(|p| {
            if let Some(parent) = std::path::Path::new(&p.db_path)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
            {
                std::fs::create_dir_all(parent)?;
            }
            Ok((p.name.as_str(), SqliteStore::open(&p.db_path)?))
        })
        .collect()
}

fn store_refs<'a>(stores: &'a [(&'a str, SqliteStore)]) -> Vec<(&'a str, &'a dyn Store)> {
    stores
        .iter()
        .map(|(name, store)| -> (&str, &dyn Store) { (*name, store) })
        .collect()
}

fn print_identity_token(token: &str, memberships: &hboard::tokens::Memberships) {
    stdout_println(format_args!("token: {token}"));
    for (project, role) in memberships {
        stdout_println(format_args!("project: {project} role: {role}"));
    }
}

fn print_revoked(role: &str, machine: &str) {
    if role.is_empty() {
        stdout_println(format_args!("revoked {machine}"));
    } else {
        stdout_println(format_args!("revoked {role}/{machine}"));
    }
}

fn cmd_grants(
    role: &str,
    harness: &str,
    out: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let roles_path = hboard::first_run::absolute_config_file(&hboard_dir(), "roles.yaml");
    let roles = config::workflows::BoardConfig::load(&hboard_dir())?.roles;
    let r = roles
        .roles
        .get(role)
        .ok_or_else(|| format!("unknown role '{role}' in {}", roles_path.display()))?;
    let text = match harness {
        "claude-code" => serde_json::to_string_pretty(&hboard::grants::grants_claude_code(r))?,
        "codex" => hboard::grants::grants_codex(r, role),
        other => return Err(format!("unsupported harness '{other}'").into()),
    };
    match out {
        Some(path) => std::fs::write(path, &text)?,
        None => stdout_println(format_args!("{text}")),
    }
    Ok(())
}

fn cmd_mcp_config(harness: &str) -> Result<(), Box<dyn std::error::Error>> {
    match harness {
        // .mcp.json for Claude Code: JSON, token only via the environment.
        "claude-code" => {
            stdout_println(format_args!(
                "{}",
                serde_json::to_string_pretty(&hboard::grants::mcp_json_claude_code())?
            ));
        }
        // C11: Codex wants TOML, not JSON. Role limits live in `hboard grants`.
        "codex" => {
            stdout_println(format_args!(
                "# Starts the hboard MCP shim. Guardrail, not a security boundary."
            ));
            stdout_println(format_args!(
                "# Role limits are written by hboard grants and hboard enroll."
            ));
            stdout_println(format_args!("[mcp_servers.hboard]"));
            stdout_println(format_args!("command = \"hboard\""));
            stdout_println(format_args!("args = [\"mcp\"]"));
            stdout_println(format_args!(
                "env_vars = [\"HBOARD_TOKEN\", \"HBOARD_URL\", \"HBOARD_PROJECT\"]"
            ));
        }
        other => return Err(format!("unsupported harness '{other}'").into()),
    }
    Ok(())
}

/// Arguments of `hboard file` (C11), bundled to stay under the argument limit.
struct FileArgs {
    title: String,
    criterion: String,
    kind: String,
    workflow: String,
    cited: String,
    source: String,
    project: Option<String>,
    url: Option<String>,
}

/// C11: `hboard file` — file one item through the running daemon's
/// POST /v1/records with the UI secret from ~/.hboard/ui-secret (read-only;
/// the secret is never printed or written anywhere).
async fn cmd_file(f: FileArgs) -> Result<(), Box<dyn std::error::Error>> {
    let FileArgs {
        title,
        criterion,
        kind,
        workflow,
        cited,
        source,
        project,
        url,
    } = f;
    let title = title.as_str();
    let criterion = criterion.as_str();
    let kind = kind.as_str();
    let workflow = workflow.as_str();
    let cited = cited.as_str();
    let source = source.as_str();
    let project = project.as_deref();
    let url = url.as_deref();
    let secret_path = home_dir().join(".hboard/ui-secret");
    if !secret_path.exists() {
        return Err(format!(
            "{} not found; start the daemon once or log in to the web UI first",
            secret_path.display()
        )
        .into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&secret_path)?.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(format!(
                "{} is readable by group/others (mode {:o}). Fix with: chmod 600 {}",
                secret_path.display(),
                mode,
                secret_path.display()
            )
            .into());
        }
    }
    let secret = std::fs::read_to_string(&secret_path)?.trim().to_string();
    // S2: shared resolution order (--url, HBOARD_URL, daemon.addr, listen, default).
    let base = hboard::up::resolve_url(url)?;
    // W8-2: documented exit 2 when no daemon answers (F-002).
    if !hboard::up::url_answers(&base) {
        exit_no_daemon(&base);
    }
    let mut link = format!("{base}/v1/records");
    if let Some(p) = project {
        link.push_str("?project=");
        link.push_str(p);
    }
    let body = serde_json::json!({
        "kind": kind,
        "title": title,
        "criterion": criterion,
        "workflow": workflow,
        "cited": cited,
        "source": source,
    });
    let client = reqwest::Client::new();
    let resp = match client
        .post(&link)
        .header("Cookie", format!("hboard_ui={secret}"))
        .json(&body)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => exit_no_daemon_err(&base, &e),
    };
    let v: serde_json::Value = resp.json().await?;
    if v.json_field("ok").as_bool() == Some(true) {
        let r = v.json_field("result");
        stdout_println(format_args!(
            "record: {}",
            r.json_field("record_id").as_str().unwrap_or("")
        ));
        stdout_println(format_args!(
            "run: {}",
            r.json_field("run_id").as_str().unwrap_or("")
        ));
        stdout_println(format_args!(
            "step: {}",
            r.json_field("step_id").as_str().unwrap_or("")
        ));
        if let Some(item) = r.json_field("record_id").as_str() {
            stdout_println(format_args!("open: {base}/app/board?item={item}"));
        }
        Ok(())
    } else {
        let e = v.json_field("error");
        Err(format!(
            "{} — {} Next: {}",
            e.json_field("code").as_str().unwrap_or("error"),
            e.json_field("rule").as_str().unwrap_or(""),
            e.json_field("next").as_str().unwrap_or("")
        )
        .into())
    }
}

/// B5: hboard status [--json] [--url URL]. Reads the owner-only /v1/status
/// with the UI secret from ~/.hboard/ui-secret as the cookie. Exit 0 when
/// healthy, 2 when the daemon is unreachable (with one line saying how to
/// start it).
#[expect(
    clippy::too_many_lines,
    reason = "status prints one block per project from a single payload"
)]
async fn cmd_status(json: bool, url: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    // S2: shared resolution order (--url, HBOARD_URL, daemon.addr, listen, default).
    let url = hboard::up::resolve_url(url)?;
    let secret_path = home_dir().join(".hboard/ui-secret");
    let secret = std::fs::read_to_string(&secret_path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            eprintln!(
                "{}",
                hboard::report::line(
                    ".hboard/ui-secret",
                    "E-CLI-003",
                    "daemon has never been started",
                    "run hboard up",
                )
            );
            std::process::exit(2);
        }
        hboard::report::path_failure(
            &secret_path.display().to_string(),
            &e,
            "start the daemon once to create it",
        )
    })?;
    let client = reqwest::Client::new();
    let resp = match client
        .get(format!("{url}/v1/status"))
        .header(
            reqwest::header::COOKIE,
            format!("hboard_ui={}", secret.trim()),
        )
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!(
                "{}",
                hboard::report::line(
                    &url,
                    "E-CLI-001",
                    &format!("daemon unreachable at {url} ({e})"),
                    "run hboard up",
                )
            );
            std::process::exit(2);
        }
    };
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        eprintln!("unauthorized: the UI secret in ~/.hboard/ui-secret does not match this daemon");
        std::process::exit(1);
    }
    let v: serde_json::Value = resp.json().await?;
    if v.json_field("ok").as_bool() == Some(true) {
        let remote_version = v.json_field("version").as_str().unwrap_or("");
        let remote_commit = v.json_field("commit").as_str().unwrap_or("");
        if hboard::first_run::daemon_is_stale(remote_version, remote_commit) {
            eprintln!(
                "{}",
                hboard::first_run::stale_line(remote_version, remote_commit)
            );
        }
    }
    if json {
        stdout_println(format_args!("{}", serde_json::to_string_pretty(&v)?));
        return Ok(());
    }
    let up = v.json_field("uptime_secs").as_i64().unwrap_or(0);
    stdout_println(format_args!(
        "hboard {} — up {}, started {}, last sweeper {}",
        v.json_field("version").as_str().unwrap_or("?"),
        hboard::doctor::uptime_phrase(up),
        v.json_field("started_at").as_str().unwrap_or("?"),
        v.json_field("last_sweep_at").as_str().unwrap_or("never"),
    ));
    if let Some(source) = v.json_field("app").json_field("source").as_str() {
        let embedded = v
            .json_field("app")
            .json_field("embedded_source")
            .as_str()
            .unwrap_or(if source == "dir" { "unknown" } else { source });
        if source != embedded {
            stdout_println(format_args!("app.source: {source}"));
        }
        stdout_println(format_args!(
            "{}",
            hboard::doctor::embedded_app_check(embedded).line()
        ));
    }
    for p in v
        .json_field("projects")
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        stdout_println(format_args!(
            "project {}",
            p.json_field("name").as_str().unwrap_or("?")
        ));
        let recs = p
            .json_field("records")
            .as_object()
            .cloned()
            .unwrap_or_default();
        if recs.is_empty() {
            stdout_println(format_args!("  records: none"));
        } else {
            let parts: Vec<String> = recs
                .iter()
                .map(|(k, n)| format!("{}={}", k, n.as_i64().unwrap_or(0)))
                .collect();
            stdout_println(format_args!("  records: {}", parts.join(" ")));
        }
        stdout_println(format_args!(
            "  open approvals: {}",
            p.json_field("open_approvals").as_i64().unwrap_or(0)
        ));
        for h in p
            .json_field("holds")
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            stdout_println(format_args!(
                "  hold: {} — {} (by {}, since {})",
                h.json_field("target").as_str().unwrap_or("?"),
                h.json_field("reason").as_str().unwrap_or("?"),
                h.json_field("who").as_str().unwrap_or("?"),
                h.json_field("since").as_str().unwrap_or("?"),
            ));
        }
        for l in p
            .json_field("leases")
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            stdout_println(format_args!(
                "  lease: {} holder {} expires {} (age {}s)",
                l.json_field("step_id").as_str().unwrap_or("?"),
                l.json_field("holder").as_str().unwrap_or("?"),
                l.json_field("expires_at").as_str().unwrap_or("?"),
                l.json_field("age_secs").as_i64().unwrap_or(0),
            ));
        }
        stdout_println(format_args!(
            "  db: {} bytes, schema {}",
            p.json_field("db_bytes").as_i64().unwrap_or(0),
            p.json_field("schema_version").as_i64().unwrap_or(0),
        ));
    }
    Ok(())
}

/// S5: `hboard pair` — mint a pairing code on the running daemon (the CLI
/// runs on the daemon host, so the file secret in the cookie is accepted)
/// and print the link to open on the other device, plus a QR when possible.
/// The code is shown once and never written to a file.
async fn cmd_pair(
    label: Option<String>,
    qr: bool,
    no_qr: bool,
    url: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let resolved = hboard::up::resolve_url(url)?;
    if !hboard::up::url_answers(&resolved) {
        exit_no_daemon(&resolved);
    }
    let secret = read_ui_secret()?;
    let client = reqwest::Client::new();
    let resp = match owner_post(
        &client,
        &resolved,
        &format!("hboard_ui={secret}"),
        "/v1/owner/pair-codes",
        &serde_json::json!({ "label": label.unwrap_or_else(|| "device".to_string()) }),
    )
    .await
    {
        Ok(r) => r,
        Err(e) => exit_no_daemon_err(&resolved, &e),
    };
    if resp.status() != reqwest::StatusCode::OK {
        eprintln!(
            "daemon refused to mint a pairing code: HTTP {}",
            resp.status()
        );
        std::process::exit(1);
    }
    let v: serde_json::Value = resp.json().await?;
    let code = v
        .json_field("code")
        .as_str()
        .ok_or("daemon answer without a code")?
        .to_string();
    // The link host prefers public_url (the address the other device can
    // reach), else the resolved daemon URL.
    let base = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))
        .ok()
        .and_then(|c| c.public_url)
        .unwrap_or_else(|| resolved.clone());
    let link = format!("{}/pair?code={}", base.trim_end_matches('/'), code);
    stdout_println(format_args!("open on the other device: {link}"));
    stdout_println(format_args!(
        "the link is valid for 5 minutes and works once"
    ));
    // QR: explicit --qr, or a terminal without --no-qr.
    let want_qr = qr || (!no_qr && std::io::IsTerminal::is_terminal(&std::io::stdout()));
    if want_qr {
        match render_qr(&link) {
            Some(out) => stdout_print(format_args!("{out}")),
            None => eprintln!(
                "qrencode not available; install it with `brew install qrencode` (macOS) or `apt install qrencode` (Debian/Ubuntu). The link above is the pairing link."
            ),
        }
    }
    Ok(())
}

/// S5: run `qrencode -t ANSIUTF8 -o -` with the link on stdin — the link
/// never appears in argv, so it never lands in a process list (DN-26).
/// Returns None when qrencode is absent or fails.
fn render_qr(link: &str) -> Option<String> {
    use std::io::Write as _;
    let mut child = std::process::Command::new("qrencode")
        .args(["-t", "ANSIUTF8", "-o", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(link.as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    if out.status.success() && !out.stdout.is_empty() {
        String::from_utf8(out.stdout).ok()
    } else {
        None
    }
}

/// S5: `hboard devices list|revoke <target>` — a client of the daemon's
/// owner routes, UI secret as cookie. `list` never prints a secret.
#[expect(
    clippy::too_many_lines,
    reason = "list/revoke prints one line per device from a single payload"
)]
async fn cmd_devices(
    action: DevicesAction,
    url: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let resolved = hboard::up::resolve_url(url)?;
    if !hboard::up::url_answers(&resolved) {
        exit_no_daemon(&resolved);
    }
    let secret = read_ui_secret()?;
    let cookie = format!("hboard_ui={secret}");
    let client = reqwest::Client::new();
    let resp = match client
        .get(format!("{resolved}/v1/owner/devices"))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => exit_no_daemon_err(&resolved, &e),
    };
    if resp.status() != reqwest::StatusCode::OK {
        eprintln!("daemon refused the device list: HTTP {}", resp.status());
        std::process::exit(1);
    }
    let v: serde_json::Value = resp.json().await?;
    let devices: Vec<serde_json::Value> = v
        .json_field("result")
        .as_array()
        .cloned()
        .unwrap_or_default();
    match action {
        DevicesAction::List => {
            if devices.is_empty() {
                stdout_println(format_args!("no paired devices"));
            }
            for d in &devices {
                let state = match d.json_field("revoked").as_str() {
                    Some(at) => format!("revoked {at}"),
                    None => "active".to_string(),
                };
                stdout_println(format_args!(
                    "{}  {}  created {}  last seen {}  {}",
                    d.json_field("id").as_str().unwrap_or("?"),
                    d.json_field("label").as_str().unwrap_or("?"),
                    d.json_field("created").as_str().unwrap_or("?"),
                    d.json_field("last_seen").as_str().unwrap_or("-"),
                    state,
                ));
            }
        }
        DevicesAction::Revoke { target } => {
            // Exact id wins; otherwise a unique id prefix is accepted.
            let exact = devices
                .iter()
                .find(|d| d.json_field("id").as_str() == Some(target.as_str()));
            let id = if let Some(d) = exact {
                d.json_field("id").as_str().unwrap_or("?").to_string()
            } else {
                let prefix: Vec<&serde_json::Value> = devices
                    .iter()
                    .filter(|d| {
                        d.json_field("id")
                            .as_str()
                            .is_some_and(|i| i.starts_with(&target))
                    })
                    .collect();
                match prefix.len() {
                    1 => prefix
                        .first()
                        .copied()
                        .unwrap_or(&JSON_NULL)
                        .json_field("id")
                        .as_str()
                        .unwrap_or("?")
                        .to_string(),
                    0 => {
                        eprintln!("no device matches '{target}'");
                        std::process::exit(1);
                    }
                    _ => {
                        eprintln!(
                            "'{target}' is ambiguous ({} devices match); use the full id",
                            prefix.len()
                        );
                        std::process::exit(1);
                    }
                }
            };
            let resp = owner_post(
                &client,
                &resolved,
                &cookie,
                &format!("/v1/owner/devices/{id}/revoke"),
                &serde_json::json!({}),
            )
            .await
            .map_err(|e| format!("daemon unreachable at {resolved}: {e}"))?;
            if resp.status() != reqwest::StatusCode::OK {
                eprintln!("daemon refused the revoke: HTTP {}", resp.status());
                std::process::exit(1);
            }
            stdout_println(format_args!("revoked {id}; its next request is refused"));
        }
    }
    Ok(())
}

/// The projects the daemon hosts: daemon.yaml's projects, or the single
/// default project when the file lists none.
fn daemon_projects(cfg: &config::DaemonConfig) -> Vec<config::daemon::ProjectConfig> {
    if cfg.projects.is_empty() {
        vec![config::daemon::ProjectConfig {
            name: "default".into(),
            repo_path: ".".into(),
            git_remote: None,
            trunk: "main".into(),
            adapter: "sqlite".into(),
            db_path: format!("{}/.hboard/default/board.db", home_dir().display()),
            config_dir: None,
            content: std::collections::BTreeMap::new(),
            canon: hboard_core::config::daemon::CanonConfig::default(),
            inherits: Vec::new(),
        }]
    } else {
        cfg.projects.clone()
    }
}

fn sweep_project_content(store: &SqliteStore, now: i64) {
    use hboard_core::store::content::ContentStore;
    let route = |name: &str| -> Option<&dyn ContentStore> {
        if name == "sqlite" {
            Some(store)
        } else {
            None
        }
    };
    if let Err(error) = store.sweep_content(now, route) {
        hlog!(
            Warn,
            "content_sweep",
            serde_json::json!({ "err": error.to_string() })
        );
    }
    if let Err(error) = store.reconcile_with(now, route) {
        hlog!(
            Warn,
            "content_drift",
            serde_json::json!({ "err": error.to_string() })
        );
    }
}

async fn bind_listener(
    listen: &str,
) -> Result<tokio::net::TcpListener, Box<dyn std::error::Error>> {
    bind_with(listen, || tokio::net::TcpListener::bind(listen)).await
}

async fn bind_with<T, F, Fut>(listen: &str, bind: F) -> Result<T, Box<dyn std::error::Error>>
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = std::io::Result<T>>,
{
    use std::io::ErrorKind::AddrInUse;

    let error = match bind().await {
        Ok(listener) => return Ok(listener),
        Err(error) => error,
    };
    if error.kind() != AddrInUse || hboard::report::is_port_zero(listen) {
        return Err(hboard::report::listen_failure(listen, &error).into());
    }
    let error = match bind().await {
        Ok(listener) => return Ok(listener),
        Err(error) => error,
    };
    let probe = if error.kind() == AddrInUse {
        probe_listener(listen, Duration::from_millis(500)).await
    } else {
        None
    };
    Err(in_use_error(listen, &error, probe))
}

fn in_use_error(
    listen: &str,
    error: &std::io::Error,
    probe: Option<bool>,
) -> Box<dyn std::error::Error> {
    if error.kind() == std::io::ErrorKind::AddrInUse && probe == Some(false) {
        hboard::report::listen_unavailable(listen).into()
    } else {
        hboard::report::listen_failure(listen, error).into()
    }
}

fn probe_target(listen: &str) -> Option<std::net::SocketAddr> {
    let addr = listen.parse::<std::net::SocketAddr>().ok()?;
    (!addr.ip().to_canonical().is_unspecified()).then_some(addr)
}

fn probe_outcome(result: Option<std::io::Result<()>>) -> Option<bool> {
    match result {
        Some(Ok(())) => Some(true),
        Some(Err(error)) if error.kind() == std::io::ErrorKind::ConnectionRefused => Some(false),
        _ => None,
    }
}

async fn probe_listener(listen: &str, limit: Duration) -> Option<bool> {
    let addr = probe_target(listen)?;
    probe_outcome(
        tokio::time::timeout(limit, tokio::net::TcpStream::connect(addr))
            .await
            .ok()
            .map(|r| r.map(drop)),
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "startup, the sweeper, and shutdown share the daemon's process state"
)]
async fn run_daemon(
    check: bool,
    announce: Option<tokio::sync::oneshot::Sender<String>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let daemon_path = home_dir().join(".hboard/daemon.yaml");
    let cfg = config::DaemonConfig::load(&daemon_path)?;
    let projects = daemon_projects(&cfg);
    if let Err(e) = config_preflight::check(&cfg, &projects, true) {
        eprintln!("{}: {e}", daemon_path.display());
        std::process::exit(2);
    }
    let daemon_text = std::fs::read_to_string(&daemon_path).unwrap_or_default();
    let routing = config::routing::validate_routing(
        &daemon_path.display().to_string(),
        &daemon_text,
        &cfg,
        &config::routing::AdapterCatalog::builtin(),
    );
    if !routing.is_empty() {
        for problem in routing {
            eprintln!("{}:{}: {}", problem.file, problem.line, problem.message);
        }
        std::process::exit(2);
    }
    let file_config = cfg;
    let mut cfg = file_config.clone();
    match hboard_sqlite::settings::read_saved_overrides(&home_dir().join(".hboard")) {
        Ok(overrides) => {
            for key in &config::daemon::TIMING_KEYS {
                if let Some(&value) = overrides.get(key.name) {
                    (key.write)(&mut cfg, value);
                }
            }
        }
        Err(_) => eprintln!("settings.db could not be read; using daemon.yaml timing values"),
    }
    let lease = LeaseConfig {
        lease_build_secs: cfg.lease_build_minutes * 60,
        lease_review_secs: cfg.lease_review_minutes * 60,
        inactivity_secs: cfg.inactivity_minutes * 60,
        max_leased_per_harness: cfg.max_leased_per_harness,
        approval_reminder_hours: cfg.approval_reminder_hours,
    };
    // C3: each engine is built from its project's .hboard/ (D1).
    if check {
        for p in &projects {
            if let Err(e) =
                hboard::build_engine_config_with_library(p, cfg.roles_library.as_deref())
            {
                eprint!("{e}");
                std::process::exit(2);
            }
        }
        for line in hboard::first_run::project_report_lines(&cfg) {
            stdout_println(format_args!("{line}"));
        }
        stdout_println(format_args!("ok"));
        return Ok(());
    }
    with_start_file(|_| Ok(()))?;
    let listener = bind_listener(&cfg.listen)
        .await
        .inspect_err(|error| note_start_error(&error.to_string()))?;
    let clock = real_clock();
    // C8: one store + one engine per project. H3: one lock file per database,
    // held for the daemon's lifetime; a second daemon on the same database
    // exits 3 naming the holder.
    let mut engines: Vec<Engine> = vec![];
    let mut stores: Vec<Arc<SqliteStore>> = vec![];
    let mut locks: Vec<std::fs::File> = vec![];
    for project_cfg in &projects {
        let db_path = hboard::domain_templates::resolve_board_and_db(
            std::path::Path::new(&project_cfg.repo_path),
            project_cfg.config_dir.as_deref(),
            &project_cfg.db_path,
        )?
        .database;
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                hboard::report::path_failure(
                    &parent.display().to_string(),
                    &error,
                    "create the parent directory",
                )
            })?;
        }
        let lock_path = format!("{}.lock", db_path.display());
        let lock_file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)?;
        if let Ok(()) = lock_file.try_lock() {
            use std::io::Write as _;
            let mut f = lock_file;
            f.set_len(0)?;
            writeln!(f, "{}", std::process::id())?;
            f.sync_all()?;
            locks.push(f);
        } else {
            let holder = std::fs::read_to_string(&lock_path).unwrap_or_default();
            let holder = holder.trim();
            let message = format!(
                "database {} is locked by pid {} ({}); refusing to start a second daemon",
                db_path.display(),
                holder,
                lock_path
            );
            note_start_error(&message);
            eprintln!("{message}");
            std::process::exit(3);
        }
        let db_string = db_path.to_string_lossy();
        let store = match SqliteStore::open(&db_string) {
            Ok(store) => Arc::new(store),
            Err(error)
                if projects.iter().any(|project| {
                    project
                        .inherits
                        .iter()
                        .any(|rule| rule.from == project_cfg.name)
                }) =>
            {
                hlog!(
                    Warn,
                    "inheritance_source_unreadable",
                    serde_json::json!({
                        "project": project_cfg.name, "error": error.to_string(),
                    })
                );
                continue;
            }
            Err(error) => {
                return Err(hboard::report::path_failure(
                    &project_cfg.db_path,
                    &error,
                    "check the database path",
                )
                .into())
            }
        };
        // W4-2: one log line when this start wrote a pre-migration backup copy.
        if let Some(bak) = store.pre_migration_backup() {
            hlog!(
                Info,
                "pre_migration_backup",
                serde_json::json!({ "path": bak.display().to_string() })
            );
        }
        stores.push(Arc::clone(&store));
        let engine = match hboard::build_engine_config_with_library(
            project_cfg,
            cfg.roles_library.as_deref(),
        ) {
            Ok(mut config) => {
                store.assign_legacy_domains(
                    &project_cfg.name,
                    &config.board.domains.default_domain,
                )?;
                // H2: the daemon config's [limits] apply to every engine.
                config.limits = cfg.limits.clone();
                config.lease = lease.clone();
                engine::Engine::new(store, Arc::clone(&clock), config)
            }
            Err(e) => {
                eprint!("{e}");
                std::process::exit(2);
            }
        };
        // C4: create schedule rows for schedule-triggered workflows at start.
        if let Ok(r) = engine.ensure_schedules() {
            hlog!(
                Info,
                "ensure_schedules",
                serde_json::json!({ "project": project_cfg.name, "result": r })
            );
        }
        engines.push(engine);
    }

    let hosted_stores = engines
        .iter()
        .map(|engine| (engine.config.project.clone(), Arc::clone(&engine.store)))
        .collect();
    let engines: Vec<_> = engines
        .into_iter()
        .map(|mut engine| {
            if let Some(project) = projects
                .iter()
                .find(|project| project.name == engine.config.project)
            {
                engine.configure_inheritance(&project.inherits, &hosted_stores);
            }
            Arc::new(engine)
        })
        .collect();

    // WO-37: close presence for sessions a stopped daemon cannot vouch for, and prune.
    for engine in &engines {
        if let Err(error) = engine.telemetry_startup() {
            hlog!(
                Warn,
                "telemetry_startup",
                serde_json::json!({ "project": engine.config.project, "err": error.to_string() })
            );
        }
    }

    let projects: Vec<_> = projects
        .into_iter()
        .filter(|project| hosted_stores.contains_key(&project.name))
        .collect();

    // Sweeper task: tick every engine every minute. H3: the shutdown path
    // waits until no sweep is in progress. B5: last_sweep feeds /v1/status.
    let sweeping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let last_sweep = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0));
    let sweeper_engines = engines.clone();
    let sweeper_engines_for_flush = engines.clone();
    let sweeper_stores = stores.clone();
    let sweeper_projects: Vec<(String, String)> = projects
        .iter()
        .map(|project| (project.name.clone(), project.db_path.clone()))
        .collect();
    let sweeper_backup = cfg.backup.clone();
    let sweeper_token_store = cfg.token_store.clone();
    let sweeper_home = home_dir();
    let sweeper_flag = Arc::clone(&sweeping);
    let sweeper_last = Arc::clone(&last_sweep);
    let sweeper_clock = Arc::clone(&clock);
    let sweep_every = cfg.sweep_interval_secs.max(1);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(sweep_every));
        loop {
            interval.tick().await;
            sweeper_flag.store(true, std::sync::atomic::Ordering::SeqCst);
            for e in &sweeper_engines {
                if let Ok(r) = e.tick() {
                    hlog!(
                        Info,
                        "sweeper",
                        serde_json::json!({ "project": e.config.project, "result": r })
                    );
                }
            }
            let now = sweeper_clock.now_epoch();
            for store in &sweeper_stores {
                sweep_project_content(store, now);
            }
            let project_dbs: Vec<hboard::mirror::ProjectDb> = sweeper_projects
                .iter()
                .map(|(name, db_path)| hboard::mirror::ProjectDb {
                    name: name.clone(),
                    db_path: db_path.clone(),
                })
                .collect();
            let data_dir = sweeper_home.join(".hboard");
            let request = hboard::mirror::MirrorRequest {
                data_dir: &data_dir,
                home: &sweeper_home,
                projects: &project_dbs,
                backup: &sweeper_backup,
                token_store: &sweeper_token_store,
                now,
            };
            if let Err(error) = hboard::mirror::on_sweep(&request) {
                hlog!(Warn, "mirror_sweep", serde_json::json!({ "err": error }));
            }
            sweeper_last.store(now, std::sync::atomic::Ordering::SeqCst);
            sweeper_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        }
    });

    let ui_secret = load_or_create_ui_secret()?;
    // S5: device sessions live in ~/.hboard/devices.db (mode 600, only token
    // hashes stored). The in-memory active set is rebuilt here so a revoked
    // device is refused on its very next call after a restart.
    let home = home_dir();
    let devices_path = home.join(".hboard").join("devices.db");
    let devices_db = match hboard_sqlite::devices::DevicesDb::open(&devices_path.to_string_lossy())
    {
        Ok(d) => d,
        Err(e) => {
            return Err(format!("cannot open devices db {}: {e}", devices_path.display()).into())
        }
    };
    let active_devices = std::sync::Arc::new(std::sync::Mutex::new(
        api::server::load_active_devices(&devices_db),
    ));
    let device_idle_secs = cfg.device_idle_days.saturating_mul(86_400);
    // S1: resolve the /app/ bundle (HBOARD_APP_DIR must contain an index.html,
    // else E-CFG-041 and the daemon refuses to start before binding anything).
    let (app_info, app_dir) = hboard::app::startup_app()?;
    let default = engines
        .first()
        .map(Arc::clone)
        .ok_or("daemon has no project engine")?;
    // F3: create the signal streams BEFORE binding and before the
    // "listening on" line. tokio registers the process handler when the
    // stream is created, not when it is first polled; creating them here
    // means a SIGTERM arriving between the "listening on" line and the
    // first poll of the shutdown future still drains (exit 0) instead of
    // killing the process with the default action (signal 15).
    let mut sigterm = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        Ok(s) => Some(s),
        Err(e) => {
            hlog!(
                Warn,
                "sigterm_handler_unavailable",
                serde_json::json!({ "err": e.to_string() })
            );
            None
        }
    };
    let mut sigint = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
    {
        Ok(s) => Some(s),
        Err(e) => {
            hlog!(
                Warn,
                "sigint_handler_unavailable",
                serde_json::json!({ "err": e.to_string() })
            );
            None
        }
    };
    // Bound before schedules and the sweeper. H8 matches the bound address.
    let addr = listener.local_addr()?;
    let stopping = hboard::work_wait::new_stopping();
    let work_wake = hboard::work_wait::new_wake();
    let shutdown_stopping = Arc::clone(&stopping);
    let shutdown_wake = Arc::clone(&work_wake);
    let state = Arc::new(api::ApiState {
        engine: default,
        engines,
        clock,
        ui_secret,
        rate: std::sync::Mutex::new(std::collections::HashMap::new()),
        decide_seq: std::sync::atomic::AtomicU64::new(0),
        started_at: hboard_core::engine::clock::real_clock().now_epoch(),
        last_sweep,
        db_paths: projects
            .iter()
            .map(|p| (p.name.clone(), p.db_path.clone()))
            .collect(),
        own_addr: addr.to_string(),
        listen_all_interfaces: cfg.listen_all_interfaces,
        settings_paths: api::SettingsPaths::new(&home.join(".hboard"), &projects)
            .with_running_config(&cfg),
        app: app_info,
        app_dir,
        public_url: cfg.public_url.clone(),
        login_attempts: api::server::LoginLimiter::default(),
        devices: std::sync::Arc::new(devices_db),
        active_devices,
        device_idle_secs,
        daemon_config: file_config,
        work_wake,
        runner_waits: tokio::sync::Semaphore::new(32),
        runner_metadata: hboard::api::RunnerMetadata::default(),
        stopping,
    });
    let app = api::server::router(state);
    let names: Vec<String> = projects.iter().map(|p| p.name.clone()).collect();
    // Discovery file with the real address (mode 600, one line); removed
    // on graceful exit. A stale file is only trusted after it answers.
    let home = home_dir();
    if let Err(e) = hboard::up::write_daemon_addr(&home, &addr.to_string()) {
        hlog!(
            Warn,
            "daemon_addr_unwritable",
            serde_json::json!({ "err": e.to_string() })
        );
    }
    if let Some(tx) = announce {
        let _ = tx.send(addr.to_string());
    } else {
        use std::io::Write as _;
        stdout_println(format_args!("listening on {addr}"));
        std::io::stdout().flush()?;
        note_start(&format!("listening on {addr}"))?;
    }
    hlog!(
        Info,
        "listening",
        serde_json::json!({ "addr": addr.to_string(), "projects": names.join(", ") })
    );
    // H3: graceful shutdown on SIGTERM/SIGINT — stop accepting, finish
    // in-flight requests, let the current sweep finish, checkpoint every
    // database, release the locks, exit 0. F3: the streams were created
    // above, before "listening on" was printed, so the handlers are already
    // registered when this future is first polled.
    let shutdown = async move {
        tokio::select! {
            () = async {
                match &mut sigterm {
                    Some(s) => { s.recv().await; }
                    None => std::future::pending::<()>().await,
                }
            } => {}
            () = async {
                match &mut sigint {
                    Some(s) => { s.recv().await; }
                    None => std::future::pending::<()>().await,
                }
            } => {}
        }
        shutdown_stopping.store(true, std::sync::atomic::Ordering::SeqCst);
        shutdown_wake.notify_waiters();
    };
    // S4 + DN-42: the accept loop inserts ConnectInfo from the accepted
    // socket, and turns on HTTP/1 half-close so a client that shuts its
    // write half still receives the response.
    api::serve(listener, app, shutdown).await?;
    hlog!(
        Info,
        "shutdown",
        serde_json::json!({ "msg": "signal received, draining" })
    );
    let grace = std::time::Duration::from_secs(
        u64::try_from(cfg.shutdown_grace_seconds.max(0)).unwrap_or(0),
    );
    let deadline = std::time::Instant::now() + grace;
    while sweeping.load(std::sync::atomic::Ordering::SeqCst) && std::time::Instant::now() < deadline
    {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    // WO-37: write the call counts still held in memory before the checkpoint.
    for e in &sweeper_engines_for_flush {
        let _ = e.flush_usage();
    }
    for s in &stores {
        let _ = s.checkpoint_truncate();
    }
    drop(locks);
    // S2: graceful exit removes the discovery file.
    hboard::up::remove_daemon_addr(&home);
    hlog!(
        Info,
        "shutdown",
        serde_json::json!({ "msg": "checkpointed, locks released, exiting 0" })
    );
    Ok(())
}

fn load_or_create_ui_secret() -> Result<String, Box<dyn std::error::Error>> {
    let path = home_dir().join(".hboard/ui-secret");
    if path.exists() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path)?.permissions().mode();
            if mode & 0o077 != 0 {
                return Err(format!(
                    "{} is readable by group/others (mode {:o}). Fix with: chmod 600 {}",
                    path.display(),
                    mode,
                    path.display()
                )
                .into());
            }
        }
        Ok(std::fs::read_to_string(&path)?.trim().to_string())
    } else {
        std::fs::create_dir_all(path.parent().ok_or("no parent dir")?)?;
        let secret = hex::encode(rand::random::<[u8; 32]>());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&path, format!("{secret}\n"))?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
        #[cfg(not(unix))]
        std::fs::write(&path, format!("{}\n", secret))?;
        Ok(secret)
    }
}

#[cfg(test)]
mod readiness_tests {
    use super::scan_new_listening;
    use std::io::{Error, ErrorKind};

    #[test]
    fn new_log_lines_returns_the_tail_when_the_log_is_shorter_than_the_offset() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("hboard-short-log-{}-{nanos}", std::process::id()));
        std::fs::write(&path, "first\nsecond\nthird\n").unwrap();
        let lines = super::new_log_lines(&path, 100, 2);
        std::fs::remove_file(path).unwrap();
        assert_eq!(lines, "second\nthird");
    }

    fn bind_script(listen: &'static str, script: Vec<std::io::Result<u8>>) -> Result<u8, String> {
        let script = std::sync::Mutex::new(script.into_iter());
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(super::bind_with(listen, || {
                let next = script.lock().unwrap().next().unwrap();
                async move { next }
            }))
            .map_err(|error| error.to_string())
    }

    #[test]
    fn an_immediate_rebind_can_succeed() {
        let in_use = Error::from(ErrorKind::AddrInUse);
        assert_eq!(bind_script("127.0.0.1:1", vec![Err(in_use), Ok(7)]), Ok(7));
    }

    #[test]
    fn another_error_on_rebind_is_reported_as_itself() {
        let in_use = Error::from(ErrorKind::AddrInUse);
        let denied = Error::from(ErrorKind::PermissionDenied);
        let text = bind_script("127.0.0.1:1", vec![Err(in_use), Err(denied)]).unwrap_err();
        assert!(text.contains("E-RUN-039"), "{text}");
        assert!(!text.contains("already in use"), "{text}");
    }

    #[test]
    fn second_bind_uses_the_injected_probe() {
        let addr_in_use = Error::from(ErrorKind::AddrInUse);
        let listen = "127.0.0.1:55555";
        let refused = super::in_use_error(
            listen,
            &addr_in_use,
            super::probe_outcome(Some(Err(Error::from(ErrorKind::ConnectionRefused)))),
        )
        .to_string();
        assert!(refused.contains("refuses connections"), "{refused}");
        assert!(refused.contains("127.0.0.1:55555"), "{refused}");
        let timed_out =
            super::in_use_error(listen, &addr_in_use, super::probe_outcome(None)).to_string();
        assert!(timed_out.contains("E-RUN-038"), "{timed_out}");
        assert!(timed_out.contains("already in use"), "{timed_out}");
        assert!(!timed_out.contains("refuses connections"), "{timed_out}");
        let answered =
            super::in_use_error(listen, &addr_in_use, super::probe_outcome(Some(Ok(()))))
                .to_string();
        assert!(answered.contains("E-RUN-038"), "{answered}");
        assert!(answered.contains("already in use"), "{answered}");
        assert!(!answered.contains("refuses connections"), "{answered}");
    }

    #[test]
    fn a_mapped_wildcard_is_never_probed() {
        for listen in ["[::ffff:0.0.0.0]:1", "0.0.0.0:1", "[::]:1", "localhost:1"] {
            assert_eq!(super::probe_target(listen), None, "{listen}");
        }
        assert!(super::probe_target("[::1]:1").is_some());
        assert!(super::probe_target("127.0.0.1:1").is_some());
        let in_use = || Err(Error::from(ErrorKind::AddrInUse));
        let text = bind_script("[::ffff:0.0.0.0]:1", vec![in_use(), in_use()]).unwrap_err();
        assert!(text.contains("already in use"), "{text}");
    }

    #[test]
    fn readiness_needs_one_complete_record() {
        assert_eq!(
            super::start_record(b"listening on 127.0.0.1:12345\n").as_deref(),
            Some("127.0.0.1:12345")
        );
        assert_eq!(super::start_record(b"listening on 127.0.0.1:123"), None);
        assert_eq!(super::start_record(b"E-RUN-038 something\n"), None);
    }

    #[test]
    fn readiness_payload_is_a_socket_address() {
        for (record, expected) in [
            ("listening on invalid\n", None),
            ("listening on 127.0.0.1:1\n", Some("127.0.0.1:1")),
            ("listening on [::1]:1\n", Some("[::1]:1")),
            ("listening on 127.0.0.1:1 x\n", None),
        ] {
            assert_eq!(
                super::start_record(record.as_bytes()).as_deref(),
                expected,
                "{record:?}"
            );
        }
    }

    #[test]
    fn reads_clean_readiness_line() {
        assert_eq!(
            scan_new_listening(b"listening on 127.0.0.1:4000\n", 0).as_deref(),
            Some("127.0.0.1:4000")
        );
    }

    #[test]
    fn reads_readiness_after_json_without_newline() {
        let log = br#"{"message":"sweeper finished"}listening on 127.0.0.1:4000"#;
        assert_eq!(
            scan_new_listening(log, 0).as_deref(),
            Some("127.0.0.1:4000")
        );
    }

    #[test]
    fn ignores_markers_inside_json_strings() {
        let log = br#"{"message":"escaped \" listening on 127.0.0.1:5000 here"}listening on 127.0.0.1:4000"#;
        assert_eq!(
            scan_new_listening(log, 0).as_deref(),
            Some("127.0.0.1:4000")
        );
        let log = br#"{"message":"escaped \" listening on 127.0.0.1:5000 here"}"#;
        assert_eq!(scan_new_listening(log, 0), None);
        let prefix = br#"{"message":""#;
        assert_eq!(
            scan_new_listening(log, u64::try_from(prefix.len()).unwrap()),
            None
        );
    }

    #[test]
    fn ignores_invalid_addresses() {
        assert_eq!(scan_new_listening(b"listening on invalid\n", 0), None);
    }

    #[test]
    fn ignores_old_log_bytes() {
        assert_eq!(
            scan_new_listening(b"listening on 127.0.0.1:4000\n", 200),
            None
        );
    }

    #[test]
    fn prefers_last_valid_new_address() {
        let old = "listening on 127.0.0.1:4000\n";
        let log = format!(
            "{old}listening on invalid listening on 127.0.0.1:4001\nlistening on [::1]:4002 extra\nlistening on invalid"
        );
        assert_eq!(
            scan_new_listening(log.as_bytes(), u64::try_from(old.len()).unwrap()).as_deref(),
            Some("[::1]:4002")
        );
    }
}
