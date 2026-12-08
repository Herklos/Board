//! Deterministic product context from the approved mirror.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use crate::config::daemon::Inheritance;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::{compute_bar_digest, err, err_key, CallResult, Engine, EngineError};
use crate::engine::pm::{parse_links, LinkItem};
use crate::store::content::Revision;
use crate::store::{Record, Store, StoreError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Priority {
    Linked,
    AlwaysOn,
    Persona,
    Decision,
    Memory,
}

#[derive(Serialize)]
struct Extract {
    doc_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_project: Option<String>,
    kind: String,
    revision_id: String,
    revision_digest: String,
    section: String,
    digest: String,
    priority: Priority,
    tokens: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
}

#[derive(Serialize)]
struct Selection {
    budget_tokens: usize,
    used_tokens: usize,
    extracts: Vec<Extract>,
    dropped: Vec<Extract>,
    drifted: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<SourceWarning>,
}

impl Selection {
    fn new(budget_tokens: usize) -> Self {
        Self {
            budget_tokens,
            used_tokens: 0,
            extracts: Vec::new(),
            dropped: Vec::new(),
            drifted: Vec::new(),
            warnings: Vec::new(),
        }
    }

    fn add_revision(&mut self, priority: Priority, revision: &Revision, source: Option<&str>) {
        if priority != Priority::AlwaysOn {
            for (index, section) in body_sections(&revision.body).enumerate() {
                self.add_extract(
                    priority,
                    revision,
                    source,
                    &format!("body/{}", index + 1),
                    section,
                );
            }
        }
        if let Some(fields) = revision.fields.as_object() {
            for (key, value) in fields {
                if priority == Priority::AlwaysOn
                    && !matches!(key.as_str(), "principles" | "non_goals")
                {
                    continue;
                }
                if matches!(key.as_str(), "status" | "tags" | "cites" | "personas") {
                    continue;
                }
                match value {
                    Value::String(text) => self.add_extract(priority, revision, source, key, text),
                    Value::Null => {}
                    Value::Array(values) if values.is_empty() => {}
                    Value::Object(values) if values.is_empty() => {}
                    other @ (Value::Bool(_)
                    | Value::Number(_)
                    | Value::Array(_)
                    | Value::Object(_)) => {
                        self.add_extract(priority, revision, source, key, &other.to_string());
                    }
                }
            }
        }
    }

    fn add_extract(
        &mut self,
        priority: Priority,
        revision: &Revision,
        source: Option<&str>,
        section: &str,
        text: &str,
    ) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let tokens = text.len().div_ceil(4);
        let fits = tokens <= self.budget_tokens - self.used_tokens;
        let entry = Extract {
            doc_id: revision.doc_id.clone(),
            source_project: source.map(str::to_owned),
            kind: revision.kind.clone(),
            revision_id: revision.revision_id.clone(),
            revision_digest: revision.digest.clone(),
            section: section.to_string(),
            digest: hex::encode(Sha256::digest(text.as_bytes())),
            priority,
            tokens,
            text: fits.then(|| text.to_string()),
            reason: (!fits).then_some("budget"),
        };
        if fits {
            self.used_tokens += tokens;
            self.extracts.push(entry);
        } else {
            self.dropped.push(entry);
        }
    }
}

#[derive(Serialize)]
struct SourceWarning {
    source_project: String,
    code: &'static str,
}

pub(super) struct InheritedSource {
    rule: Inheritance,
    store: Option<Arc<dyn Store>>,
}

impl InheritedSource {
    fn accepts(&self, doc: &Record) -> bool {
        doc.kind != "memory" && doc.project == self.rule.from && self.rule.kinds.contains(&doc.kind)
    }

