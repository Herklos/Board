//! S2: `hboard up` support — init from the embedded examples tree, the
//! daemon.addr discovery file, and the shared URL resolution order:
//! `--url`, then `HBOARD_URL`, then `daemon.addr` **if it answers**, then
//! `listen` from daemon.yaml, then `http://127.0.0.1:7878`.

use hboard_core::config::daemon::DaemonConfig;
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
    let mut created = vec![];
    let dir = hboard_dir();
    if !dir.exists() {
        write_examples(&dir)?;
        created.push(".hboard/".to_string());
    }
    let daemon_yaml = home_dir().join(".hboard/daemon.yaml");
    if !daemon_yaml.exists() {
        if let Some(p) = daemon_yaml.parent() {
            std::fs::create_dir_all(p)?;
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let config = DaemonConfig {
            listen: listener.local_addr()?.to_string(),
            ..DaemonConfig::default()
        };
        std::fs::write(&daemon_yaml, serde_yaml::to_string(&config)?)?;
        created.push(daemon_yaml.display().to_string());
    }
    Ok(created)
}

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

/// The shared resolution used by up, enroll, status, file and (from S3) token.
pub fn resolve_url(explicit: Option<&str>) -> String {
    let env_url = std::env::var("HBOARD_URL").ok();
    let home = home_dir();
    let addr_file = std::fs::read_to_string(daemon_addr_path(&home)).ok();
    let answers = addr_file.as_deref().is_some_and(url_answers);
    let listen = DaemonConfig::load(&home.join(".hboard/daemon.yaml"))
        .ok()
        .map(|c| c.listen);
    resolve_url_order(
        explicit,
        env_url.as_deref(),
        addr_file.as_deref(),
        answers,
        listen.as_deref(),
    )
}
