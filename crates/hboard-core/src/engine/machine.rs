//! The engine: dispatch / complete / tick over the store.

mod papercut;
mod skill;

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;

use super::clock::SharedClock;
use super::lease::LeaseConfig;
use crate::store::{
    Question, Record, RecordFilter, ResourceLease, Session, Step, Store, StoreError, Verdict,
};

#[path = "canon.rs"]
mod canon;
pub use canon::omit_memory;
#[path = "documents.rs"]
mod documents;

/// N3: question text, before sanitizing.
const QUESTION_MAX_BYTES: usize = 2 * 1024;
/// N3: answer text, before sanitizing.
const ANSWER_MAX_BYTES: usize = 8 * 1024;
/// N3: `pass_up` note, before sanitizing.
const PASS_NOTE_MAX_BYTES: usize = 2 * 1024;
/// N5: landing failure text kept on the step, in characters.
const LANDING_DETAIL_MAX: usize = 2 * 1024;
/// N3: open and passed questions on one step.
const MAX_UNANSWERED_QUESTIONS: usize = 5;

/// A structured refusal: code, rule, next, and an optional offending key.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ToolError {
    /// Stable refusal code.
    pub code: String,
    /// The rule the caller shows.
    pub rule: String,
    /// What the caller should do next.
    pub next: String,
    /// Offending value, when the code names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Engine error wraps tool errors and store errors.
#[derive(Debug)]
pub enum EngineError {
    /// The call was refused.
    Tool(ToolError),
    /// The store failed.
    Store(StoreError),
}

impl From<StoreError> for EngineError {
    fn from(e: StoreError) -> Self {
        EngineError::Store(e)
    }
}

impl From<ToolError> for EngineError {
    fn from(e: ToolError) -> Self {
        EngineError::Tool(e)
    }
}

/// Result of a successful tool call.
pub type CallResult = serde_json::Value;

fn optional_record(store: &dyn Store, id: &str) -> Result<Option<Record>, EngineError> {
    match store.get_record(id) {
        Ok(record) => Ok(Some(record)),
        Err(StoreError::NotFound(_)) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn blocked_clause(error: &EngineError) -> Option<&'static str> {
    let EngineError::Tool(error) = error else {
        return None;
    };
    match error.code.as_str() {
        "unapproved_spec_row" => Some("spec_rows_approved"),
        "after_pending" => Some("after_pending"),
        _ => None,
    }
}

fn err(code: &str, rule: &str, next: &str) -> EngineError {
    EngineError::Tool(ToolError {
        code: code.to_string(),
        rule: rule.to_string(),
        next: next.to_string(),
        key: None,
    })
}

fn err_key(code: &str, rule: &str, next: &str, key: Option<&str>) -> EngineError {
    EngineError::Tool(ToolError {
        code: code.to_string(),
        rule: rule.to_string(),
        next: next.to_string(),
        key: key.map(str::to_string),
    })
}

fn split_task_links(raw: &serde_json::Value) -> (serde_json::Value, serde_json::Value) {
    let Some(items) = raw.as_array() else {
        return (raw.clone(), serde_json::json!([]));
    };
    let mut canon = Vec::new();
    let mut structural = Vec::new();
    for item in items {
        let link_type = item
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if link_type == "depends_on" || link_type == "related_to" {
            structural.push(item.clone());
        } else {
            canon.push(item.clone());
        }
    }
    (
        serde_json::Value::Array(canon),
        serde_json::Value::Array(structural),
    )
}

fn pm_err(failure: &super::pm::PmFailure) -> EngineError {
    EngineError::Tool(ToolError {
        code: failure.code.clone(),
        rule: failure.rule.clone(),
        next: failure.next.clone(),
        key: failure.key.clone(),
    })
}

struct LinkedChild<'a> {
    link_type: &'a str,
    kind: String,
    workflow: String,
    title: &'a str,
    criterion: &'a str,
}

const GROUPED_KEY_PREFIX: &str = "grouped:";

/// Validate an idempotency key at a public write boundary.
///
/// # Errors
///
/// Returns `idempotency_conflict` if the key is reserved for grouped records.
pub fn validate_client_key(key: &str) -> Result<(), EngineError> {
    let candidate = key.strip_prefix("file:").unwrap_or(key);
    if candidate.starts_with(GROUPED_KEY_PREFIX) {
        return Err(idempotency_conflict());
    }
    Ok(())
}

fn grouped_request_hash(
    project: &str,
    file: &super::pm::OwnerFile,
    cited: &[String],
    source: &str,
) -> String {
    let grouped = file.links.as_ref().is_some_and(|links| {
        links
            .as_array()
            .is_some_and(|items| items.iter().any(|link| link.get("new").is_some()))
    });
    let request = serde_json::json!([
        if grouped { "grouped" } else { "single" },
        project,
        file.key,
        super::pm::normalize_kind(&file.kind),
        file.workflow,
        file.title,
        file.criterion,
        file.fields,
        file.links,
        file.domains,
        cited,
        source,
    ]);
    hex::encode(Sha256::digest(request.to_string().as_bytes()))
}

/// Fingerprint written by 0.2.0 for a grouped create, before the shape tag.
fn legacy_grouped_hash(
    project: &str,
    file: &super::pm::OwnerFile,
    cited: &[String],
    source: &str,
) -> Option<String> {
    let grouped = file.links.as_ref().is_some_and(|links| {
        links
            .as_array()
            .is_some_and(|items| items.iter().any(|link| link.get("new").is_some()))
    });
    if !grouped {
        return None;
    }
    let request = serde_json::json!([
        project,
        file.key,
        super::pm::normalize_kind(&file.kind),
        file.workflow,
        file.title,
        file.criterion,
        file.fields,
        file.links,
        file.domains,
        cited,
        source,
    ]);
    Some(hex::encode(Sha256::digest(request.to_string().as_bytes())))
}

fn sha256_json(value: &serde_json::Value) -> String {
    hex::encode(Sha256::digest(value.to_string().as_bytes()))
}

/// Keys minted by the engine. A fingerprint conflict is only for a client key.
fn internal_file_key(key: &str) -> bool {
    key.starts_with(GROUPED_KEY_PREFIX) || key.starts_with("decompose:") || key.starts_with("file:")
}

/// Object keys after control bytes are stripped. A parser keeps one of a pair.
fn duplicate_object_keys(text: &str) -> bool {
    #[derive(Default)]
    struct Frame {
        object: bool,
        want_key: bool,
        keys: std::collections::BTreeSet<String>,
    }
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut stack = Vec::new();
    while i < bytes.len() {
        let Some(&byte) = bytes.get(i) else {
            break;
        };
        match byte {
            b'{' => {
                stack.push(Frame {
                    object: true,
                    want_key: true,
                    ..Frame::default()
                });
                i += 1;
            }
            b'[' => {
                stack.push(Frame::default());
                i += 1;
            }
            b'}' | b']' => {
                stack.pop();
                i += 1;
            }
            b',' => {
                if let Some(frame) = stack.last_mut() {
                    frame.want_key = frame.object;
                }
                i += 1;
            }
            b'"' => {
                let Some((value, next)) = json_string_at(bytes, i) else {
                    return false;
                };
                if let Some(frame) = stack.last_mut() {
                    if frame.object && frame.want_key && !frame.keys.insert(value) {
                        return true;
                    }
                    frame.want_key = false;
                }
                i = next;
            }
            _ => i += 1,
        }
    }
    false
}

