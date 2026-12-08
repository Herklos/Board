//! Product documents: propose a draft, read the approved mirror, and
//! publish a revision in the same transaction as its approval.
//!
//! Canon selection is a later order. This module files and reads the
//! documents that order will inject.

use serde_json::{Map, Value};

use crate::product::{self, is_product_kind};
use crate::store::content::{content_digest, Revision};
use crate::store::{Record, Step, Store, StoreError};

use super::{err, CallResult, Engine, EngineError};

const WORKFLOW: &str = "product-change";
const ADAPTER: &str = "sqlite";

struct Draft {
    session_id: Option<String>,
    kind: String,
    fields: Value,
    record_id: Option<String>,
    enter_review: bool,
    key: String,
    evidence: String,
    domains: Option<Value>,
}

impl Engine {
    /// File a product document and start `product-change`.
    ///
    /// An owner call (`session_id` none, `skip_draft`) leaves the draft
    /// verifying for the critic. An agent call leaves the draft queued.
    /// Accepted and superseded decisions are refused. A live run is refused.
    /// Guards run before any write.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the document is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    pub fn propose_document(
        &self,
        session_id: Option<&str>,
        kind: &str,
        body: &str,
        fields: &Value,
        record_id: Option<&str>,
        skip_draft: bool,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.propose_document_with_domains(
            session_id, kind, body, fields, record_id, skip_draft, key, None,
        )
    }

    /// File a product document with optional domains when creating a record.
    ///
    /// # Errors
    /// Returns an error when the document, its domains, or a store operation is refused.
    #[expect(
        clippy::too_many_arguments,
        reason = "extends the proposal call with optional domains"
    )]
    pub fn propose_document_with_domains(
        &self,
        session_id: Option<&str>,
        kind: &str,
        body: &str,
        fields: &Value,
        record_id: Option<&str>,
        skip_draft: bool,
        key: &str,
        domains: Option<&Value>,
    ) -> Result<CallResult, EngineError> {
        super::validate_client_key(key)?;
        if !is_product_kind(kind) {
            return Err(err(
                "not_product_kind",
                &format!("'{kind}' is not a product document."),
                "Use vision, persona, design, experience, decision, goal, or memory.",
            ));
        }
        let agent_revision = session_id.is_some() && record_id.is_some();
        if !agent_revision {
            Self::require_object_fields(fields)?;
        }
        let mut clean = sanitize_value(fields);
        if session_id.is_some() {
            crate::engine::pm::reject_role_tags(&clean)
                .map_err(|failure| super::pm_err(&failure))?;
        }
        crate::engine::pm::apply_tags(&mut clean).map_err(|failure| {
            EngineError::Tool(super::ToolError {
                code: failure.code,
                rule: failure.rule,
                next: failure.next,
                key: failure.key,
            })
        })?;
        if kind == "decision" {
            if let Some(map) = clean.as_object_mut() {
                map.remove("status");
            }
        }
        let body = super::sanitize_text(body);
        Self::limit_bytes(&body, self.config.limits.max_text_bytes, "body")?;
        let links = clean
            .as_object_mut()
            .and_then(|fields| fields.remove("links"));
        let evidence = if let Some(links) = links {
            serde_json::json!({ "body": body, "fields": clean, "links": links })
        } else {
            serde_json::json!({ "body": body, "fields": clean })
        }
        .to_string();
        if !agent_revision {
            Self::limit_bytes(&evidence, self.config.limits.max_text_bytes, "evidence")?;
        }
        let draft = Draft {
            session_id: session_id.map(str::to_string),
            kind: kind.to_string(),
            fields: clean,
            record_id: record_id.map(str::to_string),
            enter_review: skip_draft,
            key: key.to_string(),
            evidence,
            domains: domains.cloned(),
        };
        self.run_tx(|store| self.propose_inner(store, &draft))
    }

    fn require_object_fields(fields: &Value) -> Result<(), EngineError> {
        if fields.is_object() {
            Ok(())
        } else {
            Err(err(
                "bad_fields",
                "fields must be a JSON object.",
                "Send the kind's fields as an object.",
            ))
        }
    }

    /// Product documents in this project, optionally one kind.
    ///
    /// An unknown kind returns an empty list.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Store`] when the store read fails.
    pub fn list_documents(&self, kind: Option<&str>) -> Result<CallResult, EngineError> {
        self.list_domain_documents(kind, None, None)
    }

    /// List documents restricted to a domain when provided.
    ///
    /// # Errors
    /// Returns an error if the store cannot read the documents.
    pub fn list_domain_documents(
        &self,
        kind: Option<&str>,
        domain: Option<&str>,
        tag: Option<&str>,
    ) -> Result<CallResult, EngineError> {
        if kind.is_some_and(|name| !name.is_empty() && !is_product_kind(name)) {
            return Ok(serde_json::json!({ "documents": [] }));
        }
        let records = match domain {
            Some(domain) => {
                self.store
                    .list_domain_records(&self.config.project, domain, None, None)?
            }
            None => self
                .store
                .list_records_page(&self.config.project, None, None)?,
        };
        let mut documents = Vec::new();
        for rec in records {
            if !is_product_kind(&rec.kind) {
                continue;
            }
            if kind.is_some_and(|name| !name.is_empty() && name != rec.kind) {
                continue;
            }
            if tag.is_some_and(|name| {
                !crate::engine::pm::stored_tags(&rec.fields_json)
                    .iter()
                    .any(|item| item == name)
            }) {
                continue;
            }
            let view = self.document_view(&rec)?;
            if rec.kind == "memory" && view.revision_id.is_none() {
                continue;
            }
            documents.push(serde_json::json!({
                "id": rec.id,
                "kind": rec.kind,
                "status": view.status,
                "revision_id": view.revision_id,
                "digest": view.digest,
                "title": view.title,
                "domains": rec.domains,
            }));
        }
        Ok(serde_json::json!({ "documents": documents }))
    }

    /// One product document. The body is the approved revision when one
    /// exists, including while a later edit is still pending.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the id is missing or not a product
    /// document, and [`EngineError::Store`] when the store read fails.
    pub fn get_document(&self, id: &str) -> Result<CallResult, EngineError> {
        let rec = self.product_record(id)?;
        let view = self.document_view(&rec)?;
        if rec.kind == "memory" && view.revision_id.is_none() {
            return Err(err(
                "not_found",
                "No approved memory note.",
                "Check the document id.",
            ));
        }
        let mut out = serde_json::json!({
            "id": rec.id,
            "kind": rec.kind,
            "status": view.status,
            "body": view.body,
            "fields": view.fields,
            "revision_id": view.revision_id,
            "digest": view.digest,
        });
        if rec.kind != "memory" && matches!(view.status, "pending" | "drifted") {
            if let Some(proposed) = self.open_proposal(&rec)? {
                if let Some(map) = out.as_object_mut() {
                    map.insert("proposed".to_string(), proposed);
                }
            }
        }
        Ok(out)
    }

    /// The unapproved edit a pending gate is asking the owner to approve, as
    /// the revision captured when that gate opened. `None` when no gate for
    /// this document is open, or the open gate has no captured revision.
    fn open_proposal(&self, rec: &Record) -> Result<Option<Value>, EngineError> {
        let pending = self.store.list_pending_approvals(&self.config.project)?;
        for approval in pending {
            let Ok(step) = self.store.get_step(&approval.step_id) else {
                continue;
            };
            if step.record_id != rec.id {
                continue;
            }
            if let Some(revision) = self.store.staged_proposal(&approval.id)? {
                return Ok(Some(serde_json::json!({
                    "body": revision.body,
                    "fields": revision.fields,
                    "revision_id": revision.revision_id,
                })));
            }
        }
        Ok(None)
    }

    /// Preview only the exact memory revision staged for an open owner approval.
    ///
    /// # Errors
    ///
    /// Returns an engine error if the approval or staged revision cannot be read.
    pub fn pending_memory_preview(&self, id: &str) -> Result<Option<Value>, EngineError> {
        let view = self.run_tx(|store| {
            let approval = match store.get_approval(id) {
                Ok(approval) if approval.state == "pending" => approval,
                Ok(_) | Err(StoreError::NotFound(_)) => return Ok(Value::Null),
                Err(error) => return Err(error.into()),
            };
            let step = store.get_step(&approval.step_id)?;
            let record = store.get_record(&step.record_id)?;
            if record.project != self.config.project
                || record.kind != "memory"
                || record.status == "withdrawn"
            {
                return Ok(Value::Null);
            }
            let Some(revision) = store.staged_proposal(id)? else {
                return Ok(Value::Null);
            };
            if revision.doc_id != record.id || revision.kind != record.kind {
                return Ok(Value::Null);
            }
            Ok(serde_json::json!({
                "body": revision.body,
                "fields": revision.fields,
                "revision_id": revision.revision_id,
            }))
        })?;
        Ok((!view.is_null()).then_some(view))
    }

    /// Approved revisions, oldest first, with a line diff against the previous one.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the id is missing or not a product
    /// document, and [`EngineError::Store`] when the store read fails.
    pub fn document_revisions(&self, id: &str) -> Result<CallResult, EngineError> {
        let rec = self.product_record(id)?;
        let revisions = self.store.list_mirrored_revisions(&rec.id)?;
        let mut previous: Option<String> = None;
        let mut out = Vec::new();
        for rev in &revisions {
            let text = revision_text(rev);
            let diff = previous
                .as_deref()
                .map_or_else(String::new, |before| product::line_diff(before, &text));
            out.push(serde_json::json!({
                "revision_id": rev.revision_id,
                "digest": rev.digest,
                "created_at": rev.created_at,
                "author": rev.author,
                "diff": diff,
            }));
            previous = Some(text);
        }
        Ok(serde_json::json!({ "revisions": out }))
    }

    /// Stage the draft as a content proposal while the gate is still pending.
    ///
    /// Non-product approvals return without writing, so an existing content
    /// proposal is left for its own promote. A product kind whose pending
    /// gate is the only step in the run is the same case: `decision` is also
    /// the content-document kind used by drift fixtures, and that gate has
    /// no separate draft to read.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the separate draft has no proposal
    /// evidence and [`EngineError::Store`] when staging fails.
    /// Build the product revision a gate proposes, without writing anything.
    /// `Ok(None)` when the record is not a product kind or no draft exists.
    pub(super) fn product_gate_revision(
        &self,
        store: &dyn Store,
        step: &Step,
    ) -> Result<Option<Revision>, EngineError> {
        let record = store.get_record(&step.record_id)?;
        if !is_product_kind(&record.kind) {
            return Ok(None);
        }
        let steps = store.list_steps_for_record(&record.id)?;
        let draft = steps.iter().find(|candidate| {
            candidate.id != step.id && candidate.run_id == step.run_id && candidate.flow_index == 0
        });
        let Some(draft) = draft else {
            return Ok(None);
        };
        let Some(evidence) = evidence_text(draft) else {
            return Err(err(
                "bad_evidence",
                "The draft has no proposal evidence.",
                "Submit the body and fields as JSON evidence.",
            ));
        };
        let (body, mut fields) = product::proposal_parts(&record, Some(&evidence));
        if let Some(fields) = fields.as_object_mut() {
            fields.remove("links");
        }
        if record.kind == "decision" {
            if let Some(map) = fields.as_object_mut() {
                map.insert("status".to_string(), Value::String("accepted".into()));
            }
        }
        let author = Self::submitter_of(draft).unwrap_or_else(|| "owner".to_string());
        if author != "owner" {
            Self::inherit_product_tags(store, &record.id, &mut fields)?;
        }
        let digest = content_digest(&body, &fields);
        let links = proposed_links(&evidence)?.unwrap_or_else(|| {
            serde_json::from_str(&record.links_json).unwrap_or_else(|_| Value::Array(Vec::new()))
        });
        self.validate_overrides(
            &record.kind,
            &crate::engine::pm::parse_links(&links.to_string()),
        )?;
        Self::validate_document_links(store, &record, &links)?;
        Ok(Some(Revision {
            doc_id: record.id.clone(),
            revision_id: self.uid("rev"),
            digest,
            kind: record.kind,
            body,
            fields,
            links,
            author,
            created_at: self.now(),
        }))
    }

    fn inherit_product_tags(
        store: &dyn Store,
        id: &str,
        fields: &mut Value,
    ) -> Result<(), EngineError> {
        let Some(fields) = fields.as_object_mut() else {
            return Ok(());
        };
        fields.remove("tags");
        if let Some(pointer) = store.document_pointer(id)? {
            let approved = store.read_approved_revision(id, &pointer.revision_id)?;
            if let Some(tags) = approved.fields.get("tags") {
                fields.insert("tags".into(), tags.clone());
            }
        }
        Ok(())
    }

    /// Approve time. A revision captured when the gate opened is the one that
    /// gets approved: it is reused, not rebuilt. Without a capture (the build
    /// at open was refused), the revision is built and bound now, as before.
    pub(super) fn stage_product_revision(
        &self,
        store: &dyn Store,
        approval_id: &str,
        step: &Step,
    ) -> Result<(), EngineError> {
        let mut record = store.get_record(&step.record_id)?;
        if !is_product_kind(&record.kind) {
            return Ok(());
        }
        let revision = if let Some(captured) = store.staged_proposal(approval_id)? {
            captured
        } else {
            let Some(built) = self.product_gate_revision(store, step)? else {
                return Ok(());
            };
            store.stage_content_proposal(approval_id, ADAPTER, &built)?;
            built
        };
        Self::validate_document_links(store, &record, &revision.links)?;
        let stored_links: Value = serde_json::from_str(&record.links_json).unwrap_or(Value::Null);
        if stored_links != revision.links {
            record.links_json = revision.links.to_string();
        }
        record.fields_json = revision.fields.to_string();
        record.version += 1;
        record.updated_at = self.now();
        store.update_record(&record)?;
        Ok(())
    }

    /// Open time. Capture the proposal the owner will be shown, bound to the
    /// gate. A build refused here is not an error now: the approve path
    /// reports it as it always did.
    pub(super) fn capture_product_gate(
        &self,
        store: &dyn Store,
        approval_id: &str,
        step: &Step,
    ) -> Result<(), EngineError> {
        match self.product_gate_revision(store, step) {
            Ok(Some(revision)) => {
                store.stage_content_proposal(approval_id, ADAPTER, &revision)?;
                Ok(())
            }
            Ok(None) | Err(_) => Ok(()),
        }
    }

    /// Mark the decision named by `supersedes` as superseded.
    ///
    /// The failpoint sits after the current pointer write and before this
    /// write, and only when `supersedes` names another record. An epic
    /// citation is left unchanged. A decision with no `supersedes` returns
    /// before the failpoint.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the cited decision is missing and
    /// [`EngineError::Store`] when the store read or write fails.
    pub(super) fn supersede_replaced_decision(
        &self,
        store: &dyn Store,
        approval_id: &str,
    ) -> Result<(), EngineError> {
        let approval = store.get_approval(approval_id)?;
        let step = store.get_step(&approval.step_id)?;
        let record = store.get_record(&step.record_id)?;
        if record.kind != "decision" {
            return Ok(());
        }
        let fields: Value = serde_json::from_str(&record.fields_json).unwrap_or(Value::Null);
        let Some(target_id) = fields
            .get("supersedes")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            return Ok(());
        };
        if target_id == record.id {
            return Ok(());
        }
        crate::failpoint!("decision_supersede_mid");
        let mut target = match store.get_record(target_id) {
            Ok(row) => row,
            Err(StoreError::NotFound(_)) => {
                return Err(err(
                    "reference_missing",
                    &format!("supersedes '{target_id}' does not name an existing record."),
                    "Cite an existing decision.",
                ));
            }
            Err(error) => return Err(EngineError::Store(error)),
        };
        if target.kind != "decision" {
            return Ok(());
        }
        let mut target_fields: Value =
            serde_json::from_str(&target.fields_json).unwrap_or_else(|_| object());
        if !target_fields.is_object() {
            target_fields = object();
        }
        if let Some(map) = target_fields.as_object_mut() {
            map.insert("status".to_string(), Value::String("superseded".into()));
        }
        target.fields_json = target_fields.to_string();
        target.status = "superseded".into();
        target.version += 1;
        target.updated_at = self.now();
        store.update_record(&target)?;
        Ok(())
    }

    fn propose_inner(&self, store: &dyn Store, draft: &Draft) -> Result<CallResult, EngineError> {
        self.require_writer(store, draft)?;
        if let Some(stored) = Self::check_idem(store, &draft.key)? {
            return Ok(stored);
        }
        let existing = Self::load_target(store, draft)?;
        if existing.is_some() && draft.domains.is_some() {
            return Err(err(
                "invalid_domains",
                "A document revision cannot change domain memberships.",
                "Supply domains when filing a new document.",
            ));
        }
        if matches!(draft.kind.as_str(), "goal" | "memory") {
            if let Some(session_id) = &draft.session_id {
                let session = self.session(store, session_id)?;
                let domains = match &existing {
                    Some(record) => self.item_domains(record).to_vec(),
                    None => self.record_domains(draft.domains.as_ref())?,
                };
                self.require_held_domains(store, session_id, &domains)?;
                Self::check_submit_grants(&self.config, &domains, &session.role, &draft.kind)?;
            }
        }
        if let Some(record) = &existing {
            if draft.session_id.is_some() {
                self.require_item_grants(record, Some("write"), Some(&draft.kind))?;
                Self::require_object_fields(&draft.fields)?;
                Self::limit_bytes(
                    &draft.evidence,
                    self.config.limits.max_text_bytes,
                    "evidence",
                )?;
            }
        }
        let guard_record = existing.clone().unwrap_or_else(|| {
            open_record(
                &self.config.project,
                "pending",
                &draft.kind,
                &draft.fields,
                &self.now(),
            )
        });
        let links = proposed_links(&draft.evidence)?;
        if let Some(links) = &links {
            self.validate_overrides(
                &draft.kind,
                &crate::engine::pm::parse_links(&links.to_string()),
            )?;
        }
        self.run_product_guards(store, &guard_record, &draft.evidence)?;
        let id = self.write_target(store, draft, existing, links.as_ref())?;
        let started = self.start_run_inner(store, &id, WORKFLOW, &format!("{}:run", draft.key))?;
        if draft.enter_review {
            self.mark_owner_draft(store, &id, &draft.evidence, &started)?;
        }
        let mut result = started;
        if let Some(map) = result.as_object_mut() {
            map.insert("kind".to_string(), Value::String(draft.kind.clone()));
        }
        self.log_event(
            store,
            &self.config.project,
            Some(&id),
            None,
            draft.session_id.as_deref(),
            "propose_document",
            Some(&draft.key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    fn require_writer(&self, store: &dyn Store, draft: &Draft) -> Result<(), EngineError> {
        let Some(session_id) = draft.session_id.as_deref() else {
            return Ok(());
        };
        let session = self.session(store, session_id)?;
        let allowed = self.can_write_product(&session.role, &draft.kind);
        if allowed {
            Ok(())
        } else {
            Err(err(
                "kind_not_writable",
                &format!(
                    "Role '{}' cannot write a {} document.",
                    session.role, draft.kind
                ),
                "Use a role whose writes list includes this kind.",
            ))
        }
    }

    fn load_target(store: &dyn Store, draft: &Draft) -> Result<Option<Record>, EngineError> {
        let Some(id) = draft.record_id.as_deref() else {
            return Ok(None);
        };
        let rec = match store.get_record(id) {
            Ok(row) => row,
            Err(StoreError::NotFound(_)) => {
                return Err(err(
                    "not_found",
                    "No such document.",
                    "Check the document id.",
                ));
            }
            Err(error) => return Err(EngineError::Store(error)),
        };
        if rec.kind != draft.kind {
            return Err(err(
                "bad_fields",
                &format!(
                    "Record '{}' is a {}, not a {}.",
                    rec.id, rec.kind, draft.kind
                ),
                "Propose against the record's own kind.",
            ));
        }
        if let Some(rule) = product::decision_edit_block(&rec) {
            return Err(err(
                "decision_immutable",
                rule,
                "File a new decision whose supersedes field names this one.",
            ));
        }
        if let Some(run_id) = rec.run_id.as_deref() {
            if let Ok(run) = store.get_run(run_id) {
                if run.state == "running" || run.state == "held" {
                    return Err(err(
                        "document_busy",
                        "This document already has a run in progress.",
                        "Wait until the current run is approved or withdrawn.",
                    ));
                }
            }
        }
        Ok(Some(rec))
    }

    fn bind_links(store: &dyn Store, rec: &mut Record, links: &Value) -> Result<(), EngineError> {
        Self::validate_document_links(store, rec, links)?;
        rec.links_json = links.to_string();
        Ok(())
    }

    fn validate_document_links(
        store: &dyn Store,
        rec: &Record,
        links: &Value,
    ) -> Result<(), EngineError> {
        let parsed = crate::engine::pm::parse_links(&links.to_string());
        let refused = |failure: crate::engine::pm::PmFailure| {
            EngineError::Tool(super::ToolError {
                code: failure.code,
                rule: failure.rule,
                next: failure.next,
                key: failure.key,
            })
        };
        crate::engine::pm::reject_related_shape(store, &rec.id, &parsed).map_err(refused)?;
        crate::engine::pm::validate_links(store, &rec.kind, &parsed).map_err(refused)?;
        Ok(())
    }

    fn write_target(
        &self,
        store: &dyn Store,
        draft: &Draft,
        existing: Option<Record>,
        links: Option<&Value>,
    ) -> Result<String, EngineError> {
        let Some(mut rec) = existing else {
            let id = format!("{}#{}", self.config.project, self.uid("rec"));
            let mut rec = open_record(
                &self.config.project,
                &id,
                &draft.kind,
                &draft.fields,
                &self.now(),
            );
            rec.domains = self.record_domains(draft.domains.as_ref())?;
            if let Some(links) = links {
                Self::bind_links(store, &mut rec, links)?;
            }
            store.create_record(&rec)?;
            let parsed = crate::engine::pm::parse_links(&rec.links_json);
            Self::refuse_dependency_cycle(store, &parsed)?;
            return Ok(id);
        };
        let links = if let Some(links) = links {
            Some(links.to_string())
        } else if crate::engine::pm::parse_links(&rec.links_json)
            .iter()
            .any(is_override)
        {
            // A previously failed proposal may have left unapproved links
            // on the record. Use only its approved links as the new base.
            Some(match store.document_pointer(&rec.id)? {
                Some(pointer) => store
                    .read_approved_revision(&rec.id, &pointer.revision_id)?
                    .links
                    .to_string(),
                None => "[]".into(),
            })
        } else {
            None
        };
        let update_fields = !fields_locked(store, &rec)?;
        if update_fields || links.is_some() {
            if update_fields {
                rec.fields_json = draft.fields.to_string();
            }
            if let Some(links) = links {
                let value: Value = serde_json::from_str(&links).unwrap_or(Value::Null);
                Self::bind_links(store, &mut rec, &value)?;
            }
            rec.version += 1;
            rec.updated_at = self.now();
            store.update_record(&rec)?;
            let parsed = crate::engine::pm::parse_links(&rec.links_json);
            Self::refuse_dependency_cycle(store, &parsed)?;
        }
        Ok(rec.id)
    }

    fn mark_owner_draft(
        &self,
        store: &dyn Store,
        record_id: &str,
        evidence: &str,
        started: &Value,
    ) -> Result<(), EngineError> {
        let Some(step_id) = started.get("step_id").and_then(Value::as_str) else {
            return Err(err(
                "empty_flow",
                "product-change did not create a draft step.",
                "Check the workflow file.",
            ));
        };
        let mut step = store.get_step(step_id)?;
        step.state = "verifying".into();
        step.commit_sha = Some("owner-draft".into());
        step.payload_json =
            Some(serde_json::json!({ "evidence": evidence, "submitter": "owner" }).to_string());
        store.update_step(&step)?;
        let mut rec = store.get_record(record_id)?;
        if rec.frozen_digest.is_none() {
            let digest = super::compute_bar_digest(&rec);
            rec.frozen_digest = Some(digest);
            rec.version += 1;
            rec.updated_at = self.now();
            store.update_record(&rec)?;
        }
        Ok(())
    }

    fn run_product_guards(
        &self,
        store: &dyn Store,
        record: &Record,
        evidence: &str,
    ) -> Result<(), EngineError> {
        for name in product::PRODUCT_GUARDS {
            let ctx = crate::engine::guards::GuardCtx {
                record: Some(record),
                evidence: Some(evidence),
                ..crate::engine::guards::GuardCtx::empty(store, &self.config.project)
            };
            if let Err(failure) = crate::engine::guards::evaluate(name, &ctx) {
                return Err(err(&failure.code, &failure.rule, &failure.next));
            }
        }
        Ok(())
    }

    /// Replace raw memory fields and links with their approved counterparts.
    ///
    /// # Errors
    ///
    /// Returns a store error on lookup or integrity failure.
    pub fn project_memory(
        store: &dyn Store,
        record: &mut Record,
    ) -> Result<Option<String>, StoreError> {
        record.hold_json = None;
        // The workflow bar may have been frozen from an unpublished title.
        // Public document digests come from the approved revision pointer.
        record.frozen_digest = None;
        record.fields_json = "{}".into();
        record.links_json = "[]".into();
        let Some(pointer) = store.document_pointer(&record.id)? else {
            return Ok(None);
        };
        let revision = store.read_approved_revision(&record.id, &pointer.revision_id)?;
        revision.verify_digest(&pointer.digest)?;
        record.fields_json = revision.fields.to_string();
        record.links_json = revision.links.to_string();
        Ok(Some(revision.body))
    }

    fn product_record(&self, id: &str) -> Result<Record, EngineError> {
        match self.store.get_record(id) {
            Ok(rec) if is_product_kind(&rec.kind) => Ok(rec),
            Ok(_) => Err(err(
                "not_product_kind",
                "That record is not a product document.",
                "Read a vision, persona, design, experience, decision, goal, or memory.",
            )),
            Err(StoreError::NotFound(_)) => Err(err(
                "not_found",
                "No such document.",
                "Check the document id.",
            )),
            Err(error) => Err(EngineError::Store(error)),
        }
    }

    fn document_view(&self, rec: &Record) -> Result<DocumentView, EngineError> {
        let record_fields: Value = serde_json::from_str(&rec.fields_json).unwrap_or(Value::Null);
        let pointer = self.store.document_pointer(&rec.id)?;
        let published = match &pointer {
            Some(current) => self.store.published_digest(&rec.id, &current.revision_id)?,
            None => None,
        };
        let run_state = rec
            .run_id
            .as_deref()
            .and_then(|run_id| self.store.get_run(run_id).ok().map(|run| run.state));
        let status = product::document_status(
            &rec.kind,
            &rec.status,
            &record_fields,
            pointer.is_some(),
            published.as_deref(),
            pointer.as_ref().map(|current| current.digest.as_str()),
            run_state.as_deref(),
        );
        let (body, fields) = if let Some(current) = &pointer {
            if rec.kind == "memory" {
                let revision = self
                    .store
                    .read_approved_revision(&rec.id, &current.revision_id)?;
                revision.verify_digest(&current.digest)?;
                (revision.body, revision.fields)
            } else {
                mirrored_parts(self.store.as_ref(), &rec.id, &current.revision_id)?
                    .unwrap_or_else(|| (String::new(), record_fields.clone()))
            }
        } else if rec.kind == "memory" {
            (String::new(), Value::Null)
        } else {
            let evidence = draft_evidence(self.store.as_ref(), rec)?;
            product::proposal_parts(rec, evidence.as_deref())
        };
        let title = document_title(&fields);
        Ok(DocumentView {
            status,
            revision_id: pointer.as_ref().map(|current| current.revision_id.clone()),
            digest: pointer.map(|current| current.digest),
            body,
            fields,
            title,
        })
    }
}

struct DocumentView {
    status: &'static str,
    revision_id: Option<String>,
    digest: Option<String>,
    body: String,
    fields: Value,
    title: String,
}

fn open_record(project: &str, id: &str, kind: &str, fields: &Value, now: &str) -> Record {
    Record {
        id: id.to_string(),
        project: project.to_string(),
        kind: kind.to_string(),
        status: "open".into(),
        fields_json: fields.to_string(),
        links_json: "[]".into(),
        team: None,
        workflow: None,
        run_id: None,
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: now.to_string(),
        updated_at: now.to_string(),
        domains: Vec::new(),
    }
}

fn fields_locked(store: &dyn Store, rec: &Record) -> Result<bool, EngineError> {
    if rec.status == "approved" || rec.status == "done" {
        return Ok(true);
    }
    Ok(store.document_pointer(&rec.id)?.is_some())
}

fn evidence_text(step: &Step) -> Option<String> {
    let payload = step.payload_json.as_deref()?;
    let value: Value = serde_json::from_str(payload).ok()?;
    value
        .get("evidence")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn draft_evidence(store: &dyn Store, rec: &Record) -> Result<Option<String>, StoreError> {
    let run_id = rec.run_id.as_deref();
    let steps = store.list_steps_for_record(&rec.id)?;
    Ok(steps
        .iter()
        .find(|step| run_id.is_some_and(|id| step.run_id == id) && step.flow_index == 0)
        .and_then(evidence_text))
}

fn mirrored_parts(
    store: &dyn Store,
    doc_id: &str,
    revision_id: &str,
) -> Result<Option<(String, Value)>, StoreError> {
    let revisions = store.list_mirrored_revisions(doc_id)?;
    Ok(revisions
        .into_iter()
        .find(|rev| rev.revision_id == revision_id)
        .map(|rev| (rev.body, rev.fields)))
}

fn is_override(link: &crate::engine::pm::LinkItem) -> bool {
    matches!(link, crate::engine::pm::LinkItem::Typed { link_type, .. } if link_type == "overrides")
}

fn proposed_links(evidence: &str) -> Result<Option<Value>, EngineError> {
    let Ok(mut proposal) = serde_json::from_str::<Value>(evidence) else {
        return Ok(None);
    };
    let Some(proposal) = proposal.as_object_mut() else {
        return Ok(None);
    };
    let top_level = proposal.remove("links");
    let nested = proposal
        .get_mut("fields")
        .and_then(Value::as_object_mut)
        .and_then(|fields| fields.remove("links"));
    if top_level.is_some() && nested.is_some() {
        return Err(err(
            "bad_fields",
            "The proposal supplies links twice.",
            "Send links in one place.",
        ));
    }
    let Some(links) = top_level.or(nested) else {
        return Ok(None);
    };
    let items = links.as_array().ok_or_else(|| {
        err(
            "bad_fields",
            "Document links must be an array.",
            "Send typed links to existing records.",
        )
    })?;
    for (index, item) in items.iter().enumerate() {
        let link_type = item.get("type").and_then(Value::as_str);
        let target = item.get("target").and_then(Value::as_str);
        if !matches!(link_type, Some("overrides" | "related_to"))
            || target.is_none_or(|id| id.trim().is_empty())
            || item.get("new").is_some()
        {
            return Err(err(
                "invalid_override",
                &format!(
                    "links[{index}] must be an overrides or related_to link to an existing record."
                ),
                "Send a typed link to an existing record.",
            ));
        }
    }
    Ok(Some(links))
}

fn document_title(fields: &Value) -> String {
    for key in ["title", "name", "statement"] {
        if let Some(text) = fields.get(key).and_then(Value::as_str) {
            if !text.is_empty() {
                return text.to_string();
            }
        }
    }
    String::new()
}

fn revision_text(rev: &Revision) -> String {
    let fields = serde_json::to_string(&rev.fields).unwrap_or_else(|_| "{}".to_string());
    let mut text = rev.body.clone();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&fields);
    text.push('\n');
    text
}

fn object() -> Value {
    Value::Object(Map::new())
}

pub(super) fn sanitize_value(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(super::sanitize_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(sanitize_value).collect()),
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, child) in map {
                out.insert(super::sanitize_text(key), sanitize_value(child));
            }
            Value::Object(out)
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
    }
}
