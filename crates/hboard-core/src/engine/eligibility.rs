//! Read-only view of what `claim_next` could take.
//!
//! `select_queued` and `select_verifying` are the filters both `claim_next`
//! and `peek_work` use. Resource acquisition stays in `claim_next`. A peek
//! checks availability, including the older-waiter reservation, and writes
//! nothing.

use serde_json::{json, Value};

use super::guards::{self, GuardCtx};
use super::machine::{Engine, EngineError, ToolError};
use crate::config::workflows::FlowEntry;
use crate::store::{Record, Step, Store, StoreError};

/// One step the calling session already holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeekLease {
    /// Step id.
    pub step_id: String,
    /// Record the step belongs to.
    pub record_id: String,
    /// Record title. Untrusted. Hooks must not put this in a reason.
    pub title: String,
}

/// What a session could claim, and what it already holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peek {
    /// Steps this session holds.
    pub leased: Vec<PeekLease>,
    /// Items `claim_next` could return. Zero when that call would refuse or return null.
    pub claimable: u32,
    /// Items for this role blocked by a hold, guard, resource, or ordering.
    pub held_back: u32,
    /// A step the session must finish before the hook lets it stop for an empty queue.
    pub unsubmitted_step_id: Option<String>,
    /// Set when nothing is claimable because a task waits on a dependency.
    pub next: Option<String>,
}

impl Peek {
    /// Tool result. Titles stay here for the owner; hook text uses ids from the decision core.
    #[must_use]
    pub fn to_tool_json(&self) -> Value {
        let mut value = json!({
            "leased": self.leased.iter().map(|item| json!({
                "step_id": item.step_id,
                "record_id": item.record_id,
                "title": item.title,
            })).collect::<Vec<_>>(),
            "claimable": self.claimable,
            "held_back": self.held_back,
        });
        if let Some(next) = &self.next {
            if let Some(map) = value.as_object_mut() {
                map.insert("next".into(), json!(next));
            }
        }
        value
    }
}

/// One read transaction. Leases nothing and writes nothing.
///
/// # Errors
///
/// Returns [`EngineError::Tool`] when the session does not exist and
/// [`EngineError::Store`] when the read fails.
pub fn peek_work(engine: &Engine, session_id: &str) -> Result<Peek, EngineError> {
    let value = engine
        .store
        .transact(&mut |store| match scan(engine, store, session_id) {
            Ok(peek) => Ok(peek_to_value(&peek)),
            Err(error) => Err(error_to_value(&error)),
        })
        .map_err(store_error)?;
    Ok(peek_from_value(&value))
}

/// Renew last-seen and step leases the way a normal call does, so a wait
/// longer than the inactivity interval is not swept.
///
/// # Errors
///
/// Returns [`EngineError::Store`] when the renewal cannot be written.
pub fn renew_session(engine: &Engine, session_id: &str) -> Result<(), EngineError> {
    let now = engine.clock.now_string();
    let project = engine.config.project.clone();
    let build = engine.config.lease.lease_build_secs;
    let review = engine.config.lease.lease_review_secs;
    let resources = engine.config.board.resources.resources.clone();
    engine
        .store
        .transact(&mut |store| {
            store
                .update_session_activity(session_id, &now)
                .map_err(|error| json!({ "store": error.to_string() }))?;
            let leased = store
                .list_steps_by_state(&project, "leased")
                .map_err(|error| json!({ "store": error.to_string() }))?;
            for mut step in leased {
                if step.lease_owner.as_deref() != Some(session_id) {
                    continue;
                }
                let secs = if step.role == "builder" {
                    build
                } else {
                    review
                };
                step.lease_expires_at = Some(engine.clock.plus_seconds(secs));
                step.last_activity_at = Some(engine.clock.now_string());
                store
                    .update_step(&step)
                    .map_err(|error| json!({ "store": error.to_string() }))?;
                for name in uses_of(store, &step) {
                    if let Some(def) = resources.get(&name) {
                        let exp = engine
                            .clock
                            .plus_seconds(def.lease_minutes.saturating_mul(60));
                        store
                            .set_resource_lease_expiry(&step.id, &exp)
                            .map_err(|error| json!({ "store": error.to_string() }))?;
                    }
                }
            }
            Ok(Value::Null)
        })
        .map_err(store_error)?;
    Ok(())
}

