#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! Product documents: kinds, the product-change workflow, guards, and token export.

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use clap::Parser;
use hboard::api::server::{router, ApiState};
use hboard::cli::Cli;
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig, EngineError};
use hboard_core::product::{self, sample_tokens};
use hboard_core::store::content::ContentStore;
use hboard_core::store::{Agent, Record, Store, StoreError};
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const NOW: i64 = 1_700_000_000;

fn hash_token(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

struct F {
    engine: Engine,
    store: Arc<SqliteStore>,
    strategist: String,
    designer: String,
    critic_gpt: String,
    critic_claude: String,
    builder: String,
}

struct Drafted {
    record_id: String,
    step_id: String,
}

fn fixture() -> F {
    open_fixture(Arc::new(SqliteStore::in_memory().unwrap()))
}

fn open_fixture(store: Arc<SqliteStore>) -> F {
    let clock = Arc::new(FakeClock::new(NOW));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(&store),
        clock,
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    );
    for (id, role, token) in [
        ("strategist", "strategist", "s-tok"),
        ("designer", "designer", "d-tok"),
        ("critic-gpt", "critic", "c-gpt"),
        ("critic-claude", "critic", "c-claude"),
        ("builder", "builder", "b-tok"),
    ] {
        store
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
    }
    let join = |token: &str, model: &str, role: &str, team: &str, key: &str| {
        engine
            .join(token, "t", model, None, team, role, key)
            .unwrap()
            .json_field("session_id")
            .as_str()
            .unwrap()
            .to_string()
    };
    F {
        strategist: join("s-tok", "claude-sonnet", "strategist", "design", "j-s"),
        designer: join("d-tok", "claude-sonnet", "designer", "design", "j-d"),
        critic_gpt: join("c-gpt", "gpt-5", "critic", "design", "j-cg"),
        critic_claude: join("c-claude", "claude-opus", "critic", "design", "j-cc"),
        builder: join("b-tok", "claude-sonnet", "builder", "implementation", "j-b"),
        engine,
        store,
    }
}

fn tool_code(error: EngineError) -> String {
    match error {
        EngineError::Tool(tool) => tool.code,
        EngineError::Store(store) => panic!("expected a tool error, got {store}"),
    }
}

fn evidence(body: &str, fields: &Value) -> String {
    json!({ "body": body, "fields": fields }).to_string()
}

fn vision_fields() -> Value {
    json!({"statement": "A board people trust.", "principles": ["plain"], "non_goals": ["canon"]})
}

fn persona_fields() -> Value {
    json!({"name": "Ada", "goals": ["ship"], "frustrations": ["drift"], "context": "owner", "priority": 1})
}

fn decision_fields(text: &str, supersedes: Option<&str>) -> Value {
    let mut fields = json!({"context": "now", "decision": text, "consequences": "later"});
    if let Some(id) = supersedes {
        fields
            .as_object_mut()
            .unwrap()
            .insert("supersedes".into(), json!(id));
    }
    fields
}

fn design_fields() -> Value {
    json!({
        "tokens": sample_tokens(),
        "principles": ["contrast"],
        "components_notes": ["Body copy uses {token:color.light.text}."]
    })
}

fn experience_fields() -> Value {
    json!({
        "journey": "file",
        "steps": ["draft"],
        "states": {"empty": "none", "error": "fix", "loading": "wait"},
        "copy_rules": ["short"]
    })
}

fn session_for<'a>(f: &'a F, kind: &str) -> &'a str {
    if kind == "design" || kind == "experience" {
        &f.designer
    } else {
        &f.strategist
    }
}

fn draft(f: &F, kind: &str, body: &str, fields: &Value, key: &str) -> Drafted {
    let session = session_for(f, kind);
    let result = f
        .engine
        .propose_document(Some(session), kind, body, fields, None, false, key)
        .unwrap();
    let record_id = result.json_field("record_id").as_str().unwrap().to_string();
    let step_id = result.json_field("step_id").as_str().unwrap().to_string();
    f.engine
        .claim_next(session, Some(&record_id), &format!("{key}-c"))
        .unwrap();
    f.engine
        .submit(
            session,
            &step_id,
            "abc123",
            &evidence(body, fields),
            &format!("{key}-s"),
        )
        .unwrap();
    Drafted { record_id, step_id }
}

