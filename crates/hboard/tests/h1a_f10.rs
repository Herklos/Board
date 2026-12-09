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

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::config::workflows::{BoardConfig, FlowEntry, ResourceDef};
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig, EngineError};
use hboard_core::engine::pm::{OwnerFile, RecordChange};
use hboard_core::store::{Agent, Event, RecordFilter, Store};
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
    clock: Arc<FakeClock>,
}

fn fixture() -> F {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(NOW));
    let mut board = BoardConfig::load(&examples()).unwrap();
    board.domains = hboard_core::config::domains::DomainsFile::default();
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(&store),
        Arc::<FakeClock>::clone(&clock),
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
    F {
        engine,
        store,
        clock,
    }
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
        Arc::<FakeClock>::clone(&clock),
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
    let f = F {
        engine,
        store,
        clock,
    };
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
    let evidence = "{\"check\":\"cargo test\",\"exit_code\":0,\"ta\\u0000gs\":[\"offline\"]}";
    let refused = f
        .engine
        .submit(&builder, step, "abc123", evidence, &key("submit"))
        .unwrap_err();
    assert_eq!(code_of(refused), "tags_owner_only");
    let stored = f.store.get_step(step).unwrap();
    assert_eq!(stored.state, "leased");
    assert!(
        !stored
            .payload_json
            .as_deref()
            .unwrap_or("")
            .contains("tags"),
        "a refused submit stores no evidence"
    );
}

#[test]
fn role_submit_refuses_a_literal_control_character_in_a_tag_key() {
    let f = fixture();
    let filed = task_file(&f, "Tagged", None, &key("task")).unwrap();
    let id = filed.json_field("record_id").as_str().unwrap();
    let step = filed.json_field("step_id").as_str().unwrap();
    let builder = join(&f, "b-tok", "claude-sonnet", "builder", "implementation");
    f.engine
        .claim_next(&builder, Some(id), &key("claim"))
        .unwrap();
    let evidence = "{\"check\":\"cargo test\",\"exit_code\":0,\"ta\u{0000}gs\":[\"offline\"]}";
    let refused = f
        .engine
        .submit(&builder, step, "abc123", evidence, &key("submit"))
        .unwrap_err();
    assert_eq!(
        code_of(refused),
        "tags_owner_only",
        "a literal control byte must not become an accepted tags key"
    );
    assert_eq!(
        f.store.get_step(step).unwrap().state,
        "leased",
        "the refused submit leaves the step leased"
    );
}

#[test]
fn submit_replay_still_refuses_a_tag_key() {
    let f = fixture();
    let filed = task_file(&f, "Replay tags", None, &key("task")).unwrap();
    let id = filed.json_field("record_id").as_str().unwrap();
    let step = filed.json_field("step_id").as_str().unwrap();
    let builder = join(&f, "b-tok", "claude-sonnet", "builder", "implementation");
    f.engine
        .claim_next(&builder, Some(id), &key("claim"))
        .unwrap();
    let idem = key("submit");
    f.engine
        .submit(&builder, step, "abc123", EV_OK, &idem)
        .unwrap();
    let tagged = EV_OK.replace('}', ",\"tags\":[\"offline\"]}");
    let refused = f
        .engine
        .submit(&builder, step, "abc123", &tagged, &idem)
        .unwrap_err();
    assert_eq!(
        code_of(refused),
        "tags_owner_only",
        "a cached submit must not skip the tag check"
    );
}

#[test]
fn plain_create_key_conflicts_when_after_changes() {
    let f = fixture();
    let predecessor = f
        .engine
        .file_record(
            "task",
            "coding-task",
            "Predecessor",
            "[test] Predecessor",
            &[],
            "",
            &key("pred"),
        )
        .unwrap()
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();
    let idem = key("after");
    f.engine
        .file_record_with_after(
            "task",
            "coding-task",
            "Dependent",
            "[test] Dependent",
            &[],
            "",
            &[],
            &idem,
        )
        .unwrap();
    let before = record_count(&f);
    let changed = f.engine.file_record_with_after(
        "task",
        "coding-task",
        "Dependent",
        "[test] Dependent",
        &[],
        "",
        std::slice::from_ref(&predecessor),
        &idem,
    );
    assert_eq!(code_of(changed.unwrap_err()), "idempotency_conflict");
    assert_eq!(
        record_count(&f),
        before,
        "a conflicting after writes nothing"
    );

    let f = fixture();
    let predecessor = f
        .engine
        .file_record(
            "task",
            "coding-task",
            "Predecessor",
            "[test] Predecessor",
            &[],
            "",
            &key("pred"),
        )
        .unwrap()
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();
    let idem = key("after");
    f.engine
        .file_record_with_after(
            "task",
            "coding-task",
            "Dependent",
            "[test] Dependent",
            &[],
            "",
            std::slice::from_ref(&predecessor),
            &idem,
        )
        .unwrap();
    let before = record_count(&f);
    let changed = f.engine.file_record_with_after(
        "task",
        "coding-task",
        "Dependent",
        "[test] Dependent",
        &[],
        "",
        &[],
        &idem,
    );
    assert_eq!(code_of(changed.unwrap_err()), "idempotency_conflict");
    assert_eq!(record_count(&f), before, "dropping after writes nothing");
}

