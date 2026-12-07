#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! PL-20 through PL-25: project-management kinds, links, guards, workflows, and reads.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::guards::{self, GuardCtx};
use hboard_core::engine::machine::{Engine, EngineConfig, EngineError};
use hboard_core::engine::pm::{self, OwnerFile, RecordChange};
use hboard_core::store::content::{content_digest, ContentStore, Revision};
use hboard_core::store::{Agent, Record, Step, Store, StoreError};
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

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn examples() -> std::path::PathBuf {
    repo_root().join("examples/hboard")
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
        ("m-lap", "roadmapper", "m-tok"),
        ("rel-lap", "releaser", "rel-tok"),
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

fn join(f: &F, token: &str, model: &str, role: &str, team: &str) -> String {
    f.engine
        .join(token, "t", model, None, team, role, &key("join"))
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

fn owner_file(
    f: &F,
    kind: &str,
    workflow: &str,
    title: &str,
    criterion: &str,
) -> Result<Value, EngineError> {
    f.engine.file_owner_proposal(&OwnerFile {
        kind: kind.into(),
        workflow: workflow.into(),
        title: title.into(),
        criterion: criterion.into(),
        fields: None,
        links: None,
        domains: None,
        key: key("file"),
    })
}

fn owner_file_full(
    f: &F,
    kind: &str,
    workflow: &str,
    title: &str,
    criterion: &str,
    fields: Option<Value>,
    links: Option<Value>,
) -> Result<Value, EngineError> {
    f.engine.file_owner_proposal(&OwnerFile {
        kind: kind.into(),
        workflow: workflow.into(),
        title: title.into(),
        criterion: criterion.into(),
        fields,
        links,
        domains: None,
        key: key("file"),
    })
}

fn record_id_of(result: &Value) -> String {
    result.json_field("record_id").as_str().unwrap().to_string()
}

fn file_task(f: &F) -> (String, String) {
    let filed = f
        .engine
        .file_record(
            "task",
            "coding-task",
            "Task",
            "[test] x",
            &[],
            "",
            &key("task"),
        )
        .unwrap();
    (
        record_id_of(&filed),
        filed.json_field("step_id").as_str().unwrap().to_string(),
    )
}

#[test]
fn file_without_citations_or_source_has_no_links() {
    let f = fixture();
    let (id, _) = file_task(&f);
    let record = f.store.get_record(&id).unwrap();
    assert_eq!(record.links_json, "[]");
    let fields: Value = serde_json::from_str(&record.fields_json).unwrap();
    assert_eq!(fields.json_field("cited"), &json!([]));
}

fn finish_task(f: &F) -> String {
    let (id, step) = file_task(f);
    let builder = join(f, "b-tok", "claude-sonnet", "builder", "implementation");
    f.engine
        .claim_next(&builder, Some(&id), &key("claim"))
        .unwrap();
    f.engine
        .submit(&builder, &step, "abc123", EV_OK, &key("submit"))
        .unwrap();
    let reviewer = join(f, "r-tok", "gpt-5", "reviewer", "implementation");
    f.engine
        .verify(
            &reviewer,
            &step,
            "accept",
            Some("ok"),
            None,
            None,
            &key("verify"),
        )
        .unwrap();
    assert_eq!(
        f.store.get_record(&id).unwrap().status,
        "done",
        "the reviewer accept finishes the task"
    );
    id
}

fn claim(f: &F, session: &str, record: &str) -> String {
    f.engine
        .claim_next(session, Some(record), &key("claim"))
        .unwrap()
        .json_field("step_id")
        .as_str()
        .unwrap()
        .to_string()
}

fn accept_challenger(f: &F, record: &str) {
    let session = join(f, "c-tok", "gpt-5", "challenger", "planning");
    let steps = f.store.list_steps_for_record(record).unwrap();
    let step = steps
        .iter()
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

fn approve_pending(f: &F) {
    let pending = f.store.list_pending_approvals("default").unwrap();
    assert_eq!(pending.len(), 1, "one open gate");
    let approval = pending.first().expect("one open gate");
    f.engine
        .decide_approval(&approval.id, "approve", None, &key("decide"))
        .unwrap();
}

fn put(store: &SqliteStore, rec: &Record) {
    store.create_record(rec).unwrap();
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "callers hand over json values that exist only to build this record"
)]
fn rec(id: &str, kind: &str, status: &str, fields: Value, links: Value) -> Record {
    Record {
        id: id.into(),
        project: "default".into(),
        kind: kind.into(),
        status: status.into(),
        fields_json: fields.to_string(),
        links_json: links.to_string(),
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

fn guard_code(store: &SqliteStore, name: &str, record: Option<&Record>) -> Option<String> {
    let ctx = GuardCtx {
        record,
        ..GuardCtx::empty(store, "default")
    };
    guards::evaluate(name, &ctx)
        .err()
        .map(|failure| failure.code)
}

fn copy_dir(src: &std::path::Path, dst: &std::path::Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let to = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), &to).unwrap();
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "each kind has one valid revision and the refusal codes that belong to it"
)]
fn kinds_accept_valid_revisions_and_refuse_bad_fields() {
    let epic = pm::fields_for_file("epic", "Ship", "Users can file");
    pm::validate_fields("epic", &epic).unwrap();
    let mut bad = epic.clone();
    bad.as_object_mut()
        .expect("epic fields")
        .insert("size".into(), json!("XL"));
    assert_eq!(
        pm::validate_fields("epic", &bad).unwrap_err().code,
        "pm_field_enum"
    );
    bad = epic;
    bad.as_object_mut().unwrap().remove("acceptance");
    assert_eq!(
        pm::validate_fields("epic", &bad).unwrap_err().code,
        "pm_field_missing"
    );

    let release = pm::fields_for_file("release", "1.2.0", "2026-12-31");
    pm::validate_fields("release", &release).unwrap();
    assert_eq!(
        pm::validate_fields("release", &pm::fields_for_file("release", "1.2.0", "soon"))
            .unwrap_err()
            .code,
        "pm_field_type"
    );
    let mut frozen = release;
    frozen
        .as_object_mut()
        .expect("release fields")
        .insert("state".into(), json!("frozen"));
    assert_eq!(
        pm::validate_fields("release", &frozen).unwrap_err().code,
        "pm_field_enum"
    );
    frozen
        .as_object_mut()
        .expect("release fields")
        .insert("state".into(), json!("released"));
    assert_eq!(
        pm::validate_fields("release", &frozen).unwrap_err().code,
        "pm_field_enum"
    );

    pm::validate_fields(
        "milestone",
        &pm::fields_for_file("milestone", "note", "2026-04-01"),
    )
    .unwrap();
    assert_eq!(
        pm::validate_fields("milestone", &json!({"owner_note": ""}))
            .unwrap_err()
            .code,
        "pm_field_missing"
    );
    pm::validate_fields("risk", &pm::fields_for_file("risk", "src", "mitigate")).unwrap();
    assert_eq!(
        pm::validate_fields(
            "risk",
            &json!({"likelihood": "", "impact": "M", "mitigation": "m"})
        )
        .unwrap_err()
        .code,
        "pm_field_missing"
    );
    pm::validate_fields("idea", &pm::fields_for_file("idea", "standup", "pitch")).unwrap();
    assert_eq!(
        pm::validate_fields("idea", &json!({"pitch": "", "source": "x"}))
            .unwrap_err()
            .code,
        "pm_field_missing"
    );
    let phase = pm::fields_for_file("phase", "Now", "exit");
    assert_eq!(pm::normalize_kind("phase"), "roadmap_phase");
    pm::validate_fields("roadmap_phase", &phase).unwrap();
    assert_eq!(
        pm::validate_fields(
            "roadmap_phase",
            &json!({"horizon": "someday", "goal": "g", "exit_criteria": "e", "order": 1})
        )
        .unwrap_err()
        .code,
        "pm_field_enum"
    );

    let f = fixture();
    let filed = owner_file(&f, "phase", "roadmap-change", "Now", "exit").unwrap();
    let id = record_id_of(&filed);
    assert_eq!(f.store.get_record(&id).unwrap().kind, "roadmap_phase");
    assert_eq!(
        code_of(owner_file(&f, "release", "release-run", "1.0.0", "soon").unwrap_err()),
        "pm_field_type"
    );
    assert_eq!(
        code_of(
            owner_file_full(
                &f,
                "release",
                "release-run",
                "1.0.0",
                "2026-12-31",
                Some(json!({"state": "frozen"})),
                None,
            )
            .unwrap_err()
        ),
        "pm_field_enum"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "each link refusal and each accepted pair is one scenario"
)]
fn links_refuse_each_violation_and_keep_legacy_phase_ids() {
    let store = SqliteStore::in_memory().unwrap();
    put(
        &store,
        &rec("phase-1", "roadmap_phase", "open", json!({}), json!([])),
    );
    put(
        &store,
        &rec("epic-1", "epic", "approved", json!({}), json!([])),
    );
    put(
        &store,
        &rec("rel-1", "release", "open", json!({}), json!([])),
    );
    put(&store, &rec("task-1", "task", "open", json!({}), json!([])));
    put(
        &store,
        &rec("dec-1", "decision", "open", json!({}), json!([])),
    );

    let refuse = |kind: &str, links: Value, expect: &str| {
        let text = links.to_string();
        let parsed = pm::parse_links(&text);
        let result = pm::validate_links(&store, kind, &parsed);
        assert_eq!(
            result.unwrap_err().code,
            expect,
            "{kind} text={text} parsed={parsed:?}"
        );
    };
    refuse("epic", json!(["phase-1"]), "unknown_link_type");
    refuse(
        "epic",
        json!([{"type": "blocks", "target": "epic-1"}]),
        "unknown_link_type",
    );
    refuse(
        "epic",
        json!([{"type": "part_of", "target": "missing"}]),
        "link_target_missing",
    );
    refuse(
        "epic",
        json!([{"type": "ships_in", "target": "rel-1"}]),
        "link_kind_mismatch",
    );
    refuse(
        "epic",
        json!([{"type": "part_of", "target": "task-1"}]),
        "link_kind_mismatch",
    );
    refuse(
        "release",
        json!([{"type": "targets", "target": "epic-1"}]),
        "link_kind_mismatch",
    );
    pm::validate_links(
        &store,
        "epic",
        &pm::parse_links(&json!([{"type": "part_of", "target": "phase-1"}]).to_string()),
    )
    .unwrap();
    pm::validate_links(
        &store,
        "epic",
        &pm::parse_links(&json!([{"type": "targets", "target": "rel-1"}]).to_string()),
    )
    .unwrap();
    pm::validate_links(
        &store,
        "task",
        &pm::parse_links(&json!([{"type": "ships_in", "target": "rel-1"}]).to_string()),
    )
    .unwrap();
    pm::validate_links(
        &store,
        "decision",
        &pm::parse_links(&json!([{"type": "informs", "target": "epic-1"}]).to_string()),
    )
    .unwrap();
    pm::validate_links(
        &store,
        "roadmap_phase",
        &pm::parse_links(r#"["legacy-bare"]"#),
    )
    .unwrap();
    pm::validate_links(&store, "task", &pm::parse_links(r#"["legacy-bare"]"#)).unwrap();

    let f = fixture();
    let phase = record_id_of(&owner_file(&f, "phase", "roadmap-change", "Now", "exit").unwrap());
    assert_eq!(
        code_of(
            owner_file_full(
                &f,
                "epic",
                "roadmap-change",
                "Goal",
                "Accepted",
                None,
                Some(json!([{"type": "blocks", "target": &phase}])),
            )
            .unwrap_err()
        ),
        "unknown_link_type"
    );
    assert_eq!(
        code_of(
            owner_file_full(
                &f,
                "epic",
                "roadmap-change",
                "Goal",
                "Accepted",
                None,
                Some(json!([{"type": "part_of", "target": "missing"}])),
            )
            .unwrap_err()
        ),
        "link_target_missing"
    );
    let epic = record_id_of(
        &owner_file_full(
            &f,
            "epic",
            "roadmap-change",
            "Goal",
            "Accepted",
            None,
            Some(json!([{"type": "part_of", "target": phase}])),
        )
        .unwrap(),
    );
    assert!(f
        .store
        .get_record(&epic)
        .unwrap()
        .links_json
        .contains("part_of"));
    let legacy = f
        .engine
        .file_record(
            "roadmap_phase",
            "roadmap-planning",
            "Legacy",
            "criterion",
            &[],
            "bare-source",
            &key("legacy"),
        )
        .unwrap();
    assert_eq!(
        f.store
            .get_record(&record_id_of(&legacy))
            .unwrap()
            .links_json,
        json!(["bare-source"]).to_string()
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "each guard refuses and then accepts in one store"
)]
fn guards_refuse_and_accept() {
    let store = SqliteStore::in_memory().unwrap();
    assert!(guard_code(&store, guards::LINKS_RESOLVE, None).is_none());
    assert!(guard_code(&store, guards::NO_DEPENDENCY_CYCLE, None).is_none());
    assert!(guard_code(&store, guards::DATES_ORDERED, None).is_none());
    assert_eq!(
        guard_code(&store, guards::EPIC_HAS_ACCEPTANCE, None).as_deref(),
        Some("epic_acceptance_missing")
    );
    assert_eq!(
        guard_code(&store, guards::RELEASE_CONTENT_DONE, None).as_deref(),
        Some("release_content_not_done")
    );

    let phase = rec(
        "p",
        "roadmap_phase",
        "open",
        json!({"horizon": "now", "goal": "g", "exit_criteria": "e", "order": 0}),
        json!([]),
    );
    put(&store, &phase);
    let epic_ok = rec(
        "e",
        "epic",
        "open",
        json!({"goal": "g", "scope_in": "in", "scope_out": "", "acceptance": "yes", "size": "M", "phase": ""}),
        json!([{"type": "part_of", "target": "p"}]),
    );
    assert!(guard_code(&store, guards::LINKS_RESOLVE, Some(&epic_ok)).is_none());
    assert!(guard_code(&store, guards::EPIC_HAS_ACCEPTANCE, Some(&epic_ok)).is_none());
    let mut epic_bad = epic_ok;
    epic_bad.links_json = json!([{"type": "part_of", "target": "missing"}]).to_string();
    assert_eq!(
        guard_code(&store, guards::LINKS_RESOLVE, Some(&epic_bad)).as_deref(),
        Some("link_target_missing")
    );
    epic_bad.fields_json = json!({"acceptance": ""}).to_string();
    assert_eq!(
        guard_code(&store, guards::EPIC_HAS_ACCEPTANCE, Some(&epic_bad)).as_deref(),
        Some("epic_acceptance_missing")
    );
    let task = rec("t", "task", "open", json!({}), json!([]));
    assert!(guard_code(&store, guards::EPIC_HAS_ACCEPTANCE, Some(&task)).is_none());
    assert!(guard_code(&store, guards::RELEASE_CONTENT_DONE, Some(&task)).is_none());

    let early = rec(
        "early",
        "release",
        "open",
        json!({"version": "0.1", "target_date": "2026-01-02", "state": "planned", "notes_ref": "", "checklist_ref": ""}),
        json!([{"type": "depends_on", "target": "late"}]),
    );
    let late = rec(
        "late",
        "milestone",
        "open",
        json!({"date_or_condition": "2026-01-03", "owner_note": "n"}),
        json!([]),
    );
    put(&store, &late);
    assert_eq!(
        guard_code(&store, guards::DATES_ORDERED, Some(&early)).as_deref(),
        Some("dates_unordered")
    );
    let mut later = early;
    later.fields_json = json!({"version": "0.2", "target_date": "2026-01-04", "state": "planned", "notes_ref": "", "checklist_ref": ""}).to_string();
    assert!(guard_code(&store, guards::DATES_ORDERED, Some(&later)).is_none());

    let release = rec(
        "rel",
        "release",
        "open",
        json!({"target_date": "2026-06-01"}),
        json!([]),
    );
    put(&store, &release);
    assert_eq!(
        guard_code(&store, guards::RELEASE_CONTENT_DONE, Some(&release)).as_deref(),
        Some("release_content_not_done")
    );
    let open_task = rec(
        "open-task",
        "task",
        "open",
        json!({}),
        json!([{"type": "ships_in", "target": "rel"}]),
    );
    put(&store, &open_task);
    assert_eq!(
        guard_code(&store, guards::RELEASE_CONTENT_DONE, Some(&release)).as_deref(),
        Some("release_content_not_done")
    );
    let mut done_task = open_task;
    done_task.id = "done-task".into();
    done_task.status = "done".into();
    put(&store, &done_task);
    store
        .create_step(&Step {
            id: "step-done".into(),
            run_id: "run-done".into(),
            record_id: "done-task".into(),
            flow_index: 0,
            name: "builder.implement".into(),
            role: "builder".into(),
            team: "implementation".into(),
            state: "accepted".into(),
            attempt: 0,
            max_attempts: 3,
            lease_owner: None,
            lease_expires_at: None,
            last_activity_at: None,
            next_run_at: None,
            commit_sha: Some("abc".into()),
            payload_json: None,
        })
        .unwrap();
    assert_eq!(
        guard_code(&store, guards::RELEASE_CONTENT_DONE, Some(&release)).as_deref(),
        Some("release_content_not_done"),
        "an unfinished ships_in task still blocks the release"
    );
    let mut parked = store.get_record("open-task").unwrap();
    parked.links_json = "[]".into();
    store.update_record(&parked).unwrap();
    assert!(guard_code(&store, guards::RELEASE_CONTENT_DONE, Some(&release)).is_none());
}

#[test]
fn dependency_cycles_cover_a_diamond_and_a_10000_node_chain() {
    let mut chain = Vec::with_capacity(10_000);
    for index in 0..10_000 {
        chain.push((format!("n{index}"), format!("n{}", index + 1)));
    }
    assert!(!pm::has_dependency_cycle(&chain));
    chain.push(("n10000".to_string(), "n0".to_string()));
    assert!(pm::has_dependency_cycle(&chain));
    let diamond = [("a", "b"), ("a", "c"), ("b", "d"), ("c", "d")];
    assert!(!pm::has_dependency_cycle(&diamond));
    let mut cycled = diamond.to_vec();
    cycled.push(("d", "a"));
    assert!(pm::has_dependency_cycle(&cycled));

    let store = SqliteStore::in_memory().unwrap();
    for index in 0..=10_000 {
        let links = if index < 10_000 {
            json!([{"type": "depends_on", "target": format!("n{}", index + 1)}])
        } else {
            json!([])
        };
        put(
            &store,
            &rec(
                &format!("n{index}"),
                "idea",
                "open",
                json!({"pitch": "p", "source": "s"}),
                links,
            ),
        );
    }
    let head = store.get_record("n0").unwrap();
    assert!(guard_code(&store, guards::NO_DEPENDENCY_CYCLE, Some(&head)).is_none());
    let mut tail = store.get_record("n10000").unwrap();
    tail.links_json = json!([{"type": "depends_on", "target": "n0"}]).to_string();
    store.update_record(&tail).unwrap();
    assert_eq!(
        guard_code(&store, guards::NO_DEPENDENCY_CYCLE, Some(&head)).as_deref(),
        Some("dependency_cycle")
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "roadmapper and releaser each walk draft, check, and a family refusal"
)]
fn pm_roles_keep_independence_for_roadmapper_and_releaser() {
    let mut board = BoardConfig::load(&examples()).unwrap();
    board.domains = hboard_core::config::domains::DomainsFile::default();
    let roadmapper = board
        .roles
        .roles
        .get("roadmapper")
        .expect("roadmapper role");
    let releaser = board.roles.roles.get("releaser").expect("releaser role");
    let challenger = board
        .roles
        .roles
        .get("challenger")
        .expect("challenger role");
    assert_eq!(challenger.independent_of.as_deref(), Some("roadmapper"));
    let road_tools = hboard::board_tools_for(roadmapper);
    let release_tools = hboard::board_tools_for(releaser);
    let challenge_tools = hboard::board_tools_for(challenger);
    for tools in [&road_tools, &release_tools] {
        assert!(tools.iter().any(|tool| tool == "submit"));
        assert!(!tools.iter().any(|tool| tool == "verify"));
    }
    assert!(challenge_tools.iter().any(|tool| tool == "verify"));
    assert!(challenge_tools.iter().any(|tool| tool == "submit"));

    let f = fixture();
    let epic = f
        .engine
        .file_record(
            "epic",
            "roadmap-change",
            "Goal",
            "Accepted when filed",
            &[],
            "",
            &key("epic"),
        )
        .unwrap();
    let epic_id = record_id_of(&epic);
    let draft = epic.json_field("step_id").as_str().unwrap().to_string();
    let reviewer = join(&f, "r-tok", "gpt-5", "reviewer", "implementation");
    assert!(f
        .engine
        .claim_next(&reviewer, Some(&epic_id), &key("claim"))
        .unwrap()
        .json_field("step_id")
        .is_null());
    assert_eq!(
        code_of(
            f.engine
                .submit(&reviewer, &draft, "abc", "{}", &key("submit"))
                .unwrap_err()
        ),
        "not_holder"
    );

    let mapper = join(&f, "m-tok", "claude-sonnet", "roadmapper", "planning");
    f.engine
        .claim_next(&mapper, Some(&epic_id), &key("claim"))
        .unwrap();
    f.engine
        .submit(&mapper, &draft, "abc123", "{}", &key("submit"))
        .unwrap();
    let check = claim(&f, &mapper, &epic_id);
    let submitted = f
        .engine
        .submit(&mapper, &check, "abc123", "{}", &key("submit"))
        .unwrap();
    assert_eq!(submitted.json_field("state"), "verifying");

    let same = join(&f, "c-tok", "claude-opus", "challenger", "planning");
    assert_eq!(
        code_of(
            f.engine
                .verify(
                    &same,
                    &check,
                    "accept",
                    Some("no"),
                    None,
                    None,
                    &key("verify")
                )
                .unwrap_err()
        ),
        "same_family"
    );
    assert_eq!(
        code_of(
            f.engine
                .verify(
                    &mapper,
                    &check,
                    "accept",
                    Some("no"),
                    None,
                    None,
                    &key("verify")
                )
                .unwrap_err()
        ),
        "self_verify"
    );
    let other_mapper = join(&f, "m-tok", "gpt-5", "roadmapper", "planning");
    assert_eq!(
        code_of(
            f.engine
                .verify(
                    &other_mapper,
                    &check,
                    "accept",
                    Some("no"),
                    None,
                    None,
                    &key("verify")
                )
                .unwrap_err()
        ),
        "wrong_role"
    );
    let other = join(&f, "c-tok", "gpt-5", "challenger", "planning");
    let verdict = f
        .engine
        .verify(
            &other,
            &check,
            "accept",
            Some("ok"),
            None,
            None,
            &key("verify"),
        )
        .unwrap();
    assert_eq!(verdict.json_field("state"), "accepted");

    let f = fixture();
    let task_id = finish_task(&f);
    let release = f
        .engine
        .file_record(
            "release",
            "release-prepare",
            "1.4.0",
            "2026-08-01",
            &[],
            "",
            &key("rel"),
        )
        .unwrap();
    let release_id = record_id_of(&release);
    let mut task = f.store.get_record(&task_id).unwrap();
    task.links_json = json!(["", {"type": "ships_in", "target": release_id}]).to_string();
    f.store.update_record(&task).unwrap();
    let releaser = join(&f, "rel-tok", "claude-sonnet", "releaser", "planning");
    let draft = claim(&f, &releaser, &release_id);
    f.engine
        .submit(&releaser, &draft, "abc123", "{}", &key("submit"))
        .unwrap();
    let check = claim(&f, &releaser, &release_id);
    assert_eq!(
        f.engine
            .submit(&releaser, &check, "abc123", "{}", &key("submit"))
            .unwrap()
            .json_field("state"),
        "verifying"
    );
    let same = join(&f, "c-tok", "claude-opus", "challenger", "planning");
    assert_eq!(
        code_of(
            f.engine
                .verify(
                    &same,
                    &check,
                    "accept",
                    Some("no"),
                    None,
                    None,
                    &key("verify")
                )
                .unwrap_err()
        ),
        "same_family"
    );
    assert_eq!(
        code_of(
            f.engine
                .verify(
                    &releaser,
                    &check,
                    "accept",
                    Some("no"),
                    None,
                    None,
                    &key("verify")
                )
                .unwrap_err()
        ),
        "self_verify"
    );
    let other_releaser = join(&f, "rel-tok", "gpt-5", "releaser", "planning");
    assert_eq!(
        code_of(
            f.engine
                .verify(
                    &other_releaser,
                    &check,
                    "accept",
                    Some("no"),
                    None,
                    None,
                    &key("verify")
                )
                .unwrap_err()
        ),
        "wrong_role"
    );
}

#[test]
fn release_prepare_refuses_unfinished_work_and_release_run_files() {
    let f = fixture();
    assert_eq!(
        code_of(owner_file(&f, "release", "release-prepare", "1.0.0", "2026-12-01").unwrap_err()),
        "release_content_not_done"
    );
    assert!(f
        .store
        .list_records(&hboard_core::store::RecordFilter::default())
        .unwrap()
        .iter()
        .all(|rec| rec.kind != "release"));

    let task_id = finish_task(&f);
    let open = f
        .engine
        .file_record(
            "release",
            "release-prepare",
            "1.1.0",
            "2026-09-01",
            &[],
            "",
            &key("rel"),
        )
        .unwrap();
    let open_id = record_id_of(&open);
    let mut task = f.store.get_record(&task_id).unwrap();
    task.links_json = json!([{"type": "ships_in", "target": open_id}]).to_string();
    task.status = "open".into();
    f.store.update_record(&task).unwrap();
    let releaser = join(&f, "rel-tok", "gpt-5", "releaser", "planning");
    let draft = claim(&f, &releaser, &open_id);
    f.engine
        .submit(&releaser, &draft, "abc123", "{}", &key("submit"))
        .unwrap();
    let check = claim(&f, &releaser, &open_id);
    assert_eq!(
        code_of(
            f.engine
                .submit(&releaser, &check, "abc123", "{}", &key("submit"))
                .unwrap_err()
        ),
        "release_content_not_done"
    );

    let filed = owner_file(&f, "release", "release-run", "1.2.0", "2026-12-15").unwrap();
    let id = record_id_of(&filed);
    let stored = f.store.get_record(&id).unwrap();
    assert_eq!(stored.kind, "release");
    assert!(stored.fields_json.contains("planned"));
    approve_pending(&f);
    let approved = f.store.get_record(&id).unwrap();
    assert_eq!(approved.status, "approved");
    assert!(approved.fields_json.contains("released"));
    let pointer = f.store.current_content(&id).unwrap().unwrap();
    assert_eq!(pointer.content_adapter, "sqlite");
}

#[test]
fn owner_proposal_leaves_the_approved_revision_unchanged_while_pending() {
    let f = fixture();
    let epic_id =
        record_id_of(&owner_file(&f, "epic", "roadmap-change", "First goal", "Accepted").unwrap());
    assert!(f.store.current_content(&epic_id).unwrap().is_none());
    accept_challenger(&f, &epic_id);
    approve_pending(&f);
    let before = f.store.current_content(&epic_id).unwrap().unwrap();
    assert!(f.store.content_pointer_verifies(&epic_id).unwrap());

    f.engine
        .propose_record_change(&RecordChange {
            record_id: epic_id.clone(),
            workflow: "roadmap-change".into(),
            title: "Second goal".into(),
            criterion: "Accepted".into(),
            fields: Some(json!({
                "goal": "Second goal",
                "scope_in": "Second goal",
                "scope_out": "",
                "acceptance": "Accepted",
                "size": "L",
                "phase": ""
            })),
            links: Some(json!([])),
            restore_revision: None,
            key: key("propose"),
        })
        .unwrap();
    let during = f.store.current_content(&epic_id).unwrap().unwrap();
    assert_eq!(during.current_revision, before.current_revision);
    assert_eq!(during.current_digest, before.current_digest);
    assert_eq!(
        code_of(
            f.engine
                .propose_record_change(&RecordChange {
                    record_id: epic_id.clone(),
                    workflow: "roadmap-change".into(),
                    title: "Third".into(),
                    criterion: "Accepted".into(),
                    fields: None,
                    links: None,
                    restore_revision: None,
                    key: key("propose"),
                })
                .unwrap_err()
        ),
        "proposal_pending"
    );
    accept_challenger(&f, &epic_id);
    approve_pending(&f);
    let after = f.store.current_content(&epic_id).unwrap().unwrap();
    assert_ne!(after.current_revision, before.current_revision);

    f.engine
        .propose_record_change(&RecordChange {
            record_id: epic_id.clone(),
            workflow: "roadmap-change".into(),
            title: String::new(),
            criterion: String::new(),
            fields: None,
            links: None,
            restore_revision: Some(before.current_revision.clone()),
            key: key("restore"),
        })
        .unwrap();
    let restoring = f.store.current_content(&epic_id).unwrap().unwrap();
    assert_eq!(restoring.current_revision, after.current_revision);
    accept_challenger(&f, &epic_id);
    approve_pending(&f);
    let restored = f.store.current_content(&epic_id).unwrap().unwrap();
    assert_eq!(restored.current_revision, before.current_revision);
    assert_eq!(restored.current_digest, before.current_digest);
}

#[test]
fn approved_revision_bytes_are_immutable() {
    let store = SqliteStore::in_memory().unwrap();
    let fields = json!({"goal": "First"});
    let mut revision = Revision {
        doc_id: "doc".into(),
        revision_id: "rev-1".into(),
        digest: content_digest("First", &fields),
        kind: "epic".into(),
        body: "First".into(),
        fields,
        links: json!([]),
        author: "owner".into(),
        created_at: "t".into(),
    };
    store.put_revision(&revision).unwrap();
    store.put_revision(&revision).unwrap();
    revision.body = "Second".into();
    revision.digest = content_digest("Second", &revision.fields);
    let err = store.put_revision(&revision).unwrap_err();
    assert!(
        matches!(err, StoreError::Conflict(message) if message == "content_revision_immutable")
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "filing, approval, decomposition, and the done evaluation share one epic"
)]
fn epic_is_done_only_by_its_tasks_and_decomposition_files_them() {
    let f = fixture();
    assert_eq!(
        code_of(
            owner_file_full(
                &f,
                "epic",
                "roadmap-change",
                "No",
                "No",
                Some(json!({"status": "done"})),
                None,
            )
            .unwrap_err()
        ),
        "epic_done_by_guard"
    );
    let epic_id = record_id_of(
        &owner_file_full(
            &f,
            "epic",
            "roadmap-change",
            "Decompose",
            "Tasks exist",
            Some(json!({
                "brief": {"tasks": [{"title": "Write the handler", "criterion": "[test] x"}]}
            })),
            None,
        )
        .unwrap(),
    );
    assert_eq!(
        code_of(
            f.engine
                .file_record(
                    "task",
                    "coding-task",
                    "Too soon",
                    "[test] x",
                    &[],
                    &epic_id,
                    &key("early")
                )
                .unwrap_err()
        ),
        "epic_not_approved"
    );
    assert_eq!(
        code_of(
            f.engine
                .propose_record_change(&RecordChange {
                    record_id: epic_id.clone(),
                    workflow: "roadmap-change".into(),
                    title: "Decompose".into(),
                    criterion: "Tasks exist".into(),
                    fields: Some(json!({"status": "done"})),
                    links: None,
                    restore_revision: None,
                    key: key("done"),
                })
                .unwrap_err()
        ),
        "proposal_pending"
    );
    accept_challenger(&f, &epic_id);
    approve_pending(&f);
    assert_eq!(f.store.get_record(&epic_id).unwrap().status, "approved");
    assert!(!pm::epic_is_done(f.store.as_ref(), &epic_id).unwrap());
    let tasks: Vec<_> = f
        .store
        .list_records(&hboard_core::store::RecordFilter::default())
        .unwrap()
        .into_iter()
        .filter(|rec| rec.kind == "task")
        .collect();
    assert_eq!(tasks.len(), 1, "decomposition files one task");
    let filed = tasks.first().expect("the filed task");
    assert!(filed.links_json.contains("part_of"));
    assert!(filed.links_json.contains(&epic_id));
    let mut marked = f.store.get_record(&epic_id).unwrap();
    marked.status = "done".into();
    f.store.update_record(&marked).unwrap();
    assert!(!pm::epic_is_done(f.store.as_ref(), &epic_id).unwrap());

    let task_id = filed.id.clone();
    let builder = join(&f, "b-tok", "claude-sonnet", "builder", "implementation");
    let step = claim(&f, &builder, &task_id);
    f.engine
        .submit(&builder, &step, "abc123", EV_OK, &key("submit"))
        .unwrap();
    let reviewer = join(&f, "r-tok", "gpt-5", "reviewer", "implementation");
    f.engine
        .verify(
            &reviewer,
            &step,
            "accept",
            Some("ok"),
            None,
            None,
            &key("verify"),
        )
        .unwrap();
    assert!(pm::epic_is_done(f.store.as_ref(), &epic_id).unwrap());
    f.engine
        .propose_record_change(&RecordChange {
            record_id: epic_id,
            workflow: "roadmap-change".into(),
            title: "Decompose".into(),
            criterion: "Tasks exist".into(),
            fields: Some(json!({"done": true})),
            links: Some(json!([])),
            restore_revision: None,
            key: key("done-ok"),
        })
        .unwrap();
}

#[test]
fn adapter_outage_keeps_the_approval_and_publishes_once() {
    let f = fixture();
    let epic_id =
        record_id_of(&owner_file(&f, "epic", "roadmap-change", "Publish", "Accepted").unwrap());
    accept_challenger(&f, &epic_id);
    approve_pending(&f);
    let current = f.store.current_content(&epic_id).unwrap().unwrap();
    assert_eq!(f.store.get_record(&epic_id).unwrap().status, "approved");
    let remote = FailOnce {
        calls: AtomicUsize::new(0),
        published: SqliteStore::in_memory().unwrap(),
    };
    let route = |name: &str| -> Option<&dyn ContentStore> { (name == "sqlite").then_some(&remote) };
    assert_eq!(f.store.sweep_content(NOW, route).unwrap(), 0);
    assert_eq!(f.store.sweep_content(NOW, route).unwrap(), 0);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 1);
    assert_eq!(f.store.sweep_content(NOW + 1, route).unwrap(), 1);
    assert_eq!(f.store.sweep_content(NOW + 2, route).unwrap(), 0);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 2);
    let stored = remote
        .published
        .read_revision(&epic_id, &current.current_revision, &current.current_digest)
        .unwrap();
    assert_eq!(stored.revision_id, current.current_revision);
    assert_eq!(stored.author, "owner");
}

struct FailOnce {
    calls: AtomicUsize,
    published: SqliteStore,
}

impl ContentStore for FailOnce {
    fn put_revision(&self, revision: &Revision) -> Result<(), StoreError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Err(StoreError::Backend("offline".into()));
        }
        self.published.put_revision(revision)
    }
}

