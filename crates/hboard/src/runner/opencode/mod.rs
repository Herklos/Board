//! `OpenCode` classic HTTP client and one server per owner-local role instance.

mod admission;
mod routes;
pub(super) mod state;
#[cfg(test)]
mod tests;
mod usage;

use std::fmt;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::{Client, Method, Response, StatusCode};
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use super::{Adapter, Billing, Capabilities, Failure, SessionRef, StartSpec, Status};
pub(super) use admission::DrivenAdapter;
pub(super) use usage::LIMIT as TOKEN_LIMIT;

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
const GUARD_IO: Duration = Duration::from_secs(2);
const DURATION_LIMIT: Failure = Failure::OpenCode("E-RUN-139");
pub(super) const DEFAULT_MAX_SECONDS: u64 = 600;
const CAPACITY: Failure = Failure::OpenCode("E-RUN-090 OpenCode waiting for server capacity");
const LIFECYCLE_CONFIG: Failure =
    Failure::OpenCode("E-RUN-091 OpenCode lifecycle configuration invalid");
const SAMPLE_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub(super) struct Lifecycle {
    count: Arc<AtomicU32>,
    limit: u32,
    idle: Duration,
    now: fn() -> Instant,
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self {
            count: Arc::default(),
            limit: 2,
            idle: Duration::from_secs(60),
            now: Instant::now,
        }
    }
}

impl Lifecycle {
    pub(super) fn from_env() -> Result<Self, Failure> {
        fn bounded(key: &str, default: u32, min: u32, max: u32) -> Result<u32, Failure> {
            match std::env::var(key) {
                Ok(value) => value
                    .parse()
                    .ok()
                    .filter(|n| (min..=max).contains(n))
                    .ok_or(LIFECYCLE_CONFIG),
                Err(std::env::VarError::NotPresent) => Ok(default),
                Err(_) => Err(LIFECYCLE_CONFIG),
            }
        }
        Ok(Self {
            limit: bounded("HBOARD_OPENCODE_MAX_SERVERS", 2, 1, 64)?,
            idle: Duration::from_secs(u64::from(bounded(
                "HBOARD_OPENCODE_IDLE_SECONDS",
                60,
                5,
                86400,
            )?)),
            ..Self::default()
        })
    }

    fn acquire(&self) -> Result<Slot, Failure> {
        self.count
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < self.limit).then_some(n + 1)
            })
            .map_err(|_occupied| CAPACITY)?;
        Ok(Slot(Arc::clone(&self.count)))
    }
}

struct Slot(Arc<AtomicU32>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// An already-rendered, ordered rule. Later `OpenCode` rules take precedence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// Comma-separated narrowing, passed only in the environment.
    pub domains: Option<String>,
    /// Owner-local discovery file for this role mapping.
    pub state_path: PathBuf,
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
    lifecycle: Lifecycle,
    idle_since: Option<Instant>,
    sampled_at: Option<Instant>,
    deferred: Option<Deferral>,
    reserved: Option<Arc<Slot>>,
    reload_roles: bool,
    max_seconds: u64,
    daily_tokens: Option<u64>,
    deadline: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Deferral {
    Capacity,
    Budget,
}

impl fmt::Debug for OpenCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("OpenCode").finish_non_exhaustive()
    }
}

