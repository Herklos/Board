//! First-run checks: daemon home versus a project, stale daemons, shell
//! output, private env files, and bind warnings. No new dependency.

use hboard_core::config::daemon::DaemonConfig;
use hboard_core::config::validator::Problem;
use hboard_core::config::workflows::BoardConfig;
use std::path::{Path, PathBuf};

/// Printed when the current directory's `.hboard` is the daemon home.
pub const DAEMON_HOME_MESSAGE: &str = "this directory's .hboard is the daemon home, not a project; run from a project directory, run hboard init in an empty one, or add a projects: entry with repo_path to ~/.hboard/daemon.yaml";

/// Exit 2 when this process is standing in the daemon home.
pub fn ensure_project_cwd() {
    if cwd_is_daemon_home() {
        eprintln!("{DAEMON_HOME_MESSAGE}");
        std::process::exit(2);
    }
}

/// True when `cwd/.hboard` is `~/.hboard`, or holds daemon files.
///
/// Running from `$HOME` counts even when `.hboard` does not exist yet:
/// `init` would otherwise create the example tree inside the daemon home.
#[must_use]
pub fn cwd_is_daemon_home() -> bool {
    let Ok(cwd) = std::env::current_dir() else {
        return false;
    };
    let Ok(cwd) = cwd.canonicalize() else {
        return false;
    };
    let home = crate::up::home_dir();
    if home.canonicalize().ok().as_ref() == Some(&cwd) {
        return true;
    }
    let dir = cwd.join(".hboard");
    if !dir.exists() {
        return false;
    }
    if let (Ok(dir_c), Ok(home_c)) = (dir.canonicalize(), home.join(".hboard").canonicalize()) {
        if dir_c == home_c {
            return true;
        }
    }
    dir.join("daemon.yaml").is_file()
        || dir.join("devices.db").is_file()
        || dir.join("tokens.db").is_file()
}

/// `dir/file` as an absolute path. A relative `dir` is joined to the cwd.
#[must_use]
pub fn absolute_config_file(dir: &Path, file: &str) -> PathBuf {
    let joined = dir.join(file);
    if joined.is_absolute() {
        return joined;
    }
    match std::env::current_dir() {
        Ok(cwd) => cwd.join(joined),
        Err(_) => joined,
    }
}

/// Prefix relative problem paths with the absolute `.hboard` directory.
#[must_use]
pub fn qualify_problems(dir: &Path, problems: Vec<Problem>) -> Vec<Problem> {
    let base = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| dir.to_path_buf(), |cwd| cwd.join(dir))
    };
    problems
        .into_iter()
        .map(|mut problem| {
            let file = Path::new(&problem.file);
            if !file.is_absolute() {
                problem.file = base.join(file).display().to_string();
            }
            problem
        })
        .collect()
}

/// Package version of this binary.
#[must_use]
pub fn our_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Git commit of this binary, with `-dirty` when the tree was dirty.
#[must_use]
pub fn our_commit() -> &'static str {
    concat!(env!("HB_GIT_SHA"), env!("HB_GIT_DIRTY"))
}

/// A running daemon is stale when its version or commit differs.
///
/// An empty commit (an older binary that does not report one) differs.
#[must_use]
pub fn daemon_is_stale(remote_version: &str, remote_commit: &str) -> bool {
    remote_version != our_version() || remote_commit != our_commit()
}

/// One stderr line. Commits are not ordered, so the verb is "differs".
#[must_use]
pub fn stale_line(remote_version: &str, remote_commit: &str) -> String {
    let shown = if remote_commit.is_empty() {
        "(none)"
    } else {
        remote_commit
    };
    format!(
        "hboard: the running daemon differs from this binary ({remote_version} {shown} vs {} {}); run: hboard restart",
        our_version(),
        our_commit()
    )
}

/// Shell the enroll block is printed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// `export KEY='value'`
    Bash,
    /// `set -gx KEY 'value'`
    Fish,
}

/// `--shell` wins. Otherwise fish when `$SHELL`'s file name is `fish`.
///
/// # Errors
///
/// Returns an error when `--shell` is not `bash`, `zsh`, or `fish`.
pub fn detect_shell(explicit: Option<&str>) -> Result<Shell, String> {
    match explicit {
        Some("bash" | "zsh") => Ok(Shell::Bash),
        Some("fish") => Ok(Shell::Fish),
        Some(other) => Err(format!(
            "unsupported shell '{other}'; use bash, zsh, or fish"
        )),
        None => {
            let shell = std::env::var("SHELL").unwrap_or_default();
            let base = Path::new(&shell)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if base == "fish" {
                Ok(Shell::Fish)
            } else {
                Ok(Shell::Bash)
            }
        }
    }
}

