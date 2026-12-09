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
    check_listen, foreign_origin, local_login_session, origin_ok, owner_auth, page_store_error,
    peer_allowed, settings_request_key, source_not_allowed, ApiState, Owner,
};

/// File-secret cookie, or a device session minted by loopback `/login`.
fn address_writer(
    state: &ApiState,
    headers: &HeaderMap,
    peer: std::net::IpAddr,
) -> Result<(), Box<Response>> {
    // A marked login session counts only in the hboard_ui cookie. A bearer
    // that is a device token or an issued role token cannot write. A bearer
    // the daemon does not know keeps wrong_credential.
    let from_authorization = headers.get(axum::http::header::AUTHORIZATION).is_some();
    match owner_auth(state, headers, peer) {
        Ok(Owner::FileSecret) => Ok(()),
        Ok(Owner::Device(id))
            if !from_authorization && peer.is_loopback() && local_login_session(state, &id) =>
        {
            Ok(())
        }
        Err(response)
            if response.status() == StatusCode::FORBIDDEN
                && !(from_authorization && issued_role_bearer(state, headers)) =>
        {
            Err(response)
        }
        Ok(_) | Err(_) => Err(Box::new(error(
            StatusCode::FORBIDDEN,
            "local_owner_required",
        ))),
    }
}

fn issued_role_bearer(state: &ApiState, headers: &HeaderMap) -> bool {
    let Some(raw) = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let token = raw.strip_prefix("Bearer ").unwrap_or(raw);
    if token.is_empty() {
        return false;
    }
    let hash = crate::tokens::hash_token(token);
    state.engines.iter().any(|engine| {
        matches!(
            hboard_core::store::Store::get_agent_by_token_hash(&*engine.store, &hash),
            Ok(Some(_))
        )
    })
}

/// Saved listener, its URL, and the daemon config file name.
#[must_use]
pub(in crate::api) fn view(state: &ApiState) -> Value {
    let saved = state
        .settings_paths
        .daemon_config()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| serde_yaml::from_str::<DaemonConfig>(&text).ok());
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
    if let Err(response) = address_writer(&state, &headers, peer.ip()) {
        return *response;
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
        return config_unavailable();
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
        Err(EditError::Unavailable) => config_unavailable(),
        Err(EditError::Changed) => error(StatusCode::CONFLICT, "daemon_config_changed"),
        Err(EditError::InvalidListen) => error(StatusCode::UNPROCESSABLE_ENTITY, "E-CFG-043"),
        Err(EditError::Occupied) => error(StatusCode::CONFLICT, "port_in_use"),
        Err(EditError::Bind) => error(StatusCode::UNPROCESSABLE_ENTITY, "port_unavailable"),
        Err(EditError::Store) => page_store_error(),
    }
}

fn config_unavailable() -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({"ok": false, "error": {
            "code": "daemon_config_unavailable",
            "message": "Edit the top-level listen line in daemon.yaml by hand, then run hboard restart.",
        }})),
    )
        .into_response()
}

enum EditError {
    Unavailable,
    Changed,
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
) -> Result<PreparedAddressChange<impl FnOnce(&Commit<'_>) -> Result<(), EditError> + 'a>, EditError>
{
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
    let active = state.own_addr.parse::<SocketAddr>().ok();
    let held = active.is_some_and(|addr| {
        listen.parse() == Ok(addr) || (running_host == Some(host) && addr.port() == port)
    });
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
    Ok((
        url(&listen),
        (old_port, port),
        move |commit: &Commit<'_>| {
            let _reservation = reservation;
            let Some(revised) = revised else {
                check_current(path, &text)?;
                return commit();
            };
            write_config(path, &text, &revised)?;
            let result = sync_parent(path).and_then(|()| commit_address(commit));
            if let Err(err) = result {
                write_config(path, &revised, &text)?;
                sync_parent(path)?;
                return Err(err);
            }
            Ok(())
        },
    ))
}

type Commit<'a> = dyn Fn() -> Result<(), EditError> + 'a;

fn commit_address(commit: &Commit<'_>) -> Result<(), EditError> {
    #[cfg(feature = "failpoints")]
    {
        if std::env::var("HBOARD_FAILPOINT").as_deref() == Ok("address_after_rename") {
            std::process::exit(86);
        }
        if std::env::var("HBOARD_FAILPOINT").as_deref() == Ok("address_commit_error") {
            return Err(EditError::Store);
        }
    }
    commit()
}

fn replace_listen(text: &str, old: &str, new: &str) -> Result<String, EditError> {
    let mut expected: serde_yaml::Mapping =
        serde_yaml::from_str(text).map_err(|_redacted| EditError::Unavailable)?;
    let first = text
        .lines()
        .find(|line| {
            let trimmed = line.trim();
            !trimmed.is_empty() && !trimmed.starts_with(['#', '%']) && trimmed != "---"
        })
        .ok_or(EditError::Unavailable)?;
    let indent = first.len() - first.trim_start().len();
    if first.trim_start().starts_with('{') {
        return Err(EditError::Unavailable);
    }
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
        revised.push_str(first.get(..indent).ok_or(EditError::Unavailable)?);
        revised.push_str("listen: ");
        revised.push_str(new);
        revised.push_str(ending);
    } else {
        for line in text.split_inclusive('\n') {
            let Some((key, tail)) = line.split_once(':') else {
                revised.push_str(line);
                continue;
            };
            let name = key.trim_start();
            if key.len() - name.len() == indent
                && matches!(name.trim_end(), "listen" | "'listen'" | "\"listen\"")
            {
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
        Ok(_) | Err(_) => Err(EditError::Unavailable),
    }
}

fn write_config(path: &Path, expected: &str, content: &str) -> Result<(), EditError> {
    let unavailable = |_redacted| EditError::Unavailable;
    let permissions = fs::metadata(path)
        .map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                EditError::Changed
            } else {
                EditError::Unavailable
            }
        })?
        .permissions();
    let temp = path.with_extension(format!("{:016x}.tmp", rand::random::<u64>()));
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temp).map_err(unavailable)?;
    let result = (|| {
        file.write_all(content.as_bytes()).map_err(unavailable)?;
        file.set_permissions(permissions).map_err(unavailable)?;
        file.sync_all().map_err(unavailable)?;
        #[cfg(feature = "failpoints")]
        if std::env::var("HBOARD_FAILPOINT").as_deref() == Ok("address_before_rename") {
            let mut external = fs::OpenOptions::new()
                .append(true)
                .open(path)
                .map_err(unavailable)?;
            external
                .write_all(b"# concurrent edit\n")
                .map_err(unavailable)?;
        }
        check_current(path, expected)?;
        fs::rename(&temp, path).map_err(unavailable)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn check_current(path: &Path, expected: &str) -> Result<(), EditError> {
    match fs::read(path) {
        Ok(current) if current == expected.as_bytes() => Ok(()),
        Ok(_) => Err(EditError::Changed),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Err(EditError::Changed),
        Err(_) => Err(EditError::Unavailable),
    }
}

fn sync_parent(path: &Path) -> Result<(), EditError> {
    let parent = path.parent().ok_or(EditError::Unavailable)?;
    if let Err(err) = fs::File::open(parent).and_then(|dir| dir.sync_all()) {
        let unsupported = matches!(
            err.kind(),
            io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
        ) || (cfg!(windows) && err.kind() == io::ErrorKind::PermissionDenied);
        if !unsupported {
            return Err(EditError::Unavailable);
        }
    }
    Ok(())
}
