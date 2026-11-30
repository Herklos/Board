//! hboard: the HBoard v0 binary. Subcommands: daemon, mcp, init, validate, token, grants, status.

use hboard::api;
use hboard::store;
use hboard_core::{config, engine, engine::machine::Engine};

use clap::{Parser, Subcommand};
use engine::clock::real_clock;
use engine::lease::LeaseConfig;

use hboard_sqlite::SqliteStore;
use std::sync::Arc;
use store::Store;

#[derive(Parser)]
#[command(
    name = "hboard",
    version,
    about = "HBoard v0: a self-hosted work board for AI agents"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run the owner daemon.
    Daemon {
        /// Validate config, build the engine, print ok and exit 0.
        #[arg(long)]
        check: bool,
    },
    /// Run the stdio MCP shim (started by a harness).
    Mcp,
    /// Create .hboard/ in the current repo with examples.
    Init,
    /// Validate .hboard/ configuration.
    Validate,
    /// Manage role tokens.
    Token {
        #[command(subcommand)]
        action: TokenAction,
    },
    /// Write per-role harness settings.
    Grants {
        role: String,
        #[arg(long, default_value = "claude-code")]
        harness: String,
        #[arg(long)]
        out: Option<String>,
    },
    /// Print the MCP server config that starts hboard mcp.
    McpConfig {
        #[arg(long, default_value = "claude-code")]
        harness: String,
    },
    /// File a new item on the board via the running daemon (UI secret, not a
    /// role token).
    File {
        #[arg(long)]
        title: String,
        #[arg(long)]
        criterion: String,
        #[arg(long, default_value = "task")]
        kind: String,
        #[arg(long, default_value = "")]
        workflow: String,
        #[arg(long, default_value = "")]
        cited: String,
        #[arg(long, default_value = "")]
        source: String,
        #[arg(long)]
        project: Option<String>,
        /// Daemon base URL; defaults to HBOARD_URL or http://127.0.0.1:7878.
        #[arg(long)]
        url: Option<String>,
    },
    /// Print the needs-you list and queue depths.
    Status,
}

#[derive(Subcommand)]
enum TokenAction {
    Create {
        #[arg(long)]
        role: String,
        #[arg(long)]
        machine: String,
        /// The project this token belongs to (C8). Required when the daemon
        /// configures several projects.
        #[arg(long)]
        project: Option<String>,
    },
    Revoke {
        #[arg(long)]
        role: String,
        #[arg(long)]
        machine: String,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Daemon { check } => run_daemon(check).await?,
        Commands::Mcp => hboard_mcp::run_shim().await?,
        Commands::Init => cmd_init()?,
        Commands::Validate => cmd_validate()?,
        Commands::Token { action } => cmd_token(action)?,
        Commands::Grants { role, harness, out } => cmd_grants(&role, &harness, out.as_deref())?,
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
            .await?
        }
        Commands::Status => cmd_status().await?,
    }
    Ok(())
}

fn hboard_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(".hboard")
}

fn home_dir() -> std::path::PathBuf {
    std::env::var("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
}

fn cmd_init() -> Result<(), Box<dyn std::error::Error>> {
    let dir = hboard_dir();
    if !dir.exists() {
        let examples = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("examples/hboard");
        copy_dir(&examples, &dir)?;
        println!("Created .hboard/ from examples");
    }
    let daemon_yaml = home_dir().join(".hboard/daemon.yaml");
    if !daemon_yaml.exists() {
        std::fs::create_dir_all(daemon_yaml.parent().ok_or("no parent dir")?)?;
        std::fs::write(
            &daemon_yaml,
            serde_yaml::to_string(&config::DaemonConfig::default())?,
        )?;
        println!("Created {}", daemon_yaml.display());
    }
    Ok(())
}

fn copy_dir(
    src: &std::path::Path,
    dst: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}

fn cmd_validate() -> Result<(), Box<dyn std::error::Error>> {
    let problems = config::validator::validate_dir(&hboard_dir())?;
    if problems.is_empty() {
        println!("OK");
    } else {
        for p in problems {
            eprintln!("{}:{}: {}", p.file, p.line, p.message);
        }
        std::process::exit(1);
    }
    Ok(())
}

fn cmd_token(action: TokenAction) -> Result<(), Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    // C8: tokens live in the project database the daemon authenticates
    // against, stamped with the project name (agents.project, migration 3).
    let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))
        .map_err(|e| format!("daemon.yaml: {}", e))?;
    let projects = daemon_projects(&cfg);
    match action {
        TokenAction::Create {
            role,
            machine,
            project,
        } => {
            let p = match &project {
                Some(name) => projects
                    .iter()
                    .find(|p| &p.name == name)
                    .cloned()
                    .ok_or_else(|| format!("unknown_project '{}': not in daemon.yaml", name))?,
                None if projects.len() == 1 => projects[0].clone(),
                None => {
                    return Err(
                        "project_required: pass --project <name> (daemon.yaml lists several)"
                            .into(),
                    )
                }
            };
            if let Some(parent) = std::path::Path::new(&p.db_path).parent() {
                std::fs::create_dir_all(parent)?;
            }
            let store = SqliteStore::open(&p.db_path)?;
            let token = format!("hb-{}-{}", role, hex::encode(rand::random::<[u8; 16]>()));
            let mut h = Sha256::new();
            h.update(token.as_bytes());
            let agent = store::Agent {
                id: format!("{}-{}", role, machine),
                role: role.clone(),
                machine: machine.clone(),
                token_hash: hex::encode(h.finalize()),
                last_seen_at: None,
                project: p.name.clone(),
            };
            store.create_agent(&agent)?;
            println!("token: {}", token);
            println!("project: {}", p.name);
        }
        TokenAction::Revoke { role, machine } => {
            // Revoke in every hosted project's database.
            for p in &projects {
                if let Ok(store) = SqliteStore::open(&p.db_path) {
                    let _ = store.delete_agent(&role, &machine);
                }
            }
            println!("revoked {}/{}", role, machine);
        }
    }
    Ok(())
}

