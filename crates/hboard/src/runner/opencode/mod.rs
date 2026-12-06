//! `OpenCode` classic HTTP client and one server per owner-local role instance.

mod routes;
#[cfg(test)]
mod tests;

use std::fmt;
use std::io::Write as _;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use reqwest::{Client, Method, Response, StatusCode};
use serde_json::{json, Value};

use super::{Adapter, Billing, Capabilities, Failure, SessionRef, StartSpec, Status};

/// `OpenCode` version verified by the PL-87 probe.
pub const VERSION: &str = "1.19.6";
const TRANSPORT: Failure = Failure::OpenCode("E-RUN-030 OpenCode transport unavailable");
const VERSION_ERROR: Failure = Failure::OpenCode(
    "E-RUN-031 Unsupported OpenCode version; use 1.19.6 or run the PL-87 probe in docs/notes/PL-87-opencode-serve.md before revising the pin",
);
const MCP_ERROR: Failure = Failure::OpenCode("E-RUN-032 OpenCode hboard MCP is not connected");
const PROTOCOL: Failure = Failure::OpenCode("E-RUN-033 OpenCode rejected or invalid response");
const CONFIG: Failure = Failure::OpenCode("E-RUN-034 OpenCode instance configuration invalid");
const LAUNCH: Failure = Failure::OpenCode("E-RUN-035 OpenCode server could not start or stop");
const JOURNAL: Failure = Failure::OpenCode("E-RUN-036 OpenCode permission journal unavailable");
const RECOVERY: Failure = Failure::OpenCode("E-RUN-037 OpenCode session recovery is ambiguous");
const TIMEOUT: Duration = Duration::from_secs(120);
const TICK: Duration = Duration::from_millis(100);

/// An already-rendered, ordered rule. Later `OpenCode` rules take precedence.
#[derive(Clone, Copy, Debug)]
pub enum Rule {
    /// Permit the configured action.
    Allow,
    /// Reject the configured action.
    Deny,
}

/// Render exact MCP tool names from the daemon's `join.granted_tools`.
///
/// The base is every tool the daemon grants to all roles (gates `All` and
/// `Loop`); role-gated tools are added only when the listing names them. The
/// role listing is not an item allowance (D11c). The daemon still checks the
/// item and session on every call; this renderer grants no local tools.
#[must_use]
pub fn render_permissions(granted_tools: &[String]) -> Vec<(String, Rule)> {
    use hboard_mcp::tools::{ToolGate, TOOLS};

    let mut rules = vec![("*".to_owned(), Rule::Deny)];
    rules.extend(
        TOOLS
            .iter()
            .filter(|tool| match tool.gate {
                // Every role gets these from the daemon, and the loop itself
                // (join, claim, heartbeat, peek, wait) cannot run without them.
                ToolGate::All | ToolGate::Loop => true,
                ToolGate::Write
                | ToolGate::Test
                | ToolGate::Landing
                | ToolGate::Coordinate
                | ToolGate::Product => granted_tools.iter().any(|name| name == tool.name),
            })
            .map(|tool| (format!("hboard_{}", tool.name), Rule::Allow)),
    );
    rules
}

/// Owner-local settings for a single dedicated instance directory.
pub struct Settings {
    /// Stable role-instance name.
    pub id: String,
    /// Dedicated absolute working directory.
    pub cwd: PathBuf,
    /// `OpenCode` executable.
    pub binary: PathBuf,
    /// `HBoard` executable for the local MCP process.
    pub hboard_binary: PathBuf,
    /// Daemon URL passed only to the child environment.
    pub hboard_url: String,
    /// Token passed only to the child environment.
    pub hboard_token: String,
    /// Absolute path of the owner runner journal.
    pub journal: PathBuf,
    /// Declared billing mode; provider checks are separate.
    pub billing: Billing,
    /// Ordered, pre-rendered permission overrides; use [`render_permissions`]
    /// with the daemon's role tool listing.
    pub rules: Vec<(String, Rule)>,
}

impl fmt::Debug for Settings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Settings").finish_non_exhaustive()
    }
}

/// Synchronous runner adapter, using the existing Tokio HTTP stack.
pub struct OpenCode {
    settings: Settings,
    runtime: tokio::runtime::Runtime,
    server: Option<Server>,
    session: Option<String>,
    idle: Option<String>,
    stopped: bool,
}