fn store_error(error: StoreError) -> EngineError {
    match error {
        StoreError::Closure(text) => value_to_error(&text),
        other @ (StoreError::NotFound(_)
        | StoreError::Conflict(_)
        | StoreError::Backend(_)
        | StoreError::Json(_)) => EngineError::Store(other),
    }
}

fn error_to_value(error: &EngineError) -> Value {
    match error {
        EngineError::Tool(tool) => {
            let mut body = json!({ "code": tool.code, "rule": tool.rule, "next": tool.next });
            if let Some(key) = &tool.key {
                if let Some(map) = body.as_object_mut() {
                    map.insert("key".into(), json!(key));
                }
            }
            json!({ "tool": body })
        }
        EngineError::Store(store) => json!({ "store": store.to_string() }),
    }
}

fn value_to_error(text: &str) -> EngineError {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return EngineError::Store(StoreError::Backend(text.to_string()));
    };
    if let Some(tool) = value.get("tool") {
        return EngineError::Tool(ToolError {
            code: tool
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("store")
                .to_string(),
            rule: tool
                .get("rule")
                .and_then(Value::as_str)
                .unwrap_or("The read failed.")
                .to_string(),
            next: tool
                .get("next")
                .and_then(Value::as_str)
                .unwrap_or("Retry.")
                .to_string(),
            key: tool.get("key").and_then(Value::as_str).map(str::to_string),
        });
    }
    EngineError::Store(StoreError::Backend(
        value
            .get("store")
            .and_then(Value::as_str)
            .unwrap_or(text)
            .to_string(),
    ))
}

pub(crate) fn at_lease_cap(engine: &Engine, held: i64) -> bool {
    held >= engine.config.lease.max_leased_per_harness
}

/// Read the eligible step identifiers for independent explicit claims by a
/// fresh session. The transport must not expose the identifiers.
///
/// # Errors
/// Returns the join family error or a store error.
pub fn runner_candidates(
    engine: &Engine,
    role: &str,
    team: &str,
    domains: &[String],
    model_family: Option<&str>,
) -> Result<Vec<String>, EngineError> {
    let family = engine.resolve_model_family("", model_family)?;
    let value = engine
        .store
        .transact(&mut |store| {
            runner_scan(engine, store, role, team, domains, &family)
                .map(|ids| json!(ids))
                .map_err(|error| error_to_value(&error))
        })
        .map_err(store_error)?;
    serde_json::from_value(value)
        .map_err(|error| EngineError::Store(StoreError::Backend(error.to_string())))
}

fn runner_scan(
    engine: &Engine,
    store: &dyn Store,
    role: &str,
    team: &str,
    domains: &[String],
    family: &str,
) -> Result<Vec<String>, EngineError> {
    let mut ids = Vec::new();
    if at_lease_cap(engine, 0) {
        return Ok(ids);
    }
    let now = engine.clock.now_string();
    let project = &engine.config.project;
    let extra = std::collections::HashMap::new();
    let mut decided = std::collections::HashSet::new();
    for step in store.list_queued_steps(project, role, team)? {
        if decided.contains(&step.record_id) {
            continue;
        }
        match select_queued(engine, store, &step, Some(&step.record_id), domains) {
            Ok(QueuedSelect::Open) => {}
            Ok(QueuedSelect::Blocked(_) | QueuedSelect::PassOver) => continue,
            Err(EngineError::Tool(_)) => {
                decided.insert(step.record_id);
                continue;
            }
            Err(error @ EngineError::Store(_)) => return Err(error),
        }
        match resources_of_for(engine, store, &step, &now, &extra, Some((role, team)))? {
            Resource::Busy => {}
            Resource::Unknown(_) => {
                decided.insert(step.record_id);
            }
            Resource::Free => {
                if !engine.claim_same_family(store, &step, role, family)? {
                    ids.push(step.id);
                }
                decided.insert(step.record_id);
            }
        }
    }
    for step in store.list_steps_by_state(project, "verifying")? {
        if decided.contains(&step.record_id) {
            continue;
        }
        match select_verifying(
            engine,
            store,
            &step,
            role,
            team,
            Some(&step.record_id),
            domains,
        ) {
            Ok(VerifyingSelect::Open) => {}
            Ok(VerifyingSelect::Held | VerifyingSelect::PassOver | VerifyingSelect::Waiting(_)) => {
                continue
            }
            Err(EngineError::Tool(_)) => {
                decided.insert(step.record_id);
                continue;
            }
            Err(error @ EngineError::Store(_)) => return Err(error),
        }
        match resources_of_for(engine, store, &step, &now, &extra, Some((role, team)))? {
            Resource::Busy => continue,
            Resource::Unknown(_) => {}
            Resource::Free => ids.push(step.id),
        }
        decided.insert(step.record_id);
    }
    Ok(ids)
}

