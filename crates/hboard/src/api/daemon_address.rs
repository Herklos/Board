//! Owner-only edits to the saved daemon listener.

use std::{
    fs,
    io::{self, Write},
    net::{SocketAddr, TcpListener},
    path::Path,
    sync::Arc,
};

use axum::{
    extract::{rejection::JsonRejection, ConnectInfo, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use hboard_core::{config::daemon::DaemonConfig, store::StoreError};
use hboard_sqlite::settings::PreparedAddressChange;
use serde_json::{json, Value};

use super::{
    check_listen, foreign_origin, origin_ok, owner_auth, page_store_error, peer_allowed,
    settings_request_key, source_not_allowed, ApiState, Owner,
};

/// Saved listener, its URL, and the daemon config file name.
#[must_use]
pub(in crate::api) fn view(state: &ApiState) -> Value {
    let saved = state
        .settings_paths
        .daemon_config()
        .and_then(|path| DaemonConfig::load(path).ok());
    let listen = saved
        .as_ref()
        .map_or(state.own_addr.as_str(), |cfg| &cfg.listen);
    json!({"listen": listen, "url": url(listen), "file": "daemon.yaml"})
}

fn url(listen: &str) -> String {
    format!("http://{listen}")
}

fn error(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({"ok": false, "error": {"code": code}}))).into_response()
}

/// Save a new listen port. The running process keeps its current address.
pub(super) async fn patch(
    State(state): State<Arc<ApiState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    if !peer_allowed(peer.ip()) {
        return source_not_allowed();
    }
    match owner_auth(&state, &headers, peer.ip()) {
        Ok(Owner::FileSecret) => {}
        Err(response) if response.status() == StatusCode::FORBIDDEN => return *response,
        _ => return error(StatusCode::FORBIDDEN, "local_owner_required"),
    }
    if !origin_ok(&state, &headers) {
        return foreign_origin();
    }
    let Some(key) = settings_request_key(&headers) else {
        return error(StatusCode::BAD_REQUEST, "bad_idempotency_key");
    };
    let body = match body {
        Ok(Json(body)) => body,
        Err(rejection) => return error(rejection.status(), "invalid_json"),
    };
    let Some(fields) = body.as_object().filter(|fields| fields.len() == 1) else {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_port");
    };
    let Some(port) = fields
        .get("port")
        .and_then(Value::as_u64)
        .and_then(|number| u16::try_from(number).ok())
        .filter(|port| *port >= 1024)
    else {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_port");
    };
    let (Some(dir), Some(path)) = (
        state.settings_paths.data_dir(),
        state.settings_paths.daemon_config(),
    ) else {
        return error(StatusCode::CONFLICT, "daemon_config_unavailable");
    };
    let request_hash = crate::tokens::hash_token(key);
    let fingerprint = crate::tokens::hash_token(&body.to_string());
    let result = hboard_sqlite::settings::apply_address_change(
        &Path::new(dir).join("settings.db"),
        state.clock.now_epoch(),
        (&request_hash, &fingerprint),
        || prepare(path, &state, port),
    );
    match result {
        Ok(Some(url)) => Json(json!({
            "ok": true, "restart_required": true, "restart_command": "hboard restart", "url": url,
        }))
        .into_response(),
        Ok(None) => error(StatusCode::CONFLICT, "idempotency_conflict"),
        Err(EditError::Unavailable) => error(StatusCode::CONFLICT, "daemon_config_unavailable"),
        Err(EditError::InvalidListen) => error(StatusCode::UNPROCESSABLE_ENTITY, "E-CFG-043"),
        Err(EditError::Occupied) => error(StatusCode::CONFLICT, "port_in_use"),
        Err(EditError::Bind) => error(StatusCode::UNPROCESSABLE_ENTITY, "port_unavailable"),
        Err(EditError::Store) => page_store_error(),
    }
}

enum EditError {
    Unavailable,
    InvalidListen,
    Occupied,
    Bind,
    Store,
}