fn json_string_at(bytes: &[u8], start: usize) -> Option<(String, usize)> {
    let mut i = start.checked_add(1)?;
    let mut out = Vec::new();
    while i < bytes.len() {
        let Some(&byte) = bytes.get(i) else {
            break;
        };
        match byte {
            b'"' => {
                let text = String::from_utf8(out).ok()?;
                return Some((text, i + 1));
            }
            b'\\' => {
                i += 1;
                let escaped = *bytes.get(i)?;
                out.push(escaped);
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    None
}

fn idempotency_conflict() -> EngineError {
    err(
        "idempotency_conflict",
        "This idempotency key already belongs to a different request.",
        "Retry with the original request or use a new key.",
    )
}

fn grouped_replay(
    store: &dyn Store,
    key: &str,
    request_hash: Option<&str>,
    legacy_hash: Option<&str>,
) -> Result<Option<CallResult>, EngineError> {
    validate_client_key(key)?;
    let Some(mut result) = Engine::check_idem(store, key)? else {
        return Ok(None);
    };
    let stored_hash = result
        .as_object_mut()
        .and_then(|object| object.remove("request_hash"));
    if let Some(stored_hash) = stored_hash.as_ref().and_then(serde_json::Value::as_str) {
        let current = Some(stored_hash) == request_hash;
        let legacy = Some(stored_hash) == legacy_hash;
        if !current && !legacy {
            return Err(idempotency_conflict());
        }
    }
    Ok(Some(result))
}

fn grouped_result(result: &CallResult, request_hash: Option<&str>) -> String {
    let mut result = result.clone();
    if let (Some(hash), Some(object)) = (request_hash, result.as_object_mut()) {
        object.insert("request_hash".into(), serde_json::json!(hash));
    }
    result.to_string()
}

fn unused_group_key(store: &dyn Store, hash: &str, suffix: &str) -> Result<String, EngineError> {
    let key = format!("{GROUPED_KEY_PREFIX}{hash}:{suffix}");
    if store.get_event_by_key(&key)?.is_some()
        || store.get_event_by_key(&format!("file:{key}"))?.is_some()
    {
        return Err(idempotency_conflict());
    }
    Ok(key)
}

fn indexed_link_error(index: usize, mut error: EngineError) -> EngineError {
    if let EngineError::Tool(tool) = &mut error {
        tool.rule = format!("links[{index}]: {}", tool.rule);
    }
    error
}

/// Lengths that fit in `i64` pass through. A longer collection saturates.
fn to_i64_len(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// Index into `items` when `idx` is non-negative and in range.
fn nth<T>(items: &[T], idx: i64) -> Option<&T> {
    usize::try_from(idx).ok().and_then(|i| items.get(i))
}

fn err_to_value(e: &EngineError) -> serde_json::Value {
    match e {
        EngineError::Tool(t) => {
            let mut tool = serde_json::json!({ "code": t.code, "rule": t.rule, "next": t.next });
            if let Some(key) = &t.key {
                if let Some(map) = tool.as_object_mut() {
                    map.insert("key".into(), serde_json::json!(key));
                }
            }
            serde_json::json!({ "tool": tool })
        }
        EngineError::Store(s) => serde_json::json!({ "store": s.to_string() }),
    }
}

fn value_to_err(s: &str) -> EngineError {
    let v: serde_json::Value = match serde_json::from_str(s) {
        Ok(v) => v,
        Err(_) => return EngineError::Store(StoreError::Backend(s.to_string())),
    };
    if let Some(t) = v.get("tool") {
        return EngineError::Tool(ToolError {
            code: t
                .get("code")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("internal")
                .to_string(),
            rule: t
                .get("rule")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string(),
            next: t
                .get("next")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string(),
            key: t
                .get("key")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
        });
    }
    EngineError::Store(StoreError::Backend(
        v.get("store")
            .and_then(|x| x.as_str())
            .unwrap_or(s)
            .to_string(),
    ))
}

/// Model family mapping: fragments -> family.
#[derive(Debug, Clone)]
pub struct FamilyMap {
    /// Lowercase model-name fragment, then the family it maps to.
    pub entries: Vec<(String, String)>,
}

impl Default for FamilyMap {
    fn default() -> Self {
        FamilyMap {
            entries: vec![
                ("claude".into(), "anthropic".into()),
                ("gpt".into(), "openai".into()),
                ("codex".into(), "openai".into()),
                ("gemini".into(), "google".into()),
                ("qwen".into(), "qwen".into()),
                ("llama".into(), "llama".into()),
                ("mistral".into(), "mistral".into()),
            ],
        }
    }
}

impl FamilyMap {
    #[must_use]
    /// Family for `model`, when a fragment of its lowercased name is mapped.
    pub fn family_for(&self, model: &str) -> Option<String> {
        let m = model.to_lowercase();
        for (frag, fam) in &self.entries {
            if m.contains(frag) {
                return Some(fam.clone());
            }
        }
        None
    }
}

/// The fixed builder/reviewer flow for M1: build then review.
pub const M1_FLOW: &[(&str, &str)] = &[("builder", "implement"), ("reviewer", "verify")];

/// Engine configuration.
#[derive(Debug)]
pub struct EngineConfig {
    /// Project this engine serves.
    pub project: String,
    /// Lease lengths and the harness cap.
    pub lease: LeaseConfig,
    /// Model-name fragments mapped to families.
    pub families: FamilyMap,
    /// Role -> granted board tools.
    pub role_tools: HashMap<String, Vec<String>>,
    /// Roles that require an independent verifier family.
    pub independent_roles: Vec<String>,
    /// The loaded .hboard/ config the engine runs (D1: loaded once at start).
    pub board: crate::config::workflows::BoardConfig,
    /// H2: limits enforced by the engine.
    pub limits: crate::config::LimitsConfig,
    /// Per-project settings for approved product context.
    pub canon: crate::config::daemon::CanonConfig,
    /// N5: the repository and trunk `landing_record` checks `landed` proofs against.
    /// Absent means a `landed` proof is refused.
    pub landing_repo: Option<super::landing::LandingRepo>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        let mut role_tools = HashMap::new();
        role_tools.insert(
            "builder".to_string(),
            vec![
                "join".into(),
                "claim_next".into(),
                "heartbeat".into(),
                "submit".into(),
                "read_item".into(),
                "list_items".into(),
                "request_approval".into(),
                "record_learning".into(),
            ],
        );
        role_tools.insert(
            "reviewer".to_string(),
            vec![
                "join".into(),
                "claim_next".into(),
                "heartbeat".into(),
                "submit".into(),
                "verify".into(),
                "read_item".into(),
                "list_items".into(),
                "request_approval".into(),
                "record_learning".into(),
            ],
        );
        EngineConfig {
            project: "default".into(),
            lease: LeaseConfig::default(),
            families: FamilyMap::default(),
            role_tools,
            independent_roles: vec!["reviewer".into()],
            board: crate::config::workflows::BoardConfig::default(),
            limits: crate::config::LimitsConfig::default(),
            canon: crate::config::daemon::CanonConfig::default(),
            landing_repo: None,
        }
    }
}

/// H2: strip NUL and control characters (except newline and tab) and ANSI
/// escape sequences from agent-supplied text before it is stored.
#[must_use]
pub fn sanitize_text(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let Some(&cur) = b.get(i) else { break };
        if cur == 0x1b && b.get(i + 1).is_some() {
            match b.get(i + 1).copied() {
                // CSI: ESC [ params... final-byte (0x40..=0x7e)
                Some(b'[') => {
                    i += 2;
                    while b.get(i).is_some_and(|c| !(0x40..=0x7e).contains(c)) {
                        i += 1;
                    }
                    if i < b.len() {
                        i += 1;
                    }
                    continue;
                }
                // OSC: ESC ] ... terminated by BEL or ST (ESC \)
                Some(b']') => {
                    i += 2;
                    while let Some(&c) = b.get(i) {
                        if c == 0x07 {
                            i += 1;
                            break;
                        }
                        if c == 0x1b && b.get(i + 1) == Some(&b'\\') {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                    continue;
                }
                // other two-byte escape
                Some(_) => {
                    i += 2;
                    continue;
                }
                None => {}
            }
        }
        if cur == 0 || (cur < 0x20 && cur != b'\n' && cur != b'\t') || cur == 0x7f {
            i += 1;
            continue;
        }
        out.push(cur);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Engine {
    /// H2: byte limit for a text field.
    fn limit_bytes(s: &str, max: usize, field: &str) -> Result<(), EngineError> {
        if s.len() > max {
            Err(err(
                "too_large",
                &format!("{field} is over the {max} byte limit."),
                "Shorten the text and retry.",
            ))
        } else {
            Ok(())
        }
    }

    /// H2: title length limit, in characters.
    fn limit_title(&self, s: &str) -> Result<(), EngineError> {
        let max = self.config.limits.max_title_chars;
        if s.chars().count() > max {
            Err(err(
                "too_large",
                &format!("title is over the {max} character limit."),
                "Shorten the title and retry.",
            ))
        } else {
            Ok(())
        }
    }

    /// H2: pending-approval limit per project.
    fn check_approval_limit(&self, store: &dyn Store) -> Result<(), EngineError> {
        let max = self.config.limits.max_pending_approvals;
        let n = store
            .list_pending_approvals(&self.config.project)
            .map_or(0, |v| to_i64_len(v.len()));
        if n >= max {
            Err(err(
                "too_many_approvals",
                &format!("This project already has {max} pending approvals."),
                "Decide the pending approvals first.",
            ))
        } else {
            Ok(())
        }
    }
}

/// The engine.
pub struct Engine {
    /// Store every call reads and writes.
    pub store: Arc<dyn Store>,
    /// Clock that decides lease expiry.
    pub clock: SharedClock,
    /// Project, leases, roles, and limits loaded at start.
    pub config: EngineConfig,
    inherited_sources: Vec<canon::InheritedSource>,
    /// Usage counts and prune stamp kept between sweeper passes.
    pub(crate) telemetry: super::telemetry::TelemetryState,
}

/// One `landing_record` call: the proof the landing role reports (N5).
#[derive(Debug, Clone, Copy)]
pub struct LandingProof<'a> {
    /// The accepted step whose output is landed (the step before the land entry).
    pub step_id: &'a str,
    /// Commit the landing reports as landed on the trunk.
    pub trunk_sha: &'a str,
    /// Tree of `trunk_sha`, as the landing role read it.
    pub tree_sha: &'a str,
    /// The check command the landing role ran.
    pub check_command: &'a str,
    /// Exit code of the check command.
    pub check_exit_code: i64,
    /// `landed` or `conflict`.
    pub result: &'a str,
    /// Free text. Stored as data, never interpreted.
    pub detail: Option<&'a str>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// Build an engine over `store` and `clock`.
    pub fn new(store: Arc<dyn Store>, clock: SharedClock, config: EngineConfig) -> Self {
        Engine {
            store,
            clock,
            config,
            inherited_sources: Vec::new(),
            telemetry: super::telemetry::TelemetryState::default(),
        }
    }

    /// Run `f` inside one store transaction. The closure gets the
    /// transaction-bound `&dyn Store`; application errors cross the boundary
    /// as JSON and are rebuilt here.
    fn run_tx(
        &self,
        mut f: impl FnMut(&dyn Store) -> Result<CallResult, EngineError>,
    ) -> Result<CallResult, EngineError> {
        match self
            .store
            .transact(&mut |tx| f(tx).map_err(|e| err_to_value(&e)))
        {
            Ok(v) => Ok(v),
            Err(StoreError::Closure(s)) => Err(value_to_err(&s)),
            Err(e) => Err(EngineError::Store(e)),
        }
    }

    fn now(&self) -> String {
        self.clock.now_string()
    }

    fn uid(&self, prefix: &str) -> String {
        let mut h = Sha256::new();
        h.update(self.now().as_bytes());
        h.update(rand::random::<u64>().to_string().as_bytes());
        let digest = h.finalize();
        let head = digest.get(..8).unwrap_or(digest.as_slice());
        format!("{prefix}-{}", hex::encode(head))
    }

    fn hash_token(token: &str) -> String {
        let mut h = Sha256::new();
        h.update(token.as_bytes());
        hex::encode(h.finalize())
    }

    fn pending_approval(&self, step_id: &str, summary: &str) -> crate::store::Approval {
        crate::store::Approval {
            id: self.uid("appr"),
            step_id: step_id.into(),
            summary: summary.into(),
            summary_hash: hex::encode(Sha256::digest(summary.as_bytes())),
            state: "pending".into(),
            decided_by: None,
            decided_at: None,
            note: None,
            created_at: Some(self.now()),
        }
    }

    pub(super) fn require_held_domains(
        &self,
        store: &dyn Store,
        session_id: &str,
        item_domains: &[String],
    ) -> Result<(), EngineError> {
        let domains = self.effective_session_domains(store, session_id)?;
        if crate::config::domains::session_may_claim(&domains, item_domains) {
            return Ok(());
        }
        Err(err(
            "domain_not_held",
            &format!(
                "Item domains [{}] are not all held by session domains [{}].",
                item_domains.join(", "),
                domains.join(", ")
            ),
            "Use a session that holds every item domain.",
        ))
    }

    pub(super) fn effective_session_domains(
        &self,
        store: &dyn Store,
        session_id: &str,
    ) -> Result<Vec<String>, EngineError> {
        let mut domains = store.session_domains(session_id)?;
        if domains.is_empty() {
            domains.push(self.config.board.domains.default_domain.clone());
        }
        Ok(domains)
    }

    pub(super) fn item_domains<'a>(&'a self, record: &'a Record) -> &'a [String] {
        if record.domains.is_empty() {
            std::slice::from_ref(&self.config.board.domains.default_domain)
        } else {
            &record.domains
        }
    }

    pub(super) fn require_item_grants(
        &self,
        record: &Record,
        tool: Option<&str>,
        write: Option<&str>,
    ) -> Result<(), EngineError> {
        let domains = self.item_domains(record);
        self.require_domain_grants(domains, tool, write)
    }

    fn require_domain_grants(
        &self,
        domains: &[String],
        tool: Option<&str>,
        write: Option<&str>,
    ) -> Result<(), EngineError> {
        Self::check_domain_grants(&self.config, domains, tool, write)
    }

    fn check_domain_grants(
        config: &EngineConfig,
        domains: &[String],
        tool: Option<&str>,
        write: Option<&str>,
    ) -> Result<(), EngineError> {
        let allowance = crate::config::domains::item_allowance(domains, &config.board.domains);
        let denied = tool
            .filter(|name| !allowance.tools.allows(name))
            .map(|name| ("Tool category", name))
            .or_else(|| {
                write
                    .filter(|name| !allowance.writes.allows(name))
                    .map(|name| ("Write kind", name))
            });
        if let Some((dimension, name)) = denied {
            return Err(err(
                "domain_grant_denied",
                &format!(
                    "{dimension} {name:?} is denied on item domains [{}].",
                    domains.join(", ")
                ),
                "Use an item whose domains grant this operation.",
            ));
        }
        Ok(())
    }

    pub(super) fn require_submit_grants(
        &self,
        role: &str,
        record: &Record,
    ) -> Result<(), EngineError> {
        Self::check_submit_grants(&self.config, self.item_domains(record), role, &record.kind)
    }

    pub(super) fn check_submit_grants(
        config: &EngineConfig,
        domains: &[String],
        role: &str,
        kind: &str,
    ) -> Result<(), EngineError> {
        if crate::product::is_product_kind(kind)
            && !Self::role_can_write_product(config, role, kind)
        {
            return Err(err(
                "kind_not_writable",
                &format!("Role '{role}' cannot write a {kind} document."),
                "Use a role whose writes list includes this kind.",
            ));
        }
        Self::check_domain_grants(config, domains, Some("write"), Some(kind))
    }

    pub(super) fn require_verify_grants(&self, record: &Record) -> Result<(), EngineError> {
        Self::check_verify_grants(&self.config, self.item_domains(record))
    }

    fn check_verify_grants(config: &EngineConfig, domains: &[String]) -> Result<(), EngineError> {
        Self::check_domain_grants(config, domains, Some("test"), None)
    }

    fn can_write_product(&self, role: &str, kind: &str) -> bool {
        Self::role_can_write_product(&self.config, role, kind)
    }

    fn role_can_write_product(config: &EngineConfig, role: &str, kind: &str) -> bool {
        !matches!(role, "builder" | "reviewer")
            && config
                .board
                .roles
                .roles
                .get(role)
                .is_some_and(|definition| {
                    definition.independent_of.is_none()
                        && definition.writes.iter().any(|writable| writable == kind)
                })
    }

    /// Append an event row.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    fn log_event(
        &self,
        store: &dyn Store,
        project: &str,
        record_id: Option<&str>,
        step_id: Option<&str>,
        session_id: Option<&str>,
        kind: &str,
        key: Option<&str>,
        result: Option<&str>,
    ) -> Result<(), StoreError> {
        let ev = crate::store::Event {
            seq: 0,
            at: self.now(),
            project: project.to_string(),
            record_id: record_id.map(std::string::ToString::to_string),
            step_id: step_id.map(std::string::ToString::to_string),
            session_id: session_id.map(std::string::ToString::to_string),
            kind: kind.to_string(),
            idempotency_key: key.map(std::string::ToString::to_string),
            result_json: result.map(std::string::ToString::to_string),
        };
        store.append_event(&ev)?;
        Ok(())
    }

    /// Idempotency check: if the key was used, return the stored result.
    fn check_idem(store: &dyn Store, key: &str) -> Result<Option<CallResult>, EngineError> {
        Self::idempotent_result(store, key, None)
    }

    fn idempotent_result(
        store: &dyn Store,
        key: &str,
        claiming_session: Option<&str>,
    ) -> Result<Option<CallResult>, EngineError> {
        if let Some(ev) = store.get_event_by_key(key)? {
            if let Some(r) = ev.result_json {
                let mut result = serde_json::from_str(&r).unwrap_or(serde_json::Value::Null);
                if ev.kind == "submit" {
                    if let Some(fields) = result.as_object_mut() {
                        fields.remove("evidence_digest");
                    }
                }
                if ev.kind == "claim"
                    && (claiming_session.is_none() || claiming_session != ev.session_id.as_deref())
                {
                    if let Some(selection) = result.get_mut("canon") {
                        canon::omit_memory(selection);
                    }
                }
                return Ok(Some(result));
            }
        }
        Ok(None)
    }

    /// Resolve a role token to an agent.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn authenticate(&self, token: &str) -> Result<crate::store::Agent, EngineError> {
        Self::authenticate_store(&*self.store, token)
    }

    /// B8: authenticate one tool call: the role token must be known (so a
    /// revoked or rotated-out token is refused on its next call), and when a
    /// session id is given it must belong to that token's agent.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn authenticate_call(
        &self,
        token: &str,
        session_id: &str,
    ) -> Result<crate::store::Agent, EngineError> {
        let agent = Self::authenticate_store(&*self.store, token)?;
        if !session_id.is_empty() {
            let s = self.store.get_session(session_id).map_err(|_err| {
                err(
                    "no_session",
                    "No session with that id. Join first.",
                    "Call join first and keep the session id.",
                )
            })?;
            if s.agent_id != agent.id {
                return Err(err(
                    "session_agent_mismatch",
                    "This session belongs to a different role token.",
                    "Use the token that joined this session.",
                ));
            }
        }
        Ok(agent)
    }

    fn authenticate_store(
        store: &dyn Store,
        token: &str,
    ) -> Result<crate::store::Agent, EngineError> {
        let hash = Self::hash_token(token);
        match store.get_agent_by_token_hash(&hash)? {
            Some(a) if a.role == "runner" => Err(err(
                "runner_scope",
                "Runner tokens can only read the runner queue.",
                "Use GET /v1/runner/queue.",
            )),
            Some(a) => Ok(a),
            None => Err(err(
                "bad_token",
                "The role token is not recognized.",
                "Create a token with `hboard token create`.",
            )),
        }
    }

    pub(crate) fn resolve_model_family(
        &self,
        model: &str,
        model_family: Option<&str>,
    ) -> Result<String, EngineError> {
        model_family
            .map(str::to_owned)
            .or_else(|| self.config.families.family_for(model))
            .ok_or_else(|| {
                err(
                    "unknown_model",
                    &format!("Model '{model}' is not in the families list; supply model_family."),
                    "Pass model_family explicitly at join.",
                )
            })
    }

    /// join: create a session.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    pub fn join(
        &self,
        token: &str,
        harness: &str,
        model: &str,
        model_family: Option<&str>,
        team: &str,
        role: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.join_with_domains(token, harness, model, model_family, team, role, key, None)
    }

    /// Join with an optional domain narrowing.
    ///
    /// # Errors
    /// Refuses unknown or unauthorized domain names and propagates store errors.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    pub fn join_with_domains(
        &self,
        token: &str,
        harness: &str,
        model: &str,
        model_family: Option<&str>,
        team: &str,
        role: &str,
        key: &str,
        domains: Option<&serde_json::Value>,
    ) -> Result<CallResult, EngineError> {
        self.join_with_skill(
            token,
            harness,
            model,
            model_family,
            team,
            role,
            key,
            domains,
            None,
        )
    }

    /// Join with advisory skill identity and optional domain narrowing.
    ///
    /// # Errors
    /// Refuses malformed skill identity and propagates other join errors.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    pub fn join_with_skill(
        &self,
        token: &str,
        harness: &str,
        model: &str,
        model_family: Option<&str>,
        team: &str,
        role: &str,
        key: &str,
        domains: Option<&serde_json::Value>,
        skill: Option<&serde_json::Value>,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| {
            self.join_inner(
                store,
                token,
                harness,
                model,
                model_family,
                team,
                role,
                key,
                domains,
                skill,
            )
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    fn join_inner(
        &self,
        store: &dyn Store,
        token: &str,
        harness: &str,
        model: &str,
        model_family: Option<&str>,
        team: &str,
        role: &str,
        key: &str,
        domains: Option<&serde_json::Value>,
        skill: Option<&serde_json::Value>,
    ) -> Result<CallResult, EngineError> {
        let agent = Self::authenticate_store(store, token)?;
        let skill = skill.map(skill::parse_session_skill).transpose()?;
        // C8: a token bound to another project cannot join here. Legacy rows
        // with an empty project match any single-project daemon.
        if !agent.project.is_empty() && agent.project != self.config.project {
            return Err(err(
                "wrong_project",
                &format!(
                    "This token belongs to project '{}', not '{}'.",
                    agent.project, self.config.project
                ),
                "Set HBOARD_PROJECT to the token's project, or create a token for this project.",
            ));
        }
        let scope = self.join_domains(store, &agent.id, domains)?;
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        // H2: at most max_sessions_per_agent open sessions per agent.
        let open = store.list_sessions().map_or(0, |v| {
            to_i64_len(v.iter().filter(|s| s.agent_id == agent.id).count())
        });
        if open >= self.config.limits.max_sessions_per_agent {
            return Err(err(
                "too_many_sessions",
                &format!(
                    "This agent already has {} open sessions (limit {}).",
                    open, self.config.limits.max_sessions_per_agent
                ),
                "End a session before opening a new one.",
            ));
        }
        let role = if role.is_empty() { &agent.role } else { role };
        if agent.role != role {
            return Err(err(
                "role_mismatch",
                &format!("Token is for role '{}', not '{}'.", agent.role, role),
                "Set the join 'role' field to the token's role, or omit it.",
            ));
        }
        let family = self.resolve_model_family(model, model_family)?;
        let now = self.now();
        let session = Session {
            id: self.uid("sess"),
            agent_id: agent.id.clone(),
            role: role.to_string(),
            team: team.to_string(),
            harness: harness.to_string(),
            model: model.to_string(),
            model_family: family,
            machine: agent.machine.clone(),
            joined_at: now.clone(),
            last_call_at: now.clone(),
            skill,
        };
        store.create_session(&session)?;
        store.set_session_domains(&self.config.project, &session.id, &scope)?;
        self.record_joined(store, &session)?;
        store.update_agent_seen(&agent.id, &now)?;
        let tools = self
            .config
            .role_tools
            .get(role)
            .cloned()
            .unwrap_or_default();
        let result = serde_json::json!({
            "session_id": session.id,
            "granted_tools": tools,
            "lease": {
                "lease_build_secs": self.config.lease.lease_build_secs,
                "lease_review_secs": self.config.lease.lease_review_secs,
                "inactivity_secs": self.config.lease.inactivity_secs,
            }
        });
        self.log_event(
            store,
            &self.config.project,
            None,
            None,
            Some(&session.id),
            "join",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    fn join_domains(
        &self,
        store: &dyn Store,
        agent_id: &str,
        requested: Option<&serde_json::Value>,
    ) -> Result<Vec<String>, EngineError> {
        let allowed = store.agent_domains(agent_id)?;
        let effective = if let Some(requested) = requested {
            let invalid = || {
                err(
                    "invalid_domains",
                    "A session must request a nonempty array of domain names.",
                    "Choose one or more domains allowed by the token.",
                )
            };
            let names = requested.as_array().ok_or_else(invalid)?;
            let mut effective = std::collections::BTreeSet::new();
            for entry in names {
                effective.insert(entry.as_str().ok_or_else(invalid)?.trim().to_owned());
            }
            if effective.is_empty() {
                return Err(invalid());
            }
            effective.into_iter().collect()
        } else {
            allowed.clone()
        };
        if effective
            .iter()
            .any(|name| !self.config.board.domains.domains.contains_key(name))
        {
            let valid = allowed
                .iter()
                .filter(|name| self.config.board.domains.domains.contains_key(*name))
                .cloned()
                .collect::<Vec<_>>();
            return Err(err(
                "unknown_domain",
                "The session scope includes a name absent from the project domain catalog.",
                &format!("Valid domains for this token: [{}].", valid.join(", ")),
            ));
        }
        let denied: Vec<_> = effective
            .iter()
            .filter(|name| !allowed.contains(name))
            .map(String::as_str)
            .collect();
        if !denied.is_empty() {
            return Err(err(
                "domain_not_allowed",
                &format!(
                    "Requested domains outside the token scope: {}. Allowed domains: {}.",
                    denied.join(", "),
                    allowed.join(", ")
                ),
                "Choose one or more domains allowed by the token.",
            ));
        }
        if effective.is_empty() {
            return Err(err(
                "invalid_domains",
                "This token has no stored domain authority.",
                "Start the daemon with a valid project configuration.",
            ));
        }
        Ok(effective)
    }

    /// Get a session and renew its activity.
    fn session(&self, store: &dyn Store, session_id: &str) -> Result<Session, EngineError> {
        let s = store.get_session(session_id).map_err(|_err| {
            err(
                "no_session",
                "No session with that id. Join first.",
                "Call join first and keep the session id.",
            )
        })?;
        let now = self.now();
        store.update_session_activity(session_id, &now)?;
        Ok(s)
    }

    fn set_lease_window(&self, step: &mut Step, seconds: i64) {
        let now = self.clock.now_epoch();
        step.last_activity_at = Some(super::clock::format_epoch(now));
        step.lease_expires_at = Some(super::clock::format_epoch(now.saturating_add(seconds)));
    }

    /// Renew the lease of any step leased to this session (any call from the holder renews).
    fn renew_leases(&self, store: &dyn Store, session_id: &str) -> Result<(), EngineError> {
        let leased = store.list_steps_by_state(&self.config.project, "leased")?;
        for mut st in leased {
            if st.lease_owner.as_deref() == Some(session_id) {
                if let Some((expiry, activity)) = st
                    .lease_expires_at
                    .as_deref()
                    .and_then(parse_epoch)
                    .zip(st.last_activity_at.as_deref().and_then(parse_epoch))
                {
                    self.set_lease_window(&mut st, expiry.saturating_sub(activity));
                }
                store.update_step(&st)?;
                // N4: renew the resource leases of this step as well.
                for name in Self::uses_of_step(store, &st) {
                    if let Some(def) = self.config.board.resources.resources.get(&name) {
                        let exp = self.clock.plus_seconds(def.lease_minutes * 60);
                        store.set_resource_lease_expiry(&st.id, &exp)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// N4: the resources a step's pinned flow entry declares via `uses`.
    fn uses_of_step(store: &dyn Store, step: &Step) -> Vec<String> {
        let Some(flow) = Self::flow_of_run(store, &step.run_id) else {
            return vec![];
        };
        match nth(&flow.flow, step.flow_index) {
            Some(crate::config::workflows::FlowEntry::Step(se)) => se
                .uses
                .as_ref()
                .and_then(|u| u.as_array())
                .map_or_else(Vec::new, |a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                }),
            Some(
                crate::config::workflows::FlowEntry::Gate(_)
                | crate::config::workflows::FlowEntry::File(_)
                | crate::config::workflows::FlowEntry::Land(_),
            )
            | None => vec![],
        }
    }

    /// N4: acquire every resource the step uses, all-or-nothing (the caller
    /// runs inside one transaction). Ok(false) means at least one resource is
    /// at capacity and nothing was acquired.
    fn acquire_resources(
        &self,
        store: &dyn Store,
        step: &Step,
        now: &str,
    ) -> Result<bool, EngineError> {
        let uses = Self::uses_of_step(store, step);
        match super::eligibility::resource_availability(
            self,
            store,
            step,
            now,
            &uses,
            &std::collections::HashMap::new(),
            None,
        )? {
            super::eligibility::Resource::Free => {}
            super::eligibility::Resource::Busy => return Ok(false),
            super::eligibility::Resource::Unknown(name) => {
                return Err(err(
                    "unknown_resource",
                    &format!("Step uses resource '{name}' which is not in resources.yaml."),
                    "Add it to .hboard/resources.yaml or remove the uses entry.",
                ));
            }
        }
        for name in &uses {
            let def = self
                .config
                .board
                .resources
                .resources
                .get(name)
                .ok_or_else(|| {
                    err(
                        "unknown_resource",
                        &format!("Step uses resource '{name}' which is not in resources.yaml."),
                        "Add it to .hboard/resources.yaml or remove the uses entry.",
                    )
                })?;
            store.create_resource_lease(&ResourceLease {
                resource: name.clone(),
                step_id: step.id.clone(),
                acquired_at: now.to_string(),
                expires_at: self.clock.plus_seconds(def.lease_minutes * 60),
            })?;
        }
        Ok(true)
    }

    /// N4: release every resource lease held by steps of one record.
    fn release_resources_of_record(
        &self,
        store: &dyn Store,
        record_id: &str,
    ) -> Result<(), EngineError> {
        for state in ["leased", "verifying", "queued", "needs_check"] {
            for st in store.list_steps_by_state(&self.config.project, state)? {
                if st.record_id == record_id {
                    store.delete_resource_leases_for_step(&st.id)?;
                }
            }
        }
        Ok(())
    }

    /// `claim_next`: pick the oldest queued step for the session's role/team.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn claim_next(
        &self,
        session_id: &str,
        record_id: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.claim_next_inner(store, session_id, record_id, key))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "claim is one transaction; splitting it splits the order of the writes"
    )]
    fn claim_next_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        record_id: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::idempotent_result(store, key, Some(session_id))? {
            return Ok(r);
        }
        let sess = self.session(store, session_id)?;
        let domains = self.effective_session_domains(store, session_id)?;
        if let Some(id) = record_id {
            if let Some(record) = optional_record(store, id)? {
                let item_domains = self.item_domains(&record);
                if !crate::config::domains::session_may_claim(&domains, item_domains) {
                    return Err(err(
                        "domain_not_held",
                        &format!(
                            "Item domains [{}] are not all held by session domains [{}].",
                            item_domains.join(", "),
                            domains.join(", "),
                        ),
                        "Use a session that holds every item domain.",
                    ));
                }
            }
        }
        self.renew_leases(store, session_id)?;

        // Per-harness cap.
        let leased = store.list_steps_by_state(&self.config.project, "leased")?;
        let held = to_i64_len(
            leased
                .iter()
                .filter(|s| s.lease_owner.as_deref() == Some(session_id))
                .count(),
        );
        if super::eligibility::at_lease_cap(self, held) {
            return Err(err(
                "harness_limit",
                &format!(
                    "This harness already holds {} leased steps (limit {}).",
                    held, self.config.lease.max_leased_per_harness
                ),
                "Submit or let a lease lapse before claiming more.",
            ));
        }

        let queued = store.list_queued_steps(&self.config.project, &sess.role, &sess.team)?;
        // Bug B2: a candidate blocked by spec_rows_approved must not abort the
        // whole search; remember the first such error and keep looking.
        let mut blocked_err: Option<EngineError> = None;
        let mut dependency_wait = None;
        for mut step in queued {
            // Read-only filters shared with peek_work. Resource acquisition
            // stays the next step, including the DN-92 older-waiter check.
            match super::eligibility::select_queued(self, store, &step, record_id, &domains)? {
                super::eligibility::QueuedSelect::Open => {}
                super::eligibility::QueuedSelect::PassOver => continue,
                super::eligibility::QueuedSelect::Blocked(block) => {
                    if let Some(next) = super::eligibility::dependency_next(block.as_ref()) {
                        dependency_wait.get_or_insert(next);
                    } else if blocked_err.is_none() {
                        blocked_err = block;
                    }
                    continue;
                }
            }
            // N4: resources are acquired all-or-nothing; a full resource
            // leaves the step queued for a later claim.
            let now_str = self.now();
            if !self.acquire_resources(store, &step, &now_str)? {
                if blocked_err.is_none() {
                    blocked_err = Some(err(
                        "resource_busy",
                        "A resource this step uses is at capacity.",
                        "Wait for a lease to be released or expire.",
                    ));
                }
                continue;
            }
            // Independence: verifier must not be same family as the actual
            // submitter (D5; checked at claim for reviewer steps).
            if self.claim_same_family(store, &step, &sess.role, &sess.model_family)? {
                store.delete_resource_leases_for_step(&step.id)?;
                if dependency_wait.is_none() {
                    return Err(err(
                        "same_family",
                        &format!(
                            "Verifier family '{}' equals builder family; independence required.",
                            sess.model_family
                        ),
                        "Wait for a verifier from a different model family.",
                    ));
                }
                continue;
            }
            let canon = self.freeze_claim_bar(store, &step, session_id)?;
            let lease_secs = if step.role == "builder" {
                self.config.lease.lease_build_secs
            } else {
                self.config.lease.lease_review_secs
            };
            step.state = "leased".into();
            step.lease_owner = Some(session_id.to_string());
            self.set_lease_window(&mut step, lease_secs);
            store.update_step(&step)?;
            crate::failpoint!("claim_next_mid");
            let mut result = serde_json::json!({
                "step_id": step.id,
                "record_id": step.record_id,
                "role": step.role,
                "flow_index": step.flow_index,
                "lease_expires_at": step.lease_expires_at,
            });
            canon::inject(&mut result, canon);
            self.log_event(
                store,
                &self.config.project,
                Some(&step.record_id),
                Some(&step.id),
                Some(session_id),
                "claim",
                Some(key),
                Some(&result.to_string()),
            )?;
            return Ok(result);
        }
        // D4: a verifying step is offered to the verification role of the
        // pinned flow; the claim leases it, the state stays "verifying".
        let verifying = store.list_steps_by_state(&self.config.project, "verifying")?;
        for mut step in verifying {
            match super::eligibility::select_verifying(
                self, store, &step, &sess.role, &sess.team, record_id, &domains,
            )? {
                super::eligibility::VerifyingSelect::Open => {}
                super::eligibility::VerifyingSelect::Waiting(next) => {
                    dependency_wait.get_or_insert(next);
                    continue;
                }
                super::eligibility::VerifyingSelect::PassOver
                | super::eligibility::VerifyingSelect::Held => continue,
            }
            // N4: same all-or-nothing acquisition for verification steps.
            let now_str = self.now();
            if !self.acquire_resources(store, &step, &now_str)? {
                if blocked_err.is_none() {
                    blocked_err = Some(err(
                        "resource_busy",
                        "A resource this step uses is at capacity.",
                        "Wait for a lease to be released or expire.",
                    ));
                }
                continue;
            }
            step.lease_owner = Some(session_id.to_string());
            self.set_lease_window(&mut step, self.config.lease.lease_review_secs);
            store.update_step(&step)?;
            let mut result = serde_json::json!({
                "step_id": step.id,
                "record_id": step.record_id,
                "role": step.role,
                "state": "verifying",
                "flow_index": step.flow_index,
                "lease_expires_at": step.lease_expires_at,
            });
            let record = store.get_record(&step.record_id)?;
            canon::inject(&mut result, canon::frozen_canon(store, &record)?);
            self.log_event(
                store,
                &self.config.project,
                Some(&step.record_id),
                Some(&step.id),
                Some(session_id),
                "claim",
                Some(key),
                Some(&result.to_string()),
            )?;
            return Ok(result);
        }
        // Nothing was claimable. A guard on this session's own queue is a
        // reason, not a bare null. Other errors (a busy resource) stay errors.
        if let Some(next) = dependency_wait {
            return Ok(serde_json::json!({
                "step_id": null,
                "reason": "blocked_by:dependency",
                "next": next,
            }));
        }
        if let Some(e) = blocked_err {
            if let Some(clause) = blocked_clause(&e) {
                return Ok(serde_json::json!({
                    "step_id": null,
                    "reason": format!("blocked_by:{clause}"),
                }));
            }
            return Err(e);
        }
        let reason = self.idle_claim_reason(store, &sess, &domains)?;
        Ok(serde_json::json!({ "step_id": null, "reason": reason }))
    }

    /// Why this session's own queue is empty. Other projects and domains the
    /// session does not hold are ignored, so the string cannot name them.
    fn idle_claim_reason(
        &self,
        store: &dyn Store,
        session: &crate::store::Session,
        domains: &[String],
    ) -> Result<String, EngineError> {
        let waiting = store.list_steps_by_state(&self.config.project, "awaiting_approval")?;
        for step in &waiting {
            if step.team != session.team {
                continue;
            }
            if self.step_in_claim_scope(store, step, domains)? {
                return Ok("awaiting_human_gate".into());
            }
        }
        let queued = store.list_steps_by_state(&self.config.project, "queued")?;
        for step in &queued {
            if step.role != session.role || step.team == session.team {
                continue;
            }
            if self.step_in_claim_scope(store, step, domains)? {
                return Ok("no_team_match".into());
            }
        }
        Ok("no_work".into())
    }

    fn step_in_claim_scope(
        &self,
        store: &dyn Store,
        step: &Step,
        domains: &[String],
    ) -> Result<bool, EngineError> {
        let Some(record) = optional_record(store, &step.record_id)? else {
            return Ok(false);
        };
        if record.project != self.config.project {
            return Ok(false);
        }
        Ok(crate::config::domains::session_may_claim(
            domains,
            self.item_domains(&record),
        ))
    }

    fn freeze_claim_bar(
        &self,
        store: &dyn Store,
        step: &Step,
        session_id: &str,
    ) -> Result<Option<serde_json::Value>, EngineError> {
        let mut record = store.get_record(&step.record_id)?;
        if record.frozen_digest.is_some() {
            return Ok(canon::frozen_canon(store, &record)?);
        }
        let canon = (record.kind == "task")
            .then(|| self.select_canon(store, &record))
            .transpose()?;
        let digest = canon::bar_digest(&record, canon.as_ref());
        record.frozen_digest = Some(digest.clone());
        record.version += 1;
        record.updated_at = self.now();
        store.update_record(&record)?;
        let mut payload = serde_json::json!({"digest": digest});
        if let (Some(selection), Some(object)) = (&canon, payload.as_object_mut()) {
            object.insert("canon".into(), selection.clone());
        }
        self.log_event(
            store,
            &record.project,
            Some(&record.id),
            Some(&step.id),
            Some(session_id),
            "freeze",
            None,
            Some(&payload.to_string()),
        )?;
        Ok(canon)
    }

    pub(crate) fn claim_same_family(
        &self,
        store: &dyn Store,
        step: &Step,
        role: &str,
        family: &str,
    ) -> Result<bool, EngineError> {
        if !self
            .config
            .independent_roles
            .iter()
            .any(|name| name == role)
        {
            return Ok(false);
        }
        let previous = Self::submitter_family_of(store, step)
            .or(self.builder_family_of(store, &step.record_id)?);
        Ok(previous.is_some_and(|previous| previous == family))
    }

    /// Find the model family of the builder of a record (from verdicts or step history).
    fn builder_family_of(
        &self,
        store: &dyn Store,
        record_id: &str,
    ) -> Result<Option<String>, EngineError> {
        let verdicts = store.list_verdicts_for_record(record_id)?;
        for v in verdicts {
            if let Ok(s) = store.get_session(&v.verifier_session) {
                // The verifier session's counterpart builder: look for the step's builder session.
                let _ = s;
            }
        }
        // Look at steps: find a leased/verifying/accepted step whose role is builder and get its owner session family.
        for state in ["leased", "verifying", "accepted"] {
            for st in store.list_steps_by_state(&self.config.project, state)? {
                if st.record_id == record_id && st.role == "builder" {
                    if let Some(owner) = &st.lease_owner {
                        if let Ok(s) = store.get_session(owner) {
                            return Ok(Some(s.model_family));
                        }
                    }
                }
            }
        }
        Ok(None)
    }

    /// D2: parse the pinned workflow snapshot of a run. None when the run or
    /// the snapshot is missing (legacy rows): callers fall back to the fixed
    /// build-then-review behavior.
    fn flow_of_run(
        store: &dyn Store,
        run_id: &str,
    ) -> Option<crate::config::workflows::WorkflowFile> {
        let run = store.get_run(run_id).ok()?;
        if run.yaml_snapshot.is_empty() {
            return None;
        }
        serde_json::from_str(&run.yaml_snapshot).ok()
    }

    /// D4: entry j is a verification stage when it is a step entry whose role
    /// has `independent_of` and which directly follows another step entry.
    fn is_verification_entry(
        &self,
        flow: &[crate::config::workflows::FlowEntry],
        j: usize,
    ) -> bool {
        let Some(prev) = j.checked_sub(1) else {
            return false;
        };
        match (flow.get(j), flow.get(prev)) {
            (
                Some(crate::config::workflows::FlowEntry::Step(se)),
                Some(crate::config::workflows::FlowEntry::Step(_)),
            ) => {
                let role = se.step.split('.').next().unwrap_or("");
                self.config
                    .board
                    .roles
                    .roles
                    .get(role)
                    .and_then(|r| r.independent_of.as_ref())
                    .is_some()
            }
            (
                Some(
                    crate::config::workflows::FlowEntry::Step(_)
                    | crate::config::workflows::FlowEntry::Gate(_)
                    | crate::config::workflows::FlowEntry::File(_)
                    | crate::config::workflows::FlowEntry::Land(_),
                )
                | None,
                Some(
                    crate::config::workflows::FlowEntry::Step(_)
                    | crate::config::workflows::FlowEntry::Gate(_)
                    | crate::config::workflows::FlowEntry::File(_)
                    | crate::config::workflows::FlowEntry::Land(_),
                )
                | None,
            ) => false,
        }
    }

    /// D4: the verification stage of the step at `flow_index`, if the next entry
    /// is one. Roles are not pinned (D2): `independent_of` is read live.
    fn verification_entry<'a>(
        &self,
        flow: &'a [crate::config::workflows::FlowEntry],
        idx: i64,
    ) -> Option<&'a crate::config::workflows::StepEntry> {
        let j = idx
            .checked_add(1)
            .and_then(|next| usize::try_from(next).ok())?;
        if j < flow.len() && self.is_verification_entry(flow, j) {
            if let Some(crate::config::workflows::FlowEntry::Step(se)) = flow.get(j) {
                return Some(se);
            }
        }
        None
    }

    /// D6: the loop limit of a producing step is the `max_loops` of its
    /// verification entry when it has one, else its own entry's `max_loops`.
    fn max_loops_for(&self, flow: &[crate::config::workflows::FlowEntry], idx: i64) -> i64 {
        if let Some(ve) = self.verification_entry(flow, idx) {
            return ve.max_loops;
        }
        match nth(flow, idx) {
            Some(crate::config::workflows::FlowEntry::Step(se)) => se.max_loops,
            Some(
                crate::config::workflows::FlowEntry::Gate(_)
                | crate::config::workflows::FlowEntry::File(_)
                | crate::config::workflows::FlowEntry::Land(_),
            )
            | None => 3,
        }
    }

    /// The session that last submitted this step (D5), from `payload_json`.
    fn submitter_of(step: &Step) -> Option<String> {
        let p = step.payload_json.as_ref()?;
        let v: serde_json::Value = serde_json::from_str(p).ok()?;
        v.get("submitter")
            .and_then(|s| s.as_str())
            .map(std::string::ToString::to_string)
    }

    /// The loop base stored in the step payload (D6), default 0.
    fn loop_base_of(step: &Step) -> i64 {
        step.payload_json
            .as_ref()
            .and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok())
            .and_then(|v| v.get("loop_base").and_then(serde_json::Value::as_i64))
            .unwrap_or(0)
    }

    /// D5: the model family of the session that last submitted the step.
    ///
    /// A named submitter with no session, including the owner, has no family.
    /// Only a legacy row with no submitter falls back to the lease owner.
    fn submitter_family_of(store: &dyn Store, step: &Step) -> Option<String> {
        if let Some(sid) = Self::submitter_of(step) {
            return store
                .get_session(&sid)
                .ok()
                .map(|session| session.model_family);
        }
        step.lease_owner.as_deref().and_then(|owner| {
            store
                .get_session(owner)
                .ok()
                .map(|session| session.model_family)
        })
    }

    /// Advance a run past an accepted step: create the next real step, or mark
    /// the run done at the end of the flow. Verification entries never get a
    /// step (D4). Gate/file/land entries are handled by C7; until then they
    /// leave the run running with an `entry_pending` event.
    #[expect(
        clippy::too_many_lines,
        reason = "advancing a run is one pass over the flow; splitting it splits that pass"
    )]
    fn advance_run(&self, store: &dyn Store, step: &Step) -> Result<(), EngineError> {
        let Some(flow) = Self::flow_of_run(store, &step.run_id) else {
            return Ok(());
        };
        let Ok(run) = store.get_run(&step.run_id) else {
            return Ok(());
        };
        let mut j = step.flow_index + 1;
        loop {
            while usize::try_from(j).is_ok_and(|index| {
                index < flow.flow.len() && self.is_verification_entry(&flow.flow, index)
            }) {
                j += 1;
            }
            let Some(entry) = nth(&flow.flow, j) else {
                store.update_run_state(&run.id, "done")?;
                let mut rec = store.get_record(&step.record_id)?;
                // A gate's then.status (e.g. approved) set at decide time wins.
                if rec.status == "open" {
                    rec.status = "done".into();
                    rec.updated_at = self.now();
                    store.update_record(&rec)?;
                }
                self.log_event(
                    store,
                    &self.config.project,
                    Some(&rec.id),
                    Some(&step.id),
                    None,
                    "run_done",
                    None,
                    Some(&serde_json::json!({"run_id": run.id}).to_string()),
                )?;
                return Ok(());
            };
            match entry {
                crate::config::workflows::FlowEntry::Step(se) => {
                    // Gate guards are evaluated when the entry is reached.
                    let mut rec = store.get_record(&step.record_id)?;
                    for g in &se.requires {
                        if g == super::guards::HUMAN_APPROVE || g == super::guards::VERIFIER_ACCEPT
                        {
                            let accepted_gates: Vec<Step> = store
                                .list_steps_by_state(&self.config.project, "accepted")?
                                .into_iter()
                                .filter(|s| s.record_id == step.record_id)
                                .collect();
                            let mut last_verdict = None;
                            for v in store.list_verdicts_for_record(&step.record_id)? {
                                if v.step_id == step.id {
                                    last_verdict = Some(v);
                                }
                            }
                            let gctx = super::guards::GuardCtx {
                                record: Some(&rec),
                                step: Some(step),
                                last_verdict: last_verdict.as_ref(),
                                bar_digest: rec.frozen_digest.as_deref(),
                                accepted_gates,
                                ..super::guards::GuardCtx::empty(store, &self.config.project)
                            };
                            if let Err(f) = super::guards::evaluate(g, &gctx) {
                                let h = crate::store::Hold {
                                    target: rec.id.clone(),
                                    reason: f.code.clone(),
                                    who: "engine".into(),
                                    since: self.now(),
                                };
                                store.set_hold(&h)?;
                                store.update_run_state(&run.id, "held")?;
                                rec.updated_at = self.now();
                                store.update_record(&rec)?;
                                self.log_event(
                                store,
                                &self.config.project,
                                Some(&rec.id),
                                Some(&step.id),
                                None,
                                "guard_failed",
                                None,
                                Some(
                                    &serde_json::json!({"guard": g, "code": f.code, "rule": f.rule})
                                        .to_string(),
                                ),
                            )?;
                                return Ok(());
                            }
                        }
                    }
                    let role = se.step.split('.').next().unwrap_or("").to_string();
                    let new = Step {
                        id: self.uid("step"),
                        run_id: run.id.clone(),
                        record_id: step.record_id.clone(),
                        flow_index: j,
                        name: se.step.clone(),
                        role,
                        team: step.team.clone(),
                        state: "queued".into(),
                        attempt: 0,
                        max_attempts: self.max_loops_for(&flow.flow, j),
                        lease_owner: None,
                        lease_expires_at: None,
                        last_activity_at: None,
                        next_run_at: None,
                        commit_sha: None,
                        payload_json: None,
                    };
                    store.create_step(&new)?;
                    self.log_event(
                    store,
                    &self.config.project,
                    Some(&new.record_id),
                    Some(&new.id),
                    None,
                    "step_created",
                    None,
                    Some(
                        &serde_json::json!({"run_id": run.id, "flow_index": j, "name": new.name})
                            .to_string(),
                    ),
                )?;
                    return Ok(());
                }
                crate::config::workflows::FlowEntry::Gate(g) => {
                    // D10: reaching a gate creates a human step in
                    // awaiting_approval plus an Approval row with an auto-written
                    // summary. Gate steps are never offered by claim_next.
                    self.check_approval_limit(store)?;
                    let gate_step = Step {
                        id: self.uid("step"),
                        run_id: run.id.clone(),
                        record_id: step.record_id.clone(),
                        flow_index: j,
                        name: format!("gate:{}", g.gate),
                        role: "human".into(),
                        team: step.team.clone(),
                        state: "awaiting_approval".into(),
                        attempt: 0,
                        max_attempts: 1,
                        lease_owner: None,
                        lease_expires_at: None,
                        last_activity_at: None,
                        next_run_at: None,
                        commit_sha: None,
                        payload_json: None,
                    };
                    store.create_step(&gate_step)?;
                    let rec = store.get_record(&step.record_id)?;
                    let fields: serde_json::Value =
                        serde_json::from_str(&rec.fields_json).unwrap_or(serde_json::Value::Null);
                    let title = fields
                        .get("title")
                        .and_then(|t| t.as_str())
                        .unwrap_or("")
                        .to_string();
                    let evidence = step
                        .payload_json
                        .as_ref()
                        .and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok())
                        .and_then(|v| v.get("evidence").cloned())
                        .unwrap_or(serde_json::Value::Null);
                    let private = rec.kind == "memory";
                    let summary = serde_json::json!({
                        "record_id": rec.id,
                        "title": if private { "" } else { &title },
                        "evidence": if private { serde_json::Value::Null } else { evidence },
                        "run_id": run.id,
                        "workflow": run.workflow,
                        "gate": g.gate,
                        "step_name": gate_step.name,
                    })
                    .to_string();
                    let approval = self.pending_approval(&gate_step.id, &summary);
                    store.create_approval(&approval)?;
                    // The owner is shown this proposal, so capture it now.
                    if gate_step.name.starts_with("gate:") {
                        self.capture_product_gate(store, &approval.id, &gate_step)?;
                        self.capture_pm_gate(store, &gate_step, &approval.id)?;
                    }
                    self.log_event(
                    store,
                    &self.config.project,
                    Some(&rec.id),
                    Some(&gate_step.id),
                    None,
                    "gate_reached",
                    None,
                    Some(
                        &serde_json::json!({"approval_id": approval.id, "gate": g.gate, "summary": summary})
                            .to_string(),
                    ),
                )?;
                    return Ok(());
                }
                crate::config::workflows::FlowEntry::File(f) => {
                    let source = store.get_record(&step.record_id)?;
                    let domains = self.item_domains(&source);
                    // The previous step's evidence must be a JSON object with an
                    // items array (checked at submit as bad_evidence); here, one
                    // record per item plus start_run, all in this transaction.
                    let evidence = step
                        .payload_json
                        .as_ref()
                        .and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok())
                        .and_then(|v| {
                            v.get("evidence")
                                .and_then(|e| e.as_str())
                                .map(std::string::ToString::to_string)
                        })
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                        .unwrap_or(serde_json::Value::Null);
                    let items = evidence
                        .get("items")
                        .and_then(|i| i.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let mut filed = vec![];
                    let inherited: std::collections::BTreeSet<_> =
                        domains.iter().map(String::as_str).collect();
                    for item in &items {
                        if let Some(supplied) = item.get("domains") {
                            let supplied = supplied.as_array().and_then(|values| {
                                values
                                    .iter()
                                    .map(serde_json::Value::as_str)
                                    .collect::<Option<std::collections::BTreeSet<_>>>()
                            });
                            if supplied.as_ref() != Some(&inherited) {
                                return Err(err(
                                    "invalid_domains",
                                    "Workflow file items must inherit the source's domain set.",
                                    "Omit item domains or supply exactly the source's domains.",
                                ));
                            }
                        }
                    }
                    self.require_domain_grants(domains, None, Some(&f.file.kind))?;
                    for (n, item) in items.iter().enumerate() {
                        let title = item.get("title").and_then(|t| t.as_str()).unwrap_or("");
                        let criterion =
                            item.get("criterion").and_then(|c| c.as_str()).unwrap_or("");
                        let cited: Vec<String> = item
                            .get("cited")
                            .and_then(|c| c.as_array())
                            .map_or_else(Vec::new, |a| {
                                a.iter()
                                    .filter_map(|x| {
                                        x.as_str().map(std::string::ToString::to_string)
                                    })
                                    .collect()
                            });
                        let rec = Record {
                            id: format!("{}#{}", self.config.project, self.uid("rec")),
                            project: self.config.project.clone(),
                            kind: f.file.kind.clone(),
                            status: "open".into(),
                            fields_json: serde_json::json!({
                                "title": title, "criterion": criterion, "cited": cited,
                            })
                            .to_string(),
                            links_json: serde_json::json!([step.record_id]).to_string(),
                            team: None,
                            workflow: Some(f.file.into.clone()),
                            run_id: None,
                            frozen_digest: None,
                            hold_json: None,
                            version: 1,
                            created_at: self.now(),
                            updated_at: self.now(),
                            domains: domains.to_vec(),
                        };
                        store.create_record(&rec)?;
                        let r = self.start_run_inner(
                            store,
                            &rec.id,
                            &f.file.into,
                            &format!("{}:file:{}", run.id, n),
                        )?;
                        filed.push(r);
                    }
                    self.log_event(
                    store,
                    &self.config.project,
                    Some(&step.record_id),
                    Some(&step.id),
                    None,
                    "filed",
                    None,
                    Some(
                        &serde_json::json!({"run_id": run.id, "flow_index": j, "into": f.file.into, "items": filed.len()})
                            .to_string(),
                    ),
                )?;
                    // A file entry does not stop the run: keep advancing.
                    j += 1;
                }
                crate::config::workflows::FlowEntry::Land(l) => {
                    // C7: reaching a land entry only requests the landing; the
                    // proof/conflict handling is N5 (see docs/KNOWN_GAPS.md).
                    store.update_run_state(&run.id, "awaiting_landing")?;
                    self.log_event(
                    store,
                    &self.config.project,
                    Some(&step.record_id),
                    Some(&step.id),
                    None,
                    "landing_requested",
                    None,
                    Some(
                        &serde_json::json!({"run_id": run.id, "flow_index": j, "by": l.land.by})
                            .to_string(),
                    ),
                )?;
                    return Ok(());
                }
            }
        }
    }

    /// heartbeat: renew the lease.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn heartbeat(
        &self,
        session_id: &str,
        step_id: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.heartbeat_inner(store, session_id, step_id, key))
    }

    fn heartbeat_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        step_id: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        let _sess = self.session(store, session_id)?;
        self.renew_leases(store, session_id)?;
        let step = store
            .get_step(step_id)
            .map_err(|_err| err("no_step", "No such step.", "Check the step id."))?;
        if step.lease_owner.as_deref() != Some(session_id) {
            return Err(err(
                "not_holder",
                "Only the lease holder can heartbeat.",
                "Claim the step first.",
            ));
        }
        let result = serde_json::json!({ "lease_expires_at": step.lease_expires_at });
        self.log_event(
            store,
            &self.config.project,
            Some(&step.record_id),
            Some(&step.id),
            Some(session_id),
            "heartbeat",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// submit: move leased -> verifying, record commit. Refused if bar changed.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn submit(
        &self,
        session_id: &str,
        step_id: &str,
        commit: &str,
        evidence: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.submit_inner(store, session_id, step_id, commit, evidence, key))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "submit is one transaction; splitting it splits the order of the writes"
    )]
    fn submit_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        step_id: &str,
        commit: &str,
        evidence: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        let cleaned = sanitize_text(evidence);
        if duplicate_object_keys(&cleaned) {
            return Err(err(
                "tags_owner_only",
                "Only the owner can write tags.",
                "Leave tags unset so the owner can manage them.",
            ));
        }
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&cleaned) {
            let value = documents::sanitize_value(&value);
            super::pm::reject_role_tags(&value).map_err(|failure| pm_err(&failure))?;
        }
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        // H2: evidence size limit; sanitize before storing.
        Self::limit_bytes(evidence, self.config.limits.max_text_bytes, "evidence")?;
        let evidence = sanitize_text(evidence);
        let sess = self.session(store, session_id)?;
        self.renew_leases(store, session_id)?;
        let mut step = store
            .get_step(step_id)
            .map_err(|_err| err("no_step", "No such step.", "Check the step id."))?;
        if step.state != "leased" || step.lease_owner.as_deref() != Some(session_id) {
            return Err(err(
                "not_holder",
                "Only the lease holder can submit.",
                "Claim the step first.",
            ));
        }
        let rec = store.get_record(&step.record_id)?;
        if rec.kind == "papercut" {
            return Err(err(
                "papercut_triage_required",
                "Use request_approval to finish papercut triage.",
                "Send the triage summary with request_approval.",
            ));
        }
        self.require_submit_grants(&sess.role, &rec)?;
        if let Some(d) = &rec.frozen_digest {
            let canon = canon::frozen_canon(store, &rec)?;
            let current = canon::bar_digest(&rec, canon.as_ref());
            if &current != d {
                return Err(err(
                    "bar_changed",
                    "The frozen bar changed since claim.",
                    "The record was refrozen; claim again.",
                ));
            }
        }
        let flow = Self::flow_of_run(store, &step.run_id);
        // D4: legacy rows without a pinned flow also go to verification.
        let needs_verification = flow
            .as_ref()
            .is_none_or(|f| self.verification_entry(&f.flow, step.flow_index).is_some());
        if needs_verification && commit.trim().is_empty() {
            return Err(err(
                "no_commit",
                "A commit is required for a step that goes to verification.",
                "Retry submit with commit set to the exact commit hash.",
            ));
        }
        // Guards: evaluate the pinned entry's requires before any write.
        // tests_pass failure is an error with no state change; a failed gate
        // guard (human.approve, verifier.accept) holds the run.
        let step_entry = flow
            .as_ref()
            .and_then(|f| nth(&f.flow, step.flow_index))
            .and_then(|e| match e {
                crate::config::workflows::FlowEntry::Step(se) => Some(se),
                crate::config::workflows::FlowEntry::Gate(_)
                | crate::config::workflows::FlowEntry::File(_)
                | crate::config::workflows::FlowEntry::Land(_) => None,
            });
        // C7: a step directly followed by a file entry must submit evidence
        // with a valid items array; otherwise bad_evidence, no state change.
        if let Some(flow) = &flow {
            if let Some(crate::config::workflows::FlowEntry::File(_)) = step
                .flow_index
                .checked_add(1)
                .and_then(|next| nth(&flow.flow, next))
            {
                let ok = serde_json::from_str::<serde_json::Value>(&evidence)
                    .ok()
                    .and_then(|v| v.get("items").and_then(|i| i.as_array()).cloned())
                    .is_some_and(|items| {
                        items.iter().all(|it| {
                            it.get("title").and_then(|t| t.as_str()).is_some()
                                && it.get("criterion").and_then(|c| c.as_str()).is_some()
                        })
                    });
                if !ok {
                    return Err(err(
                        "bad_evidence",
                        "A step followed by a file entry must submit evidence as a JSON object with an items array of {title, criterion, cited?}.",
                        "Submit {\"items\": [{\"title\": ..., \"criterion\": ..., \"cited\": [...]}]}.",
                    ));
                }
            }
        }
        if let Some(se) = step_entry {
            let role_check = self
                .config
                .board
                .roles
                .roles
                .get(&step.role)
                .and_then(|r| r.check.clone());
            for g in &se.requires {
                let gctx = super::guards::GuardCtx {
                    record: Some(&rec),
                    evidence: Some(&evidence),
                    role_check: role_check.as_deref(),
                    step: Some(&step),
                    ..super::guards::GuardCtx::empty(store, &self.config.project)
                };
                if let Err(f) = super::guards::evaluate(g, &gctx) {
                    if f.code.starts_with("guard_failed:") {
                        let h = crate::store::Hold {
                            target: rec.id.clone(),
                            reason: f.code.clone(),
                            who: session_id.to_string(),
                            since: self.now(),
                        };
                        store.set_hold(&h)?;
                        // N4: a held record releases its resource leases.
                        store.delete_resource_leases_for_step(&step.id)?;
                        if let Ok(run) = store.get_run(&step.run_id) {
                            store.update_run_state(&run.id, "held")?;
                        }
                        self.log_event(
                            store,
                            &self.config.project,
                            Some(&rec.id),
                            Some(&step.id),
                            Some(session_id),
                            "guard_failed",
                            None,
                            Some(
                                &serde_json::json!({"guard": g, "code": f.code, "rule": f.rule})
                                    .to_string(),
                            ),
                        )?;
                    }
                    return Err(err(&f.code, &f.rule, &f.next));
                }
            }
        }
        let new_state = if needs_verification {
            "verifying"
        } else {
            "accepted"
        };
        step.state = new_state.into();
        step.commit_sha = Some(commit.to_string());
        let evidence_digest = hex::encode(Sha256::digest(evidence.as_bytes()));
        let mut payload = serde_json::json!({ "evidence": evidence, "submitter": session_id });
        let lb = Self::loop_base_of(&step);
        if lb != 0 {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("loop_base".into(), lb.into());
            }
        }
        // N5: a landing failure and its conflict count survive the rework.
        if let Some(old) = step
            .payload_json
            .as_ref()
            .and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok())
        {
            for key in ["landing_failure", "landing_conflicts"] {
                if let (Some(v), Some(obj)) = (old.get(key), payload.as_object_mut()) {
                    obj.insert(key.to_string(), v.clone());
                }
            }
        }
        step.payload_json = Some(payload.to_string());
        store.update_step(&step)?;
        // N4: submitting releases the step's resource leases.
        store.delete_resource_leases_for_step(&step.id)?;
        // N3: leaving `leased` withdraws questions. The leftover lease_owner
        // on a verifying step is not a lease holder (I15 checks state).
        self.withdraw_live_questions(store, &step.id)?;
        crate::failpoint!("submit_mid");
        let result =
            serde_json::json!({ "step_id": step.id, "state": new_state, "commit": commit });
        let mut event_result = result.clone();
        if let Some(fields) = event_result.as_object_mut() {
            fields.insert(
                "evidence_digest".into(),
                serde_json::Value::String(evidence_digest),
            );
        }
        self.log_event(
            store,
            &self.config.project,
            Some(&step.record_id),
            Some(&step.id),
            Some(session_id),
            "submit",
            Some(key),
            Some(&event_result.to_string()),
        )?;
        if new_state == "accepted" {
            self.advance_run(store, &step)?;
        }
        Ok(result)
    }

    /// verify: verifier decision on a verifying (or `needs_check`) step.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    pub fn verify(
        &self,
        session_id: &str,
        step_id: &str,
        decision: &str,
        note: Option<&str>,
        reason_code: Option<&str>,
        failing_clause: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| {
            self.verify_inner(
                store,
                session_id,
                step_id,
                decision,
                note,
                reason_code,
                failing_clause,
                key,
            )
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "verify is one transaction; splitting it splits the order of the writes"
    )]
    fn verify_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        step_id: &str,
        decision: &str,
        note: Option<&str>,
        reason_code: Option<&str>,
        failing_clause: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        // H2: note size limit; sanitize before storing.
        if let Some(n) = note {
            Self::limit_bytes(n, self.config.limits.max_text_bytes, "note")?;
        }
        let note = note.map(sanitize_text);
        let sess = self.session(store, session_id)?;
        self.renew_leases(store, session_id)?;
        let mut step = store
            .get_step(step_id)
            .map_err(|_err| err("no_step", "No such step.", "Check the step id."))?;
        if step.state != "verifying" && step.state != "needs_check" {
            return Err(err(
                "wrong_state",
                &format!("Step is '{}', not verifying or needs_check.", step.state),
                "Submit first.",
            ));
        }
        let rec = store.get_record(&step.record_id)?;
        self.require_verify_grants(&rec)?;
        let commit = step.commit_sha.clone().unwrap_or_default();
        let digest = rec.frozen_digest.unwrap_or_default();

        // Independence checks. D5: self-verify and same-family are judged
        // against the session that actually submitted the step.
        let submitter = Self::submitter_of(&step);
        if submitter.as_deref() == Some(session_id)
            || (submitter.is_none() && step.lease_owner.as_deref() == Some(session_id))
        {
            return Err(err(
                "self_verify",
                "The submitter cannot verify its own step.",
                "A different session must verify.",
            ));
        }
        let flow = Self::flow_of_run(store, &step.run_id);
        let ver_role = flow
            .as_ref()
            .and_then(|f| self.verification_entry(&f.flow, step.flow_index))
            .map(|se| se.step.split('.').next().unwrap_or("").to_string());
        if let Some(role) = &ver_role {
            if role != &sess.role {
                return Err(err(
                    "wrong_role",
                    "Only the verification role can give a verdict on this step.",
                    "Use the role named on the verification entry.",
                ));
            }
        }
        let need_independence = self.config.independent_roles.contains(&sess.role)
            || ver_role.as_ref().is_some_and(|r| {
                self.config
                    .board
                    .roles
                    .roles
                    .get(r)
                    .and_then(|x| x.independent_of.as_ref())
                    .is_some()
            });
        if need_independence {
            let fam = Self::submitter_family_of(store, &step)
                .or(self.builder_family_of(store, &step.record_id)?);
            if let Some(bf) = fam {
                if bf == sess.model_family {
                    return Err(err(
                        "same_family",
                        "Verifier is in the submitter's model family.",
                        "A different model family must verify.",
                    ));
                }
            }
        }
        // Stale commit check.
        if commit.is_empty() {
            return Err(err(
                "no_commit",
                "No commit was submitted.",
                "The builder must submit first.",
            ));
        }
        // Validate before any write: normalise the decision, reject unknown
        // decisions, require failing_clause for a reject (bug B1).
        let decision = decision.to_lowercase();
        if !["accept", "reject", "blocked"].contains(&decision.as_str()) {
            return Err(err(
                "bad_decision",
                "Decision must be accept, reject or blocked.",
                "Use one of those three.",
            ));
        }
        if decision == "reject" && failing_clause.is_none() {
            return Err(err(
                "no_failing_clause",
                "A REJECT must name the failing clause.",
                "Quote the exact criterion line.",
            ));
        }
        // Duplicate verdict with the same decision -> return stored.
        if let Some(v) = store.find_verdict(&step.id, &commit, &decision)? {
            return Ok(
                serde_json::json!({ "step_id": step.id, "state": step.state, "verdict_id": v.id, "note": "stored verdict returned" }),
            );
        }

        let now = self.now();
        let verdict = Verdict {
            id: self.uid("verd"),
            step_id: step.id.clone(),
            record_id: step.record_id.clone(),
            decision: decision.clone(),
            reason_code: reason_code.map(std::string::ToString::to_string),
            failing_clause: failing_clause.map(std::string::ToString::to_string),
            note,
            commit_sha: commit,
            digest,
            verifier_session: session_id.to_string(),
            created_at: now.clone(),
        };
        store.create_verdict(&verdict)?;
        crate::failpoint!("verify_mid");

        let new_state: String = match decision.as_str() {
            "accept" => {
                step.state = "accepted".into();
                step.state.clone()
            }
            "reject" => {
                // D6: the loop count is the number of reject verdicts on this
                // step minus the loop base stored in the payload.
                let prev = store.list_verdicts_for_record(&step.record_id)?;
                let rejects = to_i64_len(
                    prev.iter()
                        .filter(|v| v.step_id == step.id && v.decision == "reject")
                        .count(),
                );
                let loop_base = Self::loop_base_of(&step);
                step.attempt = rejects;
                // D8: two rejects of the same failing clause hold the record.
                let clause = failing_clause.unwrap_or("");
                let same_clause = prev
                    .iter()
                    .filter(|v| {
                        v.decision == "reject" && v.failing_clause.as_deref() == Some(clause)
                    })
                    .count();
                if same_clause >= 2 {
                    let h = crate::store::Hold {
                        target: step.record_id.clone(),
                        reason: format!("clause rejected twice: {clause}"),
                        who: session_id.to_string(),
                        since: now.clone(),
                    };
                    store.set_hold(&h)?;
                }
                // within_loop_limit, evaluated from the table (D9).
                let within = super::guards::evaluate(
                    super::guards::WITHIN_LOOP_LIMIT,
                    &super::guards::GuardCtx {
                        reject_count: rejects,
                        loop_base,
                        max_loops: step.max_attempts,
                        ..super::guards::GuardCtx::empty(store, &self.config.project)
                    },
                );
                if within.is_ok() {
                    step.state = "queued".into();
                    step.lease_owner = None;
                    step.lease_expires_at = None;
                } else {
                    // D7: on_exhausted comes from the verification entry.
                    let ventry = flow
                        .as_ref()
                        .and_then(|f| self.verification_entry(&f.flow, step.flow_index));
                    let on_exhausted = ventry
                        .and_then(|se| se.on_exhausted.clone())
                        .unwrap_or_else(|| "fail".into());
                    let entry_name = ventry.map_or_else(|| step.name.clone(), |se| se.step.clone());
                    if on_exhausted == "human" {
                        let h = crate::store::Hold {
                            target: step.record_id.clone(),
                            reason: format!("loop_exhausted:{entry_name}"),
                            who: session_id.to_string(),
                            since: now,
                        };
                        store.set_hold(&h)?;
                        if let Ok(run) = store.get_run(&step.run_id) {
                            store.update_run_state(&run.id, "held")?;
                        }
                        step.state = "queued".into();
                        step.lease_owner = None;
                        step.lease_expires_at = None;
                    } else {
                        step.state = "failed".into();
                        if let Ok(run) = store.get_run(&step.run_id) {
                            store.update_run_state(&run.id, "failed")?;
                        }
                        let mut rec = store.get_record(&step.record_id)?;
                        rec.status = "failed".into();
                        rec.updated_at = self.now();
                        store.update_record(&rec)?;
                        // N2: successors of a failed record get a hold.
                        Self::hold_successors_of_failed(
                            store,
                            &self.config.project,
                            &rec.id,
                            &now,
                        )?;
                    }
                }
                step.state.clone()
            }
            "blocked" => {
                step.state = "needs_check".into();
                step.lease_owner = None;
                step.state.clone()
            }
            _ => unreachable!("decision validated above"),
        };
        store.update_step(&step)?;
        // N4: a verdict ends the verification hold on resources.
        store.delete_resource_leases_for_step(&step.id)?;
        // N3: the step has left `leased` (it was verifying).
        self.withdraw_live_questions(store, &step.id)?;
        let result = serde_json::json!({
            "step_id": step.id, "state": new_state, "verdict_id": verdict.id, "decision": decision,
        });
        self.log_event(
            store,
            &self.config.project,
            Some(&step.record_id),
            Some(&step.id),
            Some(session_id),
            "verify",
            Some(key),
            Some(&result.to_string()),
        )?;
        if decision == "accept" {
            self.advance_run(store, &step)?;
        }
        Ok(result)
    }

    /// `request_approval`: leased -> `awaiting_approval`.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn request_approval(
        &self,
        session_id: &str,
        step_id: &str,
        summary: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.request_approval_inner(store, session_id, step_id, summary, key))
    }

    fn request_approval_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        step_id: &str,
        summary: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        // H2: summary size limit, sanitize, and the pending-approval cap.
        Self::limit_bytes(summary, self.config.limits.max_text_bytes, "summary")?;
        let summary = sanitize_text(summary);
        let _sess = self.session(store, session_id)?;
        self.renew_leases(store, session_id)?;
        let mut step = store
            .get_step(step_id)
            .map_err(|_err| err("no_step", "No such step.", "Check the step id."))?;
        if step.state != "leased" || step.lease_owner.as_deref() != Some(session_id) {
            return Err(err(
                "not_holder",
                "Only the lease holder can request approval.",
                "Claim the step first.",
            ));
        }
        let record = store.get_record(&step.record_id)?;
        if record.kind == "papercut" {
            self.require_item_grants(&record, None, Some("papercut"))?;
        }
        if step.name.ends_with(".triage") && record.kind == "papercut" {
            return self.triage_papercut(store, &mut step, session_id, &summary, key);
        }
        self.check_approval_limit(store)?;
        let summary = if record.kind == "memory" {
            ""
        } else {
            &summary
        };
        let approval = self.pending_approval(&step.id, summary);
        store.create_approval(&approval)?;
        crate::failpoint!("request_approval_mid");
        step.state = "awaiting_approval".into();
        // I2: a lease owner exists only while leased (gate steps are created
        // the same way). The approval now waits on the person.
        step.lease_owner = None;
        step.lease_expires_at = None;
        store.update_step(&step)?;
        // N3: the failpoint stays before the state change. Withdraw after the
        // lease is cleared, in the same transaction.
        self.withdraw_live_questions(store, &step.id)?;
        let result = serde_json::json!({ "approval_id": approval.id, "step_id": step.id, "state": "awaiting_approval" });
        self.log_event(
            store,
            &self.config.project,
            Some(&step.record_id),
            Some(&step.id),
            Some(session_id),
            "request_approval",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// `decide_approval`: the person's decision on an approval (UI only).
    /// Gate steps (D10): approve accepts the step, writes then.status to the
    /// record and advances the run; decline holds the record with reason
    /// `approval_rejected`:<note> and holds the run. Other steps keep the
    /// `request_approval` behavior: back to queued (decline counts an attempt).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn decide_approval(
        &self,
        approval_id: &str,
        decision: &str,
        note: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        let mut promoted = false;
        let result = self.run_tx(|store| {
            let result = self.decide_approval_inner(store, approval_id, decision, note, key)?;
            if decision.eq_ignore_ascii_case("approve") {
                promoted = store.promote_approval_content(approval_id, self.clock.now_epoch())?;
                if promoted {
                    self.supersede_replaced_decision(store, approval_id)?;
                }
            }
            Ok(result)
        })?;
        if promoted {
            crate::failpoint!("content_approval_committed");
        }
        Ok(result)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "a decision is one transaction; splitting it splits the order of the writes"
    )]
    fn decide_approval_inner(
        &self,
        store: &dyn Store,
        approval_id: &str,
        decision: &str,
        note: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        let mut appr = store
            .get_approval(approval_id)
            .map_err(|_err| err("no_approval", "No such approval.", "Check the approval id."))?;
        let decision = decision.to_lowercase();
        if decision != "approve" && decision != "decline" {
            return Err(err(
                "bad_decision",
                "Decision must be approve or decline.",
                "Use approve or decline.",
            ));
        }
        if appr.state != "pending" {
            return Err(err(
                "already_decided",
                "This approval was already decided.",
                "Check the needs-you list.",
            ));
        }
        let mut step = store.get_step(&appr.step_id).map_err(|_err| {
            err(
                "no_step",
                "No step for this approval.",
                "Check the approval id.",
            )
        })?;
        let now = self.now();
        if decision == "approve" && step.name.starts_with("gate:") {
            self.stage_pm_gate(store, &step, &appr.id)?;
        }
        appr.state = if decision == "approve" {
            "approved".into()
        } else {
            "declined".into()
        };
        appr.decided_by = Some("person".into());
        appr.decided_at = Some(now);
        appr.note = note.map(std::string::ToString::to_string);
        if decision == "approve" {
            self.stage_product_revision(store, &appr.id, &step)?;
        }
        store.update_approval(&appr)?;
        crate::failpoint!("decide_mid");
        if step.name.starts_with("gate:") {
            if decision == "approve" {
                step.state = "accepted".into();
                store.update_step(&step)?;
                // then.status of the gate entry in the pinned flow.
                if let Some(flow) = Self::flow_of_run(store, &step.run_id) {
                    if let Some(crate::config::workflows::FlowEntry::Gate(g)) =
                        nth(&flow.flow, step.flow_index)
                    {
                        if let Some(then) = &g.then {
                            if !then.status.is_empty() {
                                let mut rec = store.get_record(&step.record_id)?;
                                rec.status.clone_from(&then.status);
                                rec.updated_at = self.now();
                                store.update_record(&rec)?;
                            }
                        }
                    }
                }
                let result = serde_json::json!({
                    "approval_id": appr.id, "state": appr.state, "step_id": step.id, "step_state": step.state,
                });
                self.log_event(
                    store,
                    &self.config.project,
                    Some(&step.record_id),
                    Some(&step.id),
                    None,
                    "gate_decision",
                    Some(key),
                    Some(&result.to_string()),
                )?;
                self.advance_run(store, &step)?;
                self.file_epic_tasks(store, &step)?;
                return Ok(result);
            }
            let reason = format!("approval_rejected:{}", note.unwrap_or(""));
            let h = crate::store::Hold {
                target: step.record_id.clone(),
                reason,
                who: "person".into(),
                since: self.now(),
            };
            store.set_hold(&h)?;
            if let Ok(run) = store.get_run(&step.run_id) {
                store.update_run_state(&run.id, "held")?;
            }
            let result = serde_json::json!({
                "approval_id": appr.id, "state": appr.state, "step_id": step.id, "step_state": step.state, "hold": h.reason,
            });
            self.log_event(
                store,
                &self.config.project,
                Some(&step.record_id),
                Some(&step.id),
                None,
                "gate_decision",
                Some(key),
                Some(&result.to_string()),
            )?;
            return Ok(result);
        }
        if decision == "approve" {
            step.state = "queued".into();
            step.lease_owner = None;
        } else {
            step.state = "queued".into();
            step.attempt += 1;
            step.lease_owner = None;
        }
        store.update_step(&step)?;
        let result = serde_json::json!({
            "approval_id": appr.id, "state": appr.state, "step_id": step.id, "step_state": step.state,
        });
        self.log_event(
            store,
            &self.config.project,
            Some(&step.record_id),
            Some(&step.id),
            None,
            "approval_decided",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// `record_learning`: store a learning record.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn record_learning(
        &self,
        session_id: &str,
        text: &str,
        record_id: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.record_learning_inner(store, session_id, text, record_id, key))
    }

    fn record_learning_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        text: &str,
        record_id: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        // H2: learning text limit; sanitize before storing.
        Self::limit_bytes(
            text,
            self.config.limits.max_criterion_bytes,
            "learning text",
        )?;
        let text = sanitize_text(text);
        let _sess = self.session(store, session_id)?;
        if let Some(id) = record_id {
            if let Some(record) = optional_record(store, id)? {
                self.require_item_grants(&record, None, Some("learning"))?;
            }
        }
        let now = self.now();
        let id = format!("{}#L{}", self.config.project, self.uid(""));
        let rec = Record {
            id: id.clone(),
            project: self.config.project.clone(),
            kind: "learning".into(),
            status: "open".into(),
            fields_json: serde_json::json!({ "text": text, "linked": record_id }).to_string(),
            links_json: "[]".into(),
            team: None,
            workflow: None,
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: now.clone(),
            updated_at: now,
            domains: self.record_domains(None)?,
        };
        store.create_record(&rec)?;
        let result = serde_json::json!({ "learning_id": id });
        self.log_event(
            store,
            &self.config.project,
            Some(&id),
            None,
            Some(session_id),
            "record_learning",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// `read_item`: read a record.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn read_item(&self, session_id: &str, record_id: &str) -> Result<CallResult, EngineError> {
        let store: &dyn Store = &*self.store;
        let session = self.session(store, session_id)?;
        self.renew_leases(store, session_id)?;
        self.run_tx(|store| {
            let mut rec = store
                .get_record(record_id)
                .map_err(|_err| err("no_record", "No such record.", "Check the record id."))?;
            if matches!(rec.kind.as_str(), "goal" | "memory") {
                self.require_held_domains(store, session_id, self.item_domains(&rec))?;
            }
            if rec.kind == "memory" {
                let Some(body) = Self::project_memory(store, &mut rec)? else {
                    return Err(err("no_record", "No approved memory note.", "Check the record id."));
                };
                rec.domains.clear();
                return Ok(serde_json::json!({"record": rec, "body": body, "verdicts": [], "questions": []}));
            }
            let verdicts = store.list_verdicts_for_record(record_id)?;
            let questions = store.list_questions_for_record(&self.config.project, record_id)?;
            let questions: Vec<Question> = questions
                .into_iter()
                .filter(|q| {
                    q.state != "open"
                        && (q.asked_by_session == session_id
                            || q.asked_by_role.as_deref() == Some(session.role.as_str()))
                })
                .collect();
            let mut canon = canon::frozen_canon(store, &rec)?;
            let domains = self.effective_session_domains(store, session_id)?;
            if !crate::config::domains::session_may_claim(&domains, self.item_domains(&rec)) {
                if let Some(selection) = &mut canon {
                    canon::omit_memory(selection);
                }
            }
            // Keep the existing tool payload while owner and export reads expose memberships.
            rec.domains.clear();
            let mut result = serde_json::json!({
                "record": rec,
                "verdicts": verdicts,
                "questions": questions,
            });
            if matches!(rec.kind.as_str(), "task" | "epic") {
                let notes: Vec<_> = store
                    .list_facts_for_record(record_id)?
                    .into_iter()
                    .filter(|fact| fact.kind == "note")
                    .collect();
                if let Some(object) = result.as_object_mut().filter(|_| !notes.is_empty()) {
                    object.insert("notes".into(), serde_json::json!(notes));
                }
            }
            // N5: failures from landing conflicts, and the step to land while
            // the run waits. Keys appear only when they have something to say.
            let steps = store.list_steps_for_record(record_id)?;
            let failures: Vec<serde_json::Value> = steps
                .iter()
                .filter_map(|s| {
                    let p: serde_json::Value =
                        serde_json::from_str(s.payload_json.as_deref()?).ok()?;
                    let text = p.get("landing_failure")?.as_str()?;
                    Some(serde_json::json!({
                        "step_id": s.id, "attempt": s.attempt, "failure": text,
                        "landing_conflicts": p.get("landing_conflicts").cloned()
                            .unwrap_or(serde_json::Value::Null),
                    }))
                })
                .collect();
            let awaiting: Option<String> = steps
                .iter()
                .filter(|s| s.state == "accepted")
                .filter(|s| {
                    store
                        .get_run(&s.run_id)
                        .is_ok_and(|r| r.state == "awaiting_landing")
                })
                .max_by_key(|s| s.flow_index)
                .map(|s| s.id.clone());
            if let Some(object) = result.as_object_mut() {
                if !failures.is_empty() {
                    object.insert("landing_failures".into(), serde_json::json!(failures));
                }
                if let Some(id) = awaiting {
                    object.insert("landing_step_id".into(), serde_json::json!(id));
                }
            }
            canon::inject(&mut result, canon);
            Ok(result)
        })
    }

    /// `list_items`: list records by filter.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn list_items(
        &self,
        session_id: &str,
        kind: Option<&str>,
        status: Option<&str>,
        team: Option<&str>,
        limit: Option<i64>,
    ) -> Result<CallResult, EngineError> {
        let store: &dyn Store = &*self.store;
        let _sess = self.session(store, session_id)?;
        self.renew_leases(store, session_id)?;
        // H2: a list_items page never exceeds the configured maximum.
        let limit = match limit {
            Some(l) => Some(l.min(self.config.limits.max_list_items)),
            None => Some(self.config.limits.max_list_items),
        };
        let filter = RecordFilter {
            kind: kind.map(std::string::ToString::to_string),
            status: status.map(std::string::ToString::to_string),
            team: team.map(std::string::ToString::to_string),
            limit,
        };
        let domains = self.effective_session_domains(store, session_id)?;
        let mut recs = Vec::new();
        for mut record in store.list_records(&filter)? {
            if matches!(record.kind.as_str(), "goal" | "memory")
                && !crate::config::domains::session_may_claim(&domains, self.item_domains(&record))
            {
                continue;
            }
            if record.kind == "memory" && Self::project_memory(store, &mut record)?.is_none() {
                continue;
            }
            record.domains.clear();
            recs.push(record);
        }
        Ok(serde_json::json!({ "records": recs }))
    }

    // ---- Coordinator moves (M3) ----

    /// hold: stop `claim_next` from offering a record or team queue.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn hold(
        &self,
        target: &str,
        reason: &str,
        who: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.hold_inner(store, target, reason, who, key))
    }

    fn hold_inner(
        &self,
        store: &dyn Store,
        target: &str,
        reason: &str,
        who: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        let h = crate::store::Hold {
            target: target.to_string(),
            reason: reason.to_string(),
            who: who.to_string(),
            since: self.now(),
        };
        store.set_hold(&h)?;
        // N4: holding a record releases the resource leases of its steps.
        if store.get_record(target).is_ok() {
            self.release_resources_of_record(store, target)?;
        }
        let result = serde_json::json!({ "target": target, "held": true });
        self.log_event(
            store,
            &self.config.project,
            Some(target),
            None,
            None,
            "hold",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// release: lift a hold.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn release(&self, target: &str, key: &str) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.release_inner(store, target, key))
    }

    fn release_inner(
        &self,
        store: &dyn Store,
        target: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        let hold = store.get_hold(target)?;
        store.remove_hold(target)?;
        // D7: releasing a loop_exhausted:<entry> hold writes a new loop_base
        // equal to the current reject count, so the loop gets N fresh tries.
        if let Some(h) = &hold {
            if h.reason.starts_with("loop_exhausted:") {
                for state in ["queued", "verifying", "leased"] {
                    for st in store.list_steps_by_state(&self.config.project, state)? {
                        if st.record_id != target {
                            continue;
                        }
                        let rejects = to_i64_len(
                            store
                                .list_verdicts_for_record(target)?
                                .into_iter()
                                .filter(|v| v.step_id == st.id && v.decision == "reject")
                                .count(),
                        );
                        let mut payload: serde_json::Value = st
                            .payload_json
                            .as_ref()
                            .and_then(|p| serde_json::from_str(p).ok())
                            .unwrap_or_else(|| serde_json::json!({}));
                        if let Some(obj) = payload.as_object_mut() {
                            obj.insert("loop_base".into(), rejects.into());
                        }
                        let mut st = st;
                        st.payload_json = Some(payload.to_string());
                        store.update_step(&st)?;
                        if let Ok(run) = store.get_run(&st.run_id) {
                            store.update_run_state(&run.id, "running")?;
                        }
                        self.log_event(
                            store,
                            &self.config.project,
                            Some(target),
                            Some(&st.id),
                            None,
                            "loop_base_reset",
                            None,
                            Some(&serde_json::json!({"loop_base": rejects}).to_string()),
                        )?;
                    }
                }
            }
        }
        // N5: releasing a landing_conflicts hold gives the step fresh tries.
        if let Some(h) = &hold {
            if h.reason == "landing_conflicts" {
                for mut st in store.list_steps_for_record(target)? {
                    if st.state != "queued" {
                        continue;
                    }
                    let mut payload: serde_json::Value = st
                        .payload_json
                        .as_ref()
                        .and_then(|p| serde_json::from_str(p).ok())
                        .unwrap_or_else(|| serde_json::json!({}));
                    if let Some(obj) = payload.as_object_mut() {
                        obj.insert("landing_conflicts".into(), 0.into());
                    }
                    st.payload_json = Some(payload.to_string());
                    store.update_step(&st)?;
                    if let Ok(run) = store.get_run(&st.run_id) {
                        if run.state == "held" {
                            store.update_run_state(&run.id, "running")?;
                        }
                    }
                }
            }
        }
        let result = serde_json::json!({ "target": target, "held": false });
        self.log_event(
            store,
            &self.config.project,
            Some(target),
            None,
            None,
            "release",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// Remove `target`'s hold, if one exists, and append the same closing event
    /// `release` writes (`{"target", "held": false}`). The event has no
    /// idempotency key: keyed events are unique, and the caller's key stays on
    /// the surrounding reopen or withdraw event.
    fn close_hold(&self, store: &dyn Store, target: &str) -> Result<(), EngineError> {
        if store.get_hold(target)?.is_none() {
            return Ok(());
        }
        store.remove_hold(target)?;
        let closed = serde_json::json!({ "target": target, "held": false });
        self.log_event(
            store,
            &self.config.project,
            Some(target),
            None,
            None,
            "release",
            None,
            Some(&closed.to_string()),
        )?;
        Ok(())
    }

    /// reopen: return a submitted/accepted-unlanded record to queued as a fresh run.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn reopen(
        &self,
        record_id: &str,
        reason: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.reopen_inner(store, record_id, reason, key))
    }

    fn reopen_inner(
        &self,
        store: &dyn Store,
        record_id: &str,
        reason: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        let mut rec = store
            .get_record(record_id)
            .map_err(|_err| err("no_record", "No such record.", "Check the record id."))?;
        let workflow = rec.workflow.clone().unwrap_or_default();
        let restart_task = rec.kind == "task"
            && self
                .config
                .board
                .workflows
                .iter()
                .any(|flow| flow.name == workflow);
        rec.status = "open".into();
        if rec.kind == "task" {
            rec.frozen_digest = None;
        }
        rec.version += 1;
        rec.updated_at = self.now();
        // Close the hold and live questions before replacing the active run.
        self.close_hold(store, record_id)?;
        self.withdraw_questions_of_record(store, record_id)?;
        let run_id = if restart_task {
            self.close_task_run(store, &rec)?;
            store.update_record(&rec)?;
            let started =
                self.start_run_inner(store, record_id, &workflow, &format!("{key}:restart"))?;
            started
                .get("run_id")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| StoreError::Backend("Reopened task has no new run id.".into()))?
                .to_string()
        } else {
            let run_id = self.uid("run");
            store.create_run(&crate::store::Run {
                id: run_id.clone(),
                record_id: record_id.to_string(),
                workflow,
                yaml_snapshot: String::new(),
                yaml_hash: String::new(),
                state: "queued".into(),
                created_at: self.now(),
            })?;
            rec.run_id = Some(run_id.clone());
            store.update_record(&rec)?;
            run_id
        };
        let result =
            serde_json::json!({ "record_id": record_id, "run_id": run_id, "reason": reason });
        self.log_event(
            store,
            &self.config.project,
            Some(record_id),
            None,
            None,
            "reopen",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    fn close_task_run(&self, store: &dyn Store, record: &Record) -> Result<(), EngineError> {
        let Some(run_id) = &record.run_id else {
            return Ok(());
        };
        let pending = store.list_pending_approvals(&record.project)?;
        for mut step in store.list_steps_for_record(&record.id)? {
            if step.run_id != *run_id
                || !matches!(
                    step.state.as_str(),
                    "queued" | "leased" | "verifying" | "needs_check" | "awaiting_approval"
                )
            {
                continue;
            }
            store.delete_resource_leases_for_step(&step.id)?;
            step.state = "cancelled".into();
            step.lease_owner = None;
            step.lease_expires_at = None;
            store.update_step(&step)?;
            for approval in pending
                .iter()
                .filter(|approval| approval.step_id == step.id)
            {
                let mut approval = approval.clone();
                approval.state = "declined".into();
                approval.decided_by = Some("person".into());
                approval.decided_at = Some(self.now());
                approval.note = Some("Task reopened.".into());
                store.update_approval(&approval)?;
            }
        }
        match store.get_run(run_id) {
            Ok(run) if !matches!(run.state.as_str(), "done" | "failed") => {
                store.update_run_state(run_id, "failed")?;
            }
            Ok(_) | Err(StoreError::NotFound(_)) => {}
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    /// withdraw: end the record as withdrawn with a reason.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn withdraw(
        &self,
        record_id: &str,
        reason: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.withdraw_inner(store, record_id, reason, key))
    }

    fn withdraw_inner(
        &self,
        store: &dyn Store,
        record_id: &str,
        reason: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        let mut rec = store
            .get_record(record_id)
            .map_err(|_err| err("no_record", "No such record.", "Check the record id."))?;
        rec.status = "withdrawn".into();
        rec.fields_json = {
            let mut f: serde_json::Value =
                serde_json::from_str(&rec.fields_json).unwrap_or_else(|_err| serde_json::json!({}));
            if let Some(obj) = f.as_object_mut() {
                obj.insert(
                    "withdrawn_reason".into(),
                    serde_json::Value::String(reason.to_string()),
                );
            }
            f.to_string()
        };
        rec.version += 1;
        rec.updated_at = self.now();
        store.update_record(&rec)?;
        // N4: withdrawing releases the record's resource leases.
        self.release_resources_of_record(store, record_id)?;
        // N2: successors of a withdrawn record get a hold.
        Self::hold_successors_of_failed(store, &self.config.project, record_id, &rec.updated_at)?;
        // Drop this record's own hold after successor holds are written, so a
        // predecessor_failed hold on someone else is kept and this record is not.
        self.close_hold(store, record_id)?;
        // N3: a still-leased step that has a live question ends as needs_check.
        self.withdraw_questions_of_record(store, record_id)?;
        let result = serde_json::json!({ "record_id": record_id, "status": "withdrawn" });
        self.log_event(
            store,
            &self.config.project,
            Some(record_id),
            None,
            None,
            "withdraw",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// refreeze: take a new frozen digest after the criterion changed. Old verdicts become stale.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn refreeze(&self, record_id: &str, key: &str) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.refreeze_inner(store, record_id, key))
    }

    fn refreeze_inner(
        &self,
        store: &dyn Store,
        record_id: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        let mut rec = store
            .get_record(record_id)
            .map_err(|_err| err("no_record", "No such record.", "Check the record id."))?;
        let canon = canon::frozen_canon(store, &rec)?;
        let digest = canon::bar_digest(&rec, canon.as_ref());
        rec.frozen_digest = Some(digest.clone());
        rec.version += 1;
        rec.updated_at = self.now();
        store.update_record(&rec)?;
        let result = serde_json::json!({ "record_id": record_id, "frozen_digest": digest });
        self.log_event(
            store,
            &self.config.project,
            Some(record_id),
            None,
            None,
            "refreeze",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    // ---- M4: file handoff and landing ----

    fn team_for_workflow(&self, workflow: &str) -> String {
        self.config
            .board
            .teams
            .teams
            .iter()
            .find(|(_, team)| team.workflows.iter().any(|name| name == workflow))
            .map_or_else(|| "implementation".into(), |(name, _)| name.clone())
    }

    fn align_team(&self, store: &dyn Store, id: &str, team: &str) -> Result<(), EngineError> {
        let mut rec = store.get_record(id)?;
        if rec.team.as_deref() != Some(team) {
            rec.team = Some(team.to_string());
            rec.updated_at = self.now();
            rec.version += 1;
            store.update_record(&rec)?;
        }
        for mut step in store.list_steps_for_record(id)? {
            if step.team != team {
                step.team = team.to_string();
                store.update_step(&step)?;
            }
        }
        Ok(())
    }

    fn refuse_dependency_cycle(
        store: &dyn Store,
        links: &[super::pm::LinkItem],
    ) -> Result<(), EngineError> {
        let depends = links.iter().any(|link| {
            matches!(link, super::pm::LinkItem::Typed { link_type, .. } if link_type == "depends_on")
        });
        if !depends {
            return Ok(());
        }
        if super::pm::dependency_cycle(store)? {
            return Err(err(
                "dependency_cycle",
                "depends_on links contain a cycle.",
                "Remove a depends_on link so the graph is a DAG.",
            ));
        }
        Ok(())
    }

    fn materialize_new_links(
        &self,
        store: &dyn Store,
        parent_kind: &str,
        parent_domains: &[String],
        parent_team: &str,
        raw: Option<&serde_json::Value>,
        request_hash: Option<&str>,
    ) -> Result<(serde_json::Value, Vec<String>), EngineError> {
        let Some(raw) = raw else {
            return Ok((serde_json::json!([]), Vec::new()));
        };
        super::pm::measure_links(raw).map_err(|failure| pm_err(&failure))?;
        let items = raw.as_array().ok_or_else(|| {
            err(
                "bad_fields",
                "links must be an array.",
                "Send an array of links.",
            )
        })?;
        let mut related = std::collections::HashSet::new();
        let specs = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let spec = self
                    .linked_child_spec(store, parent_kind, item)
                    .map_err(|error| indexed_link_error(index, error))?;
                if item.get("type").and_then(serde_json::Value::as_str) == Some("related_to") {
                    if let Some(target) = item.get("target").and_then(serde_json::Value::as_str) {
                        if !related.insert(target) {
                            return Err(indexed_link_error(
                                index,
                                err(
                                    "duplicate_link",
                                    "The related_to target is repeated.",
                                    "Keep one link to the target.",
                                ),
                            ));
                        }
                    }
                }
                Ok(spec)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut resolved = Vec::with_capacity(items.len());
        let mut created = Vec::new();
        for (index, (item, spec)) in items.iter().zip(specs).enumerate() {
            let Some(child) = spec else {
                resolved.push(item.clone());
                continue;
            };
            let hash = request_hash.ok_or_else(idempotency_conflict)?;
            let key = unused_group_key(store, hash, &format!("new:{index}"))?;
            let id = self
                .create_linked_child(store, parent_domains, parent_team, &child, &key)
                .map_err(|error| indexed_link_error(index, error))?;
            created.push(id.clone());
            resolved.push(serde_json::json!({ "type": child.link_type, "target": id }));
        }
        Ok((serde_json::Value::Array(resolved), created))
    }

    fn linked_child_spec<'a>(
        &self,
        store: &dyn Store,
        parent_kind: &str,
        item: &'a serde_json::Value,
    ) -> Result<Option<LinkedChild<'a>>, EngineError> {
        let invalid = || {
            err(
                "bad_fields",
                "Invalid link shape.",
                "Send a link with a type and either a target or a new record.",
            )
        };
        if let Some(id) = item.as_str().filter(|id| !id.trim().is_empty()) {
            let link = super::pm::LinkItem::Bare(id.to_string());
            if parent_kind == "task" {
                self.validate_task_canon_link(store, &self.config.project, &link)?;
            } else {
                super::pm::validate_links(store, parent_kind, &[link])
                    .map_err(|failure| pm_err(&failure))?;
            }
            return Ok(None);
        }
        let link_type = item
            .get("type")
            .and_then(serde_json::Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(invalid)?;
        let Some(spec) = item.get("new") else {
            let target = item
                .get("target")
                .and_then(serde_json::Value::as_str)
                .filter(|text| !text.trim().is_empty())
                .ok_or_else(invalid)?;
            let link = super::pm::LinkItem::Typed {
                link_type: link_type.to_string(),
                target: target.to_string(),
            };
            if parent_kind == "task" && !matches!(link_type, "depends_on" | "related_to") {
                self.validate_task_canon_link(store, &self.config.project, &link)?;
            } else {
                self.validate_overrides(parent_kind, std::slice::from_ref(&link))?;
                super::pm::validate_links(store, parent_kind, &[link])
                    .map_err(|failure| pm_err(&failure))?;
            }
            return Ok(None);
        };
        if item.get("target").is_some() {
            return Err(invalid());
        }
        if link_type != "depends_on" && link_type != "related_to" {
            return Err(err(
                "unknown_link_type",
                "Only depends_on and related_to can create a record.",
                "Use an existing target for other link types.",
            ));
        }
        let spec = spec.as_object().ok_or_else(invalid)?;
        let title = spec
            .get("title")
            .and_then(serde_json::Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(invalid)?;
        let child_kind = spec.get("kind").map_or(Ok(parent_kind), |value| {
            value
                .as_str()
                .filter(|text| !text.trim().is_empty())
                .ok_or_else(invalid)
        })?;
        let child_kind = super::pm::normalize_kind(child_kind);
        super::pm::validate_link_pair(link_type, parent_kind, &child_kind)
            .map_err(|failure| pm_err(&failure))?;
        let criterion = spec
            .get("criterion")
            .map_or(Ok(title), |value| value.as_str().ok_or_else(invalid))?;
        self.limit_title(title)?;
        Self::limit_bytes(
            criterion,
            self.config.limits.max_criterion_bytes,
            "criterion",
        )?;
        Self::filed_body(
            store,
            &child_kind,
            &sanitize_text(title),
            &sanitize_text(criterion),
            &[],
            "",
            &[],
        )?;
        let workflow = self.pm_workflow(store, &child_kind, "", "")?;
        Ok(Some(LinkedChild {
            link_type,
            kind: child_kind,
            workflow,
            title,
            criterion,
        }))
    }

    fn create_linked_child(
        &self,
        store: &dyn Store,
        parent_domains: &[String],
        parent_team: &str,
        child: &LinkedChild<'_>,
        key: &str,
    ) -> Result<String, EngineError> {
        let domains = serde_json::json!(parent_domains);
        let result = self.file_record_inner(
            store,
            &child.kind,
            &child.workflow,
            child.title,
            child.criterion,
            &[],
            "",
            &[],
            key,
            None,
            &[],
            Some(&domains),
            None,
        )?;
        let id = result
            .get("record_id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| StoreError::Backend("Linked record has no id.".into()))?
            .to_string();
        self.align_team(store, &id, parent_team)?;
        Ok(id)
    }

    /// File a project-management record for the owner and enter after the draft step.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the fields, links, or check guards refuse
    /// the proposal, and [`EngineError::Store`] when a write fails. A refusal
    /// rolls the record back.
    pub fn file_owner_proposal(
        &self,
        file: &super::pm::OwnerFile,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.file_owner_proposal_inner(store, file))
    }

    /// Propose a change, or a restore, of an existing record. The approved
    /// pointer stays put until the new gate is approved.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when a proposal is already pending or the
    /// fields are refused, and [`EngineError::Store`] when a write fails.
    pub fn propose_record_change(
        &self,
        change: &super::pm::RecordChange,
    ) -> Result<CallResult, EngineError> {
        validate_client_key(&change.key)?;
        self.run_tx(|store| self.propose_record_change_inner(store, change))
    }

    fn file_owner_proposal_inner(
        &self,
        store: &dyn Store,
        file: &super::pm::OwnerFile,
    ) -> Result<CallResult, EngineError> {
        let request_hash = grouped_request_hash(&self.config.project, file, &[], "");
        let legacy_hash = legacy_grouped_hash(&self.config.project, file, &[], "");
        if let Some(stored) = grouped_replay(
            store,
            &file.key,
            Some(&request_hash),
            legacy_hash.as_deref(),
        )? {
            return Ok(stored);
        }
        let kind = super::pm::normalize_kind(&file.kind);
        if !super::pm::is_pm_content_kind(&kind) {
            return Err(err(
                "pm_field_type",
                "The owner proposal path is for project-management kinds.",
                "File a task with the task workflow.",
            ));
        }
        self.limit_title(&file.title)?;
        Self::limit_bytes(
            &file.criterion,
            self.config.limits.max_criterion_bytes,
            "criterion",
        )?;
        let title = sanitize_text(&file.title);
        let criterion = sanitize_text(&file.criterion);
        let fields = super::pm::merge_file_fields(&kind, &title, &criterion, file.fields.as_ref())
            .map_err(|failure| pm_err(&failure))?;
        if kind == "epic"
            && (fields.get("done").and_then(serde_json::Value::as_bool) == Some(true)
                || fields.get("status").and_then(serde_json::Value::as_str) == Some("done"))
        {
            return Err(err(
                "epic_done_by_guard",
                "An epic is done only when every task under it is done.",
                "Finish the tasks. Do not set done on the epic.",
            ));
        }
        let domains = self.record_domains(file.domains.as_ref())?;
        let workflow = self.pm_workflow(store, &kind, &file.workflow, "")?;
        let team = self.team_for_workflow(&workflow);
        let (links_value, created) = self.materialize_new_links(
            store,
            &kind,
            &domains,
            &team,
            file.links.as_ref(),
            Some(&request_hash),
        )?;
        let links_json = links_value.to_string();
        let links = super::pm::parse_links(&links_json);
        let id = format!("{}#{}", self.config.project, self.uid("rec"));
        super::pm::reject_related_shape(store, &id, &links).map_err(|failure| pm_err(&failure))?;
        self.validate_overrides(&kind, &links)?;
        super::pm::validate_links(store, &kind, &links).map_err(|failure| pm_err(&failure))?;
        let now = self.now();
        let rec = Record {
            id: id.clone(),
            project: self.config.project.clone(),
            kind,
            status: "open".into(),
            fields_json: fields.to_string(),
            links_json,
            team: None,
            workflow: Some(workflow.clone()),
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: now.clone(),
            updated_at: now,
            domains,
        };
        store.create_record(&rec)?;
        Self::refuse_dependency_cycle(store, &links)?;
        let start_key = unused_group_key(store, &request_hash, "start")?;
        let started = self.start_run_inner(store, &id, &workflow, &start_key)?;
        let mut result = self.enter_after_draft(store, &id, &started)?;
        if !created.is_empty() {
            if let Some(map) = result.as_object_mut() {
                map.insert("created".into(), serde_json::json!(created));
            }
        }
        self.log_event(
            store,
            &self.config.project,
            Some(&id),
            None,
            None,
            "file",
            Some(&file.key),
            Some(&grouped_result(&result, Some(&request_hash))),
        )?;
        Ok(result)
    }

    fn propose_record_change_inner(
        &self,
        store: &dyn Store,
        change: &super::pm::RecordChange,
    ) -> Result<CallResult, EngineError> {
        if let Some(stored) = Self::check_idem(store, &change.key)? {
            return Ok(stored);
        }
        let mut rec = store
            .get_record(&change.record_id)
            .map_err(|_err| err("no_record", "No such record.", "Check the record id."))?;
        if let Some(run_id) = &rec.run_id {
            if let Ok(run) = store.get_run(run_id) {
                if run.state != "done" && run.state != "failed" {
                    return Err(err(
                        "proposal_pending",
                        "An approved revision is unchanged while a proposal is pending.",
                        "Finish or fail the open run before filing another change.",
                    ));
                }
            }
        }
        let (fields, links_value) = if let Some(revision_id) = &change.restore_revision {
            let revision = store
                .read_approved_revision(&rec.id, revision_id)
                .map_err(|_err| {
                    err(
                        "no_revision",
                        "That approved revision is not in the mirror.",
                        "Restore a revision id from the approved history.",
                    )
                })?;
            (revision.fields, revision.links)
        } else {
            let title = if change.title.is_empty() {
                "change".to_string()
            } else {
                sanitize_text(&change.title)
            };
            let criterion = if change.criterion.is_empty() {
                "change".to_string()
            } else {
                sanitize_text(&change.criterion)
            };
            let fields =
                super::pm::merge_file_fields(&rec.kind, &title, &criterion, change.fields.as_ref())
                    .map_err(|failure| pm_err(&failure))?;
            let links_value = change
                .links
                .clone()
                .unwrap_or_else(|| serde_json::json!([]));
            (fields, links_value)
        };
        let mut fields = fields;
        super::pm::apply_tags(&mut fields).map_err(|failure| pm_err(&failure))?;
        if rec.kind == "epic" {
            let marking_done = fields.get("done").and_then(serde_json::Value::as_bool)
                == Some(true)
                || fields.get("status").and_then(serde_json::Value::as_str) == Some("done");
            if marking_done && !super::pm::epic_is_done(store, &rec.id)? {
                return Err(err(
                    "epic_done_by_guard",
                    "An epic is done only when every task under it is done.",
                    "Finish the tasks. The read API reports epic progress.",
                ));
            }
        }
        let links = super::pm::parse_links(&links_value.to_string());
        super::pm::reject_related_shape(store, &rec.id, &links)
            .map_err(|failure| pm_err(&failure))?;
        self.validate_overrides(&rec.kind, &links)?;
        super::pm::validate_links(store, &rec.kind, &links).map_err(|failure| pm_err(&failure))?;
        let workflow = if change.workflow.is_empty() {
            rec.workflow.clone().unwrap_or_default()
        } else {
            change.workflow.clone()
        };
        rec.fields_json = fields.to_string();
        rec.links_json = links_value.to_string();
        rec.updated_at = self.now();
        rec.version += 1;
        store.update_record(&rec)?;
        Self::refuse_dependency_cycle(store, &links)?;
        let started =
            self.start_run_inner(store, &rec.id, &workflow, &format!("{}:start", change.key))?;
        let result = self.enter_after_draft(store, &rec.id, &started)?;
        self.log_event(
            store,
            &self.config.project,
            Some(&rec.id),
            None,
            None,
            "propose",
            Some(&change.key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// Accept the draft step and leave the next producing step for review.
    fn enter_after_draft(
        &self,
        store: &dyn Store,
        record_id: &str,
        started: &CallResult,
    ) -> Result<CallResult, EngineError> {
        let draft_id = started
            .get("step_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string();
        let run_id = started
            .get("run_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut draft = store.get_step(&draft_id)?;
        draft.state = "accepted".into();
        draft.commit_sha = Some("owner".into());
        draft.payload_json = Some(serde_json::json!({"submitter": "owner"}).to_string());
        store.update_step(&draft)?;
        self.advance_run(store, &draft)?;
        let steps = store.list_steps_for_record(record_id)?;
        let check = steps.into_iter().find(|step| step.state == "queued");
        let Some(mut check) = check else {
            return Ok(serde_json::json!({
                "record_id": record_id,
                "workflow": started.get("workflow").and_then(serde_json::Value::as_str).unwrap_or(""),
                "run_id": run_id,
                "step_id": draft_id,
                "entered_after": "draft",
            }));
        };
        let rec = store.get_record(record_id)?;
        let flow = Self::flow_of_run(store, &check.run_id);
        if let Some(flow) = &flow {
            if let Some(crate::config::workflows::FlowEntry::Step(entry)) =
                nth(&flow.flow, check.flow_index)
            {
                for guard in &entry.requires {
                    let ctx = super::guards::GuardCtx {
                        record: Some(&rec),
                        step: Some(&check),
                        ..super::guards::GuardCtx::empty(store, &self.config.project)
                    };
                    if let Err(failure) = super::guards::evaluate(guard, &ctx) {
                        // Test evidence belongs to the builder submit. An owner
                        // edit still stands, and the producing step stays queued.
                        if failure.code == "tests_not_passing" {
                            return Ok(serde_json::json!({
                                "record_id": record_id,
                                "workflow": started.get("workflow").and_then(serde_json::Value::as_str).unwrap_or(""),
                                "run_id": run_id,
                                "step_id": check.id,
                                "entered_after": "draft",
                            }));
                        }
                        return Err(err(&failure.code, &failure.rule, &failure.next));
                    }
                }
            }
        }
        let has_verification = flow.as_ref().is_some_and(|flow| {
            self.verification_entry(&flow.flow, check.flow_index)
                .is_some()
        });
        if has_verification {
            check.state = "verifying".into();
            check.commit_sha = Some("owner".into());
            check.payload_json = Some(serde_json::json!({"submitter": "owner"}).to_string());
            store.update_step(&check)?;
        }
        Ok(serde_json::json!({
            "record_id": record_id,
            "workflow": started.get("workflow").and_then(|v| v.as_str()).unwrap_or(""),
            "run_id": run_id,
            "step_id": check.id,
            "entered_after": "draft",
        }))
    }

    fn pm_workflow(
        &self,
        store: &dyn Store,
        kind: &str,
        requested: &str,
        source_record: &str,
    ) -> Result<String, EngineError> {
        if !requested.is_empty() {
            return Ok(requested.to_string());
        }
        let src_team = store
            .get_record(source_record)
            .ok()
            .and_then(|rec| rec.team);
        let candidates: Vec<&crate::config::workflows::WorkflowFile> = self
            .config
            .board
            .workflows
            .iter()
            .filter(|workflow| {
                super::pm::kind_covered(&workflow.applies_to, kind)
                    && workflow.trigger == "created"
                    && src_team.as_ref().is_none_or(|team| {
                        self.config
                            .board
                            .teams
                            .teams
                            .get(team)
                            .is_none_or(|row| row.workflows.contains(&workflow.name))
                    })
            })
            .collect();
        if let [only] = candidates.as_slice() {
            Ok(only.name.clone())
        } else {
            let names: Vec<&str> = candidates
                .iter()
                .map(|workflow| workflow.name.as_str())
                .collect();
            Err(err(
                "ambiguous_workflow",
                &format!(
                    "No unique created-trigger workflow for kind '{kind}' (candidates: {})",
                    names.join(", ")
                ),
                "Pass the workflow name explicitly.",
            ))
        }
    }

    fn filed_body(
        store: &dyn Store,
        kind: &str,
        title: &str,
        criterion: &str,
        cited: &[String],
        source_record: &str,
        after: &[String],
    ) -> Result<(String, String), EngineError> {
        if kind == "task" {
            if let Ok(src) = store.get_record(source_record) {
                if src.kind == "epic" && src.status != "approved" {
                    return Err(err(
                        "epic_not_approved",
                        "No task may be filed for an epic that is not approved.",
                        "Approve the epic first.",
                    ));
                }
            }
        }
        let mut fields = if super::pm::is_pm_content_kind(kind) {
            let mapped = super::pm::fields_for_file(kind, title, criterion);
            super::pm::validate_fields(kind, &mapped).map_err(|failure| pm_err(&failure))?;
            mapped
        } else {
            serde_json::json!({
                "title": title, "criterion": criterion, "cited": cited,
            })
        };
        if !after.is_empty() {
            if let Some(obj) = fields.as_object_mut() {
                obj.insert("after".into(), serde_json::json!(after));
            }
        }
        let links_json = if kind == "task"
            && store
                .get_record(source_record)
                .is_ok_and(|src| src.kind == "epic")
        {
            serde_json::json!([source_record, {"type": "part_of", "target": source_record}])
                .to_string()
        } else if source_record.is_empty() || super::pm::is_new_pm_kind(kind) {
            "[]".to_string()
        } else {
            serde_json::json!([source_record]).to_string()
        };
        Ok((fields.to_string(), links_json))
    }

    /// The state a release gate sets when it is approved, if any. Pure.
    fn pm_gate_next_state(store: &dyn Store, step: &Step, kind: &str) -> Option<&'static str> {
        if kind != "release" {
            return None;
        }
        let run = store.get_run(&step.run_id).ok();
        let workflow = run.as_ref().map_or("", |row| row.workflow.as_str());
        let flow = Self::flow_of_run(store, &step.run_id);
        let last_gate = flow.as_ref().is_some_and(|flow| {
            !flow
                .flow
                .iter()
                .skip(usize::try_from(step.flow_index).unwrap_or(0) + 1)
                .any(|entry| matches!(entry, crate::config::workflows::FlowEntry::Gate(_)))
        });
        if workflow == "release-prepare" {
            Some("frozen")
        } else if workflow == "release-run" && last_gate {
            Some("released")
        } else {
            None
        }
    }

    /// The planning revision a gate proposes, built from the record as it is
    /// now, without writing anything. `Ok(None)` for a non-planning kind.
    fn pm_gate_revision(
        &self,
        store: &dyn Store,
        step: &Step,
    ) -> Result<Option<crate::store::content::Revision>, EngineError> {
        let rec = store.get_record(&step.record_id)?;
        if !super::pm::is_pm_content_kind(&rec.kind) {
            return Ok(None);
        }
        let mut fields: serde_json::Value =
            serde_json::from_str(&rec.fields_json).unwrap_or(serde_json::Value::Null);
        if let Some(state) = Self::pm_gate_next_state(store, step, &rec.kind) {
            if let Some(obj) = fields.as_object_mut() {
                obj.insert("state".into(), serde_json::json!(state));
            }
        }
        let links: serde_json::Value =
            serde_json::from_str(&rec.links_json).unwrap_or_else(|_| serde_json::json!([]));
        let body = super::pm::body_of(&fields, &rec.kind);
        let (revision_id, digest) = super::pm::proposal_ids(&body, &fields);
        Ok(Some(crate::store::content::Revision {
            doc_id: rec.id.clone(),
            revision_id,
            digest,
            kind: rec.kind,
            body,
            fields,
            links,
            author: "owner".into(),
            created_at: self.now(),
        }))
    }

    /// Approve time. The revision captured at gate open is approved as it
    /// was shown. Only the record's state moves now, as before. Without a
    /// capture, the revision is built and bound here.
    fn stage_pm_gate(
        &self,
        store: &dyn Store,
        step: &Step,
        approval_id: &str,
    ) -> Result<(), EngineError> {
        let mut rec = store.get_record(&step.record_id)?;
        if !super::pm::is_pm_content_kind(&rec.kind) {
            return Ok(());
        }
        let revision = if let Some(captured) = store.staged_proposal(approval_id)? {
            captured
        } else {
            let Some(built) = self.pm_gate_revision(store, step)? else {
                return Ok(());
            };
            store.stage_content_proposal(approval_id, "sqlite", &built)?;
            built
        };
        let links = super::pm::parse_links(&revision.links.to_string());
        super::pm::reject_related_shape(store, &rec.id, &links)
            .map_err(|failure| pm_err(&failure))?;
        if Self::pm_gate_next_state(store, step, &rec.kind).is_some() {
            rec.fields_json = revision.fields.to_string();
            rec.updated_at = self.now();
            store.update_record(&rec)?;
        }
        Ok(())
    }

    /// Open time. Capture the planning revision the owner will be shown.
    /// A build error here is ignored; the approve path reports it.
    fn capture_pm_gate(
        &self,
        store: &dyn Store,
        step: &Step,
        approval_id: &str,
    ) -> Result<(), EngineError> {
        match self.pm_gate_revision(store, step) {
            Ok(Some(revision)) => {
                store.stage_content_proposal(approval_id, "sqlite", &revision)?;
                Ok(())
            }
            Ok(None) | Err(_) => Ok(()),
        }
    }

    fn file_epic_tasks(&self, store: &dyn Store, step: &Step) -> Result<(), EngineError> {
        let rec = store.get_record(&step.record_id)?;
        if rec.kind != "epic" || rec.status != "approved" {
            return Ok(());
        }
        let fields: serde_json::Value =
            serde_json::from_str(&rec.fields_json).unwrap_or(serde_json::Value::Null);
        let Some(tasks) = fields
            .get("brief")
            .and_then(|brief| brief.get("tasks"))
            .and_then(serde_json::Value::as_array)
        else {
            return Ok(());
        };
        for (index, item) in tasks.iter().enumerate() {
            let title = item
                .get("title")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let criterion = item
                .get("criterion")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let key = format!("decompose:{}:{index}", rec.id);
            let filed = self.file_record_inner(
                store,
                "task",
                "coding-task",
                title,
                criterion,
                &[],
                &rec.id,
                &[],
                &key,
                None,
                &[],
                item.get("domains"),
                None,
            )?;
            let Some(task_id) = filed.get("record_id").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let mut task = store.get_record(task_id)?;
            task.links_json = serde_json::json!([
                rec.id,
                {"type": "part_of", "target": rec.id}
            ])
            .to_string();
            task.updated_at = self.now();
            store.update_record(&task)?;
        }
        Ok(())
    }

    pub(super) fn record_domains(
        &self,
        requested: Option<&serde_json::Value>,
    ) -> Result<Vec<String>, EngineError> {
        let catalog = &self.config.board.domains;
        let Some(requested) = requested else {
            return Ok(vec![catalog.default_domain.clone()]);
        };
        let names = requested.as_array().ok_or_else(|| {
            err(
                "invalid_domains",
                "Domains must be an array of names.",
                "Use an array of configured domain names.",
            )
        })?;
        if names.is_empty() {
            return Err(err(
                "last_domain",
                "A record must have a domain.",
                "Choose one or more domains.",
            ));
        }
        let mut domains = std::collections::BTreeSet::new();
        for entry in names {
            let name = entry.as_str().ok_or_else(|| {
                err(
                    "invalid_domains",
                    "Domain names must be strings.",
                    "Use configured domain names.",
                )
            })?;
            let (name, _) = catalog.domains.get_key_value(name).ok_or_else(|| {
                err(
                    "unknown_domain",
                    "The project has no domain with that name.",
                    "Use a name from domains.yaml.",
                )
            })?;
            domains.insert(name.clone());
        }
        Ok(domains.into_iter().collect())
    }

    /// file: create a record of `kind` governed by workflow `into`, enqueue its first step.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    pub fn file_record(
        &self,
        kind: &str,
        into: &str,
        title: &str,
        criterion: &str,
        cited: &[String],
        source_record: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.file_record_with_after(kind, into, title, criterion, cited, source_record, &[], key)
    }

    /// N2: like [`file_record`], but the record's fields carry
    /// `after: [<record id>, ...]` — the record's steps are not offered until
    /// every predecessor's run is done.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    pub fn file_record_with_after(
        &self,
        kind: &str,
        into: &str,
        title: &str,
        criterion: &str,
        cited: &[String],
        source_record: &str,
        after: &[String],
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.file_record_with_domains(
            kind,
            into,
            title,
            criterion,
            cited,
            source_record,
            after,
            key,
            None,
        )
    }

    /// File a record with an optional domain list.
    ///
    /// # Errors
    /// Returns an error when the requested domains or record are invalid.
    #[expect(
        clippy::too_many_arguments,
        reason = "extends the existing file call with optional domains"
    )]
    pub fn file_record_with_domains(
        &self,
        kind: &str,
        into: &str,
        title: &str,
        criterion: &str,
        cited: &[String],
        source_record: &str,
        after: &[String],
        key: &str,
        domains: Option<&serde_json::Value>,
    ) -> Result<CallResult, EngineError> {
        validate_client_key(key)?;
        self.run_tx(|store| {
            self.file_record_inner(
                store,
                kind,
                into,
                title,
                criterion,
                cited,
                source_record,
                after,
                key,
                None,
                &[],
                domains,
                None,
            )
        })
    }

    /// File a record and bind the idempotency key to inputs this path does not apply.
    ///
    /// `observed` is request data the caller accepted and this path does not
    /// write, such as `[fields, links]`. A later call with different observed
    /// data is `idempotency_conflict`.
    ///
    /// # Errors
    /// Returns an error when the requested domains or record are invalid.
    #[expect(
        clippy::too_many_arguments,
        reason = "extends file_record_with_domains with the ignored request inputs"
    )]
    pub fn file_record_observing(
        &self,
        kind: &str,
        into: &str,
        title: &str,
        criterion: &str,
        cited: &[String],
        source_record: &str,
        after: &[String],
        key: &str,
        domains: Option<&serde_json::Value>,
        observed: Option<&serde_json::Value>,
    ) -> Result<CallResult, EngineError> {
        validate_client_key(key)?;
        self.run_tx(|store| {
            self.file_record_inner(
                store,
                kind,
                into,
                title,
                criterion,
                cited,
                source_record,
                after,
                key,
                None,
                &[],
                domains,
                observed,
            )
        })
    }

    /// Replace tags and links on a record the owner already filed.
    ///
    /// # Errors
    ///
    /// Returns the same link and tag refusals as filing, including a cycle.
    pub fn replace_links_and_tags(
        &self,
        record_id: &str,
        tags: Option<&serde_json::Value>,
        links: Option<&serde_json::Value>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        let request = serde_json::json!([record_id, tags, links]);
        let request_hash = hex::encode(Sha256::digest(request.to_string().as_bytes()));
        self.run_tx(|store| {
            if let Some(stored) = grouped_replay(store, key, Some(&request_hash), None)? {
                return Ok(stored);
            }
            let mut record = store
                .get_record(record_id)
                .map_err(|_error| err("no_record", "No such record.", "Check the record id."))?;
            if record.project != self.config.project {
                return Err(err("no_record", "No such record.", "Check the record id."));
            }
            if let Some(raw_tags) = tags {
                let mut fields = serde_json::from_str::<serde_json::Value>(&record.fields_json)
                    .unwrap_or_else(|_| serde_json::json!({}));
                if !fields.is_object() {
                    fields = serde_json::json!({});
                }
                if let Some(object) = fields.as_object_mut() {
                    object.insert("tags".into(), raw_tags.clone());
                }
                super::pm::apply_tags(&mut fields).map_err(|failure| pm_err(&failure))?;
                record.fields_json = fields.to_string();
            }
            let mut created = Vec::new();
            if let Some(raw_links) = links {
                let team = record.team.clone().unwrap_or_default();
                let (resolved, made) = self.materialize_new_links(
                    store,
                    &record.kind,
                    &record.domains,
                    &team,
                    Some(raw_links),
                    Some(&request_hash),
                )?;
                created = made;
                let parsed = super::pm::parse_links(&resolved.to_string());
                super::pm::reject_related_shape(store, &record.id, &parsed)
                    .map_err(|failure| pm_err(&failure))?;
                super::pm::validate_links(store, &record.kind, &parsed)
                    .map_err(|failure| pm_err(&failure))?;
                record.links_json = resolved.to_string();
            }
            record.updated_at = self.now();
            record.version += 1;
            store.update_record(&record)?;
            if links.is_some() && super::pm::dependency_cycle(store)? {
                let node = super::pm::dependency_cycle_node(store)?;
                let who = node.unwrap_or_else(|| record_id.to_string());
                let rule = format!("Record '{who}' closes a dependency cycle.");
                return Err(err_key(
                    "dependency_cycle",
                    &rule,
                    "Remove a depends_on link so the graph is a DAG.",
                    Some(who.as_str()),
                ));
            }
            let mut result = serde_json::json!({ "ok": true, "record_id": record_id });
            if !created.is_empty() {
                if let Some(map) = result.as_object_mut() {
                    map.insert("created".into(), serde_json::json!(created));
                }
            }
            self.log_event(
                store,
                &self.config.project,
                Some(record_id),
                None,
                None,
                "links_tags",
                Some(key),
                Some(&grouped_result(&result, Some(&request_hash))),
            )?;
            Ok(result)
        })
    }

    /// File a task with canon metadata through the normal owner file path.
    ///
    /// # Errors
    ///
    /// Returns an error when the task or its canon metadata cannot be filed.
    pub fn file_task_with_canon(
        &self,
        file: &super::pm::OwnerFile,
        cited: &[String],
        source: &str,
    ) -> Result<CallResult, EngineError> {
        self.file_owner_work_item(file, cited, source, "task")
    }

    /// File an owner's specification row, including its fields and links.
    ///
    /// # Errors
    ///
    /// Returns an error when the record or a linked record cannot be filed.
    pub fn file_spec_row(
        &self,
        file: &super::pm::OwnerFile,
        cited: &[String],
        source: &str,
    ) -> Result<CallResult, EngineError> {
        self.file_owner_work_item(file, cited, source, "spec_row")
    }

    fn file_owner_work_item(
        &self,
        file: &super::pm::OwnerFile,
        cited: &[String],
        source: &str,
        kind: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| {
            let request_hash = grouped_request_hash(&self.config.project, file, cited, source);
            let legacy_hash = legacy_grouped_hash(&self.config.project, file, cited, source);
            if let Some(result) = grouped_replay(
                store,
                &file.key,
                Some(&request_hash),
                legacy_hash.as_deref(),
            )? {
                return Ok(result);
            }
            let domains = self.record_domains(file.domains.as_ref())?;
            let workflow = if file.workflow.is_empty() {
                self.pm_workflow(store, kind, "", source)?
            } else {
                file.workflow.clone()
            };
            let team = self.team_for_workflow(&workflow);
            let (resolved, created) = self.materialize_new_links(
                store,
                kind,
                &domains,
                &team,
                file.links.as_ref(),
                Some(&request_hash),
            )?;
            let file_key = unused_group_key(store, &request_hash, "record")?;
            let mut result = self.file_record_inner(
                store,
                kind,
                &workflow,
                &file.title,
                &file.criterion,
                cited,
                source,
                &[],
                &file_key,
                None,
                &[],
                file.domains.as_ref(),
                None,
            )?;
            let id = result
                .get("record_id")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| StoreError::Backend("Filed task has no record id.".into()))?
                .to_string();
            let mut record = store.get_record(&id)?;
            if kind == "task" {
                let (canon, deps) = split_task_links(&resolved);
                let canon_links = canon
                    .as_array()
                    .is_some_and(|items| !items.is_empty())
                    .then_some(&canon);
                self.apply_task_context(store, &mut record, file.fields.as_ref(), canon_links)?;
                if let Some(extra) = deps.as_array().filter(|items| !items.is_empty()) {
                    let mut current: Vec<serde_json::Value> =
                        serde_json::from_str(&record.links_json).map_err(StoreError::Json)?;
                    current.extend(extra.iter().cloned());
                    record.links_json = serde_json::json!(current).to_string();
                }
            } else {
                Self::apply_spec_context(&mut record, file, &resolved)?;
            }
            let parsed = super::pm::parse_links(&record.links_json);
            super::pm::reject_related_shape(store, &record.id, &parsed)
                .map_err(|failure| pm_err(&failure))?;
            store.update_record(&record)?;
            Self::refuse_dependency_cycle(store, &parsed)?;
            self.align_team(store, &id, &team)?;
            if !created.is_empty() {
                if let Some(map) = result.as_object_mut() {
                    map.insert("created".into(), serde_json::json!(created));
                }
            }
            self.log_event(
                store,
                &self.config.project,
                Some(&id),
                None,
                None,
                "file",
                Some(&file.key),
                Some(&grouped_result(&result, Some(&request_hash))),
            )?;
            Ok(result)
        })
    }

    fn apply_spec_context(
        record: &mut Record,
        file: &super::pm::OwnerFile,
        links: &serde_json::Value,
    ) -> Result<(), EngineError> {
        let mut fields: serde_json::Value =
            serde_json::from_str(&record.fields_json).map_err(StoreError::Json)?;
        if let Some(given) = &file.fields {
            let given = given.as_object().ok_or_else(|| {
                err(
                    "bad_fields",
                    "Fields must be an object.",
                    "Send the fields as an object.",
                )
            })?;
            if let Some(object) = fields.as_object_mut() {
                object.extend(
                    given
                        .iter()
                        .map(|(key, value)| (key.clone(), documents::sanitize_value(value))),
                );
            }
        }
        super::pm::apply_tags(&mut fields).map_err(|failure| pm_err(&failure))?;
        record.fields_json = fields.to_string();
        if file.links.is_some() {
            record.links_json = links.to_string();
        }
        Ok(())
    }

    /// N2: batch file. `items` is a JSON array of
    /// `{kind, title, criterion, workflow?, cited?, source?, after?}`; an
    /// `after` entry is an INDEX into the same items array and is turned into
    /// the new record id in the same transaction.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    #[expect(
        clippy::too_many_lines,
        reason = "a batch is one transaction; splitting it splits the order of the writes"
    )]
    pub fn file_items(
        &self,
        items: &[serde_json::Value],
        key: &str,
    ) -> Result<CallResult, EngineError> {
        validate_client_key(key)?;
        self.run_tx(|store| {
            if let Some(r) = Self::check_idem(store, key)? {
                return Ok(r);
            }
            if items.is_empty() {
                return Err(err(
                    "empty_items",
                    "The items array is empty.",
                    "Add at least one item.",
                ));
            }
            // Pre-generate the record ids so after-indexes can be resolved and
            // cycles checked over the whole batch before anything is written.
            let ids: Vec<String> = (0..items.len())
                .map(|_| format!("{}#{}", self.config.project, self.uid("rec")))
                .collect();
            let mut resolved: Vec<Vec<String>> = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                let mut after: Vec<String> = vec![];
                if let Some(a) = item.get("after").and_then(|v| v.as_array()) {
                    for x in a {
                        let j = x.as_u64().ok_or_else(|| {
                            err(
                                "unknown_after",
                                "after entries must be item indexes.",
                                "Use indexes into the items array.",
                            )
                        })?;
                        let Some(index) = usize::try_from(j).ok() else {
                            return Err(err(
                                "unknown_after",
                                &format!("after index {j} out of range ({} items)", items.len()),
                                "Use an index into the items array.",
                            ));
                        };
                        let id = ids.get(index).ok_or_else(|| {
                            err(
                                "unknown_after",
                                &format!("after index {j} out of range ({} items)", items.len()),
                                "Use an index into the items array.",
                            )
                        })?;
                        if index == i {
                            return Err(err(
                                "after_cycle",
                                "An item cannot come after itself.",
                                "Remove the self-reference.",
                            ));
                        }
                        after.push(id.clone());
                    }
                }
                resolved.push(after);
            }
            // Cycle + unknown check over the batch graph plus existing records.
            let batch: Vec<(String, Vec<String>)> =
                ids.iter().cloned().zip(resolved.iter().cloned()).collect();
            for (i, after) in resolved.iter().enumerate() {
                let Some(record_id) = ids.get(i) else {
                    return Err(err("internal", "file_items lost an id", "Report this."));
                };
                Self::check_after_cycle(store, record_id, after, &batch)?;
            }
            let mut filed = vec![];
            for (i, item) in items.iter().enumerate() {
                let kind = item.get("kind").and_then(|v| v.as_str()).unwrap_or("task");
                let into = item.get("workflow").and_then(|v| v.as_str()).unwrap_or("");
                let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("");
                let criterion = item.get("criterion").and_then(|v| v.as_str()).unwrap_or("");
                let cited: Vec<String> =
                    item.get("cited")
                        .and_then(|v| v.as_array())
                        .map_or_else(Vec::new, |a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(String::from))
                                .collect()
                        });
                let source = item.get("source").and_then(|v| v.as_str()).unwrap_or("");
                // Per-item idempotency key derived from the batch key, so a
                // replayed batch does not collapse onto the first item.
                let item_key = format!("{key}:{i}");
                let (Some(item_after), Some(pre_id)) = (resolved.get(i), ids.get(i)) else {
                    return Err(err("internal", "file_items lost an id", "Report this."));
                };
                let r = self.file_record_inner(
                    store,
                    kind,
                    into,
                    title,
                    criterion,
                    &cited,
                    source,
                    item_after,
                    &item_key,
                    Some(pre_id.clone()),
                    &batch,
                    item.get("domains"),
                    None,
                )?;
                filed.push(
                    r.get("record_id")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| {
                            err("internal", "file_items: missing record_id", "Report this.")
                        })?
                        .to_string(),
                );
            }
            let result = serde_json::json!({ "record_ids": filed });
            self.log_event(
                store,
                &self.config.project,
                None,
                None,
                None,
                "file_items",
                Some(key),
                Some(&result.to_string()),
            )?;
            Ok(result)
        })
    }

    /// The `after` list of a record's fields (empty when absent).
    fn after_of(rec: &crate::store::Record) -> Vec<String> {
        serde_json::from_str::<serde_json::Value>(&rec.fields_json)
            .ok()
            .and_then(|f| f.get("after").cloned())
            .and_then(|a| {
                a.as_array().map(|v| {
                    v.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
            })
            .unwrap_or_default()
    }

    /// N2: validate an `after` list for `new_id`: every id must exist
    /// (`unknown_after`) and no path may lead back to `new_id` (`after_cycle`).
    /// `batch` holds (id, after) pairs for records created in the same batch
    /// that are not in the store yet.
    fn check_after_cycle(
        store: &dyn Store,
        new_id: &str,
        after: &[String],
        batch: &[(String, Vec<String>)],
    ) -> Result<(), EngineError> {
        fn reaches(
            store: &dyn Store,
            batch: &[(String, Vec<String>)],
            node: &str,
            target: &str,
            seen: &mut std::collections::HashSet<String>,
        ) -> bool {
            if node == target {
                return true;
            }
            if !seen.insert(node.to_string()) {
                return false;
            }
            let edges: Vec<String> = batch
                .iter()
                .find(|(b, _)| b == node)
                .map(|(_, e)| e.clone())
                .or_else(|| store.get_record(node).ok().map(|r| Engine::after_of(&r)))
                .unwrap_or_default();
            edges.iter().any(|e| reaches(store, batch, e, target, seen))
        }
        for pid in after {
            let known = batch.iter().any(|(b, _)| b == pid) || store.get_record(pid).is_ok();
            if !known {
                return Err(err(
                    "unknown_after",
                    &format!("after names unknown record '{pid}'."),
                    "File the predecessor first, or fix the after list.",
                ));
            }
        }
        let mut seen = std::collections::HashSet::new();
        for e in after {
            if reaches(store, batch, e, new_id, &mut seen) {
                return Err(err(
                    "after_cycle",
                    "The after list contains a cycle.",
                    "Remove the back-reference.",
                ));
            }
        }
        Ok(())
    }

    /// N2: when a record ends failed or withdrawn, every record whose `after`
    /// names it gets a hold with reason `predecessor_failed`:<id> (and so
    /// appears in the needs-you list).
    fn hold_successors_of_failed(
        store: &dyn Store,
        project: &str,
        pred_id: &str,
        now: &str,
    ) -> Result<(), StoreError> {
        for rec in store.list_records(&crate::store::RecordFilter {
            kind: None,
            status: None,
            team: None,
            limit: None,
        })? {
            if rec.project != project {
                continue;
            }
            if Self::after_of(&rec).iter().any(|a| a == pred_id) {
                store.set_hold(&crate::store::Hold {
                    target: rec.id,
                    reason: format!("predecessor_failed:{pred_id}"),
                    who: "board".into(),
                    since: now.to_string(),
                })?;
            }
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "filing one record is one transaction, including the plain-create fingerprint"
    )]
    fn file_record_inner(
        &self,
        store: &dyn Store,
        kind: &str,
        into: &str,
        title: &str,
        criterion: &str,
        cited: &[String],
        source_record: &str,
        after: &[String],
        key: &str,
        pre_id: Option<String>,
        batch: &[(String, Vec<String>)],
        domains: Option<&serde_json::Value>,
        observed: Option<&serde_json::Value>,
    ) -> Result<CallResult, EngineError> {
        // Replay before the current limits. The fingerprint uses the text as
        // received. Internal keys reuse the stored row and are not compared.
        let client_hash = if internal_file_key(key) {
            None
        } else {
            Some(sha256_json(&serde_json::json!([
                "single",
                self.config.project,
                key,
                kind,
                into,
                title,
                criterion,
                domains,
                cited,
                source_record,
                after,
                observed,
            ])))
        };
        if let Some(hash) = &client_hash {
            if let Some(stored) = grouped_replay(store, key, Some(hash), None)? {
                return Ok(stored);
            }
        } else if let Some(stored) = Self::check_idem(store, key)? {
            if stored.get("created").is_some() && stored.get("record_id").is_some() {
                return Err(idempotency_conflict());
            }
            return Ok(stored);
        }
        // H2: title and criterion limits; sanitize before storing.
        self.limit_title(title)?;
        Self::limit_bytes(
            criterion,
            self.config.limits.max_criterion_bytes,
            "criterion",
        )?;
        let title = sanitize_text(title);
        let criterion = sanitize_text(criterion);
        let now = self.now();
        let id = pre_id.unwrap_or_else(|| format!("{}#{}", self.config.project, self.uid("rec")));
        // N2: validate after (unknown ids, cycles) before writing anything.
        Self::check_after_cycle(store, &id, after, batch)?;
        let (fields_json, links_json) =
            Self::filed_body(store, kind, &title, &criterion, cited, source_record, after)?;
        let rec = Record {
            id: id.clone(),
            project: self.config.project.clone(),
            kind: kind.to_string(),
            status: "open".into(),
            fields_json,
            links_json,
            team: None,
            workflow: Some(into.to_string()),
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: now.clone(),
            updated_at: now,
            domains: self.record_domains(domains)?,
        };
        store.create_record(&rec)?;
        crate::failpoint!("file_mid");
        // C4: choose the workflow when not given — the only workflow of the
        // source record's team whose applies_to equals the kind and whose
        // trigger is "created". Zero or several is ambiguous_workflow.
        let workflow_name = if into.is_empty() {
            let src_team = store.get_record(source_record).ok().and_then(|r| r.team);
            let candidates: Vec<&crate::config::workflows::WorkflowFile> = self
                .config
                .board
                .workflows
                .iter()
                .filter(|w| {
                    super::pm::kind_covered(&w.applies_to, kind)
                        && w.trigger == "created"
                        && src_team.as_ref().is_none_or(|t| {
                            self.config
                                .board
                                .teams
                                .teams
                                .get(t)
                                .is_none_or(|tm| tm.workflows.contains(&w.name))
                        })
                })
                .collect();
            if let [only] = candidates.as_slice() {
                only.name.clone()
            } else {
                let names: Vec<&str> = candidates.iter().map(|w| w.name.as_str()).collect();
                return Err(err(
                    "ambiguous_workflow",
                    &format!(
                        "No unique created-trigger workflow for kind '{}' (candidates: {})",
                        kind,
                        names.join(", ")
                    ),
                    "Pass the workflow name explicitly.",
                ));
            }
        } else {
            into.to_string()
        };
        // All runs go through start_run (pinned snapshot + first step).
        // A client key stores a plain-create fingerprint. An internal grouped
        // key keeps the historical log shape.
        let Some(hash) = client_hash else {
            let result = self.start_run_inner(store, &id, &workflow_name, key)?;
            self.log_event(
                store,
                &self.config.project,
                Some(&id),
                None,
                None,
                "file",
                Some(&format!("file:{key}")),
                Some(&result.to_string()),
            )?;
            return Ok(result);
        };
        let run_key = unused_group_key(store, &hash, "file")?;
        let result = self.start_run_inner(store, &id, &workflow_name, &run_key)?;
        self.log_event(
            store,
            &self.config.project,
            Some(&id),
            None,
            None,
            "file",
            Some(key),
            Some(&grouped_result(&result, Some(&hash))),
        )?;
        Ok(result)
    }

    /// `start_run`: pin a run to its workflow snapshot (D2) and create the step
    /// for flow index 0 (D3), all in the caller's transaction.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn start_run(
        &self,
        record_id: &str,
        workflow_name: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.start_run_inner(store, record_id, workflow_name, key))
    }

    fn start_run_inner(
        &self,
        store: &dyn Store,
        record_id: &str,
        workflow_name: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        let wf = self
            .config
            .board
            .workflows
            .iter()
            .find(|w| w.name == workflow_name)
            .ok_or_else(|| {
                err(
                    "unknown_workflow",
                    &format!("No workflow named '{workflow_name}' in .hboard/workflows/."),
                    "Check the workflow name.",
                )
            })?;
        let rec = store
            .get_record(record_id)
            .map_err(|_err| err("no_record", "No such record.", "Check the record id."))?;
        self.start_run_with_workflow(store, rec, wf, Some(key))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "starting a run is one transaction; splitting it splits the order of the writes"
    )]
    fn start_run_with_workflow(
        &self,
        store: &dyn Store,
        mut rec: Record,
        wf: &crate::config::workflows::WorkflowFile,
        key: Option<&str>,
    ) -> Result<CallResult, EngineError> {
        if !super::pm::kind_covered(&wf.applies_to, &rec.kind)
            && !crate::product::workflow_matches(&wf.applies_to, &rec.kind)
        {
            return Err(err(
                "workflow_kind_mismatch",
                &format!(
                    "Workflow '{}' applies to '{}', record is '{}'.",
                    wf.name, wf.applies_to, rec.kind
                ),
                "Pick a workflow whose applies_to matches the record kind.",
            ));
        }
        if let Some(rule) = crate::product::decision_edit_block(&rec) {
            return Err(err(
                "decision_immutable",
                rule,
                "File a new decision whose supersedes field names this one.",
            ));
        }
        // Team: the team listing this workflow.
        let team = self
            .config
            .board
            .teams
            .teams
            .iter()
            .find(|(_, t)| t.workflows.contains(&wf.name))
            .map(|(n, _)| n.clone())
            .or_else(|| rec.team.clone())
            .unwrap_or_else(|| "implementation".into());
        // D2: canonical JSON snapshot (serde_json maps are sorted by key) + SHA-256.
        let snap_value =
            serde_json::to_value(wf).map_err(|e| EngineError::Store(StoreError::Json(e)))?;
        let snapshot = serde_json::to_string(&snap_value)
            .map_err(|e| EngineError::Store(StoreError::Json(e)))?;
        let hash = {
            use sha2::Digest;
            let mut h = sha2::Sha256::new();
            h.update(snapshot.as_bytes());
            hex::encode(h.finalize())
        };
        let run_id = self.uid("run");
        store.create_run(&crate::store::Run {
            id: run_id.clone(),
            record_id: rec.id.clone(),
            workflow: wf.name.clone(),
            yaml_snapshot: snapshot,
            yaml_hash: hash,
            state: "running".into(),
            created_at: self.now(),
        })?;
        let first = wf.flow.first().ok_or_else(|| {
            err(
                "empty_flow",
                &format!("Workflow '{}' has an empty flow.", wf.name),
                "Add a step entry.",
            )
        })?;
        let step_entry = match first {
            crate::config::workflows::FlowEntry::Step(s) => s,
            crate::config::workflows::FlowEntry::Gate(_)
            | crate::config::workflows::FlowEntry::File(_)
            | crate::config::workflows::FlowEntry::Land(_) => {
                return Err(err(
                    "flow_must_start_with_step",
                    &format!("Workflow '{}' must start with a step entry.", wf.name),
                    "Reorder the flow.",
                ))
            }
        };
        let declared = step_entry.step.split('.').next().unwrap_or("");
        let (role, name) =
            if (rec.kind == "design" || rec.kind == "experience") && declared == "strategist" {
                ("designer".to_string(), "designer.draft".to_string())
            } else {
                (declared.to_string(), step_entry.step.clone())
            };
        let step = Step {
            id: self.uid("step"),
            run_id: run_id.clone(),
            record_id: rec.id.clone(),
            flow_index: 0,
            name,
            role,
            team: team.clone(),
            state: "queued".into(),
            attempt: 0,
            max_attempts: self.max_loops_for(&wf.flow, 0),
            lease_owner: None,
            lease_expires_at: None,
            last_activity_at: None,
            next_run_at: None,
            commit_sha: None,
            payload_json: None,
        };
        store.create_step(&step)?;
        crate::failpoint!("start_run_mid");
        rec.run_id = Some(run_id.clone());
        rec.team = Some(team);
        rec.workflow = Some(wf.name.clone());
        rec.updated_at = self.now();
        store.update_record(&rec)?;
        let result = serde_json::json!({
            "record_id": rec.id, "workflow": wf.name, "run_id": run_id, "step_id": step.id,
        });
        self.log_event(
            store,
            &self.config.project,
            Some(&rec.id),
            Some(&step.id),
            None,
            "run_started",
            key,
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// `ensure_schedules`: at daemon start, create a Schedule row for every
    /// workflow whose trigger is `schedule: <cron>` (idempotent by name).
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn ensure_schedules(&self) -> Result<CallResult, EngineError> {
        self.run_tx(|store| {
            let mut created = 0i64;
            for wf in &self.config.board.workflows {
                if let Some(cron) = wf.trigger.strip_prefix("schedule: ") {
                    let id = format!("wf:{}", wf.name);
                    // list_due_schedules filters next_fire_at <= now, so a
                    // far-future bound lists every schedule.
                    let all = store.list_due_schedules("9999-12-31T00:00:00Z")?;
                    if !all.into_iter().any(|s| s.id == id) {
                        let next = cron_next(cron, self.clock.now_epoch())
                            .map_or_else(|| self.clock.plus_seconds(86400), fmt_epoch_pub);
                        store.create_schedule(&crate::store::Schedule {
                            id,
                            workflow: wf.name.clone(),
                            cron: cron.to_string(),
                            next_fire_at: next,
                            catch_up: "skip".into(),
                        })?;
                        created += 1;
                    }
                }
            }
            Ok(serde_json::json!({ "schedules_created": created }))
        })
    }

    /// `landing_acquire`: take the per-trunk landing lease for one accepted record.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn landing_acquire(
        &self,
        session_id: &str,
        record_id: &str,
        trunk: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.landing_acquire_inner(store, session_id, record_id, trunk, key))
    }

    fn landing_acquire_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        record_id: &str,
        trunk: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        let _sess = self.session(store, session_id)?;
        if let Some(record) = optional_record(store, record_id)? {
            self.require_item_grants(&record, Some("land"), None)?;
        }
        let now_ep = self.clock.now_epoch();
        let existing = store.get_landing_lease(&self.config.project, trunk)?;
        if let Some(l) = existing {
            let held = l.holder_session.is_some()
                && l.lease_expires_at
                    .as_deref()
                    .is_some_and(|e| parse_epoch(e).is_some_and(|t| t > now_ep));
            if held {
                return Err(err(
                    "landing_lease_held",
                    "Another session holds the landing lease for this trunk.",
                    "Wait for the lease to expire or be released.",
                ));
            }
        }
        let lease = crate::store::LandingLease {
            project: self.config.project.clone(),
            trunk: trunk.to_string(),
            holder_session: Some(session_id.to_string()),
            lease_expires_at: Some(self.clock.plus_seconds(30 * 60)),
        };
        store.set_landing_lease(&lease)?;
        let result = serde_json::json!({ "record_id": record_id, "trunk": trunk, "lease_expires_at": lease.lease_expires_at });
        self.log_event(
            store,
            &self.config.project,
            Some(record_id),
            None,
            Some(session_id),
            "landing_acquire",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// The project trunk used for landing records and implicit lease acquisition.
    #[must_use]
    pub fn landing_trunk(&self) -> &str {
        self.config
            .landing_repo
            .as_ref()
            .map_or("main", |repo| repo.trunk.as_str())
    }

    fn check_landing_lease(&self, store: &dyn Store, session_id: &str) -> Result<(), EngineError> {
        let now_ep = self.clock.now_epoch();
        match store.get_landing_lease(&self.config.project, self.landing_trunk())? {
            Some(l) if l.holder_session.as_deref() == Some(session_id) => {
                let live = l
                    .lease_expires_at
                    .as_deref()
                    .is_some_and(|e| parse_epoch(e).is_some_and(|t| t > now_ep));
                if !live {
                    return Err(err(
                        "lease_expired",
                        "The landing lease has expired.",
                        "Call landing_acquire again.",
                    ));
                }
            }
            _ => {
                return Err(err(
                    "not_lease_holder",
                    "Only the landing lease holder can record a landing.",
                    "Call landing_acquire first.",
                ))
            }
        }
        Ok(())
    }

    /// `landing_record`: record the landing proof for one accepted step (N5).
    ///
    /// `landed` is proved against git before anything is written: the daemon
    /// checks that `trunk_sha` is reachable from the trunk and that its tree is
    /// `tree_sha`. `conflict` sends the producing step back to `queued` with the
    /// failure text in its payload.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn landing_record(
        &self,
        session_id: &str,
        proof: &LandingProof<'_>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(result) = Self::check_idem(self.store.as_ref(), key)? {
            return Ok(result);
        }
        if !matches!(proof.result, "landed" | "conflict") {
            return Err(err(
                "bad_result",
                "Result must be landed or conflict.",
                "Use one of those two.",
            ));
        }
        if proof.result == "landed" {
            if !super::landing::is_full_sha(proof.trunk_sha)
                || !super::landing::is_full_sha(proof.tree_sha)
            {
                return Err(err(
                    "bad_sha",
                    "trunk_sha and tree_sha must be 40 to 64 lowercase hex digits.",
                    "Pass the full commit and tree ids.",
                ));
            }
            self.check_landing_lease(self.store.as_ref(), session_id)?;
            let repo = self.config.landing_repo.as_ref().ok_or_else(|| {
                err(
                    "no_landing_repo",
                    "This project has no repository configured for landing proofs.",
                    "Set repo_path and trunk for the project.",
                )
            })?;
            super::landing::verify_landed_tree(repo, proof.trunk_sha, proof.tree_sha)
                .map_err(EngineError::Tool)?;
        }
        self.run_tx(|store| self.landing_record_inner(store, session_id, proof, key))
    }

    fn landing_record_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        proof: &LandingProof<'_>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        self.check_landing_lease(store, session_id)?;
        let session = self.session(store, session_id)?;
        let step = store
            .get_step(proof.step_id)
            .map_err(|_err| err("no_step", "No such step.", "Check the step id."))?;
        if step.state != "accepted" {
            return Err(err(
                "not_accepted",
                "The step is not accepted.",
                "Only an accepted step can be landed.",
            ));
        }
        let run = store.get_run(&step.run_id)?;
        if run.state != "awaiting_landing" {
            return Err(err(
                "not_awaiting_landing",
                "The run is not waiting to land.",
                "Only a run in awaiting_landing can be landed.",
            ));
        }
        let flow = Self::flow_of_run(store, &run.id).ok_or_else(|| {
            err(
                "no_flow",
                "The run has no pinned flow.",
                "Check the run's workflow.",
            )
        })?;
        let land = flow.flow.iter().enumerate().find_map(|(j, entry)| {
            let j = i64::try_from(j).ok()?;
            match entry {
                crate::config::workflows::FlowEntry::Land(l) if j > step.flow_index => {
                    Some((j, l.land.by.clone()))
                }
                crate::config::workflows::FlowEntry::Step(_)
                | crate::config::workflows::FlowEntry::Gate(_)
                | crate::config::workflows::FlowEntry::File(_)
                | crate::config::workflows::FlowEntry::Land(_) => None,
            }
        });
        let Some((land_index, land_by)) = land else {
            return Err(err(
                "no_land_entry",
                "The run has no land entry after this step.",
                "Check the workflow.",
            ));
        };
        if session.role != land_by {
            return Err(err(
                "wrong_landing_role",
                "The session does not have the pinned workflow's landing role.",
                "Use the role named by the land entry.",
            ));
        }
        let record = store.get_record(&step.record_id)?;
        self.require_item_grants(&record, Some("land"), None)?;
        let later = store
            .list_steps_for_record(&step.record_id)?
            .iter()
            .any(|s| s.run_id == run.id && s.flow_index > step.flow_index);
        if later {
            return Err(err(
                "not_last_step",
                "This step is not the last step before the land entry.",
                "Land the step that the run reached last.",
            ));
        }
        if proof.result == "landed" {
            self.check_landing_check(&land_by, proof)?;
            self.land_step(store, session_id, step, land_index, proof, key)
        } else {
            self.reopen_step_on_conflict(store, session_id, step, &run.id, proof.detail, key)
        }
    }

    /// N5: the landed proof must name the landing role's configured check, run to exit 0.
    fn check_landing_check(
        &self,
        land_by: &str,
        proof: &LandingProof<'_>,
    ) -> Result<(), EngineError> {
        let configured = self
            .config
            .board
            .roles
            .roles
            .get(land_by)
            .and_then(|r| r.check.clone())
            .ok_or_else(|| {
                err(
                    "no_role_check",
                    "The landing role has no configured check.",
                    "Set check on the role in roles.yaml.",
                )
            })?;
        if proof.check_command != configured {
            return Err(err(
                "check_mismatch",
                "The check command is not the landing role's configured check.",
                "Run the role's configured check.",
            ));
        }
        if proof.check_exit_code != 0 {
            return Err(err(
                "check_failed",
                "The check did not exit 0 on the landed tree.",
                "Fix the tree and land again.",
            ));
        }
        Ok(())
    }

    /// N5: record `landed`, release the lease and continue the run after the land entry.
    fn land_step(
        &self,
        store: &dyn Store,
        session_id: &str,
        step: Step,
        land_index: i64,
        proof: &LandingProof<'_>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        let now = self.now();
        let mut rec = store.get_record(&step.record_id)?;
        rec.fields_json = {
            let mut f: serde_json::Value =
                serde_json::from_str(&rec.fields_json).unwrap_or_else(|_err| serde_json::json!({}));
            if let Some(obj) = f.as_object_mut() {
                obj.insert(
                    "landed_commit".into(),
                    serde_json::Value::String(proof.trunk_sha.to_string()),
                );
            }
            f.to_string()
        };
        rec.status = "landed".into();
        rec.version += 1;
        rec.updated_at = now;
        store.update_record(&rec)?;
        self.release_landing_lease(store, self.landing_trunk())?;
        store.update_run_state(&step.run_id, "running")?;
        let result = serde_json::json!({
            "record_id": step.record_id, "step_id": step.id,
            "landed_commit": proof.trunk_sha, "status": "landed"
        });
        self.log_event(
            store,
            &self.config.project,
            Some(&step.record_id),
            Some(&step.id),
            Some(session_id),
            "landing_recorded",
            Some(key),
            Some(&result.to_string()),
        )?;
        // Continue the run after the land entry.
        let mut anchor = step;
        anchor.flow_index = land_index;
        self.advance_run(store, &anchor)?;
        Ok(result)
    }

    /// N5: `conflict` queues the producing step again as a new attempt. It is
    /// not a reject verdict, so it does not move the reject loop count. The
    /// third conflict on one step holds the record.
    fn reopen_step_on_conflict(
        &self,
        store: &dyn Store,
        session_id: &str,
        step: Step,
        run_id: &str,
        detail: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        let now = self.now();
        let text: String = detail
            .unwrap_or("landing conflict")
            .chars()
            .take(LANDING_DETAIL_MAX)
            .collect();
        let mut payload: serde_json::Value = step
            .payload_json
            .as_ref()
            .and_then(|p| serde_json::from_str(p).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        let conflicts = payload
            .get("landing_conflicts")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0)
            + 1;
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("landing_failure".into(), serde_json::Value::String(text));
            obj.insert("landing_conflicts".into(), conflicts.into());
        }
        let record_id = step.record_id.clone();
        let step_id = step.id.clone();
        let mut st = step;
        st.state = "queued".into();
        st.attempt += 1;
        st.lease_owner = None;
        st.lease_expires_at = None;
        st.payload_json = Some(payload.to_string());
        store.update_step(&st)?;
        self.release_landing_lease(store, self.landing_trunk())?;
        store.update_run_state(run_id, "running")?;
        if conflicts >= 3 {
            store.set_hold(&crate::store::Hold {
                target: record_id.clone(),
                reason: "landing_conflicts".into(),
                who: session_id.to_string(),
                since: now,
            })?;
            store.update_run_state(run_id, "held")?;
        }
        let result = serde_json::json!({
            "record_id": record_id, "step_id": step_id,
            "status": "conflict", "landing_conflicts": conflicts
        });
        self.log_event(
            store,
            &self.config.project,
            Some(&record_id),
            Some(&step_id),
            Some(session_id),
            "landing_conflict",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    fn release_landing_lease(&self, store: &dyn Store, trunk: &str) -> Result<(), EngineError> {
        store.set_landing_lease(&crate::store::LandingLease {
            project: self.config.project.clone(),
            trunk: trunk.to_string(),
            holder_session: None,
            lease_expires_at: None,
        })?;
        Ok(())
    }

    // ---- M5: facts, rules, sentinels ----

    /// `add_fact`: append a typed fact to a record's thread.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn add_fact(
        &self,
        session_id: &str,
        record_id: &str,
        kind: &str,
        text: &str,
        supersedes: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| {
            self.add_fact_inner(store, session_id, record_id, kind, text, supersedes, key)
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    fn add_fact_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        record_id: &str,
        kind: &str,
        text: &str,
        supersedes: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        // H2: fact text limit; sanitize before storing.
        Self::limit_bytes(text, self.config.limits.max_criterion_bytes, "fact text")?;
        let text = sanitize_text(text);
        let sess = self.session(store, session_id)?;
        let valid_kinds = [
            "attempt",
            "decision",
            "rejection",
            "root_cause",
            "note",
            "judgement",
        ];
        if !valid_kinds.contains(&kind) {
            return Err(err(
                "bad_fact_kind",
                &format!("Fact kind must be one of {valid_kinds:?}."),
                "Use a valid fact kind.",
            ));
        }
        // N1: a judgement fact may be written only by the step's lease holder
        // or by the coordinator role.
        if kind == "judgement" {
            let is_coordinator = sess.role == "coordinator";
            let is_holder = store
                .list_steps_by_state(&self.config.project, "leased")
                .is_ok_and(|steps| {
                    steps.iter().any(|s| {
                        s.record_id == record_id && s.lease_owner.as_deref() == Some(session_id)
                    })
                });
            if !is_coordinator && !is_holder {
                return Err(err(
                    "judgement_not_allowed",
                    "Only the step's holder or the coordinator may write a judgement fact.",
                    "Ask the holder or the coordinator to record the judgement.",
                ));
            }
        }
        let record = store.get_record(record_id)?;
        self.require_item_grants(&record, None, Some(&record.kind))?;
        let fact = crate::store::Fact {
            id: self.uid("fact"),
            record_id: record_id.to_string(),
            kind: kind.to_string(),
            author_session: session_id.to_string(),
            text,
            supersedes: supersedes.map(std::string::ToString::to_string),
            created_at: self.now(),
        };
        store.create_fact(&fact)?;
        let result = serde_json::json!({ "fact_id": fact.id, "kind": kind });
        self.log_event(
            store,
            &self.config.project,
            Some(record_id),
            None,
            Some(session_id),
            "add_fact",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// `file_sentinel_failure`: a failing sentinel files exactly one open record, or attaches to the existing open one.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn file_sentinel_failure(
        &self,
        workflow: &str,
        measurement: &str,
        limit: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| {
            self.file_sentinel_failure_inner(store, workflow, measurement, limit, key)
        })
    }

    fn file_sentinel_failure_inner(
        &self,
        store: &dyn Store,
        workflow: &str,
        measurement: &str,
        limit: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        // Look for an existing open sentinel record for this workflow.
        let existing = store.list_records(&RecordFilter {
            kind: Some("task".into()),
            status: Some("open".into()),
            team: None,
            limit: None,
        })?;
        let open = existing.iter().find(|r| {
            serde_json::from_str::<serde_json::Value>(&r.fields_json)
                .ok()
                .and_then(|f| {
                    f.get("sentinel_for")
                        .and_then(|v| v.as_str())
                        .map(|s| s == workflow)
                })
                .unwrap_or(false)
        });
        if let Some(rec) = open {
            // Attach to the open record: append a fact, do not file a second one.
            let fact = crate::store::Fact {
                id: self.uid("fact"),
                record_id: rec.id.clone(),
                kind: "attempt".into(),
                author_session: "sentinel".into(),
                text: format!("repeat failure: {measurement} (limit {limit})"),
                supersedes: None,
                created_at: self.now(),
            };
            store.create_fact(&fact)?;
            return Ok(serde_json::json!({ "record_id": rec.id, "attached": true }));
        }
        let now = self.now();
        let id = format!("{}#{}", self.config.project, self.uid("rec"));
        let rec = Record {
            id: id.clone(),
            project: self.config.project.clone(),
            kind: "task".into(),
            status: "open".into(),
            fields_json: serde_json::json!({
                "title": format!("Sentinel failure in {}", workflow),
                "criterion": format!("[measurement] {} within {}", measurement, limit),
                "cited": [],
                "sentinel_for": workflow,
            })
            .to_string(),
            links_json: "[]".into(),
            team: None,
            workflow: Some(workflow.to_string()),
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: now.clone(),
            updated_at: now,
            domains: self.record_domains(None)?,
        };
        store.create_record(&rec)?;
        let result = serde_json::json!({ "record_id": id, "attached": false });
        self.log_event(
            store,
            &self.config.project,
            Some(&id),
            None,
            None,
            "sentinel_file",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// A role coordinates when its grants include `answer_question` or `pass_up`.
    fn role_coordinates(&self, role: &str) -> bool {
        self.config.role_tools.get(role).is_some_and(|tools| {
            tools
                .iter()
                .any(|t| t == "answer_question" || t == "pass_up")
        })
    }

    /// True when any configured role can answer or pass a question.
    fn any_coordinator(&self) -> bool {
        self.config.role_tools.values().any(|tools| {
            tools
                .iter()
                .any(|t| t == "answer_question" || t == "pass_up")
        })
    }

    fn question_is_live(state: &str) -> bool {
        state == "open" || state == "passed"
    }

    fn question_awaits_human(store: &dyn Store, step_id: &str) -> Result<bool, EngineError> {
        let questions = store.list_questions_for_step(step_id)?;
        Ok(questions.iter().any(|q| Self::question_is_live(&q.state)))
    }

    /// Withdraw open and passed questions on one step. Does not change the step.
    fn withdraw_live_questions(&self, store: &dyn Store, step_id: &str) -> Result<(), EngineError> {
        let questions = store.list_questions_for_step(step_id)?;
        for mut q in questions {
            if !Self::question_is_live(&q.state) {
                continue;
            }
            q.state = "withdrawn".into();
            store.update_question(&q)?;
            let body = serde_json::json!({
                "question_id": q.id,
                "step_id": q.step_id,
                "record_id": q.record_id,
                "state": "withdrawn",
            });
            self.log_event(
                store,
                &self.config.project,
                Some(&q.record_id),
                Some(&q.step_id),
                None,
                "question_withdrawn",
                None,
                Some(&body.to_string()),
            )?;
        }
        Ok(())
    }

    /// Withdraw the record's live questions. A still-leased step that had one
    /// moves to `needs_check` with its lease cleared. Steps with no live
    /// question are left as they are.
    fn withdraw_questions_of_record(
        &self,
        store: &dyn Store,
        record_id: &str,
    ) -> Result<(), EngineError> {
        let questions = store.list_questions(&self.config.project)?;
        let mut end_steps: Vec<String> = Vec::new();
        for mut q in questions {
            if q.record_id != record_id || !Self::question_is_live(&q.state) {
                continue;
            }
            if let Ok(st) = store.get_step(&q.step_id) {
                if st.state == "leased" && !end_steps.iter().any(|id| id == &st.id) {
                    end_steps.push(st.id);
                }
            }
            q.state = "withdrawn".into();
            store.update_question(&q)?;
            let body = serde_json::json!({
                "question_id": q.id,
                "step_id": q.step_id,
                "record_id": q.record_id,
                "state": "withdrawn",
            });
            self.log_event(
                store,
                &self.config.project,
                Some(&q.record_id),
                Some(&q.step_id),
                None,
                "question_withdrawn",
                None,
                Some(&body.to_string()),
            )?;
        }
        for step_id in end_steps {
            let mut st = store.get_step(&step_id)?;
            if st.state != "leased" {
                continue;
            }
            st.state = "needs_check".into();
            st.lease_owner = None;
            st.lease_expires_at = None;
            store.update_step(&st)?;
            store.delete_resource_leases_for_step(&step_id)?;
        }
        Ok(())
    }

    fn answered_body(q: &Question) -> CallResult {
        let mut body = serde_json::json!({
            "question_id": q.id,
            "step_id": q.step_id,
            "record_id": q.record_id,
            "state": "answered",
            "answered_by": q.answered_by,
        });
        if let Some(obj) = body.as_object_mut() {
            if let Some(answer) = &q.answer {
                obj.insert("answer".into(), serde_json::json!(answer));
            }
            if let Some(at) = &q.answered_at {
                obj.insert("answered_at".into(), serde_json::json!(at));
            }
        }
        body
    }

    /// Replay stores ids and state. The answer is read from the row.
    fn attach_answer(store: &dyn Store, value: &mut CallResult) {
        let Some(id) = value.get("question_id").and_then(|v| v.as_str()) else {
            return;
        };
        let Ok(q) = store.get_question(id) else {
            return;
        };
        let Some(obj) = value.as_object_mut() else {
            return;
        };
        if let Some(answer) = q.answer {
            obj.insert("answer".into(), serde_json::json!(answer));
        }
        if let Some(at) = q.answered_at {
            obj.insert("answered_at".into(), serde_json::json!(at));
        }
        if let Some(who) = q.answered_by {
            obj.insert("answered_by".into(), serde_json::json!(who));
        }
    }

    fn bad_question() -> EngineError {
        err(
            "bad_question",
            "The question is empty.",
            "Write the question and retry.",
        )
    }

    fn bad_answer() -> EngineError {
        err(
            "bad_answer",
            "The answer is empty.",
            "Write the answer and retry.",
        )
    }

    fn not_coordinator() -> EngineError {
        err(
            "not_coordinator",
            "Only a role with coordinate can answer or pass a question.",
            "Ask a coordinator, or pass the question to the person.",
        )
    }

    fn no_question() -> EngineError {
        err(
            "no_question",
            "No question with that id.",
            "Check the question id.",
        )
    }

    fn wrong_state(state: &str) -> EngineError {
        err(
            "wrong_state",
            &format!("This question is {state}."),
            "Answer an open question, or pass a passed question to the person.",
        )
    }

    /// `ask`: the holder asks. With no coordinator the question is `passed`.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn ask(
        &self,
        session_id: &str,
        step_id: &str,
        question: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.ask_inner(store, session_id, step_id, question, key))
    }

    fn ask_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        step_id: &str,
        question: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        let sess = self.session(store, session_id)?;
        self.renew_leases(store, session_id)?;
        let step = store
            .get_step(step_id)
            .map_err(|_err| err("no_step", "No such step.", "Check the step id."))?;
        if step.state != "leased" || step.lease_owner.as_deref() != Some(session_id) {
            return Err(err(
                "not_holder",
                "Only the lease holder can ask.",
                "Claim the step first.",
            ));
        }
        Self::limit_bytes(question, QUESTION_MAX_BYTES, "question")?;
        let question = sanitize_text(question);
        if question.is_empty() {
            return Err(Self::bad_question());
        }
        let existing = store.list_questions_for_step(step_id)?;
        let unanswered = existing
            .iter()
            .filter(|q| Self::question_is_live(&q.state))
            .count();
        if unanswered >= MAX_UNANSWERED_QUESTIONS {
            return Err(err(
                "too_large",
                "A step can have at most 5 unanswered questions.",
                "Answer or withdraw one before asking another.",
            ));
        }
        let state = if self.any_coordinator() {
            "open"
        } else {
            "passed"
        };
        let row = Question {
            id: self.uid("q"),
            project: self.config.project.clone(),
            record_id: step.record_id.clone(),
            step_id: step.id,
            asked_by_session: session_id.to_string(),
            asked_by_role: Some(sess.role),
            pass_up_note: None,
            state: state.to_string(),
            question,
            answer: None,
            answered_by: None,
            created_at: self.now(),
            answered_at: None,
        };
        store.create_question(&row)?;
        crate::failpoint!("ask_mid");
        let result = serde_json::json!({
            "question_id": row.id,
            "step_id": row.step_id,
            "record_id": row.record_id,
            "state": state,
        });
        self.log_event(
            store,
            &self.config.project,
            Some(&row.record_id),
            Some(&row.step_id),
            Some(session_id),
            "ask",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// `answer_question`: a coordinator answers an `open` question.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn answer_question(
        &self,
        session_id: &str,
        question_id: &str,
        answer: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.answer_question_inner(store, session_id, question_id, answer, key))
    }

    fn answer_question_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        question_id: &str,
        answer: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(mut r) = Self::check_idem(store, key)? {
            Self::attach_answer(store, &mut r);
            return Ok(r);
        }
        let sess = self.session(store, session_id)?;
        if !self.role_coordinates(&sess.role) {
            return Err(Self::not_coordinator());
        }
        let question = store
            .get_question(question_id)
            .map_err(|_err| Self::no_question())?;
        let record = store.get_record(&question.record_id)?;
        self.require_item_grants(&record, Some("coordinate"), None)?;
        self.renew_leases(store, session_id)?;
        self.finish_answer(
            store,
            question_id,
            answer,
            "open",
            session_id,
            Some(session_id),
            key,
        )
    }

    /// The person answers a `passed` question. The key is stable per question.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn answer_question_as_person(
        &self,
        question_id: &str,
        answer: &str,
    ) -> Result<CallResult, EngineError> {
        let key = format!("owner-answer:{question_id}");
        self.run_tx(|store| {
            if question_id.is_empty() && answer.is_empty() {
                return Err(Self::bad_answer());
            }
            if question_id.is_empty() {
                return Err(Self::no_question());
            }
            if let Some(mut r) = Self::check_idem(store, &key)? {
                Self::attach_answer(store, &mut r);
                return Ok(r);
            }
            self.finish_answer(store, question_id, answer, "passed", "person", None, &key)
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the parameter list is the call contract"
    )]
    fn finish_answer(
        &self,
        store: &dyn Store,
        question_id: &str,
        answer: &str,
        allowed: &str,
        who: &str,
        session_id: Option<&str>,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        let mut q = store
            .get_question(question_id)
            .map_err(|_err| Self::no_question())?;
        if q.state == "answered" {
            return Ok(Self::answered_body(&q));
        }
        Self::limit_bytes(answer, ANSWER_MAX_BYTES, "answer")?;
        let answer = sanitize_text(answer);
        if answer.is_empty() {
            return Err(Self::bad_answer());
        }
        if q.state != allowed {
            return Err(Self::wrong_state(&q.state));
        }
        q.state = "answered".into();
        q.answer = Some(answer);
        q.answered_by = Some(who.to_string());
        q.answered_at = Some(self.now());
        store.update_question(&q)?;
        let stored = serde_json::json!({
            "question_id": q.id,
            "step_id": q.step_id,
            "record_id": q.record_id,
            "state": "answered",
            "answered_by": who,
        });
        self.log_event(
            store,
            &self.config.project,
            Some(&q.record_id),
            Some(&q.step_id),
            session_id,
            "answer_question",
            Some(key),
            Some(&stored.to_string()),
        )?;
        Ok(Self::answered_body(&q))
    }

    /// `pass_up`: a coordinator marks an `open` question `passed`.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    pub fn pass_up(
        &self,
        session_id: &str,
        question_id: &str,
        note: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        self.run_tx(|store| self.pass_up_inner(store, session_id, question_id, note, key))
    }

    fn pass_up_inner(
        &self,
        store: &dyn Store,
        session_id: &str,
        question_id: &str,
        note: &str,
        key: &str,
    ) -> Result<CallResult, EngineError> {
        if let Some(r) = Self::check_idem(store, key)? {
            return Ok(r);
        }
        let sess = self.session(store, session_id)?;
        if !self.role_coordinates(&sess.role) {
            return Err(Self::not_coordinator());
        }
        self.renew_leases(store, session_id)?;
        let mut q = store
            .get_question(question_id)
            .map_err(|_err| Self::no_question())?;
        let record = store.get_record(&q.record_id)?;
        self.require_item_grants(&record, Some("coordinate"), None)?;
        if q.state == "passed" {
            return Ok(serde_json::json!({
                "question_id": q.id,
                "step_id": q.step_id,
                "record_id": q.record_id,
                "state": "passed",
            }));
        }
        if q.state != "open" {
            return Err(Self::wrong_state(&q.state));
        }
        Self::limit_bytes(note, PASS_NOTE_MAX_BYTES, "note")?;
        let note = sanitize_text(note);
        q.pass_up_note = (!note.trim().is_empty()).then(|| note.trim().to_owned());
        q.state = "passed".into();
        store.update_question(&q)?;
        let result = serde_json::json!({
            "question_id": q.id,
            "step_id": q.step_id,
            "record_id": q.record_id,
            "state": "passed",
        });
        self.log_event(
            store,
            &self.config.project,
            Some(&q.record_id),
            Some(&q.step_id),
            Some(session_id),
            "pass_up",
            Some(key),
            Some(&result.to_string()),
        )?;
        Ok(result)
    }

    /// tick: the sweeper pass. Moves expired leases, and inactive leases that
    /// are not waiting on a person, to `needs_check`. Fires schedules.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Tool`] when the call is refused and
    /// [`EngineError::Store`] when the store read or write fails.
    #[expect(
        clippy::too_many_lines,
        reason = "the sweeper is one pass; splitting it splits the order of the sweeps"
    )]
    pub fn tick(&self) -> Result<serde_json::Value, EngineError> {
        let store: &dyn Store = &*self.store;
        let now = self.now();
        let now_ep = self.clock.now_epoch();
        // N4: expired resource leases free their capacity.
        store.delete_expired_resource_leases(&now)?;
        let mut moved = 0i64;
        let leased = store.list_steps_by_state(&self.config.project, "leased")?;
        for step in leased {
            let expired = step
                .lease_expires_at
                .as_deref()
                .is_some_and(|e| e <= now.as_str());
            let inactive = step.last_activity_at.as_deref().is_some_and(|a| {
                parse_epoch(a)
                    .is_some_and(|t| now_ep.saturating_sub(t) >= self.config.lease.inactivity_secs)
            });
            // A step waiting on an open or passed question is not swept for
            // inactivity. The lease maximum still applies, and then its
            // questions are withdrawn.
            let waiting = Self::question_awaits_human(store, &step.id)?;
            if expired || (inactive && !waiting) {
                let key = format!("sweep:{}:{}:needs_check", step.id, step.attempt);
                if store.get_event_by_key(&key)?.is_none() {
                    let step_id = step.id.clone();
                    let rec_id = step.record_id;
                    let project = self.config.project.clone();
                    let inactivity_secs = self.config.lease.inactivity_secs;
                    let outcome = self.run_tx(|tx| {
                        let Ok(mut st) = tx.get_step(&step_id) else {
                            return Ok(serde_json::json!({"skipped": true}));
                        };
                        if st.state != "leased" {
                            return Ok(serde_json::json!({"skipped": true}));
                        }
                        let still_expired = st
                            .lease_expires_at
                            .as_deref()
                            .is_some_and(|e| e <= now.as_str());
                        let still_inactive = st.last_activity_at.as_deref().is_some_and(|a| {
                            parse_epoch(a)
                                .is_some_and(|t| now_ep.saturating_sub(t) >= inactivity_secs)
                        });
                        let still_waiting = Self::question_awaits_human(tx, &step_id)?;
                        if !(still_expired || (still_inactive && !still_waiting)) {
                            return Ok(serde_json::json!({"skipped": true}));
                        }
                        st.state = "needs_check".into();
                        st.lease_owner = None;
                        st.lease_expires_at = None;
                        tx.update_step(&st)?;
                        tx.delete_resource_leases_for_step(&step_id)?;
                        self.withdraw_live_questions(tx, &step_id)?;
                        crate::failpoint!("tick_mid");
                        self.log_event(
                            tx,
                            &project,
                            Some(&rec_id),
                            Some(&step_id),
                            None,
                            "sweep",
                            Some(&key),
                            None,
                        )?;
                        Ok(serde_json::json!({"swept": step_id}))
                    })?;
                    if outcome.get("swept").is_some() {
                        moved += 1;
                    }
                }
            }
        }
        // Fire due schedules.
        let mut fired = 0i64;
        for sched in store.list_due_schedules(&now)? {
            let key = format!("sched:{}:{}", sched.id, now);
            if store.get_event_by_key(&key)?.is_none() {
                // One transaction per fired schedule. C4: the fire starts a run
                // on the most recently updated open record of the workflow's
                // kind; with none, log schedule_skipped and advance.
                let sched_id = sched.id.clone();
                let workflow_name = sched.workflow.clone();
                let cron = sched.cron;
                let project = self.config.project.clone();
                self.run_tx(|tx| {
                    let next = cron_next(&cron, now_ep).map_or_else(|| self.clock.plus_seconds(86400), fmt_epoch_pub);
                    tx.update_schedule_fire(&sched_id, &next)?;
                    let wf = self
                        .config
                        .board
                        .workflows
                        .iter()
                        .find(|w| w.name == workflow_name);
                    let target = wf.and_then(|w| {
                        let mut recs = if w.applies_to.contains(',') {
                            let mut all = tx
                                .list_records(&RecordFilter {
                                    kind: None,
                                    status: Some("open".into()),
                                    team: None,
                                    limit: None,
                                })
                                .ok()?;
                            all.retain(|rec| {
                                super::pm::kind_covered(&w.applies_to, &rec.kind)
                            });
                            all
                        } else {
                            tx.list_records(&RecordFilter {
                                kind: Some(w.applies_to.clone()),
                                status: Some("open".into()),
                                team: None,
                                limit: None,
                            })
                            .ok()?
                        };
                        recs.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                        recs.into_iter().next()
                    });
                    match target {
                        Some(rec) => {
                            let r = self
                                .start_run_inner(tx, &rec.id, &workflow_name, &format!("{key}:run"))?;
                            self.log_event(
                                tx,
                                &project,
                                Some(&rec.id),
                                None,
                                None,
                                "schedule_fire",
                                Some(&key),
                                Some(&r.to_string()),
                            )?;
                        }
                        None => {
                            self.log_event(
                                tx,
                                &project,
                                None,
                                None,
                                None,
                                "schedule_skipped",
                                Some(&key),
                                Some(
                                    &serde_json::json!({"reason": "no open record of the workflow kind"})
                                        .to_string(),
                                ),
                            )?;
                        }
                    }
                    Ok(serde_json::json!({"fired": sched_id}))
                })?;
                fired += 1;
            }
        }
        self.telemetry_tick();
        Ok(serde_json::json!({ "moved_to_needs_check": moved, "schedules_fired": fired }))
    }
}