struct Server {
    child: Option<Child>,
    verified_version: bool,
    endpoint: Option<(u32, u16)>,
    started_at: Instant,
    client: Client,
    base: String,
    password: String,
    stream: Option<Response>,
    buffer: Vec<u8>,
    reconnect_at: Instant,
    reconcile: bool,
    waiting_for_human: bool,
    slot: Arc<Slot>,
    state_path: Option<PathBuf>,
    launch_fence: Option<PathBuf>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let mut reaped = true;
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            reaped = child.wait().is_ok();
        }
        if reaped {
            if let Some(path) = &self.state_path {
                let _ = std::fs::remove_file(path);
                let _ = std::fs::remove_file(path.with_extension("identity"));
            }
            if let Some(path) = &self.launch_fence {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

pub(super) enum Recovery {
    Session(Option<SessionRef>),
    Stopped(super::durable::EndReason),
}

impl OpenCode {
    pub(super) fn recover(
        &mut self,
        expected: Option<&str>,
        resume: bool,
    ) -> Result<Recovery, Failure> {
        let fence = self.settings.state_path.with_extension("launching");
        let provisional = fence.try_exists().map_err(|_redacted| LAUNCH)?;
        let Some(state) = state::read_live(&self.settings.state_path)? else {
            if provisional
                && self
                    .runtime
                    .block_on(state::recover_fence(&fence, &self.settings.cwd))?
            {
                return Ok(Recovery::Stopped(
                    super::durable::EndReason::UnpublishedServer,
                ));
            }
            return Ok(Recovery::Session(None));
        };
        self.runtime.block_on(state.confirm())?;
        let slot = self.acquire()?;
        let mut server = Server::new(
            state.port,
            server_password(&self.settings, state.port),
            slot,
            (self.lifecycle.now)(),
        )?;
        let response = self
            .runtime
            .block_on(async {
                server
                    .request(Method::GET, routes::SESSIONS)
                    .timeout(TIMEOUT)
                    .send()
                    .await
            })
            .map_err(|_redacted| TRANSPORT)?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            self.runtime.block_on(state.stop())?;
            // Persist the stopped intent before removing the recovery record.
            return Ok(Recovery::Stopped(
                super::durable::EndReason::ObsoletePassword,
            ));
        }
        if !response.status().is_success() {
            return Err(PROTOCOL);
        }
        let listed: Value = self
            .runtime
            .block_on(response.json())
            .map_err(|_redacted| PROTOCOL)?;
        let mut matching = listed
            .as_array()
            .ok_or(PROTOCOL)?
            .iter()
            .filter(|item| string(item, "title") == Some("HBoard runner session"));
        let session = matching.next().map(id_of).transpose()?;
        if matching.next().is_some() || expected.is_some_and(|id| session.as_deref() != Some(id)) {
            return Err(RECOVERY);
        }
        if session
            .as_ref()
            .is_some_and(|id| id.contains(&self.settings.hboard_token))
        {
            return Err(PROTOCOL);
        }
        self.runtime.block_on(server.connect())?;
        if provisional {
            std::fs::remove_file(fence).map_err(|_redacted| LAUNCH)?;
        }
        server.reconcile = resume && session.is_some();
        server.endpoint = Some((state.pid, state.port));
        server.verified_version = state.version == VERSION;
        self.server = Some(server);
        if resume {
            self.session.clone_from(&session);
            if session.is_some() && self.deadline.is_none() {
                self.arm_deadline(0);
            }
            Ok(Recovery::Session(session.map(SessionRef)))
        } else {
            self.idle = session;
            Ok(Recovery::Session(None))
        }
    }

    pub(super) fn clear_stopped_state(&self, published: bool) -> Result<(), Failure> {
        if published {
            state::remove(&self.settings.state_path)?;
        }
        let fence = self.settings.state_path.with_extension("launching");
        match std::fs::remove_file(fence) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(Failure::OpenCode("E-RUN-123")),
        }
    }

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
            reload_roles: false,
            session: None,
            idle: None,
            stopped: false,
            lifecycle: Lifecycle::default(),
            idle_since: None,
            sampled_at: None,
            deferred: None,
            reserved: None,
            max_seconds: DEFAULT_MAX_SECONDS,
            daily_tokens: None,
            deadline: None,
        })
    }

    pub(super) fn with_lifecycle(mut self, lifecycle: Lifecycle) -> Self {
        self.lifecycle = lifecycle;
        self
    }

    pub(super) fn with_guards(
        mut self,
        max_seconds: u64,
        daily_tokens: Option<u64>,
        recovered_at: Option<u64>,
    ) -> Self {
        self.max_seconds = max_seconds;
        self.daily_tokens = daily_tokens;
        if let Some(at) = recovered_at {
            self.arm_deadline(Self::unix_seconds().saturating_sub(at));
        }
        self
    }

    fn unix_seconds() -> u64 {
        use super::Clock as _;
        super::drive::WallClock.unix_seconds()
    }

    fn arm_deadline(&mut self, elapsed: u64) {
        self.deadline =
            Some(Instant::now() + Duration::from_secs(self.max_seconds.saturating_sub(elapsed)));
    }

    fn usage_path(&self) -> PathBuf {
        self.settings.state_path.with_extension("usage.json")
    }

    fn check_budget(&self) -> Result<(), Failure> {
        if self.daily_tokens.is_some() {
            usage::Usage::load(&self.usage_path())?
                .check(Self::unix_seconds(), self.daily_tokens)?;
        }
        Ok(())
    }

    fn record_usage(&self, id: &str, messages: &Value) -> Result<(), Failure> {
        let path = self.usage_path();
        let now = Self::unix_seconds();
        let mut usage = usage::Usage::load(&path)?;
        let cost = usage.record(&path, now, id, messages)?;
        if cost > 0.0 && cost.is_finite() {
            self.log(&format!("OpenCode usage reported cost={cost}"));
        }
        usage.check(now, self.daily_tokens)
    }

    fn send_active_turn(&mut self, id: &str, text: &str) -> Result<(), Failure> {
        self.arm_deadline(0);
        let deadline = self.deadline.ok_or(CONFIG)?;
        let server = self.server.as_mut().ok_or(LAUNCH)?;
        match self.runtime.block_on(async {
            tokio::time::timeout_at(deadline.into(), server.send_turn(id, text)).await
        }) {
            Ok(Err(failure)) => {
                self.end_guarded_turn(&SessionRef(id.to_owned()), failure);
                Err(failure)
            }
            // Return the session so the runner can durably close it on the next tick.
            Ok(Ok(())) | Err(_) => Ok(()),
        }
    }

    fn end_guarded_turn(&mut self, session: &SessionRef, reason: Failure) -> Status {
        let aborted = self.server.as_ref().is_some_and(|server| {
            self.runtime.block_on(async {
                matches!(
                    tokio::time::timeout(GUARD_IO, server.abort(&session.0)).await,
                    Ok(Ok(()))
                )
            })
        });
        if aborted {
            self.idle = self.session.take();
            self.idle_since = Some((self.lifecycle.now)());
        } else {
            self.log("OpenCode guard abort unconfirmed");
            self.server = None;
            self.session = None;
        }
        self.deadline = None;
        Status::Failed(reason)
    }

    fn log(&self, message: &str) {
        let _ = super::append_journal(&self.settings.journal, &format!("{message}\n"));
    }

    fn acquire(&mut self) -> Result<Arc<Slot>, Failure> {
        match self.lifecycle.acquire() {
            Ok(slot) => {
                self.deferred = None;
                Ok(Arc::new(slot))
            }
            Err(reason) => {
                if self.deferred != Some(Deferral::Capacity) {
                    let id = &self.settings.id;
                    let role = if !id.contains(&self.settings.hboard_token)
                        && id.len() <= 128
                        && id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                    {
                        id.as_str()
                    } else {
                        "[redacted]"
                    };
                    self.log(&format!(
                        "E-RUN-090 OpenCode waiting for server capacity role={role}"
                    ));
                    self.deferred = Some(Deferral::Capacity);
                }
                Err(reason)
            }
        }
    }

    fn reserve(&mut self) -> Result<(), Failure> {
        let slot = if let Some(server) = &self.server {
            // Hold the existing slot through the start, even if its process exits
            // between admission and the adapter's process check.
            Arc::clone(&server.slot)
        } else {
            self.acquire()?
        };
        self.reserved = Some(slot);
        Ok(())
    }

    fn ensure_server(&mut self) -> Result<&mut Server, Failure> {
        if let Some(child) = self.server.as_mut().and_then(|s| s.child.as_mut()) {
            if child.try_wait().map_err(|_redacted| LAUNCH)?.is_some() {
                self.server = None;
            }
        }
        if self.server.is_none() {
            let slot = match self.reserved.take() {
                Some(slot) => slot,
                None => self.acquire()?,
            };
            let mut server = Server::launch(&self.settings, slot, (self.lifecycle.now)())?;
            self.runtime.block_on(server.ready())?;
            server.verified_version = true;
            if let Some((pid, port)) = server.endpoint {
                state::publish(&self.settings.state_path, pid, port)?;
            }
            if let Some(path) = &server.launch_fence {
                std::fs::remove_file(path).map_err(|_redacted| LAUNCH)?;
                server.launch_fence = None;
            }
            self.runtime.block_on(server.connect())?;
            server.reconcile = self.session.is_some();
            self.server = Some(server);
            self.idle_since = Some((self.lifecycle.now)());
            self.sampled_at = None;
        }
        self.server.as_mut().ok_or(LAUNCH)
    }
    fn maintain(&mut self) {
        let now = (self.lifecycle.now)();
        let Some(server) = self.server.as_ref() else {
            return;
        };
        let Some(pid) = server.child.as_ref().map(Child::id) else {
            return;
        };
        let idle_stop = self.session.is_none()
            && self
                .idle_since
                .is_some_and(|since| now.duration_since(since) >= self.lifecycle.idle);
        let sample_baseline = self.sampled_at.unwrap_or(server.started_at);
        if now.duration_since(sample_baseline) >= SAMPLE_INTERVAL
            || (idle_stop && self.sampled_at.is_none())
        {
            self.sampled_at = Some(now);
            let rss = Command::new("/bin/ps")
                .args(["-o", "rss=", "-p", &pid.to_string()])
                .env_clear()
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok()
                .filter(|output| output.status.success())
                .and_then(|output| String::from_utf8(output.stdout).ok())
                .and_then(|text| text.trim().parse::<u64>().ok());
            if let Some(rss) = rss {
                self.log(&format!("OpenCode server pid={pid} rss_kib={rss}"));
            } else {
                self.log(&format!("E-RUN-092 OpenCode RSS unavailable pid={pid}"));
            }
        }
        if idle_stop {
            if let Some(id) = self.idle.clone() {
                let _ = self.stop(&SessionRef(id));
            } else {
                self.server = None;
            }
            self.log(&format!("OpenCode server idle stop pid={pid}"));
        }
    }
}