impl From<StoreError> for EditError {
    fn from(_redacted: StoreError) -> Self {
        Self::Store
    }
}

fn prepare<'a>(
    path: &'a Path,
    state: &ApiState,
    port: u16,
) -> Result<PreparedAddressChange<impl FnOnce() -> Result<(), EditError> + 'a>, EditError> {
    let text = fs::read_to_string(path).map_err(|_redacted| EditError::Unavailable)?;
    let cfg: DaemonConfig =
        serde_yaml::from_str(&text).map_err(|_redacted| EditError::Unavailable)?;
    let (host, old_port) = cfg
        .listen
        .rsplit_once(':')
        .ok_or(EditError::InvalidListen)?;
    let old_port = old_port
        .parse()
        .map_err(|_redacted| EditError::InvalidListen)?;
    let listen = format!("{host}:{port}");
    check_listen(&listen, cfg.listen_all_interfaces)
        .map_err(|_redacted| EditError::InvalidListen)?;
    let running_host = state
        .daemon_config
        .listen
        .rsplit_once(':')
        .map(|(host, _)| host);
    let running_port = state
        .own_addr
        .parse::<SocketAddr>()
        .ok()
        .map(|addr| addr.port());
    // The port already saved, and the port this process is bound to, need no probe.
    let held = old_port == port || (running_host == Some(host) && running_port == Some(port));
    let reservation = if held {
        None
    } else {
        Some(TcpListener::bind(&listen).map_err(|err| {
            if err.kind() == io::ErrorKind::AddrInUse {
                EditError::Occupied
            } else {
                EditError::Bind
            }
        })?)
    };
    let revised = (old_port != port)
        .then(|| replace_listen(&text, &cfg.listen, &listen))
        .transpose()?;
    let change = revised.as_ref().map(|_| (old_port, port));
    Ok((url(&listen), change, move || {
        let _reservation = reservation;
        if let Some(revised) = revised {
            write_config(path, &revised).map_err(|_redacted| EditError::Unavailable)?;
        }
        Ok(())
    }))
}

fn replace_listen(text: &str, old: &str, new: &str) -> Result<String, EditError> {
    let mut expected: serde_yaml::Mapping =
        serde_yaml::from_str(text).map_err(|_redacted| EditError::Unavailable)?;
    let key = serde_yaml::Value::String("listen".into());
    let mut revised = String::new();
    if expected
        .insert(key, serde_yaml::Value::String(new.into()))
        .is_none()
    {
        revised.push_str(text);
        if !text.ends_with('\n') {
            revised.push('\n');
        }
        let ending = if text.contains("\r\n") { "\r\n" } else { "\n" };
        revised.push_str("listen: ");
        revised.push_str(new);
        revised.push_str(ending);
    } else {
        for line in text.split_inclusive('\n') {
            let Some((key, tail)) = line.split_once(':') else {
                revised.push_str(line);
                continue;
            };
            if matches!(key.trim_end(), "listen" | "'listen'" | "\"listen\"") {
                revised.push_str(key);
                revised.push(':');
                let comment = tail.find('#').unwrap_or(tail.len());
                let (value, comment) = tail.split_at(comment);
                revised.push_str(&value.replacen(old, new, 1));
                revised.push_str(comment);
            } else {
                revised.push_str(line);
            }
        }
    }
    match serde_yaml::from_str::<serde_yaml::Mapping>(&revised) {
        Ok(actual) if actual == expected => Ok(revised),
        _ => Err(EditError::Unavailable),
    }
}

fn write_config(path: &Path, content: &str) -> io::Result<()> {
    let permissions = fs::metadata(path)?.permissions();
    let temp = path.with_extension(format!("{:016x}.tmp", rand::random::<u64>()));
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temp)?;
    let result = file
        .write_all(content.as_bytes())
        .and_then(|()| file.set_permissions(permissions))
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
