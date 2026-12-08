//! The clap CLI definition, in the library so tests can parse doc commands
//! with `Cli::try_parse_from` (B1).

use clap::{Parser, Subcommand};

/// Work-loop hook subcommands. Each reads harness JSON on stdin.
#[derive(Debug, Subcommand)]
pub enum HookAction {
    /// Decide whether the harness may stop.
    Stop,
    /// Print standing context when a session starts, resumes, or compacts.
    #[command(name = "session-start")]
    SessionStart,
}

/// `questions` subcommands: list passed questions, or answer one.
#[derive(Debug, Subcommand)]
pub enum QuestionsAction {
    /// List questions that have been passed up to the person.
    List,
    /// Answer one passed question. The answer is `--answer` or stdin.
    Answer {
        /// Question id.
        id: String,
        /// Answer text. When omitted, one line is read from stdin.
        #[arg(long)]
        answer: Option<String>,
    },
}

/// Specialized exports.
#[derive(Debug, Subcommand)]
pub enum ExportAction {
    /// Write evaluation examples as JSON lines to stdout.
    Evals {
        /// Domain membership to export.
        #[arg(long)]
        domain: String,
        /// Include decisions and reports on or after this UTC date (YYYY-MM-DD).
        #[arg(long)]
        since: Option<String>,
        /// Include filed papercuts.
        #[arg(long)]
        include_papercuts: bool,
    },
}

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

/// `domain` subcommands.
#[derive(Debug, Subcommand)]
pub enum DomainAction {
    /// List templates and whether this project has activated them.
    List,
    /// Activate a template in this project.
    Add {
        /// Template name.
        name: String,
        /// Role names to add, comma-separated.
        #[arg(long, value_delimiter = ',')]
        roles: Option<Vec<String>>,
        /// Add every role in the template.
        #[arg(long)]
        all_roles: bool,
        /// Add the domain without roles.
        #[arg(long)]
        no_roles: bool,
        /// Template parameter, as key=value.
        #[arg(long = "param", value_name = "KEY=VALUE")]
        param: Vec<String>,
    },
    /// Remove a domain entry from this project.
    Remove {
        /// Domain name.
        name: String,
    },
}

