#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! C2: every mutating Engine method is atomic. A `FailingStore` fails the Nth
//! write; after the error the store must equal its snapshot from before the
//! call, and a retry with the same idempotency key must succeed exactly once.

use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::*;
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

// ---------------------------------------------------------------------------
// FailingStore / FailingView: forward every Store call, fail the Nth write.
// ---------------------------------------------------------------------------

struct FailingStore {
    inner: Arc<dyn Store>,
    count: AtomicUsize,
    fail_at: AtomicUsize,
    legacy_source: Option<&'static str>,
}

impl FailingStore {
    fn bump(&self) -> bool {
        let c = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        c == self.fail_at.load(Ordering::SeqCst)
    }
    fn arm(&self, n: usize) {
        self.count.store(0, Ordering::SeqCst);
        self.fail_at.store(n, Ordering::SeqCst);
    }
    fn disarm(&self) {
        self.fail_at.store(usize::MAX, Ordering::SeqCst);
    }
}

struct FailingView<'a> {
    inner: &'a dyn Store,
    count: &'a AtomicUsize,
    fail_at: &'a AtomicUsize,
    legacy_source: Option<&'static str>,
}

impl FailingView<'_> {
    fn bump(&self) -> bool {
        let c = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        c == self.fail_at.load(Ordering::SeqCst)
    }
}

impl Store for FailingStore {
    fn transact(
        &self,
        f: &mut dyn FnMut(&dyn Store) -> Result<serde_json::Value, serde_json::Value>,
    ) -> Result<serde_json::Value, StoreError> {
        self.inner.transact(&mut |tx| {
            f(&FailingView {
                inner: tx,
                count: &self.count,
                fail_at: &self.fail_at,
                legacy_source: self.legacy_source,
            })
        })
    }
    // Forwarding methods generated from the Store trait:
    fn create_record(&self, rec: &Record) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_record(rec)
    }

    fn get_record(&self, id: &str) -> Result<Record, StoreError> {
        self.inner.get_record(id)
    }

    fn update_record(&self, rec: &Record) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_record(rec)
    }

    fn list_records(&self, filter: &RecordFilter) -> Result<Vec<Record>, StoreError> {
        self.inner.list_records(filter)
    }

    fn list_records_page(
        &self,
        project: &str,
        after: Option<(&str, &str)>,
        limit: Option<i64>,
    ) -> Result<Vec<Record>, StoreError> {
        self.inner.list_records_page(project, after, limit)
    }

    fn create_run(&self, run: &Run) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_run(run)
    }

    fn get_run(&self, id: &str) -> Result<Run, StoreError> {
        self.inner.get_run(id)
    }

    fn update_run_state(&self, id: &str, state: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_run_state(id, state)
    }

    fn create_step(&self, step: &Step) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_step(step)
    }

    fn get_step(&self, id: &str) -> Result<Step, StoreError> {
        self.inner.get_step(id)
    }

    fn update_step(&self, step: &Step) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_step(step)
    }

    fn list_steps_by_state(&self, project: &str, state: &str) -> Result<Vec<Step>, StoreError> {
        self.inner.list_steps_by_state(project, state)
    }

    fn list_resource_waiters(&self, project: &str) -> Result<Vec<Step>, StoreError> {
        self.inner.list_resource_waiters(project)
    }

    fn list_steps_for_record(&self, record_id: &str) -> Result<Vec<Step>, StoreError> {
        self.inner.list_steps_for_record(record_id)
    }

    fn list_queued_steps(
        &self,
        project: &str,
        role: &str,
        team: &str,
    ) -> Result<Vec<Step>, StoreError> {
        self.inner.list_queued_steps(project, role, team)
    }

    fn create_verdict(&self, v: &Verdict) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_verdict(v)
    }

    fn list_verdicts_for_record(&self, record_id: &str) -> Result<Vec<Verdict>, StoreError> {
        self.inner.list_verdicts_for_record(record_id)
    }

    fn find_verdict(
        &self,
        step_id: &str,
        commit: &str,
        decision: &str,
    ) -> Result<Option<Verdict>, StoreError> {
        self.inner.find_verdict(step_id, commit, decision)
    }

    fn append_event(&self, ev: &Event) -> Result<i64, StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.append_event(ev)
    }

    fn get_event_by_key(&self, key: &str) -> Result<Option<Event>, StoreError> {
        self.inner.get_event_by_key(key)
    }

    fn list_events_page(
        &self,
        project: &str,
        since: i64,
        limit: Option<i64>,
    ) -> Result<Vec<Event>, StoreError> {
        self.inner.list_events_page(project, since, limit)
    }

    fn create_approval(&self, a: &Approval) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_approval(a)
    }

    fn get_approval(&self, id: &str) -> Result<Approval, StoreError> {
        self.inner.get_approval(id)
    }

    fn update_approval(&self, a: &Approval) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_approval(a)
    }

    fn list_pending_approvals(&self, project: &str) -> Result<Vec<Approval>, StoreError> {
        self.inner.list_pending_approvals(project)
    }

    fn list_all_approvals(&self) -> Result<Vec<Approval>, StoreError> {
        self.inner.list_all_approvals()
    }

    fn list_all_verdicts(&self) -> Result<Vec<Verdict>, StoreError> {
        self.inner.list_all_verdicts()
    }

    fn list_runs(&self) -> Result<Vec<Run>, StoreError> {
        self.inner.list_runs()
    }

    fn agent_domains(&self, agent_id: &str) -> Result<Vec<String>, StoreError> {
        self.inner.agent_domains(agent_id)
    }

    fn set_session_domains(
        &self,
        project: &str,
        session_id: &str,
        domains: &[String],
    ) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.set_session_domains(project, session_id, domains)
    }

    fn create_agent(&self, a: &Agent) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_agent(a)
    }

    fn get_agent_by_token_hash(&self, hash: &str) -> Result<Option<Agent>, StoreError> {
        self.inner.get_agent_by_token_hash(hash)
    }

    fn delete_agent(&self, role: &str, machine: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.delete_agent(role, machine)
    }

    fn update_agent_seen(&self, id: &str, at: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_agent_seen(id, at)
    }

    fn create_session(&self, s: &Session) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_session(s)
    }

    fn get_session(&self, id: &str) -> Result<Session, StoreError> {
        self.inner.get_session(id)
    }

    fn update_session_activity(&self, id: &str, at: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_session_activity(id, at)
    }

    fn list_sessions(&self) -> Result<Vec<Session>, StoreError> {
        self.inner.list_sessions()
    }

    fn create_schedule(&self, s: &Schedule) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_schedule(s)
    }

    fn list_due_schedules(&self, now: &str) -> Result<Vec<Schedule>, StoreError> {
        self.inner.list_due_schedules(now)
    }

    fn update_schedule_fire(&self, id: &str, next: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_schedule_fire(id, next)
    }

    fn set_hold(&self, h: &Hold) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.set_hold(h)
    }

    fn get_hold(&self, target: &str) -> Result<Option<Hold>, StoreError> {
        self.inner.get_hold(target)
    }

    fn remove_hold(&self, target: &str) -> Result<(), StoreError> {
        self.inner.remove_hold(target)
    }

    fn list_holds(&self) -> Result<Vec<Hold>, StoreError> {
        self.inner.list_holds()
    }

    fn create_fact(&self, f: &Fact) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_fact(f)
    }

    fn list_facts_for_record(&self, record_id: &str) -> Result<Vec<Fact>, StoreError> {
        self.inner.list_facts_for_record(record_id)
    }

    fn get_landing_lease(
        &self,
        project: &str,
        trunk: &str,
    ) -> Result<Option<LandingLease>, StoreError> {
        self.inner.get_landing_lease(project, trunk)
    }

    fn set_landing_lease(&self, l: &LandingLease) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.set_landing_lease(l)
    }

    fn list_resource_leases(&self, resource: &str) -> Result<Vec<ResourceLease>, StoreError> {
        self.inner.list_resource_leases(resource)
    }

    fn create_resource_lease(&self, l: &ResourceLease) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_resource_lease(l)
    }

    fn set_resource_lease_expiry(&self, step_id: &str, expires_at: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.set_resource_lease_expiry(step_id, expires_at)
    }

    fn delete_resource_leases_for_step(&self, step_id: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.delete_resource_leases_for_step(step_id)
    }

    fn delete_expired_resource_leases(&self, now: &str) -> Result<u64, StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.delete_expired_resource_leases(now)
    }

    fn list_questions(&self, project: &str) -> Result<Vec<Question>, StoreError> {
        self.inner.list_questions(project)
    }

    fn list_questions_for_step(&self, step_id: &str) -> Result<Vec<Question>, StoreError> {
        self.inner.list_questions_for_step(step_id)
    }

    fn list_questions_by_state(
        &self,
        project: &str,
        state: &str,
    ) -> Result<Vec<Question>, StoreError> {
        self.inner.list_questions_by_state(project, state)
    }

    fn get_question(&self, id: &str) -> Result<Question, StoreError> {
        self.inner.get_question(id)
    }

    fn create_question(&self, q: &Question) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_question(q)
    }

    fn update_question(&self, q: &Question) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_question(q)
    }
}

