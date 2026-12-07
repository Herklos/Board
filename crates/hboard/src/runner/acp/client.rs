//! Owned ACP v1 child. File and terminal capabilities are not advertised.

use std::io::{BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::super::{Adapter, Billing, Capabilities, Failure, SessionRef, StartSpec, Status};
use super::read_frame;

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

pub(in crate::runner) struct Agent {
    command: PathBuf,
    args: Vec<String>,
    billing: Billing,
    max_seconds: u64,
    daily_tokens: Option<u64>,
    mcp_command: String,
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
    pub(in crate::runner) fn new(
        command: PathBuf,
        args: Vec<String>,
        billing: Billing,
        max_seconds: u64,
        daily_tokens: Option<u64>,
        mcp_command: String,
    ) -> Self {
        Self {
            command,
            args,
            billing,
            max_seconds,
            daily_tokens,
            mcp_command,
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

    pub(in crate::runner) fn probe(
        command: &std::path::Path,
        args: &[String],
    ) -> Result<(), Failure> {
        let mut agent = Self::new(
            command.to_path_buf(),
            args.to_vec(),
            Billing::Local,
            600,
            None,
            "hboard".into(),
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
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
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

    fn shutdown(&mut self) {
        let pid = self.child.as_ref().map(Child::id);
        if let Some(pid) = pid {
            signal_own_group(pid, rustix::process::Signal::TERM);
        }
        self.stdin.take();
        let Some(child) = self.child.as_mut() else {
            return;
        };
        let deadline = Instant::now() + REAP_WAIT;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() >= deadline => break,
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(_) => break,
            }
        }
        if let Some(pid) = pid {
            signal_own_group(pid, rustix::process::Signal::KILL);
        }
        let _ = child.kill();
        let _ = child.wait();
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
        let params = json!({
            "cwd": spec.cwd,
            "mcpServers": [{
                "name": "hboard",
                "command": self.mcp_command,
                "args": ["mcp"],
                "env": []
            }]
        });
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