impl fmt::Debug for OpenCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("OpenCode").finish_non_exhaustive()
    }
}

struct Server {
    child: Option<Child>,
    client: Client,
    base: String,
    password: String,
    stream: Option<Response>,
    buffer: Vec<u8>,
    reconnect_at: Instant,
    reconcile: bool,
    waiting_for_human: bool,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl OpenCode {
    /// Construct an adapter without starting a child or making a request.
    ///
    /// # Errors
    /// Returns a sanitized configuration or runtime error.
    pub fn new(settings: Settings) -> Result<Self, Failure> {
        if settings.hboard_token.is_empty()
            || !settings.cwd.is_absolute()
            || !settings.journal.is_absolute()
        {
            return Err(CONFIG);
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_redacted| TRANSPORT)?;
        Ok(Self {
            settings,
            runtime,
            server: None,
            session: None,
            idle: None,
            stopped: false,
        })
    }

    fn ensure_server(&mut self) -> Result<&mut Server, Failure> {
        if let Some(child) = self.server.as_mut().and_then(|s| s.child.as_mut()) {
            if child.try_wait().map_err(|_redacted| LAUNCH)?.is_some() {
                self.server = None;
            }
        }
        if self.server.is_none() {
            let mut server = Server::launch(&self.settings)?;
            self.runtime.block_on(server.ready())?;
            self.runtime.block_on(server.connect())?;
            server.reconcile = self.session.is_some();
            self.server = Some(server);
        }
        self.server.as_mut().ok_or(LAUNCH)
    }
}

impl Adapter for OpenCode {
    fn id(&self) -> &str {
        &self.settings.id
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            start: true,
            status: true,
            interrupt: true,
            stop: true,
            billing: self.settings.billing,
            harnesses: &["opencode"],
        }
    }

    fn start(&mut self, spec: StartSpec<'_>) -> Result<SessionRef, Failure> {
        if spec.cwd != self.settings.cwd
            || spec.harness != "opencode"
            || spec.initial_text.contains(&self.settings.hboard_token)
        {
            return Err(CONFIG);
        }
        self.ensure_server()?;
        let server = self.server.as_mut().ok_or(LAUNCH)?;
        let title = "HBoard runner session";
        if let Some(session) = &self.session {
            return Ok(SessionRef(session.clone()));
        }
        if let Some(id) = self.idle.take() {
            // Drop old queued notifications before starting a new turn on the same ID.
            server.disconnected();
            if let Err(failure) = self.runtime.block_on(server.connect()) {
                self.idle = Some(id);
                return Err(failure);
            }
            server.reconcile = false;
            self.session = Some(id.clone());
            self.runtime
                .block_on(server.send_turn(&id, spec.initial_text))?;
            return Ok(SessionRef(id));
        }
        let listed = self.runtime.block_on(server.get(routes::SESSIONS))?;
        let mut matches = listed
            .as_array()
            .ok_or(PROTOCOL)?
            .iter()
            .filter(|item| string(item, "title") == Some(title));
        if let Some(existing) = matches.next() {
            if matches.next().is_some() {
                return Err(RECOVERY);
            }
            let id = id_of(existing)?;
            if id.contains(&self.settings.hboard_token) {
                return Err(PROTOCOL);
            }
            server.reconcile = true;
            self.session = Some(id.clone());
            return Ok(SessionRef(id));
        }
        let created = self
            .runtime
            .block_on(server.post_json(routes::SESSIONS, &json!({"title": title})))?;
        let id = id_of(&created)?;
        if id.contains(&self.settings.hboard_token) {
            return Err(PROTOCOL);
        }
        self.session = Some(id.clone());
        self.runtime
            .block_on(server.send_turn(&id, spec.initial_text))?;
        Ok(SessionRef(id))
    }

    fn status(&mut self, session: &SessionRef) -> Result<Status, Failure> {
        self.check_session(session)?;
        if self.stopped {
            self.stopped = false;
            self.idle = self.session.take();
            return Ok(Status::Done);
        }
        self.ensure_server()?;
        let server = self.server.as_mut().ok_or(LAUNCH)?;
        let status = self
            .runtime
            .block_on(server.observe(&session.0, &self.settings.journal))?;
        if matches!(status, Status::Done | Status::Failed(_)) {
            self.idle = self.session.take();
            server.reconcile = false;
        }
        Ok(status)
    }