fn clear_links(f: &F, id: &str) {
    let mut record = f.store.get_record(id).unwrap();
    record.links_json = "[]".into();
    f.store.update_record(&record).unwrap();
}

fn pending_for<'a>(
    f: &'a F,
    id: &str,
    pending: &'a [hboard_core::store::Approval],
) -> &'a hboard_core::store::Approval {
    pending
        .iter()
        .find(|item| {
            f.store
                .get_step(&item.step_id)
                .is_ok_and(|step| step.record_id == id)
        })
        .unwrap_or_else(|| panic!("no gate for {id}"))
}

#[test]
fn approval_refuses_the_second_captured_reciprocal() {
    let f = fixture();
    let left = publish_epic(&f, "Left", None);
    let right = publish_epic(&f, "Right", None);
    f.engine
        .propose_record_change(&RecordChange {
            record_id: left.clone(),
            workflow: "roadmap-change".into(),
            title: "Left linked".into(),
            criterion: "accept Left linked".into(),
            fields: None,
            links: Some(json!([{"type": "related_to", "target": right}])),
            restore_revision: None,
            key: key("propose-left"),
        })
        .unwrap();
    accept_challenger(&f, &left);
    clear_links(&f, &left);
    let pending = f.store.list_pending_approvals("default").unwrap();
    let first = pending_for(&f, &left, &pending);
    f.engine
        .decide_approval(&first.id, "approve", None, &key("approve-left"))
        .unwrap();
    f.engine
        .propose_record_change(&RecordChange {
            record_id: right.clone(),
            workflow: "roadmap-change".into(),
            title: "Right linked".into(),
            criterion: "accept Right linked".into(),
            fields: None,
            links: Some(json!([])),
            restore_revision: None,
            key: key("propose-right"),
        })
        .unwrap();
    let mut right_row = f.store.get_record(&right).unwrap();
    right_row.links_json = json!([{"type": "related_to", "target": left}]).to_string();
    f.store.update_record(&right_row).unwrap();
    accept_challenger(&f, &right);
    clear_links(&f, &right);
    let pending = f.store.list_pending_approvals("default").unwrap();
    let second = pending_for(&f, &right, &pending);
    let staged = f.store.staged_proposal(&second.id).unwrap().unwrap();
    assert!(
        staged.links.to_string().contains(&left),
        "the captured revision carries the reverse the live row dropped"
    );
    let before = f.store.current_content(&right).unwrap();
    let refused = f
        .engine
        .decide_approval(&second.id, "approve", None, &key("approve-right"));
    assert_eq!(
        code_of(refused.unwrap_err()),
        "duplicate_link",
        "the captured reverse is the link being published"
    );
    assert_eq!(
        f.store.current_content(&right).unwrap(),
        before,
        "a refused approval publishes nothing"
    );
    assert_eq!(
        f.store.get_record(&right).unwrap().links_json,
        "[]",
        "the live row stays without the reverse"
    );
}

fn v02_grouped_fingerprint(idem: &str, links: &Value) -> String {
    let request = json!([
        "default",
        idem,
        "task",
        "coding-task",
        "Replay",
        "[test] Replay",
        Value::Null,
        links,
        Value::Null,
        [],
        "",
    ]);
    hex::encode(Sha256::digest(request.to_string().as_bytes()))
}

#[test]
fn grouped_replay_accepts_the_v020_fingerprint() {
    let f = fixture();
    let links = json!([{"type": "related_to", "new": {"title": "Child"}}]);
    let idem = "legacy-fingerprint";
    let fingerprint = v02_grouped_fingerprint(idem, &links);
    f.store
        .append_event(&Event {
            seq: 0,
            at: "2020-01-01T00:00:00Z".into(),
            project: "default".into(),
            record_id: None,
            step_id: None,
            session_id: None,
            kind: "file".into(),
            idempotency_key: Some(idem.into()),
            result_json: Some(
                json!({
                    "record_id": "default#legacy",
                    "created": ["default#child"],
                    "request_hash": fingerprint,
                })
                .to_string(),
            ),
        })
        .unwrap();
    let replay = task_file(&f, "Replay", Some(links), idem).unwrap();
    assert_eq!(
        replay.json_field("record_id").as_str(),
        Some("default#legacy"),
        "a 0.2.0 grouped fingerprint still replays"
    );
    assert_eq!(record_count(&f), 0, "replay writes no record");
}