fn scan(engine: &Engine, store: &dyn Store, session_id: &str) -> Result<Peek, EngineError> {
    let session = store.get_session(session_id).map_err(|_err| {
        EngineError::Tool(ToolError {
            code: "no_session".into(),
            rule: "No session with that id. Join first.".into(),
            next: "Call join first and keep the session id.".into(),
            key: None,
        })
    })?;
    let domains = engine.effective_session_domains(store, session_id)?;
    let project = engine.config.project.as_str();
    let now = engine.clock.now_string();
    let independent = engine
        .config
        .independent_roles
        .iter()
        .any(|role| role == &session.role);
    let mut leased = Vec::new();
    let mut unsubmitted = None;
    for state in ["leased", "verifying"] {
        for step in store.list_steps_by_state(project, state)? {
            if step.lease_owner.as_deref() != Some(session_id) {
                continue;
            }
            if unsubmitted.is_none()
                && (step.state == "leased" || (independent && step.state == "verifying"))
            {
                unsubmitted = Some(step.id.clone());
            }
            let title = store
                .get_record(&step.record_id)
                .map_or_default(|record| title_of(&record));
            leased.push(PeekLease {
                step_id: step.id,
                record_id: step.record_id,
                title,
            });
        }
    }
    let held = store
        .list_steps_by_state(project, "leased")?
        .into_iter()
        .filter(|step| step.lease_owner.as_deref() == Some(session_id))
        .count();
    let at_cap = at_lease_cap(engine, i64::try_from(held).unwrap_or(i64::MAX));
    let mut extra = std::collections::HashMap::<String, i64>::new();
    let mut claimable = 0u32;
    let mut held_back = 0u32;
    let mut stopped = false;
    let mut waiting = None;
    if !at_cap {
        let queued = store.list_queued_steps(project, &session.role, &session.team)?;
        classify_queued(
            engine,
            store,
            &session.model_family,
            independent,
            &now,
            &queued,
            &domains,
            &mut extra,
            &mut claimable,
            &mut held_back,
            &mut stopped,
            &mut waiting,
        )?;
        if !stopped {
            classify_verifying(
                engine,
                store,
                &session.role,
                &session.team,
                &domains,
                &now,
                &mut extra,
                &mut claimable,
                &mut held_back,
                &mut waiting,
            )?;
        }
    }
    if at_cap {
        claimable = 0;
    }
    Ok(Peek {
        leased,
        claimable,
        held_back,
        unsubmitted_step_id: unsubmitted,
        next: (claimable == 0).then_some(waiting).flatten(),
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "the counters are the result of one pass; packing them hides the scan"
)]
fn classify_queued(
    engine: &Engine,
    store: &dyn Store,
    model_family: &str,
    independent: bool,
    now: &str,
    queued: &[Step],
    domains: &[String],
    extra: &mut std::collections::HashMap<String, i64>,
    claimable: &mut u32,
    held_back: &mut u32,
    stopped: &mut bool,
    waiting: &mut Option<String>,
) -> Result<(), EngineError> {
    for step in queued {
        match queued_candidate(
            engine,
            store,
            model_family,
            independent,
            now,
            step,
            extra,
            domains,
        )? {
            Candidate::Claim => {
                *claimable = claimable.saturating_add(1);
                note_uses(store, step, extra);
            }
            Candidate::Skip => {}
            Candidate::Held(next) => {
                *held_back = held_back.saturating_add(1);
                if waiting.is_none() {
                    *waiting = next;
                }
            }
            Candidate::Fatal => {
                *stopped = true;
                break;
            }
        }
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "the counters are the result of one pass; packing them hides the scan"
)]
fn classify_verifying(
    engine: &Engine,
    store: &dyn Store,
    role: &str,
    team: &str,
    domains: &[String],
    now: &str,
    extra: &mut std::collections::HashMap<String, i64>,
    claimable: &mut u32,
    held_back: &mut u32,
    waiting: &mut Option<String>,
) -> Result<(), EngineError> {
    let verifying = store.list_steps_by_state(&engine.config.project, "verifying")?;
    for step in verifying {
        match select_verifying(engine, store, &step, role, team, None, domains)? {
            VerifyingSelect::PassOver => continue,
            VerifyingSelect::Held => {
                *held_back = held_back.saturating_add(1);
                continue;
            }
            VerifyingSelect::Waiting(next) => {
                *held_back = held_back.saturating_add(1);
                if waiting.is_none() {
                    *waiting = Some(next);
                }
                continue;
            }
            VerifyingSelect::Open => {}
        }
        match resources_of(engine, store, &step, now, extra)? {
            Resource::Free => {
                *claimable = claimable.saturating_add(1);
                note_uses(store, &step, extra);
            }
            Resource::Busy => *held_back = held_back.saturating_add(1),
            Resource::Unknown(_) => break,
        }
    }
    Ok(())
}

/// Read-only result for one queued step, before resource acquisition.
pub(crate) enum QueuedSelect {
    /// The caller asked for a different record.
    PassOver,
    /// Hold, ordering, or the spec guard. `None` is a hold, which claim does not surface.
    Blocked(Option<EngineError>),
    /// Filters passed. The caller acquires resources next.
    Open,
}

/// Read-only result for one verifying step, before resource acquisition.
pub(crate) enum VerifyingSelect {
    /// Wrong team, wrong record, or not this role's verification stage.
    PassOver,
    /// This role's verification step is on hold.
    Held,
    /// A task `depends_on` an unsettled record. The string is the `next` text.
    Waiting(String),
    /// Filters passed. The caller acquires resources next.
    Open,
}

/// Holds, `after` ordering, and `spec_rows_approved`. A blocked candidate is skipped.
///
/// # Errors
///
/// Returns [`EngineError::Store`] when a hold or record read fails.
pub(crate) fn select_queued(
    engine: &Engine,
    store: &dyn Store,
    step: &Step,
    record_id: Option<&str>,
    domains: &[String],
) -> Result<QueuedSelect, EngineError> {
    if let Some(wanted) = record_id {
        if step.record_id != wanted {
            return Ok(QueuedSelect::PassOver);
        }
    }
    let record = store.get_record(&step.record_id)?;
    if record.project != engine.config.project {
        return Ok(QueuedSelect::PassOver);
    }
    if !crate::config::domains::session_may_claim(domains, engine.item_domains(&record)) {
        return Ok(QueuedSelect::PassOver);
    }
    let grants = if record.kind == "papercut" && step.name.ends_with(".triage") {
        Ok(())
    } else {
        engine.require_submit_grants(&step.role, &record)
    };
    if let Err(error) = grants {
        return claim_grant_denial(engine, &record, record_id, error, QueuedSelect::PassOver);
    }
    if store.get_hold(&step.record_id)?.is_some()
        || store.get_hold(&format!("team:{}", step.team))?.is_some()
    {
        return Ok(QueuedSelect::Blocked(None));
    }
    if after_pending(store, &record) {
        return Ok(QueuedSelect::Blocked(Some(tool_err(
            "after_pending",
            "This record waits on a predecessor (after) whose run is not done.",
            "Wait for the predecessor to finish, or withdraw it.",
        ))));
    }
    let ctx = GuardCtx {
        record: Some(&record),
        ..GuardCtx::empty(store, &engine.config.project)
    };
    if let Err(failure) = guards::evaluate(guards::SPEC_ROWS_APPROVED, &ctx) {
        return Ok(QueuedSelect::Blocked(Some(tool_err(
            &failure.code,
            &failure.rule,
            &failure.next,
        ))));
    }
    if let Some(waiting) = super::pm::first_unsettled_dependency(store, &record)? {
        return Ok(QueuedSelect::Blocked(Some(tool_err(
            "dependency_unsettled",
            &format!("Task waits on unsettled dependency '{waiting}'."),
            &format!("Wait for {waiting}."),
        ))));
    }
    Ok(QueuedSelect::Open)
}

/// Team, record filter, hold, and verification role. Does not acquire a resource.
///
/// # Errors
///
/// Returns [`EngineError::Store`] when the hold read fails.
pub(crate) fn select_verifying(
    engine: &Engine,
    store: &dyn Store,
    step: &Step,
    role: &str,
    team: &str,
    record_id: Option<&str>,
    domains: &[String],
) -> Result<VerifyingSelect, EngineError> {
    if step.team != team {
        return Ok(VerifyingSelect::PassOver);
    }
    if let Some(wanted) = record_id {
        if step.record_id != wanted {
            return Ok(VerifyingSelect::PassOver);
        }
    }
    if verification_role(engine, store, step).as_deref() != Some(role) {
        return Ok(VerifyingSelect::PassOver);
    }
    let record = store.get_record(&step.record_id)?;
    if record.project != engine.config.project {
        return Ok(VerifyingSelect::PassOver);
    }
    if !crate::config::domains::session_may_claim(domains, engine.item_domains(&record)) {
        return Ok(VerifyingSelect::PassOver);
    }
    if let Err(error) = engine.require_verify_grants(&record) {
        return claim_grant_denial(engine, &record, record_id, error, VerifyingSelect::PassOver);
    }
    if store.get_hold(&step.record_id)?.is_some() {
        return Ok(VerifyingSelect::Held);
    }
    if let Some(waiting) = super::pm::first_unsettled_dependency(store, &record)? {
        return Ok(VerifyingSelect::Waiting(format!("Wait for {waiting}.")));
    }
    Ok(VerifyingSelect::Open)
}

fn claim_grant_denial<T>(
    engine: &Engine,
    record: &crate::store::Record,
    requested: Option<&str>,
    error: EngineError,
    skip: T,
) -> Result<T, EngineError> {
    let EngineError::Tool(error) = error else {
        return Err(error);
    };
    if requested.is_none() {
        return Ok(skip);
    }
    if error.code == "domain_grant_denied" {
        return Err(EngineError::Tool(error));
    }
    Err(tool_err(
        "domain_grant_denied",
        &format!(
            "{} Item domains [{}].",
            error.rule,
            engine.item_domains(record).join(", ")
        ),
        &error.next,
    ))
}

fn dependency_next(error: Option<&EngineError>) -> Option<String> {
    let EngineError::Tool(tool) = error? else {
        return None;
    };
    (tool.code == "dependency_unsettled").then(|| tool.next.clone())
}

fn tool_err(code: &str, rule: &str, next: &str) -> EngineError {
    EngineError::Tool(ToolError {
        code: code.to_string(),
        rule: rule.to_string(),
        next: next.to_string(),
        key: None,
    })
}

enum Candidate {
    Claim,
    Skip,
    /// Held back. The string is the dependency `next` text, when that is why.
    Held(Option<String>),
    Fatal,
}

pub(crate) enum Resource {
    Free,
    Busy,
    Unknown(String),
}

#[expect(
    clippy::too_many_arguments,
    reason = "queued selection uses the same inputs as the claim"
)]
fn queued_candidate(
    engine: &Engine,
    store: &dyn Store,
    model_family: &str,
    independent: bool,
    now: &str,
    step: &Step,
    extra: &std::collections::HashMap<String, i64>,
    domains: &[String],
) -> Result<Candidate, EngineError> {
    let record = store.get_record(&step.record_id)?;
    match select_queued(engine, store, step, None, domains)? {
        QueuedSelect::Blocked(error) => {
            return Ok(Candidate::Held(dependency_next(error.as_ref())));
        }
        QueuedSelect::PassOver => return Ok(Candidate::Skip),
        QueuedSelect::Open => {}
    }
    match resources_of(engine, store, step, now, extra)? {
        Resource::Busy => return Ok(Candidate::Held(None)),
        Resource::Unknown(_) => return Ok(Candidate::Fatal),
        Resource::Free => {}
    }
    if independent && same_family(store, step, &record, model_family) {
        return Ok(Candidate::Fatal);
    }
    Ok(Candidate::Claim)
}