    fn interrupt(&mut self, session: &SessionRef) -> Result<(), Failure> {
        self.check_session(session)?;
        let server = self.server.as_ref().ok_or(LAUNCH)?;
        self.runtime.block_on(server.abort(&session.0))
    }

    fn stop(&mut self, session: &SessionRef) -> Result<(), Failure> {
        self.interrupt(session)?;
        let server = self.server.as_mut().ok_or(LAUNCH)?;
        if let Some(child) = &mut server.child {
            if child.try_wait().map_err(|_redacted| LAUNCH)?.is_none() {
                child.kill().map_err(|_redacted| LAUNCH)?;
            }
            child.wait().map_err(|_redacted| LAUNCH)?;
        }
        self.server = None;
        self.stopped = true;
        Ok(())
    }
}

impl OpenCode {
    fn check_session(&self, session: &SessionRef) -> Result<(), Failure> {
        if self.session.as_deref() == Some(&session.0) {
            Ok(())
        } else {
            Err(PROTOCOL)
        }
    }
}

fn id_of(value: &Value) -> Result<String, Failure> {
    string(value, "id")
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        .map(str::to_owned)
        .ok_or(PROTOCOL)
}

fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn write_config(settings: &Settings) -> Result<PathBuf, Failure> {
    let path = settings.cwd.join(".hboard-opencode.json");
    // Preserve rule order (serde_json's map otherwise sorts keys).
    let mut rules = render_permissions(&[]);
    for (pattern, rule) in &settings.rules {
        rules.retain(|(key, _)| key != pattern);
        rules.push((pattern.clone(), *rule));
    }
    let permission = rules
        .into_iter()
        .map(|(pattern, rule)| {
            let action = match rule {
                Rule::Allow => "allow",
                Rule::Deny => "deny",
            };
            format!("{}:\"{action}\"", json!(pattern))
        })
        .collect::<Vec<_>>()
        .join(",");
    let mcp = json!({"hboard": {
        "type": "local",
        "command": [settings.hboard_binary.to_str().ok_or(CONFIG)?, "mcp"],
        "environment": {"HBOARD_TOKEN": "{env:HBOARD_TOKEN}", "HBOARD_URL": "{env:HBOARD_URL}"},
        "enabled": true
    }});
    let body = format!("{{\"permission\":{{{permission}}},\"mcp\":{mcp}}}\n");
    if body.contains(&settings.hboard_token) {
        return Err(CONFIG);
    }
    let temp = settings.cwd.join(format!(
        ".hboard-opencode-{}.tmp",
        hex::encode(rand::random::<[u8; 16]>())
    ));
    let mut output = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)
        .map_err(|_redacted| CONFIG)?;
    let result = output
        .write_all(body.as_bytes())
        .and_then(|()| std::fs::rename(&temp, &path));
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
        return Err(CONFIG);
    }
    Ok(path)
}