fn accept_and_approve(f: &F, drafted: &Drafted, key: &str) {
    let claimed = f
        .engine
        .claim_next(
            &f.critic_gpt,
            Some(&drafted.record_id),
            &format!("{key}-cc"),
        )
        .unwrap();
    assert_eq!(
        claimed.json_field("step_id").as_str().unwrap(),
        drafted.step_id,
        "the critic claims the draft"
    );
    f.engine
        .verify(
            &f.critic_gpt,
            &drafted.step_id,
            "accept",
            Some("ok"),
            None,
            None,
            &format!("{key}-v"),
        )
        .unwrap();
    let approvals = f.store.list_pending_approvals("default").unwrap();
    let approval = approvals
        .iter()
        .find(|item| {
            f.store
                .get_step(&item.step_id)
                .is_ok_and(|step| step.record_id == drafted.record_id)
        })
        .unwrap();
    f.engine
        .decide_approval(&approval.id, "approve", None, &format!("{key}-a"))
        .unwrap();
}

fn bare(id: &str, kind: &str, status: &str, fields: &Value) -> Record {
    Record {
        id: id.into(),
        project: "default".into(),
        kind: kind.into(),
        status: status.into(),
        fields_json: fields.to_string(),
        links_json: "[]".into(),
        team: None,
        workflow: None,
        run_id: None,
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "t".into(),
        updated_at: "t".into(),
    }
}

#[test]
fn each_kind_round_trips_and_a_gap_is_refused() {
    let f = fixture();
    let cases = [
        ("vision", "Vision body.", vision_fields()),
        ("persona", "Ada files the work.", persona_fields()),
        (
            "decision",
            "Ship the documents.",
            decision_fields("ship", None),
        ),
        ("design", "Light and dark.", design_fields()),
        ("experience", "Filing journey.", experience_fields()),
    ];
    for (kind, body, fields) in cases {
        let drafted = draft(&f, kind, body, &fields, kind);
        let step = f.store.get_step(&drafted.step_id).unwrap();
        if kind == "design" || kind == "experience" {
            assert_eq!(step.role, "designer", "{kind} draft role");
            assert_eq!(step.name, "designer.draft", "{kind} draft name");
        } else {
            assert_eq!(step.role, "strategist", "{kind} draft role");
        }
        accept_and_approve(&f, &drafted, &format!("{kind}-done"));
        let doc = f.engine.get_document(&drafted.record_id).unwrap();
        assert_eq!(doc.json_field("status"), "current", "{kind} is current");
        assert_eq!(doc.json_field("body"), body, "{kind} body");
        let history = f.engine.document_revisions(&drafted.record_id).unwrap();
        let revisions = history.json_field("revisions").as_array().unwrap();
        assert_eq!(revisions.len(), 1, "{kind} has one revision");
        assert_eq!(
            revisions.first().unwrap().json_field("diff"),
            "",
            "{kind} first diff is empty"
        );
    }
    let err = f
        .engine
        .propose_document(
            Some(&f.strategist),
            "vision",
            "gap",
            &json!({"principles": ["plain"], "non_goals": []}),
            None,
            false,
            "gap",
        )
        .unwrap_err();
    assert_eq!(tool_code(err), "schema_invalid", "a gap is refused");
}