impl Store for FailingView<'_> {
    fn transact(
        &self,
        _f: &mut dyn FnMut(&dyn Store) -> Result<serde_json::Value, serde_json::Value>,
    ) -> Result<serde_json::Value, StoreError> {
        Err(StoreError::Conflict("nested_transaction".into()))
    }
    // Forwarding methods generated from the Store trait:
    fn create_record(&self, rec: &Record) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_record(rec)
    }

    fn get_record(&self, id: &str) -> Result<Record, StoreError> {
        let mut record = self.inner.get_record(id)?;
        if self.legacy_source == Some(id) {
            record.domains.clear();
        }
        Ok(record)
    }

    fn update_record(&self, rec: &Record) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_record(rec)
    }

    fn list_records(&self, filter: &RecordFilter) -> Result<Vec<Record>, StoreError> {
        self.inner.list_records(filter)
    }

    fn list_records_page(
        &self,
        project: &str,
        after: Option<(&str, &str)>,
        limit: Option<i64>,
    ) -> Result<Vec<Record>, StoreError> {
        self.inner.list_records_page(project, after, limit)
    }

    fn create_run(&self, run: &Run) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_run(run)
    }

    fn get_run(&self, id: &str) -> Result<Run, StoreError> {
        self.inner.get_run(id)
    }

    fn update_run_state(&self, id: &str, state: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_run_state(id, state)
    }

    fn create_step(&self, step: &Step) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_step(step)
    }

    fn get_step(&self, id: &str) -> Result<Step, StoreError> {
        self.inner.get_step(id)
    }

    fn update_step(&self, step: &Step) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_step(step)
    }

    fn list_steps_by_state(&self, project: &str, state: &str) -> Result<Vec<Step>, StoreError> {
        self.inner.list_steps_by_state(project, state)
    }

    fn list_resource_waiters(&self, project: &str) -> Result<Vec<Step>, StoreError> {
        self.inner.list_resource_waiters(project)
    }

    fn list_steps_for_record(&self, record_id: &str) -> Result<Vec<Step>, StoreError> {
        self.inner.list_steps_for_record(record_id)
    }

    fn list_queued_steps(
        &self,
        project: &str,
        role: &str,
        team: &str,
    ) -> Result<Vec<Step>, StoreError> {
        self.inner.list_queued_steps(project, role, team)
    }

    fn create_verdict(&self, v: &Verdict) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_verdict(v)
    }

    fn list_verdicts_for_record(&self, record_id: &str) -> Result<Vec<Verdict>, StoreError> {
        self.inner.list_verdicts_for_record(record_id)
    }

    fn find_verdict(
        &self,
        step_id: &str,
        commit: &str,
        decision: &str,
    ) -> Result<Option<Verdict>, StoreError> {
        self.inner.find_verdict(step_id, commit, decision)
    }

    fn append_event(&self, ev: &Event) -> Result<i64, StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.append_event(ev)
    }

    fn get_event_by_key(&self, key: &str) -> Result<Option<Event>, StoreError> {
        self.inner.get_event_by_key(key)
    }

    fn list_events_page(
        &self,
        project: &str,
        since: i64,
        limit: Option<i64>,
    ) -> Result<Vec<Event>, StoreError> {
        self.inner.list_events_page(project, since, limit)
    }

    fn create_approval(&self, a: &Approval) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_approval(a)
    }

    fn get_approval(&self, id: &str) -> Result<Approval, StoreError> {
        self.inner.get_approval(id)
    }

    fn update_approval(&self, a: &Approval) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_approval(a)
    }

    fn list_pending_approvals(&self, project: &str) -> Result<Vec<Approval>, StoreError> {
        self.inner.list_pending_approvals(project)
    }

    fn list_all_approvals(&self) -> Result<Vec<Approval>, StoreError> {
        self.inner.list_all_approvals()
    }

    fn list_all_verdicts(&self) -> Result<Vec<Verdict>, StoreError> {
        self.inner.list_all_verdicts()
    }

    fn list_runs(&self) -> Result<Vec<Run>, StoreError> {
        self.inner.list_runs()
    }

    fn agent_domains(&self, agent_id: &str) -> Result<Vec<String>, StoreError> {
        self.inner.agent_domains(agent_id)
    }

    fn set_session_domains(
        &self,
        project: &str,
        session_id: &str,
        domains: &[String],
    ) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.set_session_domains(project, session_id, domains)
    }

    fn create_agent(&self, a: &Agent) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_agent(a)
    }

    fn get_agent_by_token_hash(&self, hash: &str) -> Result<Option<Agent>, StoreError> {
        self.inner.get_agent_by_token_hash(hash)
    }

    fn delete_agent(&self, role: &str, machine: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.delete_agent(role, machine)
    }

    fn update_agent_seen(&self, id: &str, at: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_agent_seen(id, at)
    }

    fn create_session(&self, s: &Session) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_session(s)
    }

    fn get_session(&self, id: &str) -> Result<Session, StoreError> {
        self.inner.get_session(id)
    }

    fn update_session_activity(&self, id: &str, at: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_session_activity(id, at)
    }

    fn list_sessions(&self) -> Result<Vec<Session>, StoreError> {
        self.inner.list_sessions()
    }

    fn create_schedule(&self, s: &Schedule) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_schedule(s)
    }

    fn list_due_schedules(&self, now: &str) -> Result<Vec<Schedule>, StoreError> {
        self.inner.list_due_schedules(now)
    }

    fn update_schedule_fire(&self, id: &str, next: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_schedule_fire(id, next)
    }

    fn set_hold(&self, h: &Hold) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.set_hold(h)
    }

    fn get_hold(&self, target: &str) -> Result<Option<Hold>, StoreError> {
        self.inner.get_hold(target)
    }

    fn remove_hold(&self, target: &str) -> Result<(), StoreError> {
        self.inner.remove_hold(target)
    }

    fn list_holds(&self) -> Result<Vec<Hold>, StoreError> {
        self.inner.list_holds()
    }

    fn create_fact(&self, f: &Fact) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_fact(f)
    }

    fn list_facts_for_record(&self, record_id: &str) -> Result<Vec<Fact>, StoreError> {
        self.inner.list_facts_for_record(record_id)
    }

    fn get_landing_lease(
        &self,
        project: &str,
        trunk: &str,
    ) -> Result<Option<LandingLease>, StoreError> {
        self.inner.get_landing_lease(project, trunk)
    }

    fn set_landing_lease(&self, l: &LandingLease) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.set_landing_lease(l)
    }

    fn list_resource_leases(&self, resource: &str) -> Result<Vec<ResourceLease>, StoreError> {
        self.inner.list_resource_leases(resource)
    }

    fn create_resource_lease(&self, l: &ResourceLease) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_resource_lease(l)
    }

    fn set_resource_lease_expiry(&self, step_id: &str, expires_at: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.set_resource_lease_expiry(step_id, expires_at)
    }

    fn delete_resource_leases_for_step(&self, step_id: &str) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.delete_resource_leases_for_step(step_id)
    }

    fn delete_expired_resource_leases(&self, now: &str) -> Result<u64, StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.delete_expired_resource_leases(now)
    }

    fn list_questions(&self, project: &str) -> Result<Vec<Question>, StoreError> {
        self.inner.list_questions(project)
    }

    fn list_questions_for_step(&self, step_id: &str) -> Result<Vec<Question>, StoreError> {
        self.inner.list_questions_for_step(step_id)
    }

    fn list_questions_by_state(
        &self,
        project: &str,
        state: &str,
    ) -> Result<Vec<Question>, StoreError> {
        self.inner.list_questions_by_state(project, state)
    }

    fn get_question(&self, id: &str) -> Result<Question, StoreError> {
        self.inner.get_question(id)
    }

    fn create_question(&self, q: &Question) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.create_question(q)
    }

    fn update_question(&self, q: &Question) -> Result<(), StoreError> {
        if self.bump() {
            return Err(StoreError::Backend("injected failure".into()));
        }
        self.inner.update_question(q)
    }
}