impl Server {
    fn new(port: u16, password: String) -> Result<Self, Failure> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(2))
            .build()
            .map_err(|_redacted| TRANSPORT)?;
        Ok(Self {
            child: None,
            client,
            base: format!("http://127.0.0.1:{port}"),
            password,
            stream: None,
            buffer: Vec::new(),
            reconnect_at: Instant::now(),
            reconcile: false,
            waiting_for_human: false,
        })
    }

    fn launch(settings: &Settings) -> Result<Self, Failure> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_redacted| LAUNCH)?;
        let port = listener.local_addr().map_err(|_redacted| LAUNCH)?.port();
        let mut server = Self::new(port, hex::encode(rand::random::<[u8; 32]>()))?;
        let config = write_config(settings)?;
        drop(listener);
        server.child = Some(
            Command::new(&settings.binary)
                .args(["serve", "--hostname", "127.0.0.1", "--port"])
                .arg(port.to_string())
                .current_dir(&settings.cwd)
                .env("OPENCODE_CONFIG", config)
                .env_remove("OPENCODE_CONFIG_CONTENT")
                .env_remove("OPENCODE_PERMISSION")
                .env("OPENCODE_DISABLE_PROJECT_CONFIG", "true")
                .env("OPENCODE_SERVER_USERNAME", "opencode")
                .env("OPENCODE_SERVER_PASSWORD", &server.password)
                .env("HBOARD_URL", &settings.hboard_url)
                .env("HBOARD_TOKEN", &settings.hboard_token)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_redacted| LAUNCH)?,
        );
        Ok(server)
    }

    fn request(&self, method: Method, route: &str) -> reqwest::RequestBuilder {
        self.client
            .request(method, format!("{}{route}", self.base))
            .basic_auth("opencode", Some(&self.password))
    }

    async fn checked(request: reqwest::RequestBuilder) -> Result<Response, Failure> {
        request
            .send()
            .await
            .map_err(|_redacted| TRANSPORT)?
            .error_for_status()
            .map_err(|_redacted| PROTOCOL)
            .and_then(|response| {
                if response.status().is_success() {
                    Ok(response)
                } else {
                    Err(PROTOCOL)
                }
            })
    }

    async fn get(&self, route: &str) -> Result<Value, Failure> {
        Self::checked(self.request(Method::GET, route).timeout(TIMEOUT))
            .await?
            .json()
            .await
            .map_err(|_redacted| PROTOCOL)
    }

    async fn post_json(&self, route: &str, body: &Value) -> Result<Value, Failure> {
        Self::checked(
            self.request(Method::POST, route)
                .timeout(TIMEOUT)
                .json(body),
        )
        .await?
        .json()
        .await
        .map_err(|_redacted| PROTOCOL)
    }

    async fn ready(&mut self) -> Result<(), Failure> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let request = self.request(Method::GET, routes::HEALTH).timeout(TICK);
            match Self::checked(request).await {
                Ok(response) => {
                    let health: Value = response.json().await.map_err(|_redacted| PROTOCOL)?;
                    if string(&health, "version") != Some(VERSION) {
                        return Err(VERSION_ERROR);
                    }
                    if health.get("healthy").and_then(Value::as_bool) == Some(true) {
                        break;
                    }
                }
                Err(TRANSPORT) => {}
                Err(failure) => return Err(failure),
            }
            if Instant::now() >= deadline
                || self
                    .child
                    .as_mut()
                    .is_some_and(|child| !matches!(child.try_wait(), Ok(None)))
            {
                return Err(LAUNCH);
            }
            tokio::time::sleep(TICK).await;
        }
        let mcp = self.get(routes::MCP).await?;
        if mcp.get("hboard").and_then(|item| string(item, "status")) != Some("connected") {
            return Err(MCP_ERROR);
        }
        Ok(())
    }

    async fn send_turn(&mut self, id: &str, text: &str) -> Result<(), Failure> {
        self.waiting_for_human = false;
        let result = self.prompt(id, text).await;
        if result.is_err() {
            self.reconcile = true;
        }
        result
    }

    async fn prompt(&self, id: &str, text: &str) -> Result<(), Failure> {
        let response = Self::checked(
            self.request(Method::POST, &routes::prompt(id))
                .timeout(TIMEOUT)
                .json(&json!({"parts": [{"type": "text", "text": text}]})),
        )
        .await?;
        if response.status() == StatusCode::NO_CONTENT {
            Ok(())
        } else {
            Err(PROTOCOL)
        }
    }

    async fn connect(&mut self) -> Result<(), Failure> {
        let response = tokio::time::timeout(
            TIMEOUT,
            Self::checked(self.request(Method::GET, routes::EVENT)),
        )
        .await
        .map_err(|_redacted| TRANSPORT)??;
        self.stream = Some(response);
        Ok(())
    }

    fn disconnected(&mut self) {
        self.stream = None;
        self.buffer.clear();
        self.reconnect_at = Instant::now() + TICK;
        self.reconcile = true;
    }

    async fn observe(&mut self, id: &str, journal: &Path) -> Result<Status, Failure> {
        if self.stream.is_none() {
            if Instant::now() < self.reconnect_at {
                return Ok(Status::Working);
            }
            if let Err(failure) = self.connect().await {
                self.disconnected();
                return Err(failure);
            }
        }
        self.deny_pending(journal).await?;
        let deadline = tokio::time::Instant::now() + TICK;
        loop {
            while let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
                let line: Vec<_> = self.buffer.drain(..=end).collect();
                if let Some(status) = self.event(&line, id, journal).await? {
                    return Ok(status);
                }
            }
            let stream = self.stream.as_mut().ok_or(TRANSPORT)?;
            match tokio::time::timeout_at(deadline, stream.chunk()).await {
                Ok(Ok(Some(bytes))) if self.buffer.len() + bytes.len() <= 1024 * 1024 => {
                    self.buffer.extend_from_slice(&bytes);
                }
                Ok(_) => {
                    self.disconnected();
                    return Ok(Status::Working);
                }
                Err(_) => break,
            }
        }
        if self.reconcile {
            return self.snapshot(id).await;
        }
        if self.waiting_for_human {
            Ok(Status::WaitingForHuman)
        } else {
            Ok(Status::Working)
        }
    }

    async fn event(
        &mut self,
        line: &[u8],
        id: &str,
        journal: &Path,
    ) -> Result<Option<Status>, Failure> {
        let Some(payload) = line.strip_prefix(b"data:") else {
            return Ok(None);
        };
        let event: Value = serde_json::from_slice(payload).map_err(|_redacted| PROTOCOL)?;
        let kind = string(&event, "type");
        if kind == Some("permission.asked") {
            self.deny_pending(journal).await?;
        }
        if event
            .get("properties")
            .and_then(|props| string(props, "sessionID"))
            != Some(id)
        {
            return Ok(None);
        }
        match kind {
            Some("session.idle") => Ok(Some(Status::Done)),
            Some("session.error") => Ok(Some(Status::Failed(Failure::SessionFailed))),
            Some("question.asked") => {
                self.waiting_for_human = true;
                Ok(Some(Status::WaitingForHuman))
            }
            Some("question.replied" | "question.rejected") => {
                self.waiting_for_human = false;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    async fn deny_pending(&self, journal: &Path) -> Result<(), Failure> {
        let pending = self.get(routes::PERMISSIONS).await?;
        for item in pending.as_array().ok_or(PROTOCOL)? {
            let id = id_of(item)?;
            Self::checked(
                self.request(Method::POST, &routes::reply(&id))
                    .timeout(TIMEOUT)
                    .json(&json!({"reply": "reject"})),
            )
            .await?;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(journal)
                .map_err(|_redacted| JOURNAL)?;
            writeln!(file, "opencode permission denied").map_err(|_redacted| JOURNAL)?;
        }
        Ok(())
    }

    async fn snapshot(&mut self, id: &str) -> Result<Status, Failure> {
        let statuses = self.get(routes::STATUS).await?;
        let states = statuses.as_object().ok_or(PROTOCOL)?;
        if states
            .get(id)
            .is_some_and(|state| string(state, "type") != Some("idle"))
        {
            self.reconcile = false;
            return Ok(Status::Working);
        }
        let session = self.get(&routes::session(id)).await?;
        if id_of(&session)? != id {
            return Err(PROTOCOL);
        }
        let messages = self.get(&routes::messages(id)).await?;
        let messages = messages.as_array().ok_or(PROTOCOL)?;
        if let Some(info) = messages
            .last()
            .and_then(|message| message.get("info"))
            .filter(|info| string(info, "role") == Some("assistant"))
        {
            if info.get("error").is_some_and(|error| !error.is_null()) {
                return Ok(Status::Failed(Failure::SessionFailed));
            }
            if info
                .get("time")
                .and_then(|time| time.get("completed"))
                .is_some_and(Value::is_number)
            {
                return Ok(Status::Done);
            }
        }
        // Never replay an interrupted or ambiguously delivered turn.
        Ok(Status::WaitingForHuman)
    }

    async fn abort(&self, id: &str) -> Result<(), Failure> {
        let response = Self::checked(
            self.request(Method::POST, &routes::abort(id))
                .timeout(TIMEOUT),
        )
        .await?;
        if response
            .json::<bool>()
            .await
            .map_err(|_redacted| PROTOCOL)?
        {
            Ok(())
        } else {
            Err(PROTOCOL)
        }
    }
}