fn cmd_grants(
    role: &str,
    harness: &str,
    out: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let roles = config::workflows::BoardConfig::load(&hboard_dir())?.roles;
    let r = roles
        .roles
        .get(role)
        .ok_or_else(|| format!("unknown role '{}' in .hboard/roles.yaml", role))?;
    let text = match harness {
        "claude-code" => serde_json::to_string_pretty(&grants_claude_code(r))?,
        "codex" => grants_codex(r, role),
        other => return Err(format!("unsupported harness '{}'", other).into()),
    };
    match out {
        Some(path) => std::fs::write(path, &text)?,
        None => println!("{}", text),
    }
    Ok(())
}

use hboard::board_tools_for;

/// Generate Claude Code settings for a role, driven entirely by roles.yaml.
fn grants_claude_code(role: &config::workflows::Role) -> serde_json::Value {
    let mut allow: Vec<String> = vec!["Read".into()];
    let mut deny: Vec<String> = vec![];
    let has_write = role.tools.iter().any(|t| t == "write");
    if has_write {
        let glob = role
            .worktree_glob
            .clone()
            .unwrap_or_else(|| ".hboard/worktrees/**".into());
        allow.push(format!("Edit({})", glob));
    } else {
        deny.push("Edit".into());
    }
    if let Some(check) = &role.check {
        allow.push(format!("Bash({})", check));
    }
    for tool in board_tools_for(role) {
        allow.push(format!("mcp__hboard__{}", tool));
    }
    serde_json::json!({
        "permissions": { "deny": deny, "allow": allow },
        "_comment": "Guardrail, not a security boundary: use the harness sandbox for real isolation."
    })
}

/// Generate Codex CLI TOML for a role: [mcp_servers.hboard] with enabled_tools inside.
fn grants_codex(role: &config::workflows::Role, role_name: &str) -> String {
    let tools = board_tools_for(role);
    let tools_list = tools
        .iter()
        .map(|t| format!("\"{}\"", t))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "# Guardrail for role '{}', not a security boundary.\n[mcp_servers.hboard]\ncommand = \"hboard\"\nargs = [\"mcp\"]\nenv_vars = [\"HBOARD_TOKEN\", \"HBOARD_URL\", \"HBOARD_PROJECT\"]\nenabled_tools = [{}]\n",
        role_name, tools_list
    )
}

