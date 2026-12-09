//! S2: `hboard up` support — init from the embedded examples tree, the
//! daemon.addr discovery file, and the shared URL resolution order:
//! `--url`, then `HBOARD_URL`, then `daemon.addr` **if it answers**, then
//! `listen` from daemon.yaml, then `http://127.0.0.1:7878`.

use hboard_core::config::daemon::DaemonConfig;
use hboard_core::config::routing::{validate_routing, AdapterCatalog};
use std::borrow::Cow;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};

include!(concat!(env!("OUT_DIR"), "/examples_hboard.rs"));

/// Returns `$HOME`, or `.` when that variable is unset.
pub fn home_dir() -> PathBuf {
    std::env::var("HOME").map_or_else(|_| PathBuf::from("."), PathBuf::from)
}

/// Returns the relative `.hboard` directory of the current project.
#[must_use]
pub fn hboard_dir() -> PathBuf {
    PathBuf::from(".hboard")
}

/// Write the embedded examples/hboard/ tree (S2: the binary carries it, so
/// src/ never references the manifest dir).
///
/// # Errors
///
/// Returns an I/O error when a parent directory cannot be created or a file
/// cannot be written.
pub fn write_examples(dir: &Path) -> std::io::Result<()> {
    for (rel, bytes) in EXAMPLES_FILES {
        let to = dir.join(rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&to, bytes)?;
    }
    Ok(())
}

/// init for anything missing; never overwrites. Returns a description of
/// each thing created.
///
/// # Errors
///
/// Returns an I/O error when `.hboard/` or `daemon.yaml` cannot be created,
/// and a YAML error when the default daemon config cannot be serialized.
pub fn init_missing() -> Result<Vec<String>, Box<dyn std::error::Error>> {
    init_with_port(None).map(|(created, _)| created)
}

/// Initialize daemon.yaml without creating a project tree in the current directory.
///
/// # Errors
/// Returns an error when the requested port is invalid or unavailable.
pub fn init_daemon_only(
    port: Option<u16>,
) -> Result<(Vec<String>, bool), Box<dyn std::error::Error>> {
    init_with_port_inner(port, false)
}

/// Initialize missing files with an optional fixed daemon port.
/// Returns the files created and whether `daemon.yaml` already existed.
///
/// # Errors
/// Returns an error when the requested port is invalid or unavailable, or
/// initialization fails.
pub fn init_with_port(
    port: Option<u16>,
) -> Result<(Vec<String>, bool), Box<dyn std::error::Error>> {
    init_with_port_inner(port, true)
}

fn init_with_port_inner(
    port: Option<u16>,
    write_project: bool,
) -> Result<(Vec<String>, bool), Box<dyn std::error::Error>> {
    if port.is_some_and(|port| port < 1024) {
        return Err("daemon port must be in 1024..=65535".into());
    }
    let daemon_yaml = home_dir().join(".hboard/daemon.yaml");
    let daemon_exists = daemon_yaml.try_exists()?;
    let listener = if daemon_exists {
        None
    } else {
        Some(reserve_listen_port(port)?)
    };
    let mut created = vec![];
    let dir = hboard_dir();
    if write_project && !dir.exists() {
        crate::domain_templates::write_minimal(&dir)?;
        created.push(".hboard/".to_string());
    }
    if let Some(listener) = listener {
        if let Some(p) = daemon_yaml.parent() {
            std::fs::create_dir_all(p)?;
        }
        let config = DaemonConfig {
            listen: listener.local_addr()?.to_string(),
            ..DaemonConfig::default()
        };
        let yaml = serde_yaml::to_string(&config)?;
        match std::fs::File::create_new(&daemon_yaml) {
            Ok(mut file) => file.write_all(yaml.as_bytes())?,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Ok((created, true));
            }
            Err(error) => return Err(error.into()),
        }
        created.push(daemon_yaml.display().to_string());
    }
    Ok((created, daemon_exists))
}