#[test]
fn guards_refuse_and_a_bad_submit_does_not_publish() {
    let f = fixture();
    let before = f.engine.list_documents(None).unwrap();
    assert!(
        before
            .json_field("documents")
            .as_array()
            .unwrap()
            .is_empty(),
        "the fixture starts empty"
    );
    let missing = f
        .engine
        .propose_document(
            Some(&f.strategist),
            "decision",
            "cite",
            &json!({"context": "c", "decision": "d", "consequences": "k", "cites": ["missing"]}),
            None,
            false,
            "cite-missing",
        )
        .unwrap_err();
    assert_eq!(tool_code(missing), "reference_missing", "unknown cite");
    f.store
        .create_record(&bare(
            "default#epic1",
            "epic",
            "open",
            &json!({"title": "Epic"}),
        ))
        .unwrap();
    let cited = draft(
        &f,
        "decision",
        "Cites the epic.",
        &json!({"context": "c", "decision": "d", "consequences": "k", "supersedes": "default#epic1"}),
        "cite-epic",
    );
    assert_eq!(
        f.store.get_record(&cited.record_id).unwrap().kind,
        "decision",
        "an epic citation is a resolved reference"
    );
    design_guards_refuse(&f);
    refused_submit_does_not_publish(&f);
}

fn low_contrast_fields() -> Value {
    json!({
        "tokens": {
            "color": {
                "light": {"background": "#ffffff", "surface": "#ffffff", "text": "#777777", "accent": "#1d4ed8", "danger": "#b91c1c"},
                "dark": {"background": "#ffffff", "surface": "#ffffff", "text": "#777777", "accent": "#1d4ed8", "danger": "#b91c1c"}
            },
            "type": {"scale": {"body": 16}},
            "space": {"sm": 4},
            "radius": {"sm": 4},
            "elevation": {"flat": 0},
            "motion": {"fast": 120},
            "contrast": [{"foreground": "text", "background": "background", "minimum": 4.5}]
        },
        "principles": [],
        "components_notes": []
    })
}

fn design_guards_refuse(f: &F) {
    let low = low_contrast_fields();
    let contrast = f
        .engine
        .propose_document(Some(&f.designer), "design", "low", &low, None, false, "low")
        .unwrap_err();
    assert_eq!(
        tool_code(contrast),
        "contrast_failed",
        "4.5 boundary refuses"
    );
    let mut tokens = sample_tokens();
    tokens
        .get_mut("color")
        .and_then(|color| color.get_mut("dark"))
        .and_then(|set| set.as_object_mut())
        .unwrap()
        .remove("danger");
    let unpaired = f
        .engine
        .propose_document(
            Some(&f.designer),
            "design",
            "unpaired",
            &json!({"tokens": tokens, "principles": [], "components_notes": []}),
            None,
            false,
            "unpaired",
        )
        .unwrap_err();
    assert_eq!(
        tool_code(unpaired),
        "tokens_invalid",
        "dark is missing danger"
    );
    let orphan = f
        .engine
        .propose_document(
            Some(&f.designer),
            "design",
            "orphan",
            &json!({"tokens": sample_tokens(), "principles": [], "components_notes": ["Uses {token:color.light.missing}."]}),
            None,
            false,
            "orphan",
        )
        .unwrap_err();
    assert_eq!(tool_code(orphan), "orphan_token", "unknown token");
}

fn refused_submit_does_not_publish(f: &F) {
    let drafted = f
        .engine
        .propose_document(
            Some(&f.designer),
            "design",
            "Good.",
            &design_fields(),
            None,
            false,
            "good-design",
        )
        .unwrap();
    let record_id = drafted
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();
    let step_id = drafted.json_field("step_id").as_str().unwrap().to_string();
    f.engine
        .claim_next(&f.designer, Some(&record_id), "good-design-c")
        .unwrap();
    let bad_submit = f
        .engine
        .submit(
            &f.designer,
            &step_id,
            "abc123",
            &evidence("Good.", &low_contrast_fields()),
            "good-design-bad",
        )
        .unwrap_err();
    assert_eq!(tool_code(bad_submit), "contrast_failed", "submit rechecks");
    assert_eq!(
        f.store.get_step(&step_id).unwrap().state,
        "leased",
        "a refused submit does not advance"
    );
    assert!(
        f.store.document_pointer(&record_id).unwrap().is_none(),
        "a refused submit publishes nothing"
    );
}

