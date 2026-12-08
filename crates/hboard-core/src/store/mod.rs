//! Storage adapter trait and SQLite implementation.

pub mod content;
pub mod devices;
pub mod telemetry;

use serde::{Deserialize, Serialize};
use serde_json::Value;

fn field_tags(fields_json: &str) -> Vec<String> {
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(fields_json) else {
        return Vec::new();
    };
    let Some(items) = fields.get("tags").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let Some(text) = item.as_str() else {
            continue;
        };
        let tag = text.trim().to_ascii_lowercase();
        if tag.is_empty() || out.iter().any(|kept| kept == &tag) {
            continue;
        }
        out.push(tag);
    }
    out.sort();
    out
}

/// A board record (task, `spec_row`, etc.)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    /// Primary key. Other rows refer to the record by this value.
    pub id: String,
    /// Project this record belongs to (C8).
    pub project: String,
    /// Kind of board item, such as `task` or `spec_row`.
    pub kind: String,
    /// Current workflow status of the record.
    pub status: String,
    /// JSON object string of the record body (title, criterion, and other fields).
    pub fields_json: String,
    /// JSON array string of linked record ids. `[]` when there are no links.
    pub links_json: String,
    /// Team that owns the record, once a run has assigned one.
    pub team: Option<String>,
    /// Workflow name pinned to this record.
    pub workflow: Option<String>,
    /// Id of the run currently attached to this record.
    pub run_id: Option<String>,
    /// Digest frozen when verification starts. Later verdicts are checked against it.
    pub frozen_digest: Option<String>,
    /// JSON text of a hold attached to this record. None when unset.
    pub hold_json: Option<String>,
    /// Counter the engine increments on each write of this record.
    pub version: i64,
    /// When the record was filed, RFC 3339 UTC from the daemon clock.
    pub created_at: String,
    /// When the record was last written, RFC 3339 UTC from the daemon clock.
    pub updated_at: String,
    /// Domain memberships, in lexical order when read from the store.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub domains: Vec<String>,
}

/// A workflow run on a record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Run {
    /// Primary key of the run.
    pub id: String,
    /// Record this run advances.
    pub record_id: String,
    /// Workflow name this run executes.
    pub workflow: String,
    /// Canonical JSON of the workflow, pinned when the run starts.
    pub yaml_snapshot: String,
    /// SHA-256 of `yaml_snapshot`.
    pub yaml_hash: String,
    /// Run state, such as `queued`, `running`, `held`, `done`, `failed`, or `awaiting_landing`.
    pub state: String,
    /// When the run was created, RFC 3339 UTC from the daemon clock.
    pub created_at: String,
}

/// A step in a run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    /// Primary key of the step.
    pub id: String,
    /// Run this step belongs to.
    pub run_id: String,
    /// Record this step belongs to.
    pub record_id: String,
    /// Position of this step's entry in the pinned flow. The first entry is 0.
    pub flow_index: i64,
    /// The flow entry's name (e.g. builder.implement); empty for legacy rows.
    #[serde(default)]
    pub name: String,
    /// Role that may claim the step.
    pub role: String,
    /// Team the step is queued under.
    pub team: String,
    /// Step state: `queued`, `leased`, `verifying`, `accepted`, `failed`, `needs_check`, or `awaiting_approval`.
    pub state: String,
    /// Attempts consumed so far. A new step starts at 0.
    pub attempt: i64,
    /// Retry cap copied from the workflow entry.
    pub max_attempts: i64,
    /// Session id that currently holds the step lease.
    pub lease_owner: Option<String>,
    /// When the current lease expires, RFC 3339 UTC.
    pub lease_expires_at: Option<String>,
    /// Last lease renewal or step write, RFC 3339 UTC.
    pub last_activity_at: Option<String>,
    /// Earliest time the step may be claimed again, RFC 3339 UTC. None when it is not delayed.
    pub next_run_at: Option<String>,
    /// Commit submitted with the step's evidence.
    pub commit_sha: Option<String>,
    /// JSON string of the last submit payload (evidence, submitter, loop base).
    pub payload_json: Option<String>,
}

/// A verifier verdict.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Verdict {
    /// Primary key of the verdict.
    pub id: String,
    /// Step this verdict decides.
    pub step_id: String,
    /// Record the step belongs to.
    pub record_id: String,
    /// Verifier decision, `accept` or `reject`.
    pub decision: String,
    /// Short rejection code, when the verifier sent one.
    pub reason_code: Option<String>,
    /// Acceptance clause a `reject` names. The engine requires it for a reject.
    pub failing_clause: Option<String>,
    /// Free-text note from the verifier.
    pub note: Option<String>,
    /// Commit the verdict applies to.
    pub commit_sha: String,
    /// Record digest the verdict was checked against. It must match the frozen digest.
    pub digest: String,
    /// Session that submitted the verdict.
    pub verifier_session: String,
    /// When the verdict was stored, RFC 3339 UTC from the daemon clock.
    pub created_at: String,
}

/// An append-only event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    /// Sequence number assigned by the store on append. Callers may leave it 0.
    pub seq: i64,
    /// When the event was recorded, RFC 3339 UTC from the daemon clock.
    pub at: String,
    /// Project the event belongs to.
    pub project: String,
    /// Record the event is about, when it has one.
    pub record_id: Option<String>,
    /// Step the event is about, when it has one.
    pub step_id: Option<String>,
    /// Session that caused the event, when a session did.
    pub session_id: Option<String>,
    /// Event name, such as `submit`, `release`, or `reopen`.
    pub kind: String,
    /// Caller key for a repeat-safe call. Unique when set.
    pub idempotency_key: Option<String>,
    /// JSON string of the result stored with the event.
    pub result_json: Option<String>,
}