    fn read_approved(&self, store: &dyn Store) -> Result<Vec<(Record, Revision)>, StoreError> {
        let mut revisions = Vec::new();
        for doc in store.list_records_page(&self.rule.from, None, None)? {
            if !self.accepts(&doc)
                || doc.status == "superseded"
                || store.document_drifted(&doc.id)?
            {
                continue;
            }
            if let Some(pointer) = store.document_pointer(&doc.id)? {
                let revision = store.read_approved_revision(&doc.id, &pointer.revision_id)?;
                if revision.verify_digest(&pointer.digest).is_ok() {
                    revisions.push((doc, revision));
                }
            }
        }
        Ok(revisions)
    }
}

impl Engine {
    /// Attach explicit sources using the daemon's hosted store registry.
    pub fn configure_inheritance(
        &mut self,
        rules: &[Inheritance],
        stores: &BTreeMap<String, Arc<dyn Store>>,
    ) {
        self.inherited_sources = rules
            .iter()
            .map(|rule| InheritedSource {
                rule: rule.clone(),
                store: stores.get(&rule.from).cloned(),
            })
            .collect();
    }

    pub(super) fn inherited_target(&self, id: &str) -> Option<Record> {
        self.inherited_sources.iter().find_map(|source| {
            let doc = source.store.as_ref()?.get_record(id).ok()?;
            source.accepts(&doc).then_some(doc)
        })
    }

    pub(super) fn validate_overrides(
        &self,
        kind: &str,
        links: &[LinkItem],
    ) -> Result<(), EngineError> {
        for target in targets(links, &["overrides"]) {
            let valid = kind != "memory"
                && crate::product::is_product_kind(kind)
                && self.inherited_target(target).is_some();
            if !valid {
                return Err(err("invalid_override", "An overrides link requires a product document in a configured source and kind.", "Use an inherited document id."));
            }
        }
        Ok(())
    }

    /// Preview live canon for an epic or unclaimed task and frozen canon for a claimed task.
    ///
    /// # Errors
    ///
    /// Returns a tool error for a missing item or unsupported kind, and a
    /// store error for failures reading the approved mirror.
    pub fn canon_preview(&self, id: &str) -> Result<CallResult, EngineError> {
        self.run_tx(|store| {
            let item = match store.get_record(id) {
                Ok(item) if item.project == self.config.project => item,
                Ok(_) | Err(StoreError::NotFound(_)) => {
                    return Err(err(
                        "not_found",
                        "No such item in this project.",
                        "Check the item id and project.",
                    ));
                }
                Err(error) => return Err(error.into()),
            };
            let frozen = item.kind == "task" && item.frozen_digest.is_some();
            let selection = match (item.kind.as_str(), frozen) {
                ("task", true) => frozen_canon(store, &item)?
                    .unwrap_or_else(|| json!(Selection::new(self.config.canon.budget_tokens))),
                ("task" | "epic", false) => self.select_canon(store, &item)?,
                _ => {
                    return Err(err(
                        "not_canon_item",
                        "Canon preview takes a task or epic.",
                        "Send the id of a task or epic.",
                    ))
                }
            };
            Ok(json!({"record_id": id, "frozen": frozen, "canon": selection}))
        })
    }