#[test]
fn approving_a_successor_supersedes_the_old_decision() {
    let f = fixture();
    let first = draft(
        &f,
        "decision",
        "First.",
        &decision_fields("ship", None),
        "dec-1",
    );
    accept_and_approve(&f, &first, "dec-1-done");
    let stored = f.store.get_record(&first.record_id).unwrap();
    let fields: Value = serde_json::from_str(&stored.fields_json).unwrap();
    assert_eq!(
        product::mapped_decision_status(&stored.status, &fields),
        "accepted",
        "approval accepts the decision"
    );
    let edit = f
        .engine
        .propose_document(
            Some(&f.strategist),
            "decision",
            "Edited.",
            &decision_fields("changed", None),
            Some(&first.record_id),
            false,
            "dec-edit",
        )
        .unwrap_err();
    assert_eq!(tool_code(edit), "decision_immutable", "no in-place edit");
    let second = draft(
        &f,
        "decision",
        "Second.",
        &decision_fields("replace", Some(&first.record_id)),
        "dec-2",
    );
    accept_and_approve(&f, &second, "dec-2-done");
    let old = f.store.get_record(&first.record_id).unwrap();
    let old_fields: Value = serde_json::from_str(&old.fields_json).unwrap();
    assert_eq!(old.status, "superseded", "the old row stays");
    assert_eq!(
        product::mapped_decision_status(&old.status, &old_fields),
        "superseded",
        "the old decision is superseded"
    );
    assert!(
        f.store
            .document_pointer(&first.record_id)
            .unwrap()
            .is_some(),
        "the old mirror stays readable"
    );
    let view = f.engine.get_document(&first.record_id).unwrap();
    assert_eq!(view.json_field("status"), "superseded", "read status");
    assert_eq!(view.json_field("body"), "First.", "the old body stays");
    assert_eq!(
        f.engine
            .get_document(&second.record_id)
            .unwrap()
            .json_field("status"),
        "current",
        "the successor is current"
    );
}

#[test]
fn legacy_planner_decisions_still_load() {
    let f = fixture();
    let fields = json!({"title": "Ship it", "criterion": "done", "cited": []});
    f.store
        .create_record(&bare("default#legacy", "decision", "approved", &fields))
        .unwrap();
    f.store
        .create_record(&bare("default#legacy-open", "decision", "open", &fields))
        .unwrap();
    let approved = f.store.get_record("default#legacy").unwrap();
    let open = f.store.get_record("default#legacy-open").unwrap();
    assert_eq!(
        product::mapped_decision_status("approved", &fields),
        "accepted",
        "an approved planner row is accepted"
    );
    assert_eq!(
        product::mapped_decision_status("open", &fields),
        "proposed",
        "an open planner row is proposed"
    );
    assert_eq!(
        product::mapped_decision_status("approved", &json!({"status": "published", "title": "x"})),
        "accepted",
        "an unknown field status falls back to the record"
    );
    assert!(
        product::check_schema(Some(&approved), None).is_ok(),
        "the approved planner row passes schema_valid"
    );
    assert!(
        product::check_schema(Some(&open), None).is_ok(),
        "the open planner row passes schema_valid"
    );
    let listed = f.engine.list_documents(Some("decision")).unwrap();
    assert_eq!(
        listed.json_field("documents").as_array().unwrap().len(),
        2,
        "both planner rows are listed"
    );
}