/// An approval request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Approval {
    /// Primary key of the approval.
    pub id: String,
    /// Gate step this approval decides.
    pub step_id: String,
    /// Text shown to the person who decides.
    pub summary: String,
    /// SHA-256 of `summary`, so the decided text can be checked later.
    pub summary_hash: String,
    /// Decision state: `pending`, `approved`, or `declined`.
    pub state: String,
    /// Who decided. None while the approval is still pending.
    pub decided_by: Option<String>,
    /// When the decision was stored, RFC 3339 UTC. None while pending.
    pub decided_at: Option<String>,
    /// Optional note recorded with the decision.
    pub note: Option<String>,
    /// Creation time (RFC 3339 UTC), set from the daemon clock when the
    /// approval is created. Rows predating migration 6 omit it in JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

/// A question asked from a leased step (N3).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Question {
    /// Primary key of the question.
    pub id: String,
    /// Project the question belongs to.
    pub project: String,
    /// Record the asking step is working on.
    pub record_id: String,
    /// Step that asked. The step stays leased while the question is open.
    pub step_id: String,
    /// Session that asked.
    pub asked_by_session: String,
    /// Role captured at ask time. Absent for legacy questions with no surviving session.
    #[serde(skip)]
    pub asked_by_role: Option<String>,
    /// Cleaned coordinator note, visible only in owner inbox projections.
    #[serde(skip)]
    pub pass_up_note: Option<String>,
    /// `open`, `passed`, `answered`, or `withdrawn`.
    pub state: String,
    /// The question text. At most 2 KiB after the caller's limit check.
    pub question: String,
    /// The answer text. None until the question is answered.
    pub answer: Option<String>,
    /// Who answered: a session id, or `person` for the owner route.
    pub answered_by: Option<String>,
    /// When the question was asked, RFC 3339 UTC from the daemon clock.
    pub created_at: String,
    /// When the question was answered, RFC 3339 UTC. None until then.
    pub answered_at: Option<String>,
}

/// A registered agent (role token).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agent {
    /// Stable id of the agent, formed from its role and machine.
    pub id: String,
    /// Role this token may join as.
    pub role: String,
    /// Machine the token was issued for.
    pub machine: String,
    /// SHA-256 of the role token. The raw token is never stored.
    pub token_hash: String,
    /// Last join or seen time, RFC 3339 UTC. None before the first join.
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
    /// Expected project-to-role memberships for a named identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memberships: Option<std::collections::BTreeMap<String, String>>,
}

/// A joined session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    /// Primary key of the session.
    pub id: String,
    /// Agent the session was opened with.
    pub agent_id: String,
    /// Role claimed at join.
    pub role: String,
    /// Team the session joined.
    pub team: String,
    /// Harness name reported at join.
    pub harness: String,
    /// Model name reported at join.
    pub model: String,
    /// Model family, used to keep a verifier independent of the builder.
    pub model_family: String,
    /// Machine copied from the agent at join.
    pub machine: String,
    /// When the session was opened, RFC 3339 UTC from the daemon clock.
    pub joined_at: String,
    /// When the session last called the engine, RFC 3339 UTC.
    pub last_call_at: String,
    /// Advisory skill identity, if supplied at join.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<SessionSkill>,
}

/// Advisory identity of the skill used by a harness session.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionSkill {
    /// The harness's skill directory name.
    pub name: String,
    /// The normalized lowercase SHA-256 content digest.
    pub digest: String,
}

impl Session {
    /// Constant until a second adapter records its own value. There is deliberately
    /// no stored column for the adapter today.
    #[must_use]
    pub const fn adapter(&self) -> crate::engine::session_adapter::SessionAdapter {
        crate::engine::session_adapter::SessionAdapter::Attach
    }
}

/// A scheduled workflow.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Schedule {
    /// Primary key of the schedule.
    pub id: String,
    /// Workflow started when the schedule fires.
    pub workflow: String,
    /// Five-field cron expression, evaluated in UTC.
    pub cron: String,
    /// Next fire time, RFC 3339 UTC. Due when this is at or before now.
    pub next_fire_at: String,
    /// Missed-fire policy. `skip` does not replay slots the daemon missed.
    pub catch_up: String,
}

/// A hold on a record or team.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hold {
    /// What is held: a record id, or a `team:` name.
    pub target: String,
    /// Why the hold was set.
    pub reason: String,
    /// Who set the hold (a person, `engine`, or `board`).
    pub who: String,
    /// When the hold started, RFC 3339 UTC from the daemon clock.
    pub since: String,
}

/// A judgement fact (M5-ready).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fact {
    /// Primary key of the fact.
    pub id: String,
    /// Record this fact is attached to.
    pub record_id: String,
    /// Fact kind: `attempt`, `decision`, `rejection`, `root_cause`, `note`, or `judgement`.
    pub kind: String,
    /// Session that wrote the fact.
    pub author_session: String,
    /// Fact body.
    pub text: String,
    /// Id of an earlier fact this one replaces.
    pub supersedes: Option<String>,
    /// When the fact was written, RFC 3339 UTC from the daemon clock.
    pub created_at: String,
}

/// A landing lease (M4-ready).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LandingLease {
    /// Project the lease belongs to.
    pub project: String,
    /// Trunk branch this lease covers.
    pub trunk: String,
    /// Session that holds the lease. None when the trunk is free.
    pub holder_session: Option<String>,
    /// When the lease stops counting as held, RFC 3339 UTC.
    pub lease_expires_at: Option<String>,
}