/// Render shell-neutral assignments (one per line).
///
/// # Errors
/// Values containing line breaks or NUL cannot be stored.
pub fn env_assignments(pairs: &[(&str, &str)]) -> std::io::Result<String> {
    use std::fmt::Write as _;
    let mut out = String::new();
    for (key, value) in pairs {
        if value.contains(['\n', '\r', '\0']) {
            return Err(std::io::Error::other(format!(
                "{key} cannot be stored as a single assignment"
            )));
        }
        let _ = writeln!(out, "{key}={value}");
    }
    Ok(out)
}

/// Load the neutral file as data, without executing its contents as shell code.
#[must_use]
pub fn env_load_line(shell: Shell, path: &Path) -> String {
    let path = path.to_string_lossy();
    match shell {
        Shell::Bash => {
            let path = path.replace('\'', "'\\''");
            format!(
                r#"while IFS= read -r hboard_line; do case "$hboard_line" in HBOARD_*=*) export "$hboard_line";; esac; done < '{path}'"#
            )
        }
        Shell::Fish => {
            let path = path.replace('\\', "\\\\").replace('\'', "\\'");
            format!(
                r#"while read -l hboard_line; set -l hboard_pair (string split -m 1 '=' -- "$hboard_line"); if string match -q 'HBOARD_*' -- "$hboard_pair[1]"; set -gx $hboard_pair[1] "$hboard_pair[2]"; end; end < '{path}'"#
            )
        }
    }
}

/// Parse `export KEY='v'`, `set -gx KEY 'v'`, and `KEY=v` without a shell.
///
/// # Errors
///
/// Returns an error that names the line number and not the line text.
pub fn parse_env_assignments(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let number = index + 1;
        if let Some(rest) = trimmed.strip_prefix("set -gx ") {
            let Some((key, value)) = rest.split_once(char::is_whitespace) else {
                return Err(format!("line {number}: cannot parse an assignment"));
            };
            out.push((key.trim().to_string(), unquote(value)));
            continue;
        }
        let rest = trimmed.strip_prefix("export ").unwrap_or(trimmed);
        let Some((key, value)) = rest.split_once('=') else {
            return Err(format!("line {number}: cannot parse an assignment"));
        };
        if key.trim().is_empty() {
            return Err(format!("line {number}: cannot parse an assignment"));
        }
        out.push((key.trim().to_string(), unquote(value)));
    }
    Ok(out)
}

fn unquote(value: &str) -> String {
    let trimmed = value.trim();
    let trimmed = trimmed
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .or_else(|| {
            trimmed
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
        })
        .unwrap_or(trimmed);
    trimmed.to_string()
}

/// `~/.hboard/env/<role>.env`, the file `hboard launch` reads.
#[must_use]
pub fn launch_env_path(role: &str) -> PathBuf {
    crate::up::home_dir()
        .join(".hboard")
        .join("env")
        .join(format!("{role}.env"))
}

/// Unix mode bits, or `None` when they cannot be read.
#[must_use]
pub fn private_mode(path: &Path) -> Option<u32> {
    #[cfg(unix)]
    {
        std::fs::metadata(path)
            .ok()
            .map(|meta| private_mode_bits(&meta) & 0o777)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// Unix permission bits, including special bits, from already-checked metadata.
#[cfg(unix)]
#[must_use]
pub fn private_mode_bits(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o7777
}

/// Create `path` as mode 0700.
///
/// # Errors
///
/// Returns an I/O error when the directory cannot be created or its mode set.
pub fn ensure_private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path)?.permissions();
        perms.set_mode(0o700);
        std::fs::set_permissions(path, perms)?;
    }
    Ok(())
}

/// Write `path` as mode 0600. Parents are created with the process umask
/// and are not chmodded, so an `--env-file` in the project tree does not
/// change that directory's mode.
///
/// # Errors
///
/// Returns an I/O error when the file cannot be written.
pub fn write_secret_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(bytes)?;
        let mut perms = file.metadata()?.permissions();
        perms.set_mode(0o600);
        std::fs::set_permissions(path, perms)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

/// Write `path` as mode 0600, creating the parent as mode 0700.
///
/// # Errors
///
/// Returns an I/O error when the file cannot be written.
pub fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(bytes)?;
        let mut perms = file.metadata()?.permissions();
        perms.set_mode(0o600);
        std::fs::set_permissions(path, perms)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

