//! Owned ACP v1 child. File and terminal capabilities are not advertised.

use std::io::{BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::super::{Adapter, Billing, Capabilities, Failure, SessionRef, StartSpec, Status};
use super::read_frame;

pub(in crate::runner) fn default_env() -> Vec<String> {
    ["PATH", "HOME", "LANG", "TERM"]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

const PROTOCOL: Failure = Failure::Acp("E-RUN-142");
const DENIED: Failure = Failure::Acp("E-RUN-143");
const CANCELLED: Failure = Failure::Acp("E-RUN-144");
const TOKENS: Failure = Failure::Acp("E-RUN-146");
pub(in crate::runner) const RESPONSE_WAIT: Duration = Duration::from_secs(2);
const REAP_WAIT: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Turn {
    Idle,
    Open,
    Ended,
    Cancelled,
    Failed,
}

pub(in crate::runner) struct Audit {
    pub token_occurrences: usize,
    pub file_mode_ok: bool,
    pub unexpected_env: Vec<String>,
    pub env_observed: bool,
}

fn argument_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .zip(args.iter().skip(1))
        .find_map(|(name, value)| (name == flag).then_some(value.as_str()))
}

pub(in crate::runner) struct Agent {
    command: PathBuf,
    args: Vec<String>,
    billing: Billing,
    max_seconds: u64,
    daily_tokens: Option<u64>,
    mcp_command: String,
    /// Environment variable holding the role agent token. The runner does not mint one.
    token_env: Option<String>,
    /// Test and doctor dry-run token. A real session leaves this empty and reads `token_env`.
    supplied_token: Option<String>,
    mcp_token: String,
    /// E-RUN-149 text naming the role and variable. Never includes a token value.
    #[cfg(test)]
    refusal: Option<String>,
    mcp_url: String,
    mcp_project: String,
    env_allow: Vec<String>,
    credential_dir: Option<PathBuf>,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    inbound: Option<Receiver<std::io::Result<Value>>>,
    next_id: i64,
    session_id: Option<String>,
    prompt_id: Option<i64>,
    turn: Turn,
    tokens: u64,
    started: Option<Instant>,
}

impl Agent {
    #[expect(
        clippy::too_many_arguments,
        reason = "one constructor carries the ACP command, MCP file, and environment allowlist"
    )]
    pub(in crate::runner) fn new(
        command: PathBuf,
        args: Vec<String>,
        billing: Billing,
        max_seconds: u64,
        daily_tokens: Option<u64>,
        mcp_command: String,
        token_env: Option<String>,
        mcp_url: String,
        mcp_project: String,
        env_allow: Vec<String>,
    ) -> Self {
        Self {
            command,
            args,
            billing,
            max_seconds,
            daily_tokens,
            mcp_command,
            token_env,
            supplied_token: None,
            mcp_token: String::new(),
            #[cfg(test)]
            refusal: None,
            mcp_url,
            mcp_project,
            env_allow,
            credential_dir: None,
            child: None,
            stdin: None,
            inbound: None,
            next_id: 1,
            session_id: None,
            prompt_id: None,
            turn: Turn::Idle,
            tokens: 0,
            started: None,
        }
    }

    /// Use a caller-supplied MCP token. Production sessions read `agent_token_env` instead.
    pub(in crate::runner) fn with_supplied_token(mut self, token: String) -> Self {
        self.supplied_token = Some(token);
        self
    }

    /// Refusal text for a missing agent token. It names the role and variable, never a value.
    #[cfg(test)]
    #[must_use]
    pub(super) fn refusal(&self) -> Option<&str> {
        self.refusal.as_deref()
    }

    /// Run initialize and session creation, then report the credential file and environment.
    ///
    /// # Errors
    /// Returns the same ACP failures as a normal start.
    pub(in crate::runner) fn audit(
        command: &std::path::Path,
        args: &[String],
        env_allow: &[String],
    ) -> Result<Audit, Failure> {
        let token = format!("audit-{}", rand::random::<u64>());
        let mut agent = Self::new(
            command.to_path_buf(),
            args.to_vec(),
            Billing::Local,
            600,
            None,
            "hboard".into(),
            None,
            "http://127.0.0.1:1".into(),
            "audit".into(),
            env_allow.to_vec(),
        )
        .with_supplied_token(token.clone());
        let cwd = std::env::temp_dir();
        let session = agent.start(StartSpec {
            role: "audit",
            project: "audit",
            cwd: &cwd,
            harness: "acp",
            initial_text: "audit",
        })?;
        let file = agent.credential_file().ok_or(Failure::Acp("E-RUN-147"))?;
        let mode = std::fs::metadata(&file).map_or(0, |meta| meta.permissions().mode() & 0o777);
        let parent_mode = file
            .parent()
            .and_then(|parent| std::fs::metadata(parent).ok())
            .map_or(0, |meta| meta.permissions().mode() & 0o777);
        let recorded = argument_value(args, "--session-out")
            .and_then(|path| std::fs::read_to_string(path).ok())
            .unwrap_or_default();
        let token_occurrences = recorded.matches(&token).count();
        let mut unexpected_env = Vec::new();
        let env_observed = argument_value(args, "--env-out").is_some();
        if let Some(path) = argument_value(args, "--env-out") {
            let names = std::fs::read_to_string(path).unwrap_or_default();
            let platform = [
                "LC_CTYPE",
                "__CF_USER_TEXT_ENCODING",
                "CPATH",
                "LIBRARY_PATH",
                "MANPATH",
                "SDKROOT",
            ];
            for line in names.lines().filter(|line| !line.is_empty()) {
                if env_allow.iter().any(|name| name == line) || platform.contains(&line) {
                    continue;
                }
                if std::env::var_os(line).is_some() {
                    unexpected_env.push(line.to_owned());
                }
            }
        }
        agent.stop(&session)?;
        Ok(Audit {
            token_occurrences,
            file_mode_ok: mode == 0o600 && parent_mode == 0o700,
            unexpected_env,
            env_observed,
        })
    }

    #[cfg(test)]
    pub(super) fn probe(command: &std::path::Path, args: &[String]) -> Result<(), Failure> {
        let mut agent = Self::new(
            command.to_path_buf(),
            args.to_vec(),
            Billing::Local,
            600,
            None,
            "hboard".into(),
            None,
            "http://127.0.0.1:1".into(),
            "probe".into(),
            default_env(),
        );
        agent.spawn()?;
        let params = json!({
            "protocolVersion": 1,
            "clientCapabilities": {},
            "clientInfo": {"name": "hboard", "version": "0"}
        });
        let result = agent.roundtrip("initialize", &params);
        agent.shutdown();
        let result = result?;
        if result.get("protocolVersion").and_then(Value::as_i64) == Some(1) {
            Ok(())
        } else {
            Err(PROTOCOL)
        }
    }

    fn spawn(&mut self) -> Result<(), Failure> {
        let mut command = Command::new(&self.command);
        command
            .args(&self.args)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for name in &self.env_allow {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command.process_group(0);
        let mut child = command
            .spawn()
            .map_err(|_spawn| Failure::Acp("E-RUN-141"))?;
        let stdout = child.stdout.take().ok_or(PROTOCOL)?;
        let stdin = child.stdin.take().ok_or(PROTOCOL)?;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("acp-stdio".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    match read_frame(&mut reader) {
                        Ok(value) => {
                            if tx.send(Ok(value)).is_err() {
                                break;
                            }
                        }
                        Err(err) => {
                            let _ = tx.send(Err(err));
                            break;
                        }
                    }
                }
            })
            .map_err(|_spawn| PROTOCOL)?;
        self.child = Some(child);
        self.stdin = Some(stdin);
        self.inbound = Some(rx);
        Ok(())
    }

    fn send(&mut self, value: &Value) -> Result<(), Failure> {
        let mut bytes = serde_json::to_vec(value).map_err(|_encode| PROTOCOL)?;
        bytes.push(b'\n');
        let stdin = self.stdin.as_mut().ok_or(PROTOCOL)?;
        stdin
            .write_all(&bytes)
            .and_then(|()| stdin.flush())
            .map_err(|_write| PROTOCOL)
    }

    fn roundtrip(&mut self, method: &str, params: &Value) -> Result<Value, Failure> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        self.wait_id(id)
    }

    fn wait_id(&mut self, id: i64) -> Result<Value, Failure> {
        let deadline = Instant::now() + RESPONSE_WAIT;
        loop {
            let value = self.recv_until(deadline)?;
            if value.get("id").and_then(Value::as_i64) == Some(id) && value.get("method").is_none()
            {
                if value.get("error").is_some() {
                    return Err(PROTOCOL);
                }
                return value.get("result").cloned().ok_or(PROTOCOL);
            }
            self.dispatch(&value)?;
        }
    }

    fn recv_until(&mut self, deadline: Instant) -> Result<Value, Failure> {
        let inbound = self.inbound.as_ref().ok_or(PROTOCOL)?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(PROTOCOL);
        }
        match inbound.recv_timeout(remaining) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(_)) | Err(_) => Err(PROTOCOL),
        }
    }

    fn dispatch(&mut self, value: &Value) -> Result<(), Failure> {
        if value.get("method").and_then(Value::as_str) == Some("session/request_permission") {
            return self.deny(value);
        }
        if let Some(id) = value.get("id").and_then(Value::as_i64) {
            if self.prompt_id == Some(id) {
                self.finish_prompt(value);
                return Ok(());
            }
        }
        self.note_usage(value);
        Ok(())
    }

    fn deny(&mut self, request: &Value) -> Result<(), Failure> {
        let option = request
            .pointer("/params/options")
            .and_then(Value::as_array)
            .and_then(|options| {
                options.iter().find(|option| {
                    option
                        .get("kind")
                        .and_then(Value::as_str)
                        .or_else(|| option.get("optionId").and_then(Value::as_str))
                        .is_some_and(|kind| kind.contains("reject"))
                })
            });
        let Some(option_id) = option.and_then(|option| option.get("optionId").cloned()) else {
            let id = request.get("id").cloned().ok_or(DENIED)?;
            self.send(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {"outcome": {"outcome": "cancelled"}}
            }))?;
            return Err(DENIED);
        };
        let id = request.get("id").cloned().ok_or(DENIED)?;
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {"outcome": {"outcome": "selected", "optionId": option_id}}
        }))
    }

    fn finish_prompt(&mut self, value: &Value) {
        self.prompt_id = None;
        self.turn = match value.pointer("/result/stopReason").and_then(Value::as_str) {
            Some("end_turn") => Turn::Ended,
            Some("cancelled") => Turn::Cancelled,
            _ => Turn::Failed,
        };
    }

    fn note_usage(&mut self, value: &Value) {
        if value.get("method").and_then(Value::as_str) != Some("session/update")
            || self.session_id.is_none()
            || value.pointer("/params/sessionId").and_then(Value::as_str)
                != self.session_id.as_deref()
        {
            return;
        }
        let update = value.pointer("/params/update");
        if update
            .and_then(|item| item.get("sessionUpdate"))
            .and_then(Value::as_str)
            != Some("usage_update")
        {
            return;
        }
        if let Some(used) = update
            .and_then(|item| item.get("used"))
            .and_then(Value::as_u64)
        {
            self.tokens = used;
        }
    }

    fn drain(&mut self) -> Result<(), Failure> {
        let deadline = Instant::now() + Duration::from_millis(50);
        while Instant::now() < deadline {
            let Some(inbound) = self.inbound.as_ref() else {
                return Err(PROTOCOL);
            };
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match inbound.recv_timeout(remaining) {
                Ok(Ok(value)) => self.dispatch(&value)?,
                Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => return Err(PROTOCOL),
                Err(mpsc::RecvTimeoutError::Timeout) => break,
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn child_id(&self) -> Option<u32> {
        self.child.as_ref().map(std::process::Child::id)
    }

    fn write_credential(&mut self) -> Result<String, Failure> {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let unsafe_line =
            |text: &str| text.is_empty() || text.bytes().any(|byte| byte == 0 || byte == b'\n');
        if unsafe_line(&self.mcp_token)
            || unsafe_line(&self.mcp_url)
            || unsafe_line(&self.mcp_project)
        {
            return Err(Failure::Acp("E-RUN-147"));
        }
        let dir = std::env::temp_dir().join(format!("hboard-acp-mcp-{}", rand::random::<u64>()));
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        builder
            .create(&dir)
            .map_err(|_create| Failure::Acp("E-RUN-147"))?;
        self.credential_dir = Some(dir.clone());
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|_mode| Failure::Acp("E-RUN-147"))?;
        let path = dir.join("mcp.env");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        let mut file = options
            .open(&path)
            .map_err(|_open| Failure::Acp("E-RUN-147"))?;
        let body = format!(
            "HBOARD_TOKEN={}\nHBOARD_URL={}\nHBOARD_PROJECT={}\n",
            self.mcp_token, self.mcp_url, self.mcp_project
        );
        file.write_all(body.as_bytes())
            .and_then(|()| file.set_permissions(std::fs::Permissions::from_mode(0o600)))
            .map_err(|_write| Failure::Acp("E-RUN-147"))?;
        Ok(path.display().to_string())
    }

    fn clear_credential(&mut self) {
        if let Some(dir) = self.credential_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    pub(super) fn credential_file(&self) -> Option<PathBuf> {
        self.credential_dir.as_ref().map(|dir| dir.join("mcp.env"))
    }

    fn shutdown(&mut self) {
        let pid = self.child.as_ref().map(Child::id);
        if let Some(pid) = pid {
            signal_own_group(pid, rustix::process::Signal::TERM);
        }
        self.stdin.take();
        if let Some(child) = self.child.as_mut() {
            let deadline = Instant::now() + REAP_WAIT;
            loop {
                match child.try_wait() {
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Ok(_) | Err(_) => break,
                }
            }
            if let Some(pid) = pid {
                signal_own_group(pid, rustix::process::Signal::KILL);
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        self.clear_credential();
    }
}

/// Signal `pid`'s group only when that group id is the child this runner spawned.
fn signal_own_group(pid: u32, signal: rustix::process::Signal) -> bool {
    let Ok(raw) = i32::try_from(pid) else {
        return false;
    };
    let Some(child) = rustix::process::Pid::from_raw(raw) else {
        return false;
    };
    let Ok(group) = rustix::process::getpgid(Some(child)) else {
        return false;
    };
    if group.as_raw_pid() != raw {
        return false;
    }
    rustix::process::kill_process_group(group, signal).is_ok()
}

impl Agent {
    fn resolve_token(&mut self, role: &str) -> Result<String, Failure> {
        let token = if let Some(token) = self.supplied_token.clone() {
            token
        } else if let Some(name) = self.token_env.clone() {
            match std::env::var(&name) {
                Ok(value) if !value.is_empty() => value,
                _ => {
                    return Err(self.missing_token(role, Some(&name)));
                }
            }
        } else {
            return Err(self.missing_token(role, None));
        };
        let unsafe_line =
            |text: &str| text.is_empty() || text.bytes().any(|byte| byte == 0 || byte == b'\n');
        if unsafe_line(&token) {
            return Err(Failure::Acp("E-RUN-147"));
        }
        Ok(token)
    }

    fn missing_token(&mut self, role: &str, variable: Option<&str>) -> Failure {
        let message = match variable {
            Some(name) => {
                format!("E-RUN-149: role {role} agent_token_env {name} is unset or empty")
            }
            None => format!("E-RUN-149: role {role} agent_token_env is absent"),
        };
        eprintln!("{message}");
        let _ = self.token_env.as_deref();
        #[cfg(test)]
        {
            self.refusal = Some(message);
        }
        Failure::Acp("E-RUN-149")
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Adapter for Agent {
    fn id(&self) -> &'static str {
        "acp"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            start: true,
            status: true,
            interrupt: true,
            stop: true,
            billing: self.billing,
            harnesses: &["acp"],
        }
    }

    fn start(&mut self, spec: StartSpec<'_>) -> Result<SessionRef, Failure> {
        self.tokens = 0;
        self.mcp_token = self.resolve_token(spec.role)?;
        if self.child.is_none() {
            self.spawn()?;
        }
        let params = json!({
            "protocolVersion": 1,
            "clientCapabilities": {},
            "clientInfo": {"name": "hboard", "version": "0"}
        });
        let initialized = self.roundtrip("initialize", &params)?;
        if initialized.get("protocolVersion").and_then(Value::as_i64) != Some(1) {
            return Err(PROTOCOL);
        }
        let credential = self.write_credential()?;
        let params = json!({
            "cwd": spec.cwd,
            "mcpServers": [{
                "name": "hboard",
                "command": self.mcp_command,
                "args": ["mcp", "--env-file", credential],
                "env": []
            }]
        });
        let encoded = serde_json::to_string(&params).map_err(|_encode| PROTOCOL)?;
        if !self.mcp_token.is_empty() && encoded.matches(&self.mcp_token).count() != 0 {
            return Err(Failure::Acp("E-RUN-147"));
        }
        let created = self.roundtrip("session/new", &params)?;
        let session = created
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or(PROTOCOL)?
            .to_owned();
        let id = self.next_id;
        self.next_id += 1;
        self.prompt_id = Some(id);
        self.turn = Turn::Open;
        self.started = Some(Instant::now());
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "session/prompt",
            "params": {
                "sessionId": session,
                "prompt": [{"type": "text", "text": spec.initial_text}]
            }
        }))?;
        self.session_id = Some(session.clone());
        Ok(SessionRef(session))
    }

    fn status(&mut self, session: &SessionRef) -> Result<Status, Failure> {
        if self.session_id.as_deref() != Some(&session.0) {
            return Err(PROTOCOL);
        }
        if self
            .started
            .is_some_and(|started| started.elapsed() >= Duration::from_secs(self.max_seconds))
        {
            self.interrupt(session)?;
            return Ok(Status::Failed(CANCELLED));
        }
        self.drain()?;
        if self.daily_tokens.is_some_and(|limit| self.tokens >= limit) {
            self.interrupt(session)?;
            return Ok(Status::Failed(TOKENS));
        }
        Ok(match self.turn {
            Turn::Ended => Status::Done,
            Turn::Cancelled => Status::Failed(CANCELLED),
            Turn::Failed => Status::Failed(PROTOCOL),
            Turn::Idle | Turn::Open => Status::Working,
        })
    }

    fn interrupt(&mut self, session: &SessionRef) -> Result<(), Failure> {
        if self.session_id.as_deref() != Some(&session.0) {
            return Err(PROTOCOL);
        }
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": "session/cancel",
            "params": {"sessionId": session.0}
        }))
    }

    fn stop(&mut self, _session: &SessionRef) -> Result<(), Failure> {
        self.shutdown();
        Ok(())
    }
}