/// Error type for store operations.
#[derive(Debug)]
pub enum StoreError {
    /// The requested row does not exist. The string names what was missing.
    NotFound(String),
    /// The operation conflicts with current state, such as a nested transaction.
    Conflict(String),
    /// The storage backend failed, or it does not support the operation.
    Backend(String),
    /// JSON encode or decode failed while crossing the store boundary.
    Json(serde_json::Error),
    /// The transaction closure returned an error; holds its JSON payload.
    Closure(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::NotFound(m) => write!(f, "not found: {m}"),
            StoreError::Conflict(m) => write!(f, "conflict: {m}"),
            StoreError::Backend(m) => write!(f, "backend: {m}"),
            StoreError::Json(e) => write!(f, "json: {e}"),
            StoreError::Closure(m) => write!(f, "closure error: {m}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<serde_json::Error> for StoreError {
    fn from(e: serde_json::Error) -> Self {
        StoreError::Json(e)
    }
}

/// The engine record's pointer to its current approved revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentPointer {
    /// Approved revision id.
    pub revision_id: String,
    /// SHA-256 of that revision.
    pub digest: String,
    /// Adapter that publication will write.
    pub adapter: String,
}

/// Filter for listing records.
#[derive(Debug, Clone, Default)]
pub struct RecordFilter {
    /// If set, keep only records of this kind.
    pub kind: Option<String>,
    /// If set, keep only records in this status.
    pub status: Option<String>,
    /// If set, keep only records owned by this team.
    pub team: Option<String>,
    /// Maximum number of rows. None returns every match.
    pub limit: Option<i64>,
}

/// Owner dashboard counts for one domain.
#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct DomainCounts {
    /// Records outside terminal states.
    pub items_open: u64,
    /// All member records.
    pub items_total: u64,
    /// Pending approvals and record holds.
    pub waiting_approvals: u64,
    /// Distinct live sessions with a current lease.
    pub sessions_live: u64,
    /// Open papercut records.
    pub papercuts_open: u64,
}

/// Domain-scoped inbox sections backed by record associations.
#[derive(Debug)]
pub struct DomainInbox {
    /// Pending approvals for member records.
    pub approvals: Vec<Approval>,
    /// Steps that need a check.
    pub needs_check: Vec<Step>,
    /// Holds targeting member records.
    pub holds: Vec<Hold>,
    /// Unresolved drift on member documents.
    pub drift: Vec<ContentDrift>,
}

/// The storage adapter trait. All board data goes through this.
pub trait Store: Send + Sync {
    /// Return the grouped dashboard counts for a project.
    ///
    /// # Errors
    /// Returns a store error when the adapter cannot read the counts.
    fn domain_counts(
        &self,
        _project: &str,
        _active_after: &str,
        _now: &str,
    ) -> Result<std::collections::BTreeMap<String, DomainCounts>, StoreError> {
        Err(StoreError::Backend("domain counts unavailable".into()))
    }

    /// Read the record-associated sections of a domain inbox.
    ///
    /// # Errors
    /// Returns an error when the adapter cannot read the sections.
    fn domain_inbox(&self, _project: &str, _domain: &str) -> Result<DomainInbox, StoreError> {
        Err(StoreError::Backend("domain inbox unavailable".into()))
    }

    /// Read passed questions attached to records in one domain.
    ///
    /// # Errors
    /// Returns an error when the adapter cannot read the questions.
    fn domain_questions(&self, _project: &str, _domain: &str) -> Result<Vec<Question>, StoreError> {
        Err(StoreError::Backend("domain questions unavailable".into()))
    }

    /// Read stuck sessions associated with records in one domain.
    ///
    /// # Errors
    /// Returns an error when the adapter cannot read the sessions.
    fn domain_stuck_sessions(
        &self,
        _project: &str,
        _domain: &str,
        _active_after: &str,
    ) -> Result<Vec<StuckSession>, StoreError> {
        Err(StoreError::Backend(
            "domain stuck sessions unavailable".into(),
        ))
    }

    /// Promote the proposal bound to this gate, if any, within its transaction.
    ///
    /// # Errors
    ///
    /// Returns an error when the proposal cannot be promoted atomically.
    fn promote_approval_content(&self, _approval_id: &str, _now: i64) -> Result<bool, StoreError> {
        Ok(false)
    }

    /// Bind a revision to a pending gate. The default does nothing so test
    /// fakes keep compiling. SQLite stages inside the open transaction.
    ///
    /// # Errors
    ///
    /// Returns a store error when the gate cannot take the proposal.
    fn stage_content_proposal(
        &self,
        _approval_id: &str,
        _adapter: &str,
        _revision: &content::Revision,
    ) -> Result<(), StoreError> {
        Ok(())
    }

    /// Read the revision bound to a gate by `stage_content_proposal`, if any.
    /// The default reports none. SQLite reads `content_proposals`.
    ///
    /// # Errors
    ///
    /// Returns a store error when the proposal row cannot be read or decoded.
    fn staged_proposal(&self, _approval_id: &str) -> Result<Option<content::Revision>, StoreError> {
        Ok(None)
    }

    /// Read one approved revision. The default reports it missing.
    ///
    /// # Errors
    ///
    /// Returns `NotFound` when the adapter has no such revision.
    fn read_approved_revision(
        &self,
        doc_id: &str,
        revision_id: &str,
    ) -> Result<content::Revision, StoreError> {
        let _ = (doc_id, revision_id);
        Err(StoreError::NotFound("revision".into()))
    }

    /// True when a missing pointer is absent, or the approved mirror still
    /// matches the pointer digest. False when the approved bytes were altered.
    ///
    /// # Errors
    ///
    /// Returns a store error when the pointer cannot be read.
    fn content_pointer_verifies(&self, _doc_id: &str) -> Result<bool, StoreError> {
        Ok(true)
    }

