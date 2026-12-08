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
    project_fixture("default", store)
}

fn project_fixture(project: &str, store: Arc<SqliteStore>) -> F {
    let mut board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    board.domains = hboard_core::config::domains::DomainsFile::default();
    fixture_with_board(project, store, board)
}

fn fixture_with_board(project: &str, store: Arc<SqliteStore>, board: BoardConfig) -> F {
    let clock = Arc::new(FakeClock::new(NOW));
    let default_domain = board.domains.default_domain.clone();
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(&store),
        clock,
        EngineConfig {
            board,
            project: project.into(),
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
        store
            .set_agent_domains(id, std::slice::from_ref(&default_domain))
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

#[test]
fn revision_checks_target_domains_before_product_guards() {
    let mut board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    board.domains.default_domain = "product".into();
    let f = fixture_with_board(
        "default",
        Arc::new(SqliteStore::in_memory().unwrap()),
        board,
    );
    for (id, domain, status) in [
        ("default#denied", "security", "draft"),
        ("default#allowed", "product", "draft"),
        ("default#referenced", "security", "approved"),
        ("default#product-reference", "product", "approved"),
    ] {
        let mut record = bare(id, "decision", status, &decision_fields("old", None));
        record.domains = vec![domain.into()];
        f.store.create_record(&record).unwrap();
    }

    for (fields, key) in [
        (
            serde_json::json!({"supersedes": "default#missing"}),
            "bad-reference",
        ),
        (Value::Null, "bad-field-shape"),
        (
            decision_fields("Valid rationale", Some("default#product-reference")),
            "reference-cannot-grant-write",
        ),
    ] {
        let refused = f.engine.propose_document(
            Some(&f.strategist),
            "decision",
            "Invalid draft",
            &fields,
            Some("default#denied"),
            false,
            key,
        );
        assert_eq!(tool_code(refused.unwrap_err()), "domain_grant_denied");
    }

    let accepted = f.engine.propose_document(
        Some(&f.strategist),
        "decision",
        "Updated rationale",
        &decision_fields("Updated rationale", Some("default#referenced")),
        Some("default#allowed"),
        false,
        "cross-domain-reference",
    );
    assert_eq!(accepted.unwrap().json_field("record_id"), "default#allowed");
}

#[test]
fn example_default_domain_can_claim_and_submit_engine_created_product_drafts() {
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let domain = board.domains.default_domain.clone();
    let f = fixture_with_board(
        "default",
        Arc::new(SqliteStore::in_memory().unwrap()),
        board,
    );
    for (kind, fields) in [
        ("vision", vision_fields()),
        ("decision", decision_fields("Example decision", None)),
        ("persona", persona_fields()),
        ("design", design_fields()),
        ("experience", experience_fields()),
    ] {
        let drafted = draft(&f, kind, "Example product draft", &fields, kind);
        assert_eq!(
            f.store.get_record(&drafted.record_id).unwrap().domains,
            [domain.as_str()]
        );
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

fn owner_draft(f: &F, kind: &str, body: &str, fields: &Value, key: &str) -> Drafted {
    let result = f
        .engine
        .propose_document(None, kind, body, fields, None, true, key)
        .unwrap();
    Drafted {
        record_id: result.json_field("record_id").as_str().unwrap().to_string(),
        step_id: result.json_field("step_id").as_str().unwrap().to_string(),
    }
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
    let approvals = f
        .store
        .list_pending_approvals(&f.engine.config.project)
        .unwrap();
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
        domains: Vec::new(),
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
fn canon_is_source_order_independent_and_drops_whole_sections() {
    let mut f = fixture();
    f.engine.config.canon.budget_tokens = 4;
    f.engine.config.canon.vision_always_on = true;
    let linked = draft(
        &f,
        "vision",
        "## A\nKeep\n\n## B\nDo not split this section",
        &vision_fields(),
        "linked",
    );
    let other = draft(&f, "vision", "Not linked", &vision_fields(), "always-on");
    for doc in [&linked, &other] {
        accept_and_approve(&f, doc, &doc.record_id);
    }
    let mut epic = bare("epic", "epic", "approved", &json!({}));
    epic.links_json = json!([{"type": "informs", "target": linked.record_id}]).to_string();
    f.store.create_record(&epic).unwrap();

    let preview_bytes = |reverse: bool| {
        // The SQLite scan orders by created_at then id. Force both input orders.
        for (doc, old) in [(&linked, reverse), (&other, !reverse)] {
            let mut record = f.store.get_record(&doc.record_id).unwrap();
            record.created_at = if old { "a" } else { "z" }.into();
            f.store.update_record(&record).unwrap();
        }
        f.engine.canon_preview("epic").unwrap()
    };
    let first = preview_bytes(false);
    assert_eq!(
        first.to_string(),
        preview_bytes(true).to_string(),
        "source order has no effect on canon bytes"
    );
    let canon = first.json_field("canon");
    assert_eq!(canon.json_field("used_tokens"), 3, "ceil(9 bytes / 4)");
    let kept = canon.json_field("extracts").as_array().unwrap();
    assert_eq!(kept.len(), 1, "only the first section fits");
    assert_eq!(
        kept.first().unwrap().json_field("text"),
        "## A\nKeep",
        "the highest priority section is whole"
    );
    let dropped = canon.json_field("dropped").as_array().unwrap();
    let next = dropped.first().unwrap();
    assert_eq!(
        next.json_field("section"),
        "body/2",
        "the second section was dropped"
    );
    assert_eq!(
        next.json_field("reason"),
        "budget",
        "truncation is recorded"
    );
    assert!(
        next.get("text").is_none(),
        "dropped text stays out of the block"
    );
    assert!(
        dropped
            .iter()
            .any(|entry| entry.json_field("priority") == "always_on"),
        "lower priority lost the budget"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one task lifecycle exercises claims before and after a successor approval"
)]
fn task_claim_freezes_approved_canon_for_builder_review_and_reopen() {
    let mut f = fixture();
    f.engine.config.canon.vision_always_on = true;
    f.store
        .create_record(&bare(
            "epic",
            "epic",
            "approved",
            &json!({"tags": ["offline"]}),
        ))
        .unwrap();
    let vision = draft(
        &f,
        "vision",
        "Vision body",
        &vision_fields(),
        "canon-vision",
    );
    accept_and_approve(&f, &vision, "canon-vision");
    let persona = draft(&f, "persona", "# Ada", &persona_fields(), "canon-persona");
    accept_and_approve(&f, &persona, "canon-persona");
    let decision = draft(
        &f,
        "decision",
        "## First decision",
        &json!({
            "context": "Now", "decision": "Keep local drafts", "consequences": "Later", "cites": ["epic"]
        }),
        "canon-decision",
    );
    accept_and_approve(&f, &decision, "canon-decision");
    let tagged = owner_draft(
        &f,
        "decision",
        "Tag decision",
        &json!({
            "context": "Now", "decision": "Keep edits", "consequences": "Later", "tags": ["offline"]
        }),
        "canon-tagged",
    );
    accept_and_approve(&f, &tagged, "canon-tagged");
    let proposed = draft(
        &f,
        "persona",
        "Unapproved",
        &persona_fields(),
        "canon-proposed",
    );

    let file = hboard_core::engine::pm::OwnerFile {
        kind: "task".into(),
        workflow: "coding-task".into(),
        title: "Keep drafts".into(),
        criterion: "Reopen a saved draft offline".into(),
        fields: Some(json!({"personas": ["Ada"]})),
        links: Some(json!([
            {"type": "informs", "target": persona.record_id},
            {"type": "part_of", "target": "epic"}
        ])),
        domains: None,
        key: "canon-task".into(),
    };
    let task = f.engine.file_task_with_canon(&file, &[], "").unwrap();
    let id = task.json_field("record_id").as_str().unwrap();
    let before = f.engine.canon_preview(id).unwrap();
    let expected = before.json_field("canon");
    let extracts = expected.json_field("extracts").as_array().unwrap();
    for doc in [&persona, &decision, &tagged] {
        assert!(
            extracts
                .iter()
                .any(|extract| extract.json_field("doc_id") == &doc.record_id),
            "selected {}",
            doc.record_id
        );
    }
    assert!(
        extracts
            .iter()
            .all(|extract| extract.json_field("doc_id") != &proposed.record_id),
        "pending persona excluded"
    );
    let vision_sections: Vec<_> = extracts
        .iter()
        .filter(|extract| extract.json_field("doc_id") == &vision.record_id)
        .map(|extract| extract.json_field("section").as_str().unwrap())
        .collect();
    assert_eq!(
        vision_sections,
        ["non_goals", "principles"],
        "only always-on vision sections"
    );
    assert_eq!(
        extracts.first().unwrap().json_field("priority"),
        "linked",
        "explicit links precede lower priorities"
    );
    for extract in extracts {
        let bytes = extract.json_field("text").as_str().unwrap().as_bytes();
        assert_eq!(
            extract.json_field("digest"),
            &hex::encode(Sha256::digest(bytes)),
            "digest covers extract bytes"
        );
        let doc = extract.json_field("doc_id").as_str().unwrap();
        let pointer = f.store.document_pointer(doc).unwrap().unwrap();
        assert_eq!(
            extract.json_field("revision_id"),
            &pointer.revision_id,
            "approved revision id"
        );
        assert_eq!(
            extract.json_field("revision_digest"),
            &pointer.digest,
            "approved revision digest"
        );
    }
    let claimed = f
        .engine
        .claim_next(&f.builder, Some(id), "canon-claim")
        .unwrap();
    assert_eq!(
        claimed.json_field("canon"),
        expected,
        "claim and live preview use identical canon"
    );
    let first_digest = f.store.get_record(id).unwrap().frozen_digest;
    assert!(first_digest.is_some(), "claim freezes the bar");

    f.engine
        .add_fact(
            &f.builder,
            id,
            "note",
            "Decide whether old drafts expire.",
            None,
            "canon-note",
        )
        .unwrap();
    let notes = f.engine.read_item(&f.strategist, id).unwrap();
    assert_eq!(
        notes
            .json_field("notes")
            .as_array()
            .unwrap()
            .first()
            .unwrap()
            .json_field("text"),
        "Decide whether old drafts expire.",
        "strategist can read the builder's note"
    );
    let replacement = draft(
        &f,
        "decision",
        "## Replacement",
        &json!({
            "context": "Now", "decision": "Sync drafts", "consequences": "Later",
            "supersedes": decision.record_id, "cites": ["epic"]
        }),
        "canon-replacement",
    );
    accept_and_approve(&f, &replacement, "canon-replacement");

    let step = claimed.json_field("step_id").as_str().unwrap();
    f.engine
        .submit(
            &f.builder,
            step,
            "abc123",
            r#"{"check":"cargo test","exit_code":0}"#,
            "canon-task-submit",
        )
        .unwrap();
    f.store
        .create_agent(&Agent {
            id: "reviewer".into(),
            role: "reviewer".into(),
            machine: "laptop".into(),
            token_hash: hash_token("r-tok"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    f.store
        .set_agent_domains("reviewer", &["default".into()])
        .unwrap();
    let reviewer = f
        .engine
        .join(
            "r-tok",
            "t",
            "gpt-5",
            None,
            "implementation",
            "reviewer",
            "canon-reviewer",
        )
        .unwrap();
    let reviewer = reviewer.json_field("session_id").as_str().unwrap();
    let review = f
        .engine
        .claim_next(reviewer, Some(id), "canon-review-claim")
        .unwrap();
    assert_eq!(
        review.json_field("canon"),
        expected,
        "the reviewer sees the original extract bytes and digests"
    );
    assert_eq!(
        f.engine.canon_preview(id).unwrap().json_field("canon"),
        expected,
        "claimed task preview stays frozen"
    );
    assert_eq!(
        f.store.get_record(id).unwrap().frozen_digest,
        first_digest,
        "approval does not refreeze the task"
    );

    f.engine
        .reopen(id, "Decision changed", "canon-reopen")
        .unwrap();
    let next = f
        .engine
        .claim_next(&f.builder, Some(id), "canon-reclaim")
        .unwrap();
    assert_ne!(
        next.json_field("step_id"),
        claimed.json_field("step_id"),
        "a reopened task has a fresh step"
    );
    let extracts = next
        .json_field("canon")
        .json_field("extracts")
        .as_array()
        .unwrap();
    assert!(
        extracts
            .iter()
            .any(|extract| extract.json_field("doc_id") == &replacement.record_id),
        "new decision added"
    );
    assert!(
        extracts
            .iter()
            .all(|extract| extract.json_field("doc_id") != &decision.record_id),
        "superseded decision excluded"
    );
    assert_ne!(
        f.store.get_record(id).unwrap().frozen_digest,
        first_digest,
        "the new bar covers the new canon"
    );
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
    let mut board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    board.domains = hboard_core::config::domains::DomainsFile::default();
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
        store.set_agent_domains(id, &["default".into()]).unwrap();
    }
    serve_http(engine, clock).await
}

async fn serve_http(engine: Arc<Engine>, clock: Arc<FakeClock>) -> Http {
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

#[tokio::test]
async fn canon_preview_is_owner_and_builder_read_only() {
    let http = start_http().await;
    let client = reqwest::Client::new();
    let owner = format!("hboard_ui={}", http.ui_secret);
    let response: Value = client.post(format!("{}/v1/records", http.base))
        .header("Cookie", &owner)
        .json(&json!({"kind": "task", "title": "Task", "criterion": "Result", "workflow": "coding-task", "fields": {"personas": ["Ada"], "tags": ["offline"]}}))
        .send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
    let id = response
        .json_field("result")
        .json_field("record_id")
        .as_str()
        .unwrap();
    let path = format!("{}/v1/canon/preview", http.base);
    let owner_preview = client
        .get(&path)
        .query(&[("task", id)])
        .header("Cookie", &owner)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    let builder_preview = client
        .get(&path)
        .query(&[("task", id)])
        .bearer_auth("b-tok")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(
        owner_preview, builder_preview,
        "both readers receive the same preview"
    );
    let forbidden = client
        .get(&path)
        .query(&[("task", id)])
        .bearer_auth("s-tok")
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden.status(), 403, "other role tokens cannot preview");
    let no_credential = client
        .get(&path)
        .query(&[("task", id)])
        .send()
        .await
        .unwrap();
    assert_eq!(
        no_credential.status(),
        401,
        "anonymous previews are refused"
    );
}

fn inheritance_task(fixture: &F, key: &str) -> String {
    fixture
        .engine
        .file_task_with_canon(
            &hboard_core::engine::pm::OwnerFile {
                kind: "task".into(),
                workflow: "coding-task".into(),
                title: "Keep drafts".into(),
                criterion: "Reopen a saved draft offline".into(),
                fields: Some(json!({"personas": ["Ada"]})),
                links: None,
                domains: None,
                key: key.into(),
            },
            &[],
            "",
        )
        .unwrap()
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_owned()
}

fn inheritance_extracts(fixture: &F, task: &str) -> Vec<Value> {
    fixture
        .engine
        .canon_preview(task)
        .unwrap()
        .json_field("canon")
        .json_field("extracts")
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn inherited_persona_freezes_and_survives_without_its_source() {
    let org = project_fixture("org", Arc::new(SqliteStore::in_memory().unwrap()));
    let mut web = project_fixture("web", Arc::new(SqliteStore::in_memory().unwrap()));
    let rule = hboard_core::config::daemon::Inheritance {
        from: "org".into(),
        kinds: vec!["persona".into()],
    };
    web.engine.configure_inheritance(
        std::slice::from_ref(&rule),
        &std::collections::BTreeMap::from([("org".into(), Arc::clone(&org.engine.store))]),
    );

    let first = draft(
        &org,
        "persona",
        "Original persona",
        &persona_fields(),
        "org-first",
    );
    let task = inheritance_task(&web, "web-first");
    assert!(
        inheritance_extracts(&web, &task).is_empty(),
        "pending content is invisible"
    );
    accept_and_approve(&org, &first, "org-first");
    let before = inheritance_extracts(&web, &task);
    assert!(before
        .iter()
        .any(|entry| entry.json_field("source_project") == "org"
            && entry.json_field("text") == "Original persona"));
    let claim = web
        .engine
        .claim_next(&web.builder, Some(&task), "web-claim")
        .unwrap();
    assert_eq!(
        claim.json_field("canon").json_field("extracts"),
        &json!(before)
    );

    let edited = org
        .engine
        .propose_document(
            None,
            "persona",
            "New persona guidance",
            &persona_fields(),
            Some(&first.record_id),
            true,
            "org-next",
        )
        .unwrap();
    let next = Drafted {
        record_id: first.record_id,
        step_id: edited.json_field("step_id").as_str().unwrap().into(),
    };
    accept_and_approve(&org, &next, "org-next");
    let fresh = inheritance_task(&web, "web-next");
    assert!(inheritance_extracts(&web, &fresh)
        .iter()
        .any(|entry| entry.json_field("doc_id") == &next.record_id
            && entry.json_field("text") == "New persona guidance"));
    assert_eq!(inheritance_extracts(&web, &task), before);
    web.engine
        .configure_inheritance(&[rule], &std::collections::BTreeMap::new());
    assert_eq!(inheritance_extracts(&web, &task), before);
    let preview = web.engine.canon_preview(&fresh).unwrap();
    assert_eq!(
        preview.json_field("canon").json_field("warnings"),
        &json!([{"source_project":"org","code":"source_unavailable"}])
    );

    web.engine
        .claim_next(&web.builder, Some(&fresh), "web-missing-source")
        .unwrap();
    assert_eq!(inheritance_extracts(&web, &fresh), Vec::<Value>::new());
}

#[test]
fn approved_override_is_local_to_its_consuming_project() {
    let org = project_fixture("org", Arc::new(SqliteStore::in_memory().unwrap()));
    let mut web = project_fixture("web", Arc::new(SqliteStore::in_memory().unwrap()));
    let mut mobile = project_fixture("mobile", Arc::new(SqliteStore::in_memory().unwrap()));
    let rules = [hboard_core::config::daemon::Inheritance {
        from: "org".into(),
        kinds: vec!["persona".into()],
    }];
    let stores = std::collections::BTreeMap::from([("org".into(), Arc::clone(&org.engine.store))]);
    web.engine.configure_inheritance(&rules, &stores);
    mobile.engine.configure_inheritance(&rules, &stores);
    let source = draft(&org, "persona", "Shared", &persona_fields(), "org-persona");
    accept_and_approve(&org, &source, "org-persona");
    let mut fields = persona_fields();
    fields.as_object_mut().unwrap().insert(
        "links".into(),
        json!([{"type":"overrides","target":source.record_id}]),
    );
    let replacement = draft(&web, "persona", "Override", &fields, "web-persona");
    let task = inheritance_task(&web, "web-task");
    assert!(inheritance_extracts(&web, &task)
        .iter()
        .any(|entry| entry.json_field("doc_id") == &source.record_id));
    accept_and_approve(&web, &replacement, "web-persona");
    let web_extracts = inheritance_extracts(&web, &task);
    assert_ne!(web_extracts, Vec::<Value>::new());
    assert!(web_extracts
        .iter()
        .all(|entry| entry.json_field("doc_id") == &replacement.record_id));
    let task = inheritance_task(&mobile, "mobile-task");
    assert!(inheritance_extracts(&mobile, &task)
        .iter()
        .any(|entry| entry.json_field("doc_id") == &source.record_id));
}

/// WO-27: the critic accepts a draft, which opens the owner gate, but nobody
/// decides it yet.
fn accept_only(f: &F, drafted: &Drafted, key: &str) {
    f.engine
        .claim_next(
            &f.critic_gpt,
            Some(&drafted.record_id),
            &format!("{key}-cc"),
        )
        .unwrap();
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
}

#[tokio::test]
async fn proposed_reports_drifted_when_the_base_moved() {
    let f = fixture();
    let fields = design_fields();
    let first = draft(&f, "design", "Approved body.", &fields, "wo35-base");
    accept_and_approve(&f, &first, "wo35-base");
    let id = first.record_id;
    let edit = f
        .engine
        .propose_document(
            None,
            "design",
            "Proposed body.",
            &fields,
            Some(&id),
            true,
            "wo35-edit",
        )
        .unwrap();
    accept_only(
        &f,
        &Drafted {
            record_id: id.clone(),
            step_id: edit.json_field("step_id").as_str().unwrap().to_string(),
        },
        "wo35-edit",
    );
    let pending = f.engine.get_document(&id).unwrap();
    assert_eq!(pending.json_field("status"), "pending");
    let proposal = pending.get("proposed").unwrap();
    assert_eq!(proposal["body"], "Proposed body.");
    assert_eq!(proposal["fields"], fields);
    assert!(proposal["revision_id"]
        .as_str()
        .is_some_and(|id| !id.is_empty()));

    // Simulate the published copy changing while the approved pointer stays put.
    let pointer = f.store.document_pointer(&id).unwrap().unwrap();
    let mut published = f
        .store
        .read_approved_revision(&id, &pointer.revision_id)
        .unwrap();
    "Changed outside HBoard.".clone_into(&mut published.body);
    published.digest =
        hboard_core::store::content::content_digest(&published.body, &published.fields);
    f.store.put_revision(&published).unwrap();

    let http = serve_http(Arc::new(f.engine), Arc::new(FakeClock::new(NOW))).await;
    let encoded = id.replace('#', "%23");
    let got = reqwest::Client::new()
        .get(format!("{}/v1/documents/{encoded}", http.base))
        .header("Cookie", format!("hboard_ui={}", http.ui_secret))
        .send()
        .await
        .unwrap();
    assert_eq!(got.status(), 200);
    let got: Value = got.json().await.unwrap();
    assert_eq!(got.json_field("status"), "drifted");
    assert_eq!(got.json_field("revision_id"), pointer.revision_id.as_str());
    assert_eq!(got.json_field("body"), "Approved body.");
    assert_eq!(got.get("proposed"), Some(proposal));
}

#[test]
fn proposed_present_only_when_pending_or_drifted() {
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
            "wo27-1",
        )
        .unwrap();
    let record_id = first.json_field("record_id").as_str().unwrap().to_string();
    let step_id = first.json_field("step_id").as_str().unwrap().to_string();
    let drafted = Drafted {
        record_id: record_id.clone(),
        step_id,
    };
    accept_and_approve(&f, &drafted, "wo27-1-done");
    let current = f.engine.get_document(&record_id).unwrap();
    assert_eq!(current.json_field("status"), "current");
    assert!(
        current.get("proposed").is_none(),
        "no proposed field when current"
    );

    let again = f
        .engine
        .propose_document(
            None,
            "design",
            "Second body.",
            &design_fields(),
            Some(&record_id),
            true,
            "wo27-2",
        )
        .unwrap();
    let draft_step = f
        .store
        .get_step(again.json_field("step_id").as_str().unwrap())
        .unwrap();
    let during_draft = f.engine.get_document(&record_id).unwrap();
    assert_eq!(during_draft.json_field("status"), "pending");
    assert!(
        during_draft.get("proposed").is_none(),
        "no gate is open yet, so there is no captured edit"
    );

    accept_only(
        &f,
        &Drafted {
            record_id: record_id.clone(),
            step_id: draft_step.id,
        },
        "wo27-2",
    );
    let gated = f.engine.get_document(&record_id).unwrap();
    assert_eq!(gated.json_field("status"), "pending", "gate open");
    let proposed = gated
        .get("proposed")
        .expect("proposed while the gate is open");
    assert_eq!(proposed["body"], "Second body.");
    assert_eq!(proposed["fields"], design_fields());
    assert!(proposed["revision_id"]
        .as_str()
        .is_some_and(|id| !id.is_empty()));
    assert_eq!(
        gated.json_field("body"),
        "First body.",
        "the approved body stays until the owner decides"
    );

    let approval = f
        .store
        .list_pending_approvals("default")
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    f.engine
        .decide_approval(&approval.id, "approve", None, "wo27-2-a")
        .unwrap();
    let decided = f.engine.get_document(&record_id).unwrap();
    assert_eq!(decided.json_field("status"), "current");
    assert!(
        decided.get("proposed").is_none(),
        "no proposed field once the edit is approved"
    );
    assert_eq!(decided.json_field("body"), "Second body.");
}

fn domain_document_fixture(board_domains: bool) -> F {
    let mut board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    if board_domains {
        board.domains.default_domain = "product".into();
    } else {
        board.domains = hboard_core::config::domains::DomainsFile::default();
    }
    board
        .roles
        .roles
        .get_mut("strategist")
        .unwrap()
        .writes
        .extend(["goal".into(), "memory".into()]);
    fixture_with_board(
        "default",
        Arc::new(SqliteStore::in_memory().unwrap()),
        board,
    )
}

#[test]
fn goal_and_memory_proposals_obey_domain_scope_and_union() {
    let f = domain_document_fixture(true);
    let allowed = vec!["product".into(), "security".into()];
    f.store.set_agent_domains("strategist", &allowed).unwrap();
    let joined = f
        .engine
        .join(
            "s-tok",
            "test",
            "claude-sonnet",
            None,
            "design",
            "strategist",
            "multi-strategist",
        )
        .unwrap();
    let strategist = joined.json_field("session_id").as_str().unwrap();
    let fields = json!({"title": "Domain document"});
    for kind in ["goal", "memory"] {
        let propose = |domains: Value| {
            f.engine.propose_document_with_domains(
                Some(strategist),
                kind,
                "fixture",
                &fields,
                None,
                false,
                &format!("{kind}-{domains}"),
                Some(&domains),
            )
        };
        assert_eq!(
            tool_code(propose(json!(["security"])).unwrap_err()),
            "domain_grant_denied",
            "{kind} needs the domain write grant"
        );
        let result = propose(json!(["product", "security"])).unwrap();
        let id = result.json_field("record_id").as_str().unwrap();
        assert_eq!(
            f.store.get_record(id).unwrap().domains,
            allowed,
            "{kind} retains both domains"
        );
        assert_eq!(
            tool_code(f.engine.read_item(&f.critic_gpt, id).unwrap_err()),
            "domain_not_held",
            "a single-domain session cannot read the shared {kind}"
        );
        assert_eq!(
            tool_code(
                f.engine
                    .claim_next(&f.critic_gpt, Some(id), &format!("foreign-{kind}"))
                    .unwrap_err()
            ),
            "domain_not_held",
            "a single-domain session cannot claim the shared {kind}"
        );
    }
    let cross_scope = f
        .engine
        .list_items(&f.critic_gpt, Some("goal"), None, None, None)
        .unwrap();
    assert_eq!(
        cross_scope.json_field("records"),
        &json!([]),
        "shared goals are omitted from a single-domain list"
    );
    let goal = draft(&f, "goal", "Measure completed work", &fields, "goal-flow");
    accept_and_approve(&f, &goal, "goal-flow");
    assert_eq!(
        f.engine
            .get_document(&goal.record_id)
            .unwrap()
            .json_field("status"),
        "current",
        "goal has an approved revision in the document view"
    );
}

#[test]
fn memory_canon_is_approved_deterministic_and_frozen_for_validation() {
    let f = domain_document_fixture(false);
    let fields = json!({"title": "Memory note"});
    let pending = draft(&f, "memory", "draft marker", &fields, "pending-memory");
    let approved = draft(
        &f,
        "memory",
        "# Fixture\nApproved marker",
        &fields,
        "approved-memory",
    );
    accept_and_approve(&f, &approved, "approved-memory");
    let file = hboard_core::engine::pm::OwnerFile {
        kind: "task".into(),
        workflow: "coding-task".into(),
        title: "Work with memory".into(),
        criterion: "Finish the fixture".into(),
        fields: None,
        links: Some(json!([{"type": "informs", "target": pending.record_id}])),
        domains: None,
        key: "memory-task".into(),
    };
    let task = f.engine.file_task_with_canon(&file, &[], "").unwrap();
    let task_id = task.json_field("record_id").as_str().unwrap();
    let first = f.engine.canon_preview(task_id).unwrap();
    let second = f.engine.canon_preview(task_id).unwrap();
    let bytes = serde_json::to_string(&first).unwrap();
    assert_eq!(
        bytes,
        serde_json::to_string(&second).unwrap(),
        "identical preview bytes"
    );
    assert!(bytes.contains("Approved marker"), "{bytes}");
    assert!(!bytes.contains("draft marker"), "{bytes}");
    let claim = f
        .engine
        .claim_next(&f.builder, Some(task_id), "memory-build")
        .unwrap();
    assert_eq!(
        claim.json_field("canon"),
        first.json_field("canon"),
        "executor receives the selected canon"
    );
    let replay = f
        .engine
        .claim_next(&f.builder, Some(task_id), "memory-build")
        .unwrap();
    assert_eq!(
        replay, claim,
        "the original session can replay the full claim"
    );
    let other = f
        .engine
        .claim_next(&f.critic_gpt, Some(task_id), "memory-build")
        .unwrap();
    assert!(
        !other.to_string().contains("Approved marker"),
        "a different session cannot replay memory excerpts"
    );
    f.engine
        .submit(
            &f.builder,
            claim.json_field("step_id").as_str().unwrap(),
            "abc123",
            r#"{"check":"cargo test","exit_code":0}"#,
            "memory-submit",
        )
        .unwrap();
    assert_frozen_memory_for_reviewer(&f, task_id, claim.json_field("canon"));
}

fn assert_frozen_memory_for_reviewer(f: &F, task_id: &str, canon: &Value) {
    f.store
        .create_agent(&Agent {
            id: "memory-reviewer".into(),
            role: "reviewer".into(),
            machine: "fixture".into(),
            token_hash: hash_token("memory-reviewer"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    f.store
        .set_agent_domains("memory-reviewer", &["default".into()])
        .unwrap();
    let session = f
        .engine
        .join(
            "memory-reviewer",
            "test",
            "gpt-5",
            None,
            "implementation",
            "reviewer",
            "memory-review-join",
        )
        .unwrap();
    let review = f
        .engine
        .claim_next(
            session.json_field("session_id").as_str().unwrap(),
            Some(task_id),
            "memory-review",
        )
        .unwrap();
    assert_eq!(
        review.json_field("canon"),
        canon,
        "validation receives the frozen selection"
    );
}

#[test]
fn product_roles_cannot_set_tags_on_create_or_submit() {
    let f = fixture();
    let mut fields = vision_fields();
    fields
        .as_object_mut()
        .unwrap()
        .insert("tags".into(), json!(["offline"]));
    let create = f.engine.propose_document(
        Some(&f.strategist),
        "vision",
        "Tagged",
        &fields,
        None,
        false,
        "role-tag-create",
    );
    let draft = f
        .engine
        .propose_document(
            Some(&f.strategist),
            "vision",
            "Draft",
            &vision_fields(),
            None,
            false,
            "role-tag-draft",
        )
        .unwrap();
    let id = draft.json_field("record_id").as_str().unwrap();
    let step = draft.json_field("step_id").as_str().unwrap();
    f.engine
        .claim_next(&f.strategist, Some(id), "role-tag-claim")
        .unwrap();
    let submitted = f.engine.submit(
        &f.strategist,
        step,
        "abc123",
        &evidence("Draft", &fields),
        "role-tag-submit",
    );
    assert_eq!(tool_code(create.unwrap_err()), "tags_owner_only");
    assert_eq!(tool_code(submitted.unwrap_err()), "tags_owner_only");
    assert_eq!(f.store.get_step(step).unwrap().state, "leased");
}

#[test]
fn product_role_revision_inherits_approved_tags() {
    let f = fixture();
    let mut fields = vision_fields();
    fields
        .as_object_mut()
        .unwrap()
        .insert("tags".into(), json!(["offline"]));
    let original = owner_draft(&f, "vision", "Original body", &fields, "owner-tags");
    accept_and_approve(&f, &original, "owner-tags");
    let clean = vision_fields();
    let result = f
        .engine
        .propose_document(
            Some(&f.strategist),
            "vision",
            "Revised body",
            &clean,
            Some(&original.record_id),
            false,
            "role-revision",
        )
        .unwrap();
    let revision = Drafted {
        record_id: original.record_id,
        step_id: result.json_field("step_id").as_str().unwrap().to_string(),
    };
    f.engine
        .claim_next(
            &f.strategist,
            Some(&revision.record_id),
            "role-revision-claim",
        )
        .unwrap();
    f.engine
        .submit(
            &f.strategist,
            &revision.step_id,
            "abc123",
            &evidence("Revised body", &clean),
            "role-revision-submit",
        )
        .unwrap();
    accept_and_approve(&f, &revision, "role-revision");
    let approved = f.engine.get_document(&revision.record_id).unwrap();
    assert_eq!(approved.json_field("body"), "Revised body");
    assert_eq!(
        approved.json_field("fields").json_field("tags"),
        &json!(["offline"])
    );
}

#[test]
fn canon_normalizes_tags_from_historical_decisions() {
    let f = fixture();
    let fields = decision_fields("Keep offline drafts", None);
    let doc = owner_draft(
        &f,
        "decision",
        "Use local drafts",
        &fields,
        "historical-decision",
    );
    let mut step = f.store.get_step(&doc.step_id).unwrap();
    let mut fields = fields;
    fields
        .as_object_mut()
        .unwrap()
        .insert("tags".into(), json!(["\tOffline\n"]));
    step.payload_json = Some(
        json!({
            "evidence":evidence("Use local drafts", &fields),
            "submitter":"owner",
        })
        .to_string(),
    );
    f.store.update_step(&step).unwrap();
    accept_and_approve(&f, &doc, "historical-decision");
    let result = f
        .engine
        .file_task_with_canon(
            &hboard_core::engine::pm::OwnerFile {
                kind: "task".into(),
                workflow: "coding-task".into(),
                title: "Offline drafts".into(),
                criterion: "Draft survives offline".into(),
                fields: Some(json!({"tags":["offline"]})),
                links: None,
                domains: None,
                key: "historical-task".into(),
            },
            &[],
            "",
        )
        .unwrap();
    let id = result.json_field("record_id").as_str().unwrap();
    assert!(inheritance_extracts(&f, id)
        .iter()
        .any(|entry| entry.json_field("text") == "Use local drafts"));
}

#[test]
fn filing_a_task_can_link_to_an_inherited_decision() {
    let org = project_fixture("org", Arc::new(SqliteStore::in_memory().unwrap()));
    let mut web = project_fixture("web", Arc::new(SqliteStore::in_memory().unwrap()));
    web.engine.configure_inheritance(
        &[hboard_core::config::daemon::Inheritance {
            from: "org".into(),
            kinds: vec!["decision".into()],
        }],
        &std::collections::BTreeMap::from([("org".into(), Arc::clone(&org.engine.store))]),
    );
    let doc = owner_draft(
        &org,
        "decision",
        "Inherited decision",
        &decision_fields("Keep local drafts", None),
        "inherited-decision",
    );
    accept_and_approve(&org, &doc, "inherited-decision");
    let task = web
        .engine
        .file_task_with_canon(
            &hboard_core::engine::pm::OwnerFile {
                kind: "task".into(),
                workflow: "coding-task".into(),
                title: "Draft".into(),
                criterion: "Use canon".into(),
                fields: None,
                links: Some(json!([{"type":"informs", "target":doc.record_id}])),
                domains: None,
                key: "inherited-task".into(),
            },
            &[],
            "",
        )
        .unwrap();
    let id = task.json_field("record_id").as_str().unwrap();
    assert!(inheritance_extracts(&web, id)
        .iter()
        .any(|entry| entry.json_field("source_project") == "org"));
}

#[test]
fn memory_tag_index_tracks_the_approved_revision() {
    let f = domain_document_fixture(false);
    let doc = owner_draft(
        &f,
        "memory",
        "Approved memory",
        &json!({"title":"Approved title","tags":["approved-tag"]}),
        "approved-memory-tags",
    );
    assert_eq!(
        f.store.record_tag_index(&doc.record_id).unwrap(),
        Vec::<String>::new()
    );
    accept_and_approve(&f, &doc, "approved-memory-tags");
    let mut record = f.store.get_record(&doc.record_id).unwrap();
    record.fields_json = json!({"title":"Pending title","tags":["pending-tag"]}).to_string();
    f.store.update_record(&record).unwrap();
    assert_eq!(
        f.store.record_tag_index(&record.id).unwrap(),
        ["approved-tag"]
    );
    assert_eq!(
        f.store.list_tag_counts("default", None).unwrap(),
        [("approved-tag".into(), 1)]
    );
}