/// Bind `127.0.0.1:port`. Without a requested port, prefer 20000 to 32000
/// (below the usual ephemeral ranges), then fall back to an OS-assigned port after 64 tries.
///
/// # Errors
/// Returns an error when the requested port is outside 1024..=65535 or cannot be bound.
fn reserve_listen_port(
    port: Option<u16>,
) -> Result<std::net::TcpListener, Box<dyn std::error::Error>> {
    match port {
        Some(port) if port < 1024 => Err("daemon port must be in 1024..=65535".into()),
        Some(port) => std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|error| {
            format!("cannot reserve daemon port {port} on 127.0.0.1: {error}").into()
        }),
        None => {
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.subsec_nanos())
                ^ std::process::id();
            for step in 0..64 {
                let span = u32::from(FIXED_PORTS.end() - FIXED_PORTS.start()) + 1;
                let offset = seed.wrapping_add(step * 7919) % span;
                let port = FIXED_PORTS.start() + u16::try_from(offset).unwrap_or(0);
                if let Ok(listener) = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
                    return Ok(listener);
                }
            }
            Ok(std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?)
        }
    }
}

/// Ports `hboard init` picks from when none is requested.
const FIXED_PORTS: std::ops::RangeInclusive<u16> = 20000..=32000;

/// Returns the path of the `daemon.addr` discovery file under `home`.
#[must_use]
pub fn daemon_addr_path(home: &Path) -> PathBuf {
    home.join(".hboard/daemon.addr")
}

/// Detect unspecified IPs in numeric listen addresses.
pub(crate) fn is_wildcard_listen(listen: &str) -> bool {
    listen
        .parse::<SocketAddr>()
        .is_ok_and(|addr| addr.ip().is_unspecified())
}

fn wildcard_loopback(url: &reqwest::Url) -> Option<IpAddr> {
    match url.host_str() {
        Some("0.0.0.0") => Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        Some("[::]") => Some(IpAddr::V6(Ipv6Addr::LOCALHOST)),
        _ => None,
    }
}

/// A wildcard listener is reachable locally on the loopback address of the
/// same family. Keep the original URL for presentation and configuration.
#[must_use]
pub fn local_probe_url(url: &str) -> Cow<'_, str> {
    let Ok(mut parsed) = reqwest::Url::parse(url) else {
        return Cow::Borrowed(url);
    };
    let Some(loopback) = wildcard_loopback(&parsed) else {
        return Cow::Borrowed(url);
    };
    if parsed.set_ip_host(loopback).is_err() {
        return Cow::Borrowed(url);
    }
    Cow::Owned(parsed.to_string().trim_end_matches('/').to_string())
}

/// Prefer the configured public URL and refuse to display a wildcard.
///
/// # Errors
///
/// Returns an error when the address shown is a wildcard (`0.0.0.0` or `[::]`).
pub fn display_url<'a>(url: &'a str, public_url: Option<&'a str>) -> Result<&'a str, &'static str> {
    let shown = public_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(url);
    let absolute = if shown.contains("://") {
        Cow::Borrowed(shown)
    } else {
        Cow::Owned(format!("http://{shown}"))
    };
    if reqwest::Url::parse(&absolute).is_ok_and(|parsed| wildcard_loopback(&parsed).is_some()) {
        return Err(
            "the address is a wildcard (binds every interface); no usable address can be printed",
        );
    }
    Ok(shown)
}

/// Write the real bound address, one line, mode 600. Called after bind.
///
/// # Errors
///
/// Returns an I/O error when `daemon.addr` cannot be created or written.
pub fn write_daemon_addr(home: &Path, addr: &str) -> std::io::Result<()> {
    let p = daemon_addr_path(home);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&p)?;
        f.write_all(format!("http://{addr}\n").as_bytes())?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&p, format!("http://{}\n", addr))?;
    }
    Ok(())
}

/// Removed on graceful exit; a stale file left by SIGKILL is harmless because
/// it is only trusted after the address answers.
pub fn remove_daemon_addr(home: &Path) {
    let _ = std::fs::remove_file(daemon_addr_path(home));
}

/// Does the URL's address answer TCP at all (300 ms ceiling)?
#[must_use]
pub fn url_answers(url: &str) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    let url = local_probe_url(url.trim());
    let no_scheme = url.split("://").last().unwrap_or(&url);
    let hp = no_scheme.split('/').next().unwrap_or(no_scheme).trim();
    let addrs: Vec<SocketAddr> = match hp.parse::<SocketAddr>() {
        Ok(a) => vec![a],
        Err(_) => match hp.to_socket_addrs() {
            Ok(it) => it.collect(),
            Err(_) => return false,
        },
    };
    let Some(a) = addrs.first() else { return false };
    TcpStream::connect_timeout(a, std::time::Duration::from_millis(300)).is_ok()
}

