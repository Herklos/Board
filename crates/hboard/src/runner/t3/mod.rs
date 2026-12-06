//! Loopback OAuth transport for T3 MCP.

use std::io::{BufRead, BufReader, Read as _, Write as _};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use reqwest::{blocking::Client, redirect::Policy, Url};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

mod adapter;
pub use adapter::Target;
pub(super) use adapter::T3;

#[cfg(test)]
mod tests;

const AUTH: &str = "E-RUN-126";
pub(super) const BUILD: &str = "E-RUN-127";
const PROTOCOL: &str = "E-RUN-128";
const CONTROL: &str = "E-RUN-129";
pub(super) const LOST: &str = "E-RUN-130";
pub(super) const PINNED_BUILD: &str = "0.1.14-nightly.20261205.5748";

pub(super) fn build_matches(candidate: &str) -> bool {
    candidate.strip_prefix('v').unwrap_or(candidate) == PINNED_BUILD
}
const PINNED_PROTOCOL: &str = "2025-06-18";
const REVOKE: &str = "E-RUN-136";
pub(super) const DURATION_LIMIT: &str = "E-RUN-137";
const CLIENT_REFUSED: &str = "E-RUN-138";
pub(super) const CLIENT_ENV: &str = "E-RUN-134";
const REVOKED: &str = "T3 OAuth revocation confirmed";

#[derive(Clone, Copy, Debug)]
/// Requested orchestration authorization.
pub enum Access {
    /// Diagnostics only.
    Read,
    /// Supervised operations.
    Operate,
}

/// Authenticated loopback MCP connection; credentials remain in memory.
pub struct Connection {
    client: Client,
    resource: Url,
    token: Arc<str>,
    cleanup: Option<Cleanup>,
    deadline: Instant,
    session: Option<reqwest::header::HeaderValue>,
    access: Access,
    lost: bool,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection").finish_non_exhaustive()
    }
}

impl Connection {
    fn revoke(&mut self) {
        if let Some(cleanup) = self.cleanup.take() {
            drop(cleanup.stop);
            if cleanup.worker.join().is_err() {
                revoke_warning();
            }
        }
    }

    /// Pair using a credential named by the owner configuration.
    ///
    /// # Errors
    /// Returns only fixed authentication or version diagnostic codes.
    pub fn open(
        origin: &Url,
        credential_env: &str,
        client_id_env: Option<&str>,
        access: Access,
    ) -> Result<Self, &'static str> {
        let client_id = client_id_env.map(client_id_from_env).transpose()?;
        let code = std::env::var(credential_env).map_err(|_redacted| AUTH)?;
        let mut connection = pair(origin, &code, access, client_id.as_deref())?;
        connection.initialize()?;
        Ok(connection)
    }

    /// Ask T3 to interrupt a known thread. A successful response is an
    /// acknowledgement only, not confirmation that the thread stopped.
    ///
    /// # Errors
    /// Returns fixed diagnostics for invalid control access, an unacknowledged
    /// request, or a lost MCP session. The request is never replayed.
    pub fn request_interrupt(&mut self, thread: &str) -> Result<(), &'static str> {
        if !matches!(self.access, Access::Operate) || thread.is_empty() {
            return Err(CONTROL);
        }
        self.call("t3_thread_interrupt", &json!({"threadId": thread}))?;
        Ok(())
    }

    fn call(&mut self, tool: &str, arguments: &Value) -> Result<Value, &'static str> {
        let response = self.request(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments}
        }))?;
        let body = rpc_result(response, 2).map_err(|_redacted| CONTROL)?;
        let result = body
            .get("result")
            .and_then(Value::as_object)
            .ok_or(CONTROL)?;
        if body.get("id").and_then(Value::as_u64) != Some(2)
            || body.get("error").is_some()
            || !matches!(result.get("isError"), None | Some(Value::Bool(false)))
        {
            return Err(CONTROL);
        }
        if let Some(value) = result.get("structuredContent") {
            return Ok(value.clone());
        }
        let text = result
            .get("content")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str);
        Ok(text
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or(Value::Null))
    }

    fn request(&mut self, body: &Value) -> Result<reqwest::blocking::Response, &'static str> {
        if self.lost {
            return Err(LOST);
        }
        if Instant::now() >= self.deadline {
            return Err(AUTH);
        }
        let mut request = self
            .client
            .post(self.resource.clone())
            .bearer_auth(self.token.as_ref())
            .header("Accept", "application/json, text/event-stream")
            .json(body);
        if let Some(session) = &self.session {
            request = request.header("Mcp-Session-Id", session);
        }
        if body.get("method").and_then(Value::as_str) != Some("initialize") {
            request = request.header("MCP-Protocol-Version", PINNED_PROTOCOL);
        }
        let response = request.send().map_err(|_redacted| AUTH)?;
        if self.session.is_some() && response.status() == reqwest::StatusCode::NOT_FOUND {
            self.lost = true;
            return Err(LOST);
        }
        if !response.status().is_success() {
            return Err(AUTH);
        }
        Ok(response)
    }

    fn initialize(&mut self) -> Result<(), &'static str> {
        let response = self.request(&initialize_request())?;
        self.session = response.headers().get("Mcp-Session-Id").cloned();
        let body = rpc_result(response, 1)?;
        if body.get("id").and_then(Value::as_u64) != Some(1)
            || body
                .pointer("/result/protocolVersion")
                .and_then(Value::as_str)
                != Some(PINNED_PROTOCOL)
        {
            return Err(PROTOCOL);
        }
        if !body
            .pointer("/result/serverInfo/version")
            .and_then(Value::as_str)
            .is_some_and(build_matches)
        {
            return Err(BUILD);
        }
        self.request(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(())
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.revoke();
    }
}

