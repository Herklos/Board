#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! F10 confirmation fixes: a pending proposal must not hide a published
//! reciprocal link, an idempotency key must not cross request kinds, and a
//! skipped claim must not keep a resource lease.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use hboard::JsonField;
use hboard_core::config::workflows::{BoardConfig, FlowEntry, ResourceDef};
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig, EngineError};
use hboard_core::engine::pm::{OwnerFile, RecordChange};
use hboard_core::store::{Agent, RecordFilter, Store};
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const NOW: i64 = 1_700_000_000;
const EV_OK: &str = r#"{"check":"cargo test","exit_code":0}"#;

static KEYS: AtomicU64 = AtomicU64::new(1);

fn key(prefix: &str) -> String {
    format!("{prefix}-{}", KEYS.fetch_add(1, Ordering::SeqCst))
}

fn hash_token(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

fn examples() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("examples/hboard")
}

struct F {
    engine: Engine,
    store: Arc<SqliteStore>,
}

fn fixture() -> F {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(NOW));
    let mut board = BoardConfig::load(&examples()).unwrap();
    board.domains = hboard_core::config::domains::DomainsFile::default();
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
        ("b-lap", "builder", "b-tok"),
        ("r-lap", "reviewer", "r-tok"),
        ("c-lap", "challenger", "c-tok"),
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
        store.set_agent_domains(id, &["default".into()]).unwrap();
    }
    F { engine, store }
}

fn code_of(err: EngineError) -> String {
    match err {
        EngineError::Tool(tool) => tool.code,
        EngineError::Store(error) => panic!("expected a tool error, got {error}"),
    }
}

fn record_count(f: &F) -> usize {
    f.store
        .list_records(&RecordFilter::default())
        .unwrap()
        .len()
}

