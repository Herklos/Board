//! Driving code belongs exclusively to the runner executable.

use std::path::{Path, PathBuf};
use std::time::Duration;

pub mod acp;

/// Owner-local configuration loader.
pub mod config;
/// Read-only runner diagnostics.
pub mod doctor;
/// Explicit session-driving command.
pub mod drive;
/// HTTP implementation of the read-only queue.
pub mod http;
/// Owner-local `OpenCode` server and classic HTTP adapter.
pub mod opencode;
/// T3 loopback OAuth transport.
pub mod t3;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
/// Adapter billing mode.
#[derive(Debug)]
pub enum Billing {
    /// Usage charged to a provider API key.
    ApiKey,
    /// Usage charged to a subscription.
    Subscription,
    /// Local execution.
    Local,
}

/// Operations and harness programs advertised by an adapter.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "operations are independent capability flags"
)]
pub struct Capabilities {
    /// Can create sessions.
    pub start: bool,
    /// Can observe sessions.
    pub status: bool,
    /// Can interrupt sessions.
    pub interrupt: bool,
    /// Can stop sessions.
    pub stop: bool,
    /// Billing mode.
    pub billing: Billing,
    /// Supported harness programs.
    pub harnesses: &'static [&'static str],
}

/// Opaque adapter-scoped session identity; never journaled.
#[derive(Debug)]
pub struct SessionRef(pub String);

/// Fixed startup inputs, without credentials or daemon-provided text.
#[derive(Debug)]
pub struct StartSpec<'a> {
    /// Declared project role.
    pub role: &'a str,
    /// Owning project.
    pub project: &'a str,
    /// Local working directory.
    pub cwd: &'a Path,
    /// Selected harness program.
    pub harness: &'a str,
    /// Fixed role bootstrap text.
    pub initial_text: &'a str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
