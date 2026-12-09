//! Project-management kinds, typed links, and the checks the guards call.
//!
//! `phase` is an input name for the stored kind `roadmap_phase`. Link
//! vocabulary is enforced for the new kinds and for object-shaped links on a
//! phase. A legacy bare-id array is left alone.

use serde_json::{json, Map, Value};

use crate::store::content::Revision;
use crate::store::{Record, RecordFilter, Store, StoreError};

/// Kinds introduced for project management. `roadmap_phase` stays as it is.
pub const NEW_KINDS: &[&str] = &["epic", "release", "milestone", "risk", "idea"];

/// Stored kind for a phase. Input `phase` normalizes to this.
pub const PHASE_KIND: &str = "roadmap_phase";

/// A refused project-management check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PmFailure {
    /// Stable engine code.
    pub code: String,
    /// The rule the caller shows.
    pub rule: String,
    /// What the caller should do next.
    pub next: String,
    /// Offending value, when the code names one (`invalid_tag`).
    pub key: Option<String>,
}

impl PmFailure {
    fn new(code: &str, rule: impl Into<String>, next: &str) -> Self {
        PmFailure {
            code: code.to_string(),
            rule: rule.into(),
            next: next.to_string(),
            key: None,
        }
    }
}

/// `phase` becomes [`PHASE_KIND`]. Every other kind is unchanged.
#[must_use]
pub fn normalize_kind(kind: &str) -> String {
    if kind == "phase" {
        PHASE_KIND.to_string()
    } else {
        kind.to_string()
    }
}

/// True for epic, release, milestone, risk, and idea.
#[must_use]
pub fn is_new_pm_kind(kind: &str) -> bool {
    NEW_KINDS.contains(&kind)
}

/// True for a phase or one of the new kinds. These records can be staged.
#[must_use]
pub fn is_pm_content_kind(kind: &str) -> bool {
    kind == PHASE_KIND || is_new_pm_kind(kind)
}

/// True when `applies_to` names `kind`.
///
/// A value with no comma matches one kind exactly, so existing workflow files
/// keep their meaning. A comma-separated list matches any trimmed item.
/// `phase` is read as [`PHASE_KIND`].
#[must_use]
pub fn kind_covered(applies_to: &str, kind: &str) -> bool {
    let kind = if kind == "phase" { PHASE_KIND } else { kind };
    if applies_to.contains(',') {
        applies_to.split(',').any(|item| item.trim() == kind)
    } else {
        applies_to == kind
    }
}

/// Fields synthesized from `hboard file`'s title and criterion.
#[must_use]
pub fn fields_for_file(kind: &str, title: &str, criterion: &str) -> Value {
    match normalize_kind(kind).as_str() {
        "epic" => json!({
            "goal": title,
            "scope_in": title,
            "scope_out": "",
            "acceptance": criterion,
            "size": "M",
            "phase": ""
        }),
        "release" => json!({
            "version": title,
            "target_date": criterion,
            "state": "planned",
            "notes_ref": "",
            "checklist_ref": ""
        }),
        "milestone" => json!({
            "date_or_condition": criterion,
            "owner_note": title
        }),
        "risk" => json!({
            "likelihood": "M",
            "impact": "M",
            "mitigation": criterion
        }),
        "idea" => json!({
            "pitch": criterion,
            "source": title
        }),
        PHASE_KIND => json!({
            "horizon": "now",
            "goal": title,
            "exit_criteria": criterion,
            "order": 0
        }),
        _ => json!({ "title": title, "criterion": criterion }),
    }
}

/// Overlay `given` onto the file mapping, then validate.
///
/// # Errors
///
/// Returns the field code when a required field, type, or enumeration fails.
pub fn merge_file_fields(
    kind: &str,
    title: &str,
    criterion: &str,
    given: Option<&Value>,
) -> Result<Value, PmFailure> {
    let mut fields = fields_for_file(kind, title, criterion);
    if let (Some(base), Some(extra)) = (fields.as_object_mut(), given.and_then(Value::as_object)) {
        for (key, value) in extra {
            base.insert(key.clone(), value.clone());
        }
    }
    apply_tags(&mut fields)?;
    validate_fields(&normalize_kind(kind), &fields)?;
    Ok(fields)
}

/// Check the fields of one kind. A client cannot set a release to frozen or released.
///
/// # Errors
///
/// Returns `pm_field_missing`, `pm_field_type`, or `pm_field_enum`.
pub fn validate_fields(kind: &str, fields: &Value) -> Result<(), PmFailure> {
    let Some(obj) = fields.as_object() else {
        return Err(PmFailure::new(
            "pm_field_type",
            "Fields must be a JSON object.",
            "Send an object of the kind's fields.",
        ));
    };
    match kind {
        PHASE_KIND => validate_phase(obj),
        "epic" => validate_epic(obj),
        "release" => validate_release(obj),
        "milestone" => validate_milestone(obj),
        "risk" => validate_risk(obj),
        "idea" => validate_idea(obj),
        _ => Ok(()),
    }
}

fn validate_phase(obj: &Map<String, Value>) -> Result<(), PmFailure> {
    need_enum(obj, "horizon", &["now", "next", "later"])?;
    need_text(obj, "goal", false)?;
    need_text(obj, "exit_criteria", false)?;
    match obj.get("order") {
        Some(Value::Number(n)) if n.as_i64().is_some() => Ok(()),
        Some(_) => Err(PmFailure::new(
            "pm_field_type",
            "Field 'order' must be an integer.",
            "Send order as a number.",
        )),
        None => Err(missing("order")),
    }
}