#[test]
fn product_trio_is_independent_for_strategist_and_designer() {
    let f = fixture();
    let vision = draft(&f, "vision", "Vision.", &vision_fields(), "ind-v");
    let same = f
        .engine
        .verify(
            &f.critic_claude,
            &vision.step_id,
            "accept",
            None,
            None,
            None,
            "ind-v-same",
        )
        .unwrap_err();
    assert_eq!(
        tool_code(same),
        "same_family",
        "strategist family is refused"
    );
    f.engine
        .claim_next(&f.critic_gpt, Some(&vision.record_id), "ind-v-cc")
        .unwrap();
    f.engine
        .verify(
            &f.critic_gpt,
            &vision.step_id,
            "accept",
            Some("ok"),
            None,
            None,
            "ind-v-ok",
        )
        .unwrap();
    let design = draft(&f, "design", "Design.", &design_fields(), "ind-d");
    let same_design = f
        .engine
        .verify(
            &f.critic_claude,
            &design.step_id,
            "accept",
            None,
            None,
            None,
            "ind-d-same",
        )
        .unwrap_err();
    assert_eq!(
        tool_code(same_design),
        "same_family",
        "designer family is refused"
    );
    f.engine
        .verify(
            &f.critic_gpt,
            &design.step_id,
            "accept",
            Some("ok"),
            None,
            None,
            "ind-d-ok",
        )
        .unwrap();
}

#[test]
fn builder_cannot_write_a_product_kind() {
    let f = fixture();
    for kind in ["vision", "persona", "design", "experience", "decision"] {
        let err = f
            .engine
            .propose_document(
                Some(&f.builder),
                kind,
                "no",
                &json!({}),
                None,
                false,
                &format!("builder-{kind}"),
            )
            .unwrap_err();
        assert_eq!(tool_code(err), "kind_not_writable", "{kind}");
    }
}

#[test]
fn owner_edit_keeps_the_approved_revision_while_pending() {
    let f = fixture();
    let first = f
        .engine
        .propose_document(
            None,
            "design",
            "First body.",
            &design_fields(),
            None,
            true,
            "owner-1",
        )
        .unwrap();
    let record_id = first.json_field("record_id").as_str().unwrap().to_string();
    let step_id = first.json_field("step_id").as_str().unwrap().to_string();
    let step = f.store.get_step(&step_id).unwrap();
    assert_eq!(step.state, "verifying", "the owner enters after draft");
    assert_eq!(
        step.commit_sha.as_deref(),
        Some("owner-draft"),
        "owner commit"
    );
    assert!(
        f.store
            .list_pending_approvals("default")
            .unwrap()
            .is_empty(),
        "the owner does not skip to the gate"
    );
    let drafted = Drafted {
        record_id: record_id.clone(),
        step_id,
    };
    accept_and_approve(&f, &drafted, "owner-1-done");
    let current = f.engine.get_document(&record_id).unwrap();
    assert_eq!(current.json_field("status"), "current", "approved");
    assert_eq!(current.json_field("body"), "First body.", "approved body");
    let revision = current
        .json_field("revision_id")
        .as_str()
        .unwrap()
        .to_string();
    let again = f
        .engine
        .propose_document(
            None,
            "design",
            "Second body.",
            &design_fields(),
            Some(&record_id),
            true,
            "owner-2",
        )
        .unwrap();
    let pending_step = f
        .store
        .get_step(again.json_field("step_id").as_str().unwrap())
        .unwrap();
    assert_eq!(pending_step.state, "verifying", "the edit is still a draft");
    let during = f.engine.get_document(&record_id).unwrap();
    assert_eq!(
        during.json_field("status"),
        "pending",
        "a live edit is pending"
    );
    assert_eq!(
        during.json_field("body"),
        "First body.",
        "the approved body stays"
    );
    assert_eq!(
        during.json_field("revision_id").as_str().unwrap(),
        revision,
        "the pointer stays"
    );
    let exported = product::export_approved_tokens(&*f.store, "default", None, "json").unwrap();
    let again_exported =
        product::export_approved_tokens(&*f.store, "default", Some(&revision), "json").unwrap();
    assert_eq!(exported, again_exported, "two exports match");
    let pending =
        product::export_approved_tokens(&*f.store, "default", Some("pending-rev"), "json")
            .unwrap_err();
    assert_eq!(
        pending.code, "revision_not_approved",
        "a pending id is not exported"
    );
}