fn resources_of(
    engine: &Engine,
    store: &dyn Store,
    step: &Step,
    now: &str,
    extra: &std::collections::HashMap<String, i64>,
) -> Result<Resource, EngineError> {
    resources_of_for(engine, store, step, now, extra, None)
}

fn resources_of_for(
    engine: &Engine,
    store: &dyn Store,
    step: &Step,
    now: &str,
    extra: &std::collections::HashMap<String, i64>,
    fresh: Option<(&str, &str)>,
) -> Result<Resource, EngineError> {
    let uses = uses_of(store, step);
    resource_availability(engine, store, step, now, &uses, extra, fresh)
}

pub(crate) fn resource_availability(
    engine: &Engine,
    store: &dyn Store,
    step: &Step,
    now: &str,
    uses: &[String],
    extra: &std::collections::HashMap<String, i64>,
    fresh: Option<(&str, &str)>,
) -> Result<Resource, EngineError> {
    if uses.is_empty() {
        return Ok(Resource::Free);
    }
    if older_reserved(engine, store, step, uses, now, fresh)? {
        return Ok(Resource::Busy);
    }
    for name in uses {
        let Some(def) = engine.config.board.resources.resources.get(name) else {
            return Ok(Resource::Unknown(name.clone()));
        };
        let active = store
            .list_resource_leases(name)?
            .iter()
            .filter(|lease| lease.expires_at.as_str() > now)
            .count();
        let added = extra.get(name).copied().unwrap_or(0);
        let taken = i64::try_from(active)
            .unwrap_or(i64::MAX)
            .saturating_add(added);
        if taken >= def.capacity {
            return Ok(Resource::Busy);
        }
    }
    Ok(Resource::Free)
}

