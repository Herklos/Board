//! Papercut filing, quota enforcement and manager triage.

use super::{err, sanitize_text, CallResult, Engine, EngineError};
use crate::engine::clock::format_epoch;
use crate::store::{Event, Record, Session, Step, Store, StoreError};

pub(super) fn validate_papercut_text(text: &str) -> Result<(), EngineError> {
    if text.chars().count() > 1_000 {
        return Err(err(
            "papercut_text_too_long",
            "Each papercut text field has a 1,000-character limit.",
            "Summarize the report.",
        ));
    }
    let lower = text.to_ascii_lowercase();
    let secret = lower.contains("private key-----")
        || lower
            .split_ascii_whitespace()
            .zip(lower.split_ascii_whitespace().skip(1))
            .any(|(label, value)| label == "bearer" && value.len() >= 16)
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-' | '.'))
            .any(|word| {
                word.len() >= 16
                    && [
                        "akia",
                        "asia",
                        "aiza",
                        "xox",
                        "ghp_",
                        "gho_",
                        "ghu_",
                        "ghs_",
                        "ghr_",
                        "github_pat_",
                        "sk_",
                        "sk-",
                        "eyj",
                        "hb-",
                    ]
                    .iter()
                    .any(|prefix| word.starts_with(prefix))
            });
    if secret {
        return Err(err(
            "papercut_secret_text",
            "Papercuts cannot contain credential-like text.",
            "Remove the credential and summarize what happened.",
        ));
    }
    Ok(())
}

fn papercut_fields(
    body: &serde_json::Value,
) -> Result<serde_json::Map<String, serde_json::Value>, EngineError> {
    let bad_field = || {
        err(
            "papercut_invalid_fields",
            "Give a skill or step, what happened, context and a severity of low, medium or high.",
            "Use text fields and omit suggested_fix when no change is proposed.",
        )
    };
    let mut fields = serde_json::Map::new();
    for name in ["skill_or_step", "what_happened", "context", "suggested_fix"] {
        let raw = match body.get(name) {
            None if name == "suggested_fix" => "",
            Some(value) => value.as_str().ok_or_else(bad_field)?,
            None => return Err(bad_field()),
        };
        // Apply the cap to the original input and scan the exact text kept.
        if raw.chars().count() > 1_000 {
            validate_papercut_text(raw)?;
        }
        let clean = sanitize_text(raw);
        let clean = clean.trim();
        validate_papercut_text(clean)?;
        if clean.is_empty() && name != "suggested_fix" {
            return Err(bad_field());
        }
        fields.insert(name.into(), clean.into());
    }
    let severity = body
        .get("severity")
        .and_then(serde_json::Value::as_str)
        .filter(|s| matches!(*s, "low" | "medium" | "high"))
        .ok_or_else(bad_field)?;
    fields.insert("severity".into(), severity.into());
    if let Some(title) = fields.get("what_happened").cloned() {
        fields.insert("title".into(), title);
    }
    Ok(fields)
}

fn papercut_workflow(role: &str, needs_approval: bool) -> crate::config::workflows::WorkflowFile {
    use crate::config::workflows::{FlowEntry, GateEntry, StepEntry, WorkflowFile};
    let mut flow = vec![FlowEntry::Step(StepEntry {
        step: format!("{role}.triage"),
        requires: vec![],
        on_reject: None,
        max_loops: 1,
        on_exhausted: None,
        timeout: None,
        uses: None,
    })];
    if needs_approval {
        flow.push(FlowEntry::Gate(GateEntry {
            gate: "human.approve".into(),
            then: None,
            uses: None,
        }));
    }
    WorkflowFile {
        name: "papercut-triage".into(),
        applies_to: "papercut".into(),
        trigger: "created".into(),
        flow,
    }
}

impl Engine {
    /// File a plain-text papercut and queue manager triage.
    ///
    /// # Errors
    ///
    /// Returns a tool refusal for invalid input, an inaccessible item or an
    /// exhausted daily quota, and a store error on persistence failure.
    pub fn report_papercut(
        &self,
        session_id: &str,
        body: &serde_json::Value,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        // Scope caller-supplied retry keys to this tool, project and session.
        let key = format!(
            "papercut:{}",
            Self::hash_token(
                &serde_json::json!([self.config.project, session_id, key]).to_string()
            )
        );
        self.run_tx(|store| self.report_papercut_inner(store, session_id, body, &key))
    }