async fn serve(f: F) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let engine = Arc::new(f.engine);
    let shared: hboard_core::engine::clock::SharedClock = Arc::<FakeClock>::clone(&f.clock);
    let mut state = ApiState::single(Arc::clone(&engine), shared, "secret".into());
    state.own_addr = addr.to_string();
    let state = Arc::new(state);
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await;
    });
    addr
}

fn task_body(title: &str, links: Option<Value>) -> Value {
    let mut body = json!({
        "kind": "task",
        "workflow": "coding-task",
        "title": title,
        "criterion": format!("[test] {title}"),
    });
    if let Some(links) = links {
        body.as_object_mut().unwrap().insert("links".into(), links);
    }
    body
}

async fn post_record(addr: &str, idem: &str, body: &Value) -> (u16, Value) {
    let base = format!("http://{addr}");
    let response = reqwest::Client::new()
        .post(format!("{base}/v1/records"))
        .header("Cookie", "hboard_ui=secret")
        .header("Origin", &base)
        .header("Idempotency-Key", idem)
        .json(body)
        .send()
        .await
        .unwrap();
    let status = response.status().as_u16();
    let payload = response.json().await.unwrap();
    (status, payload)
}

#[tokio::test]
async fn http_idempotency_key_does_not_cross_plain_and_grouped_creates() {
    let idem = key("http");
    let addr = serve(fixture()).await;
    let (status, body) = post_record(&addr.to_string(), &idem, &task_body("Plain", None)).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = post_record(
        &addr.to_string(),
        &idem,
        &task_body(
            "Grouped",
            Some(json!([{"type": "related_to", "new": {"title": "Child"}}])),
        ),
    )
    .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body.json_field("error").json_field("code"),
        "idempotency_conflict"
    );

    let idem = key("http");
    let addr = serve(fixture()).await;
    let (status, body) = post_record(
        &addr.to_string(),
        &idem,
        &task_body(
            "Grouped",
            Some(json!([{"type": "related_to", "new": {"title": "Child"}}])),
        ),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let created = body.json_field("result").json_field("created");
    let (status, body) = post_record(&addr.to_string(), &idem, &task_body("Plain", None)).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body.json_field("error").json_field("code"),
        "idempotency_conflict"
    );
    assert!(
        created.as_array().is_some_and(|items| items.len() == 1),
        "the grouped create had already written its child"
    );
}

#[tokio::test]
async fn http_idempotency_key_does_not_cross_plain_vision_and_grouped_task() {
    let idem = key("vision");
    let addr = serve(fixture()).await;
    let plain = json!({
        "kind": "vision",
        "workflow": "product-change",
        "title": "Plain vision",
        "criterion": "A statement",
    });
    let (status, body) = post_record(&addr.to_string(), &idem, &plain).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = post_record(
        &addr.to_string(),
        &idem,
        &task_body(
            "Grouped",
            Some(json!([{"type": "related_to", "new": {"title": "Child"}}])),
        ),
    )
    .await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body.json_field("error").json_field("code"),
        "idempotency_conflict"
    );

    let idem = key("vision");
    let addr = serve(fixture()).await;
    let (status, body) = post_record(
        &addr.to_string(),
        &idem,
        &task_body(
            "Grouped",
            Some(json!([{"type": "related_to", "new": {"title": "Child"}}])),
        ),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = post_record(&addr.to_string(), &idem, &plain).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body.json_field("error").json_field("code"),
        "idempotency_conflict"
    );
}

#[tokio::test]
async fn http_vision_key_conflicts_when_links_change() {
    let links = json!([{"type": "related_to", "new": {"title": "Child"}}]);
    let plain = json!({
        "kind": "vision",
        "workflow": "product-change",
        "title": "Same vision",
        "criterion": "A statement",
    });
    let mut grouped = plain.clone();
    grouped
        .as_object_mut()
        .unwrap()
        .insert("links".into(), links);

    let idem = key("vision-links");
    let addr = serve(fixture()).await;
    let (status, body) = post_record(&addr.to_string(), &idem, &plain).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = post_record(&addr.to_string(), &idem, &grouped).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body.json_field("error").json_field("code"),
        "idempotency_conflict"
    );

    let idem = key("vision-links");
    let addr = serve(fixture()).await;
    let (status, body) = post_record(&addr.to_string(), &idem, &grouped).await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body.json_field("result").get("created").is_none(),
        "a generic create does not apply links[].new, {body}"
    );
    let (status, body) = post_record(&addr.to_string(), &idem, &plain).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(
        body.json_field("error").json_field("code"),
        "idempotency_conflict"
    );
}

