//! hboard: the HBoard v0 binary. Subcommands: daemon, mcp, init, validate, token, grants, status.

use hboard::api;
use hboard::store;
use hboard_core::{config, engine};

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
    let token_db = home_dir().join(".hboard/tokens.db");
    std::fs::create_dir_all(token_db.parent().ok_or("no parent dir")?)?;
    let store = SqliteStore::open(token_db.to_str().ok_or("non-utf8 path")?)?;
    use sha2::{Digest, Sha256};
    match action {
        TokenAction::Create { role, machine } => {
            let token = format!("hb-{}-{}", role, hex::encode(rand::random::<[u8; 16]>()));
            let mut h = Sha256::new();
            h.update(token.as_bytes());
            let agent = store::Agent {
                id: format!("{}-{}", role, machine),
                role: role.clone(),
                machine: machine.clone(),
                token_hash: hex::encode(h.finalize()),
                last_seen_at: None,
            };
            store.create_agent(&agent)?;
            println!("{}", token);
        }
        TokenAction::Revoke { role, machine } => {
            store.delete_agent(&role, &machine)?;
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
        "# Guardrail for role '{}', not a security boundary.\n[mcp_servers.hboard]\ncommand = \"hboard\"\nargs = [\"mcp\"]\nenv_vars = [\"HBOARD_TOKEN\", \"HBOARD_URL\"]\nenabled_tools = [{}]\n",
        role_name, tools_list
    )
}

fn cmd_mcp_config(harness: &str) -> Result<(), Box<dyn std::error::Error>> {
    let json = match harness {
        "claude-code" => serde_json::json!({
            "mcpServers": {
                "hboard": {
                    "command": "hboard",
                    "args": ["mcp"],
                    "env": { "HBOARD_TOKEN": "${HBOARD_TOKEN}", "HBOARD_URL": "${HBOARD_URL:-http://127.0.0.1:7878}" }
                }
            }
        }),
        "codex" => serde_json::json!({
            "mcp_servers": {
                "hboard": {
                    "command": "hboard",
                    "args": ["mcp"],
                    "env_vars": ["HBOARD_TOKEN", "HBOARD_URL"]
                }
            }
        }),
        other => return Err(format!("unsupported harness '{}'", other).into()),
    };
    println!("{}", serde_json::to_string_pretty(&json)?);
    Ok(())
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

async fn run_daemon(check: bool) -> Result<(), Box<dyn std::error::Error>> {
    let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))?;
    let project_cfg =
        cfg.projects
            .first()
            .cloned()
            .unwrap_or_else(|| config::daemon::ProjectConfig {
                name: "default".into(),
                repo_path: ".".into(),
                git_remote: None,
                trunk: "main".into(),
                adapter: "sqlite".into(),
                db_path: format!("{}/.hboard/default/board.db", home_dir().display()),
                config_dir: None,
            });
    let project = project_cfg.name.clone();
    let db_path = project_cfg.db_path.clone();
    let lease = LeaseConfig {
        lease_build_secs: cfg.lease_build_minutes * 60,
        lease_review_secs: cfg.lease_review_minutes * 60,
        inactivity_secs: cfg.inactivity_minutes * 60,
        max_leased_per_harness: cfg.max_leased_per_harness,
        approval_reminder_hours: cfg.approval_reminder_hours,
    };
    // C3: the daemon builds its engine from the project's .hboard/ (D1).
    if check {
        match hboard::build_engine_config(&project_cfg) {
            Ok(_) => {
                println!("ok");
                return Ok(());
            }
            Err(e) => {
                eprint!("{}", e);
                std::process::exit(2);
            }
        }
    }
    if let Some(parent) = std::path::Path::new(&db_path).parent() {
        std::fs::create_dir_all(parent)?;
    }
    let store = Arc::new(SqliteStore::open(&db_path)?);
    let clock = real_clock();
    let engine = match hboard::build_engine(&project_cfg, store, clock.clone(), lease) {
        Ok(e) => Arc::new(e),
        Err(e) => {
            eprint!("{}", e);
            std::process::exit(2);
        }
    };

    // C4: create schedule rows for schedule-triggered workflows at start.
    if let Ok(r) = engine.ensure_schedules() {
        tracing::info!("ensure_schedules: {}", r);
    }

    // Sweeper task: tick every minute.
    let sweeper_engine = engine.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            interval.tick().await;
            if let Ok(r) = sweeper_engine.tick() {
                tracing::info!("sweeper: {}", r);
            }
        }
    });

    let ui_secret = load_or_create_ui_secret()?;
    let state = Arc::new(api::ApiState {
        engine,
        clock,
        ui_secret,
    });
    let app = api::server::router(state);
    let listener = tokio::net::TcpListener::bind(&cfg.listen).await?;
    tracing::info!(
        "hboard daemon listening on {} (project {})",
        cfg.listen,
        project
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