fn validate_epic(obj: &Map<String, Value>) -> Result<(), PmFailure> {
    need_text(obj, "goal", false)?;
    need_text(obj, "scope_in", false)?;
    need_text(obj, "scope_out", true)?;
    need_text(obj, "acceptance", false)?;
    need_enum(obj, "size", &["S", "M", "L"])?;
    if obj.contains_key("phase") {
        need_text(obj, "phase", true)?;
    }
    Ok(())
}

fn validate_release(obj: &Map<String, Value>) -> Result<(), PmFailure> {
    need_text(obj, "version", false)?;
    let date = need_text(obj, "target_date", false)?;
    if !is_ymd(date) {
        return Err(PmFailure::new(
            "pm_field_type",
            "Field 'target_date' must be YYYY-MM-DD.",
            "Send a calendar date.",
        ));
    }
    let state = need_enum(
        obj,
        "state",
        &["planned", "in_progress", "frozen", "released", "cancelled"],
    )?;
    if state == "frozen" || state == "released" {
        return Err(PmFailure::new(
            "pm_field_enum",
            "Release state frozen and released are set by the release workflow, not by a field edit.",
            "Approve release-prepare or release-run.",
        ));
    }
    need_text(obj, "notes_ref", true)?;
    need_text(obj, "checklist_ref", true)?;
    Ok(())
}

fn validate_milestone(obj: &Map<String, Value>) -> Result<(), PmFailure> {
    need_text(obj, "date_or_condition", false)?;
    need_text(obj, "owner_note", false)?;
    Ok(())
}

fn validate_risk(obj: &Map<String, Value>) -> Result<(), PmFailure> {
    need_text(obj, "likelihood", false)?;
    need_text(obj, "impact", false)?;
    need_text(obj, "mitigation", false)?;
    Ok(())
}

fn validate_idea(obj: &Map<String, Value>) -> Result<(), PmFailure> {
    need_text(obj, "pitch", false)?;
    need_text(obj, "source", false)?;
    Ok(())
}

fn missing(field: &str) -> PmFailure {
    PmFailure::new(
        "pm_field_missing",
        format!("Field '{field}' is required."),
        "Send the field.",
    )
}

fn need_text<'a>(
    obj: &'a Map<String, Value>,
    field: &str,
    allow_empty: bool,
) -> Result<&'a str, PmFailure> {
    match obj.get(field).and_then(Value::as_str) {
        Some(text) if allow_empty || !text.is_empty() => Ok(text),
        Some(_) => Err(PmFailure::new(
            "pm_field_missing",
            format!("Field '{field}' must not be empty."),
            "Send a non-empty string.",
        )),
        None => Err(missing(field)),
    }
}

fn need_enum<'a>(
    obj: &'a Map<String, Value>,
    field: &str,
    allowed: &[&str],
) -> Result<&'a str, PmFailure> {
    match obj.get(field).and_then(Value::as_str) {
        Some(text) if allowed.contains(&text) => Ok(text),
        Some(text) => Err(PmFailure::new(
            "pm_field_enum",
            format!(
                "Field '{field}' must be one of {}, not '{text}'.",
                allowed.join("|")
            ),
            "Send one of the allowed values.",
        )),
        None => Err(missing(field)),
    }
}

/// One link after parsing. Bare ids are the legacy shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkItem {
    /// A legacy record id.
    Bare(String),
    /// A typed link.
    Typed {
        /// Link type.
        link_type: String,
        /// Target record id.
        target: String,
    },
}

/// Parse a `links_json` array. Non-arrays become an empty list.
#[must_use]
pub fn parse_links(links_json: &str) -> Vec<LinkItem> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(links_json) else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|item| match item {
            Value::String(id) => Some(LinkItem::Bare(id)),
            Value::Object(map) => {
                let link_type = map.get("type")?.as_str()?.to_string();
                let target = map.get("target")?.as_str()?.to_string();
                Some(LinkItem::Typed { link_type, target })
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::Array(_) => None,
        })
        .collect()
}

/// Validate links for a kind on write.
///
/// New kinds require the typed vocabulary. A phase validates object links and
/// leaves bare ids to the legacy readers. Other kinds are not vocabulary-checked.
///
/// # Errors
///
/// Returns `unknown_link_type`, `link_target_missing`, or `link_kind_mismatch`.
pub fn validate_links(store: &dyn Store, kind: &str, links: &[LinkItem]) -> Result<(), PmFailure> {
    for link in links {
        if matches!(link, LinkItem::Typed { link_type, .. } if link_type == "overrides")
            && !crate::product::is_product_kind(kind)
        {
            return Err(PmFailure::new(
                "invalid_override",
                "Only product documents can override inherited documents.",
                "Use a product document.",
            ));
        }
    }
    if is_new_pm_kind(kind) {
        for link in links {
            match link {
                LinkItem::Bare(_) => {
                    return Err(PmFailure::new(
                        "unknown_link_type",
                        "New project-management kinds take typed links, not bare ids.",
                        "Send {type, target}. blocks is derived and is not stored. related_to is stored one way.",
                    ));
                }
                LinkItem::Typed { link_type, target } => {
                    check_typed(store, kind, link_type, target)?;
                }
            }
        }
        return Ok(());
    }
    if matches!(kind, "task" | "spec_row") || crate::product::is_product_kind(kind) {
        for link in links {
            if let LinkItem::Typed { link_type, target } = link {
                if link_type == "overrides" {
                    continue;
                }
                check_typed(store, kind, link_type, target)?;
            }
        }
        return Ok(());
    }
    if kind == PHASE_KIND {
        for link in links {
            if let LinkItem::Typed { link_type, target } = link {
                check_typed(store, kind, link_type, target)?;
            }
        }
    }
    Ok(())
}