    pub(super) fn select_canon(
        &self,
        store: &dyn Store,
        item: &Record,
    ) -> Result<Value, EngineError> {
        let fields: Value = serde_json::from_str(&item.fields_json).map_err(StoreError::Json)?;
        let links = parse_links(&item.links_json);
        let mut epics = Vec::new();
        let mut epic_fields = Vec::new();
        if item.kind == "epic" {
            epics.push(item.id.clone());
        } else {
            for id in targets(&links, &["part_of"]) {
                match store.get_record(id) {
                    Ok(epic) if epic.kind == "epic" && epic.project == item.project => {
                        epics.push(epic.id);
                        epic_fields.push(
                            serde_json::from_str::<Value>(&epic.fields_json)
                                .map_err(StoreError::Json)?,
                        );
                    }
                    Ok(_) | Err(StoreError::NotFound(_)) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        let context = Context {
            item,
            fields: &fields,
            links: &links,
            epics: &epics,
            epic_fields: &epic_fields,
        };
        let mut records = store.list_records_page(&item.project, None, None)?;
        records
            .retain(|doc| crate::product::is_product_kind(&doc.kind) && doc.status != "superseded");
        records.sort_by(|a, b| a.id.cmp(&b.id));
        let mut candidates = Vec::new();
        let mut selection = Selection::new(self.config.canon.budget_tokens);
        let mut overrides = BTreeSet::new();
        let mut local_overrides = Vec::new();
        for doc in records {
            if doc.kind == "memory"
                && !crate::config::domains::session_may_claim(
                    self.item_domains(item),
                    self.item_domains(&doc),
                )
            {
                continue;
            }
            let Some(pointer) = store.document_pointer(&doc.id)? else {
                continue;
            };
            let revision = store.read_approved_revision(&doc.id, &pointer.revision_id)?;
            revision.verify_digest(&pointer.digest)?;
            let priority = context.priority(&doc, &revision, self.config.canon.vision_always_on);
            let revision_links = parse_links(&revision.links.to_string());
            let targets: Vec<_> = targets(&revision_links, &["overrides"])
                .map(str::to_owned)
                .collect();
            if priority.is_none() && targets.is_empty() {
                continue;
            }
            if store.document_drifted(&doc.id)? {
                if priority.is_some() {
                    selection.drifted.push(doc.id);
                }
                continue;
            }
            overrides.extend(targets.iter().cloned());
            if let Some(priority) = priority {
                candidates.push((priority, revision, None));
            } else if !targets.is_empty() {
                local_overrides.push((revision, targets));
            }
        }
        let inherited_priorities =
            self.inherited_candidates(&context, &mut selection, &overrides, &mut candidates);
        for (revision, targets) in local_overrides {
            if let Some(priority) = targets
                .iter()
                .filter_map(|target| inherited_priorities.get(target))
                .min()
            {
                candidates.push((*priority, revision, None));
            }
        }
        candidates.sort_by(|a, b| (&a.0, &a.1.doc_id, a.2).cmp(&(&b.0, &b.1.doc_id, b.2)));
        for (priority, revision, source) in candidates {
            selection.add_revision(priority, &revision, source);
        }
        Ok(json!(selection))
    }
    fn inherited_candidates<'a>(
        &'a self,
        context: &Context<'_>,
        selection: &mut Selection,
        overrides: &BTreeSet<String>,
        candidates: &mut Vec<(Priority, Revision, Option<&'a str>)>,
    ) -> BTreeMap<String, Priority> {
        let mut overridden = BTreeMap::new();
        for source in &self.inherited_sources {
            let project = &source.rule.from;
            let revisions = match &source.store {
                Some(store) => source
                    .read_approved(store.as_ref())
                    .map_err(|_error| "source_unreadable"),
                None => Err("source_unavailable"),
            };
            let revisions = match revisions {
                Ok(revisions) => revisions,
                Err(code) => {
                    selection.warnings.push(SourceWarning {
                        source_project: project.clone(),
                        code,
                    });
                    continue;
                }
            };
            for (doc, revision) in revisions {
                if let Some(priority) =
                    context.priority(&doc, &revision, self.config.canon.vision_always_on)
                {
                    if overrides.contains(&doc.id) {
                        overridden.insert(doc.id, priority);
                    } else {
                        candidates.push((priority, revision, Some(project)));
                    }
                }
            }
        }
        overridden
    }
}

struct Context<'a> {
    item: &'a Record,
    fields: &'a Value,
    links: &'a [LinkItem],
    epics: &'a [String],
    epic_fields: &'a [Value],
}

impl Context<'_> {
    fn priority(&self, doc: &Record, revision: &Revision, always_on: bool) -> Option<Priority> {
        let kind = doc.kind.as_str();
        let fields = &revision.fields;
        if kind == "memory" {
            return Some(Priority::Memory);
        }
        if kind == "decision"
            && crate::product::mapped_decision_status(&doc.status, fields) != "accepted"
        {
            return None;
        }
        let doc_links = parse_links(&revision.links.to_string());
        if targets(self.links, &["informs", "part_of"]).any(|target| target == doc.id)
            || targets(&doc_links, &["informs"]).any(|target| target == self.item.id)
        {
            return Some(Priority::Linked);
        }
        if kind == "vision" && always_on {
            return Some(Priority::AlwaysOn);
        }
        if kind == "persona"
            && strings(self.fields, "personas").any(|name| {
                name == doc.id || fields.get("name").and_then(Value::as_str) == Some(name)
            })
        {
            return Some(Priority::Persona);
        }
        if kind != "decision" {
            return None;
        }
        let related_epic = strings(fields, "cites")
            .chain(targets(&doc_links, &["informs"]))
            .chain(fields.get("supersedes").and_then(Value::as_str))
            .any(|id| self.epics.iter().any(|epic| epic == id));
        let decision_tags: BTreeSet<_> = strings(fields, "tags")
            .map(crate::engine::pm::normalize_tag_text)
            .filter(|tag| !tag.is_empty())
            .collect();
        let related_tag = std::iter::once(self.fields)
            .chain(self.epic_fields)
            .flat_map(|item| strings(item, "tags"))
            .map(crate::engine::pm::normalize_tag_text)
            .any(|tag| decision_tags.contains(&tag));
        (related_epic || related_tag).then_some(Priority::Decision)
    }
}

fn strings<'a>(fields: &'a Value, key: &str) -> impl Iterator<Item = &'a str> {
    fields
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn targets<'a>(links: &'a [LinkItem], types: &'a [&str]) -> impl Iterator<Item = &'a str> {
    links.iter().filter_map(|link| match link {
        LinkItem::Typed { link_type, target } if types.contains(&link_type.as_str()) => {
            Some(target.as_str())
        }
        LinkItem::Typed { .. } | LinkItem::Bare(_) => None,
    })
}

