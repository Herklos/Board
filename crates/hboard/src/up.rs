//! S2: `hboard up` support — init from the embedded examples tree, the
//! daemon.addr discovery file, and the shared URL resolution order:
//! `--url`, then `HBOARD_URL`, then `daemon.addr` **if it answers**, then
//! `listen` from daemon.yaml, then `http://127.0.0.1:7878`.

use hboard_core::config::daemon::DaemonConfig;
use std::io::Write;
use std::path::{Path, PathBuf};

include!(concat!(env!("OUT_DIR"), "/examples_hboard.rs"));

pub fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

pub fn hboard_dir() -> PathBuf {
    PathBuf::from(".hboard")
}

/// Write the embedded examples/hboard/ tree (S2: the binary carries it, so
/// src/ never references the manifest dir).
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
        std::fs::write(
            &daemon_yaml,
            serde_yaml::to_string(&DaemonConfig::default())?,
        )?;
        created.push(daemon_yaml.display().to_string());
    }
    Ok(created)
}

pub fn daemon_addr_path(home: &Path) -> PathBuf {
    home.join(".hboard/daemon.addr")
}

/// W3-3: the address `hboard up` may print. A wildcard listen (0.0.0.0, ::) is
/// not a usable address, so with no `public_url` in daemon.yaml this refuses
/// (Err) and the caller prints a next line asking for public_url instead.
/// With public_url set, that URL is the printed one.
pub fn display_url(url: &str, public_url: Option<&str>) -> Result<String, String> {
    if let Some(p) = public_url.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(p.to_string());
    }
    let no_scheme = url.split("://").nth(1).unwrap_or(url);
    let authority = no_scheme.split('/').next().unwrap_or(no_scheme);
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(rest) = hostport.strip_prefix('[') {
        match rest.find(']') {
            Some(i) => rest[..i].to_string(),
            None => hostport.to_string(),
        }
    } else {
        match hostport.rfind(':') {
            Some(i) if hostport[i + 1..].parse::<u16>().is_ok() => hostport[..i].to_string(),
            _ => hostport.to_string(),
        }
    };
    if host.is_empty() || host == "0.0.0.0" || host == "::" {
        // The wildcard address itself is never printed back (W3-3).
        return Err(
            "the listen address is a wildcard (binds every interface); no usable address can be printed"
                .to_string(),
        );
    }
    Ok(url.to_string())
}

/// Write the real bound address, one line, mode 600. Called after bind.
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
        f.write_all(format!("http://{}\n", addr).as_bytes())?;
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
pub fn url_answers(url: &str) -> bool {
    use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
    let no_scheme = url.trim().split("://").last().unwrap_or(url);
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
        return format!("http://{}", l);
    }
    "http://127.0.0.1:7878".to_string()
}

/// The shared resolution used by up, enroll, status, file and (from S3) token.
pub fn resolve_url(explicit: Option<&str>) -> String {
    let env_url = std::env::var("HBOARD_URL").ok();
    let home = home_dir();
    let addr_file = std::fs::read_to_string(daemon_addr_path(&home)).ok();
    let answers = addr_file.as_deref().map(url_answers).unwrap_or(false);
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