// ---------------------------------------------------------------------------
// Fixture
// ---------------------------------------------------------------------------

fn make_record(id: &str) -> Record {
    Record {
        id: id.into(),
        project: "default".into(),
        kind: "task".into(),
        status: "open".into(),
        fields_json: serde_json::json!({"title": "t", "criterion": "[test] x", "cited": []})
            .to_string(),
        links_json: "[]".into(),
        team: Some("implementation".into()),
        workflow: Some("coding-task".into()),
        run_id: Some("run-1".into()),
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "2026-11-30T00:00:00Z".into(),
        updated_at: "2026-11-30T00:00:00Z".into(),
        domains: vec!["code".into()],
    }
}

fn make_step(id: &str, record_id: &str, role: &str) -> Step {
    Step {
        id: id.into(),
        run_id: "run-1".into(),
        record_id: record_id.into(),
        flow_index: 0,
        name: String::new(),
        role: role.into(),
        team: "implementation".into(),
        state: "queued".into(),
        attempt: 0,
        max_attempts: 3,
        lease_owner: None,
        lease_expires_at: None,
        last_activity_at: None,
        next_run_at: None,
        commit_sha: None,
        payload_json: None,
    }
}

struct Ctx {
    engine: Engine,
    sqlite: Arc<SqliteStore>,
    failing: Arc<FailingStore>,
    clock: Arc<FakeClock>,
    landing_repo: Option<LandingFixture>,
    last_approval: std::cell::RefCell<Option<String>>,
}