fn cmd_mcp_config(harness: &str) -> Result<(), Box<dyn std::error::Error>> {
    match harness {
        // .mcp.json for Claude Code: JSON, token only via the environment.
        "claude-code" => {
            let json = serde_json::json!({
                "mcpServers": {
                    "hboard": {
                        "command": "hboard",
                        "args": ["mcp"],
                        "env": { "HBOARD_TOKEN": "${HBOARD_TOKEN}", "HBOARD_URL": "${HBOARD_URL:-http://127.0.0.1:7878}", "HBOARD_PROJECT": "${HBOARD_PROJECT:-default}" }
                    }
                }
            });
            println!("{}", serde_json::to_string_pretty(&json)?);
        }
        // C11: Codex wants TOML, not JSON — [mcp_servers.hboard] block.
        "codex" => {
            println!("# Starts the hboard MCP shim. Guardrail, not a security boundary.");
            println!("[mcp_servers.hboard]");
            println!("command = \"hboard\"");
            println!("args = [\"mcp\"]");
            println!("env_vars = [\"HBOARD_TOKEN\", \"HBOARD_URL\", \"HBOARD_PROJECT\"]");
        }
        other => return Err(format!("unsupported harness '{}'", other).into()),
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
    let base = url
        .map(|s| s.to_string())
        .or_else(|| std::env::var("HBOARD_URL").ok())
        .unwrap_or_else(|| "http://127.0.0.1:7878".into());
    let mut link = format!("{}/v1/records", base.trim_end_matches('/'));
    if let Some(p) = project {
        link.push_str(&format!("?project={}", p));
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
    let resp = client
        .post(&link)
        .header("Cookie", format!("hboard_ui={}", secret))
        .json(&body)
        .send()
        .await?;
    let v: serde_json::Value = resp.json().await?;
    if v["ok"] == true {
        let r = &v["result"];
        println!("record: {}", r["record_id"].as_str().unwrap_or(""));
        println!("run: {}", r["run_id"].as_str().unwrap_or(""));
        println!("step: {}", r["step_id"].as_str().unwrap_or(""));
        Ok(())
    } else {
        let e = &v["error"];
        Err(format!(
            "{} — {} Next: {}",
            e["code"].as_str().unwrap_or("error"),
            e["rule"].as_str().unwrap_or(""),
            e["next"].as_str().unwrap_or("")
        )
        .into())
    }
}

async fn cmd_status() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("HBOARD_URL").unwrap_or_else(|_| "http://127.0.0.1:7878".into());
    let client = reqwest::Client::new();
    let v: serde_json::Value = client
        .get(format!("{}/v1/needs-you", url))
        .send()
        .await?
        .json()
        .await?;
    println!("{}", serde_json::to_string_pretty(&v)?);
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
        }]
    } else {
        cfg.projects.clone()
    }
}

async fn run_daemon(check: bool) -> Result<(), Box<dyn std::error::Error>> {
    let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))?;
    let projects = daemon_projects(&cfg);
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
            if let Err(e) = hboard::build_engine_config(p) {
                eprint!("{}", e);
                std::process::exit(2);
            }
        }
        println!("ok");
        return Ok(());
    }
    let clock = real_clock();
    // C8: one store + one engine per project.
    let mut engines: Vec<Arc<Engine>> = vec![];
    for project_cfg in &projects {
        if let Some(parent) = std::path::Path::new(&project_cfg.db_path).parent() {
            std::fs::create_dir_all(parent)?;
        }
        let store = Arc::new(SqliteStore::open(&project_cfg.db_path)?);
        let engine = match hboard::build_engine(project_cfg, store, clock.clone(), lease.clone()) {
            Ok(e) => Arc::new(e),
            Err(e) => {
                eprint!("{}", e);
                std::process::exit(2);
            }
        };
        // C4: create schedule rows for schedule-triggered workflows at start.
        if let Ok(r) = engine.ensure_schedules() {
            tracing::info!("ensure_schedules[{}]: {}", project_cfg.name, r);
        }
        engines.push(engine);
    }

    // Sweeper task: tick every engine every minute.
    let sweeper_engines = engines.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            interval.tick().await;
            for e in &sweeper_engines {
                if let Ok(r) = e.tick() {
                    tracing::info!("sweeper[{}]: {}", e.config.project, r);
                }
            }
        }
    });

    let ui_secret = load_or_create_ui_secret()?;
    let default = engines[0].clone();
    let state = Arc::new(api::ApiState {
        engine: default,
        engines,
        clock,
        ui_secret,
    });
    let app = api::server::router(state);
    let listener = tokio::net::TcpListener::bind(&cfg.listen).await?;
    let addr = listener.local_addr()?;
    let names: Vec<String> = projects.iter().map(|p| p.name.clone()).collect();
    // First stdout line: the real bound address (port 0 resolves here).
    println!("listening on {}", addr);
    use std::io::Write as _;
    std::io::stdout().flush()?;
    tracing::info!(
        "hboard daemon listening on {} (projects: {})",
        addr,
        names.join(", ")
    );
    axum::serve(listener, app).await?;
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
            std::fs::write(&path, format!("{}\n", secret))?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
        #[cfg(not(unix))]
        std::fs::write(&path, format!("{}\n", secret))?;
        Ok(secret)
    }
}
