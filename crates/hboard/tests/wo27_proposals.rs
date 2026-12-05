#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! WO-27: `pm_diff` on planning approvals and `proposed` on pending documents.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use hboard::api::server::planning_pm_diff;
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::engine::pm::{self, OwnerFile};
use hboard_core::store::content::{content_digest, Revision};
use hboard_core::store::{Agent, Store};
use hboard_sqlite::SqliteStore;
use serde_json::json;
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

fn examples() -> std::path::PathBuf {
    std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/hboard"
    ))
    .to_path_buf()
}

struct F {
    engine: Engine,
    store: Arc<SqliteStore>,
}

fn fixture() -> F {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(NOW));
    let board = BoardConfig::load(&examples()).unwrap();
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
        ("b-w27", "builder", "b-tok"),
        ("r-w27", "reviewer", "r-tok"),
        ("m-w27", "roadmapper", "m-tok"),
        ("rel-w27", "releaser", "rel-tok"),
        ("c-w27", "challenger", "c-tok"),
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
        store.set_agent_domains(id, &["code".into()]).unwrap();
    }
    F { engine, store }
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

fn owner_file(f: &F, kind: &str, workflow: &str, title: &str) -> String {
    f.engine
        .file_owner_proposal(&OwnerFile {
            kind: kind.into(),
            workflow: workflow.into(),
            title: title.into(),
            criterion: "Accepted".into(),
            fields: None,
            links: None,
            domains: None,
            key: key("file"),
        })
        .unwrap()
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string()
}

/// A release proposal. The criterion carries the target date, as in pl20.
fn owner_release(f: &F, workflow: &str, title: &str) -> String {
    f.engine
        .file_owner_proposal(&OwnerFile {
            kind: "release".into(),
            workflow: workflow.into(),
            title: title.into(),
            criterion: "2026-12-20".into(),
            fields: None,
            links: None,
            domains: None,
            key: key("file"),
        })
        .unwrap()
        .json_field("record_id")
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

fn pending_gate(f: &F) -> String {
    let pending = f.store.list_pending_approvals("default").unwrap();
    assert_eq!(pending.len(), 1, "one open gate");
    pending.first().expect("one open gate").id.clone()
}

#[test]
fn pm_diff_binds_to_the_proposed_revision() {
    let f = fixture();
    let epic = owner_file(&f, "epic", "roadmap-change", "First goal");
    accept_challenger(&f, &epic);
    let approval = pending_gate(&f);

    let shown = planning_pm_diff(f.store.as_ref(), &approval, &epic, "epic").unwrap();
    assert!(
        shown.contains("First goal"),
        "the diff shows the proposed title: {shown}"
    );

    // Edit the record after the gate opened. The proposal bound to the gate
    // must not move, so the owner still sees the diff shown at open.
    let mut rec = f.store.get_record(&epic).unwrap();
    rec.fields_json = json!({"goal": "Edited after open", "scope_in": "x"}).to_string();
    rec.version += 1;
    f.store.update_record(&rec).unwrap();

    let after = planning_pm_diff(f.store.as_ref(), &approval, &epic, "epic").unwrap();
    assert_eq!(shown, after, "the diff does not follow later edits");
    assert!(!after.contains("Edited after open"));
}

#[test]
fn pm_diff_for_new_item_is_against_empty() {
    let f = fixture();
    let epic = owner_file(&f, "epic", "roadmap-change", "Brand new");
    assert!(f.store.current_content(&epic).unwrap().is_none());
    accept_challenger(&f, &epic);
    let approval = pending_gate(&f);

    let diff = planning_pm_diff(f.store.as_ref(), &approval, &epic, "epic").unwrap();
    assert!(!diff.is_empty(), "a new item shows its content");
    for line in diff.lines() {
        assert!(
            line.starts_with("+ "),
            "against empty content every line is an addition: {line}"
        );
    }
}

#[test]
fn pm_diff_absent_for_other_approvals() {
    let f = fixture();
    let epic = owner_file(&f, "epic", "roadmap-change", "Planned");
    accept_challenger(&f, &epic);
    let approval = pending_gate(&f);

    // A planning gate has a diff. Other kinds never get one, even with a
    // pending approval id, because they are not planning kinds.
    assert!(planning_pm_diff(f.store.as_ref(), &approval, &epic, "epic").is_some());
    for kind in [
        "vision",
        "persona",
        "design",
        "decision",
        "coding-task",
        "task",
    ] {
        assert!(
            planning_pm_diff(f.store.as_ref(), &approval, &epic, kind).is_none(),
            "no pm_diff for kind {kind}"
        );
    }
}

#[test]
fn pm_diff_read_error_today_returns_no_diff() {
    let f = fixture();
    let epic = owner_file(&f, "epic", "roadmap-change", "Captured proposal");
    accept_challenger(&f, &epic);
    let approval = pending_gate(&f);
    assert!(planning_pm_diff(f.store.as_ref(), &approval, &epic, "epic").is_some());

    // Fail the next SQLite read by poisoning this fixture's connection lock.
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        f.store
            .transact(&mut |_| panic!("inject connection failure"))
    }));
    unwind.unwrap_err();
    f.store.staged_proposal(&approval).unwrap_err();
    assert_eq!(
        planning_pm_diff(f.store.as_ref(), &approval, &epic, "epic"),
        None
    );
}