fn join(f: &F, token: &str, model: &str, role: &str, team: &str) -> String {
    f.engine
        .join(token, "t", model, None, team, role, &key("join"))
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

fn accept_challenger(f: &F, record: &str) {
    let session = join(f, "c-tok", "gpt-5", "challenger", "planning");
    let step = f
        .store
        .list_steps_for_record(record)
        .unwrap()
        .into_iter()
        .find(|step| step.state == "verifying")
        .expect("check step is verifying");
    f.engine
        .verify(
            &session,
            &step.id,
            "accept",
            Some("ok"),
            None,
            None,
            &key("verify"),
        )
        .unwrap();
}

fn approve_one(f: &F, record: &str) {
    let pending = f.store.list_pending_approvals("default").unwrap();
    let approval = pending
        .iter()
        .find(|item| {
            f.store
                .get_step(&item.step_id)
                .is_ok_and(|step| step.record_id == record)
        })
        .unwrap_or_else(|| panic!("no gate for {record}"));
    f.engine
        .decide_approval(&approval.id, "approve", None, &key("decide"))
        .unwrap();
}

fn publish_epic(f: &F, title: &str, links: Option<Value>) -> String {
    let filed = f
        .engine
        .file_owner_proposal(&OwnerFile {
            kind: "epic".into(),
            workflow: "roadmap-change".into(),
            title: title.into(),
            criterion: format!("accept {title}"),
            fields: None,
            links,
            domains: None,
            key: key("epic"),
        })
        .unwrap();
    let id = filed.json_field("record_id").as_str().unwrap().to_string();
    accept_challenger(f, &id);
    approve_one(f, &id);
    id
}

fn hide_published_links(f: &F, id: &str) {
    f.engine
        .propose_record_change(&RecordChange {
            record_id: id.into(),
            workflow: "roadmap-change".into(),
            title: "Hidden".into(),
            criterion: "accept Hidden".into(),
            fields: None,
            links: Some(json!([])),
            restore_revision: None,
            key: key("hide"),
        })
        .unwrap();
    assert_eq!(
        f.store.get_record(id).unwrap().links_json,
        "[]",
        "the pending proposal replaced the live links"
    );
}

fn propose_related(f: &F, id: &str, target: &str) -> Result<Value, EngineError> {
    f.engine.propose_record_change(&RecordChange {
        record_id: id.into(),
        workflow: "roadmap-change".into(),
        title: "Reverse".into(),
        criterion: "accept Reverse".into(),
        fields: None,
        links: Some(json!([{"type": "related_to", "target": target}])),
        restore_revision: None,
        key: key("reverse"),
    })
}

fn task_file(f: &F, title: &str, links: Option<Value>, idem: &str) -> Result<Value, EngineError> {
    f.engine.file_task_with_canon(
        &OwnerFile {
            kind: "task".into(),
            workflow: "coding-task".into(),
            title: title.into(),
            criterion: format!("[test] {title}"),
            fields: None,
            links,
            domains: None,
            key: idem.into(),
        },
        &[],
        "",
    )
}

#[test]
fn pending_proposal_cannot_hide_a_published_reciprocal() {
    let f = fixture();
    let right = publish_epic(&f, "Right", None);
    let left = publish_epic(
        &f,
        "Left",
        Some(json!([{"type": "related_to", "target": right}])),
    );
    let published = f.store.current_content(&left).unwrap().unwrap();
    hide_published_links(&f, &left);
    let before = record_count(&f);
    let right_links = f.store.get_record(&right).unwrap().links_json;
    let hidden = propose_related(&f, &right, &left);
    assert_eq!(code_of(hidden.unwrap_err()), "duplicate_link");
    assert_eq!(record_count(&f), before);
    assert_eq!(f.store.get_record(&right).unwrap().links_json, right_links);
    let still = f.store.current_content(&left).unwrap().unwrap();
    assert_eq!(still.current_revision, published.current_revision);

    let f = fixture();
    let left = publish_epic(&f, "Left", None);
    let right = publish_epic(
        &f,
        "Right",
        Some(json!([{"type": "related_to", "target": left}])),
    );
    hide_published_links(&f, &right);
    let before = record_count(&f);
    let left_links = f.store.get_record(&left).unwrap().links_json;
    let hidden = propose_related(&f, &left, &right);
    assert_eq!(code_of(hidden.unwrap_err()), "duplicate_link");
    assert_eq!(record_count(&f), before);
    assert_eq!(f.store.get_record(&left).unwrap().links_json, left_links);
}

#[test]
fn idempotency_key_does_not_cross_single_and_grouped_creates() {
    let f = fixture();
    let idem = key("cross");
    let single = task_file(&f, "Single", None, &idem).unwrap();
    let single_id = single.json_field("record_id").as_str().unwrap();
    let before = record_count(&f);
    let grouped = task_file(
        &f,
        "Grouped",
        Some(json!([{"type": "related_to", "new": {"title": "Child"}}])),
        &idem,
    );
    assert_eq!(code_of(grouped.unwrap_err()), "idempotency_conflict");
    assert_eq!(record_count(&f), before);
    assert!(f
        .store
        .list_records(&RecordFilter::default())
        .unwrap()
        .iter()
        .all(|record| record.id == single_id || !record.fields_json.contains("Child")));

    let f = fixture();
    let idem = key("cross");
    let grouped = task_file(
        &f,
        "Grouped",
        Some(json!([{"type": "related_to", "new": {"title": "Child"}}])),
        &idem,
    )
    .unwrap();
    let parent = grouped.json_field("record_id").as_str().unwrap();
    let before = record_count(&f);
    let single = task_file(&f, "Single", None, &idem);
    assert_eq!(code_of(single.unwrap_err()), "idempotency_conflict");
    assert_eq!(record_count(&f), before);
    assert!(
        f.store
            .get_record(parent)
            .unwrap()
            .fields_json
            .contains("Grouped"),
        "the grouped parent is unchanged"
    );
}

fn board_with_family_resource() -> BoardConfig {
    let mut board = BoardConfig::load(&examples()).unwrap();
    board.domains = hboard_core::config::domains::DomainsFile::default();
    if let Some(reviewer) = board.roles.roles.get_mut("reviewer") {
        reviewer.independent_of = None;
    }
    board.resources.resources.insert(
        "bench".into(),
        ResourceDef {
            capacity: 1,
            lease_minutes: 30,
        },
    );
    let mut family = board
        .workflows
        .iter()
        .find(|workflow| workflow.name == "coding-task")
        .unwrap()
        .clone();
    family.name = "family-task".into();
    for entry in &mut family.flow {
        if let FlowEntry::Step(step) = entry {
            if step.step == "reviewer.verify" {
                step.uses = Some(json!(["bench"]));
            }
        }
    }
    board.workflows.push(family);
    board
        .teams
        .teams
        .get_mut("implementation")
        .unwrap()
        .workflows
        .push("family-task".into());
    board
}

#[test]
fn skipped_same_family_claim_keeps_no_resource_lease() {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(NOW));
    let board = board_with_family_resource();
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
        ("b-lap", "builder", "b-tok"),
        ("r-lap", "reviewer", "r-tok"),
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
        store.set_agent_domains(id, &["default".into()]).unwrap();
    }
    let f = F { engine, store };
    let builder = join(&f, "b-tok", "claude-sonnet", "builder", "implementation");
    let mut reviewer_steps = Vec::new();
    for (title, workflow) in [("Waiting", "coding-task"), ("Family", "family-task")] {
        let filed = f
            .engine
            .file_task_with_canon(
                &OwnerFile {
                    kind: "task".into(),
                    workflow: workflow.into(),
                    title: title.into(),
                    criterion: format!("[test] {title}"),
                    fields: None,
                    links: None,
                    domains: None,
                    key: key("task"),
                },
                &[],
                "",
            )
            .unwrap();
        let id = filed.json_field("record_id").as_str().unwrap().to_string();
        let step = filed.json_field("step_id").as_str().unwrap().to_string();
        f.engine
            .claim_next(&builder, Some(&id), &key("claim-b"))
            .unwrap();
        f.engine
            .submit(&builder, &step, "abc123", EV_OK, &key("submit"))
            .unwrap();
        let queued = f
            .store
            .list_steps_for_record(&id)
            .unwrap()
            .into_iter()
            .find(|step| step.state == "queued")
            .expect("reviewer step")
            .id;
        reviewer_steps.push((id, queued));
    }
    let unsettled = task_file(&f, "Unsettled", None, &key("task")).unwrap();
    let unsettled = unsettled.json_field("record_id").as_str().unwrap();
    let (waiting_id, _) = reviewer_steps.first().unwrap();
    let mut waiting = f.store.get_record(waiting_id).unwrap();
    waiting.links_json = json!([{"type": "depends_on", "target": unsettled}]).to_string();
    f.store.update_record(&waiting).unwrap();
    let before = f.store.list_resource_leases("bench").unwrap();
    let reviewer = join(&f, "r-tok", "claude-opus", "reviewer", "implementation");
    let refused = f
        .engine
        .claim_next(&reviewer, None, &key("claim-r"))
        .unwrap();
    assert_eq!(refused.json_field("step_id"), &json!(null));
    assert_eq!(
        refused.json_field("reason").as_str(),
        Some("blocked_by:dependency")
    );
    let after = f.store.list_resource_leases("bench").unwrap();
    assert_eq!(
        after.len(),
        before.len(),
        "skipped candidate left {after:?}"
    );
}

#[test]
fn role_submit_refuses_a_tag_key_after_control_characters_are_removed() {
    let f = fixture();
    let filed = task_file(&f, "Tagged", None, &key("task")).unwrap();
    let id = filed.json_field("record_id").as_str().unwrap();
    let step = filed.json_field("step_id").as_str().unwrap();
    let builder = join(&f, "b-tok", "claude-sonnet", "builder", "implementation");
    f.engine
        .claim_next(&builder, Some(id), &key("claim"))
        .unwrap();
    let evidence = "{\"ta\u{0000}gs\":[\"offline\"]}";
    let refused = f
        .engine
        .submit(&builder, step, "abc123", evidence, &key("submit"))
        .unwrap_err();
    assert_eq!(code_of(refused), "tags_owner_only");
    let stored = f.store.get_step(step).unwrap();
    assert_eq!(stored.state, "leased");
    assert!(!stored
        .payload_json
        .as_deref()
        .unwrap_or("")
        .contains("tags"));
}