/// Subcommands of `hboard`.
#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Validate or stop the owner-local session runner.
    Runner {
        /// With no action, validate the owner configuration.
        #[command(subcommand)]
        action: Option<RunnerAction>,
    },
    /// Read the last 30 UTC days of usage for one domain as JSON.
    Usage {
        /// Domain name; defaults to the project's default domain.
        #[arg(long)]
        domain: Option<String>,
        /// Project name when the daemon serves multiple projects.
        #[arg(long)]
        project: Option<String>,
        /// Daemon URL.
        #[arg(long)]
        url: Option<String>,
    },
    /// Read the last 30 UTC days of validator metrics for one domain as JSON.
    ValidatorMetrics {
        /// Domain name; defaults to the project's default domain.
        #[arg(long)]
        domain: Option<String>,
        /// Project name when the daemon serves multiple projects.
        #[arg(long)]
        project: Option<String>,
        /// Daemon URL.
        #[arg(long)]
        url: Option<String>,
    },
    /// Run the owner daemon.
    Daemon {
        /// Validate config, build the engine, print ok and exit 0.
        #[arg(long)]
        check: bool,
    },
    /// start the daemon, or attach to the one that runs, and print where
    /// it is. Exit 0 started/attached, 1 daemon died at start, 3 the resolved
    /// address answers but is not this daemon, 2 no daemon for commands that
    /// need one.
    Up {
        /// Run the daemon in this process (for service managers).
        #[arg(long)]
        foreground: bool,
        /// Print {"url","pid","started","version","stale"} and nothing else on stdout.
        #[arg(long)]
        json: bool,
    },
    /// Stop the running daemon after proving it is this user's hboard, then start one.
    Restart,
    /// Stop the running daemon after proving it is this user's hboard.
    /// A no-op (exit 0) when nothing is listening.
    Stop,
    /// Manage an isolated demo daemon.
    Demo {
        /// Demo operation to perform.
        #[command(subcommand)]
        action: DemoAction,
    },
    /// Run the stdio MCP shim (started by a harness).
    Mcp {
        /// Read shim credentials from an absolute, owner-only file (0600; parent 0700)
        ///
        /// Accepts `HBOARD_TOKEN` (required), `HBOARD_URL`, and `HBOARD_PROJECT`.
        /// Unset `HBOARD_TOKEN` in the environment before using this option.
        #[arg(long, value_name = "PATH")]
        env_file: Option<std::path::PathBuf>,
    },
    /// Answer a harness Stop or `SessionStart` hook on stdout.
    Hook {
        /// `stop` or `session-start`.
        #[command(subcommand)]
        action: HookAction,
        /// `auto`, `claude-code`, or `codex`.
        #[arg(long, default_value = "auto", global = true)]
        harness: String,
    },
    /// Activate or inspect domain templates for one project.
    Domain {
        /// Project name from daemon.yaml. Defaults to the current directory.
        #[arg(long, global = true)]
        project: Option<String>,
        /// List, add, or remove a domain.
        #[command(subcommand)]
        action: DomainAction,
    },
    /// Create a minimal .hboard/ and, with --domain, activate templates.
    Init {
        /// TCP port to save in daemon.yaml.
        #[arg(long, value_parser = clap::value_parser!(u16).range(1024..))]
        port: Option<u16>,
        /// Template names to activate, comma-separated or repeated.
        #[arg(long, value_delimiter = ',')]
        domain: Vec<String>,
        /// Template parameter, as key=value. Repeat for each parameter.
        #[arg(long = "param", value_name = "KEY=VALUE")]
        param: Vec<String>,
        /// Project name from daemon.yaml. Defaults to the current directory.
        #[arg(long)]
        project: Option<String>,
    },
    /// Validate .hboard/ configuration.
    Validate,
    /// Manage role tokens. When a daemon answers, these call its owner
    /// routes; otherwise they use the database directly (S3).
    Token {
        /// Create, revoke, list, or rotate a role token.
        #[command(subcommand)]
        action: TokenAction,
    },
    /// one-command agent setup — create (or rotate) a role token through
    /// the running daemon, write the harness files and the grants file, and
    /// print the launch command for one shell.
    Enroll {
        /// The role to enroll (must exist in roles.yaml). Omit with `--all`.
        role: Option<String>,
        /// Enroll every role in roles.yaml, one token each.
        #[arg(long)]
        all: bool,
        /// This machine's name, e.g. laptop.
        #[arg(long)]
        machine: String,
        /// Project to enroll in. Repeat to assign one identity to several projects.
        #[arg(long)]
        project: Vec<String>,
        /// Allowed domains. Repeat or use a comma-separated list.
        #[arg(long)]
        domain: Vec<String>,
        /// Harness files to write: claude-code, codex, or none.
        #[arg(long, default_value = "none")]
        harness: String,
        /// Directory for the harness files (default: `./.hboard/harness`).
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
        /// Shell for the printed environment loader: `bash`, `zsh`, or `fish`.
        /// Defaults to fish when `$SHELL` ends in `fish`, otherwise bash.
        #[arg(long)]
        shell: Option<String>,
    },
    /// Exec a harness with the role token in the environment only.
    Launch {
        /// Role whose `~/.hboard/env/<role>.env` is read.
        role: String,
        /// `claude-code` or `codex`. Defaults to the harness recorded at enroll.
        #[arg(long)]
        harness: Option<String>,
        /// Env file to read. Defaults to `~/.hboard/env/<role>.env`.
        #[arg(long)]
        env_file: Option<String>,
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
    /// one status screen from the running daemon's owner-only
    /// /v1/status (UI secret as cookie). Exit 0 healthy, 2 unreachable.
    Status {
        /// Print the raw JSON instead of the screen.
        #[arg(long)]
        json: bool,
        /// Daemon base URL; defaults to `HBOARD_URL` or <http://127.0.0.1:7878>.
        #[arg(long)]
        url: Option<String>,
    },
    /// consistent backup of a project database (VACUUM INTO).
    Backup {
        /// Project whose database is backed up. Inferred when only one project is configured.
        #[arg(long, conflicts_with = "all")]
        project: Option<String>,
        /// Back up every configured project and the device store.
        #[arg(long)]
        all: bool,
        /// Backup file for one project, or a new directory for --all.
        #[arg(long)]
        out: String,
    },
    /// restore a project database from a backup file.
    Restore {
        /// Project database to replace from the backup.
        #[arg(long)]
        project: String,
        /// Path of the backup file to restore.
        #[arg(long)]
        from: Option<String>,
        /// Target name whose newest mirror set is restored.
        #[arg(long)]
        from_mirror: Option<String>,
        /// Restore even when a daemon holds the database lock.
        #[arg(long)]
        force: bool,
    },
    /// Backup mirror status, a manual snapshot, or a verify.
    Mirror {
        /// Status, run, or verify.
        #[command(subcommand)]
        action: MirrorAction,
    },
    /// Print the meaning of one stable error code from the embedded reference.
    Explain {
        /// Code such as `E-CFG-043` or `E-RUN-007`.
        code: String,
    },
    /// health checks on the daemon home and project databases.
    Doctor {
        /// Check only this project (from daemon.yaml).
        #[arg(long)]
        project: Option<String>,
        /// Print the checks as a JSON array.
        #[arg(long)]
        json: bool,
    },
    /// Export approved design tokens from the project database.
    Tokens {
        /// `export` writes the approved revision.
        #[command(subcommand)]
        action: TokensAction,
    },
    /// Export a project snapshot or domain evaluation examples.
    #[command(subcommand_negates_reqs = true, args_conflicts_with_subcommands = true)]
    Export {
        /// Export format other than the project snapshot.
        #[command(subcommand)]
        action: Option<ExportAction>,
        /// Project whose board is exported. Inferred when only one project is configured.
        #[arg(long)]
        project: Option<String>,
        /// Output directory, or a .json file when the path ends in .json.
        #[arg(long, required = true)]
        out: Option<String>,
        /// Export only events with seq greater than this.
        #[arg(long)]
        since: Option<i64>,
    },
    /// mint a pairing code on the running daemon and print the link (and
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
    /// List passed questions, or answer one, through the owner routes.
    Questions {
        /// List, or answer one question.
        #[command(subcommand)]
        action: QuestionsAction,
        /// Daemon base URL; defaults to the running daemon or `HBOARD_URL`.
        #[arg(long, global = true)]
        url: Option<String>,
    },
    /// list paired devices, or revoke one.
    Devices {
        /// List paired devices, or revoke one.
        #[command(subcommand)]
        action: DevicesAction,
        /// Daemon base URL; defaults to the running daemon or `HBOARD_URL`.
        #[arg(long, global = true)]
        url: Option<String>,
    },
}