    /// The record's current approved revision, when one has been promoted.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Backend`] when the adapter cannot read the pointer.
    fn document_pointer(&self, _doc_id: &str) -> Result<Option<DocumentPointer>, StoreError> {
        Ok(None)
    }

    /// Approved revisions of one document, oldest mirror row first.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Backend`] when the adapter cannot read the mirror.
    fn list_mirrored_revisions(&self, _doc_id: &str) -> Result<Vec<content::Revision>, StoreError> {
        Ok(Vec::new())
    }

    /// Digest of a revision that has been published to the content adapter.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Backend`] when the adapter cannot read the row.
    fn published_digest(
        &self,
        _doc_id: &str,
        _revision_id: &str,
    ) -> Result<Option<String>, StoreError> {
        Ok(None)
    }

    // Records
    /// Insert `rec`. The id must be new to the store.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_record(&self, rec: &Record) -> Result<(), StoreError>;
    /// Load one record by id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::NotFound` when no record has this id, and
    /// `StoreError::Backend` when the adapter cannot read it.
    fn get_record(&self, id: &str) -> Result<Record, StoreError>;
    /// Replace the stored row for this record's id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn update_record(&self, rec: &Record) -> Result<(), StoreError>;
    /// Records matching `filter`, oldest `created_at` first.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_records(&self, filter: &RecordFilter) -> Result<Vec<Record>, StoreError>;
    /// List one project's records in (`created_at`, id) order, excluding the
    /// cursor key. A missing limit returns the entire remaining range.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read the page.
    fn list_records_page(
        &self,
        project: &str,
        after: Option<(&str, &str)>,
        limit: Option<i64>,
    ) -> Result<Vec<Record>, StoreError>;
    /// List a page restricted to one domain membership in the project.
    ///
    /// # Errors
    /// Returns a store error when the adapter cannot read the page.
    fn list_domain_records(
        &self,
        _project: &str,
        _domain: &str,
        _after: Option<(&str, &str)>,
        _limit: Option<i64>,
    ) -> Result<Vec<Record>, StoreError> {
        Err(StoreError::Backend("domain reads unavailable".into()))
    }
    /// Records in one project, optionally one domain and one tag, in page order.
    ///
    /// # Errors
    /// Returns a store error when the page cannot be read.
    fn list_filtered_records(
        &self,
        project: &str,
        domain: Option<&str>,
        tag: Option<&str>,
        after: Option<(&str, &str)>,
        limit: Option<i64>,
    ) -> Result<Vec<Record>, StoreError> {
        let mut rows = match domain {
            Some(domain) => self.list_domain_records(project, domain, after, None)?,
            None => self.list_records_page(project, after, None)?,
        };
        if let Some(tag) = tag {
            let tag = tag.trim().to_ascii_lowercase();
            rows.retain(|rec| field_tags(&rec.fields_json).iter().any(|item| item == &tag));
        }
        if let Some(limit) = limit.filter(|limit| *limit >= 0) {
            let keep = usize::try_from(limit).unwrap_or(usize::MAX);
            rows.truncate(keep);
        }
        Ok(rows)
    }
    /// Tag names and record counts, highest count first, then name. At most 200.
    ///
    /// # Errors
    /// Returns a store error when the index cannot be read.
    fn list_tag_counts(
        &self,
        project: &str,
        domain: Option<&str>,
    ) -> Result<Vec<(String, i64)>, StoreError> {
        let rows = match domain {
            Some(domain) => self.list_domain_records(project, domain, None, None)?,
            None => self.list_records_page(project, None, None)?,
        };
        let mut counts = std::collections::BTreeMap::<String, i64>::new();
        for rec in rows {
            for tag in field_tags(&rec.fields_json) {
                *counts.entry(tag).or_insert(0) += 1;
            }
        }
        let mut listed: Vec<(String, i64)> = counts.into_iter().collect();
        listed.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
        listed.truncate(200);
        Ok(listed)
    }
    /// W8-1: batch form of [`Store::get_record`] — one lookup for many ids
    /// instead of one query per id (the needs-you inbox). Adapters without a
    /// batched query fall back to one `get_record` per id; missing ids are
    /// skipped, like `get_record` returning `NotFound`.
    ///
    /// # Errors
    ///
    /// Returns the first underlying error; with the default fallback only a
    /// backend failure of `get_record` other than `NotFound` propagates.
    fn list_records_by_ids(&self, ids: &[String]) -> Result<Vec<Record>, StoreError> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Ok(r) = self.get_record(id) {
                out.push(r);
            }
        }
        Ok(out)
    }

    // Runs
    /// Insert a run.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_run(&self, run: &Run) -> Result<(), StoreError>;
    /// Load one run by id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::NotFound` when no run has this id, and
    /// `StoreError::Backend` when the adapter cannot read it.
    fn get_run(&self, id: &str) -> Result<Run, StoreError>;
    /// Set the state of one run.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the state.
    fn update_run_state(&self, id: &str, state: &str) -> Result<(), StoreError>;

    // Steps
    /// Insert a step.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_step(&self, step: &Step) -> Result<(), StoreError>;
    /// Load one step by id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::NotFound` when no step has this id, and
    /// `StoreError::Backend` when the adapter cannot read it.
    fn get_step(&self, id: &str) -> Result<Step, StoreError>;
    /// Replace the stored row for this step's id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn update_step(&self, step: &Step) -> Result<(), StoreError>;
    /// Steps currently in `state`, in insertion order.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_steps_by_state(&self, project: &str, state: &str) -> Result<Vec<Step>, StoreError>;
    /// The steps of one record in deterministic run and flow order.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_steps_for_record(&self, record_id: &str) -> Result<Vec<Step>, StoreError>;
    /// Queued steps for this role and team, in insertion order.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_queued_steps(
        &self,
        project: &str,
        role: &str,
        team: &str,
    ) -> Result<Vec<Step>, StoreError>;
    /// Queued and verifying steps, oldest row first.
    ///
    /// The SQLite adapter orders both states by `rowid`. The default
    /// concatenates the queued list and then the verifying list, and each of
    /// those lists is already oldest-first.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_resource_waiters(&self, project: &str) -> Result<Vec<Step>, StoreError> {
        let mut steps = self.list_steps_by_state(project, "queued")?;
        steps.extend(self.list_steps_by_state(project, "verifying")?);
        Ok(steps)
    }
    /// W8-1: batch form of [`Store::get_step`]; see
    /// [`Store::list_records_by_ids`] for the fallback semantics.
    ///
    /// # Errors
    ///
    /// Same contract as [`Store::list_records_by_ids`].
    fn list_steps_by_ids(&self, ids: &[String]) -> Result<Vec<Step>, StoreError> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Ok(s) = self.get_step(id) {
                out.push(s);
            }
        }
        Ok(out)
    }

    // Verdicts
    /// Insert a verdict.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_verdict(&self, v: &Verdict) -> Result<(), StoreError>;
    /// Verdicts for one record, oldest `created_at` first.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_verdicts_for_record(&self, record_id: &str) -> Result<Vec<Verdict>, StoreError>;
    /// The verdict for this step, commit, and decision, if one exists.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read. A miss is
    /// `Ok(None)`, not an error.
    fn find_verdict(
        &self,
        step_id: &str,
        commit: &str,
        decision: &str,
    ) -> Result<Option<Verdict>, StoreError>;

    // Events
    /// Count successful papercut filings in this session since the UTC day began.
    ///
    /// # Errors
    ///
    /// Returns a store error when the event lookup fails.
    fn count_papercuts_since(
        &self,
        project: &str,
        session_id: &str,
        since: &str,
    ) -> Result<usize, StoreError> {
        Ok(self
            .list_events_since(project, 0)?
            .into_iter()
            .filter(|event| {
                event.kind == "report_papercut"
                    && event.session_id.as_deref() == Some(session_id)
                    && event.at.as_str() >= since
            })
            .count())
    }

    /// Append `ev` and return the sequence number the store assigned.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot append the event.
    fn append_event(&self, ev: &Event) -> Result<i64, StoreError>;
    /// The event stored under this idempotency key, if any.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read. A missing
    /// key is `Ok(None)`, not an error.
    fn get_event_by_key(&self, key: &str) -> Result<Option<Event>, StoreError>;
    /// Events for `project` with `seq` strictly above `since`, in ascending order.
    /// Forwards to `list_events_page` with no limit.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the page read fails.
    fn list_events_since(&self, project: &str, since: i64) -> Result<Vec<Event>, StoreError> {
        self.list_events_page(project, since, None)
    }
    /// List events with seq strictly above since, in ascending seq order.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read the page.
    fn list_events_page(
        &self,
        project: &str,
        since: i64,
        limit: Option<i64>,
    ) -> Result<Vec<Event>, StoreError>;

    /// Payload of the most recent record freeze after its last reopen.
    ///
    /// # Errors
    ///
    /// Returns a store error when the event lookup fails.
    fn latest_freeze(&self, project: &str, record_id: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .list_events_since(project, 0)?
            .into_iter()
            .rev()
            .find(|event| {
                event.record_id.as_deref() == Some(record_id)
                    && matches!(event.kind.as_str(), "freeze" | "reopen")
            })
            .filter(|event| event.kind == "freeze")
            .and_then(|event| event.result_json))
    }

    // Approvals
    /// Insert an approval.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_approval(&self, a: &Approval) -> Result<(), StoreError>;
    /// Load one approval by id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::NotFound` when no approval has this id, and
    /// `StoreError::Backend` when the adapter cannot read it.
    fn get_approval(&self, id: &str) -> Result<Approval, StoreError>;
    /// Replace the stored row for this approval's id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn update_approval(&self, a: &Approval) -> Result<(), StoreError>;
    /// Approvals still in `pending`, ordered by id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_pending_approvals(&self, project: &str) -> Result<Vec<Approval>, StoreError>;
    /// H10 export: all approvals, any state, ordered by id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_all_approvals(&self) -> Result<Vec<Approval>, StoreError>;
    /// H10 export: all verdicts, ordered by id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_all_verdicts(&self) -> Result<Vec<Verdict>, StoreError>;
    /// H10 export: all runs, ordered by id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_runs(&self) -> Result<Vec<Run>, StoreError>;

    /// Read the stored authority in deterministic order.
    ///
    /// # Errors
    /// Returns a store error on read failure.
    fn agent_domains(&self, _agent_id: &str) -> Result<Vec<String>, StoreError> {
        Ok(vec![crate::config::domains::DEFAULT_DOMAIN.into()])
    }

    /// Set a newly created token's authority within its creation transaction.
    ///
    /// # Errors
    /// Returns a store error on write failure.
    fn set_agent_domains(&self, _agent_id: &str, _domains: &[String]) -> Result<(), StoreError> {
        Err(StoreError::Backend(
            "token domain storage is unsupported".into(),
        ))
    }

    /// Read the effective scope of a session.
    ///
    /// # Errors
    /// Returns a store error on read failure.
    fn session_domains(&self, _session_id: &str) -> Result<Vec<String>, StoreError> {
        Ok(Vec::new())
    }

    /// Persist the effective scope within the join transaction.
    ///
    /// # Errors
    /// Returns a store error on write failure.
    fn set_session_domains(
        &self,
        _project: &str,
        _session_id: &str,
        _domains: &[String],
    ) -> Result<(), StoreError> {
        Ok(())
    }

    // Agents (role tokens)
    /// Insert a role-token row.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_agent(&self, a: &Agent) -> Result<(), StoreError>;
    /// The active agent for this token hash. Revoked rows do not match.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read. No active
    /// row is `Ok(None)`, not an error.
    fn get_agent_by_token_hash(&self, hash: &str) -> Result<Option<Agent>, StoreError>;
    /// Hard-delete the agent for this role and machine.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot delete the row.
    fn delete_agent(&self, role: &str, machine: &str) -> Result<(), StoreError>;
    /// S3: soft-revoke an agent at time `at`; returns false when no active row
    /// matched. Adapters without a revoked column fall back to a hard delete.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the revoke, or the fallback hard
    /// delete, cannot be written.
    fn revoke_agent(&self, role: &str, machine: &str, at: &str) -> Result<bool, StoreError> {
        let _ = at;
        self.delete_agent(role, machine)?;
        Ok(true)
    }
    /// Revoke the exact credential, leaving any replacement untouched.
    ///
    /// # Errors
    /// Returns an error when the adapter cannot revoke the credential.
    fn revoke_agent_hash(&self, _hash: &str, _at: &str) -> Result<bool, StoreError> {
        Err(StoreError::Backend(
            "revocation by token hash is unsupported".into(),
        ))
    }
    /// B8: all registered agents (token hashes included — never print them).
    /// Active rows only: revoked rows are invisible here.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot list agents.
    /// The default implementation returns an empty list.
    fn list_agents(&self) -> Result<Vec<Agent>, StoreError> {
        Ok(vec![])
    }
    /// S3: every agent row including revoked ones, for the owner list route.
    /// Adapters without a revoked column return the same as `list_agents`.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the underlying list fails.
    fn list_agents_with_revoked(&self) -> Result<Vec<Agent>, StoreError> {
        self.list_agents()
    }
    /// Set `last_seen_at` to `at`.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the stamp.
    fn update_agent_seen(&self, id: &str, at: &str) -> Result<(), StoreError>;

    // Sessions
    /// Insert a joined session.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_session(&self, s: &Session) -> Result<(), StoreError>;
    /// Load one session by id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::NotFound` when no session has this id, and
    /// `StoreError::Backend` when the adapter cannot read it.
    fn get_session(&self, id: &str) -> Result<Session, StoreError>;
    /// Set `last_call_at` to `at`.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the stamp.
    fn update_session_activity(&self, id: &str, at: &str) -> Result<(), StoreError>;
    /// Every session, oldest `joined_at` first.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_sessions(&self) -> Result<Vec<Session>, StoreError>;

    // Schedules
    /// Insert a schedule.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_schedule(&self, s: &Schedule) -> Result<(), StoreError>;
    /// Schedules whose `next_fire_at` is at or before `now`.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_due_schedules(&self, now: &str) -> Result<Vec<Schedule>, StoreError>;
    /// Set `next_fire_at` to `next`.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the stamp.
    fn update_schedule_fire(&self, id: &str, next: &str) -> Result<(), StoreError>;

    // Holds
    /// Insert or replace the hold on `h.target`.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the hold.
    fn set_hold(&self, h: &Hold) -> Result<(), StoreError>;
    /// The hold on `target`, if one is set.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read. No hold is
    /// `Ok(None)`, not an error.
    fn get_hold(&self, target: &str) -> Result<Option<Hold>, StoreError>;
    /// Delete the hold on `target`, if any.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot delete the hold.
    fn remove_hold(&self, target: &str) -> Result<(), StoreError>;
    /// Every hold, ordered by target.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_holds(&self) -> Result<Vec<Hold>, StoreError>;

    // Facts
    /// Insert a judgement fact.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_fact(&self, f: &Fact) -> Result<(), StoreError>;
    /// Facts for one record, oldest `created_at` first.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_facts_for_record(&self, record_id: &str) -> Result<Vec<Fact>, StoreError>;

    // Landing leases
    /// The landing lease for this project and trunk, if one is stored.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read. No lease is
    /// `Ok(None)`, not an error.
    fn get_landing_lease(
        &self,
        project: &str,
        trunk: &str,
    ) -> Result<Option<LandingLease>, StoreError>;
    /// Insert or replace the landing lease for this project and trunk.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the lease.
    fn set_landing_lease(&self, l: &LandingLease) -> Result<(), StoreError>;

    /// Run `f` inside one transaction. The closure receives a `&dyn Store`
    /// bound to the open transaction and returns the call result on success;
    /// its `Err` payload is a JSON-serialised application error, returned to
    /// the caller as `StoreError::Closure`. Commits on Ok, rolls back on Err
    /// and on panic. Object-safe by design (Arc<dyn Store> is used); a nested
    /// call fails with `nested_transaction`.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Conflict` when a transaction is already open,
    /// `StoreError::Closure` when `f` returns `Err`, and `StoreError::Backend`
    /// when the adapter cannot begin or commit.
    fn transact(
        &self,
        f: &mut dyn FnMut(&dyn Store) -> Result<Value, Value>,
    ) -> Result<Value, StoreError>;

    /// Schema version of the underlying database (B5 /v1/status, H7).
    /// Adapters without a schema return 0.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when an adapter cannot read its schema
    /// version. The default implementation returns `Ok(0)`.
    fn schema_version(&self) -> Result<i64, StoreError> {
        Ok(0)
    }

    /// Read the live no-progress stops for one project's inbox.
    ///
    /// # Errors
    ///
    /// Returns a store error when the projection cannot be read.
    fn list_stuck_sessions(
        &self,
        _project: &str,
        _active_after: &str,
    ) -> Result<Vec<StuckSession>, StoreError> {
        Ok(Vec::new())
    }

    /// Work-loop counters for one session. None when the session has not been hooked.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn get_session_loop(&self, session_id: &str) -> Result<Option<SessionLoop>, StoreError> {
        let _ = session_id;
        Ok(None)
    }

    /// Insert or replace the hook counters. Does not change `idle_used_secs` of an existing row.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write.
    fn upsert_session_loop(&self, row: &SessionLoop) -> Result<(), StoreError> {
        let _ = row;
        Err(StoreError::Backend("session loops are unsupported".into()))
    }

    /// Add seconds to the idle-wait counter, creating the row when needed.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write.
    fn add_session_idle(&self, session_id: &str, seconds: i64) -> Result<(), StoreError> {
        let _ = (session_id, seconds);
        Err(StoreError::Backend("session loops are unsupported".into()))
    }

    /// How many `submit` events this session has recorded.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn session_submit_count(&self, session_id: &str) -> Result<i64, StoreError> {
        let _ = session_id;
        Ok(0)
    }

    /// Highest event seq of a claim, submit, verdict, or heartbeat for this session.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn session_progress_seq(&self, session_id: &str) -> Result<i64, StoreError> {
        let _ = session_id;
        Ok(0)
    }

    // Agent telemetry. Advisory data: adapters without it keep these defaults.
    /// Append one presence event.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write.
    fn record_presence(&self, event: &telemetry::PresenceEvent) -> Result<(), StoreError> {
        let _ = event;
        Ok(())
    }

    /// Kind of the newest presence event of every session that has one.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_presence_states(&self) -> Result<Vec<(String, String)>, StoreError> {
        Ok(Vec::new())
    }

    /// Every retained presence event, oldest first.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_presence(&self) -> Result<Vec<telemetry::PresenceEvent>, StoreError> {
        Ok(Vec::new())
    }

    /// Add call counts to the session totals and the hourly rollup.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write.
    fn add_usage(&self, deltas: &[telemetry::UsageDelta]) -> Result<(), StoreError> {
        let _ = deltas;
        Ok(())
    }

    /// Usage rollup rows in hours on or after `since_hour` (`YYYY-MM-DDTHH`).
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_usage_hours(&self, since_hour: &str) -> Result<Vec<telemetry::UsageHour>, StoreError> {
        let _ = since_hour;
        Ok(Vec::new())
    }

    /// Host details, call totals and reported tokens for every session.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    fn list_session_telemetry(&self) -> Result<Vec<telemetry::SessionTelemetry>, StoreError> {
        Ok(Vec::new())
    }

    /// Store the host details a session reported at join. `None` keeps the stored value.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write.
    fn set_session_host(
        &self,
        session_id: &str,
        os: Option<&str>,
        arch: Option<&str>,
        harness_version: Option<&str>,
    ) -> Result<(), StoreError> {
        let _ = (session_id, os, arch, harness_version);
        Ok(())
    }

    /// Replace the reported token totals. `None` keeps the stored value.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write.
    fn set_session_tokens(
        &self,
        session_id: &str,
        input: Option<i64>,
        output: Option<i64>,
    ) -> Result<(), StoreError> {
        let _ = (session_id, input, output);
        Ok(())
    }

    /// Replace the reported totals and attribute their change to the given UTC report time.
    ///
    /// # Errors
    ///
    /// Returns a store error when the adapter cannot write.
    fn set_session_tokens_at(
        &self,
        session_id: &str,
        input: Option<i64>,
        output: Option<i64>,
        _at: &str,
    ) -> Result<(), StoreError> {
        self.set_session_tokens(session_id, input, output)
    }

    /// Read daily session usage by role for one domain, including the legacy default fallback.
    ///
    /// # Errors
    ///
    /// Returns a store error when the adapter cannot read the rollup.
    fn list_domain_usage_days(
        &self,
        _project: &str,
        _domain: &str,
        _default_domain: &str,
        _since: &str,
    ) -> Result<Vec<telemetry::DomainUsageDay>, StoreError> {
        Err(StoreError::Backend("domain usage unavailable".into()))
    }

    /// Delete presence rows older than `presence_before` (epoch seconds), keeping the
    /// newest row of each session, and usage hours before `usage_before_hour`.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write.
    fn prune_telemetry(
        &self,
        presence_before: i64,
        usage_before_hour: &str,
    ) -> Result<(), StoreError> {
        let _ = (presence_before, usage_before_hour);
        Ok(())
    }

    // N4: resource leases. Adapters without resources return the unsupported
    // error; the SQLite adapter implements all of them.
    /// N4: leases currently held on `resource`, oldest acquisition first.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter does not support resource
    /// leases, or when the read fails.
    fn list_resource_leases(&self, resource: &str) -> Result<Vec<ResourceLease>, StoreError> {
        let _ = resource;
        Err(StoreError::Backend(
            "resource leases not supported by this adapter".into(),
        ))
    }
    /// N4: insert or replace one resource lease.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter does not support resource
    /// leases, or when the write fails.
    fn create_resource_lease(&self, l: &ResourceLease) -> Result<(), StoreError> {
        let _ = l;
        Err(StoreError::Backend(
            "resource leases not supported by this adapter".into(),
        ))
    }
    /// N4: set `expires_at` on every lease held by `step_id`.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter does not support resource
    /// leases, or when the write fails.
    fn set_resource_lease_expiry(&self, step_id: &str, expires_at: &str) -> Result<(), StoreError> {
        let _ = (step_id, expires_at);
        Err(StoreError::Backend(
            "resource leases not supported by this adapter".into(),
        ))
    }
    /// N4: delete every resource lease held by `step_id`.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter does not support resource
    /// leases, or when the delete fails.
    fn delete_resource_leases_for_step(&self, step_id: &str) -> Result<(), StoreError> {
        let _ = step_id;
        Err(StoreError::Backend(
            "resource leases not supported by this adapter".into(),
        ))
    }
    /// N4: delete leases with `expires_at` at or before `now`. Returns how many rows were removed.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter does not support resource
    /// leases, or when the delete fails.
    fn delete_expired_resource_leases(&self, now: &str) -> Result<u64, StoreError> {
        let _ = now;
        Err(StoreError::Backend(
            "resource leases not supported by this adapter".into(),
        ))
    }

    /// Whether `doc_id` is marked drifted. Adapters without drift return false.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the read fails.
    fn document_drifted(&self, doc_id: &str) -> Result<bool, StoreError> {
        let _ = doc_id;
        Ok(false)
    }

    /// Open drift items (no choice yet).
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the read fails.
    fn list_open_drift(&self) -> Result<Vec<ContentDrift>, StoreError> {
        Ok(Vec::new())
    }

    /// Record the owner's adopt or overwrite choice for an open drift item.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter does not support drift,
    /// `StoreError::NotFound` when no open item exists, and
    /// `StoreError::Conflict` when the choice is not `adopt` or `overwrite`.
    fn choose_drift(&self, doc_id: &str, choice: &str, now: i64) -> Result<(), StoreError> {
        let _ = (doc_id, choice, now);
        Err(StoreError::Backend("drift_not_supported".into()))
    }

    /// Compare one document with its content adapter. The default does nothing.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the comparison cannot be stored.
    fn reconcile_document(&self, doc_id: &str, now: i64) -> Result<(), StoreError> {
        let _ = (doc_id, now);
        Ok(())
    }

    // N3: questions. Adapters without the table return an empty list or the
    // unsupported error; the SQLite adapter implements all of them.
    /// Questions in `project`, oldest `created_at` then id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    /// The default implementation returns an empty list.
    fn list_questions(&self, project: &str) -> Result<Vec<Question>, StoreError> {
        let _ = project;
        Ok(vec![])
    }
    /// Questions on a record in project order.
    ///
    /// # Errors
    ///
    /// Returns the adapter's read error.
    fn list_questions_for_record(
        &self,
        project: &str,
        record_id: &str,
    ) -> Result<Vec<Question>, StoreError> {
        Ok(self
            .list_questions(project)?
            .into_iter()
            .filter(|q| q.record_id == record_id)
            .collect())
    }
    /// Questions on `step_id`, oldest `created_at` then id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    /// The default implementation returns an empty list.
    fn list_questions_for_step(&self, step_id: &str) -> Result<Vec<Question>, StoreError> {
        let _ = step_id;
        Ok(vec![])
    }
    /// Questions in `project` with this `state`, oldest `created_at` then id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read.
    /// The default implementation returns an empty list.
    fn list_questions_by_state(
        &self,
        project: &str,
        state: &str,
    ) -> Result<Vec<Question>, StoreError> {
        let _ = (project, state);
        Ok(vec![])
    }
    /// Load one question by id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::NotFound` when no question has this id, and
    /// `StoreError::Backend` when the adapter cannot read it.
    fn get_question(&self, id: &str) -> Result<Question, StoreError> {
        let _ = id;
        Err(StoreError::NotFound(format!("question {id}")))
    }
    /// Insert a question.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_question(&self, q: &Question) -> Result<(), StoreError> {
        let _ = q;
        Err(StoreError::Backend(
            "questions not supported by this adapter".into(),
        ))
    }
    /// Replace the stored row for this question's id.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn update_question(&self, q: &Question) -> Result<(), StoreError> {
        let _ = q;
        Err(StoreError::Backend(
            "questions not supported by this adapter".into(),
        ))
    }
}