#[test]
fn doctor_warns_when_pm_kinds_have_no_drafter() {
    let root = std::env::temp_dir().join(format!("hboard-pl20-doc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    let project = root.join("proj");
    copy_dir(&examples(), &project.join(".hboard"));
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    let daemon_yaml = format!(
        "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
        project.display(),
        project.join("board.db").display()
    );
    std::fs::write(home.join(".hboard/daemon.yaml"), &daemon_yaml).unwrap();
    let clean = hboard::doctor::run_doctor(&home, Some("default"));
    assert!(clean
        .iter()
        .any(|check| check.subject.contains(".hboard validates")));
    assert!(clean
        .iter()
        .all(|check| !check.subject.contains("PM items have no drafter")));

    let bare = root.join("bare");
    copy_dir(&examples(), &bare.join(".hboard"));
    std::fs::remove_file(bare.join(".hboard/domains.yaml")).unwrap();
    for name in [
        "roadmap-change.yaml",
        "release-prepare.yaml",
        "release-run.yaml",
        "release-initial.yaml",
    ] {
        std::fs::remove_file(bare.join(".hboard/workflows").join(name)).unwrap();
    }
    std::fs::write(
        bare.join(".hboard/workflows/pm-note.yaml"),
        "name: pm-note\napplies_to: epic,release,milestone,risk,idea\nflow:\n  - step: planner.draft\n  - gate: human.approve\n",
    )
    .unwrap();
    let path = bare.join(".hboard/roles.yaml");
    let mut contents: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let roles = contents
        .get_mut("roles")
        .and_then(serde_yaml::Value::as_mapping_mut)
        .unwrap();
    for role in ["roadmapper", "releaser", "challenger"] {
        assert!(roles.remove(role).is_some());
    }
    std::fs::write(path, serde_yaml::to_string(&contents).unwrap()).unwrap();
    std::fs::write(
        bare.join(".hboard/teams.yaml"),
        "teams:\n  product: { roles: [planner, reviewer], workflows: [roadmap-planning, spec-change, roadmap-review, pm-note] }\n  implementation: { roles: [builder, reviewer], workflows: [coding-task] }\n",
    )
    .unwrap();
    let bare_home = root.join("bare-home");
    std::fs::create_dir_all(bare_home.join(".hboard")).unwrap();
    let bare_yaml =
        daemon_yaml.replace(&project.display().to_string(), &bare.display().to_string());
    let bare_yaml = bare_yaml.replace(
        &project.join("board.db").display().to_string(),
        &bare.join("board.db").display().to_string(),
    );
    std::fs::write(bare_home.join(".hboard/daemon.yaml"), &bare_yaml).unwrap();
    let warned = hboard::doctor::run_doctor(&bare_home, Some("default"));
    assert!(
        warned
            .iter()
            .any(|check| check.subject.contains("PM items have no drafter")),
        "{warned:?}"
    );
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["daemon", "--check"])
        .env("HOME", &bare_home)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stderr {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(text.lines().last(), Some("ok"));
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "roadmap grouping, pagination, and both release reads share one server"
)]
async fn roadmap_and_releases_reads_follow_the_board() {
    let f = fixture();
    let client = reqwest::Client::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let clock = Arc::new(FakeClock::new(NOW));
    let engine = Arc::new(Engine::new(
        Arc::<SqliteStore>::clone(&f.store),
        Arc::<FakeClock>::clone(&clock),
        EngineConfig {
            board: BoardConfig::load(&examples()).unwrap(),
            project: "default".into(),
            ..EngineConfig::default()
        },
    ));
    let ui_secret = "test-ui-secret".to_string();
    let mut state = ApiState::single(Arc::clone(&engine), clock, ui_secret.clone());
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
    let base = format!("http://{addr}");
    let cookie = format!("hboard_ui={ui_secret}");

    let open = client
        .get(format!("{base}/v1/roadmap"))
        .send()
        .await
        .unwrap();
    assert_eq!(open.status(), reqwest::StatusCode::UNAUTHORIZED);

    let post = |body: Value| {
        let base = base.clone();
        let cookie = cookie.clone();
        let client = client.clone();
        async move {
            client
                .post(format!("{base}/v1/records"))
                .header("Cookie", cookie)
                .header("Origin", &base)
                .json(&body)
                .send()
                .await
                .unwrap()
        }
    };
    let phase: Value = post(json!({
        "kind": "phase",
        "title": "Now",
        "criterion": "exit",
        "workflow": "roadmap-change",
        "fields": {"horizon": "now", "goal": "Now", "exit_criteria": "exit", "order": 1}
    }))
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(phase.json_field("ok"), true);
    let phase_id = phase
        .json_field("result")
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();
    for (title, horizon, order) in [("Next", "next", 2), ("Later", "later", 3)] {
        let extra: Value = post(json!({
            "kind": "phase",
            "title": title,
            "criterion": "exit",
            "workflow": "roadmap-change",
            "fields": {"horizon": horizon, "goal": title, "exit_criteria": "exit", "order": order}
        }))
        .await
        .json()
        .await
        .unwrap();
        assert_eq!(extra.json_field("ok"), true);
    }
    let epic: Value = post(json!({
        "kind": "epic",
        "title": "Grouped",
        "criterion": "Done by tasks",
        "workflow": "roadmap-change",
        "links": [{"type": "part_of", "target": phase_id}]
    }))
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(epic.json_field("ok"), true);
    let refused: Value = post(json!({
        "kind": "release",
        "title": "9.9.9",
        "criterion": "2026-12-01",
        "workflow": "release-prepare"
    }))
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(
        refused.json_field("error").json_field("code"),
        "release_content_not_done"
    );
    let release: Value = post(json!({
        "kind": "release",
        "title": "2.0.0",
        "criterion": "2026-11-01",
        "workflow": "release-run"
    }))
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(release.json_field("ok"), true);
    let release_id = release
        .json_field("result")
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();

    let board: Value = client
        .get(format!("{base}/v1/roadmap?project=default"))
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let now = board.json_field("now").as_array().unwrap();
    assert_eq!(now.len(), 1, "the now phase is present");
    let phase = now.first().expect("now phase");
    let epics = phase.json_field("epics").as_array().unwrap();
    assert_eq!(epics.len(), 1, "the epic sits under now");
    assert_eq!(
        epics.first().expect("epic").json_field("done"),
        false,
        "an open task does not finish the epic"
    );
    assert!(board.get("next_after").is_none());

    let page: Value = client
        .get(format!("{base}/v1/roadmap?limit=1"))
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        page.get("next_after").is_some(),
        "limit=1 over three phases pages forward"
    );
    assert_eq!(
        page.json_field("now").as_array().unwrap().len()
            + page.json_field("next").as_array().unwrap().len()
            + page.json_field("later").as_array().unwrap().len(),
        1
    );

    let list: Value = client
        .get(format!("{base}/v1/releases?project=default"))
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let releases = list.json_field("releases").as_array().unwrap();
    assert_eq!(releases.len(), 1, "release-run filed one release");
    assert_eq!(
        releases.first().expect("release").json_field("state"),
        "planned",
        "release-run leaves state planned until the gate"
    );
    let one: Value = client
        .get(format!(
            "{base}/v1/releases/{}",
            release_id.replace('#', "%23")
        ))
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(one.json_field("release").json_field("version"), "2.0.0");
    assert_eq!(
        one.json_field("release")
            .json_field("checklist")
            .json_field("total"),
        0
    );
}
