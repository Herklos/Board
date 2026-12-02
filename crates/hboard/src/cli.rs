//! The clap CLI definition, in the library so tests can parse doc commands
//! with `Cli::try_parse_from` (B1).

use clap::{Parser, Subcommand};

/// Parsed `hboard` command line.
#[derive(Debug, Parser)]
#[command(
    name = "hboard",
    disable_version_flag = true,
    about = "HBoard v0: a self-hosted work board for AI agents"
)]
pub struct Cli {
    /// Print `<name> <semver> (<short git sha>[-dirty], schema <n>)` and exit.
    #[arg(long)]
    pub version: bool,
    /// Subcommand to run. Absent when only `--version` is passed.
    #[command(subcommand)]
    pub command: Option<Commands>,
}

/// Subcommands of `hboard`.
#[derive(Debug, Subcommand)]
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
    /// Manage role tokens. When a daemon answers, these call its owner
    /// routes; otherwise they use the database directly (S3).
    Token {
        /// Create, revoke, list, or rotate a role token.
        #[command(subcommand)]
        action: TokenAction,
    },
    /// S3: one-command agent setup — create (or rotate) a role token through
    /// the running daemon and write the harness files plus the env block.
    Enroll {
        /// The role to enroll (must exist in roles.yaml).
        role: String,
        /// This machine's name, e.g. laptop.
        #[arg(long)]
        machine: String,
        /// The project the token belongs to (required when the daemon hosts
        /// several).
        #[arg(long)]
        project: Option<String>,
        /// Harness files to write: claude-code (.mcp.json), codex (config.toml)
        /// or none.
        #[arg(long, default_value = "none")]
        harness: String,
        /// Directory for the harness files (default: the current directory).
        #[arg(long)]
        dir: Option<String>,
        /// Replace an existing token for this role/machine instead of exiting 4.
        #[arg(long)]
        rotate: bool,
        /// Write the env block to this file (mode 600) instead of printing it.
        #[arg(long)]
        env_file: Option<String>,
        /// Print one JSON object instead of the env block.
        #[arg(long)]
        json: bool,
    },
    /// Write per-role harness settings.
    Grants {
        /// Role whose harness settings are written.
        role: String,
        /// Harness to write: `claude-code` or `codex`.
        #[arg(long, default_value = "claude-code")]
        harness: String,
        /// File to write. Prints to stdout when omitted.
        #[arg(long)]
        out: Option<String>,
    },
    /// Print the MCP server config that starts hboard mcp.
    McpConfig {
        /// Harness whose MCP config is printed: `claude-code` or `codex`.
        #[arg(long, default_value = "claude-code")]
        harness: String,
    },
    /// File a new item on the board via the running daemon (UI secret, not a
    /// role token).
    File {
        /// Title of the new item.
        #[arg(long)]
        title: String,
        /// Acceptance criterion of the new item.
        #[arg(long)]
        criterion: String,
        /// Record kind. Defaults to `task`.
        #[arg(long, default_value = "task")]
        kind: String,
        /// Workflow name. Empty uses the daemon default.
        #[arg(long, default_value = "")]
        workflow: String,
        /// Cited spec row ids, comma separated.
        #[arg(long, default_value = "")]
        cited: String,
        /// Source note stored with the item.
        #[arg(long, default_value = "")]
        source: String,
        /// Project to file into when the daemon hosts several.
        #[arg(long)]
        project: Option<String>,
        /// Daemon base URL; defaults to `HBOARD_URL` or <http://127.0.0.1:7878>.
        #[arg(long)]
        url: Option<String>,
    },
    /// B5: one status screen from the running daemon's owner-only
    /// /v1/status (UI secret as cookie). Exit 0 healthy, 2 unreachable.
    Status {
        /// Print the raw JSON instead of the screen.
        #[arg(long)]
        json: bool,
        /// Daemon base URL; defaults to `HBOARD_URL` or <http://127.0.0.1:7878>.
        #[arg(long)]
        url: Option<String>,
    },
    /// H6: consistent backup of a project database (VACUUM INTO).
    Backup {
        /// Project whose database is backed up.
        #[arg(long)]
        project: String,
        /// Path of the backup file to write.
        #[arg(long)]
        out: String,
    },
    /// H6: restore a project database from a backup file.
    Restore {
        /// Project database to replace from the backup.
        #[arg(long)]
        project: String,
        /// Path of the backup file to restore.
        #[arg(long)]
        from: String,
        /// Restore even when a daemon holds the database lock.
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
        /// Project whose board is exported.
        #[arg(long)]
        project: String,
        /// Output directory (created if missing).
        #[arg(long)]
        out: String,
        /// Export only events with seq greater than this.
        #[arg(long)]
        since: Option<i64>,
    },
    /// S5: mint a pairing code on the running daemon and print the link (and
    /// optionally a QR code) to open on another device.
    Pair {
        /// Label for the device being paired, e.g. "phone".
        #[arg(long)]
        label: Option<String>,
        /// Always print a QR code (needs qrencode on PATH).
        #[arg(long)]
        qr: bool,
        /// Never print a QR code, even on a terminal.
        #[arg(long)]
        no_qr: bool,
        /// Daemon base URL; defaults to the running daemon or `HBOARD_URL`.
        #[arg(long)]
        url: Option<String>,
    },
    /// S5: list paired devices, or revoke one.
    Devices {
        /// List paired devices, or revoke one.
        #[command(subcommand)]
        action: DevicesAction,
        /// Daemon base URL; defaults to the running daemon or `HBOARD_URL`.
        #[arg(long, global = true)]
        url: Option<String>,
    },
}