fn check_typed(
    store: &dyn Store,
    from_kind: &str,
    link_type: &str,
    target: &str,
) -> Result<(), PmFailure> {
    if link_type == "blocks" || !known_link_type(link_type) {
        return Err(PmFailure::new(
            "unknown_link_type",
            format!("Link type '{link_type}' is not in the vocabulary. blocks is derived from depends_on and is not stored."),
            "Use part_of, depends_on, targets, ships_in, informs, or related_to.",
        ));
    }
    let target_rec = store.get_record(target).map_err(|err| match err {
        StoreError::NotFound(_) => PmFailure::new(
            "link_target_missing",
            format!("Link target '{target}' does not exist."),
            "File the target first.",
        ),
        other @ (StoreError::Conflict(_)
        | StoreError::Backend(_)
        | StoreError::Json(_)
        | StoreError::Closure(_)) => {
            PmFailure::new("link_target_missing", other.to_string(), "Retry the write.")
        }
    })?;
    validate_link_pair(link_type, from_kind, &target_rec.kind)
}

pub(super) fn validate_link_pair(
    link_type: &str,
    from_kind: &str,
    to_kind: &str,
) -> Result<(), PmFailure> {
    if !pair_ok(link_type, from_kind, to_kind) {
        return Err(PmFailure::new(
            "link_kind_mismatch",
            format!("Link {link_type} cannot run from '{from_kind}' to '{to_kind}'."),
            "Use a link type that matches the two kinds.",
        ));
    }
    Ok(())
}

fn known_link_type(link_type: &str) -> bool {
    matches!(
        link_type,
        "part_of" | "depends_on" | "targets" | "ships_in" | "informs" | "related_to"
    )
}

fn planning_kind(kind: &str) -> bool {
    matches!(
        kind,
        PHASE_KIND
            | "epic"
            | "release"
            | "milestone"
            | "risk"
            | "idea"
            | "task"
            | "decision"
            | "document"
            | "spec_row"
    )
}

fn relates(kind: &str) -> bool {
    planning_kind(kind) || crate::product::is_product_kind(kind)
}

/// A request may name at most this many link elements.
pub const MAX_LINKS: usize = 30;

/// A request may create at most this many records inside `links`.
pub const MAX_NEW_RECORDS: usize = 10;

/// At most this many tags on one record.
pub const MAX_TAGS: usize = 12;

/// Refuse a self-link or a duplicate in either direction.
///
/// # Errors
///
/// Returns `link_self` or `duplicate_link`.
pub fn reject_related_shape(
    store: &dyn Store,
    from_id: &str,
    links: &[LinkItem],
) -> Result<(), PmFailure> {
    let mut seen = std::collections::BTreeSet::new();
    for link in links {
        let LinkItem::Typed { link_type, target } = link else {
            continue;
        };
        if link_type != "related_to" {
            continue;
        }
        if target == from_id {
            return Err(PmFailure::new(
                "link_self",
                "A record cannot be related_to itself.",
                "Remove the self link.",
            ));
        }
        if !seen.insert(target.clone()) {
            return Err(PmFailure::new(
                "duplicate_link",
                format!("related_to '{target}' is repeated."),
                "Keep one related_to link.",
            ));
        }
        let target_record = match store.get_record(target) {
            Ok(record) => record,
            Err(StoreError::NotFound(_)) => continue,
            Err(error) => {
                return Err(PmFailure::new(
                    "link_target_missing",
                    error.to_string(),
                    "Retry the write.",
                ))
            }
        };
        if related_peer(store, &target_record, from_id)? {
            return Err(PmFailure::new(
                "duplicate_link",
                format!("'{target}' already has a related_to link to '{from_id}'."),
                "Keep the existing related_to link.",
            ));
        }
    }
    Ok(())
}

fn related_item(link: &LinkItem, from_id: &str) -> bool {
    matches!(link, LinkItem::Typed { link_type, target }
        if link_type == "related_to" && target == from_id)
}

fn links_name_peer(links_json: &str, from_id: &str) -> bool {
    parse_links(links_json)
        .iter()
        .any(|link| related_item(link, from_id))
}