impl OpenCode {
    /// Read the role's declared tools again before every session (runner loop).
    #[must_use]
    pub fn with_role_reload(mut self) -> Self {
        self.reload_roles = true;
        self
    }
}

impl Adapter for OpenCode {
    fn server_endpoint(&self) -> Option<(u32, u16)> {
        self.server.as_ref()?.endpoint
    }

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
        self.check_budget()?;
        if self.reload_roles {
            // Role declarations are read again before every session. OpenCode reads
            // its permissions once at launch, so a changed rule set needs a new server.
            let tools =
                super::config::granted_tools(spec.cwd, spec.role).map_err(Failure::OpenCode)?;
            let rules = render_permissions(&tools);
            if rules != self.settings.rules {
                if self.session.is_some() {
                    return Err(CONFIG);
                }
                self.server = None;
                self.idle = None;
                self.settings.rules = rules;
            }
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
            self.send_active_turn(&id, spec.initial_text)?;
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
            self.arm_deadline(0);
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
        self.send_active_turn(&id, spec.initial_text)?;
        Ok(SessionRef(id))
    }

    fn status(&mut self, session: &SessionRef) -> Result<Status, Failure> {
        self.check_session(session)?;
        if self.stopped {
            self.stopped = false;
            self.idle = self.session.take();
            self.deadline = None;
            return Ok(Status::Done);
        }
        let deadline = self.deadline.ok_or(CONFIG)?;
        if Instant::now() >= deadline {
            return Ok(self.end_guarded_turn(session, DURATION_LIMIT));
        }
        if self.check_budget() == Err(TOKEN_LIMIT) {
            return Ok(self.end_guarded_turn(session, TOKEN_LIMIT));
        }
        self.ensure_server()?;
        let server = self.server.as_mut().ok_or(LAUNCH)?;
        let journal = &self.settings.journal;
        let track_active_usage = self.daily_tokens.is_some();
        let result = self.runtime.block_on(async {
            tokio::time::timeout_at(deadline.into(), async {
                let mut messages = None;
                let observe = server.observe(&session.0, journal, &mut messages);
                let status = if track_active_usage {
                    tokio::time::timeout(GUARD_IO, observe)
                        .await
                        .unwrap_or(Err(TRANSPORT))
                } else {
                    observe.await
                };
                let usage = if messages.is_some() {
                    Ok(messages)
                } else if track_active_usage
                    || matches!(status, Ok(Status::Done | Status::Failed(_)))
                {
                    let route = routes::messages(&session.0);
                    tokio::time::timeout(GUARD_IO, server.get(&route))
                        .await
                        .map_err(|_elapsed| TRANSPORT)
                        .and_then(|result| result.map(Some))
                } else {
                    Ok(None)
                };
                (status, usage)
            })
            .await
        });
        let Ok((status, usage)) = result else {
            return Ok(self.end_guarded_turn(session, DURATION_LIMIT));
        };
        let usage = usage.and_then(|messages| {
            messages.map_or(Ok(()), |messages| self.record_usage(&session.0, &messages))
        });
        if usage == Err(usage::LIMIT) {
            return Ok(self.end_guarded_turn(session, usage::LIMIT));
        }
        let server = self.server.as_mut().ok_or(LAUNCH)?;
        if self.daily_tokens.is_some() {
            if usage.is_err() {
                server.reconcile = true;
            }
            usage?;
        }
        let status = status?;
        if matches!(status, Status::Done | Status::Failed(_)) {
            self.idle = self.session.take();
            self.idle_since = Some((self.lifecycle.now)());
            self.deadline = None;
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
        if self.idle.as_deref() != Some(&session.0) {
            self.check_session(session)?;
        }
        let mut server = self.server.take().ok_or(LAUNCH)?;
        let aborted = self.runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(2), server.abort(&session.0))
                .await
                .map_err(|_elapsed| TRANSPORT)?
        });
        if let Some(child) = &mut server.child {
            if child.try_wait().map_err(|_redacted| LAUNCH)?.is_none() {
                child.kill().map_err(|_redacted| LAUNCH)?;
            }
            child.wait().map_err(|_redacted| LAUNCH)?;
        }
        self.stopped = self.session.is_some();
        aborted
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