#[test]
fn pm_diff_is_bounded() {
    let big_body = "line of text\n".repeat(2_000);
    let fields = json!({ "goal": "Big" });
    let rev = Revision {
        doc_id: "default#big".into(),
        revision_id: "rev-big".into(),
        digest: content_digest(&big_body, &fields),
        kind: "epic".into(),
        body: big_body,
        fields,
        links: json!([]),
        author: "owner".into(),
        created_at: "t".into(),
    };
    let diff = pm::pm_diff(None, &rev);
    assert!(
        diff.len() <= pm::PM_DIFF_LIMIT + 80,
        "diff is bounded: {} bytes",
        diff.len()
    );
    assert!(
        diff.contains("[truncated: diff is "),
        "an over-limit diff says so explicitly"
    );
}

#[test]
fn initial_release_workflow_reaches_final_gate_from_owner_draft() {
    let f = fixture();
    // An owner-drafted initial release. No inbound links from finished work
    // are needed, unlike release-prepare.
    let first = owner_release(&f, "release-initial", "1.0.0");
    let stored = f.store.get_record(&first).unwrap();
    assert_eq!(stored.kind, "release");
    assert!(
        stored.fields_json.contains("planned"),
        "the release enters review in planned state"
    );
    accept_challenger(&f, &first);
    let approval = pending_gate(&f);
    f.engine
        .decide_approval(&approval, "approve", None, &key("decide"))
        .unwrap();
    let approved = f.store.get_record(&first).unwrap();
    assert_eq!(
        approved.status, "approved",
        "the initial release is approved"
    );

    // The checklist workflow's final gate is reached from an owner draft too.
    let run = owner_release(&f, "release-run", "1.1.0");
    let run_approval = pending_gate(&f);
    f.engine
        .decide_approval(&run_approval, "approve", None, &key("decide"))
        .unwrap();
    let released = f.store.get_record(&run).unwrap();
    assert_eq!(released.status, "approved");
    assert!(
        released.fields_json.contains("released"),
        "the final gate of release-run marks the release released"
    );
}

#[test]
fn init_writes_release_initial_workflow() {
    // `hboard init` writes the embedded example tree with write_examples. The
    // new workflow must be in it, byte for byte.
    let dir = std::env::temp_dir().join(format!("wo27-init-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    hboard::up::write_examples(&dir).unwrap();
    let written = std::fs::read(dir.join("workflows/release-initial.yaml")).unwrap();
    let source = std::fs::read(examples().join("workflows/release-initial.yaml")).unwrap();
    assert_eq!(written, source, "init writes the workflow unchanged");
    let _ = std::fs::remove_dir_all(&dir);
}
