use super::{routes, Failure, VERSION};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

pub(in crate::runner) fn path(root: &Path, instance: &str, project: &str, role: &str) -> PathBuf {
    let instance = if crate::runner::config::identifier(instance) {
        std::borrow::Cow::Borrowed(instance)
    } else {
        std::borrow::Cow::Owned(format!("~{}", hex::encode(instance)))
    };
    root.join(format!("opencode.{instance}.{project}.{role}.json"))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct State {
    pid: u32,
    port: u16,
    started_at: u64,
    version: String,
}

pub(super) fn publish(path: &Path, pid: u32, port: u16) -> Result<(), Failure> {
    let refused = |_| Failure::OpenCode("E-RUN-073");
    let started_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_redacted| Failure::OpenCode("E-RUN-073"))?
        .as_secs();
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
