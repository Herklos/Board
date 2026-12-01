//! Storage adapter trait and SQLite implementation.

pub mod devices;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A board record (task, spec_row, etc.)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub project: String,
    pub kind: String,
    pub status: String,
    pub fields_json: String,
    pub links_json: String,
    pub team: Option<String>,
    pub workflow: Option<String>,
    pub run_id: Option<String>,
    pub frozen_digest: Option<String>,
    pub hold_json: Option<String>,
    pub version: i64,
    pub created_at: String,
    pub updated_at: String,
}

/// A workflow run on a record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub record_id: String,
    pub workflow: String,
    pub yaml_snapshot: String,
    pub yaml_hash: String,
    pub state: String,
    pub created_at: String,
}

/// A step in a run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub run_id: String,
    pub record_id: String,
    pub flow_index: i64,
    /// The flow entry's name (e.g. builder.implement); empty for legacy rows.
    #[serde(default)]
    pub name: String,
    pub role: String,
    pub team: String,
    pub state: String,
    pub attempt: i64,
    pub max_attempts: i64,
    pub lease_owner: Option<String>,
    pub lease_expires_at: Option<String>,
    pub last_activity_at: Option<String>,
    pub next_run_at: Option<String>,
    pub commit_sha: Option<String>,
    pub payload_json: Option<String>,
}

/// A verifier verdict.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Verdict {
    pub id: String,
    pub step_id: String,
    pub record_id: String,
    pub decision: String,
    pub reason_code: Option<String>,
    pub failing_clause: Option<String>,
    pub note: Option<String>,
    pub commit_sha: String,
    pub digest: String,
    pub verifier_session: String,
    pub created_at: String,
}

/// An append-only event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub seq: i64,
    pub at: String,
    pub project: String,
    pub record_id: Option<String>,
    pub step_id: Option<String>,
    pub session_id: Option<String>,
    pub kind: String,
    pub idempotency_key: Option<String>,
    pub result_json: Option<String>,
}

/// An approval request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Approval {
    pub id: String,
    pub step_id: String,
    pub summary: String,
    pub summary_hash: String,
    pub state: String,
    pub decided_by: Option<String>,
    pub decided_at: Option<String>,
    pub note: Option<String>,
    /// Creation time (RFC 3339 UTC), set from the daemon clock when the
    /// approval is created. Rows predating migration 6 omit it in JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

/// A registered agent (role token).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agent {
    pub id: String,
    pub role: String,
    pub machine: String,
    pub token_hash: String,
    pub last_seen_at: Option<String>,
    /// The project this token belongs to (C8). Empty for legacy rows: they
    /// match any single-project daemon.
    #[serde(default)]
    pub project: String,
    /// S3: when the token was created (daemon clock, epoch seconds as text).
    /// None for rows that predate migration 5.
    #[serde(default)]
    pub created_at: Option<String>,
    /// S3: when the token was revoked (soft delete), if ever.
    #[serde(default)]
    pub revoked_at: Option<String>,
}

/// A joined session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub agent_id: String,
    pub role: String,
    pub team: String,
    pub harness: String,
    pub model: String,
    pub model_family: String,
    pub machine: String,
    pub joined_at: String,
    pub last_call_at: String,
}

/// A scheduled workflow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Schedule {
    pub id: String,
    pub workflow: String,
    pub cron: String,
    pub next_fire_at: String,
    pub catch_up: String,
}

/// A hold on a record or team.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hold {
    pub target: String,
    pub reason: String,
    pub who: String,
    pub since: String,
}

/// A judgement fact (M5-ready).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fact {
    pub id: String,
    pub record_id: String,
    pub kind: String,
    pub author_session: String,
    pub text: String,
    pub supersedes: Option<String>,
    pub created_at: String,
}

/// A landing lease (M4-ready).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LandingLease {
    pub project: String,
    pub trunk: String,
    pub holder_session: Option<String>,
    pub lease_expires_at: Option<String>,
}