/// A reciprocal link counts on the published revision, the record as stored,
/// and any proposal waiting on that record. A pending edit that drops the
/// link does not hide the published one.
fn related_peer(store: &dyn Store, peer: &Record, from_id: &str) -> Result<bool, PmFailure> {
    if links_name_peer(&peer.links_json, from_id) {
        return Ok(true);
    }
    let read = |error: StoreError| {
        PmFailure::new("link_target_missing", error.to_string(), "Retry the write.")
    };
    if let Some(pointer) = store.document_pointer(&peer.id).map_err(read)? {
        let revision = store
            .read_approved_revision(&peer.id, &pointer.revision_id)
            .map_err(read)?;
        if links_name_peer(&revision.links.to_string(), from_id) {
            return Ok(true);
        }
    }
    for approval in store.list_pending_approvals(&peer.project).map_err(read)? {
        let Ok(step) = store.get_step(&approval.step_id) else {
            continue;
        };
        if step.record_id != peer.id {
            continue;
        }
        if let Some(proposal) = store.staged_proposal(&approval.id).map_err(read)? {
            if links_name_peer(&proposal.links.to_string(), from_id) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Count link elements and `new` records. Above the caps, nothing should be written.
///
/// # Errors
///
/// Returns `too_large` when the request exceeds either cap. A non-array is `(0, 0)`.
pub fn measure_links(raw: &Value) -> Result<(usize, usize), PmFailure> {
    let Some(items) = raw.as_array() else {
        return Ok((0, 0));
    };
    let new_count = items
        .iter()
        .filter(|item| item.get("new").is_some())
        .count();
    if items.len() > MAX_LINKS || new_count > MAX_NEW_RECORDS {
        return Err(PmFailure::new(
            "too_large",
            format!(
                "A request accepts at most {MAX_LINKS} links and {MAX_NEW_RECORDS} new records."
            ),
            "Split the request.",
        ));
    }
    Ok((items.len(), new_count))
}

/// Refuse tag input on a role write, including linked or workflow-filed records.
///
/// # Errors
///
/// Returns `tags_owner_only` on any supplied tag field.
pub fn reject_role_tags(value: &Value) -> Result<(), PmFailure> {
    fn has_tags(value: &Value) -> bool {
        value.get("tags").is_some()
            || value
                .get("fields")
                .is_some_and(|fields| fields.get("tags").is_some())
    }
    fn has_link_tags(value: &Value) -> bool {
        value
            .get("links")
            .and_then(Value::as_array)
            .is_some_and(|links| {
                links
                    .iter()
                    .any(|link| link.get("new").is_some_and(has_tags))
            })
    }
    let tagged = |item: &Value| {
        has_tags(item) || has_link_tags(item) || item.get("fields").is_some_and(has_link_tags)
    };
    if tagged(value)
        || value
            .get("items")
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().any(tagged))
    {
        return Err(PmFailure::new(
            "tags_owner_only",
            "Only the owner can write tags.",
            "Leave tags unset so the owner can manage them.",
        ));
    }
    Ok(())
}

fn invalid_tag(raw: &str) -> PmFailure {
    PmFailure {
        code: "invalid_tag".into(),
        rule: format!(
            "Tag '{raw}' is not a 1 to 32 character label of a-z, 0-9, '-', '_', '/', ':'."
        ),
        next: "Send a short lowercase label.".into(),
        key: Some(raw.to_string()),
    }
}

fn tag_chars_ok(tag: &str) -> bool {
    !tag.is_empty()
        && tag.chars().count() <= 32
        && tag.chars().all(|ch| {
            ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '-' | '_' | '/' | ':')
        })
}

/// Normalize label text consistently for historical and new records.
#[must_use]
pub fn normalize_tag_text(text: &str) -> String {
    text.trim().to_ascii_lowercase()
}

/// Normalize one tag list: trim, lowercase, dedupe, lexical order.
///
/// # Errors
///
/// Returns `invalid_tag`. `key` is the offending label.
pub fn normalize_tags(raw: &Value) -> Result<Vec<String>, PmFailure> {
    let Some(items) = raw.as_array() else {
        return Err(invalid_tag(&raw.to_string()));
    };
    let mut out = Vec::new();
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(invalid_tag(&item.to_string()));
        };
        let tag = normalize_tag_text(text);
        if !tag_chars_ok(&tag) {
            return Err(invalid_tag(text));
        }
        if out.iter().any(|kept: &String| kept == &tag) {
            continue;
        }
        if out.len() == MAX_TAGS {
            return Err(invalid_tag(text));
        }
        out.push(tag);
    }
    out.sort();
    Ok(out)
}

/// Replace a `tags` field with its normalized form. Absent tags stay absent.
///
/// # Errors
///
/// Returns `invalid_tag` when the field is present and not a valid list.
pub fn apply_tags(fields: &mut Value) -> Result<(), PmFailure> {
    let Some(object) = fields.as_object_mut() else {
        return Ok(());
    };
    let Some(raw) = object.get("tags").cloned() else {
        return Ok(());
    };
    let tags = normalize_tags(&raw)?;
    object.insert("tags".into(), json!(tags));
    Ok(())
}

/// Stored tag labels, trimmed and lowercased, in lexical order.
///
/// Read path: a label that would be refused on write is still returned so an
/// older row remains findable. Duplicates collapse.
#[must_use]
pub fn stored_tags(fields_json: &str) -> Vec<String> {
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
        let tag = normalize_tag_text(text);
        if tag.is_empty() || out.iter().any(|kept: &String| kept == &tag) {
            continue;
        }
        out.push(tag);
    }
    out.sort();
    out
}

/// A task is settled when it is accepted. Every other kind is settled at
/// `approved` or `done`. A store miss is not settled.
#[must_use]
pub fn target_settled(store: &dyn Store, rec: &Record) -> bool {
    if rec.kind == "task" {
        return task_accepted(store, rec).unwrap_or(false);
    }
    rec.status == "approved" || rec.status == "done"
}

pub(super) struct UnsettledDependency {
    pub(super) target: String,
    missing: bool,
}