/// DN-92 reservation check, without acquiring a lease.
fn older_reserved(
    engine: &Engine,
    store: &dyn Store,
    step: &Step,
    uses: &[String],
    now: &str,
    fresh: Option<(&str, &str)>,
) -> Result<bool, EngineError> {
    let waiters = store.list_resource_waiters(&engine.config.project)?;
    let Some(pos) = waiters.iter().position(|waiter| waiter.id == step.id) else {
        return Ok(false);
    };
    let sessions = store.list_sessions()?;
    let now_epoch = super::machine::parse_epoch(now).unwrap_or(0);
    for older in waiters.iter().take(pos) {
        if older.state == "verifying" && older.lease_owner.is_some() {
            continue;
        }
        let older_uses = uses_of(store, older);
        if !uses
            .iter()
            .any(|name| older_uses.iter().any(|used| used == name))
        {
            continue;
        }
        let reserved = fresh == Some((older.role.as_str(), older.team.as_str()))
            || sessions
                .iter()
                .any(|session| session.role == older.role && session.team == older.team);
        if reserved {
            return Ok(true);
        }
        let created = store.get_record(&older.record_id)?.created_at;
        let Some(start) = super::machine::parse_epoch(&created) else {
            continue;
        };
        for name in uses {
            if !older_uses.iter().any(|used| used == name) {
                continue;
            }
            let Some(def) = engine.config.board.resources.resources.get(name) else {
                continue;
            };
            let window = def.lease_minutes.saturating_mul(60);
            if start.saturating_add(window) > now_epoch {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn note_uses(store: &dyn Store, step: &Step, extra: &mut std::collections::HashMap<String, i64>) {
    for name in uses_of(store, step) {
        let count = extra.entry(name).or_insert(0);
        *count = count.saturating_add(1);
    }
}

fn verification_role(engine: &Engine, store: &dyn Store, step: &Step) -> Option<String> {
    let flow = flow_of(store, &step.run_id)?;
    let next = step.flow_index.checked_add(1)?;
    let index = usize::try_from(next).ok()?;
    if !is_verification(engine, &flow.flow, index) {
        return None;
    }
    match flow.flow.get(index) {
        Some(FlowEntry::Step(entry)) => entry.step.split('.').next().map(str::to_string),
        Some(FlowEntry::Gate(_) | FlowEntry::File(_) | FlowEntry::Land(_)) | None => None,
    }
}

fn is_verification(engine: &Engine, flow: &[FlowEntry], index: usize) -> bool {
    let Some(prev) = index.checked_sub(1) else {
        return false;
    };
    match (flow.get(index), flow.get(prev)) {
        (Some(FlowEntry::Step(entry)), Some(FlowEntry::Step(_))) => {
            let role = entry.step.split('.').next().unwrap_or("");
            engine
                .config
                .board
                .roles
                .roles
                .get(role)
                .and_then(|found| found.independent_of.as_ref())
                .is_some()
        }
        (
            Some(FlowEntry::Step(_) | FlowEntry::Gate(_) | FlowEntry::File(_) | FlowEntry::Land(_))
            | None,
            _,
        ) => false,
    }
}

fn same_family(store: &dyn Store, step: &Step, record: &Record, model_family: &str) -> bool {
    let family = submitter_family(store, step).or_else(|| builder_family(store, record));
    family.is_some_and(|prev| prev == model_family)
}

fn submitter_family(store: &dyn Store, step: &Step) -> Option<String> {
    if let Some(payload) = step.payload_json.as_deref() {
        if let Ok(value) = serde_json::from_str::<Value>(payload) {
            if let Some(session_id) = value.get("submitter").and_then(Value::as_str) {
                if let Ok(session) = store.get_session(session_id) {
                    return Some(session.model_family);
                }
            }
        }
    }
    step.lease_owner
        .as_deref()
        .and_then(|owner| store.get_session(owner).ok())
        .map(|session| session.model_family)
}

fn builder_family(store: &dyn Store, record: &Record) -> Option<String> {
    for state in ["leased", "verifying", "accepted"] {
        let Ok(steps) = store.list_steps_by_state(&record.project, state) else {
            continue;
        };
        for step in steps {
            if step.record_id == record.id && step.role == "builder" {
                if let Some(owner) = &step.lease_owner {
                    if let Ok(session) = store.get_session(owner) {
                        return Some(session.model_family);
                    }
                }
            }
        }
    }
    None
}

fn after_pending(store: &dyn Store, record: &Record) -> bool {
    after_of(record)
        .iter()
        .any(|id| match store.get_record(id) {
            Ok(predecessor) => predecessor
                .run_id
                .as_deref()
                .and_then(|run_id| store.get_run(run_id).ok())
                .is_none_or(|run| run.state != "done"),
            Err(_) => true,
        })
}

fn after_of(record: &Record) -> Vec<String> {
    serde_json::from_str::<Value>(&record.fields_json)
        .ok()
        .and_then(|fields| fields.get("after").cloned())
        .and_then(|after| {
            after.as_array().map(|values| {
                values
                    .iter()
                    .filter_map(|value| value.as_str().map(str::to_string))
                    .collect()
            })
        })
        .unwrap_or_default()
}

fn uses_of(store: &dyn Store, step: &Step) -> Vec<String> {
    let Some(flow) = flow_of(store, &step.run_id) else {
        return Vec::new();
    };
    let Some(index) = usize::try_from(step.flow_index).ok() else {
        return Vec::new();
    };
    match flow.flow.get(index) {
        Some(FlowEntry::Step(entry)) => entry
            .uses
            .as_ref()
            .and_then(Value::as_array)
            .map_or_default(|values| {
                values
                    .iter()
                    .filter_map(|value| value.as_str().map(str::to_string))
                    .collect()
            }),
        Some(FlowEntry::Gate(_) | FlowEntry::File(_) | FlowEntry::Land(_)) | None => Vec::new(),
    }
}

fn flow_of(store: &dyn Store, run_id: &str) -> Option<crate::config::workflows::WorkflowFile> {
    let run = store.get_run(run_id).ok()?;
    if run.yaml_snapshot.is_empty() {
        return None;
    }
    serde_json::from_str(&run.yaml_snapshot).ok()
}

fn title_of(record: &Record) -> String {
    if record.kind == "memory" {
        return String::new();
    }
    serde_json::from_str::<Value>(&record.fields_json)
        .ok()
        .and_then(|fields| {
            fields
                .get("title")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default()
}

fn peek_to_value(peek: &Peek) -> Value {
    json!({
        "leased": peek.leased.iter().map(|item| json!({
            "step_id": item.step_id,
            "record_id": item.record_id,
            "title": item.title,
        })).collect::<Vec<_>>(),
        "claimable": peek.claimable,
        "held_back": peek.held_back,
        "unsubmitted_step_id": peek.unsubmitted_step_id,
        "next": peek.next,
    })
}

fn peek_from_value(value: &Value) -> Peek {
    let leased = value
        .get("leased")
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .map(|item| PeekLease {
                    step_id: item
                        .get("step_id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    record_id: item
                        .get("record_id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    title: item
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                })
                .collect()
        });
    Peek {
        leased,
        claimable: value
            .get("claimable")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0),
        held_back: value
            .get("held_back")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0),
        unsubmitted_step_id: value
            .get("unsubmitted_step_id")
            .and_then(Value::as_str)
            .map(str::to_string),
        next: value
            .get("next")
            .and_then(Value::as_str)
            .map(str::to_string),
    }
}
