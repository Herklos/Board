//! The clap CLI definition, in the library so tests can parse doc commands
//! with `Cli::try_parse_from` (B1).

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "hboard",
    disable_version_flag = true,
    about = "HBoard v0: a self-hosted work board for AI agents"
)]
pub struct Cli {
    /// Print `<name> <semver> (<short git sha>[-dirty], schema <n>)` and exit.
    #[arg(long)]
    pub version: bool,
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Run the owner daemon.
    Daemon {
        /// Validate config, build the engine, print ok and exit 0.
        #[arg(long)]
        check: bool,
    },
    /// S2: start the daemon, or attach to the one that runs, and print where
    /// it is. Exit 0 started/attached, 1 daemon died at start, 3 the resolved
    /// address answers but is not this daemon, 2 no daemon for commands that
    /// need one.
    Up {
        /// Run the daemon in this process (for service managers).
        #[arg(long)]
        foreground: bool,
        /// Print {"url","pid","started","version"} and nothing else.
        #[arg(long)]
        json: bool,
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
    /// B5: one status screen from the running daemon's owner-only
    /// /v1/status (UI secret as cookie). Exit 0 healthy, 2 unreachable.
    Status {
        /// Print the raw JSON instead of the screen.
        #[arg(long)]
        json: bool,
        /// Daemon base URL; defaults to HBOARD_URL or http://127.0.0.1:7878.
        #[arg(long)]
        url: Option<String>,
    },
    /// H6: consistent backup of a project database (VACUUM INTO).
    Backup {
        #[arg(long)]
        project: String,
        #[arg(long)]
        out: String,
    },
    /// H6: restore a project database from a backup file.
    Restore {
        #[arg(long)]
        project: String,
        #[arg(long)]
        from: String,
        #[arg(long)]
        force: bool,
    },
    /// H7: health checks on the daemon home and project databases.
    Doctor {
        /// Check only this project (from daemon.yaml).
        #[arg(long)]
        project: Option<String>,
        /// Print the checks as a JSON array.
        #[arg(long)]
        json: bool,
    },
    /// Export one project's board as NDJSON files plus manifest.json.
    Export {
        #[arg(long)]
        project: String,
        /// Output directory (created if missing).
        #[arg(long)]
        out: String,
        /// Export only events with seq greater than this.
        #[arg(long)]
        since: Option<i64>,
    },
}

#[derive(Subcommand)]
pub enum TokenAction {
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
    /// B8: list role tokens (never prints a secret, only hashes stay in the db).
    List {
        #[arg(long)]
        project: Option<String>,
    },
    /// B8: rotate: issue a new token for role+machine and revoke the old one.
    Rotate {
        #[arg(long)]
        role: String,
        #[arg(long)]
        machine: String,
        #[arg(long)]
        project: Option<String>,
    },
}