struct LandingFixture(std::path::PathBuf);

impl LandingFixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "hboard-atomic-landing-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for LandingFixture {
    fn drop(&mut self) {
        let _removed = std::fs::remove_dir_all(&self.0);
    }
}

fn git(repo: &std::path::Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn configure_case_grants(board: &mut BoardConfig, case: &str) {
    let grants = board
        .domains
        .domains
        .get_mut("code")
        .unwrap()
        .grants
        .as_mut()
        .unwrap();
    match case {
        "record_learning" => grants.writes.push("learning".into()),
        "answer_question" | "pass_up" | "answer_question_as_person" => {
            grants.tools.push("coordinate".into());
        }
        "landing_acquire" | "landing_record" => grants.tools.push("land".into()),
        "legacy-workflow-file" => grants.writes.push("roadmap_phase".into()),
        _ => {}
    }
}

fn ctx(case: &str) -> Ctx {
    let sqlite = Arc::new(SqliteStore::in_memory().unwrap());
    let failing = Arc::new(FailingStore {
        inner: std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&sqlite),
        count: AtomicUsize::new(0),
        fail_at: AtomicUsize::new(usize::MAX),
        legacy_source: (case == "legacy-workflow-file").then_some("default#legacy-phase"),
    });
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(
        &std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("examples/hboard"),
    )
    .unwrap();
    let mut cfg = EngineConfig {
        board,
        project: "default".into(),
        ..EngineConfig::default()
    };
    configure_case_grants(&mut cfg.board, case);
    // A lead can answer and pass questions. Shipped examples still omit coordinate.
    cfg.role_tools.insert(
        "lead".into(),
        vec![
            "join".into(),
            "read_item".into(),
            "answer_question".into(),
            "pass_up".into(),
        ],
    );
    let landing_repo = (case == "landing_record").then(|| {
        let repo = LandingFixture::new();
        git(repo.path(), &["init", "-q", "-b", "main"]);
        git(
            repo.path(),
            &[
                "-c",
                "user.name=HBoard test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "landing",
            ],
        );
        cfg.landing_repo = Some(hboard_core::engine::landing::LandingRepo {
            path: repo.path().to_owned(),
            trunk: "main".into(),
        });
        repo
    });
    let engine = Engine::new(
        std::sync::Arc::<FailingStore>::clone(&failing),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        cfg,
    );
    for (id, token, role) in [
        ("builder-laptop", "builder-token", "builder"),
        ("reviewer-laptop", "reviewer-token", "reviewer"),
        ("lead-laptop", "lead-token", "lead"),
    ] {
        sqlite
            .create_agent(&Agent {
                id: id.into(),
                role: role.into(),
                machine: "laptop".into(),
                token_hash: hash_token(token),
                last_seen_at: None,
                project: String::new(),
                created_at: None,
                revoked_at: None,
                memberships: None,
            })
            .unwrap();
        sqlite.set_agent_domains(id, &["code".into()]).unwrap();
    }
    sqlite.create_record(&make_record("default#1")).unwrap();
    sqlite
        .create_step(&make_step("step-build", "default#1", "builder"))
        .unwrap();
    Ctx {
        engine,
        sqlite,
        failing,
        clock,
        landing_repo,
        last_approval: std::cell::RefCell::new(None),
    }
}

