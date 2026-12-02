//! Harness files derived from `roles.yaml`.
//!
//! Claude Code and Codex both treat these files as permission hints. The
//! comments in the generated text say what each harness actually enforces.
//! Checked 2026-12-02. See DN-51.

use crate::board_tools_for;
use hboard_core::config::workflows::Role;
use std::path::{Path, PathBuf};

/// Claude Code settings for one role. The key set is stable so golden files
/// stay comparable: `_comment`, then `permissions.allow`, then `permissions.deny`.
#[must_use]
pub fn grants_claude_code(role: &Role) -> serde_json::Value {
    let mut allow: Vec<String> = vec!["Read".into()];
    let mut deny: Vec<String> = vec![];
    let has_write = role.tools.iter().any(|t| t == "write");
    let comment = if has_write {
        "Checked 2026-12-02 at code.claude.com/docs/en/permissions: deny is evaluated before allow, so a broad deny Edit would cancel Edit(glob). Edit(glob) only pre-approves that path; other edits still prompt. This file is not an OS sandbox."
    } else {
        "Checked 2026-12-02 at code.claude.com/docs/en/permissions: deny Edit with no Edit allow blocks edits in the permission dialog. This file does not set sandbox.enabled, so it is not an OS sandbox."
    };
    if has_write {
        let glob = role
            .worktree_glob
            .clone()
            .unwrap_or_else(|| ".hboard/worktrees/**".into());
        allow.push(format!("Edit({glob})"));
    } else {
        deny.push("Edit".into());
    }
    if let Some(check) = &role.check {
        allow.push(format!("Bash({check})"));
    }
    for tool in board_tools_for(role) {
        allow.push(format!("mcp__hboard__{tool}"));
    }
    serde_json::json!({
        "permissions": { "deny": deny, "allow": allow },
        "_comment": comment
    })
}

/// Codex config for one role. `sandbox_mode` sits above `[mcp_servers.hboard]`
/// so `enabled_tools` stays inside the server table.
///
/// Codex `workspace-write` makes the whole working directory writable.
/// `writable_roots` only adds directories, so a worktree glob is not a write
/// limit. A role with no `write` tool gets `read-only`. Codex has no
/// `Bash(check)` allow-list, so the role check command is not enforced here.
#[must_use]
pub fn grants_codex(role: &Role, role_name: &str) -> String {
    let tools = board_tools_for(role);
    let tools_list = tools
        .iter()
        .map(|t| format!("\"{t}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let writes = role.tools.iter().any(|t| t == "write");
    let (mode, note) = if writes {
        (
            "workspace-write",
            "Checked 2026-12-02 (developers.openai.com/codex/config-reference): sandbox_mode workspace-write makes the whole working directory writable. writable_roots only adds directories, so the worktree glob is not a write limit.",
        )
    } else {
        (
            "read-only",
            "Checked 2026-12-02 (developers.openai.com/codex/config-reference): sandbox_mode read-only is the write restriction Codex can express. Codex has no Bash(check) allow-list, so the role check command is not enforced by this file.",
        )
    };
    format!(
        "# Guardrail for role '{role_name}', not a security boundary.\n# {note}\nsandbox_mode = \"{mode}\"\n\n[mcp_servers.hboard]\ncommand = \"hboard\"\nargs = [\"mcp\"]\nenv_vars = [\"HBOARD_TOKEN\", \"HBOARD_URL\", \"HBOARD_PROJECT\"]\nenabled_tools = [{tools_list}]\n"
    )
}

/// `.mcp.json` for Claude Code. The token is an environment placeholder.
#[must_use]
pub fn mcp_json_claude_code() -> serde_json::Value {
    serde_json::json!({
        "mcpServers": {
            "hboard": {
                "command": "hboard",
                "args": ["mcp"],
                "env": {
                    "HBOARD_TOKEN": "${HBOARD_TOKEN}",
                    "HBOARD_URL": "${HBOARD_URL:-http://127.0.0.1:7878}",
                    "HBOARD_PROJECT": "${HBOARD_PROJECT:-default}"
                }
            }
        }
    })
}

/// Files written or left alone by one enroll.
#[derive(Debug, Default)]
pub struct PlacedFiles {
    /// Paths created on this call.
    pub written: Vec<String>,
    /// Paths that already existed and were not replaced.
    pub kept: Vec<String>,
}

/// A path as it should appear in a launch command. Relative paths gain `./`.
#[must_use]
pub fn display_path(path: &Path) -> String {
    if path.is_absolute() {
        return path.display().to_string();
    }
    let text = path.display().to_string();
    if text.starts_with("./") {
        text
    } else {
        format!("./{text}")
    }
}

fn place(path: &Path, content: &str, out: &mut PlacedFiles) -> std::io::Result<()> {
    if path.exists() {
        out.kept.push(display_path(path));
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)?;
    out.written.push(display_path(path));
    Ok(())
}

/// `$CODEX_HOME/hboard-<role>.config.toml`, or `~/.codex/` when unset.
#[must_use]
pub fn codex_profile_path(role: &str) -> PathBuf {
    let home = std::env::var_os("CODEX_HOME")
        .map_or_else(|| crate::up::home_dir().join(".codex"), PathBuf::from);
    home.join(format!("hboard-{role}.config.toml"))
}

/// Write the harness files for one role. Existing files are kept.
///
/// Claude Code writes `.mcp.json` and `<role>.settings.json`. Codex writes
/// `<role>.toml` and copies it to the Codex profile path. `codex --config`
/// takes `key=value`, not a file, so the launch command is
/// `codex --profile hboard-<role>`.
///
/// # Errors
///
/// Returns an error when a directory cannot be created or a file cannot be written.
pub fn write_harness_files(
    role_name: &str,
    role: &Role,
    harness: &str,
    dir: &Path,
) -> Result<PlacedFiles, Box<dyn std::error::Error>> {
    let mut out = PlacedFiles::default();
    match harness {
        "claude-code" => {
            let mcp = serde_json::to_string_pretty(&mcp_json_claude_code())?;
            place(&dir.join(".mcp.json"), &format!("{mcp}\n"), &mut out)?;
            let settings = serde_json::to_string_pretty(&grants_claude_code(role))?;
            place(
                &dir.join(format!("{role_name}.settings.json")),
                &format!("{settings}\n"),
                &mut out,
            )?;
        }
        "codex" => {
            let toml = grants_codex(role, role_name);
            let toml_path = dir.join(format!("{role_name}.toml"));
            place(&toml_path, &toml, &mut out)?;
            let profile = codex_profile_path(role_name);
            if toml_path.exists() {
                let body = std::fs::read_to_string(&toml_path)?;
                place(&profile, &body, &mut out)?;
            }
        }
        "none" => {}
        other => return Err(format!("unsupported harness '{other}'").into()),
    }
    Ok(out)
}

/// The argv of the harness, without the token.
///
/// # Errors
///
/// Returns an error when `harness` is not `claude-code` or `codex`.
pub fn launch_argv(
    harness: &str,
    role: &str,
    settings_display: &str,
) -> Result<Vec<String>, String> {
    match harness {
        "claude-code" => Ok(vec![
            "claude".into(),
            "--settings".into(),
            settings_display.into(),
        ]),
        "codex" => Ok(vec![
            "codex".into(),
            "--profile".into(),
            format!("hboard-{role}"),
        ]),
        other => Err(format!("unsupported harness '{other}'")),
    }
}

/// Join argv for a shell command. Values with spaces are single-quoted.
#[must_use]
pub fn shell_join(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.contains([' ', '\t', '\'', '"']) {
                format!("'{}'", arg.replace('\'', "'\\''"))
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