fn initialize_request() -> Value {
    json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": PINNED_PROTOCOL, "capabilities": {},
                   "clientInfo": {"name": "HBoard runner", "version": env!("CARGO_PKG_VERSION")}}
    })
}

struct Cleanup {
    stop: mpsc::Sender<()>,
    worker: std::thread::JoinHandle<()>,
}

impl Cleanup {
    fn start(
        client: &Client,
        resource: &Url,
        token: &Arc<str>,
        deadline: Instant,
    ) -> Result<Self, &'static str> {
        let revoke = resource
            .join("/oauth/mcp/revoke")
            .map_err(|_redacted| AUTH)?;
        let (stop, wait) = mpsc::channel::<()>();
        let worker = {
            let (client, resource, token, revoke) = (
                client.clone(),
                resource.clone(),
                Arc::clone(token),
                revoke.clone(),
            );
            std::thread::Builder::new().spawn(move || {
                let _ = wait.recv_timeout(deadline.saturating_duration_since(Instant::now()));
                revoke_once(&client, &revoke, &resource, &token);
            })
        };
        if let Ok(worker) = worker {
            Ok(Self { stop, worker })
        } else {
            revoke_once(client, &revoke, resource, token);
            Err(AUTH)
        }
    }
}

fn revoke_warning() {
    let _ = writeln!(std::io::stderr().lock(), "{REVOKE}");
}

fn revoke_once(client: &Client, revoke: &Url, resource: &Url, token: &str) {
    let timeout = Duration::from_secs(1);
    let revoked = client
        .post(revoke.clone())
        .timeout(timeout)
        .form(&[("token", token), ("token_type_hint", "access_token")])
        .send()
        .is_ok_and(|response| response.status().is_success());
    let refused = client
        .post(resource.clone())
        .timeout(timeout)
        .bearer_auth(token)
        .header("Accept", "application/json, text/event-stream")
        .json(&initialize_request())
        .send()
        .is_ok_and(|response| response.status() == reqwest::StatusCode::UNAUTHORIZED);
    if revoked && refused {
        let _ = writeln!(std::io::stderr().lock(), "{REVOKED}");
    } else {
        revoke_warning();
    }
}

fn rpc_result(response: reqwest::blocking::Response, id: u64) -> Result<Value, &'static str> {
    let sse = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(';').next() == Some("text/event-stream"));
    let reader = response.take(64 * 1024);
    if !sse {
        return serde_json::from_reader(reader).map_err(|_redacted| PROTOCOL);
    }
    let mut event = String::new();
    for line in BufReader::new(reader).lines() {
        let line = line.map_err(|_redacted| PROTOCOL)?;
        if line.is_empty() && !event.is_empty() {
            let body: Value = serde_json::from_str(&event).map_err(|_redacted| PROTOCOL)?;
            if body.get("id").and_then(Value::as_u64) == Some(id) {
                return Ok(body);
            }
            event.clear();
        } else if let Some(data) = line.strip_prefix("data:") {
            event.push_str(data.strip_prefix(' ').unwrap_or(data));
            event.push('\n');
        }
    }
    Err(PROTOCOL)
}

#[derive(Deserialize)]
struct Registration {
    client_id: String,
}

#[derive(Deserialize)]
struct Decision {
    #[serde(rename = "redirectTo")]
    redirect: String,
}

fn decode<T: serde::de::DeserializeOwned>(
    request: reqwest::blocking::RequestBuilder,
    rejected: &'static str,
) -> Result<T, &'static str> {
    let response = request.send().map_err(|_redacted| AUTH)?;
    if response.status().is_client_error() {
        return Err(rejected);
    }
    if !response.status().is_success() {
        return Err(AUTH);
    }
    serde_json::from_reader(response.take(64 * 1024)).map_err(|_redacted| AUTH)
}

fn challenge(verifier: &str) -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier))
}