fn snapshot(s: &dyn Store) -> String {
    format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
        s.list_records(&RecordFilter::default()),
        s.list_steps_by_state("default", "queued"),
        s.list_steps_by_state("default", "leased"),
        s.list_steps_by_state("default", "verifying"),
        s.list_verdicts_for_record("default#1"),
        s.list_events_since("default", 0),
        s.list_sessions(),
        s.list_questions("default"),
    )
}

#[test]
fn workflow_file_uses_project_default_for_a_legacy_source() {
    let c = ctx("legacy-workflow-file");
    let mut source = make_record("default#legacy-phase");
    source.kind = "roadmap_phase".into();
    source.team = Some("product".into());
    source.run_id = None;
    source.workflow = None;
    c.sqlite.create_record(&source).unwrap();
    c.sqlite
        .create_agent(&Agent {
            id: "planner".into(),
            role: "planner".into(),
            machine: "test".into(),
            token_hash: hash_token("planner-token"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    c.sqlite
        .set_agent_domains("planner", &["code".into()])
        .unwrap();
    let joined = c
        .engine
        .join(
            "planner-token",
            "test",
            "claude",
            None,
            "product",
            "planner",
            "join",
        )
        .unwrap();
    let session = joined.json_field("session_id").as_str().unwrap();
    c.engine
        .start_run(&source.id, "roadmap-planning", "legacy-run")
        .unwrap();
    let claim = c
        .engine
        .claim_next(session, Some(&source.id), "draft-claim")
        .unwrap();
    c.engine
        .submit(
            session,
            claim.json_field("step_id").as_str().unwrap(),
            "phase",
            "phase plan",
            "draft",
        )
        .unwrap();
    let gates = c.sqlite.list_pending_approvals("default").unwrap();
    c.engine
        .decide_approval(&gates.first().unwrap().id, "approve", None, "approve")
        .unwrap();
    let claim = c
        .engine
        .claim_next(session, Some(&source.id), "decompose-claim")
        .unwrap();
    c.engine
        .submit(
            session,
            claim.json_field("step_id").as_str().unwrap(),
            "decompose",
            r#"{"items":[{"title":"Legacy child","criterion":"[test] inspect"}]}"#,
            "decompose",
        )
        .unwrap();
    let children = c.sqlite.list_records(&RecordFilter::default()).unwrap();
    let child = children
        .iter()
        .find(|r| r.kind == "task" && r.id != "default#1")
        .unwrap();
    assert_eq!(child.domains, ["code"]);
}

fn join(e: &Engine, token: &str, model: &str, role: &str) -> String {
    e.join(
        token,
        "test-harness",
        model,
        None,
        "implementation",
        role,
        &format!("join-{role}-{model}"),
    )
    .unwrap()
    .json_field("session_id")
    .as_str()
    .unwrap()
    .to_string()
}

// The table of mutating methods. Each entry: name + a call that first prepares
// (with failures disarmed) and then performs the call under test with key `k`.
type Prep = std::rc::Rc<dyn Fn(&Ctx)>;
type Call =
    Box<dyn Fn(&Ctx) -> Result<serde_json::Value, hboard_core::engine::machine::EngineError>>;

/// The table of mutating methods: a prep closure (run with failures disarmed)
/// and the call under test (idempotency key "k").
#[expect(
    clippy::too_many_lines,
    reason = "the mutating-method table is one list of closures"
)]
fn table() -> Vec<(&'static str, Prep, Call)> {
    let mut v: Vec<(&'static str, Prep, Call)> = vec![];
    let mut add = |name: &'static str, p: Prep, f: Call| v.push((name, p, f));
    let no_prep: Prep = std::rc::Rc::new(|_| {});
    let join_b: Prep = std::rc::Rc::new(|c: &Ctx| {
        join(&c.engine, "builder-token", "claude-sonnet", "builder");
    });
    let claim_b: Prep = std::rc::Rc::new(|c: &Ctx| {
        let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
        c.engine.claim_next(&b, None, "pre-claim").unwrap();
    });
    add(
        "join",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            c.engine.join(
                "builder-token",
                "h",
                "claude-sonnet",
                None,
                "implementation",
                "builder",
                "k",
            )
        }),
    );
    add(
        "join_with_domains",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            c.engine.join_with_domains(
                "builder-token",
                "h",
                "claude-sonnet",
                None,
                "implementation",
                "builder",
                "k",
                Some(&serde_json::json!(["code"])),
            )
        }),
    );
    add(
        "join_with_skill",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            c.engine.join_with_skill(
                "builder-token",
                "h",
                "claude-sonnet",
                None,
                "implementation",
                "builder",
                "k",
                None,
                Some(&serde_json::json!({"name": "review", "digest": "a".repeat(64)})),
            )
        }),
    );
    add(
        "claim_next",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&join_b),
        Box::new(|c| {
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            c.engine.claim_next(&b, None, "k")
        }),
    );
    add(
        "heartbeat",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&claim_b),
        Box::new(|c| {
            let s = "step-build".to_string();
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            c.engine.heartbeat(&b, &s, "k")
        }),
    );
    add(
        "submit",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&claim_b),
        Box::new(|c| {
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            c.engine.submit(&b, "step-build", "abc123", "evidence", "k")
        }),
    );
    add(
        "verify",
        std::rc::Rc::new(|c: &Ctx| {
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            let s = c
                .engine
                .claim_next(&b, None, "pre-claim")
                .unwrap()
                .json_field("step_id")
                .as_str()
                .unwrap()
                .to_string();
            c.engine
                .submit(&b, &s, "abc123", "evidence", "pre-sub")
                .unwrap();
            join(&c.engine, "reviewer-token", "gpt-5", "reviewer");
        }),
        Box::new(|c| {
            let r = join(&c.engine, "reviewer-token", "gpt-5", "reviewer");
            c.engine
                .verify(&r, "step-build", "reject", None, None, Some("clause"), "k")
        }),
    );
    add(
        "request_approval",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&claim_b),
        Box::new(|c| {
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            c.engine.request_approval(&b, "step-build", "summary", "k")
        }),
    );
    add(
        "record_learning",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&join_b),
        Box::new(|c| {
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            c.engine
                .record_learning(&b, "a learning", Some("default#1"), "k")
        }),
    );
    add(
        "hold",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| c.engine.hold("default#1", "reason", "owner", "k")),
    );
    add(
        "release",
        std::rc::Rc::new(|c: &Ctx| {
            c.engine
                .hold("default#1", "reason", "owner", "pre-hold")
                .unwrap();
        }),
        Box::new(|c| c.engine.release("default#1", "k")),
    );
    add(
        "reopen",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| c.engine.reopen("default#1", "why", "k")),
    );
    add(
        "withdraw",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| c.engine.withdraw("default#1", "why", "k")),
    );
    add(
        "refreeze",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| c.engine.refreeze("default#1", "k")),
    );
    add(
        "file_record",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            c.engine.file_record(
                "task",
                "coding-task",
                "title",
                "criterion",
                &[],
                "default#1",
                "k",
            )
        }),
    );
    add(
        "file_record_with_after",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            c.engine.file_record_with_after(
                "task",
                "coding-task",
                "title",
                "criterion",
                &[],
                "default#1",
                &["default#1".to_string()],
                "k",
            )
        }),
    );
    add(
        "file_record_with_domains",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            let domain = &c.engine.config.board.domains.default_domain;
            c.engine.file_record_with_domains(
                "task",
                "coding-task",
                "Keep drafts",
                "Reopen offline",
                &[],
                "default#1",
                &[],
                "k",
                Some(&serde_json::json!([domain])),
            )
        }),
    );
    add(
        "file_record_observing",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            let domain = &c.engine.config.board.domains.default_domain;
            c.engine.file_record_observing(
                "task",
                "coding-task",
                "Keep drafts",
                "Reopen offline",
                &[],
                "default#1",
                &[],
                "k",
                Some(&serde_json::json!([domain])),
                Some(&serde_json::json!([null, null])),
            )
        }),
    );
    add(
        "file_items",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            let items = serde_json::json!([
                {"kind": "task", "title": "t1", "criterion": "c", "workflow": "coding-task"},
                {"kind": "task", "title": "t2", "criterion": "c", "workflow": "coding-task", "after": [0]}
            ]);
            c.engine.file_items(items.as_array().unwrap(), "k")
        }),
    );
    add(
        "landing_acquire",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&join_b),
        Box::new(|c| {
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            c.engine.landing_acquire(&b, "default#1", "main", "k")
        }),
    );
    add(
        "landing_record",
        std::rc::Rc::new(|c: &Ctx| {
            let reviewer = join(&c.engine, "reviewer-token", "gpt-5", "reviewer");
            c.engine
                .landing_acquire(&reviewer, "default#1", "main", "pre-acq")
                .unwrap();
            // The step is accepted and its run waits to land at the land entry.
            c.sqlite
                .create_run(&hboard_core::store::Run {
                    id: "run-1".into(),
                    record_id: "default#1".into(),
                    workflow: "coding-task".into(),
                    yaml_snapshot: serde_json::json!({
                        "name": "coding-task", "applies_to": "task", "trigger": "created",
                        "flow": [{"step": "builder.implement"}, {"land": {"by": "reviewer"}}]
                    })
                    .to_string(),
                    yaml_hash: "landing-fixture".into(),
                    state: "awaiting_landing".into(),
                    created_at: "2026-11-30T00:00:00Z".into(),
                })
                .unwrap();
            let mut step = c.sqlite.get_step("step-build").unwrap();
            step.state = "accepted".into();
            c.sqlite.update_step(&step).unwrap();
        }),
        Box::new(|c| {
            let reviewer = join(&c.engine, "reviewer-token", "gpt-5", "reviewer");
            let repo = c.landing_repo.as_ref().unwrap().path();
            let trunk_sha = git(repo, &["rev-parse", "HEAD"]);
            let tree_sha = git(repo, &["rev-parse", "HEAD^{tree}"]);
            let proof = hboard_core::engine::machine::LandingProof {
                step_id: "step-build",
                trunk_sha: &trunk_sha,
                tree_sha: &tree_sha,
                check_command: "cargo test",
                check_exit_code: 0,
                result: "landed",
                detail: None,
            };
            c.engine.landing_record(&reviewer, &proof, "k")
        }),
    );
    add(
        "add_fact",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&join_b),
        Box::new(|c| {
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            c.engine
                .add_fact(&b, "default#1", "note", "text", None, "k")
        }),
    );
    add(
        "ask",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&claim_b),
        Box::new(|c| {
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            c.engine.ask(&b, "step-build", "which file?", "k")
        }),
    );
    let asked: Prep = std::rc::Rc::new(|c: &Ctx| {
        let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
        c.engine.claim_next(&b, None, "pre-claim").unwrap();
        let asked = c
            .engine
            .ask(&b, "step-build", "which file?", "pre-ask")
            .unwrap();
        *c.last_approval.borrow_mut() = Some(
            asked
                .json_field("question_id")
                .as_str()
                .unwrap()
                .to_string(),
        );
        join(&c.engine, "lead-token", "claude-sonnet", "lead");
    });
    add(
        "answer_question",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&asked),
        Box::new(|c| {
            let lead = join(&c.engine, "lead-token", "claude-sonnet", "lead");
            let id = c.last_approval.borrow().clone().unwrap();
            c.engine.answer_question(&lead, &id, "src/lib.rs", "k")
        }),
    );
    add(
        "pass_up",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&asked),
        Box::new(|c| {
            let lead = join(&c.engine, "lead-token", "claude-sonnet", "lead");
            let id = c.last_approval.borrow().clone().unwrap();
            c.engine.pass_up(&lead, &id, "see the person", "k")
        }),
    );
    add(
        "answer_question_as_person",
        std::rc::Rc::new(|c: &Ctx| {
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            c.engine.claim_next(&b, None, "pre-claim").unwrap();
            let asked = c
                .engine
                .ask(&b, "step-build", "which file?", "pre-ask")
                .unwrap();
            let id = asked
                .json_field("question_id")
                .as_str()
                .unwrap()
                .to_string();
            let lead = join(&c.engine, "lead-token", "claude-sonnet", "lead");
            c.engine
                .pass_up(&lead, &id, "see the person", "pre-pass")
                .unwrap();
            *c.last_approval.borrow_mut() = Some(id);
        }),
        Box::new(|c| {
            let id = c.last_approval.borrow().clone().unwrap();
            c.engine.answer_question_as_person(&id, "src/lib.rs")
        }),
    );
    add(
        "file_sentinel_failure",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            c.engine
                .file_sentinel_failure("coding-task", "tests", "3", "k")
        }),
    );
    add(
        "tick",
        std::rc::Rc::new(|c: &Ctx| {
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            c.engine.claim_next(&b, None, "pre-claim").unwrap();
            c.clock.advance(10000);
        }),
        Box::new(|c| c.engine.tick()),
    );
    add(
        "start_run",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| c.engine.start_run("default#1", "coding-task", "k")),
    );
    add(
        "ensure_schedules",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| c.engine.ensure_schedules()),
    );
    add(
        "decide_approval",
        std::rc::Rc::new(|c: &Ctx| {
            let b = join(&c.engine, "builder-token", "claude-sonnet", "builder");
            c.engine.claim_next(&b, None, "pre-claim").unwrap();
            let appr = c
                .engine
                .request_approval(&b, "step-build", "summary", "pre-appr")
                .unwrap();
            *c.last_approval.borrow_mut() =
                Some(appr.json_field("approval_id").as_str().unwrap().to_string());
        }),
        Box::new(|c| {
            let id = c.last_approval.borrow().clone().unwrap();
            c.engine.decide_approval(&id, "approve", None, "k")
        }),
    );
    add(
        "file_task_with_canon",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            c.engine.file_task_with_canon(
                &hboard_core::engine::pm::OwnerFile {
                    kind: "task".into(),
                    workflow: "coding-task".into(),
                    title: "Keep drafts".into(),
                    criterion: "Reopen offline".into(),
                    fields: Some(serde_json::json!({"tags": ["offline"]})),
                    links: None,
                    domains: None,
                    key: "k".into(),
                },
                &[],
                "",
            )
        }),
    );
    add(
        "file_spec_row",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            c.engine.file_spec_row(
                &hboard_core::engine::pm::OwnerFile {
                    kind: "spec_row".into(),
                    workflow: "spec-change".into(),
                    title: "Keep drafts".into(),
                    criterion: "Reopen offline".into(),
                    fields: Some(serde_json::json!({"tags": ["offline"]})),
                    links: None,
                    domains: None,
                    key: "k".into(),
                },
                &[],
                "",
            )
        }),
    );
    add(
        "file_owner_proposal",
        std::rc::Rc::<dyn for<'a> std::ops::Fn(&'a Ctx)>::clone(&no_prep),
        Box::new(|c| {
            c.engine
                .file_owner_proposal(&hboard_core::engine::pm::OwnerFile {
                    kind: "epic".into(),
                    workflow: "roadmap-change".into(),
                    title: "Plan the release".into(),
                    criterion: "The notes list every epic.".into(),
                    fields: None,
                    links: None,
                    domains: None,
                    key: "k".into(),
                })
        }),
    );
    add(
        "propose_record_change",
        std::rc::Rc::new(|c: &Ctx| {
            c.sqlite
                .create_record(&Record {
                    id: "default#epic".into(),
                    project: "default".into(),
                    kind: "epic".into(),
                    status: "open".into(),
                    fields_json: serde_json::json!({
                        "goal": "Plan",
                        "scope_in": "Plan",
                        "scope_out": "",
                        "acceptance": "Listed",
                        "size": "M",
                        "phase": ""
                    })
                    .to_string(),
                    links_json: "[]".into(),
                    team: None,
                    workflow: None,
                    run_id: None,
                    frozen_digest: None,
                    hold_json: None,
                    version: 1,
                    created_at: "2026-11-30T00:00:00Z".into(),
                    updated_at: "2026-11-30T00:00:00Z".into(),
                    domains: Vec::new(),
                })
                .unwrap();
        }),
        Box::new(|c| {
            c.engine
                .propose_record_change(&hboard_core::engine::pm::RecordChange {
                    record_id: "default#epic".into(),
                    workflow: "roadmap-change".into(),
                    title: "Plan the release".into(),
                    criterion: "The notes list every epic.".into(),
                    fields: None,
                    links: None,
                    restore_revision: None,
                    key: "k".into(),
                })
        }),
    );
    add(
        "replace_links_and_tags",
        std::rc::Rc::new(|c: &Ctx| {
            c.sqlite
                .create_record(&Record {
                    id: "default#epic".into(),
                    project: "default".into(),
                    kind: "epic".into(),
                    status: "open".into(),
                    fields_json: serde_json::json!({
                        "goal": "Plan",
                        "scope_in": "Plan",
                        "scope_out": "",
                        "acceptance": "Listed",
                        "size": "M",
                        "phase": ""
                    })
                    .to_string(),
                    links_json: "[]".into(),
                    team: None,
                    workflow: None,
                    run_id: None,
                    frozen_digest: None,
                    hold_json: None,
                    version: 1,
                    created_at: "2026-11-30T00:00:00Z".into(),
                    updated_at: "2026-11-30T00:00:00Z".into(),
                    domains: Vec::new(),
                })
                .unwrap();
        }),
        Box::new(|c| {
            c.engine.replace_links_and_tags(
                "default#epic",
                Some(&serde_json::json!(["offline"])),
                None,
                "k",
            )
        }),
    );
    v
}