/// Sanitized failure reasons, independent of provider messages.
#[derive(Debug)]
pub enum Failure {
    /// Adapter transport unavailable.
    Unavailable,
    /// Adapter refused the operation.
    Rejected,
    /// Session reported terminal failure.
    SessionFailed,
    /// Runner token is absent, invalid or revoked.
    Unauthorized,
    /// Queue access was forbidden.
    Forbidden,
    /// Credential is not scoped as a runner.
    RunnerScope,
    /// Credential lacks a requested domain.
    DomainNotHeld,
    /// Fixed, redacted `OpenCode` diagnostic.
    OpenCode(&'static str),
    /// Fixed, redacted T3 diagnostic.
    T3(&'static str),
    /// Fixed, redacted ACP diagnostic.
    Acp(&'static str),
}

impl Failure {
    /// Stable diagnostic code for a queue failure.
    #[must_use]
    pub fn queue_code(self) -> &'static str {
        match self {
            Self::Unauthorized => "E-RUN-013",
            Self::Forbidden => "E-RUN-014",
            Self::RunnerScope => "E-RUN-015",
            Self::DomainNotHeld => "E-RUN-016",
            Self::Unavailable => "E-RUN-017",
            Self::Rejected | Self::SessionFailed => "E-RUN-018",
            Self::OpenCode(code) | Self::T3(code) | Self::Acp(code) => code,
        }
    }
}

/// Current session lifecycle state.
#[derive(Debug)]
pub enum Status {
    /// Session is active.
    Working,
    /// Session remains alive but needs a person.
    WaitingForHuman,
    /// Session finished successfully.
    Done,
    /// Session ended unsuccessfully.
    Failed(Failure),
}

/// Session lifecycle only; no `HBoard` write authority.
pub trait Adapter {
    /// Whether this adapter can run with interruption but no confirmed stop API.
    fn allows_interrupt_only(&self) -> bool {
        false
    }

    /// Local server identity, if the adapter owns a server.
    fn server_endpoint(&self) -> Option<(u32, u16)> {
        None
    }
    /// Stable instance identifier.
    fn id(&self) -> &str;
    /// Supported operations and billing mode.
    fn capabilities(&self) -> Capabilities;
    /// Start a session using the owner-approved fixed input.
    ///
    /// # Errors
    /// Returns a sanitized failure if the operation cannot complete.
    fn start(&mut self, spec: StartSpec<'_>) -> Result<SessionRef, Failure>;
    /// Observe the session, without assuming errors mean termination.
    ///
    /// # Errors
    /// Returns a sanitized failure if the operation cannot complete.
    fn status(&mut self, session: &SessionRef) -> Result<Status, Failure>;
    /// Request interruption.
    ///
    /// # Errors
    /// Returns a sanitized failure if the operation cannot complete.
    fn interrupt(&mut self, session: &SessionRef) -> Result<(), Failure>;
    /// Request stop; acknowledgement does not prove termination.
    ///
    /// # Errors
    /// Returns a sanitized failure if the operation cannot complete.
    fn stop(&mut self, session: &SessionRef) -> Result<(), Failure>;
}

/// Read-only eligibility filter.
#[derive(Debug)]
pub struct QueueKey {
    /// Project scope.
    pub project: String,
    /// Role scope.
    pub role: String,
    /// Team scope.
    pub team: String,
    /// Domain scope.
    pub domains: Vec<String>,
    /// Harness program.
    pub harness: String,
    /// Model family.
    pub model_family: String,
}

/// Read-only count source; no item or mutation API.
pub trait QueueSource {
    /// Poll until work is eligible or the wait expires.
    ///
    /// # Errors
    /// Returns a sanitized failure if the operation cannot complete.
    fn claimable(&mut self, key: &QueueKey, wait: Duration) -> Result<u64, Failure>;

    /// Refresh eligibility after this role's own attempt has ended.
    ///
    /// # Errors
    /// Returns a sanitized queue failure.
    fn reoffer(&mut self, key: &QueueKey, wait: Duration) -> Result<u64, Failure> {
        self.claimable(key, wait)
    }
}

/// Time input for daily windows and cooldowns.
pub trait Clock {
    /// Current Unix timestamp.
    fn unix_seconds(&self) -> u64;
}

/// Per-role bounds.
#[derive(serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
#[derive(Debug)]
pub struct Limits {
    /// Maximum attempts in a UTC day.
    pub daily_starts: u64,
    /// Optional maximum reported `OpenCode` tokens in a UTC day.
    pub daily_tokens: Option<i64>,
    /// Time before retry after a failure.
    pub cooldown_seconds: u64,
    /// Consecutive failures before tripping the breaker.
    pub consecutive_failures: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            daily_starts: 20,
            daily_tokens: None,
            cooldown_seconds: 300,
            consecutive_failures: 3,
        }
    }
}

/// One state machine per role. Mutable access serializes start and reconciliation.
#[derive(Debug)]
pub struct RoleRunner {
    key: QueueKey,
    cwd: PathBuf,
    initial_text: String,
    limits: Limits,
    declared_billing: Option<Billing>,
    metadata_token_env: Option<String>,
    granted_tools: Vec<String>,
    live: Option<SessionRef>,
    day: u64,
    starts: u64,
    failures: u64,
    retry_at: u64,
    queue_stopped: bool,
    store: Option<durable::Store>,
    acp_env: Vec<String>,
    agent_token_env: Option<String>,
}

mod durable;

/// Publish the owner-local stop marker.
/// # Errors
/// Returns an error when the private runtime directory or marker cannot be written.
pub fn request_stop(root: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    let runtime = root.join("runner");
    durable::directory(&runtime)?;
    durable::atomic(&runtime.join("runner.stop"), b"")
}

/// Exclusive owner-local runtime directory and journal.
#[derive(Debug)]
pub struct OwnerRun {
    root: PathBuf,
    _lock: std::fs::File,
}

impl OwnerRun {
    /// Acquire the process-wide owner lock before running any role.
    ///
    /// # Errors
    /// Opening the runtime directory or acquiring the lock can fail.
    pub fn acquire(root: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&root)?;
        let lock = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("runner.lock"))?;
        lock.try_lock().map_err(std::io::Error::from)?;
        Ok(Self { root, _lock: lock })
    }

    /// Run one role cycle and append its sanitized lifecycle event.
    ///
    /// # Errors
    /// Reading the marker or appending the journal can fail.
    pub fn cycle(
        &mut self,
        role: &mut RoleRunner,
        adapter: &mut (impl Adapter + ?Sized),
        queue: &mut impl QueueSource,
        clock: &impl Clock,
        wait: Duration,
    ) -> std::io::Result<()> {
        durable::directory(&self.root.join("runner"))?;
        if let Some(event) = role.tick(
            adapter,
            queue,
            clock,
            &self.root.join("runner/runner.stop"),
            wait,
        )? {
            journal(
                &self.root.join("runner/runner.log"),
                clock.unix_seconds(),
                event,
            )?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
/// Sanitized journal event.
#[derive(Debug)]
pub enum Event {
    /// Adapter accepted a start.
    Started,
    /// Session ended successfully.
    Done,
    /// A start or session failed.
    Failed(Failure),
    /// Stop requested but not yet confirmed.
    StopRequested,
    /// Queue permanently refused the role.
    QueueStopped(Failure),
}

impl RoleRunner {
    /// Add the configured declaration to every request made by this source.
    pub fn declare_queue(&self, source: &mut http::HttpQueue, kind: &str, instance: &str) {
        source.declare(kind, instance, &self.limits);
        if let Some(token) = self
            .metadata_token_env
            .as_ref()
            .and_then(|key| std::env::var(key).ok())
        {
            source.declare_role_token(&token);
        }
    }

    /// Construct a role from owner-local configuration.
    #[must_use]
    pub fn new(key: QueueKey, cwd: PathBuf, initial_text: String, limits: Limits) -> Self {
        Self {
            key,
            cwd,
            initial_text,
            limits,
            declared_billing: None,
            granted_tools: Vec::new(),
            metadata_token_env: None,
            live: None,
            day: 0,
            starts: 0,
            failures: 0,
            retry_at: 0,
            queue_stopped: false,
            store: None,
            acp_env: acp::default_env(),
            agent_token_env: None,
        }
    }

    pub(super) fn acp_env(&self) -> &[String] {
        &self.acp_env
    }

    pub(super) fn agent_token_env(&self) -> Option<&str> {
        self.agent_token_env.as_deref()
    }

    fn counts(&self, last_start: u64) -> durable::Counts {
        durable::Counts {
            day: self.day,
            starts: self.starts,
            failures: self.failures,
            retry_at: self.retry_at,
            last_start,
        }
    }

    fn restore_counts(&mut self, counts: durable::Counts) {
        self.day = counts.day;
        self.starts = counts.starts;
        self.failures = counts.failures;
        self.retry_at = counts.retry_at;
    }

    fn persist(&mut self, phase: durable::Phase) -> std::io::Result<()> {
        let last = self
            .store
            .as_ref()
            .and_then(|store| store.intent.as_ref())
            .map_or(0, |intent| intent.counts.last_start);
        let counts = self.counts(last);
        if let Some(store) = &mut self.store {
            store.update(phase, counts)?;
        }
        Ok(())
    }

    fn persist_started(&mut self, adapter: &(impl Adapter + ?Sized)) -> std::io::Result<()> {
        if let Some(session) = &self.live {
            self.persist(durable::Phase::Started {
                session: session.0.clone(),
                server: adapter.server_endpoint(),
            })?;
        }
        Ok(())
    }

    /// Configured read-only eligibility filter.
    #[must_use]
    pub fn queue_key(&self) -> &QueueKey {
        &self.key
    }

    fn failed(&mut self, now: u64, reason: Failure) -> Event {
        self.failures = self.failures.saturating_add(1);
        self.retry_at = now.saturating_add(self.limits.cooldown_seconds);
        Event::Failed(reason)
    }

    /// Reconcile one session or attempt at most one start.
    ///
    /// # Errors
    /// Checking the stop marker can fail.
    pub fn tick(
        &mut self,
        adapter: &mut (impl Adapter + ?Sized),
        queue: &mut impl QueueSource,
        clock: &impl Clock,
        stop_file: &Path,
        wait: Duration,
    ) -> std::io::Result<Option<Event>> {
        self.tick_until(adapter, queue, clock, || stop_file.try_exists(), wait)
    }

    fn tick_until(
        &mut self,
        adapter: &mut (impl Adapter + ?Sized),
        queue: &mut impl QueueSource,
        clock: &impl Clock,
        stopping: impl Fn() -> std::io::Result<bool>,
        wait: Duration,
    ) -> std::io::Result<Option<Event>> {
        let stop_requested = stopping()?;
        if let Some(session) = &self.live {
            let event = match adapter.status(session) {
                Ok(Status::Done) => {
                    self.failures = 0;
                    self.retry_at = clock
                        .unix_seconds()
                        .saturating_add(self.limits.cooldown_seconds);
                    Event::Done
                }
                Ok(Status::Failed(opencode::TOKEN_LIMIT)) => Event::Failed(opencode::TOKEN_LIMIT),
                Ok(Status::Failed(reason)) => self.failed(clock.unix_seconds(), reason),
                // A failed observation is not evidence that the session ended.
                Err(_) | Ok(Status::Working | Status::WaitingForHuman) => {
                    if stop_requested {
                        let _ = adapter.interrupt(session);
                        let _ = adapter.stop(session);
                        return Ok(Some(Event::StopRequested));
                    }
                    return Ok(None);
                }
            };
            self.persist(terminal_phase(event))?;
            self.live = None;
            return Ok(Some(event));
        }
        if stop_requested || self.queue_stopped || !self.can_start(clock.unix_seconds()) {
            return Ok(None);
        }
        let offer = if self.retry_at == 0 {
            queue.claimable(&self.key, wait)
        } else {
            queue.reoffer(&self.key, wait)
        };
        match offer {
            Ok(1..) => {}
            Ok(0) | Err(Failure::Unavailable | Failure::SessionFailed) => return Ok(None),
            Err(reason) => {
                self.queue_stopped = true;
                return Ok(Some(Event::QueueStopped(reason)));
            }
        }
        if stopping()? {
            return Ok(None);
        }
        let now = clock.unix_seconds();
        if !self.can_start(now) {
            return Ok(None);
        }
        let caps = adapter.capabilities();
        self.starts = self.starts.saturating_add(1);
        let counts = self.counts(now);
        if let Some(store) = &mut self.store {
            store.start(now, counts)?;
        }
        #[cfg(feature = "failpoints")]
        if std::env::var("HBOARD_FAILPOINT").as_deref() == Ok("runner_after_starting") {
            std::thread::park();
        }
        if !caps.start
            || !caps.status
            || !caps.interrupt
            || (!caps.stop && !adapter.allows_interrupt_only())
            || self
                .declared_billing
                .is_some_and(|mode| mode != caps.billing)
            || !caps.harnesses.contains(&self.key.harness.as_str())
        {
            let event = self.failed(now, Failure::Rejected);
            self.persist(durable::Phase::ended(durable::Outcome::Failed))?;
            return Ok(Some(event));
        }
        Ok(Some(
            match adapter.start(StartSpec {
                role: &self.key.role,
                project: &self.key.project,
                cwd: &self.cwd,
                harness: &self.key.harness,
                initial_text: &self.initial_text,
            }) {
                Ok(session) => {
                    self.live = Some(session);
                    self.persist_started(adapter)?;
                    Event::Started
                }
                Err(reason) => {
                    let event = self.failed(clock.unix_seconds(), reason);
                    self.persist(durable::Phase::ended(durable::Outcome::Failed))?;
                    event
                }
            },
        ))
    }

    fn can_start(&mut self, now: u64) -> bool {
        let day = now / 86_400;
        if day > self.day {
            self.day = day;
            self.starts = 0;
        }
        self.starts < self.limits.daily_starts
            && self.failures < self.limits.consecutive_failures
            && now >= self.retry_at
    }
}

fn terminal_phase(event: Event) -> durable::Phase {
    if matches!(event, Event::Failed(Failure::T3(t3::LOST))) {
        durable::Phase::Ended {
            outcome: durable::Outcome::Failed,
            reason: Some(durable::EndReason::LostAfterRestart),
        }
    } else {
        durable::Phase::ended(if matches!(event, Event::Done) {
            durable::Outcome::Done
        } else {
            durable::Outcome::Failed
        })
    }
}

/// Journal only fixed labels, never adapter payloads, identifiers, or prompts.
///
/// # Errors
/// Opening or appending the journal can fail.
pub fn journal(path: &Path, now: u64, event: Event) -> std::io::Result<()> {
    journal_for(path, now, event, None)
}

fn journal_for(
    path: &Path,
    now: u64,
    event: Event,
    role: Option<&QueueKey>,
) -> std::io::Result<()> {
    let subject = role.map_or_else(String::new, |key| format!(" {}/{}", key.project, key.role));
    let label = match event {
        Event::Started => "started",
        Event::Done => "ended done",
        Event::Failed(Failure::Unavailable) => "failed unavailable",
        Event::Failed(Failure::Rejected) => "failed rejected",
        Event::Failed(Failure::SessionFailed) => "ended session_failed",
        Event::Failed(Failure::OpenCode(code) | Failure::T3(code) | Failure::Acp(code)) => code,
        Event::Failed(_) => "failed",
        Event::QueueStopped(reason) => {
            return append_journal(
                path,
                &format!("{now}{subject} queue stopped {}\n", reason.queue_code()),
            );
        }
        Event::StopRequested => "stop requested",
    };
    append_journal(path, &format!("{now}{subject} {label}\n"))
}

fn append_journal(path: &Path, line: &str) -> std::io::Result<()> {
    static JOURNAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = JOURNAL
        .lock()
        .map_err(|_redacted| std::io::Error::other("E-RUN-053"))?;
    let mut body = match std::fs::read(path) {
        Ok(body) => body,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    body.extend_from_slice(line.as_bytes());
    durable::atomic(path, &body)
}