pub(super) fn is_loopback(origin: &Url) -> bool {
    origin.scheme() == "http"
        && origin.host_str() == Some("127.0.0.1")
        && origin.port().is_some()
        && origin.username().is_empty()
        && origin.password().is_none()
        && origin.path() == "/"
        && origin.query().is_none()
        && origin.fragment().is_none()
}

pub(super) fn client_id_from_env(name: &str) -> Result<String, &'static str> {
    match std::env::var(name) {
        Ok(value) if !value.is_empty() => Ok(value),
        _ => Err(CLIENT_ENV),
    }
}

fn pair(
    origin: &Url,
    code: &str,
    access: Access,
    client_id: Option<&str>,
) -> Result<Connection, &'static str> {
    if !is_loopback(origin) || code.is_empty() || !code.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(AUTH);
    }
    let client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_redacted| AUTH)?;
    let endpoint = |path| origin.join(path).map_err(|_redacted| AUTH);
    let callback = endpoint("/oauth/callback")?;
    let resource = endpoint("/mcp")?;
    let registration;
    let (client_id, rejected) = if let Some(client_id) = client_id {
        (client_id, CLIENT_REFUSED)
    } else {
        registration = decode::<Registration>(
            client.post(endpoint("/oauth/mcp/register")?).json(
                &json!({"client_name": "HBoard runner", "redirect_uris": [callback.as_str()]}),
            ),
            AUTH,
        )?;
        (registration.client_id.as_str(), AUTH)
    };
    let verifier = hex::encode(rand::random::<[u8; 32]>());
    let state = hex::encode(rand::random::<[u8; 32]>());
    let mode = match access {
        Access::Read => "read-only",
        Access::Operate => "approval-required",
    };
    let decision: Decision = decode(
        client
            .post(endpoint("/oauth/mcp/decision")?)
            .header("Origin", origin.origin().ascii_serialization())
            .json(&json!({
                "authorization": {
                    "response_type": "code", "client_id": client_id,
                    "redirect_uri": callback.as_str(), "resource": resource.as_str(),
                    "state": state, "code_challenge": challenge(&verifier),
                    "code_challenge_method": "S256"
                },
                "decision": {"_tag": "pairing-code", "access": mode, "code": code}
            })),
        rejected,
    )?;
    let mut redirect = Url::parse(&decision.redirect).map_err(|_redacted| AUTH)?;
    let (auth_code, returned_state) = {
        let mut auth_code = None;
        let mut returned_state = None;
        for (key, value) in redirect.query_pairs() {
            match key.as_ref() {
                "code" if auth_code.is_none() => auth_code = Some(value.into_owned()),
                "state" if returned_state.is_none() => returned_state = Some(value.into_owned()),
                "code" | "state" => return Err(AUTH),
                _ => {}
            }
        }
        (auth_code.ok_or(AUTH)?, returned_state.ok_or(AUTH)?)
    };
    redirect.set_query(None);
    if redirect != callback || returned_state != state || auth_code.is_empty() {
        return Err(AUTH);
    }
    let started = Instant::now();
    let grant: Value = decode(
        client.post(endpoint("/oauth/mcp/token")?).form(&[
            ("grant_type", "authorization_code"),
            ("code", &auth_code),
            ("redirect_uri", callback.as_str()),
            ("client_id", client_id),
            ("code_verifier", &verifier),
            ("resource", resource.as_str()),
        ]),
        rejected,
    )?;
    connection_from_grant(client, resource, access, started, &grant)
}

fn connection_from_grant(
    client: Client,
    resource: Url,
    access: Access,
    started: Instant,
    grant: &Value,
) -> Result<Connection, &'static str> {
    let token: Arc<str> = grant
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .ok_or(AUTH)?
        .into();
    let expires_in = grant
        .get("expires_in")
        .and_then(Value::as_u64)
        .unwrap_or_default();
    let deadline = started + Duration::from_secs(expires_in.min(900));
    let cleanup = Some(Cleanup::start(&client, &resource, &token, deadline)?);
    let connection = Connection {
        client,
        resource,
        token,
        cleanup,
        deadline,
        session: None,
        access,
        lost: false,
    };
    let mut read = false;
    let mut operate = false;
    for scope in grant
        .get("scope")
        .and_then(Value::as_str)
        .ok_or(AUTH)?
        .split_ascii_whitespace()
    {
        match scope {
            "orchestration:read" => read = true,
            "orchestration:operate" => operate = true,
            _ => return Err(AUTH),
        }
    }
    if !read
        || operate != matches!(access, Access::Operate)
        || !grant
            .get("token_type")
            .and_then(Value::as_str)
            .is_some_and(|kind| kind.eq_ignore_ascii_case("bearer"))
        || !connection.token.bytes().all(|byte| byte.is_ascii_graphic())
        || expires_in == 0
    {
        return Err(AUTH);
    }
    Ok(connection)
}