/// Every mutating Engine method must be in the table above. Scans the engine
/// source for `pub fn` and fails if a mutating one is missing from the table.
#[test]
fn method_table_covers_engine_public_api() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../hboard-core/src/engine/machine.rs"
    ))
    .unwrap();
    let mut pub_fns = vec![];
    for line in src.lines() {
        if let Some(rest) = line.strip_prefix("    pub fn ") {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            pub_fns.push(name);
        }
    }
    let read_only = [
        "authenticate",
        "authenticate_call",
        "read_item",
        "list_items",
        "new",
        "family_for",
        "landing_trunk",
    ];
    let table_names: Vec<&str> = table().iter().map(|(n, _, _)| *n).collect();
    for f in &pub_fns {
        if read_only.contains(&f.as_str()) {
            continue;
        }
        assert!(
            table_names.contains(&f.as_str()),
            "mutating Engine method {f} is not in the c2_atomic table"
        );
    }
}

#[test]
fn failed_call_leaves_store_unchanged_and_retry_succeeds_once() {
    for (name, prep, call) in table() {
        for n in 1..=8usize {
            let c = ctx(name);
            c.failing.disarm();
            prep(&c);
            let before = snapshot(&*c.sqlite);
            c.failing.arm(n);
            let r = call(&c);
            c.failing.disarm();
            match r {
                Err(_) => {
                    assert_eq!(
                        snapshot(&*c.sqlite),
                        before,
                        "method {name} with fail_at={n} left writes behind"
                    );
                }
                Ok(_) => continue, // N beyond the write count
            }
            // Retry with the same key on a healthy store: succeeds once,
            // replay returns the stored result, exactly one event with "k".
            let c2 = ctx(name);
            prep(&c2);
            let r1 = call(&c2);
            assert!(r1.is_ok(), "method {} retry failed: {:?}", name, r1.err());
            let r2 = call(&c2);
            assert!(r2.is_ok(), "method {name} idempotent replay failed");
            if name == "tick" || name == "ensure_schedules" {
                // keyless by design: tick sweeps, ensure_schedules is
                // idempotent by schedule name, not by call key
                assert!(r1.is_ok() && r2.is_ok());
            } else {
                assert_eq!(r1.unwrap(), r2.unwrap(), "method {name} replay differs");
            }
            let events = c2
                .sqlite
                .list_events_since("default", 0)
                .unwrap()
                .into_iter()
                .filter(|e| {
                    e.idempotency_key.as_deref() == Some("k")
                        || (name == "tick"
                            && e.idempotency_key.as_deref().is_some_and(|k| {
                                k.starts_with("sweep:") || k.starts_with("sched:")
                            }))
                        || (name == "answer_question_as_person"
                            && e.idempotency_key
                                .as_deref()
                                .is_some_and(|k| k.starts_with("owner-answer:")))
                })
                .count();
            if name == "ensure_schedules" {
                assert_eq!(events, 0, "method {name} wrote an event");
            } else {
                assert_eq!(events, 1, "method {name} consumed key more than once");
            }
        }
    }
}