#[test]
fn export_is_deterministic_and_a_pending_design_is_not_exported() {
    let f = fixture();
    let err = product::export_approved_tokens(&*f.store, "default", None, "json").unwrap_err();
    assert_eq!(err.code, "no_approved_design", "nothing approved yet");
    let drafted = draft(&f, "design", "Tokens.", &design_fields(), "export");
    let still = product::export_approved_tokens(&*f.store, "default", None, "css").unwrap_err();
    assert_eq!(still.code, "no_approved_design", "a draft is not exported");
    accept_and_approve(&f, &drafted, "export-done");
    for format in ["json", "css", "dtcg"] {
        let left = product::export_approved_tokens(&*f.store, "default", None, format).unwrap();
        let right = product::export_approved_tokens(&*f.store, "default", None, format).unwrap();
        assert_eq!(left, right, "{format} is byte-stable");
        assert!(left.ends_with('\n'), "{format} ends with a newline");
    }
    let bad = product::export_approved_tokens(&*f.store, "default", None, "w3c").unwrap_err();
    assert_eq!(bad.code, "bad_format", "unknown format");
}

#[test]
fn approval_stands_when_the_adapter_is_down_and_publishes_once() {
    let f = fixture();
    let drafted = draft(&f, "design", "Publish me.", &design_fields(), "outage");
    accept_and_approve(&f, &drafted, "outage-done");
    assert_eq!(
        f.store.get_record(&drafted.record_id).unwrap().status,
        "approved",
        "approval stands"
    );
    let pointer = f
        .store
        .document_pointer(&drafted.record_id)
        .unwrap()
        .unwrap();
    let remote = FailOnce {
        calls: AtomicUsize::new(0),
        published: SqliteStore::in_memory().unwrap(),
    };
    let route = |name: &str| -> Option<&dyn ContentStore> { (name == "sqlite").then_some(&remote) };
    assert_eq!(
        f.store.sweep_content(NOW, route).unwrap(),
        0,
        "the first attempt fails"
    );
    assert_eq!(remote.calls.load(Ordering::SeqCst), 1, "one failed attempt");
    assert_eq!(
        f.store.sweep_content(NOW, route).unwrap(),
        0,
        "the retry waits"
    );
    assert_eq!(
        f.store.sweep_content(NOW + 1, route).unwrap(),
        1,
        "one publish"
    );
    assert_eq!(
        f.store.sweep_content(NOW + 2, route).unwrap(),
        0,
        "no second publish"
    );
    assert_eq!(remote.calls.load(Ordering::SeqCst), 2, "fail then publish");
    let published = remote
        .published
        .read_revision(&drafted.record_id, &pointer.revision_id, &pointer.digest)
        .unwrap();
    assert_eq!(published.body, "Publish me.", "the published body");
}

struct FailOnce {
    calls: AtomicUsize,
    published: SqliteStore,
}

impl ContentStore for FailOnce {
    fn put_revision(
        &self,
        revision: &hboard_core::store::content::Revision,
    ) -> Result<(), StoreError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Err(StoreError::Backend("offline".into()));
        }
        self.published.put_revision(revision)
    }
}

#[test]
fn a_project_without_product_documents_is_unchanged() {
    let f = fixture();
    let filed = f
        .engine
        .file_record(
            "task",
            "coding-task",
            "T",
            "[test] x",
            &[],
            "default#src",
            "task-1",
        )
        .unwrap();
    let record_id = filed.json_field("record_id").as_str().unwrap();
    let listed = f.engine.list_documents(None).unwrap();
    assert!(
        listed
            .json_field("documents")
            .as_array()
            .unwrap()
            .is_empty(),
        "the task is not a product document"
    );
    let err = f.engine.get_document(record_id).unwrap_err();
    assert_eq!(
        tool_code(err),
        "not_product_kind",
        "a task is not a document"
    );
    let queued = f
        .store
        .list_queued_steps("default", "builder", "implementation")
        .unwrap();
    assert_eq!(queued.len(), 1, "the coding task is still queued");
    assert_eq!(
        f.store.get_record(record_id).unwrap().status,
        "open",
        "the task status is unchanged"
    );
}