fn tasks_of(f: &F) -> Vec<String> {
    f.store
        .list_records(&RecordFilter::default())
        .unwrap()
        .into_iter()
        .filter(|record| record.kind == "task")
        .map(|record| record.id)
        .collect()
}

#[test]
fn edited_epic_brief_reuses_the_decomposed_task() {
    let f = fixture();
    let brief = |title: &str| {
        json!({
            "brief": {"tasks": [{"title": title, "criterion": "[test] same"}]}
        })
    };
    let filed = f
        .engine
        .file_owner_proposal(&OwnerFile {
            kind: "epic".into(),
            workflow: "roadmap-change".into(),
            title: "Decompose".into(),
            criterion: "accept Decompose".into(),
            fields: Some(brief("First task")),
            links: None,
            domains: None,
            key: key("epic"),
        })
        .unwrap();
    let epic_id = filed.json_field("record_id").as_str().unwrap().to_string();
    accept_challenger(&f, &epic_id);
    approve_one(&f, &epic_id);
    let first_tasks = tasks_of(&f);
    assert_eq!(first_tasks.len(), 1, "the first approval files one task");
    f.engine
        .propose_record_change(&RecordChange {
            record_id: epic_id.clone(),
            workflow: "roadmap-change".into(),
            title: "Decompose".into(),
            criterion: "accept Decompose".into(),
            fields: Some(brief("Renamed task")),
            links: Some(json!([])),
            restore_revision: None,
            key: key("edit"),
        })
        .unwrap();
    accept_challenger(&f, &epic_id);
    let pending = f.store.list_pending_approvals("default").unwrap();
    let approval = pending_for(&f, &epic_id, &pending);
    f.engine
        .decide_approval(&approval.id, "approve", None, &key("approve-edit"))
        .unwrap();
    assert_eq!(
        tasks_of(&f),
        first_tasks,
        "the same index reuses the filed task"
    );
}

#[test]
fn plain_create_replays_before_a_tighter_title_limit() {
    let mut f = fixture();
    f.store
        .append_event(&Event {
            seq: 0,
            at: "2020-01-01T00:00:00Z".into(),
            project: "default".into(),
            record_id: None,
            step_id: None,
            session_id: None,
            kind: "run_started".into(),
            idempotency_key: Some("legacy-plain".into()),
            result_json: Some(
                r#"{"record_id":"default#kept","workflow":"coding-task","run_id":"run-x","step_id":"step-x"}"#
                    .into(),
            ),
        })
        .unwrap();
    f.engine.config.limits.max_title_chars = 4;
    let replay = f
        .engine
        .file_record(
            "task",
            "coding-task",
            "Longer than the new limit",
            "[test] replay",
            &[],
            "",
            "legacy-plain",
        )
        .unwrap();
    assert_eq!(
        replay.json_field("record_id").as_str(),
        Some("default#kept"),
        "a hashless plain create replays before the current title limit"
    );
    assert_eq!(record_count(&f), 0, "the replay writes nothing");
}

#[test]
fn plain_create_key_conflicts_when_a_control_byte_changes_the_title() {
    let f = fixture();
    let idem = key("nul-title");
    f.engine
        .file_record("task", "coding-task", "AB", "[test] AB", &[], "", &idem)
        .unwrap();
    let before = record_count(&f);
    let changed = f.engine.file_record(
        "task",
        "coding-task",
        "A\u{0000}B",
        "[test] AB",
        &[],
        "",
        &idem,
    );
    assert_eq!(code_of(changed.unwrap_err()), "idempotency_conflict");
    assert_eq!(record_count(&f), before, "the control byte writes nothing");
}

#[test]
fn role_submit_refuses_keys_that_normalize_to_the_same_name() {
    let f = fixture();
    let filed = task_file(&f, "Collide", None, &key("task")).unwrap();
    let id = filed.json_field("record_id").as_str().unwrap();
    let step = filed.json_field("step_id").as_str().unwrap();
    let builder = join(&f, "b-tok", "claude-sonnet", "builder", "implementation");
    f.engine
        .claim_next(&builder, Some(id), &key("claim"))
        .unwrap();
    let evidence =
        "{\"check\":\"cargo test\",\"exit_code\":0,\"fields\":{\"tags\":[\"x\"]},\"fields\u{0000}\":{}}";
    let refused = f
        .engine
        .submit(&builder, step, "abc123", evidence, &key("submit"))
        .unwrap_err();
    assert_eq!(code_of(refused), "tags_owner_only");
    assert_eq!(
        f.store.get_step(step).unwrap().state,
        "leased",
        "the refused submit leaves the step leased"
    );
}