pub(super) fn render_config(settings: &Settings) -> Result<String, Failure> {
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
    let mut environment = std::collections::BTreeMap::from([
        ("HBOARD_TOKEN", "{env:HBOARD_TOKEN}"),
        ("HBOARD_URL", "{env:HBOARD_URL}"),
    ]);
    if settings.domains.is_some() {
        environment.insert("HBOARD_DOMAINS", "{env:HBOARD_DOMAINS}");
    }
    let mcp = json!({"hboard": {
        "type": "local",
        "command": [settings.hboard_binary.to_str().ok_or(CONFIG)?, "mcp"],
        "environment": environment,
        "enabled": true
    }});
    let body = format!("{{\"permission\":{{{permission}}},\"mcp\":{mcp}}}\n");
    if body.contains(&settings.hboard_token) {
        return Err(CONFIG);
    }
    Ok(body)
}

fn write_config(settings: &Settings) -> Result<PathBuf, Failure> {
    let body = render_config(settings)?;
    let path = settings.state_path.with_extension("config.json");
    super::durable::atomic(&path, body.as_bytes()).map_err(|_redacted| CONFIG)?;
    Ok(path)
}

fn server_password(settings: &Settings, port: u16) -> String {
    let mut hash = Sha256::new();
    hash.update(b"hboard/opencode/local-auth/v1\0");
    hash.update(port.to_be_bytes());
    hash.update(settings.hboard_token.as_bytes());
    hex::encode(hash.finalize())
}

