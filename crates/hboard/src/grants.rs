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
    claude_settings(role, &["hboard".into()])
}

fn claude_settings(role: &Role, servers: &[String]) -> serde_json::Value {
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
    let tools = board_tools_for(role);
    for server in servers {
        allow.extend(tools.iter().map(|tool| format!("mcp__{server}__{tool}")));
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
    codex_project_config(role, role_name, &[], None)
}

pub(crate) fn codex_project_config(
    role: &Role,
    role_name: &str,
    projects: &[String],
    domains: Option<&str>,
) -> String {
    use std::fmt::Write as _;
    let writes = role.tools.iter().any(|t| t == "write");
    let tools = board_tools_for(role);
    let tools_list = tools
        .iter()
        .filter(|tool| writes || tool.as_str() != "submit")
        .map(|t| format!("\"{t}\""))
        .collect::<Vec<_>>()
        .join(", ");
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
    let mut config = format!(
        "# Guardrail for role '{role_name}', not a security boundary.\n# {note}\nsandbox_mode = \"{mode}\"\n"
    );
    let command = "command = \"hboard\"\nargs = [\"mcp\"]";
    if projects.len() < 2 {
        let _ = writeln!(config, "\n[mcp_servers.hboard]\n{command}\nenv_vars = [\"HBOARD_TOKEN\", \"HBOARD_URL\", \"HBOARD_PROJECT\"]\nenabled_tools = [{tools_list}]");
        if let Some(domains) = domains {
            let _ = writeln!(config, "env = {{ HBOARD_DOMAINS = {domains:?} }}");
        }
        return config;
    }
    for project in projects {
        let name = server_name(project);
        // JSON string escaping is valid TOML for printable ASCII project names.
        let project = serde_json::Value::String(project.clone());
        let scope = domains.map_or_else(String::new, |domains| {
            format!(", HBOARD_DOMAINS = {domains:?}")
        });
        let _ = writeln!(config, "\n[mcp_servers.{name}]\n{command}\nenv_vars = [\"HBOARD_TOKEN\", \"HBOARD_URL\"]\nenabled_tools = [{tools_list}]\nenv = {{ HBOARD_PROJECT = {project}{scope} }}");
    }
    config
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

const CLAUDE_ENV_URL: &str = r#"        "HBOARD_URL": "${HBOARD_URL:-http://127.0.0.1:7878}""#;
const CLAUDE_ENV_DOMAINS: &str = r#"        "HBOARD_DOMAINS": "#;

fn unscoped_harness_config(content: &str) -> String {
    use std::fmt::Write as _;
    let mut unscoped = String::new();
    let mut lines = content.lines().peekable();
    while let Some(line) = lines.next() {
        if line.strip_suffix(',') == Some(CLAUDE_ENV_URL)
            && lines
                .peek()
                .is_some_and(|next| next.starts_with(CLAUDE_ENV_DOMAINS))
        {
            lines.next();
            let _ = writeln!(unscoped, "{CLAUDE_ENV_URL}");
        } else if let Some((project, _)) = line.rsplit_once(", HBOARD_DOMAINS = ") {
            let _ = writeln!(unscoped, "{project} }}");
        } else if !(line.starts_with("env = { HBOARD_DOMAINS = ") && line.ends_with(" }")) {
            let _ = writeln!(unscoped, "{line}");
        }
    }
    unscoped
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

fn server_name(project: &str) -> String {
    use std::fmt::Write as _;
    let mut name = "hboard-".to_owned();
    for byte in project.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' {
            name.push(char::from(byte));
        } else {
            let _ = write!(name, "_{byte:02x}");
        }
    }
    name
}

pub(crate) fn claude_project_files(
    role: &Role,
    projects: &[String],
) -> (serde_json::Value, serde_json::Value) {
    if projects.len() < 2 {
        return (mcp_json_claude_code(), grants_claude_code(role));
    }
    let names: Vec<_> = projects
        .iter()
        .map(|project| server_name(project))
        .collect();
    let mut servers = serde_json::Map::new();
    for (name, project) in names.iter().zip(projects) {
        servers.insert(
            name.clone(),
            serde_json::json!({
                "command": "hboard",
                "args": ["mcp"],
                "env": {
                    "HBOARD_TOKEN": "${HBOARD_TOKEN}",
                  "HBOARD_URL": "${HBOARD_URL:-http://127.0.0.1:7878}",
                    "HBOARD_PROJECT": project
                }
            }),
        );
    }
    (
        serde_json::json!({"mcpServers": servers}),
        claude_settings(role, &names),
    )
}

const LOOP_HOOKS: [(&str, &str, Option<&str>); 2] = [
    ("Stop", "hboard hook stop", None),
    (
        "SessionStart",
        "hboard hook session-start",
        Some("startup|resume|compact"),
    ),
];

fn loop_hook_command(command: &str, user_scope: bool) -> String {
    if user_scope {
        format!(r#"exec sh -c 'test -z "$HBOARD_TOKEN" || exec {command}'"#)
    } else {
        format!("exec {command}")
    }
}

pub(crate) fn has_loop_hooks(path: &Path, user_scope: bool) -> bool {
    let Some(settings) = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
    else {
        return false;
    };
    LOOP_HOOKS.iter().any(|(event, command, _)| {
        let expected = loop_hook_command(command, user_scope);
        settings
            .pointer(&format!("/hooks/{event}"))
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|group| group.get("hooks").and_then(serde_json::Value::as_array))
            .flatten()
            .any(|handler| {
                handler.get("command").and_then(serde_json::Value::as_str)
                    == Some(expected.as_str())
            })
    })
}

/// Merge the enrolled loop hooks into `settings`. Enroll writes this and
/// doctor compares against it, so the two cannot drift (WO-32).
pub(crate) fn with_loop_hooks(
    mut settings: serde_json::Value,
    user_scope: bool,
) -> Result<serde_json::Value, String> {
    let root = settings
        .as_object_mut()
        .ok_or("expected a settings object")?;
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or("expected a hooks object")?;
    for (event, command, matcher) in LOOP_HOOKS {
        let direct = loop_hook_command(command, false);
        // Codex can launch commands through the user's shell, including fish.
        // Keep the environment test in POSIX sh and preserve the parent pid.
        let guarded = loop_hook_command(command, true);
        let groups = hooks
            .entry(event)
            .or_insert_with(|| serde_json::json!([]))
            .as_array_mut()
            .ok_or("expected hook matcher groups")?;
        groups.retain_mut(|group| {
            let Some(handlers) = group
                .get_mut("hooks")
                .and_then(serde_json::Value::as_array_mut)
            else {
                return true;
            };
            let before = handlers.len();
            handlers.retain(|handler| {
                handler
                    .get("command")
                    .and_then(serde_json::Value::as_str)
                    .is_none_or(|value| value != command && value != direct && value != guarded)
            });
            handlers.len() == before || !handlers.is_empty()
        });
        let handler = serde_json::json!({
            "type": "command", "command": if user_scope { guarded } else { direct }, "timeout": 10
        });
        let group = match matcher {
            Some(matcher) => serde_json::json!({"matcher": matcher, "hooks": [handler]}),
            None => serde_json::json!({"hooks": [handler]}),
        };
        groups.push(group);
    }
    Ok(settings)
}

fn read_existing(path: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(body) => Ok(Some(body)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn update_hooks(
    path: &Path,
    fallback: &str,
    out: &mut PlacedFiles,
) -> Result<(), Box<dyn std::error::Error>> {
    let existing = read_existing(path)?;
    let before: serde_json::Value = serde_json::from_str(existing.as_deref().unwrap_or(fallback))?;
    let after = with_loop_hooks(before.clone(), path.ends_with("hooks.json"))?;
    if existing.is_some() && before == after {
        out.kept.push(display_path(path));
        return Ok(());
    }
    let body = format!("{}\n", serde_json::to_string_pretty(&after)?);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, body)?;
    out.written.push(display_path(path));
    Ok(())
}

/// Planned harness files for one role. Multi-project configs must agree with
/// existing files before enrollment mints a credential.
#[derive(Debug)]
pub struct HarnessFiles {
    files: Vec<(PathBuf, String)>,
    multi: bool,
    manage_domains: bool,
    hook_file: Option<(PathBuf, String)>,
}

impl HarnessFiles {
    /// Prepare harness output and check for conflicting multi-project configs.
    ///
    /// # Errors
    ///
    /// Returns an error for an unsupported harness or conflicting config.
    pub fn prepare(
        role_name: &str,
        role: &Role,
        harness: &str,
        dir: &Path,
        projects: &[String],
        domains: Option<&str>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::prepare_files(role_name, role, harness, dir, projects, domains, true)
    }

    fn prepare_files(
        role_name: &str,
        role: &Role,
        harness: &str,
        dir: &Path,
        projects: &[String],
        domains: Option<&str>,
        manage_domains: bool,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut projects = projects.to_vec();
        projects.sort();
        let mut hook_file = None;
        let files = match harness {
            "claude-code" => {
                let (mcp, settings) = claude_project_files(role, &projects);
                let mut mcp = serde_json::to_string_pretty(&mcp)?;
                if let Some(domains) = domains {
                    // HBOARD_URL is the last existing key in every server's env.
                    // Append the scope after it while preserving the original order.
                    let scope = serde_json::to_string(domains)?;
                    mcp = mcp.replace(
                        CLAUDE_ENV_URL,
                        &format!("{CLAUDE_ENV_URL},\n{CLAUDE_ENV_DOMAINS}{scope}"),
                    );
                }
                hook_file = Some((
                    dir.join(format!("{role_name}.settings.json")),
                    settings.to_string(),
                ));
                vec![(dir.join(".mcp.json"), format!("{mcp}\n"))]
            }
            "codex" => vec![(
                dir.join(format!("{role_name}.toml")),
                codex_project_config(role, role_name, &projects, domains),
            )],
            "none" => vec![],
            other => return Err(format!("unsupported harness '{other}'").into()),
        };
        let mut plan = Self {
            files,
            multi: projects.len() > 1,
            manage_domains,
            hook_file,
        };
        if harness == "codex" {
            if let Some((path, generated)) = plan.files.first() {
                let profile = codex_profile_path(role_name);
                let body = if domains.is_none() && !plan.multi && path.exists() && !profile.exists()
                {
                    let existing = std::fs::read_to_string(path)?;
                    if manage_domains && existing.contains("HBOARD_DOMAINS") {
                        generated.clone()
                    } else {
                        existing
                    }
                } else {
                    generated.clone()
                };
                plan.hook_file = Some((profile.with_file_name("hooks.json"), "{}".into()));
                plan.files.push((profile, body));
            }
        }
        plan.check()?;
        Ok(plan)
    }

    fn check(&self) -> Result<(), Box<dyn std::error::Error>> {
        if let Some((path, _)) = &self.hook_file {
            if let Some(existing) = read_existing(path)? {
                let value: serde_json::Value = serde_json::from_str(&existing)?;
                with_loop_hooks(value, path.ends_with("hooks.json"))?;
            }
        }
        for (path, body) in &self.files {
            if let Some(existing) = read_existing(path)? {
                self.update_scope(path, &existing, body)?;
            }
        }
        Ok(())
    }

    fn update_scope(
        &self,
        path: &Path,
        existing: &str,
        body: &str,
    ) -> Result<bool, std::io::Error> {
        if existing == body {
            return Ok(false);
        }
        let has_scope = self.manage_domains
            && (existing.contains("HBOARD_DOMAINS") || body.contains("HBOARD_DOMAINS"));
        if has_scope && unscoped_harness_config(existing) == unscoped_harness_config(body) {
            return Ok(true);
        }
        if self.multi || has_scope {
            return Err(std::io::Error::other(format!(
                "move {} before enrolling with these projects or domains",
                path.display()
            )));
        }
        Ok(false)
    }

    /// Write generated files and report existing ones.
    ///
    /// # Errors
    ///
    /// Returns an error when the files conflict or cannot be written.
    pub fn write(&self) -> Result<PlacedFiles, Box<dyn std::error::Error>> {
        self.check()?;
        let mut out = PlacedFiles::default();
        for (path, body) in &self.files {
            if let Some(existing) = read_existing(path)? {
                if self.update_scope(path, &existing, body)? {
                    std::fs::write(path, body)?;
                    out.written.push(display_path(path));
                    continue;
                }
            }
            place(path, body, &mut out)?;
        }
        if let Some((path, fallback)) = &self.hook_file {
            update_hooks(path, fallback, &mut out)?;
        }
        Ok(out)
    }
}

/// Write single-project harness files for one role, keeping existing files.
///
/// # Errors
///
/// Returns an error when the harness is unsupported or the files cannot be written.
pub fn write_harness_files(
    role_name: &str,
    role: &Role,
    harness: &str,
    dir: &Path,
) -> Result<PlacedFiles, Box<dyn std::error::Error>> {
    HarnessFiles::prepare_files(role_name, role, harness, dir, &[], None, false)?.write()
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

#[cfg(test)]
mod loop_hook_detection {
    /// WO-31: doctor recognises the exact commands enroll writes, per scope.
    #[test]
    fn has_loop_hooks_matches_the_written_scope_only() {
        let dir = std::env::temp_dir().join(format!("hboard-wo31-hooks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for user_scope in [false, true] {
            let path = dir.join(if user_scope {
                "hooks.json"
            } else {
                "builder.settings.json"
            });
            let written = super::with_loop_hooks(serde_json::json!({}), user_scope).unwrap();
            std::fs::write(&path, written.to_string()).unwrap();
            assert!(super::has_loop_hooks(&path, user_scope));
            assert!(!super::has_loop_hooks(&path, !user_scope));
        }
        let custom = dir.join("custom.json");
        std::fs::write(
            &custom,
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo hboard"}]}]}}"#,
        )
        .unwrap();
        assert!(!super::has_loop_hooks(&custom, false));
        assert!(!super::has_loop_hooks(&dir.join("missing.json"), false));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