/// Sorted role names in `config_dir`, or a short unreadability note.
#[must_use]
pub fn role_names(config_dir: &Path) -> String {
    match BoardConfig::load(config_dir) {
        Ok(board) => {
            let mut names: Vec<String> = board.roles.roles.keys().cloned().collect();
            names.sort();
            if names.is_empty() {
                "(none)".to_string()
            } else {
                names.join(", ")
            }
        }
        Err(err) => format!("(unreadable: {})", err.replace('\n', " ")),
    }
}

/// One line per project: name, directory, role names.
///
/// An empty `projects:` list names the current directory as the project.
#[must_use]
pub fn project_report_lines(cfg: &DaemonConfig) -> Vec<String> {
    if cfg.projects.is_empty() {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let roles = role_names(Path::new(".hboard"));
        vec![format!(
            "project default: directory {} (the current directory is the project); roles {roles}",
            cwd.display()
        )]
    } else {
        cfg.projects
            .iter()
            .map(|project| {
                let roles = role_names(&crate::config_dir_of(project));
                format!(
                    "project {}: directory {}; roles {roles}",
                    project.name, project.repo_path
                )
            })
            .collect()
    }
}

/// Split `host:port` or `[ipv6]:port`.
#[must_use]
pub fn split_host_port(addr: &str) -> Option<(String, u16)> {
    let addr = addr.trim();
    if let Some(rest) = addr.strip_prefix('[') {
        let (host, port) = rest.split_once("]:")?;
        let port = port.parse().ok()?;
        return Some((host.to_string(), port));
    }
    let (host, port) = addr.rsplit_once(':')?;
    let port = port.parse().ok()?;
    Some((host.to_string(), port))
}

fn norm_host(host: &str) -> String {
    host.trim_matches(['[', ']']).to_ascii_lowercase()
}

fn is_loopback_host(host: &str) -> bool {
    matches!(norm_host(host).as_str(), "127.0.0.1" | "localhost" | "::1")
}

fn is_wildcard_host(host: &str) -> bool {
    matches!(norm_host(host).as_str(), "0.0.0.0" | "::")
}

fn http_host(url: &str) -> Option<String> {
    let absolute = if url.contains("://") {
        url.to_string()
    } else {
        format!("http://{url}")
    };
    reqwest::Url::parse(&absolute)
        .ok()?
        .host_str()
        .map(ToOwned::to_owned)
}

/// Warnings for a non-loopback `public_url` on a loopback bind, and for a
/// running bind that no longer matches `daemon.yaml`. Port 0 is not a mismatch.
#[must_use]
pub fn bind_warnings(
    public_url: Option<&str>,
    configured_listen: &str,
    bound: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(message) = public_on_loopback(public_url, bound) {
        out.push(message);
    }
    if let Some(message) = listen_drift(configured_listen, bound) {
        out.push(message);
    }
    out
}

fn public_on_loopback(public_url: Option<&str>, bound: &str) -> Option<String> {
    let public_url = public_url.map(str::trim).filter(|url| !url.is_empty())?;
    let host = http_host(public_url)?;
    if is_loopback_host(&host) || is_wildcard_host(&host) {
        return None;
    }
    let (bound_host, _) = split_host_port(bound)?;
    if !is_loopback_host(&bound_host) {
        return None;
    }
    Some(format!(
        "hboard: public_url is {public_url} but the daemon is bound to {bound} (loopback only); other devices cannot connect. Set listen to the tailnet address, or to 0.0.0.0 with listen_all_interfaces: true, then run: hboard restart"
    ))
}

fn listen_drift(configured: &str, bound: &str) -> Option<String> {
    let (configured_host, configured_port) = split_host_port(configured)?;
    let (bound_host, bound_port) = split_host_port(bound)?;
    let host_diff = norm_host(&configured_host) != norm_host(&bound_host);
    let port_diff = configured_port != 0 && configured_port != bound_port;
    if !host_diff && !port_diff {
        return None;
    }
    Some(format!(
        "hboard: the running daemon is bound to {bound} but daemon.yaml says {configured}; it was started before the file changed. Run: hboard restart"
    ))
}

/// One line: whether other devices can open this daemon.
#[must_use]
pub fn reachability_line(bound: &str, public_url: Option<&str>) -> String {
    let Some((host, _)) = split_host_port(bound) else {
        return format!("other devices: not reachable (listen {bound})");
    };
    let public_url = public_url.map(str::trim).filter(|url| !url.is_empty());
    if is_loopback_host(&host) {
        let shown = public_url.unwrap_or("unset");
        return format!(
            "other devices: not reachable (listen {bound} is loopback; public_url {shown})"
        );
    }
    if is_wildcard_host(&host) {
        if let Some(url) = public_url {
            if http_host(url).is_some_and(|host| !is_wildcard_host(&host)) {
                return format!("other devices: reachable at {url} (listen {bound})");
            }
        }
        return format!(
            "other devices: not reachable (listen {bound} is a wildcard and public_url is unset)"
        );
    }
    let shown = public_url.map_or_else(|| format!("http://{bound}"), ToOwned::to_owned);
    format!("other devices: reachable at {shown} (listen {bound})")
}

