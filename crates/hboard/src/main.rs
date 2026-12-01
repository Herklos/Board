//! hboard: the HBoard v0 binary. Subcommands: daemon, mcp, init, validate, token, grants, status.

use hboard::api;
use hboard::cli::{Cli, Commands, TokenAction};
use hboard::hlog;
use hboard::store;
use hboard_core::{config, engine, engine::machine::Engine};

use clap::Parser;
use engine::clock::real_clock;
use engine::lease::LeaseConfig;

use hboard_sqlite::SqliteStore;
use std::sync::Arc;
use store::Store;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    hboard::log::init();

    let cli = Cli::parse();
    // H11: hboard --version prints <name> <semver> (<sha>[-dirty], schema <n>).
    if cli.version {
        println!("hboard {}", hboard::VERSION_STRING);
        return Ok(());
    }
    let Some(command) = cli.command else {
        use clap::CommandFactory as _;
        let mut cmd = Cli::command();
        cmd.print_help()?;
        println!();
        std::process::exit(2);
    };
    match command {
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
        Commands::Status { json, url } => cmd_status(json, url.as_deref()).await?,
        Commands::Doctor { project, json } => {
            let checks = hboard::doctor::run_doctor(&home_dir(), project.as_deref());
            if json {
                let arr: Vec<serde_json::Value> = checks.iter().map(|c| c.to_json()).collect();
                println!("{}", serde_json::to_string_pretty(&arr)?);
            } else {
                for c in &checks {
                    println!("{}", c.line());
                }
            }
            std::process::exit(hboard::doctor::exit_code(&checks));
        }
        Commands::Export {
            project,
            out,
            since,
        } => cmd_export(&project, &out, since)?,
        Commands::Backup { project, out } => {
            let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))
                .map_err(|e| format!("daemon.yaml: {}", e))?;
            let p = daemon_projects(&cfg)
                .into_iter()
                .find(|p| p.name == project)
                .ok_or_else(|| format!("no project '{}' in daemon.yaml", project))?;
            let store = hboard_sqlite::SqliteStore::open(&p.db_path)?;
            let (sha, schema) = store.backup(std::path::Path::new(&out))?;
            println!("backup: {}", out);
            println!("sha256: {}", sha);
            println!("schema_version: {}", schema);
        }
        Commands::Restore {
            project,
            from,
            force,
        } => {
            let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))
                .map_err(|e| format!("daemon.yaml: {}", e))?;
            let p = daemon_projects(&cfg)
                .into_iter()
                .find(|p| p.name == project)
                .ok_or_else(|| format!("no project '{}' in daemon.yaml", project))?;
            hboard_sqlite::restore(
                std::path::Path::new(&p.db_path),
                std::path::Path::new(&from),
                force,
            )?;
            println!("restored {} from {}", p.db_path, from);
        }
    }
    Ok(())
}