/// Actions available for an isolated demo.
#[derive(Debug, Subcommand)]
pub enum DemoAction {
    /// Stop the daemon belonging to a home created by the demo script.
    Stop {
        /// Isolated home printed by the demo script.
        #[arg(long)]
        home: std::path::PathBuf,
    },
}

/// Owner-local runner commands.
#[derive(Debug, clap::Subcommand)]
pub enum RunnerAction {
    /// Drive configured sessions until stopped.
    Run,
    /// Create the persistent runner stop marker.
    Stop,
    /// Clear the stop marker so a subsequent run can start.
    Resume,
}

/// `mirror` subcommands.
#[derive(Debug, Subcommand)]
pub enum MirrorAction {
    /// Print each target's name, type, and the newest set.
    Status,
    /// Snapshot every project database now.
    Run,
    /// Restore the newest set into a temporary directory and check it.
    Verify,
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

/// `tokens export` writes the approved design revision. This is not `token`.
#[derive(Debug, Subcommand)]
pub enum TokensAction {
    /// Write the approved design tokens to stdout.
    Export {
        /// Project whose approved design is exported.
        #[arg(long)]
        project: String,
        /// Output format: `json`, `css`, or `dtcg`.
        #[arg(long)]
        format: String,
        /// Approved revision id. Required when several designs are approved.
        #[arg(long)]
        revision: Option<String>,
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
        /// Allowed domains. Repeat or use a comma-separated list.
        #[arg(long)]
        domain: Vec<String>,
        /// force the direct database path even when a daemon answers
        /// (prints a stderr warning and one `{"event":"direct_db"}` line).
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
        /// force the direct database path.
        #[arg(long)]
        direct: bool,
    },
    /// list role tokens (never prints a secret, only hashes stay in the db).
    #[command(visible_alias = "show")]
    List {
        /// Limit the list to this project.
        #[arg(long)]
        project: Option<String>,
        /// force the direct database path.
        #[arg(long)]
        direct: bool,
    },
    /// rotate: issue a new token for role+machine and revoke the old one.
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
        /// force the direct database path.
        #[arg(long)]
        direct: bool,
    },
}

#[cfg(test)]
mod help_tests {
    use super::Cli;
    use clap::{Command, CommandFactory as _};

    fn collect(cmd: &Command, prefix: &str, out: &mut Vec<(String, String)>) {
        let mut owned = cmd.clone();
        let text = owned.render_help().to_string();
        out.push((prefix.to_string(), text));
        for sub in cmd.get_subcommands() {
            let name = if prefix.is_empty() {
                sub.get_name().to_string()
            } else {
                format!("{prefix}-{}", sub.get_name())
            };
            collect(sub, &name, out);
        }
    }

    #[test]
    fn help_snapshots_hide_ticket_labels_and_broken_markdown() {
        let mut pages = Vec::new();
        collect(&Cli::command(), "", &mut pages);
        // Cargo runs unit tests from the package root.
        let dir = std::path::Path::new("tests/snapshots");
        for (name, text) in pages {
            for label in ["S2:", "S3:", "S5:", "B5:", "H6:", "H7:", "B8:", "{`"] {
                assert!(!text.contains(label), "{name} contains {label}");
            }
            let file = if name.is_empty() { "root" } else { &name };
            let path = dir.join(format!("{file}-help.txt"));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "{file}");
        }
    }
}