/// Compute the frozen bar digest over title, criterion, cited rows.
#[must_use]
pub fn compute_bar_digest(rec: &Record) -> String {
    let fields: serde_json::Value =
        serde_json::from_str(&rec.fields_json).unwrap_or(serde_json::Value::Null);
    let title = fields.get("title").and_then(|v| v.as_str()).unwrap_or("");
    let criterion = fields
        .get("criterion")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let cited = fields
        .get("cited")
        .map_or_else(String::new, std::string::ToString::to_string);
    let mut h = Sha256::new();
    h.update(title.as_bytes());
    h.update(b"\0");
    h.update(criterion.as_bytes());
    h.update(b"\0");
    h.update(cited.as_bytes());
    hex::encode(h.finalize())
}

/// Parse our ISO-ish timestamp back to epoch seconds (approximate, for comparisons).
pub(crate) fn parse_epoch(s: &str) -> Option<i64> {
    // Expects "YYYY-MM-DDTHH:MM:SSZ".
    let s = s.strip_suffix('Z')?;
    let mut parts = s.split(['-', 'T', ':']);
    let y: i64 = parts.next()?.parse().ok()?;
    let mo: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    let h: i64 = parts.next()?.parse().ok()?;
    let mi: i64 = parts.next()?.parse().ok()?;
    let sec: i64 = parts.next()?.parse().ok()?;
    // Days-from-civil (Hinnant).
    let y_adj = if mo <= 2 { y - 1 } else { y };
    let era = y_adj.div_euclid(400);
    let yoe = y_adj - era * 400;
    let mp = if mo > 2 { mo - 3 } else { mo + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86400 + h * 3600 + mi * 60 + sec)
}