impl UnsettledDependency {
    pub(super) fn next(&self) -> String {
        let marker = if self.missing { " (not found)" } else { "" };
        format!("Wait for {}{marker}.", self.target)
    }
}

/// First unsettled `depends_on` target on a task, including a missing target.
///
/// Other kinds return `None`: only a task is withheld from claim.
///
/// # Errors
///
/// Returns a store error when a target lookup fails for a reason other than
/// a missing row.
pub(super) fn first_unsettled_dependency(
    store: &dyn Store,
    rec: &Record,
) -> Result<Option<UnsettledDependency>, StoreError> {
    if rec.kind != "task" {
        return Ok(None);
    }
    for link in parse_links(&rec.links_json) {
        let LinkItem::Typed { link_type, target } = link else {
            continue;
        };
        if link_type != "depends_on" {
            continue;
        }
        match store.get_record(&target) {
            Err(StoreError::NotFound(_)) => {
                return Ok(Some(UnsettledDependency {
                    target,
                    missing: true,
                }))
            }
            Err(error) => return Err(error),
            Ok(other) if target_settled(store, &other) => {}
            Ok(_) => {
                return Ok(Some(UnsettledDependency {
                    target,
                    missing: false,
                }))
            }
        }
    }
    Ok(None)
}

/// Every unsettled `depends_on` target, for any kind. A missing target is included.
///
/// # Errors
///
/// Returns a store error when a target lookup fails for a reason other than
/// a missing row.
pub fn unsettled_dependencies(store: &dyn Store, rec: &Record) -> Result<Vec<String>, StoreError> {
    let mut out = Vec::new();
    for link in parse_links(&rec.links_json) {
        let LinkItem::Typed { link_type, target } = link else {
            continue;
        };
        if link_type != "depends_on" {
            continue;
        }
        let settled = match store.get_record(&target) {
            Err(StoreError::NotFound(_)) => false,
            Err(error) => return Err(error),
            Ok(other) => target_settled(store, &other),
        };
        if !settled {
            out.push(target);
        }
    }
    Ok(out)
}

fn pair_ok(link_type: &str, from_kind: &str, to_kind: &str) -> bool {
    if matches!(from_kind, "task" | "epic")
        && crate::product::is_product_kind(to_kind)
        && matches!(link_type, "informs" | "part_of")
    {
        return true;
    }
    match link_type {
        "part_of" => {
            (from_kind == "epic" && to_kind == PHASE_KIND)
                || (from_kind == "task" && to_kind == "epic")
        }
        "depends_on" => planning_kind(from_kind) && planning_kind(to_kind),
        "related_to" => relates(from_kind) && relates(to_kind),
        "targets" => from_kind == "epic" && to_kind == "release",
        "ships_in" => from_kind == "task" && to_kind == "release",
        "informs" => (from_kind == "decision" || from_kind == "document") && to_kind == "epic",
        _ => false,
    }
}

/// Iterative cycle check over `depends_on` edges `(dependent, dependency)`.
///
/// Kahn's algorithm. It does not recurse, so a long chain cannot overflow.
#[must_use]
pub fn has_dependency_cycle<S: AsRef<str>>(edges: &[(S, S)]) -> bool {
    use std::collections::{HashMap, HashSet, VecDeque};
    let mut nodes: HashSet<&str> = HashSet::new();
    let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut indegree: HashMap<&str, usize> = HashMap::new();
    for (from, to) in edges {
        let from = from.as_ref();
        let to = to.as_ref();
        nodes.insert(from);
        nodes.insert(to);
        next.entry(from).or_default().push(to);
        *indegree.entry(to).or_insert(0) += 1;
        indegree.entry(from).or_insert(0);
    }
    let mut queue: VecDeque<&str> = nodes
        .iter()
        .copied()
        .filter(|node| indegree.get(node).copied().unwrap_or(0) == 0)
        .collect();
    let mut seen = 0usize;
    while let Some(node) = queue.pop_front() {
        seen += 1;
        if let Some(children) = next.get(node) {
            for child in children {
                if let Some(left) = indegree.get_mut(child) {
                    *left = left.saturating_sub(1);
                    if *left == 0 {
                        queue.push_back(child);
                    }
                }
            }
        }
    }
    seen != nodes.len()
}