    fn report_papercut_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        body: &serde_json::Value,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        let session = self.session(store, session_id)?;
        if let Some(result) = Self::check_idem(store, key)? {
            return Ok(result);
        }
        let fields = papercut_fields(body)?;
        let epoch = self.clock.now_epoch();
        let now = format_epoch(epoch);
        let midnight = format_epoch(epoch.div_euclid(86_400).saturating_mul(86_400));
        let limit = self.config.limits.max_papercuts_per_session_per_day;
        if store.count_papercuts_since(&self.config.project, session_id, &midnight)? >= limit {
            return Err(err(
                "papercut_daily_limit",
                &format!("A session can file at most {limit} papercuts per UTC day."),
                "Try again on the next UTC day.",
            ));
        }
        let source = self.papercut_source(store, &session, body)?;
        let domains = match &source {
            Some(record) => {
                self.require_item_grants(record, None, Some("papercut"))?;
                record.domains.clone()
            }
            None => self.record_domains(None)?,
        };
        let (role, team) = self.papercut_triage(&session.team);
        let workflow = papercut_workflow(
            role,
            fields
                .get("suggested_fix")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|s| !s.is_empty()),
        );
        let mut fields = fields;
        if let Some(record) = source {
            fields.insert("source_record_id".into(), record.id.into());
        }
        let rec = Record {
            id: format!("{}#{}", self.config.project, self.uid("rec")),
            project: self.config.project.clone(),
            kind: "papercut".into(),
            status: "open".into(),
            fields_json: serde_json::Value::Object(fields).to_string(),
            links_json: "[]".into(),
            team: Some(team),
            workflow: None,
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: now.clone(),
            updated_at: now.clone(),
            domains,
        };
        store.create_record(&rec)?;
        let record_id = rec.id.clone();
        let result = self.start_run_with_workflow(store, rec, &workflow, None)?;
        store.append_event(&Event {
            seq: 0,
            at: now,
            project: self.config.project.clone(),
            record_id: Some(record_id),
            step_id: None,
            session_id: Some(session_id.into()),
            kind: "report_papercut".into(),
            idempotency_key: Some(key.into()),
            result_json: Some(result.to_string()),
        })?;
        Ok(result)
    }

    fn papercut_source(
        &self,
        store: &dyn Store,
        session: &Session,
        body: &serde_json::Value,
    ) -> Result<Option<Record>, EngineError> {
        let leased = store.list_steps_by_state(&self.config.project, "leased")?;
        let verifying = store.list_steps_by_state(&self.config.project, "verifying")?;
        let now = self.now();
        let held: std::collections::BTreeSet<_> = leased
            .into_iter()
            .chain(verifying)
            .filter(|step| {
                step.lease_owner.as_deref() == Some(&session.id)
                    && step
                        .lease_expires_at
                        .as_ref()
                        .is_some_and(|expires| expires > &now)
            })
            .map(|step| step.record_id)
            .collect();
        let record_id = match body.get("record_id") {
            Some(value) => Some(value.as_str().filter(|id| held.contains(*id)).ok_or_else(
                || {
                    err(
                        "papercut_item_not_held",
                        "The source item must be held by this session.",
                        "Use the active item id or omit it when there is no active item.",
                    )
                },
            )?),
            None if held.len() > 1 => {
                return Err(err(
                    "papercut_item_required",
                    "The session holds multiple items.",
                    "Pass the relevant record_id.",
                ))
            }
            None => held.first().map(String::as_str),
        };
        record_id
            .map(|id| store.get_record(id))
            .transpose()
            .map_err(Into::into)
    }

    fn papercut_triage(&self, source_team: &str) -> (&'static str, String) {
        let board = &self.config.board;
        let role = if board.roles.roles.contains_key("manager")
            || !board.roles.roles.contains_key("planner")
        {
            "manager"
        } else {
            "planner"
        };
        let mut teams = board
            .teams
            .teams
            .iter()
            .filter(|(_, team)| team.roles.iter().any(|name| name == role))
            .map(|(name, _)| name.as_str());
        let team = teams
            .clone()
            .find(|name| *name == source_team)
            .or_else(|| teams.by_ref().min())
            .unwrap_or(source_team);
        (role, team.to_string())
    }

    pub(super) fn triage_papercut(
        &self,
        store: &dyn Store,
        step: &mut Step,
        session_id: &str,
        summary: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        validate_papercut_text(summary)?;
        step.state = "accepted".into();
        step.lease_owner = None;
        step.lease_expires_at = None;
        let record = store.get_record(&step.record_id)?;
        let fields: serde_json::Value =
            serde_json::from_str(&record.fields_json).map_err(StoreError::Json)?;
        let fix = fields
            .get("suggested_fix")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let evidence = if fix.is_empty() {
            summary.to_string()
        } else {
            format!("{fix}\n\n{summary}")
        };
        step.payload_json = Some(serde_json::json!({ "evidence": evidence }).to_string());
        store.update_step(step)?;
        store.delete_resource_leases_for_step(&step.id)?;
        self.withdraw_live_questions(store, step.id.as_str())?;
        self.advance_run(store, step)?;
        let approval = store
            .list_steps_for_record(&step.record_id)?
            .into_iter()
            .find(|candidate| {
                candidate.run_id == step.run_id && candidate.state == "awaiting_approval"
            });
        let result = if let Some(gate) = approval {
            let approval = store
                .list_pending_approvals(&self.config.project)?
                .into_iter()
                .find(|row| row.step_id == gate.id)
                .ok_or_else(|| StoreError::NotFound("papercut gate approval".into()))?;
            serde_json::json!({"state": "awaiting_approval", "step_id": gate.id, "approval_id": approval.id})
        } else {
            serde_json::json!({"state": "done", "step_id": step.id})
        };
        self.log_event(
            store,
            &self.config.project,
            Some(&step.record_id),
            Some(&step.id),
            Some(session_id),
            "papercut_triaged",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }
}