/// Compute the next fire time (epoch seconds) for a five-field cron expression
/// (minute hour day-of-month month day-of-week), starting after `from_epoch`.
/// Supports `*`, `*/n`, `a`, `a-b`, and comma lists. Day-of-week 0/7 = Sunday.
#[expect(
    clippy::too_many_lines,
    reason = "parsing and the civil-time scan share one field contract"
)]
#[must_use]
pub fn cron_next(expr: &str, from_epoch: i64) -> Option<i64> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return None;
    }
    let parse_field =
        |field: &str, min: u32, max: u32, names: &[(&str, u32)]| -> Option<Vec<bool>> {
            let slots = usize::try_from(u64::from(max).saturating_add(1)).unwrap_or(0);
            let mut out = vec![false; slots];
            let resolve = |token: &str| -> Option<u32> {
                let low = token.to_lowercase();
                for (name, value) in names {
                    if low == *name {
                        return Some(*value);
                    }
                }
                token.parse().ok()
            };
            for part in field.split(',') {
                let (range, step) = match part.split_once('/') {
                    Some((head, step_text)) => (head, step_text.parse::<u32>().ok()?),
                    None => (part, 1),
                };
                if step == 0 {
                    return None;
                }
                let (lo, hi) = if range == "*" {
                    (min, max)
                } else if let Some((start, end)) = range.split_once('-') {
                    (resolve(start)?, resolve(end)?)
                } else {
                    let value = resolve(range)?;
                    (value, value)
                };
                if lo < min || hi > max || lo > hi {
                    return None;
                }
                let mut value = lo;
                while value <= hi {
                    let slot = usize::try_from(value).ok().and_then(|i| out.get_mut(i))?;
                    *slot = true;
                    value += step;
                }
            }
            Some(out)
        };
    let dow_names = [
        ("sun", 0),
        ("mon", 1),
        ("tue", 2),
        ("wed", 3),
        ("thu", 4),
        ("fri", 5),
        ("sat", 6),
    ];
    let month_names = [
        ("jan", 1),
        ("feb", 2),
        ("mar", 3),
        ("apr", 4),
        ("may", 5),
        ("jun", 6),
        ("jul", 7),
        ("aug", 8),
        ("sep", 9),
        ("oct", 10),
        ("nov", 11),
        ("dec", 12),
    ];
    let minutes = parse_field(fields.first().copied()?, 0, 59, &[])?;
    let hours = parse_field(fields.get(1).copied()?, 0, 23, &[])?;
    let days_of_month = parse_field(fields.get(2).copied()?, 1, 31, &[])?;
    let months = parse_field(fields.get(3).copied()?, 1, 12, &month_names)?;
    let weekdays = parse_field(fields.get(4).copied()?, 0, 7, &dow_names)?;
    let sunday_as_seven = weekdays.get(7).copied().unwrap_or(false);
    let on = |bits: &[bool], n: i64| -> bool {
        usize::try_from(n)
            .ok()
            .and_then(|i| bits.get(i).copied())
            .unwrap_or(false)
    };

    // Scan forward minute by minute from from_epoch+60, up to ~5 years.
    let mut instant = from_epoch + 60 - (from_epoch + 60).rem_euclid(60);
    let limit = from_epoch + 5 * 366 * 86_400;
    while instant < limit {
        let days = instant.div_euclid(86_400);
        let secs = instant.rem_euclid(86_400);
        let hour = secs / 3600;
        let minute = (secs % 3600) / 60;
        // civil from days
        let days_z = days + 719_468;
        let day_of_era = days_z.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_prime = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
        let month = if month_prime < 10 {
            month_prime + 3
        } else {
            month_prime - 9
        };
        let weekday = (days + 4).rem_euclid(7); // 1970-01-01 was Thursday
        if on(&minutes, minute)
            && on(&hours, hour)
            && on(&months, month)
            && on(&days_of_month, day)
            && (on(&weekdays, weekday) || (weekday == 0 && sunday_as_seven))
        {
            return Some(instant);
        }
        instant += 60;
    }
    None
}