/// An open or remembered outside edit of one content document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentDrift {
    /// Engine record id.
    pub doc_id: String,
    /// Digest of the object read from the content adapter.
    pub external_digest: String,
    /// When the mismatch was stored, as decimal Unix seconds.
    pub detected_at: String,
}

/// Slim projection of a live no-progress stop.
#[derive(Debug)]
pub struct StuckSession {
    /// Session id.
    pub id: String,
    /// Enrolled identity.
    pub identity: String,
    /// Session role.
    pub role: String,
    /// Harness name.
    pub harness: String,
    /// Machine name.
    pub machine: String,
    /// Step held when the hook stopped, when known.
    pub step_id: Option<String>,
    /// Record owning that step.
    pub record_id: Option<String>,
    /// Number of continues without progress.
    pub continues: i64,
    /// Time of the stop event.
    pub stopped_at: String,
    /// Most recent session activity.
    pub last_call_at: String,
}

/// Work-loop counters stored with a session. A harness restart does not clear them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionLoop {
    /// Session these counters belong to.
    pub session_id: String,
    /// Continues recorded with no progress between them.
    pub continues_without_progress: i64,
    /// Idle-wait seconds already consumed.
    pub idle_used_secs: i64,
    /// `working`, `waiting`, or `stopped`.
    pub state: String,
    /// Why the session last stopped, or empty while it is working.
    pub reason: String,
    /// Highest progress-event seq seen by the previous hook call.
    pub progress_seq: i64,
}

/// An N4 resource lease held by a step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceLease {
    /// Name of the resource the step holds.
    pub resource: String,
    /// Step that holds the lease.
    pub step_id: String,
    /// When the lease was taken, RFC 3339 UTC.
    pub acquired_at: String,
    /// When the lease stops counting as held, RFC 3339 UTC.
    pub expires_at: String,
}

/// Helper: turn a JSON value into a pretty string for storage.
#[must_use]
pub fn to_json(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}