/// Error type for store operations.
#[derive(Debug)]
pub enum StoreError {
    NotFound(String),
    Conflict(String),
    Backend(String),
    Json(serde_json::Error),
    /// The transaction closure returned an error; holds its JSON payload.
    Closure(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::NotFound(m) => write!(f, "not found: {}", m),
            StoreError::Conflict(m) => write!(f, "conflict: {}", m),
            StoreError::Backend(m) => write!(f, "backend: {}", m),
            StoreError::Json(e) => write!(f, "json: {}", e),
            StoreError::Closure(m) => write!(f, "closure error: {}", m),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<serde_json::Error> for StoreError {
    fn from(e: serde_json::Error) -> Self {
        StoreError::Json(e)
    }
}

/// Filter for listing records.
#[derive(Debug, Clone, Default)]
pub struct RecordFilter {
    pub kind: Option<String>,
    pub status: Option<String>,
    pub team: Option<String>,
    pub limit: Option<i64>,
}

/// The storage adapter trait. All board data goes through this.
pub trait Store: Send + Sync {
    // Records
    fn create_record(&self, rec: &Record) -> Result<(), StoreError>;
    fn get_record(&self, id: &str) -> Result<Record, StoreError>;
    fn update_record(&self, rec: &Record) -> Result<(), StoreError>;
    fn list_records(&self, filter: &RecordFilter) -> Result<Vec<Record>, StoreError>;
    /// List one project's records in (created_at, id) order, excluding the
    /// cursor key. A missing limit returns the entire remaining range.
    fn list_records_page(
        &self,
        project: &str,
        after: Option<(&str, &str)>,
        limit: Option<i64>,
    ) -> Result<Vec<Record>, StoreError>;

    // Runs
    fn create_run(&self, run: &Run) -> Result<(), StoreError>;
    fn get_run(&self, id: &str) -> Result<Run, StoreError>;
    fn update_run_state(&self, id: &str, state: &str) -> Result<(), StoreError>;

    // Steps
    fn create_step(&self, step: &Step) -> Result<(), StoreError>;
    fn get_step(&self, id: &str) -> Result<Step, StoreError>;
    fn update_step(&self, step: &Step) -> Result<(), StoreError>;
    fn list_steps_by_state(&self, project: &str, state: &str) -> Result<Vec<Step>, StoreError>;
    /// The steps of one record in deterministic run and flow order.
    fn list_steps_for_record(&self, record_id: &str) -> Result<Vec<Step>, StoreError>;
    fn list_queued_steps(
        &self,
        project: &str,
        role: &str,
        team: &str,
    ) -> Result<Vec<Step>, StoreError>;

    // Verdicts
    fn create_verdict(&self, v: &Verdict) -> Result<(), StoreError>;
    fn list_verdicts_for_record(&self, record_id: &str) -> Result<Vec<Verdict>, StoreError>;
    fn find_verdict(
        &self,
        step_id: &str,
        commit: &str,
        decision: &str,
    ) -> Result<Option<Verdict>, StoreError>;

    // Events
    fn append_event(&self, ev: &Event) -> Result<i64, StoreError>;
    fn get_event_by_key(&self, key: &str) -> Result<Option<Event>, StoreError>;
    fn list_events_since(&self, project: &str, since: i64) -> Result<Vec<Event>, StoreError> {
        self.list_events_page(project, since, None)
    }
    /// List events with seq strictly above since, in ascending seq order.
    fn list_events_page(
        &self,
        project: &str,
        since: i64,
        limit: Option<i64>,
    ) -> Result<Vec<Event>, StoreError>;

    // Approvals
    fn create_approval(&self, a: &Approval) -> Result<(), StoreError>;
    fn get_approval(&self, id: &str) -> Result<Approval, StoreError>;
    fn update_approval(&self, a: &Approval) -> Result<(), StoreError>;
    fn list_pending_approvals(&self, project: &str) -> Result<Vec<Approval>, StoreError>;
    /// H10 export: all approvals, any state, ordered by id.
    fn list_all_approvals(&self) -> Result<Vec<Approval>, StoreError>;
    /// H10 export: all verdicts, ordered by id.
    fn list_all_verdicts(&self) -> Result<Vec<Verdict>, StoreError>;
    /// H10 export: all runs, ordered by id.
    fn list_runs(&self) -> Result<Vec<Run>, StoreError>;

    // Agents (role tokens)
    fn create_agent(&self, a: &Agent) -> Result<(), StoreError>;
    fn get_agent_by_token_hash(&self, hash: &str) -> Result<Option<Agent>, StoreError>;
    fn delete_agent(&self, role: &str, machine: &str) -> Result<(), StoreError>;
    /// S3: soft-revoke an agent at time `at`; returns false when no active row
    /// matched. Adapters without a revoked column fall back to a hard delete.
    fn revoke_agent(&self, role: &str, machine: &str, at: &str) -> Result<bool, StoreError> {
        let _ = at;
        self.delete_agent(role, machine)?;
        Ok(true)
    }
    /// B8: all registered agents (token hashes included — never print them).
    /// Active rows only: revoked rows are invisible here.
    fn list_agents(&self) -> Result<Vec<Agent>, StoreError> {
        Ok(vec![])
    }
    /// S3: every agent row including revoked ones, for the owner list route.
    /// Adapters without a revoked column return the same as `list_agents`.
    fn list_agents_with_revoked(&self) -> Result<Vec<Agent>, StoreError> {
        self.list_agents()
    }
    fn update_agent_seen(&self, id: &str, at: &str) -> Result<(), StoreError>;

    // Sessions
    fn create_session(&self, s: &Session) -> Result<(), StoreError>;
    fn get_session(&self, id: &str) -> Result<Session, StoreError>;
    fn update_session_activity(&self, id: &str, at: &str) -> Result<(), StoreError>;
    fn list_sessions(&self) -> Result<Vec<Session>, StoreError>;

    // Schedules
    fn create_schedule(&self, s: &Schedule) -> Result<(), StoreError>;
    fn list_due_schedules(&self, now: &str) -> Result<Vec<Schedule>, StoreError>;
    fn update_schedule_fire(&self, id: &str, next: &str) -> Result<(), StoreError>;

    // Holds
    fn set_hold(&self, h: &Hold) -> Result<(), StoreError>;
    fn get_hold(&self, target: &str) -> Result<Option<Hold>, StoreError>;
    fn remove_hold(&self, target: &str) -> Result<(), StoreError>;
    fn list_holds(&self) -> Result<Vec<Hold>, StoreError>;

    // Facts
    fn create_fact(&self, f: &Fact) -> Result<(), StoreError>;
    fn list_facts_for_record(&self, record_id: &str) -> Result<Vec<Fact>, StoreError>;

    // Landing leases
    fn get_landing_lease(
        &self,
        project: &str,
        trunk: &str,
    ) -> Result<Option<LandingLease>, StoreError>;
    fn set_landing_lease(&self, l: &LandingLease) -> Result<(), StoreError>;

    /// Run `f` inside one transaction. The closure receives a `&dyn Store`
    /// bound to the open transaction and returns the call result on success;
    /// its `Err` payload is a JSON-serialised application error, returned to
    /// the caller as `StoreError::Closure`. Commits on Ok, rolls back on Err
    /// and on panic. Object-safe by design (Arc<dyn Store> is used); a nested
    /// call fails with `nested_transaction`.
    fn transact(
        &self,
        f: &mut dyn FnMut(&dyn Store) -> Result<Value, Value>,
    ) -> Result<Value, StoreError>;

    /// Schema version of the underlying database (B5 /v1/status, H7).
    /// Adapters without a schema return 0.
    fn schema_version(&self) -> Result<i64, StoreError> {
        Ok(0)
    }

    // N4: resource leases. Adapters without resources return the unsupported
    // error; the SQLite adapter implements all of them.
    fn list_resource_leases(&self, resource: &str) -> Result<Vec<ResourceLease>, StoreError> {
        let _ = resource;
        Err(StoreError::Backend(
            "resource leases not supported by this adapter".into(),
        ))
    }
    fn create_resource_lease(&self, l: &ResourceLease) -> Result<(), StoreError> {
        let _ = l;
        Err(StoreError::Backend(
            "resource leases not supported by this adapter".into(),
        ))
    }
    fn set_resource_lease_expiry(&self, step_id: &str, expires_at: &str) -> Result<(), StoreError> {
        let _ = (step_id, expires_at);
        Err(StoreError::Backend(
            "resource leases not supported by this adapter".into(),
        ))
    }
    fn delete_resource_leases_for_step(&self, step_id: &str) -> Result<(), StoreError> {
        let _ = step_id;
        Err(StoreError::Backend(
            "resource leases not supported by this adapter".into(),
        ))
    }
    fn delete_expired_resource_leases(&self, now: &str) -> Result<u64, StoreError> {
        let _ = now;
        Err(StoreError::Backend(
            "resource leases not supported by this adapter".into(),
        ))
    }
}

/// An N4 resource lease held by a step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceLease {
    pub resource: String,
    pub step_id: String,
    pub acquired_at: String,
    pub expires_at: String,
}

/// Helper: turn a JSON value into a pretty string for storage.
pub fn to_json(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}