/// How long to wait after SIGTERM: grace plus 5 seconds, clamped to 5..=30.
#[must_use]
pub fn stop_wait_secs(grace: i64) -> u64 {
    let grace = u64::try_from(grace.max(0)).unwrap_or(0);
    grace.saturating_add(5).clamp(5, 30)
}

/// UID of this process, from `id -u`.
#[must_use]
pub fn current_uid() -> Option<u32> {
    let output = std::process::Command::new("id").arg("-u").output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()?.trim().parse().ok()
}

/// UID of `pid`, from `ps`. `None` when the process is gone or `ps` fails.
#[must_use]
pub fn pid_uid(pid: u32) -> Option<u32> {
    let output = std::process::Command::new("ps")
        .args(["-o", "uid=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()?.trim().parse().ok()
}

/// True when `kill -0` says the process exists.
#[must_use]
pub fn pid_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Send SIGTERM. False when `kill` cannot signal the process.
#[must_use]
pub fn signal_term(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// PIDs listening on `port`, from `lsof` when it is installed.
///
/// `None` means `lsof` could not be run, so the caller skips the check.
#[must_use]
pub fn listening_pids(port: u16) -> Option<Vec<u32>> {
    let output = std::process::Command::new("lsof")
        .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-t"])
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).unwrap_or_default();
    let mut pids = Vec::new();
    for line in text.lines() {
        if let Ok(pid) = line.trim().parse() {
            pids.push(pid);
        }
    }
    Some(pids)
}

#[cfg(test)]
mod tests {
    use super::{
        bind_warnings, daemon_is_stale, parse_env_assignments, reachability_line, stop_wait_secs,
    };

    #[test]
    fn port_zero_is_not_a_bind_mismatch() {
        let warnings = bind_warnings(None, "127.0.0.1:0", "127.0.0.1:54321");
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn public_url_on_loopback_warns() {
        let warnings = bind_warnings(
            Some("http://100.64.0.1:7878"),
            "127.0.0.1:7878",
            "127.0.0.1:7878",
        );
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings
                .first()
                .is_some_and(|line| line.contains("hboard restart")),
            "{warnings:?}"
        );
    }

    #[test]
    fn host_change_warns() {
        let warnings = bind_warnings(None, "127.0.0.1:9", "100.64.0.2:9");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings
                .first()
                .is_some_and(|line| line.contains("daemon.yaml")),
            "{warnings:?}"
        );
    }

    #[test]
    fn missing_commit_is_stale() {
        assert!(daemon_is_stale(env!("CARGO_PKG_VERSION"), ""));
    }

    #[test]
    fn same_identity_is_not_stale() {
        assert!(!daemon_is_stale(super::our_version(), super::our_commit()));
    }

    #[test]
    fn reachability_names_loopback() {
        let line = reachability_line("127.0.0.1:9", Some("http://100.64.0.1:9"));
        assert!(line.contains("not reachable"), "{line}");
        assert!(line.contains("127.0.0.1:9"), "{line}");
    }

    #[test]
    fn env_assignments_parse_without_a_shell() {
        let text = "export HBOARD_TOKEN='hb-builder-aa'\nset -gx HBOARD_URL 'http://127.0.0.1:1'\nHBOARD_PROJECT=default\n";
        let pairs = parse_env_assignments(text).unwrap();
        assert_eq!(
            pairs
                .first()
                .map(|(key, value)| (key.as_str(), value.as_str())),
            Some(("HBOARD_TOKEN", "hb-builder-aa"))
        );
        assert_eq!(
            pairs.get(1).map(|(key, _)| key.as_str()),
            Some("HBOARD_URL")
        );
        assert_eq!(
            pairs.get(2).map(|(_, value)| value.as_str()),
            Some("default")
        );
        let Err(err) = parse_env_assignments("not an assignment\n") else {
            panic!("expected a parse error");
        };
        assert!(err.contains("line 1"), "{err}");
        assert!(!err.contains("not an assignment"), "{err}");
    }

    #[test]
    fn wait_is_bounded() {
        assert_eq!(stop_wait_secs(10), 15);
        assert_eq!(stop_wait_secs(0), 5);
        assert_eq!(stop_wait_secs(100), 30);
    }
}