impl Server {
    fn new(
        port: u16,
        password: String,
        slot: Arc<Slot>,
        started_at: Instant,
    ) -> Result<Self, Failure> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(2))
            .build()
            .map_err(|_redacted| TRANSPORT)?;
        Ok(Self {
            child: None,
            verified_version: false,
            endpoint: None,
            started_at,
            client,
            base: format!("http://127.0.0.1:{port}"),
            password,
            stream: None,
            buffer: Vec::new(),
            reconnect_at: Instant::now(),
            reconcile: false,
            waiting_for_human: false,
            slot,
            state_path: None,
            launch_fence: None,
        })
    }

    fn launch(settings: &Settings, slot: Arc<Slot>, started_at: Instant) -> Result<Self, Failure> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_redacted| LAUNCH)?;
        let port = listener.local_addr().map_err(|_redacted| LAUNCH)?.port();
        let mut server = Self::new(port, server_password(settings, port), slot, started_at)?;
        let config = write_config(settings)?;
        let fence = settings.state_path.with_extension("launching");
        if fence.try_exists().map_err(|_redacted| LAUNCH)?
            || settings
                .state_path
                .try_exists()
                .map_err(|_redacted| LAUNCH)?
        {
            return Err(Failure::OpenCode("E-RUN-108"));
        }
        super::durable::atomic(&fence, b"").map_err(|_redacted| LAUNCH)?;
        server.launch_fence = Some(fence);
        server.state_path = Some(settings.state_path.clone());
        drop(listener);
        let mut command = Command::new(&settings.binary);
        if let Some(domains) = &settings.domains {
            command.env("HBOARD_DOMAINS", domains);
        } else {
            command.env_remove("HBOARD_DOMAINS");
        }
        let child = command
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
            .map_err(|_redacted| LAUNCH)?;
        let pid = child.id();
        server.child = Some(child);
        server.endpoint = Some((pid, port));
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
        // Load directory configuration without exposing the response or creating a turn.
        Self::checked(self.request(Method::GET, routes::CONFIG).timeout(TIMEOUT)).await?;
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

    async fn observe(
        &mut self,
        id: &str,
        journal: &Path,
        messages: &mut Option<Value>,
    ) -> Result<Status, Failure> {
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
            return self.snapshot(id, messages).await;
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
            super::append_journal(journal, "opencode permission denied\n")
                .map_err(|_redacted| JOURNAL)?;
        }
        Ok(())
    }

    async fn snapshot(
        &mut self,
        id: &str,
        observed: &mut Option<Value>,
    ) -> Result<Status, Failure> {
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
        let messages = observed.insert(self.get(&routes::messages(id)).await?);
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