/// Format epoch seconds as ISO 8601 UTC (public wrapper).
#[must_use]
pub fn fmt_epoch_pub(epoch: i64) -> String {
    crate::engine::clock::format_epoch(epoch)
}

#[cfg(test)]
mod grant_tests {
    use super::{Engine, EngineConfig};
    use crate::config::domains::{Domain, DomainGrants};

    fn old_grant_check(
        verify: bool,
        product: bool,
        [role_kind, item_kind, item_write, item_test]: [bool; 4],
    ) -> bool {
        if verify {
            return item_test;
        }
        if product && !role_kind {
            return false;
        }
        item_write && item_kind
    }

    #[test]
    fn claim_and_action_grants_match_the_previous_inline_checks() {
        for domain in ["code", "product", "growth", "security", "ops"] {
            check_grant_matrix(domain);
        }
    }

    fn check_grant_matrix(domain: &str) {
        let domains = [domain.to_string()];
        let mut config = EngineConfig::default();
        for kind in ["task", "vision"] {
            for mask in 0_u8..32 {
                let role_kind = mask & 1 != 0;
                let role_test = mask & 2 != 0;
                let item_kind = mask & 4 != 0;
                let item_write = mask & 8 != 0;
                let item_test = mask & 16 != 0;
                let role = serde_json::from_value(serde_json::json!({
                    "skill": "matrix",
                    "writes": if role_kind { vec![kind] } else { vec![] },
                    "tools": if role_test { vec!["test"] } else { vec![] },
                }))
                .unwrap();
                config.board.roles.roles.insert("matrix".into(), role);
                config.board.domains.domains.insert(
                    domain.into(),
                    Domain {
                        grants: Some(DomainGrants {
                            tools: [("write", item_write), ("test", item_test)]
                                .into_iter()
                                .filter(|(_, permitted)| *permitted)
                                .map(|(name, _)| name.to_string())
                                .collect(),
                            writes: item_kind.then(|| kind.to_string()).into_iter().collect(),
                            ..DomainGrants::default()
                        }),
                        ..Domain::default()
                    },
                );
                for verify in [false, true] {
                    let actual = if verify {
                        Engine::check_verify_grants(&config, &domains)
                    } else {
                        Engine::check_submit_grants(&config, &domains, "matrix", kind)
                    };
                    assert_eq!(
                        actual.is_ok(),
                        old_grant_check(
                            verify,
                            kind == "vision",
                            [role_kind, item_kind, item_write, item_test],
                        ),
                        "domain={domain} kind={kind} mask={mask} verify={verify}",
                    );
                }
            }
        }
    }
}
