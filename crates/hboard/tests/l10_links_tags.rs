#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! Typed `related_to` links, dependency claims, atomic creates, and record tags.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::eligibility::peek_work;
use hboard_core::engine::machine::{Engine, EngineConfig, EngineError};
use hboard_core::engine::pm::OwnerFile;
use hboard_core::store::{Agent, Event, RecordFilter, Store};
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const NOW: i64 = 1_700_000_000;

static KEYS: AtomicU64 = AtomicU64::new(1);

fn key(prefix: &str) -> String {
    format!("{prefix}-{}", KEYS.fetch_add(1, Ordering::SeqCst))
}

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
    clock: Arc<FakeClock>,
}

fn fixture() -> F {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(NOW));
    let mut board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    board.domains = hboard_core::config::domains::DomainsFile::default();
    let shared: hboard_core::engine::clock::SharedClock = Arc::<FakeClock>::clone(&clock);
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(&store),
        shared,
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    );
    store
        .create_agent(&Agent {
            id: "b-lap".into(),
            role: "builder".into(),
            machine: "laptop".into(),
            token_hash: hash_token("b-tok"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store
        .set_agent_domains("b-lap", &["default".into()])
        .unwrap();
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

fn key_of(err: EngineError) -> Option<String> {
    match err {
        EngineError::Tool(tool) => tool.key,
        EngineError::Store(error) => panic!("expected a tool error, got {error}"),
    }
}

fn task(f: &F, title: &str, links: Option<Value>) -> String {
    let filed = f
        .engine
        .file_task_with_canon(
            &OwnerFile {
                kind: "task".into(),
                workflow: "coding-task".into(),
                title: title.into(),
                criterion: format!("[test] {title}"),
                fields: None,
                links,
                domains: None,
                key: key("task"),
            },
            &[],
            "",
        )
        .unwrap();
    filed.json_field("record_id").as_str().unwrap().to_string()
}

fn epic(f: &F, title: &str, links: Option<Value>) -> Result<Value, EngineError> {
    f.engine.file_owner_proposal(&OwnerFile {
        kind: "epic".into(),
        workflow: "roadmap-change".into(),
        title: title.into(),
        criterion: format!("accept {title}"),
        fields: None,
        links,
        domains: None,
        key: key("epic"),
    })
}

fn record_count(f: &F) -> usize {
    f.store
        .list_records(&RecordFilter::default())
        .unwrap()
        .len()
}

fn join(f: &F) -> String {
    f.engine
        .join(
            "b-tok",
            "t",
            "gpt-test",
            None,
            "implementation",
            "builder",
            &key("join"),
        )
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

fn settle(f: &F, id: &str) {
    settle_record(f.store.as_ref(), id);
}

fn settle_record(store: &dyn Store, id: &str) {
    let mut rec = store.get_record(id).unwrap();
    rec.status = "done".into();
    store.update_record(&rec).unwrap();
    for mut step in store.list_steps_for_record(id).unwrap() {
        step.state = "accepted".into();
        store.update_step(&step).unwrap();
    }
}

#[test]
fn related_to_refuses_self_duplicate_and_missing_target() {
    let f = fixture();
    let first = epic(&f, "First", None).unwrap();
    let first_id = first.json_field("record_id").as_str().unwrap().to_string();
    let before = record_count(&f);

    let missing = epic(
        &f,
        "Missing",
        Some(json!([{"type": "related_to", "target": "default#absent"}])),
    );
    assert_eq!(code_of(missing.unwrap_err()), "link_target_missing");
    assert_eq!(record_count(&f), before);

    let duplicated = epic(
        &f,
        "Twice",
        Some(json!([
            {"type": "related_to", "target": first_id},
            {"type": "related_to", "target": first_id}
        ])),
    );
    assert_eq!(code_of(duplicated.unwrap_err()), "duplicate_link");
    assert_eq!(record_count(&f), before);

    let run = f
        .store
        .get_run(first.json_field("run_id").as_str().unwrap())
        .unwrap();
    // The open run blocks a change. Mark it finished so the self link is the refusal.
    f.store.update_run_state(&run.id, "done").unwrap();
    let self_link = f
        .engine
        .propose_record_change(&hboard_core::engine::pm::RecordChange {
            record_id: first_id.clone(),
            workflow: String::new(),
            title: "First".into(),
            criterion: "accept First".into(),
            fields: None,
            links: Some(json!([{"type": "related_to", "target": first_id}])),
            restore_revision: None,
            key: key("self"),
        });
    assert_eq!(code_of(self_link.unwrap_err()), "link_self");
    let stored = f
        .store
        .get_record(first.json_field("record_id").as_str().unwrap())
        .unwrap();
    assert_eq!(stored.links_json, "[]");
}

#[test]
fn dependency_chain_blocks_claim_until_settled_or_removed() {
    let f = fixture();
    let a = task(&f, "A", None);
    let b = task(&f, "B", Some(json!([{"type": "depends_on", "target": a}])));
    let c = task(&f, "C", Some(json!([{"type": "depends_on", "target": b}])));
    let session = join(&f);

    let first = f.engine.claim_next(&session, None, &key("claim")).unwrap();
    assert_eq!(first.json_field("record_id").as_str(), Some(a.as_str()));

    let blocked = f.engine.claim_next(&session, None, &key("claim")).unwrap();
    assert!(blocked.get("step_id").unwrap().is_null());
    assert_eq!(
        blocked.json_field("reason").as_str(),
        Some("blocked_by:dependency")
    );
    assert!(blocked.json_field("next").as_str().unwrap().contains(&a));
    let peek = peek_work(&f.engine, &session).unwrap();
    assert_eq!(peek.claimable, 0);
    assert!(peek.next.unwrap().contains(&a));

    settle(&f, &a);
    let second = f.engine.claim_next(&session, None, &key("claim")).unwrap();
    assert_eq!(second.json_field("record_id").as_str(), Some(b.as_str()));

    let mut waiting = f.store.get_record(&c).unwrap();
    waiting.links_json = "[]".into();
    f.store.update_record(&waiting).unwrap();
    let third = f.engine.claim_next(&session, None, &key("claim")).unwrap();
    assert_eq!(third.json_field("record_id").as_str(), Some(c.as_str()));

    let dangling = task(&f, "D", Some(json!([{"type": "depends_on", "target": a}])));
    let mut row = f.store.get_record(&dangling).unwrap();
    row.links_json = json!([{"type": "depends_on", "target": "default#gone"}]).to_string();
    f.store.update_record(&row).unwrap();
    for id in [&b, &c] {
        for mut step in f.store.list_steps_for_record(id).unwrap() {
            if step.lease_owner.is_some() {
                step.state = "accepted".into();
                step.lease_owner = None;
                f.store.update_step(&step).unwrap();
            }
        }
    }
    let absent = f.engine.claim_next(&session, None, &key("claim")).unwrap();
    assert!(absent.get("step_id").unwrap().is_null());
    assert!(absent
        .json_field("next")
        .as_str()
        .unwrap()
        .contains("default#gone (not found)"));
    let peek = peek_work(&f.engine, &session).unwrap();
    assert_eq!(
        peek.next.as_deref(),
        Some("Wait for default#gone (not found).")
    );
}

#[test]
fn a_dependency_cycle_is_refused_and_writes_nothing() {
    let f = fixture();
    let left = epic(&f, "Left", None).unwrap();
    let left_id = left.json_field("record_id").as_str().unwrap().to_string();
    let right = epic(
        &f,
        "Right",
        Some(json!([{"type": "depends_on", "target": left_id}])),
    )
    .unwrap();
    let right_id = right.json_field("record_id").as_str().unwrap().to_string();
    f.store
        .update_run_state(left.json_field("run_id").as_str().unwrap(), "done")
        .unwrap();
    let before = f.store.get_record(&left_id).unwrap().links_json;
    let cycled = f
        .engine
        .propose_record_change(&hboard_core::engine::pm::RecordChange {
            record_id: left_id.clone(),
            workflow: String::new(),
            title: "Left".into(),
            criterion: "accept Left".into(),
            fields: None,
            links: Some(json!([{"type": "depends_on", "target": right_id}])),
            restore_revision: None,
            key: key("cycle"),
        });
    assert_eq!(code_of(cycled.unwrap_err()), "dependency_cycle");
    assert_eq!(f.store.get_record(&left_id).unwrap().links_json, before);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one transaction covers success, replay, rollback, and the size cap"
)]
fn atomic_create_inherits_domains_and_rolls_back() {
    let f = fixture();
    let anchor = task(&f, "Anchor", None);
    let before = record_count(&f);
    let filed = f
        .engine
        .file_task_with_canon(
            &OwnerFile {
                kind: "task".into(),
                workflow: "coding-task".into(),
                title: "Parent".into(),
                criterion: "[test] parent".into(),
                fields: Some(json!({"tags": [" Hello ", "Hello", "zed"]})),
                links: Some(json!([
                    {"type": "depends_on", "new": {"title": "Child A", "criterion": "[test] a"}},
                    {"type": "related_to", "target": anchor},
                    {"type": "related_to", "new": {"title": "Child B"}}
                ])),
                domains: Some(json!(["default"])),
                key: "atomic-parent".into(),
            },
            &[],
            "",
        )
        .unwrap();
    let created = filed.json_field("created").as_array().unwrap();
    assert_eq!(created.len(), 2);
    let parent = filed.json_field("record_id").as_str().unwrap();
    let parent_row = f.store.get_record(parent).unwrap();
    assert!(parent_row
        .links_json
        .contains(created.first().and_then(Value::as_str).unwrap()));
    assert!(parent_row
        .links_json
        .contains(created.get(1).and_then(Value::as_str).unwrap()));
    assert!(parent_row.fields_json.contains("hello"));
    assert_eq!(parent_row.domains, vec!["default".to_string()]);
    for child in created {
        let row = f.store.get_record(child.as_str().unwrap()).unwrap();
        assert_eq!(row.domains, parent_row.domains);
        assert_eq!(row.team, parent_row.team);
        assert_eq!(
            f.store.record_tag_index(&row.id).unwrap(),
            Vec::<String>::new()
        );
    }
    assert_eq!(
        f.store.record_tag_index(parent).unwrap(),
        vec!["hello".to_string(), "zed".to_string()]
    );

    let replay = f
        .engine
        .file_task_with_canon(
            &OwnerFile {
                kind: "task".into(),
                workflow: "coding-task".into(),
                title: "Parent".into(),
                criterion: "[test] parent".into(),
                fields: Some(json!({"tags": [" Hello ", "Hello", "zed"]})),
                links: Some(json!([
                    {"type": "depends_on", "new": {"title": "Child A", "criterion": "[test] a"}},
                    {"type": "related_to", "target": anchor},
                    {"type": "related_to", "new": {"title": "Child B"}}
                ])),
                domains: Some(json!(["default"])),
                key: "atomic-parent".into(),
            },
            &[],
            "",
        )
        .unwrap();
    assert_eq!(replay.json_field("created"), filed.json_field("created"));
    assert_eq!(record_count(&f), before + 3);

    let broken = f.engine.file_task_with_canon(
        &OwnerFile {
            kind: "task".into(),
            workflow: "coding-task".into(),
            title: "Nope".into(),
            criterion: "[test] nope".into(),
            fields: None,
            links: Some(json!([
                {"type": "depends_on", "new": {"title": "Kept"}},
                {"type": "depends_on", "new": {"title": "Bad", "kind": "release", "criterion": "soon"}}
            ])),
            domains: None,
            key: key("bad"),
        },
        &[],
        "",
    );
    let _ = broken.unwrap_err();
    assert_eq!(record_count(&f), before + 3);

    let huge = f.engine.file_task_with_canon(
        &OwnerFile {
            kind: "task".into(),
            workflow: "coding-task".into(),
            title: "Huge".into(),
            criterion: "[test] huge".into(),
            fields: None,
            links: Some(json!((0..11)
                .map(|n| json!({"type":"depends_on","new":{"title": format!("N{n}")}}))
                .collect::<Vec<_>>())),
            domains: None,
            key: key("huge"),
        },
        &[],
        "",
    );
    assert_eq!(code_of(huge.unwrap_err()), "too_large");
    assert_eq!(record_count(&f), before + 3);
}

#[test]
fn tags_normalize_and_a_role_token_cannot_set_them() {
    let f = fixture();
    let bad = f.engine.file_task_with_canon(
        &OwnerFile {
            kind: "task".into(),
            workflow: "coding-task".into(),
            title: "Bad tag".into(),
            criterion: "[test] bad".into(),
            fields: Some(json!({"tags": ["Hello!"]})),
            links: None,
            domains: None,
            key: key("bad-tag-2"),
        },
        &[],
        "",
    );
    assert_eq!(key_of(bad.unwrap_err()).as_deref(), Some("Hello!"));

    let many: Vec<_> = (0..13).map(|n| format!("t{n:02}")).collect();
    let capped = f.engine.file_task_with_canon(
        &OwnerFile {
            kind: "task".into(),
            workflow: "coding-task".into(),
            title: "Cap".into(),
            criterion: "[test] cap".into(),
            fields: Some(json!({"tags": many})),
            links: None,
            domains: None,
            key: key("cap"),
        },
        &[],
        "",
    );
    assert_eq!(code_of(capped.unwrap_err()), "invalid_tag");

    let denied = f.engine.propose_document(
        Some("sess"),
        "decision",
        "body",
        &json!({"tags": ["offline"]}),
        Some("default#existing"),
        false,
        &key("agent-tag"),
    );
    assert_eq!(code_of(denied.unwrap_err()), "tags_owner_only");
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

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one server covers tags, filters, and derived links"
)]
async fn http_lists_tags_filters_and_derived_links() {
    let f = fixture();
    let a = task(&f, "Shown", None);
    let _hidden = task(&f, "Hidden", None);
    f.engine
        .file_task_with_canon(
            &OwnerFile {
                kind: "task".into(),
                workflow: "coding-task".into(),
                title: "Linked".into(),
                criterion: "[test] linked".into(),
                fields: Some(json!({"tags": ["alpha"]})),
                links: Some(json!([
                    {"type": "depends_on", "target": a},
                    {"type": "related_to", "target": a}
                ])),
                domains: None,
                key: key("linked"),
            },
            &[],
            "",
        )
        .unwrap();
    let linked = f
        .store
        .list_records(&RecordFilter {
            kind: Some("task".into()),
            ..RecordFilter::default()
        })
        .unwrap()
        .into_iter()
        .find(|rec| rec.fields_json.contains("alpha"))
        .unwrap()
        .id;

    let addr = serve(f).await;
    let client = reqwest::Client::new();
    let get = |path: &str| {
        let client = client.clone();
        let url = format!("http://{addr}{path}");
        async move {
            client
                .get(url)
                .header("Cookie", "hboard_ui=secret")
                .send()
                .await
                .unwrap()
        }
    };

    let tags = get("/v1/tags?project=default").await;
    let status = tags.status();
    let text = tags.text().await.unwrap();
    assert_eq!(status, 200, "{text}");
    let body: Value = serde_json::from_str(&text).unwrap();
    let tags = body.json_field("tags").as_array().unwrap();
    assert_eq!(tags.len(), 1);
    let tag = tags.first().unwrap();
    assert_eq!(tag.json_field("name").as_str(), Some("alpha"));
    assert_eq!(tag.json_field("count").as_i64(), Some(1));

    let filtered = get("/v1/board?project=default&tag=alpha").await;
    assert_eq!(filtered.status(), 200);
    let board: Value = filtered.json().await.unwrap();
    let records = board.json_field("records").as_array().unwrap();
    assert_eq!(records.len(), 1);
    let card = records.first().unwrap();
    assert_eq!(card.json_field("id").as_str(), Some(linked.as_str()));
    assert!(card
        .json_field("blocked_by")
        .as_array()
        .unwrap()
        .iter()
        .any(|id| id.as_str() == Some(a.as_str())));
    assert_eq!(card.json_field("related_count").as_i64(), Some(1));

    let detail = get(&format!(
        "/v1/records/{}?project=default",
        a.replace('#', "%23")
    ))
    .await;
    let detail_status = detail.status();
    let detail_text = detail.text().await.unwrap();
    assert_eq!(detail_status, 200, "{detail_text}");
    let detail: Value = serde_json::from_str(&detail_text).unwrap();
    let links = detail
        .json_field("record")
        .json_field("links")
        .as_array()
        .unwrap();
    let incoming = |kind: &str| {
        links.iter().any(|link| {
            link.json_field("type").as_str() == Some(kind)
                && link.json_field("direction").as_str() == Some("in")
                && link.json_field("target").as_str() == Some(linked.as_str())
        })
    };
    assert!(incoming("blocks"));
    assert!(incoming("related_to"));

    let repeated = get("/v1/board?project=default&tag=alpha&tag=beta").await;
    assert_eq!(repeated.status(), 400);
    let repeated: Value = repeated.json().await.unwrap();
    assert_eq!(
        repeated.json_field("error").json_field("code").as_str(),
        Some("invalid_tag_filter")
    );

    let unknown = get("/v1/board?project=default&tag=missing").await;
    assert_eq!(unknown.status(), 200);
    let unknown: Value = unknown.json().await.unwrap();
    assert_eq!(unknown.json_field("records").as_array().unwrap().len(), 0);

    let both = get("/v1/needs-you?project=default&domain=default&tag=missing").await;
    assert_eq!(both.status(), 200);
    let both: Value = both.json().await.unwrap();
    assert_eq!(both.json_field("approvals").as_array().unwrap().len(), 0);

    let docs = get("/v1/documents?project=default&tag=alpha").await;
    assert_eq!(docs.status(), 200);
    let docs: Value = docs.json().await.unwrap();
    assert_eq!(docs.json_field("documents").as_array().unwrap().len(), 0);
}

#[test]
fn tag_export_round_trip_rebuilds_the_index() {
    let f = fixture();
    let id = f
        .engine
        .file_task_with_canon(
            &OwnerFile {
                kind: "task".into(),
                workflow: "coding-task".into(),
                title: "Exported".into(),
                criterion: "[test] exported".into(),
                fields: Some(json!({"tags": ["Beta", " alpha "]})),
                links: None,
                domains: None,
                key: key("export"),
            },
            &[],
            "",
        )
        .unwrap()
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();
    let dir = std::env::temp_dir().join(format!("hboard-l10-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    hboard::export::export_project(
        f.store.as_ref(),
        "default",
        &dir,
        None,
        "2026-01-01T00:00:00Z",
        hboard_sqlite::SCHEMA_VERSION,
    )
    .unwrap();
    let text = std::fs::read_to_string(dir.join("records.ndjson")).unwrap();
    let fresh = SqliteStore::in_memory().unwrap();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let rec: hboard_core::store::Record = serde_json::from_str(line).unwrap();
        fresh.create_record(&rec).unwrap();
    }
    assert_eq!(
        fresh.record_tag_index(&id).unwrap(),
        vec!["alpha".to_string(), "beta".to_string()]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn grouped_create_rejects_malformed_link_at_its_index() {
    let f = fixture();
    for (invalid, code) in [
        (json!({"type": "related_to"}), "bad_fields"),
        (
            json!({"type": "related_to", "new": {"title": "Invalid", "kind": 7}}),
            "bad_fields",
        ),
        (
            json!({"type": "related_to", "new": {"title": "Invalid", "kind": "roadmap_phase", "criterion": ""}}),
            "pm_field_missing",
        ),
    ] {
        let result = epic(
            &f,
            "Parent",
            Some(json!([
                {"type": "related_to", "new": {"title": "Child"}},
                invalid,
            ])),
        );
        let EngineError::Tool(error) = result.unwrap_err() else {
            panic!("expected a tool error");
        };
        assert_eq!(error.code, code);
        assert!(error.rule.contains("links[1]"), "{}", error.rule);
        assert_eq!(record_count(&f), 0);
    }
}

#[test]
fn grouped_create_never_reuses_an_unrelated_record() {
    let f = fixture();
    let mut existing = OwnerFile {
        kind: "task".into(),
        workflow: "coding-task".into(),
        title: "Existing task".into(),
        criterion: "[test] existing".into(),
        fields: None,
        links: None,
        domains: None,
        key: "grouped-collision:new:0".into(),
    };
    let prior = f.engine.file_task_with_canon(&existing, &[], "").unwrap();
    let prior_id = prior.json_field("record_id").as_str().unwrap();
    let prior_row = f.store.get_record(prior_id).unwrap();

    existing.key = "grouped-collision".into();
    existing.title = "Parent".into();
    existing.links = Some(json!([{"type": "related_to", "new": {"title": "Child"}}]));
    let grouped = f.engine.file_task_with_canon(&existing, &[], "").unwrap();
    let child = grouped
        .json_field("created")
        .as_array()
        .unwrap()
        .first()
        .unwrap();
    assert_ne!(child.as_str(), Some(prior_id));
    let after = f.store.get_record(prior_id).unwrap();
    assert_eq!(after.team, prior_row.team);
    assert_eq!(after.fields_json, prior_row.fields_json);

    let replay = f.engine.file_task_with_canon(&existing, &[], "").unwrap();
    assert_eq!(replay, grouped);
    existing.links = Some(json!([{"type": "related_to", "new": {"title": "Different child"}}]));
    let error = f
        .engine
        .file_task_with_canon(&existing, &[], "")
        .unwrap_err();
    assert_eq!(code_of(error), "idempotency_conflict");
    existing.key = "grouped:reserved".into();
    let reserved = f
        .engine
        .file_task_with_canon(&existing, &[], "")
        .unwrap_err();
    assert_eq!(code_of(reserved), "idempotency_conflict");
    assert_eq!(record_count(&f), 3);
}

#[tokio::test]
async fn board_and_roadmap_cursors_are_bound_to_their_filters() {
    let f = fixture();
    for title in ["First phase", "Second phase"] {
        f.engine
            .file_owner_proposal(&OwnerFile {
                kind: "roadmap_phase".into(),
                workflow: "roadmap-change".into(),
                title: title.into(),
                criterion: "Finish the phase".into(),
                fields: Some(json!({"tags": ["offline"]})),
                links: None,
                domains: None,
                key: key("phase"),
            })
            .unwrap();
    }
    let addr = serve(f).await;
    let client = reqwest::Client::new();
    for endpoint in ["board", "roadmap"] {
        let path = format!("http://{addr}/v1/{endpoint}");
        let get = |query: &[(&str, &str)]| {
            client
                .get(&path)
                .header("Cookie", "hboard_ui=secret")
                .query(query)
        };
        let response = get(&[("limit", "1"), ("tag", "offline"), ("domain", "default")])
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body: Value = response.json().await.unwrap();
        let cursor = body.json_field("next_after").as_str().unwrap();
        let replay = get(&[
            ("limit", "1"),
            ("after", cursor),
            ("tag", "offline"),
            ("domain", "default"),
        ])
        .send()
        .await
        .unwrap();
        assert_eq!(replay.status(), 200);
        for filters in [
            [("after", cursor), ("limit", "1"), ("domain", "default")],
            [("after", cursor), ("limit", "1"), ("tag", "offline")],
        ] {
            let mismatch = get(&filters).send().await.unwrap();
            let status = mismatch.status();
            let body: Value = mismatch.json().await.unwrap();
            assert_eq!(status, 400, "{endpoint} {body}");
            assert_eq!(
                body.json_field("error").json_field("code"),
                "invalid_cursor"
            );
        }
    }
}

#[tokio::test]
async fn filtered_roadmap_ignores_settled_dependency() {
    let f = fixture();
    let settled = epic(&f, "Settled", None).unwrap();
    let settled_id = settled.json_field("record_id").as_str().unwrap();
    settle(&f, settled_id);
    f.engine
        .file_owner_proposal(&OwnerFile {
            kind: "epic".into(),
            workflow: "roadmap-change".into(),
            title: "Tagged".into(),
            criterion: "Finish".into(),
            fields: Some(json!({"tags": ["offline"]})),
            links: Some(json!([{"type":"depends_on", "target": settled_id}])),
            domains: None,
            key: key("tagged"),
        })
        .unwrap();

    let addr = serve(f).await;
    let response = reqwest::Client::new()
        .get(format!("http://{addr}/v1/roadmap?tag=offline"))
        .header("Cookie", "hboard_ui=secret")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let roadmap: Value = response.json().await.unwrap();
    let orphan_group = roadmap
        .json_field("later")
        .as_array()
        .unwrap()
        .first()
        .unwrap();
    let epics = orphan_group.json_field("epics").as_array().unwrap();
    assert_eq!(epics.len(), 1);
    assert_eq!(epics.first().unwrap().json_field("blockers"), &json!([]));
}

#[test]
fn reverse_related_link_is_rejected_after_grouped_creation() {
    let f = fixture();
    let filed = epic(
        &f,
        "Parent",
        Some(json!([{"type":"related_to", "new":{"title":"Child"}}])),
    )
    .unwrap();
    let parent = filed.json_field("record_id").as_str().unwrap();
    let child = filed
        .json_field("created")
        .as_array()
        .unwrap()
        .first()
        .unwrap()
        .as_str()
        .unwrap();
    let child_row = f.store.get_record(child).unwrap();
    f.store
        .update_run_state(child_row.run_id.as_deref().unwrap(), "done")
        .unwrap();
    let reversed = f
        .engine
        .propose_record_change(&hboard_core::engine::pm::RecordChange {
            record_id: child.into(),
            workflow: "roadmap-change".into(),
            title: "Child".into(),
            criterion: "Finish".into(),
            fields: None,
            links: Some(json!([{"type":"related_to", "target":parent}])),
            restore_revision: None,
            key: key("reverse"),
        });
    assert_eq!(code_of(reversed.unwrap_err()), "duplicate_link");
    assert_eq!(f.store.get_record(child).unwrap().links_json, "[]");
}

#[tokio::test]
async fn spec_row_create_persists_tags_and_links() {
    let f = fixture();
    let target = task(&f, "Anchor", None);
    let addr = serve(f).await;
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();
    let post = |path| {
        client
            .post(format!("{base}{path}"))
            .header("Cookie", "hboard_ui=secret")
            .header("Origin", &base)
    };
    let get = |path| {
        client
            .get(format!("{base}{path}"))
            .header("Cookie", "hboard_ui=secret")
    };
    let spec = post("/v1/records").json(&json!({
        "kind":"spec_row", "title":"Specification", "criterion":"Check it",
        "workflow":"spec-change", "fields":{"tags":["spec-tag"]},
        "links":[{"type":"related_to","target":target},{"type":"related_to","new":{"title":"Follow up","kind":"task"}}],
    })).send().await.unwrap();
    let spec_status = spec.status();
    let spec: Value = spec.json().await.unwrap();
    assert_eq!(spec_status, 200, "{spec}");
    assert_eq!(
        spec.json_field("result")
            .json_field("created")
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let spec_id = spec
        .json_field("result")
        .json_field("record_id")
        .as_str()
        .unwrap();
    let spec_path = format!("/v1/records/{}", spec_id.replace('#', "%23"));
    let detail: Value = get(spec_path.as_str())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        detail
            .json_field("record")
            .json_field("links")
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let tags: Value = get("/v1/tags").send().await.unwrap().json().await.unwrap();
    assert_eq!(
        tags.json_field("tags"),
        &json!([{"name":"spec-tag","count":1}])
    );
}

#[tokio::test]
async fn product_related_link_is_bound() {
    let f = fixture();
    let target = task(&f, "Anchor", None);
    let addr = serve(f).await;
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();
    let post = |path| {
        client
            .post(format!("{base}{path}"))
            .header("Cookie", "hboard_ui=secret")
            .header("Origin", &base)
    };
    let get = |path| {
        client
            .get(format!("{base}{path}"))
            .header("Cookie", "hboard_ui=secret")
    };
    let vision = post("/v1/documents")
        .json(&json!({
            "kind":"vision", "body":"Vision", "fields": {
                "statement":"A tagged vision", "principles":["plain"], "non_goals":["none"],
                "links":[{"type":"related_to","target":target}],
            },
        }))
        .send()
        .await
        .unwrap();
    let document_status = vision.status();
    let document: Value = vision.json().await.unwrap();
    assert_eq!(document_status, 200, "{document}");
    let id = document
        .json_field("result")
        .json_field("record_id")
        .as_str()
        .unwrap();
    let detail_path = format!("/v1/records/{}", id.replace('#', "%23"));
    let detail: Value = get(detail_path.as_str())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let links = detail
        .json_field("record")
        .json_field("links")
        .as_array()
        .unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(
        links.first().unwrap().json_field("target").as_str(),
        Some(target.as_str())
    );
    let target_path = format!("/v1/records/{}", target.replace('#', "%23"));
    let anchor: Value = get(target_path.as_str())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let incoming = anchor
        .json_field("record")
        .json_field("links")
        .as_array()
        .unwrap();
    assert!(incoming
        .iter()
        .any(|link| link.json_field("target").as_str() == Some(id)
            && link.json_field("title") == "A tagged vision"));
}

#[tokio::test]
async fn pending_memory_does_not_leak_through_links_or_tags() {
    let f = fixture();
    let memory = f
        .engine
        .propose_document(
            None,
            "memory",
            "Private draft body",
            &json!({"title":"Private draft title", "tags":["secret-marker"]}),
            None,
            true,
            &key("pending-memory"),
        )
        .unwrap();
    let memory_id = memory.json_field("record_id").as_str().unwrap();
    let entry = task(
        &f,
        "Linked task",
        Some(json!([{"type":"informs", "target":memory_id}])),
    );
    let addr = serve(f).await;
    let client = reqwest::Client::new();
    let get = |path: &str| {
        client
            .get(format!("http://{addr}{path}"))
            .header("Cookie", "hboard_ui=secret")
    };
    let detail = get(&format!("/v1/records/{}", entry.replace('#', "%23")))
        .send()
        .await
        .unwrap();
    assert_eq!(detail.status(), 200);
    let detail = detail.text().await.unwrap();
    assert!(!detail.contains("Private draft title"), "{detail}");
    assert!(!detail.contains("Private draft body"), "{detail}");
    let tags: Value = get("/v1/tags").send().await.unwrap().json().await.unwrap();
    assert_eq!(tags.json_field("tags"), &json!([]));
}

#[tokio::test]
async fn product_invalid_tag_exposes_key() {
    let addr = serve(fixture()).await;
    let base = format!("http://{addr}");
    let response = reqwest::Client::new()
        .post(format!("{base}/v1/documents"))
        .header("Cookie", "hboard_ui=secret")
        .header("Origin", &base)
        .json(&json!({
            "kind":"vision", "body":"Vision", "fields":{
                "statement":"A vision", "principles":["plain"], "non_goals":["none"], "tags":["Bad!"],
            },
        }))
        .send().await.unwrap();
    let status = response.status();
    let body: Value = response.json().await.unwrap();
    assert_eq!(status, 409, "{body}");
    let error = body.json_field("error");
    assert_eq!(error.json_field("code"), "invalid_tag");
    assert_eq!(error.json_field("key"), "Bad!");
}

#[test]
fn task_and_product_writes_refuse_reverse_related_links() {
    let f = fixture();
    let first = task(&f, "First", None);
    let second = task(
        &f,
        "Second",
        Some(json!([{"type":"related_to","target":first}])),
    );
    let first_row = f.store.get_record(&first).unwrap();
    f.store
        .update_run_state(first_row.run_id.as_deref().unwrap(), "done")
        .unwrap();
    let reverse = f
        .engine
        .propose_record_change(&hboard_core::engine::pm::RecordChange {
            record_id: first,
            title: "First".into(),
            criterion: "Finish".into(),
            workflow: "coding-task".into(),
            fields: None,
            links: Some(json!([{"type":"related_to","target":second}])),
            restore_revision: None,
            key: key("reverse-task"),
        });
    assert_eq!(code_of(reverse.unwrap_err()), "duplicate_link");

    let fields = json!({"statement":"Vision","principles":["plain"],"non_goals":["none"]});
    let vision = f
        .engine
        .propose_document(
            None,
            "vision",
            "Vision",
            &fields,
            None,
            true,
            &key("vision"),
        )
        .unwrap();
    let vision_id = vision.json_field("record_id").as_str().unwrap();
    let linked_task = task(
        &f,
        "Task",
        Some(json!([{"type":"related_to","target":vision_id}])),
    );
    f.store
        .update_run_state(vision.json_field("run_id").as_str().unwrap(), "done")
        .unwrap();
    let mut revision = fields;
    revision.as_object_mut().unwrap().insert(
        "links".into(),
        json!([{"type":"related_to","target":linked_task}]),
    );
    let reverse = f.engine.propose_document(
        None,
        "vision",
        "Vision edit",
        &revision,
        Some(vision_id),
        true,
        &key("reverse-product"),
    );
    assert_eq!(code_of(reverse.unwrap_err()), "duplicate_link");
}

#[tokio::test]
async fn api_removes_a_dependency_and_reduces_distinct_block_count() {
    let f = fixture();
    let target = task(&f, "Dependency", None);
    let dependent = task(
        &f,
        "Dependent",
        Some(json!([
            {"type":"depends_on","target":target},
            {"type":"depends_on","target":target},
        ])),
    );
    let dependent_row = f.store.get_record(&dependent).unwrap();
    f.store
        .update_run_state(dependent_row.run_id.as_deref().unwrap(), "done")
        .unwrap();
    let addr = serve(f).await;
    let base = format!("http://{addr}");
    let target_path = format!("{base}/v1/records/{}", target.replace('#', "%23"));
    let client = reqwest::Client::new();
    let get = || {
        client
            .get(&target_path)
            .header("Cookie", "hboard_ui=secret")
    };
    let before: Value = get().send().await.unwrap().json().await.unwrap();
    assert_eq!(before.json_field("record").json_field("blocks_count"), 1);
    let remove = client
        .post(format!(
            "{base}/v1/records/{}/proposals",
            dependent.replace('#', "%23")
        ))
        .header("Cookie", "hboard_ui=secret")
        .header("Origin", &base)
        .json(&json!({
            "title":"Dependent", "criterion":"Check it", "workflow":"coding-task", "links":[],
        }))
        .send()
        .await
        .unwrap();
    let status = remove.status();
    let body: Value = remove.json().await.unwrap();
    assert_eq!(status, 200, "{body}");
    let after: Value = get().send().await.unwrap().json().await.unwrap();
    assert_eq!(after.json_field("record").json_field("blocks_count"), 0);
}

#[tokio::test]
async fn runner_queue_excludes_tasks_with_unsettled_dependencies() {
    let f = fixture();
    let target = task(&f, "Dependency", None);
    task(
        &f,
        "Dependent",
        Some(json!([{"type":"depends_on","target":target}])),
    );
    let builder = join(&f);
    f.engine
        .claim_next(&builder, Some(&target), &key("claim-anchor"))
        .unwrap();
    let token = "hb-runner-l10-fixture";
    f.store
        .create_agent(&Agent {
            id: "runner".into(),
            role: "runner".into(),
            machine: "test".into(),
            token_hash: hash_token(token),
            last_seen_at: None,
            project: "default".into(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    f.store
        .set_agent_domains("runner", &["default".into()])
        .unwrap();
    let store = Arc::clone(&f.store);
    let addr = serve(f).await;
    let client = reqwest::Client::new();
    let queue = || async {
        let response = client.get(format!(
            "http://{addr}/v1/runner/queue?project=default&team=implementation&role=builder&domains=default&model_family=openai"
        )).bearer_auth(token).send().await.unwrap();
        assert_eq!(response.status(), 200);
        response.json::<Value>().await.unwrap()
    };
    assert_eq!(queue().await.json_field("count"), 0);
    settle_record(store.as_ref(), &target);
    assert_eq!(queue().await.json_field("count"), 1);
}

#[test]
fn record_create_accepts_thirty_links_and_refuses_thirty_one() {
    let f = fixture();
    let target = task(&f, "Target", None);
    let mut file = OwnerFile {
        kind: "task".into(),
        workflow: "coding-task".into(),
        title: "Count links".into(),
        criterion: "Check limits".into(),
        fields: None,
        links: Some(json!(vec![
            json!({"type":"depends_on","target":target});
            30
        ])),
        domains: None,
        key: key("thirty-links"),
    };
    f.engine.file_task_with_canon(&file, &[], "").unwrap();
    file.links
        .as_mut()
        .unwrap()
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"depends_on","target":target}));
    file.key = key("thirty-one-links");
    let refused = f.engine.file_task_with_canon(&file, &[], "").unwrap_err();
    assert_eq!(code_of(refused), "too_large");
    assert_eq!(record_count(&f), 2);
}

#[tokio::test]
async fn role_tag_writes_return_http_forbidden() {
    let f = fixture();
    let session = join(&f);
    let addr = serve(f).await;
    let client = reqwest::Client::new();
    for (tool, body) in [
        (
            "propose_document",
            json!({
                "session_id":session, "kind":"vision", "fields":{"tags":null},
            }),
        ),
        (
            "file_record",
            json!({
                "session_id":session, "kind":"task", "links":[{"new":{"fields":{"tags":[]}}}],
            }),
        ),
    ] {
        let response = client
            .post(format!("http://{addr}/v1/call/{tool}"))
            .bearer_auth("b-tok")
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = response.status();
        let reply: Value = response.json().await.unwrap();
        assert_eq!(status, 403, "{tool}: {reply}");
        let error = reply.json_field("error");
        assert_eq!(error.json_field("code"), "tags_owner_only");
        assert_eq!(
            error.json_field("next"),
            "Leave tags unset so the owner can manage them."
        );
    }
}

#[test]
fn sanitized_tag_key_is_refused_for_a_role() {
    let f = fixture();
    let denied = f.engine.propose_document(
        Some("sess"),
        "decision",
        "body",
        &json!({"ta\u{0000}gs": ["offline"]}),
        None,
        false,
        &key("dirty-tag-key"),
    );
    assert_eq!(code_of(denied.unwrap_err()), "tags_owner_only");
}

#[test]
fn historical_grouped_result_without_hash_replays() {
    let f = fixture();
    f.store
        .append_event(&Event {
            seq: 0,
            at: "2020-01-01T00:00:00Z".into(),
            project: "default".into(),
            record_id: None,
            step_id: None,
            session_id: None,
            kind: "file".into(),
            idempotency_key: Some("legacy-grouped".into()),
            result_json: Some(
                r#"{"record_id":"default#legacy","created":["default#child"]}"#.into(),
            ),
        })
        .unwrap();
    let replay = f
        .engine
        .file_task_with_canon(
            &OwnerFile {
                kind: "task".into(),
                workflow: "coding-task".into(),
                title: "Replay".into(),
                criterion: "[test] replay".into(),
                fields: None,
                links: Some(json!([{"type":"related_to","new":{"title":"Other"}}])),
                domains: None,
                key: "legacy-grouped".into(),
            },
            &[],
            "",
        )
        .unwrap();
    assert_eq!(
        replay.json_field("record_id").as_str(),
        Some("default#legacy")
    );
    assert_eq!(replay.json_field("created").as_array().unwrap().len(), 1);
    assert_eq!(record_count(&f), 0);
}

fn vision_fields() -> Value {
    json!({
        "statement": "A board people trust.",
        "principles": ["plain"],
        "non_goals": ["none"]
    })
}

fn product_engine() -> (Engine, Arc<SqliteStore>, String, String) {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(NOW));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let domain = board.domains.default_domain.clone();
    let shared: hboard_core::engine::clock::SharedClock = Arc::<FakeClock>::clone(&clock);
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(&store),
        shared,
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    );
    for (id, role, token) in [
        ("strategist", "strategist", "s-tok"),
        ("critic-gpt", "critic", "c-gpt"),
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
            .set_agent_domains(id, std::slice::from_ref(&domain))
            .unwrap();
    }
    let strategist = engine
        .join(
            "s-tok",
            "t",
            "claude-sonnet",
            None,
            "design",
            "strategist",
            &key("j-s"),
        )
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    let critic = engine
        .join("c-gpt", "t", "gpt-5", None, "design", "critic", &key("j-c"))
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    (engine, store, strategist, critic)
}

fn approve_pending(engine: &Engine, store: &SqliteStore, record_id: &str, stamp: &str) {
    let approvals = store.list_pending_approvals("default").unwrap();
    let approval = approvals
        .iter()
        .find(|item| {
            store
                .get_step(&item.step_id)
                .is_ok_and(|step| step.record_id == record_id)
        })
        .unwrap();
    engine
        .decide_approval(&approval.id, "approve", None, &key(stamp))
        .unwrap();
}

fn review_and_open_gate(engine: &Engine, critic: &str, record_id: &str) {
    let claimed = engine
        .claim_next(critic, Some(record_id), &key("critic-claim"))
        .unwrap();
    let step_id = claimed.json_field("step_id").as_str().unwrap().to_string();
    engine
        .verify(
            critic,
            &step_id,
            "accept",
            Some("ok"),
            None,
            None,
            &key("critic-verify"),
        )
        .unwrap();
}

#[test]
fn reciprocal_product_links_are_refused_at_approval() {
    let (engine, store, strategist, critic) = product_engine();
    let mut ids = Vec::new();
    for name in ["a", "b"] {
        let created = engine
            .propose_document(
                None,
                "vision",
                "Vision",
                &vision_fields(),
                None,
                true,
                &key(name),
            )
            .unwrap();
        let id = created
            .json_field("record_id")
            .as_str()
            .unwrap()
            .to_string();
        review_and_open_gate(&engine, &critic, &id);
        approve_pending(&engine, store.as_ref(), &id, name);
        ids.push(id);
    }
    for (index, id) in ids.iter().enumerate() {
        let other = ids.get(1 - index).expect("two ids");
        let proposed = engine
            .propose_document(
                Some(&strategist),
                "vision",
                "Vision",
                &vision_fields(),
                Some(id),
                false,
                &key("revise"),
            )
            .unwrap();
        let step_id = proposed.json_field("step_id").as_str().unwrap().to_string();
        engine
            .claim_next(&strategist, Some(id), &key("claim-revise"))
            .unwrap();
        let mut fields = vision_fields();
        fields.as_object_mut().unwrap().insert(
            "links".into(),
            json!([{"type":"related_to","target": other}]),
        );
        engine
            .submit(
                &strategist,
                &step_id,
                "abc123",
                &json!({"body":"Vision","fields": fields}).to_string(),
                &key("submit-revise"),
            )
            .unwrap();
        review_and_open_gate(&engine, &critic, id);
    }
    let first_id = ids.first().unwrap().clone();
    let second_id = ids.get(1).expect("second id").clone();
    approve_pending(&engine, store.as_ref(), &first_id, "approve-a");
    let second = engine.decide_approval(
        &store
            .list_pending_approvals("default")
            .unwrap()
            .iter()
            .find(|item| {
                store
                    .get_step(&item.step_id)
                    .is_ok_and(|step| step.record_id == second_id)
            })
            .unwrap()
            .id,
        "approve",
        None,
        &key("approve-b"),
    );
    assert_eq!(code_of(second.unwrap_err()), "duplicate_link");
    let published = store.get_record(&second_id).unwrap();
    assert!(
        !published.links_json.contains(&first_id),
        "{}",
        published.links_json
    );
}

#[tokio::test]
async fn board_record_detail_and_tags_are_scoped_to_the_project() {
    let f = fixture();
    let local = task(&f, "Local", None);
    let mut foreign = f.store.get_record(&local).unwrap();
    foreign.project = "foreign".into();
    foreign.id = "foreign#record".into();
    foreign.fields_json = json!({"title":"Other project", "tags":["foreign-tag"]}).to_string();
    f.store.create_record(&foreign).unwrap();
    let addr = serve(f).await;
    let client = reqwest::Client::new();
    let get = |path| {
        client
            .get(format!("http://{addr}{path}"))
            .header("Cookie", "hboard_ui=secret")
    };
    let board: Value = get("/v1/board").send().await.unwrap().json().await.unwrap();
    let records = board.json_field("records").as_array().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(
        records.first().unwrap().json_field("id").as_str(),
        Some(local.as_str())
    );
    let detail = get("/v1/records/foreign%23record").send().await.unwrap();
    assert_eq!(detail.status(), 404);
    let tags: Value = get("/v1/tags").send().await.unwrap().json().await.unwrap();
    assert_eq!(tags.json_field("tags"), &json!([]));
}