/// A preamble and each ATX heading start a section. Ignore headings in fenced code.
fn body_sections(body: &str) -> impl Iterator<Item = &str> {
    let mut bounds = vec![0];
    let mut fence = None;
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let text = line.trim_start_matches(' ');
        if line.len() - text.len() <= 3 {
            let marker = text.chars().next();
            let len = text.chars().take_while(|ch| Some(*ch) == marker).count();
            match fence {
                Some((open, size))
                    if marker == Some(open)
                        && len >= size
                        && text.get(len..).is_some_and(|tail| tail.trim().is_empty()) =>
                {
                    fence = None;
                }
                None if matches!(marker, Some('`' | '~')) && len >= 3 => {
                    fence = marker.map(|ch| (ch, len));
                }
                None if marker == Some('#')
                    && (1..=6).contains(&len)
                    && text.get(len..).is_some_and(|tail| {
                        tail.starts_with([' ', '\t']) || tail.trim().is_empty()
                    })
                    && offset > 0 =>
                {
                    bounds.push(offset);
                }
                Some(_) | None => {}
            }
        }
        offset += line.len();
    }
    bounds.push(body.len());
    let mut start = 0;
    bounds.into_iter().skip(1).filter_map(move |end| {
        let section = body.get(start..end);
        start = end;
        section.filter(|text| !text.trim().is_empty())
    })
}

/// Remove memory excerpts from a canon selection without a domain-scoped reader.
pub fn omit_memory(selection: &mut Value) {
    for key in ["extracts", "dropped"] {
        if let Some(entries) = selection.get_mut(key).and_then(Value::as_array_mut) {
            entries.retain(|entry| entry.get("kind").and_then(Value::as_str) != Some("memory"));
        }
    }
}

pub(super) fn frozen_canon(
    store: &dyn Store,
    record: &Record,
) -> Result<Option<Value>, StoreError> {
    if record.kind != "task" || record.frozen_digest.is_none() {
        return Ok(None);
    }
    store
        .latest_freeze(&record.project, &record.id)?
        .map_or(Ok(None), |event| {
            let mut payload: Value = serde_json::from_str(&event)?;
            Ok(payload
                .as_object_mut()
                .and_then(|object| object.remove("canon")))
        })
}

