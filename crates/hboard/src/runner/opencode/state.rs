use super::{routes, Failure, VERSION};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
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
    version: String,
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
    let expected = match std::fs::read_to_string(&identity) {
        Ok(expected) => expected,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(Failure::OpenCode("E-RUN-106"));
        }
        Err(error) => return Err(refused(error)),
    };
    if process(state.pid)?.is_some_and(|(started, executable)| {
        started.abs_diff(state.started_at) <= 2 && executable == expected
    }) {
        return Ok(Some(state));
    }
    std::fs::remove_file(path).map_err(refused)?;
    std::fs::remove_file(identity).map_err(refused)?;
    Ok(None)
}

fn process(pid: u32) -> Result<Option<(u64, String)>, Failure> {
    let refused = Failure::OpenCode("E-RUN-106");
    if pid == 0 || pid > i32::MAX.unsigned_abs() {
        return Ok(None);
    }
    let output = std::process::Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "etime=", "-o", "comm="])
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
    let (elapsed, executable) = text.split_once(char::is_whitespace).ok_or(refused)?;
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
    let temp = path.with_extension(format!("{}.tmp", rand::random::<u64>()));
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .map_err(refused)?;
    let result = output
        .write_all(&body)
        .and_then(|()| output.set_permissions(std::fs::Permissions::from_mode(0o600)))
        .and_then(|()| std::fs::rename(&temp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result.map_err(refused)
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