#[test]
fn tokens_export_command_parses() {
    for args in [
        vec![
            "hboard",
            "tokens",
            "export",
            "--project",
            "default",
            "--format",
            "json",
        ],
        vec![
            "hboard",
            "tokens",
            "export",
            "--project",
            "default",
            "--format",
            "css",
        ],
        vec![
            "hboard",
            "tokens",
            "export",
            "--project",
            "default",
            "--format",
            "dtcg",
            "--revision",
            "rev-1",
        ],
    ] {
        Cli::try_parse_from(args).unwrap();
    }
}

#[cfg(feature = "failpoints")]
#[test]
fn decision_supersede_crash_rolls_back() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    const CHILD_DB: &str = "HBOARD_D1_CHILD_DB";
    if let Some(path) = std::env::var_os(CHILD_DB) {
        let store = Arc::new(SqliteStore::open(path.to_str().unwrap()).unwrap());
        let f = open_fixture(store);
        let first = draft(
            &f,
            "decision",
            "First.",
            &decision_fields("ship", None),
            "crash-1",
        );
        accept_and_approve(&f, &first, "crash-1-done");
        let second = draft(
            &f,
            "decision",
            "Second.",
            &decision_fields("replace", Some(&first.record_id)),
            "crash-2",
        );
        f.engine
            .claim_next(&f.critic_gpt, Some(&second.record_id), "crash-2-cc")
            .unwrap();
        f.engine
            .verify(
                &f.critic_gpt,
                &second.step_id,
                "accept",
                Some("ok"),
                None,
                None,
                "crash-2-v",
            )
            .unwrap();
        let approval = f
            .store
            .list_pending_approvals("default")
            .unwrap()
            .into_iter()
            .find(|item| {
                f.store
                    .get_step(&item.step_id)
                    .is_ok_and(|step| step.record_id == second.record_id)
            })
            .unwrap();
        f.engine
            .decide_approval(&approval.id, "approve", None, "crash-2-a")
            .unwrap();
        panic!("child should abort at decision_supersede_mid");
    }
    let dir = std::env::temp_dir().join(format!("hboard-d1-crash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("board.db");
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "decision_supersede_crash_rolls_back"])
        .env(CHILD_DB, &db)
        .env("HBOARD_FAILPOINT", "decision_supersede_mid")
        .status()
        .unwrap();
    assert_eq!(status.signal(), Some(6), "child hit the abort failpoint");
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    let records = store.list_records_page("default", None, None).unwrap();
    let decisions: Vec<_> = records
        .into_iter()
        .filter(|record| record.kind == "decision")
        .collect();
    assert_eq!(decisions.len(), 2, "both decisions were filed");
    let old = decisions
        .iter()
        .find(|record| record.status == "approved")
        .unwrap();
    let new = decisions
        .iter()
        .find(|record| record.status != "approved")
        .unwrap();
    let old_fields: Value = serde_json::from_str(&old.fields_json).unwrap();
    assert_eq!(
        product::mapped_decision_status(&old.status, &old_fields),
        "accepted",
        "the crash did not supersede the old decision"
    );
    assert!(
        store.document_pointer(&old.id).unwrap().is_some(),
        "the first approval committed"
    );
    assert!(
        store.document_pointer(&new.id).unwrap().is_none(),
        "the successor pointer was not written"
    );
    let pending = store.list_pending_approvals("default").unwrap();
    assert_eq!(pending.len(), 1, "the successor approval is still pending");
    let _ = std::fs::remove_dir_all(&dir);
}

struct Http {
    base: String,
    ui_secret: String,
}