/// `YYYY-MM-DD`, zero-padded, so the strings compare in calendar order.
#[must_use]
pub fn is_ymd(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return false;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
    {
        return false;
    }
    let month = text.get(5..7).unwrap_or("").parse::<u8>().unwrap_or(0);
    let day = text.get(8..10).unwrap_or("").parse::<u8>().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

/// Calendar date used by `dates_ordered`, when the record has one.
#[must_use]
pub fn record_date(rec: &Record) -> Option<String> {
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(&rec.fields_json) else {
        return None;
    };
    let raw = match rec.kind.as_str() {
        "release" => fields.get("target_date").and_then(Value::as_str),
        "milestone" => fields.get("date_or_condition").and_then(Value::as_str),
        _ => None,
    }?;
    is_ymd(raw).then(|| raw.to_string())
}

/// A task is done and accepted when its status is `done` or `approved` and
/// at least one of its steps is `accepted`.
///
/// # Errors
///
/// Returns a store error when the step list cannot be read.
pub fn task_accepted(store: &dyn Store, rec: &Record) -> Result<bool, StoreError> {
    if rec.kind != "task" || (rec.status != "done" && rec.status != "approved") {
        return Ok(false);
    }
    let steps = store.list_steps_for_record(&rec.id)?;
    Ok(steps.iter().any(|step| step.state == "accepted"))
}

fn part_of_target(rec: &Record, epic_id: &str) -> bool {
    parse_links(&rec.links_json).iter().any(|link| match link {
        LinkItem::Typed { link_type, target } => link_type == "part_of" && target == epic_id,
        LinkItem::Bare(_) => false,
    })
}

/// An epic is done when it has at least one `part_of` task and every such task is accepted.
///
/// # Errors
///
/// Returns a store error when records or steps cannot be read.
pub fn epic_is_done(store: &dyn Store, epic_id: &str) -> Result<bool, StoreError> {
    let records = store.list_records(&RecordFilter::default())?;
    let tasks: Vec<&Record> = records
        .iter()
        .filter(|rec| rec.kind == "task" && part_of_target(rec, epic_id))
        .collect();
    if tasks.is_empty() {
        return Ok(false);
    }
    for task in tasks {
        if !task_accepted(store, task)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Body string that joins the content digest. Fields stay the structured half.
#[must_use]
pub fn body_of(fields: &Value, kind: &str) -> String {
    let pick = |key: &str| {
        fields
            .get(key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    pick("goal")
        .or_else(|| pick("version"))
        .or_else(|| pick("pitch"))
        .or_else(|| pick("date_or_condition"))
        .or_else(|| pick("title"))
        .unwrap_or_else(|| kind.to_string())
}

/// Every typed target and every non-empty bare id on a project-management record exists.
///
/// # Errors
///
/// Returns a store error when a lookup fails for a reason other than a missing row.
pub fn links_resolve(store: &dyn Store, rec: &Record) -> Result<Result<(), PmFailure>, StoreError> {
    if !is_pm_content_kind(&rec.kind) {
        return Ok(Ok(()));
    }
    for link in parse_links(&rec.links_json) {
        let target = match &link {
            LinkItem::Bare(id) if id.is_empty() => continue,
            LinkItem::Bare(id) => id.as_str(),
            LinkItem::Typed { target, .. } => target.as_str(),
        };
        match store.get_record(target) {
            Ok(_) => {}
            Err(StoreError::NotFound(_)) => {
                return Ok(Err(PmFailure::new(
                    "link_target_missing",
                    format!("Link target '{target}' does not exist."),
                    "File the target, or remove the link.",
                )));
            }
            Err(other) => return Err(other),
        }
    }
    Ok(Ok(()))
}

/// Project-wide `depends_on` cycle, iterative.
///
/// # Errors
///
/// Returns a store error when the record list cannot be read.
pub fn dependency_cycle(store: &dyn Store) -> Result<bool, StoreError> {
    let records = store.list_records(&RecordFilter::default())?;
    let mut edges = Vec::new();
    for rec in &records {
        for link in parse_links(&rec.links_json) {
            if let LinkItem::Typed { link_type, target } = link {
                if link_type == "depends_on" {
                    edges.push((rec.id.clone(), target));
                }
            }
        }
    }
    Ok(has_dependency_cycle(&edges))
}

/// One record that sits on a `depends_on` cycle, when the graph has one.
///
/// # Errors
///
/// Returns a store error when the record list cannot be read.
pub fn dependency_cycle_node(store: &dyn Store) -> Result<Option<String>, StoreError> {
    let records = store.list_records(&RecordFilter::default())?;
    let mut edges = Vec::new();
    for rec in &records {
        for link in parse_links(&rec.links_json) {
            if let LinkItem::Typed { link_type, target } = link {
                if link_type == "depends_on" {
                    edges.push((rec.id.clone(), target));
                }
            }
        }
    }
    Ok(first_cycle_node(&edges))
}

/// A node revisited while it is still on the depth-first stack.
#[must_use]
pub fn first_cycle_node<S: AsRef<str>>(edges: &[(S, S)]) -> Option<String> {
    use std::collections::{HashMap, HashSet};
    let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut nodes = HashSet::new();
    for (from, to) in edges {
        let from = from.as_ref();
        let to = to.as_ref();
        nodes.insert(from);
        nodes.insert(to);
        next.entry(from).or_default().push(to);
    }
    let mut color: HashMap<&str, u8> = HashMap::new();
    let mut stack: Vec<(&str, usize)> = Vec::new();
    for start in nodes {
        if color.get(start).copied().unwrap_or(0) != 0 {
            continue;
        }
        color.insert(start, 1);
        stack.push((start, 0));
        while let Some((node, index)) = stack.pop() {
            let empty = Vec::new();
            let children = next.get(node).unwrap_or(&empty);
            if let Some(child) = children.get(index) {
                stack.push((node, index + 1));
                match color.get(child).copied().unwrap_or(0) {
                    1 => return Some((*child).to_string()),
                    0 => {
                        color.insert(child, 1);
                        stack.push((child, 0));
                    }
                    _ => {}
                }
            } else {
                color.insert(node, 2);
            }
        }
    }
    None
}

/// `dates_ordered` for the outgoing `depends_on` links of one record.
///
/// # Errors
///
/// Returns a store error when a target cannot be read.
pub fn dates_ordered(store: &dyn Store, rec: &Record) -> Result<Result<(), PmFailure>, StoreError> {
    let Some(mine) = record_date(rec) else {
        return Ok(Ok(()));
    };
    for link in parse_links(&rec.links_json) {
        let LinkItem::Typed { link_type, target } = link else {
            continue;
        };
        if link_type != "depends_on" {
            continue;
        }
        let Ok(other) = store.get_record(&target) else {
            continue;
        };
        if let Some(theirs) = record_date(&other) {
            if mine.as_str() < theirs.as_str() {
                return Ok(Err(PmFailure::new(
                    "dates_unordered",
                    format!(
                        "Record '{}' is dated {mine}, before dependency '{}' dated {theirs}.",
                        rec.id, other.id
                    ),
                    "Move the dependent date to on or after the dependency.",
                )));
            }
        }
    }
    Ok(Ok(()))
}

/// `epic_has_acceptance`. A missing record fails. A non-epic passes.
///
/// # Errors
///
/// Returns `epic_acceptance_missing` when the record is absent or the epic
/// has no acceptance text.
pub fn epic_has_acceptance(rec: Option<&Record>) -> Result<(), PmFailure> {
    let Some(rec) = rec else {
        return Err(PmFailure::new(
            "epic_acceptance_missing",
            "epic_has_acceptance needs the epic record.",
            "Submit the epic.",
        ));
    };
    if rec.kind != "epic" {
        return Ok(());
    }
    let fields: Value = serde_json::from_str(&rec.fields_json).unwrap_or(Value::Null);
    match fields.get("acceptance").and_then(Value::as_str) {
        Some(text) if !text.is_empty() => Ok(()),
        Some(_) | None => Err(PmFailure::new(
            "epic_acceptance_missing",
            "An epic needs a non-empty acceptance field.",
            "Add the acceptance text and propose again.",
        )),
    }
}

/// `release_content_done` as defined in DN-61.
///
/// # Errors
///
/// Returns a store error when the record or step lists cannot be read.
pub fn release_content_done(
    store: &dyn Store,
    rec: Option<&Record>,
) -> Result<Result<(), PmFailure>, StoreError> {
    let Some(rec) = rec else {
        return Ok(Err(not_done(
            "release_content_done needs the release record.",
        )));
    };
    if rec.kind != "release" {
        return Ok(Ok(()));
    }
    let records = store.list_records(&RecordFilter::default())?;
    let mut saw = false;
    for item in &records {
        let ships = item.kind == "task"
            && parse_links(&item.links_json).iter().any(|link| match link {
                LinkItem::Typed { link_type, target } => {
                    link_type == "ships_in" && target == &rec.id
                }
                LinkItem::Bare(_) => false,
            });
        if ships {
            saw = true;
            if !task_accepted(store, item)? {
                return Ok(Err(not_done(format!(
                    "Task '{}' ships in this release and is not done and accepted.",
                    item.id
                ))));
            }
        }
        let targets = item.kind == "epic"
            && parse_links(&item.links_json).iter().any(|link| match link {
                LinkItem::Typed { link_type, target } => {
                    link_type == "targets" && target == &rec.id
                }
                LinkItem::Bare(_) => false,
            });
        if targets {
            saw = true;
            if !epic_counts_for_release(store, item)? {
                return Ok(Err(not_done(format!(
                    "Epic '{}' targets this release and is not accepted with all of its tasks done.",
                    item.id
                ))));
            }
        }
    }
    if !saw {
        return Ok(Err(not_done(
            "The release has no ships_in task and no epic that targets it.",
        )));
    }
    Ok(Ok(()))
}

fn epic_counts_for_release(store: &dyn Store, epic: &Record) -> Result<bool, StoreError> {
    if epic.status != "approved" && epic.status != "done" {
        return Ok(false);
    }
    epic_is_done(store, &epic.id)
}

fn not_done(rule: impl Into<String>) -> PmFailure {
    PmFailure::new(
        "release_content_not_done",
        rule,
        "Finish and accept the linked tasks and epics, then submit again.",
    )
}

/// Arguments for an owner filing a project-management record.
#[derive(Debug, Clone)]
pub struct OwnerFile {
    /// Kind, or the `phase` alias.
    pub kind: String,
    /// Workflow name. Empty selects the only created-trigger match.
    pub workflow: String,
    /// Title from `hboard file`.
    pub title: String,
    /// Criterion from `hboard file`.
    pub criterion: String,
    /// Explicit fields. Missing keys are filled from title and criterion.
    pub fields: Option<Value>,
    /// Typed links. Absent means no links.
    pub links: Option<Value>,
    /// Optional JSON array of domain names for the new record.
    pub domains: Option<Value>,
    /// Idempotency key.
    pub key: String,
}

/// Arguments for an owner change or restore of an existing record.
#[derive(Debug, Clone)]
pub struct RecordChange {
    /// Record to revise.
    pub record_id: String,
    /// Workflow to enter. Empty keeps the record's workflow.
    pub workflow: String,
    /// Title used when fields are omitted.
    pub title: String,
    /// Criterion used when fields are omitted.
    pub criterion: String,
    /// Replacement fields.
    pub fields: Option<Value>,
    /// Replacement links.
    pub links: Option<Value>,
    /// Approved revision to copy. A restore is still a proposal.
    pub restore_revision: Option<String>,
    /// Idempotency key.
    pub key: String,
}

/// Markdown-ish body plus fields for a staged revision. Links stay metadata.
#[must_use]
pub fn proposal_ids(body: &str, fields: &Value) -> (String, String) {
    let digest = crate::store::content::content_digest(body, fields);
    let revision_id = format!("rev-{}", digest.get(..16).unwrap_or(digest.as_str()));
    (revision_id, digest)
}

/// Largest `pm_diff` returned, in bytes. Above it the text is cut at a line
/// boundary and ends with an explicit marker. Nothing is dropped silently.
pub const PM_DIFF_LIMIT: usize = 4096;

/// Above this many line pairs the diff is shown as all-removed then
/// all-added, which is coarser but keeps the work bounded.
const LCS_CELL_LIMIT: usize = 250_000;

/// Unified-style diff of a planning proposal against the approved revision.
///
/// `before` is `None` for a new item, which diffs against empty content. Only
/// changed lines appear, each prefixed `- ` or `+ `. The text is data for the
/// owner to read and is never executed.
#[must_use]
pub fn pm_diff(before: Option<&Revision>, after: &Revision) -> String {
    let old = before.map_or_else(Vec::new, revision_lines);
    let new = revision_lines(after);
    let text = line_diff(&old, &new).join("\n");
    bound_diff(&text)
}

/// One line per body line, field, and the links, in a fixed order.
fn revision_lines(rev: &Revision) -> Vec<String> {
    let mut out: Vec<String> = rev
        .body
        .lines()
        .map(|line| format!("body: {line}"))
        .collect();
    if let Some(map) = rev.fields.as_object() {
        let sorted: std::collections::BTreeMap<&String, &Value> = map.iter().collect();
        for (key, value) in sorted {
            out.push(format!("{key}: {value}"));
        }
    }
    out.push(format!("links: {}", rev.links));
    out
}

/// LCS length of `old[i..]` and `new[j..]`, read from the flat table. Any
/// cell outside the table reads as zero, which only happens past the ends.
fn lcs_at(table: &[usize], width: usize, i: usize, j: usize) -> usize {
    table.get(i * width + j).copied().unwrap_or(0)
}

fn line_diff(old: &[String], new: &[String]) -> Vec<String> {
    let (n, m) = (old.len(), new.len());
    if n.saturating_mul(m) > LCS_CELL_LIMIT {
        return old
            .iter()
            .map(|line| format!("- {line}"))
            .chain(new.iter().map(|line| format!("+ {line}")))
            .collect();
    }
    let width = m + 1;
    let mut table = vec![0usize; (n + 1) * width];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let same = old.get(i).is_some() && old.get(i) == new.get(j);
            let value = if same {
                lcs_at(&table, width, i + 1, j + 1) + 1
            } else {
                lcs_at(&table, width, i + 1, j).max(lcs_at(&table, width, i, j + 1))
            };
            if let Some(slot) = table.get_mut(i * width + j) {
                *slot = value;
            }
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while let (Some(a), Some(b)) = (old.get(i), new.get(j)) {
        if a == b {
            i += 1;
            j += 1;
        } else if lcs_at(&table, width, i + 1, j) >= lcs_at(&table, width, i, j + 1) {
            out.push(format!("- {a}"));
            i += 1;
        } else {
            out.push(format!("+ {b}"));
            j += 1;
        }
    }
    out.extend(old.iter().skip(i).map(|line| format!("- {line}")));
    out.extend(new.iter().skip(j).map(|line| format!("+ {line}")));
    out
}

fn bound_diff(text: &str) -> String {
    if text.len() <= PM_DIFF_LIMIT {
        return text.to_string();
    }
    let mut cut = PM_DIFF_LIMIT;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let head = text.get(..cut).unwrap_or("");
    let kept = head.rfind('\n').and_then(|at| head.get(..at)).unwrap_or("");
    format!(
        "{kept}\n[truncated: diff is {} bytes, limit {PM_DIFF_LIMIT}]",
        text.len()
    )
}

#[cfg(test)]
mod tests {
    use super::{
        fields_for_file, has_dependency_cycle, is_ymd, merge_file_fields, validate_fields,
    };

    #[test]
    fn chain_of_10000_is_acyclic_and_a_back_edge_is_a_cycle() {
        let mut edges = Vec::with_capacity(10_000);
        for index in 0..10_000 {
            edges.push((format!("n{index}"), format!("n{}", index + 1)));
        }
        assert!(!has_dependency_cycle(&edges));
        edges.push(("n10000".to_string(), "n0".to_string()));
        assert!(has_dependency_cycle(&edges));
    }

    #[test]
    fn diamond_is_not_a_cycle_and_a_small_loop_is() {
        let diamond = [("a", "b"), ("a", "c"), ("b", "d"), ("c", "d")];
        assert!(!has_dependency_cycle(&diamond));
        let looped = [("a", "b"), ("b", "a")];
        assert!(has_dependency_cycle(&looped));
    }

    #[test]
    fn file_mapping_validates_and_a_bad_release_date_is_typed() {
        let epic = fields_for_file("epic", "Ship it", "Users can export");
        validate_fields("epic", &epic).unwrap();
        let bad = merge_file_fields("release", "1.0.0", "soon", None);
        assert_eq!(bad.unwrap_err().code, "pm_field_type");
        assert!(is_ymd("2026-12-02"));
        assert!(!is_ymd("2026-13-02"));
        let frozen = merge_file_fields(
            "release",
            "1.0.0",
            "2026-12-02",
            Some(&serde_json::json!({"state": "frozen"})),
        );
        assert_eq!(frozen.unwrap_err().code, "pm_field_enum");
    }
}
