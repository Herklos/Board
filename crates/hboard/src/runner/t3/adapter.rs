use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use super::{Connection, LOST};
use crate::runner::{Adapter, Billing, Capabilities, Failure, SessionRef, StartSpec, Status};

const CONFIG: Failure = Failure::T3("E-RUN-131");
const RESPONSE: Failure = Failure::T3("E-RUN-132");
const STOP: Failure = Failure::T3("E-RUN-133");

/// Explicit project and model for a supervised T3 launch.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    project_id: String,
    provider: String,
    model: String,
    #[serde(default = "default_seconds")]
    max_seconds: u64,
}

const fn default_seconds() -> u64 {
    600
}

pub(in crate::runner) struct T3 {
    id: String,
    connection: Arc<Mutex<Connection>>,
    target: Target,
    billing: Billing,
    interrupt_at: Option<Instant>,
    uncertain_start: bool,
}

impl T3 {
    pub(in crate::runner) fn new(
        name: &str,
        connection: Arc<Mutex<Connection>>,
        target: Target,
        billing: Billing,
    ) -> Self {
        Self {
            id: name.to_owned(),
            connection,
            target,
            billing,
            interrupt_at: None,
            uncertain_start: false,
        }
    }
}

impl Adapter for T3 {
    fn allows_interrupt_only(&self) -> bool {
        true
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            start: true,
            status: true,
            interrupt: true,
            stop: false,
            billing: self.billing,
            harnesses: &["claude", "codex", "cursor"],
        }
    }

    fn start(&mut self, spec: StartSpec<'_>) -> Result<SessionRef, Failure> {
        if self.uncertain_start {
            return Err(RESPONSE);
        }
        let provider = match spec.harness {
            "claude" => "claude",
            "codex" => "codex",
            "cursor" => "cursor",
            _ => return Err(CONFIG),
        };
        if provider != self.target.provider
            || !thread_id(&self.target.project_id)
            || self.target.model.is_empty()
            || !(1..=600).contains(&self.target.max_seconds)
        {
            return Err(CONFIG);
        }
        let cwd = spec.cwd.to_str().ok_or(CONFIG)?;
        let mut connection = self.connection.lock().map_err(|_redacted| RESPONSE)?;
        let now = Instant::now();
        let cutoff = connection
            .deadline
            .checked_sub(Duration::from_secs(10))
            .ok_or(CONFIG)?;
        if cutoff <= now {
            return Err(Failure::T3(super::AUTH));
        }
        self.uncertain_start = !connection.lost;
        let result = connection.call(
            "t3_thread_launch",
            &json!({
                "projectId": self.target.project_id,
                "title": spec.role,
                "generateTitle": false,
                "runtimeMode": "approval-required",
                "modelSelection": {"provider": self.target.provider, "model": self.target.model},
                "workspaceStrategy": {"type": "existing_worktree", "worktreePath": cwd},
                "message": spec.initial_text,
                "clientRequestId": hex::encode(rand::random::<[u8; 16]>())
            }),
        ).map_err(Failure::T3)?;
        let id = result
            .get("threadId")
            .and_then(Value::as_str)
            .ok_or(RESPONSE)?;
        if !thread_id(id) || id == connection.token.as_ref() {
            return Err(RESPONSE);
        }
        self.uncertain_start = false;
        self.interrupt_at = Some(cutoff.min(now + Duration::from_secs(self.target.max_seconds)));
        Ok(SessionRef(id.to_owned()))
    }

    fn status(&mut self, session: &SessionRef) -> Result<Status, Failure> {
        let mut connection = self.connection.lock().map_err(|_redacted| RESPONSE)?;
        if self
            .interrupt_at
            .is_some_and(|cutoff| cutoff <= Instant::now())
        {
            self.interrupt_at = None;
            let _redacted = connection.request_interrupt(&session.0);
        }
        let result = connection.call(
            "t3_thread_read",
            &json!({"threadId": session.0, "limit": 1, "runLimit": 1, "maxCharsPerItem": 1}),
        );
        match result {
            Err(LOST) => Ok(Status::Failed(Failure::T3(LOST))),
            Err(code) => Err(Failure::T3(code)),
            Ok(result) => match result.pointer("/thread/status").and_then(Value::as_str) {
                Some("running" | "idle") => Ok(Status::Working),
                Some("waiting") => Ok(Status::WaitingForHuman),
                Some("completed") => Ok(Status::Done),
                Some("error") => Ok(Status::Failed(Failure::SessionFailed)),
                _ => Err(RESPONSE),
            },
        }
    }

    fn interrupt(&mut self, session: &SessionRef) -> Result<(), Failure> {
        self.connection
            .lock()
            .map_err(|_redacted| RESPONSE)?
            .request_interrupt(&session.0)
            .map_err(Failure::T3)
    }

    fn stop(&mut self, _: &SessionRef) -> Result<(), Failure> {
        Err(STOP)
    }
}

fn thread_id(id: &str) -> bool {
    let uuid = id.strip_prefix("mcp:").unwrap_or(id);
    uuid.len() == 36
        && uuid.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}