/// `devices` subcommands: list paired devices, or revoke one.
#[derive(Debug, Subcommand)]
pub enum DevicesAction {
    /// List every paired device (id, label, created, last seen, revoked).
    List,
    /// Revoke a device by exact id or unique id prefix; its next call is
    /// refused. The device is not logged out instantly — its session is
    /// refused on the next request.
    Revoke {
        /// Device id or unique prefix.
        target: String,
    },
}

/// `token` subcommands: create, revoke, list, or rotate a role token.
#[derive(Debug, Subcommand)]
pub enum TokenAction {
    /// Create a role token and print it once.
    Create {
        /// Role the token is for. Must exist in `roles.yaml`.
        #[arg(long)]
        role: Option<String>,
        /// Machine name stamped on the token, for example `laptop`.
        #[arg(long, visible_alias = "name")]
        machine: String,
        /// The project this token belongs to (C8). Required when the daemon
        /// configures several projects.
        #[arg(long)]
        project: Vec<String>,
        /// S3: force the direct database path even when a daemon answers
        /// (prints a stderr warning and one {"`event":"direct_db`"} line).
        #[arg(long)]
        direct: bool,
    },
    /// Revoke the active token for a role and machine.
    Revoke {
        /// Role whose token is revoked.
        #[arg(long)]
        role: Option<String>,
        /// Machine whose token is revoked.
        #[arg(long, visible_alias = "name")]
        machine: String,
        /// S3: force the direct database path.
        #[arg(long)]
        direct: bool,
    },
    /// B8: list role tokens (never prints a secret, only hashes stay in the db).
    #[command(visible_alias = "show")]
    List {
        /// Limit the list to this project.
        #[arg(long)]
        project: Option<String>,
        /// S3: force the direct database path.
        #[arg(long)]
        direct: bool,
    },
    /// B8: rotate: issue a new token for role+machine and revoke the old one.
    Rotate {
        /// Role whose token is rotated.
        #[arg(long)]
        role: String,
        /// Machine whose token is rotated.
        #[arg(long)]
        machine: String,
        /// Project the new token belongs to.
        #[arg(long)]
        project: Option<String>,
        /// S3: force the direct database path.
        #[arg(long)]
        direct: bool,
    },
}