/// H10: export one project's board as NDJSON. Works offline (opens the
/// project database directly, no daemon needed).
fn cmd_export(
    project: &str,
    out: &str,
    since: Option<i64>,
) -> Result<(), Box<dyn std::error::Error>> {
    let cfg = config::DaemonConfig::load(&home_dir().join(".hboard/daemon.yaml"))
        .map_err(|e| format!("daemon.yaml: {}", e))?;
    let p = daemon_projects(&cfg)
        .into_iter()
        .find(|p| p.name == project)
        .ok_or_else(|| format!("no project '{}' in daemon.yaml", project))?;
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
    println!("exported {} files to {}", m.files.len(), out);
    for (name, n, _) in &m.files {
        println!("  {} {} rows", name, n);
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
            // Revoke in every hosted project's database. The token is refused
            // on its next call (bad_token); a lease it holds is NOT freed at
            // once — it expires normally (docs/CONFORMANCE.md, B8).
            for p in &projects {
                if let Ok(store) = SqliteStore::open(&p.db_path) {
                    let _ = store.delete_agent(&role, &machine);
                }
            }
            println!("revoked {}/{}", role, machine);
        }
        TokenAction::List { project } => {
            // B8: list never prints a secret — only id/role/machine/project/
            // last_seen. The token and its hash stay in the database.
            let mut any = false;
            for p in &projects {
                if let Some(name) = &project {
                    if &p.name != name {
                        continue;
                    }
                }
                any = true;
                let store = SqliteStore::open(&p.db_path)?;
                for a in store.list_agents()? {
                    println!(
                        "{} role={} machine={} project={} last_seen={}",
                        a.id,
                        a.role,
                        a.machine,
                        a.project,
                        a.last_seen_at.unwrap_or_else(|| "never".into())
                    );
                }
            }
            if !any {
                return Err(format!(
                    "unknown_project '{}': not in daemon.yaml",
                    project.unwrap_or_default()
                )
                .into());
            }
        }
        TokenAction::Rotate {
            role,
            machine,
            project,
        } => {
            // B8: one transaction per project db: delete the old agent row,
            // insert the new one. The old token is refused on its next call.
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
            let new_token = format!("hb-{}-{}", role, hex::encode(rand::random::<[u8; 16]>()));
            let mut h = Sha256::new();
            h.update(new_token.as_bytes());
            let new_hash = hex::encode(h.finalize());
            let pname = p.name.clone();
            store.transact(&mut |tx| {
                let store_err = |e: store::StoreError| serde_json::json!({"code":"store","message":e.to_string()});
                tx.delete_agent(&role, &machine).map_err(store_err)?;
                tx.create_agent(&store::Agent {
                    id: format!("{}-{}", role, machine),
                    role: role.clone(),
                    machine: machine.clone(),
                    token_hash: new_hash.clone(),
                    last_seen_at: None,
                    project: pname.clone(),
                })
                .map_err(store_err)?;
                Ok(serde_json::json!({"ok": true}))
            })?;
            // Printed exactly once, after the commit.
            println!("token: {}", new_token);
            println!("rotated {}/{} in project {}", role, machine, p.name);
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

/// B5: hboard status [--json] [--url URL]. Reads the owner-only /v1/status
/// with the UI secret from ~/.hboard/ui-secret as the cookie. Exit 0 when
/// healthy, 2 when the daemon is unreachable (with one line saying how to
/// start it).
async fn cmd_status(json: bool, url: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    let url = url
        .map(|s| s.to_string())
        .or_else(|| std::env::var("HBOARD_URL").ok())
        .unwrap_or_else(|| "http://127.0.0.1:7878".into());
    let secret_path = home_dir().join(".hboard/ui-secret");
    let secret = std::fs::read_to_string(&secret_path).map_err(|e| {
        format!(
            "read {}: {e} (start the daemon once to create it)",
            secret_path.display()
        )
    })?;
    let client = reqwest::Client::new();
    let resp = match client
        .get(format!("{}/v1/status", url))
        .header(
            reqwest::header::COOKIE,
            format!("hboard_ui={}", secret.trim()),
        )
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("daemon unreachable at {url} ({e}); start it with: hboard daemon");
            std::process::exit(2);
        }
    };
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        eprintln!("unauthorized: the UI secret in ~/.hboard/ui-secret does not match this daemon");
        std::process::exit(1);
    }
    let v: serde_json::Value = resp.json().await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let up = v["uptime_secs"].as_i64().unwrap_or(0);
    println!(
        "hboard {} — up {} ({}s), started {}, last sweeper {}",
        v["version"].as_str().unwrap_or("?"),
        if up >= 60 {
            format!("{}m{}s", up / 60, up % 60)
        } else {
            format!("{}s", up)
        },
        up,
        v["started_at"].as_str().unwrap_or("?"),
        v["last_sweep_at"].as_str().unwrap_or("never"),
    );
    for p in v["projects"].as_array().cloned().unwrap_or_default() {
        println!("project {}", p["name"].as_str().unwrap_or("?"));
        let recs = p["records"].as_object().cloned().unwrap_or_default();
        if recs.is_empty() {
            println!("  records: none");
        } else {
            let parts: Vec<String> = recs
                .iter()
                .map(|(k, n)| format!("{}={}", k, n.as_i64().unwrap_or(0)))
                .collect();
            println!("  records: {}", parts.join(" "));
        }
        println!(
            "  open approvals: {}",
            p["open_approvals"].as_i64().unwrap_or(0)
        );
        for h in p["holds"].as_array().cloned().unwrap_or_default() {
            println!(
                "  hold: {} — {} (by {}, since {})",
                h["target"].as_str().unwrap_or("?"),
                h["reason"].as_str().unwrap_or("?"),
                h["who"].as_str().unwrap_or("?"),
                h["since"].as_str().unwrap_or("?"),
            );
        }
        for l in p["leases"].as_array().cloned().unwrap_or_default() {
            println!(
                "  lease: {} holder {} expires {} (age {}s)",
                l["step_id"].as_str().unwrap_or("?"),
                l["holder"].as_str().unwrap_or("?"),
                l["expires_at"].as_str().unwrap_or("?"),
                l["age_secs"].as_i64().unwrap_or(0),
            );
        }
        println!(
            "  db: {} bytes, schema {}",
            p["db_bytes"].as_i64().unwrap_or(0),
            p["schema_version"].as_i64().unwrap_or(0),
        );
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
    // C8: one store + one engine per project. H3: one lock file per database,
    // held for the daemon's lifetime; a second daemon on the same database
    // exits 3 naming the holder.
    let mut engines: Vec<Arc<Engine>> = vec![];
    let mut stores: Vec<Arc<SqliteStore>> = vec![];
    let mut locks: Vec<std::fs::File> = vec![];
    for project_cfg in &projects {
        if let Some(parent) = std::path::Path::new(&project_cfg.db_path).parent() {
            std::fs::create_dir_all(parent)?;
        }
        let lock_path = format!("{}.lock", project_cfg.db_path);
        let lock_file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)?;
        match lock_file.try_lock() {
            Ok(()) => {
                use std::io::Write as _;
                let mut f = lock_file;
                f.set_len(0)?;
                writeln!(f, "{}", std::process::id())?;
                f.sync_all()?;
                locks.push(f);
            }
            Err(_) => {
                let holder = std::fs::read_to_string(&lock_path).unwrap_or_default();
                let holder = holder.trim();
                eprintln!(
                    "database {} is locked by pid {} ({}); refusing to start a second daemon",
                    project_cfg.db_path, holder, lock_path
                );
                std::process::exit(3);
            }
        }
        let store = Arc::new(SqliteStore::open(&project_cfg.db_path)?);
        stores.push(store.clone());
        let engine = match hboard::build_engine(project_cfg, store, clock.clone(), lease.clone()) {
            Ok(mut e) => {
                // H2: the daemon config's [limits] apply to every engine.
                e.config.limits = cfg.limits.clone();
                Arc::new(e)
            }
            Err(e) => {
                eprint!("{}", e);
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

    // Sweeper task: tick every engine every minute. H3: the shutdown path
    // waits until no sweep is in progress. B5: last_sweep feeds /v1/status.
    let sweeping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let last_sweep = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0));
    let sweeper_engines = engines.clone();
    let sweeper_flag = sweeping.clone();
    let sweeper_last = last_sweep.clone();
    let sweeper_clock = clock.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(
            cfg.sweep_interval_secs.max(1),
        ));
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
            sweeper_last.store(
                sweeper_clock.now_epoch(),
                std::sync::atomic::Ordering::SeqCst,
            );
            sweeper_flag.store(false, std::sync::atomic::Ordering::SeqCst);
        }
    });

    let ui_secret = load_or_create_ui_secret()?;
    // S1: resolve the /app/ bundle (HBOARD_APP_DIR must contain an index.html,
    // else E-CFG-041 and the daemon refuses to start before binding anything).
    let (app_info, app_dir) = hboard::app::startup_app()?;
    let default = engines[0].clone();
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
    // Bind first: H8's Origin/Host check on UI POSTs matches the bound address.
    let listener = tokio::net::TcpListener::bind(&cfg.listen).await?;
    let addr = listener.local_addr()?;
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
        app: app_info,
        app_dir,
    });
    let app = api::server::router(state);
    let names: Vec<String> = projects.iter().map(|p| p.name.clone()).collect();
    // First stdout line: the real bound address (port 0 resolves here).
    println!("listening on {}", addr);
    use std::io::Write as _;
    std::io::stdout().flush()?;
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
            _ = async {
                match &mut sigterm {
                    Some(s) => { s.recv().await; }
                    None => std::future::pending::<()>().await,
                }
            } => {}
            _ = async {
                match &mut sigint {
                    Some(s) => { s.recv().await; }
                    None => std::future::pending::<()>().await,
                }
            } => {}
        }
    };
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await?;
    hlog!(
        Info,
        "shutdown",
        serde_json::json!({ "msg": "signal received, draining" })
    );
    let grace = std::time::Duration::from_secs(cfg.shutdown_grace_seconds.max(0) as u64);
    let deadline = std::time::Instant::now() + grace;
    while sweeping.load(std::sync::atomic::Ordering::SeqCst) && std::time::Instant::now() < deadline
    {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    for s in &stores {
        let _ = s.checkpoint_truncate();
    }
    drop(locks);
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
            std::fs::write(&path, format!("{}\n", secret))?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
        #[cfg(not(unix))]
        std::fs::write(&path, format!("{}\n", secret))?;
        Ok(secret)
    }
}