pub(super) fn inject(result: &mut Value, canon: Option<Value>) {
    if let (Some(canon), Some(object)) = (canon.filter(has_context), result.as_object_mut()) {
        object.insert("canon".into(), canon);
    }
}

fn has_context(canon: &Value) -> bool {
    ["extracts", "dropped", "drifted"].iter().any(|key| {
        canon
            .get(*key)
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
    })
}

pub(super) fn bar_digest(record: &Record, canon: Option<&Value>) -> String {
    let bar = compute_bar_digest(record);
    if let Some(selection) = canon.filter(|selection| has_context(selection)) {
        hex::encode(Sha256::digest(format!("{bar}\0{selection}").as_bytes()))
    } else {
        bar
    }
}

fn canon_link_error() -> EngineError {
    err(
        "bad_links",
        "Task canon links require a typed informs or part_of target.",
        "Send an array of typed links to product documents or part_of links to approved epics.",
    )
}

impl Engine {
    pub(super) fn validate_task_canon_link(
        &self,
        store: &dyn Store,
        project: &str,
        link: &LinkItem,
    ) -> Result<(), EngineError> {
        let LinkItem::Typed { link_type, target } = link else {
            return Err(canon_link_error());
        };
        let target = match store.get_record(target) {
            Ok(record) if record.project == project => record,
            Ok(_) | Err(StoreError::NotFound(_)) => {
                self.inherited_target(target).ok_or_else(canon_link_error)?
            }
            Err(error) => return Err(error.into()),
        };
        let product = crate::product::is_product_kind(&target.kind);
        let accepted = match link_type.as_str() {
            "informs" => product,
            "part_of" => product || (target.kind == "epic" && target.status == "approved"),
            _ => false,
        };
        if !accepted {
            return Err(canon_link_error());
        }
        Ok(())
    }

    pub(super) fn apply_task_context(
        &self,
        store: &dyn Store,
        task: &mut Record,
        given: Option<&Value>,
        links: Option<&Value>,
    ) -> Result<(), EngineError> {
        if given.is_some_and(|fields| !fields.is_object()) {
            return Err(err(
                "bad_fields",
                "Task fields must be an object.",
                "Send the personas and tags in a fields object.",
            ));
        }
        let mut fields: serde_json::Map<String, Value> =
            serde_json::from_str(&task.fields_json).map_err(StoreError::Json)?;
        for key in ["personas", "tags"] {
            if let Some(value) = given.and_then(|fields| fields.get(key)) {
                if key == "tags" {
                    let tags = crate::engine::pm::normalize_tags(value).map_err(|failure| {
                        err_key(
                            &failure.code,
                            &failure.rule,
                            &failure.next,
                            failure.key.as_deref(),
                        )
                    })?;
                    fields.insert(key.into(), json!(tags));
                    continue;
                }
                if !value
                    .as_array()
                    .is_some_and(|values| values.iter().all(Value::is_string))
                {
                    return Err(err(
                        "bad_fields",
                        &format!("{key} must be an array of strings."),
                        "Send names or ids for personas and names for tags.",
                    ));
                }
                fields.insert(key.into(), value.clone());
            }
        }
        task.fields_json = json!(fields).to_string();
        if let Some(links) = links {
            let values = links.as_array().ok_or_else(canon_link_error)?;
            let parsed = parse_links(&links.to_string());
            if parsed.len() != values.len() {
                return Err(canon_link_error());
            }
            let mut current: Vec<Value> =
                serde_json::from_str(&task.links_json).map_err(StoreError::Json)?;
            for (link, raw) in parsed.iter().zip(values) {
                self.validate_task_canon_link(store, &task.project, link)?;
                if !current.contains(raw) {
                    current.push(raw.clone());
                }
            }
            task.links_json = json!(current).to_string();
        }
        Ok(())
    }
}
