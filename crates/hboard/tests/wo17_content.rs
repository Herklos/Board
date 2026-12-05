#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! Approval and publication recovery through the real engine and SQLite.

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use hboard_core::{
    engine::{
        clock::FakeClock,
        machine::{Engine, EngineConfig},
    },
    store::{
        content::{content_digest, ContentStore, Revision},
        Approval, Record, Step, Store, StoreError,
    },
};
use hboard_sqlite::SqliteStore;
use serde_json::json;

const NOW: i64 = 1_700_000_000;

fn stage(store: &SqliteStore) -> Revision {
    store
        .create_record(&Record {
            id: "doc".into(),
            project: "default".into(),
            kind: "content_fixture".into(),
            status: "open".into(),
            fields_json: "{}".into(),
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
        })
        .unwrap();
    store
        .create_step(&Step {
            id: "gate".into(),
            run_id: "fixture-run".into(),
            record_id: "doc".into(),
            flow_index: 0,
            name: "gate:approve".into(),
            role: "person".into(),
            team: "product".into(),
            state: "awaiting_approval".into(),
            attempt: 0,
            max_attempts: 1,
            lease_owner: None,
            lease_expires_at: None,
            last_activity_at: None,
            next_run_at: None,
            commit_sha: None,
            payload_json: None,
        })
        .unwrap();
    store
        .create_approval(&Approval {
            id: "approval".into(),
            step_id: "gate".into(),
            summary: "Content review".into(),
            summary_hash: "summary".into(),
            state: "pending".into(),
            decided_by: None,
            decided_at: None,
            note: None,
            created_at: None,
        })
        .unwrap();
    let fields = json!({"title": "café", "details": {"z": 2, "a": 1}});
    let revision = Revision {
        doc_id: "doc".into(),
        revision_id: "revision".into(),
        kind: "content_fixture".into(),
        digest: content_digest("Body\n", &fields),
        body: "Body\n".into(),
        fields,
        links: json!([]),
        author: "author".into(),
        created_at: "t".into(),
    };
    store
        .stage_content("approval", "remote", &revision)
        .unwrap();
    revision
}

fn approve(store: Arc<SqliteStore>) {
    let engine = Engine::new(
        store,
        Arc::new(FakeClock::new(NOW)),
        EngineConfig::default(),
    );
    engine
        .decide_approval("approval", "approve", None, "decision")
        .unwrap();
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
fn committed_approval_survives_adapter_outage_and_publishes_once() {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let revision = stage(&store);
    assert_eq!(
        store.current_content("doc").unwrap(),
        None,
        "verified fixture state"
    );
    approve(Arc::clone(&store));
    approve(Arc::clone(&store));
    let remote = FailOnce {
        calls: AtomicUsize::new(0),
        published: SqliteStore::in_memory().unwrap(),
    };
    let route = |name: &str| -> Option<&dyn ContentStore> { (name == "remote").then_some(&remote) };

    assert_eq!(
        store.sweep_content(NOW, route).unwrap(),
        0,
        "verified fixture state"
    );
    assert_eq!(
        store.get_approval("approval").unwrap().state,
        "approved",
        "verified fixture state"
    );
    let current = store.current_content("doc").unwrap().unwrap();
    assert_eq!(current.content_adapter, "remote", "verified fixture state");
    assert_eq!(
        store
            .approved_revision("doc", &current.current_revision, &current.current_digest)
            .unwrap(),
        revision
    );
    assert_eq!(
        store.sweep_content(NOW, route).unwrap(),
        0,
        "verified fixture state"
    );
    assert_eq!(
        remote.calls.load(Ordering::SeqCst),
        1,
        "verified fixture state"
    );
    assert_eq!(
        store.sweep_content(NOW + 1, route).unwrap(),
        1,
        "verified fixture state"
    );
    assert_eq!(
        store.sweep_content(NOW + 2, route).unwrap(),
        0,
        "verified fixture state"
    );
    assert_eq!(
        remote.calls.load(Ordering::SeqCst),
        2,
        "verified fixture state"
    );
    assert_eq!(
        remote
            .published
            .read_revision("doc", "revision", &revision.digest)
            .unwrap(),
        revision
    );
}

#[cfg(feature = "failpoints")]
#[test]
fn approval_commit_crash_keeps_pending_publication() {
    use std::{os::unix::process::ExitStatusExt, process::Command};

    const CHILD_DB: &str = "HBOARD_WO17_CHILD_DB";
    if let Some(path) = std::env::var_os(CHILD_DB) {
        let store = Arc::new(SqliteStore::open(path.to_str().unwrap()).unwrap());
        stage(&store);
        approve(store);
        panic!("child should abort after approval commit");
    }
    let dir = std::env::temp_dir().join(format!("hboard-wo17-crash-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let db = dir.join("board.db");
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "approval_commit_crash_keeps_pending_publication"])
        .env(CHILD_DB, &db)
        .env("HBOARD_FAILPOINT", "content_approval_committed")
        .current_dir(&dir)
        .status()
        .unwrap();
    assert_eq!(status.signal(), Some(6), "child hit the abort failpoint");

    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    assert_eq!(
        store.get_approval("approval").unwrap().state,
        "approved",
        "verified fixture state"
    );
    let current = store.current_content("doc").unwrap().unwrap();
    assert!(
        matches!(
            store.read_revision("doc", &current.current_revision, &current.current_digest),
            Err(StoreError::NotFound(_))
        ),
        "publication must still be pending"
    );
    let route = |_: &str| -> Option<&dyn ContentStore> { Some(&store) };
    assert_eq!(
        store.sweep_content(NOW, route).unwrap(),
        1,
        "verified fixture state"
    );
    assert_eq!(
        store.sweep_content(NOW, route).unwrap(),
        0,
        "verified fixture state"
    );
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}