/// The pure resolution order, factored out for unit tests.
pub fn resolve_url_order(
    explicit: Option<&str>,
    env_url: Option<&str>,
    addr_file: Option<&str>,
    addr_answers: bool,
    listen: Option<&str>,
) -> String {
    if let Some(u) = explicit.filter(|s| !s.is_empty()) {
        return u.trim_end_matches('/').to_string();
    }
    if let Some(u) = env_url.filter(|s| !s.is_empty()) {
        return u.trim_end_matches('/').to_string();
    }
    if addr_answers {
        if let Some(a) = addr_file.map(str::trim).filter(|s| !s.is_empty()) {
            return a.trim_end_matches('/').to_string();
        }
    }
    if let Some(l) = listen.filter(|s| !s.is_empty()) {
        return format!("http://{l}");
    }
    "http://127.0.0.1:7878".to_string()
}

/// Load and check the daemon configuration without resolving any network address.
///
/// # Errors
///
/// Returns the configuration diagnostic if the file or settings are invalid.
pub fn load_probe_config(home: &Path) -> Result<DaemonConfig, String> {
    let path = home.join(".hboard/daemon.yaml");
    // `DaemonConfig::load` also serves offline callers that tolerate an absent
    // file. For a probe, distinguish absence from an unreadable path.
    let exists = path
        .try_exists()
        .map_err(|error| format!("E-CFG-001: read {}: {error}", path.display()))?;
    let cfg = DaemonConfig::load(&path)?;
    hboard_core::config::validator::validate_daemon(&cfg)?;
    crate::api::server::check_listen(&cfg.listen, cfg.listen_all_interfaces)?;
    if exists {
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("E-CFG-001: read {}: {error}", path.display()))?;
        let problems = validate_routing(
            &path.display().to_string(),
            &text,
            &cfg,
            &AdapterCatalog::builtin(),
        );
        if !problems.is_empty() {
            return Err(problems
                .iter()
                .map(|p| format!("{}:{}: {}", p.file, p.line, p.message))
                .collect::<Vec<_>>()
                .join("\n"));
        }
    }
    Ok(cfg)
}

/// Resolve the daemon URL, probing the address file only after validation and
/// only when no explicit override was supplied.
///
/// # Errors
///
/// Returns a configuration error before probing any address.
pub fn resolve_url(explicit: Option<&str>) -> Result<String, String> {
    let home = home_dir();
    let cfg = load_probe_config(&home)?;
    Ok(resolve_validated_url(&home, &cfg, explicit))
}

/// Resolve a daemon URL using the configuration already checked by the caller.
#[must_use]
pub fn resolve_validated_url(home: &Path, cfg: &DaemonConfig, explicit: Option<&str>) -> String {
    let env_url = std::env::var("HBOARD_URL").ok();
    if let Some(url) = explicit
        .filter(|url| !url.is_empty())
        .or_else(|| env_url.as_deref().filter(|url| !url.is_empty()))
    {
        return url.trim_end_matches('/').to_string();
    }
    let addr_file = std::fs::read_to_string(daemon_addr_path(home)).ok();
    let addr = addr_file
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty());
    if addr.is_some_and(|url| url.trim_end_matches('/') == "http://127.0.0.1:7878") {
        eprintln!("daemon.addr points to the default 127.0.0.1:7878; probing it");
    }
    if let Some(url) = addr.filter(|url| url_answers(url)) {
        return url.trim_end_matches('/').to_string();
    }
    configured_url(cfg)
}

/// Return the configured listen URL, announcing the default before use.
#[must_use]
pub fn configured_url(cfg: &DaemonConfig) -> String {
    // A missing file and a file with no listen key both deserialize to the
    // default. Announce it in either case before the caller probes it.
    if cfg.listen == DaemonConfig::default().listen {
        eprintln!("no daemon URL override: using the default {}", cfg.listen);
    }
    format!("http://{}", cfg.listen)
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_port_is_outside_the_ephemeral_ranges() {
        let listener = super::reserve_listen_port(None).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(super::FIXED_PORTS.contains(&port), "{port}");
    }
}
