use super::{routes, Failure, VERSION};
use serde::{Deserialize, Serialize};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

pub(in crate::runner) fn path(root: &Path, instance: &str, project: &str, role: &str) -> PathBuf {
    legacy_path(&root.join("runner"), instance, project, role)
}

pub(in crate::runner) fn legacy_path(
    root: &Path,
    instance: &str,
    project: &str,
    role: &str,
) -> PathBuf {
    let instance = if crate::runner::config::identifier(instance) {
        std::borrow::Cow::Borrowed(instance)
    } else {
        std::borrow::Cow::Owned(format!("~{}", hex::encode(instance)))
    };
    root.join(format!("opencode.{instance}.{project}.{role}.json"))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    pub(super) pid: u32,
    pub(super) port: u16,
    started_at: u64,
    pub(super) version: String,
}

const INSPECT: Failure = Failure::OpenCode("E-RUN-120");
const DOUBT: Failure = Failure::OpenCode("E-RUN-121");
const STOP: Failure = Failure::OpenCode("E-RUN-122");

fn inspect(command: &str, args: &[&str]) -> Result<std::process::Output, Failure> {
    std::process::Command::new(command)
        .args(args)
        .env_clear()
        .output()
        .map_err(|_redacted| INSPECT)
}

fn socket_fields(pid: u32, args: &[&str]) -> Result<String, Failure> {
    let tool = ["/usr/sbin/lsof", "/usr/bin/lsof"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .ok_or(INSPECT)?;
    let mut flags = vec!["-nP", "-a", "-p"];
    let pid = pid.to_string();
    flags.push(&pid);
    flags.extend_from_slice(args);
    flags.push("-Fn");
    let output = inspect(tool, &flags)?;
    if !output.stderr.is_empty() || !matches!(output.status.code(), Some(0 | 1)) {
        return Err(INSPECT);
    }
    String::from_utf8(output.stdout).map_err(|_redacted| INSPECT)
}

fn opencode(executable: &str) -> bool {
    Path::new(executable)
        .file_name()
        .is_some_and(|name| name == "opencode")
}

fn matches_process(pid: u32, started: u64) -> Result<bool, Failure> {
    Ok(process_named(pid, true)?
        .is_some_and(|(at, name)| at.abs_diff(started) <= 2 && opencode(&name)))
}

async fn identical(pid: u32, started: u64, port: u16, cwd: Option<&Path>) -> Result<bool, Failure> {
    if port == 0 || !matches_process(pid, started)? {
        return Ok(false);
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(2))
        .build()
        .map_err(|_redacted| INSPECT)?;
    let protected = client
        .get(format!("http://127.0.0.1:{port}{}", routes::HEALTH))
        .send()
        .await
        .is_ok_and(|response| response.status() == reqwest::StatusCode::UNAUTHORIZED);
    let address = format!("n127.0.0.1:{port}");
    if !protected
        || !socket_fields(pid, &["-iTCP", "-sTCP:LISTEN"])?
            .lines()
            .any(|line| line == address)
    {
        return Ok(false);
    }
    if let Some(cwd) = cwd {
        if !socket_fields(pid, &["-d", "cwd"])?
            .lines()
            .filter_map(|line| line.strip_prefix('n'))
            .any(|directory| Path::new(directory) == cwd)
        {
            return Ok(false);
        }
    }
    matches_process(pid, started)
}

async fn stop(pid: u32, started: u64, port: u16, cwd: Option<&Path>) -> Result<(), Failure> {
    if !identical(pid, started, port, cwd).await? {
        return Err(DOUBT);
    }
    if !inspect("/bin/kill", &["-TERM", &pid.to_string()])?
        .status
        .success()
    {
        return Err(STOP);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while let Some((at, _)) = process(pid).map_err(|_redacted| STOP)? {
        if at.abs_diff(started) > 2 {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(STOP);
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    Ok(())
}

pub(super) async fn recover_fence(path: &Path, cwd: &Path) -> Result<bool, Failure> {
    super::super::durable::read_private(path).map_err(|_redacted| DOUBT)?;
    let since = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .map_err(|_redacted| DOUBT)?
        .duration_since(UNIX_EPOCH)
        .map_err(|_redacted| DOUBT)?
        .as_secs();
    let cwd = cwd.canonicalize().map_err(|_redacted| DOUBT)?;
    let uid = inspect("/usr/bin/id", &["-u"])?;
    if !uid.status.success() {
        return Err(INSPECT);
    }
    let uid = std::str::from_utf8(&uid.stdout)
        .map_err(|_redacted| INSPECT)?
        .trim();
    let mut list_args = vec!["-x", "-U", uid, "-o", "pid=", "-o", "comm="];
    if cfg!(target_os = "macos") {
        list_args.push("-c");
    }
    let listing = inspect("/bin/ps", &list_args)?;
    if !listing.status.success() {
        return Err(INSPECT);
    }
    let listing = std::str::from_utf8(&listing.stdout).map_err(|_redacted| INSPECT)?;
    let mut candidate = None;
    for line in listing.lines() {
        let (pid, name) = line.trim().split_once(char::is_whitespace).ok_or(INSPECT)?;
        if !opencode(name.trim()) {
            continue;
        }
        let pid = pid.parse().map_err(|_redacted| INSPECT)?;
        let Some((started, name)) = process_named(pid, true)? else {
            continue;
        };
        if !opencode(&name) || started.saturating_add(2) < since {
            continue;
        }
        let directories = socket_fields(pid, &["-d", "cwd"])?;
        let Some(directory) = directories.lines().find_map(|line| line.strip_prefix('n')) else {
            if process_named(pid, true)?.is_none() {
                continue;
            }
            return Err(DOUBT);
        };
        if Path::new(directory) != cwd {
            continue;
        }
        if started < since {
            return Err(DOUBT);
        }
        if candidate.replace((pid, started)).is_some() {
            return Err(DOUBT);
        }
    }
    if let Some((pid, started)) = candidate {
        let sockets = socket_fields(pid, &["-iTCP", "-sTCP:LISTEN"])?;
        let mut ports = sockets
            .lines()
            .filter_map(|line| line.strip_prefix("n127.0.0.1:"));
        let port = ports
            .next()
            .and_then(|port| port.parse().ok())
            .ok_or(DOUBT)?;
        if ports.next().is_some() {
            return Err(DOUBT);
        }
        stop(pid, started, port, Some(&cwd)).await?;
    }
    if candidate.is_none() {
        std::fs::remove_file(path).map_err(|_redacted| DOUBT)?;
    }
    Ok(candidate.is_some())
}

impl State {
    pub(super) async fn confirm(&self) -> Result<(), Failure> {
        if identical(self.pid, self.started_at, self.port, None).await? {
            Ok(())
        } else {
            Err(DOUBT)
        }
    }

    pub(super) async fn stop(&self) -> Result<(), Failure> {
        stop(self.pid, self.started_at, self.port, None).await
    }
}

pub(super) fn remove(path: &Path) -> Result<(), Failure> {
    std::fs::remove_file(path).map_err(|_redacted| STOP)?;
    std::fs::remove_file(path.with_extension("identity")).map_err(|_redacted| STOP)
}

pub(super) fn read_live(path: &Path) -> Result<Option<State>, Failure> {
    let refused = |_| Failure::OpenCode("E-RUN-106");
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(refused(error)),
    };
    if !meta.is_file() || meta.permissions().mode() & 0o777 != 0o600 {
        return Err(Failure::OpenCode("E-RUN-106"));
    }
    let body = std::fs::read(path).map_err(refused)?;
    let state: State =
        serde_json::from_slice(&body).map_err(|_redacted| Failure::OpenCode("E-RUN-106"))?;
    let identity = path.with_extension("identity");
    let expected = super::super::durable::read_private(&identity).map_err(refused)?;
    if process(state.pid)?.is_some_and(|(started, executable)| {
        started.abs_diff(state.started_at) <= 2 && executable.as_bytes() == expected
    }) {
        return Ok(Some(state));
    }
    std::fs::remove_file(path).map_err(refused)?;
    std::fs::remove_file(identity).map_err(refused)?;
    Ok(None)
}

fn process(pid: u32) -> Result<Option<(u64, String)>, Failure> {
    process_named(pid, false)
}

fn process_named(pid: u32, kernel_name: bool) -> Result<Option<(u64, String)>, Failure> {
    let refused = if kernel_name {
        INSPECT
    } else {
        Failure::OpenCode("E-RUN-106")
    };
    if pid == 0 || pid > i32::MAX.unsigned_abs() {
        return Ok(None);
    }
    let mut command = std::process::Command::new("/bin/ps");
    if kernel_name && cfg!(target_os = "macos") {
        command.arg("-c");
    }
    let output = command
        .args([
            "-ww",
            "-p",
            &pid.to_string(),
            "-o",
            "stat=",
            "-o",
            "etime=",
            "-o",
            "comm=",
        ])
        .env_clear()
        .output()
        .map_err(|_redacted| refused)?;
    if !output.status.success() && output.stdout.is_empty() && output.stderr.is_empty() {
        return Ok(None);
    }
    if !output.status.success() {
        return Err(refused);
    }
    let text = std::str::from_utf8(&output.stdout)
        .map_err(|_redacted| refused)?
        .trim();
    let (status, rest) = text.split_once(char::is_whitespace).ok_or(refused)?;
    if status.starts_with('Z') {
        return Ok(None);
    }
    let (elapsed, executable) = rest
        .trim_start()
        .split_once(char::is_whitespace)
        .ok_or(refused)?;
    let (days, clock) = elapsed.split_once('-').unwrap_or(("0", elapsed));
    let seconds = clock
        .split(':')
        .try_fold(0_u64, |total, part| {
            let value = part.parse::<u64>().ok()?;
            total.checked_mul(60)?.checked_add(value)
        })
        .ok_or(refused)?;
    let age = days
        .parse::<u64>()
        .map_err(|_redacted| refused)?
        .saturating_mul(86_400)
        .saturating_add(seconds);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_redacted| refused)?
        .as_secs();
    Ok(Some((
        now.saturating_sub(age),
        executable.trim().to_owned(),
    )))
}

pub(super) fn publish(path: &Path, pid: u32, port: u16) -> Result<(), Failure> {
    let refused = |_| Failure::OpenCode("E-RUN-073");
    let (started_at, executable) = process(pid)?.ok_or(Failure::OpenCode("E-RUN-073"))?;
    super::super::durable::atomic(&path.with_extension("identity"), executable.as_bytes())
        .map_err(refused)?;
    let state = State {
        pid,
        port,
        started_at,
        version: VERSION.into(),
    };
    let body = serde_json::to_vec(&state).map_err(|_redacted| Failure::OpenCode("E-RUN-073"))?;
    super::super::durable::atomic(path, &body).map_err(refused)
}

pub(in crate::runner) enum Health {
    Absent,
    Stale,
    Protected,
}

pub(in crate::runner) async fn probe(
    path: &Path,
    client: Option<&reqwest::Client>,
) -> Result<Health, &'static str> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Health::Absent),
        Err(_) => return Err("E-RUN-084"),
    };
    if !metadata.is_file() || metadata.permissions().mode() & 0o777 != 0o600 {
        return Err("E-RUN-084");
    }
    let body = match std::fs::read(path) {
        Ok(body) => body,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Health::Absent),
        Err(_) => return Err("E-RUN-084"),
    };
    let value: serde_json::Value =
        serde_json::from_slice(&body).map_err(|_redacted| "E-RUN-084")?;
    if value.is_object() && value.get("pid").is_none_or(serde_json::Value::is_null) {
        return Ok(Health::Stale);
    }
    let state: State = serde_json::from_value(value).map_err(|_redacted| "E-RUN-084")?;
    if state.pid == 0 || state.pid > i32::MAX.unsigned_abs() {
        return Ok(Health::Stale);
    }
    if !tokio::process::Command::new("/bin/kill")
        .args(["-0", &state.pid.to_string()])
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map_err(|_redacted| "E-RUN-084")?
        .success()
    {
        return Ok(Health::Stale);
    }
    if state.port == 0 {
        return Err("E-RUN-084");
    }
    let response = client
        .ok_or("E-RUN-086")?
        .get(format!("http://127.0.0.1:{}{}", state.port, routes::HEALTH))
        .send()
        .await
        .map_err(|_redacted| "E-RUN-086")?;
    match response.status() {
        reqwest::StatusCode::UNAUTHORIZED => Ok(Health::Protected),
        status if status.is_success() => Err("E-RUN-087"),
        _ => Err("E-RUN-088"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn recovery_identity_checks_executable_time_and_owned_loopback_port() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let current = std::process::id();
        let (now, _) = process(current).unwrap().unwrap();
        assert!(!matches_process(current, now).unwrap());
        assert!(!identical(current, now, 1, None).await.unwrap());

        let root = std::env::temp_dir().join(format!("pl123-{:016x}", rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        let executable = root.join("opencode");
        std::fs::copy("/bin/sleep", &executable).unwrap();
        let mut child = std::process::Command::new(executable)
            .arg("10")
            .spawn()
            .unwrap();
        let pid = child.id();
        let (started, name) = process(pid).unwrap().unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let health = tokio::spawn(async move {
            let (mut client, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            assert!(client.read(&mut request).await.unwrap() > 0);
            client
                .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        });
        let current_identity = matches_process(pid, started);
        let wrong_time = matches_process(pid, started.saturating_sub(60));
        let wrong_owner = identical(pid, started, port, None).await;
        let _ = child.kill();
        let _ = child.wait();
        std::fs::remove_dir_all(root).unwrap();
        assert!(opencode(&name), "{name}");
        assert!(current_identity.unwrap());
        assert!(!wrong_time.unwrap());
        assert!(!wrong_owner.unwrap());
        tokio::time::timeout(std::time::Duration::from_secs(2), health)
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn mismatched_executable_is_not_signalled() {
        let path =
            std::env::temp_dir().join(format!("pl117-state-{:016x}.json", rand::random::<u64>()));
        let mut unrelated = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let result = publish(&path, unrelated.id(), 49152).and_then(|()| {
            std::fs::write(path.with_extension("identity"), "different-executable")
                .map_err(|_redacted| Failure::OpenCode("test fixture write"))?;
            read_live(&path)
        });
        let still_alive = unrelated.try_wait().unwrap().is_none();
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        assert!(result.unwrap().is_none());
        assert!(still_alive);
        assert!(!path.exists());
    }
}