async fn start_http() -> Http {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(NOW));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let engine = Arc::new(Engine::new(
        Arc::<SqliteStore>::clone(&store),
        Arc::<FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    ));
    for (id, role, token) in [
        ("builder", "builder", "b-tok"),
        ("strategist", "strategist", "s-tok"),
    ] {
        store
            .create_agent(&Agent {
                id: id.into(),
                role: role.into(),
                machine: "m".into(),
                token_hash: hash_token(token),
                last_seen_at: None,
                project: String::new(),
                created_at: None,
                revoked_at: None,
                memberships: None,
            })
            .unwrap();
    }
    let ui_secret = "test-ui-secret".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(engine, clock, ui_secret.clone());
    state.own_addr = addr.to_string();
    let app = router(Arc::new(state));
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    Http {
        base: format!("http://{addr}"),
        ui_secret,
    }
}

#[tokio::test]
async fn owner_routes_and_the_builder_call_refuse_product_writes() {
    let http = start_http().await;
    let client = reqwest::Client::new();
    let body = json!({
        "kind": "vision",
        "body": "A board people trust.",
        "fields": vision_fields()
    });
    let bearer = client
        .post(format!("{}/v1/documents", http.base))
        .bearer_auth("b-tok")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(bearer.status(), 403, "a role token is the wrong credential");
    let refused: Value = bearer.json().await.unwrap();
    assert_eq!(
        refused.json_field("error").json_field("code"),
        "wrong_credential",
        "owner route"
    );
    let posted = client
        .post(format!("{}/v1/documents", http.base))
        .header("Cookie", format!("hboard_ui={}", http.ui_secret))
        .header("Idempotency-Key", "http-vision")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(posted.status(), 200, "the owner can file");
    let posted: Value = posted.json().await.unwrap();
    assert_eq!(posted.json_field("ok"), true, "owner file");
    let id = posted
        .json_field("result")
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();
    let encoded = id.replace('#', "%23");
    let got = client
        .get(format!("{}/v1/documents/{encoded}", http.base))
        .header("Cookie", format!("hboard_ui={}", http.ui_secret))
        .send()
        .await
        .unwrap();
    assert_eq!(got.status(), 200, "owner read");
    let got: Value = got.json().await.unwrap();
    assert_eq!(
        got.json_field("status"),
        "pending",
        "the draft is not approved"
    );
    assert_eq!(
        got.json_field("body"),
        "A board people trust.",
        "draft body"
    );
    let listed = client
        .get(format!("{}/v1/documents?kind=vision", http.base))
        .header("Cookie", format!("hboard_ui={}", http.ui_secret))
        .send()
        .await
        .unwrap();
    let listed: Value = listed.json().await.unwrap();
    assert_eq!(
        listed.json_field("documents").as_array().unwrap().len(),
        1,
        "the vision is listed"
    );
    builder_mcp_refuses(&client, &http).await;
}

async fn builder_mcp_refuses(client: &reqwest::Client, http: &Http) {
    let join = client
        .post(format!("{}/v1/call/join", http.base))
        .bearer_auth("b-tok")
        .header("Idempotency-Key", "http-join")
        .json(&json!({"harness": "t", "model": "claude-sonnet", "team": "implementation", "role": "builder"}))
        .send()
        .await
        .unwrap();
    let join: Value = join.json().await.unwrap();
    let session = join
        .json_field("result")
        .json_field("session_id")
        .as_str()
        .unwrap();
    let call = client
        .post(format!("{}/v1/call/propose_document", http.base))
        .bearer_auth("b-tok")
        .header("Idempotency-Key", "http-builder")
        .json(&json!({"session_id": session, "kind": "design", "body": "no", "fields": {}}))
        .send()
        .await
        .unwrap();
    assert_eq!(call.status(), 200, "a tool refusal is not an HTTP error");
    let call: Value = call.json().await.unwrap();
    assert_eq!(call.json_field("ok"), false, "builder MCP refusal");
    assert_eq!(
        call.json_field("error").json_field("code"),
        "kind_not_writable",
        "builder cannot write a design"
    );
}
