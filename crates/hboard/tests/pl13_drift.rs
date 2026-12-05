#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! PL-13: drift detection, canon exclusion, adopt, and overwrite.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::content::{
    content_digest, select_canon, ContentCapabilities, ContentStore, Revision,
};
use hboard_core::store::{Approval, Record, Step, Store, StoreError};
use hboard_sqlite::SqliteStore;
use serde_json::json;

const NOW: i64 = 1_700_000_000;

fn revision(body: &str) -> Revision {
    let fields = json!({});
    Revision {
        doc_id: "doc".into(),
        revision_id: "revision".into(),
        kind: "decision".into(),
        digest: content_digest(body, &fields),
        body: body.into(),
        fields,
        links: json!([]),
        author: "author".into(),
        created_at: "t".into(),
    }
}

fn stage(store: &SqliteStore, body: &str) -> Revision {
    store
        .create_record(&Record {
            id: "doc".into(),
            project: "default".into(),
            kind: "decision".into(),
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
    let revision = revision(body);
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

struct External {
    detect: bool,
    body: Mutex<String>,
    observes: AtomicUsize,
    puts: AtomicUsize,
    published: Mutex<Option<Revision>>,
}

impl External {
    fn new(body: &str, detect: bool) -> Self {
        Self {
            detect,
            body: Mutex::new(body.into()),
            observes: AtomicUsize::new(0),
            puts: AtomicUsize::new(0),
            published: Mutex::new(None),
        }
    }

    fn set_body(&self, body: &str) {
        *self.body.lock().unwrap() = body.into();
    }
}

impl ContentStore for External {
    fn content_capabilities(&self) -> ContentCapabilities {
        ContentCapabilities {
            external_edit_detection: self.detect,
            durable_write: true,
            markdown_body: true,
            typed_links: true,
            ..ContentCapabilities::default()
        }
    }

    fn put_revision(&self, revision: &Revision) -> Result<(), StoreError> {
        self.puts.fetch_add(1, Ordering::SeqCst);
        *self.published.lock().unwrap() = Some(revision.clone());
        Ok(())
    }

    fn observe_revision(&self, doc_id: &str, revision_id: &str) -> Result<Revision, StoreError> {
        self.observes.fetch_add(1, Ordering::SeqCst);
        let body = self.body.lock().unwrap().clone();
        let mut revision = revision(&body);
        revision.doc_id = doc_id.to_string();
        revision.revision_id = revision_id.to_string();
        Ok(revision)
    }
}

fn route<'a>(external: &'a External) -> impl Fn(&str) -> Option<&'a dyn ContentStore> {
    move |name: &str| -> Option<&dyn ContentStore> {
        if name == "remote" {
            Some(external)
        } else {
            None
        }
    }
}

fn approved_store() -> (Arc<SqliteStore>, Revision) {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let revision = stage(&store, "Approved\n");
    approve(Arc::clone(&store));
    (store, revision)
}

#[test]
fn outside_edit_drifts_and_canon_excludes_it() {
    let (store, approved) = approved_store();
    let external = External::new("Approved\n", true);
    assert_eq!(store.reconcile_with(NOW, route(&external)).unwrap(), 0);
    assert!(!store.drift_flag("doc").unwrap());
    external.set_body("Outside\n");
    assert_eq!(store.reconcile_with(NOW, route(&external)).unwrap(), 1);
    assert!(store.document_drifted("doc").unwrap());
    let open = store.open_drift().unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open.first().map(|item| item.doc_id.as_str()), Some("doc"));
    let mut drifted = BTreeSet::new();
    drifted.insert("doc".to_string());
    assert_eq!(
        select_canon(&["doc".into(), "other".into()], &drifted),
        vec!["other".to_string()]
    );
    let current = store.current_content("doc").unwrap().unwrap();
    assert_eq!(current.current_digest, approved.digest);
    let mut document = store.get_record("doc").unwrap();
    document.status = "approved".into();
    store.update_record(&document).unwrap();
    let task = Record {
        id: "task".into(),
        kind: "task".into(),
        status: "open".into(),
        links_json: json!([{"type":"informs", "target":"doc"}]).to_string(),
        ..document
    };
    store.create_record(&task).unwrap();
    let before = external.observes.load(Ordering::SeqCst);
    let engine = Engine::new(
        store,
        Arc::new(FakeClock::new(NOW)),
        EngineConfig::default(),
    );
    let preview = engine.canon_preview("task").unwrap();
    assert_eq!(
        preview.get("canon"),
        Some(&json!({
            "budget_tokens": 4000, "used_tokens": 0, "drifted": ["doc"], "extracts": [], "dropped": []
        })),
        "drifted canon is excluded and flagged through the transaction"
    );
    assert_eq!(
        external.observes.load(Ordering::SeqCst),
        before,
        "canon uses the mirror without calling the external adapter"
    );
}

#[test]
fn inherited_drift_is_excluded_without_observing_the_adapter() {
    let (store, _) = approved_store();
    let external = External::new("Outside", true);
    let mut doc = store.get_record("doc").unwrap();
    doc.status = "approved".into();
    store.update_record(&doc).unwrap();
    let source_store: Arc<dyn Store> = Arc::<SqliteStore>::clone(&store);
    let consumer = Arc::new(SqliteStore::in_memory().unwrap());
    let mut task = store.get_record("doc").unwrap();
    task.id = "task".into();
    let source = task.project.clone();
    task.project = "web".into();
    task.kind = "task".into();
    task.links_json = json!([{"type":"informs", "target":"doc"}]).to_string();
    consumer.create_record(&task).unwrap();
    let mut engine = Engine::new(
        consumer,
        Arc::new(FakeClock::new(NOW)),
        EngineConfig {
            project: "web".into(),
            ..EngineConfig::default()
        },
    );
    let sources: std::collections::BTreeMap<String, Arc<dyn Store>> =
        std::collections::BTreeMap::from([(source.clone(), source_store)]);
    engine.configure_inheritance(
        &[hboard_core::config::daemon::Inheritance {
            from: source,
            kinds: vec!["decision".into()],
        }],
        &sources,
    );
    let approved = engine.canon_preview("task").unwrap();
    assert!(approved.to_string().contains("source_project"));
    assert_eq!(store.reconcile_with(NOW, route(&external)).unwrap(), 1);
    let before = external.observes.load(Ordering::SeqCst);
    let preview = engine.canon_preview("task").unwrap();
    assert_eq!(
        preview.get("canon").and_then(|canon| canon.get("extracts")),
        Some(&json!([]))
    );
    assert_eq!(external.observes.load(Ordering::SeqCst), before);
}

#[test]
fn adopt_proposes_the_outside_text_and_leaves_approved_content() {
    let (store, approved) = approved_store();
    let external = External::new("Outside\n", true);
    store.reconcile_with(NOW, route(&external)).unwrap();
    let before = store.current_content("doc").unwrap().unwrap();
    store.choose_drift("doc", "adopt", NOW).unwrap();
    assert_eq!(store.current_content("doc").unwrap().unwrap(), before);
    assert_eq!(
        store
            .approved_revision("doc", &before.current_revision, &approved.digest)
            .unwrap(),
        approved
    );
    assert_eq!(store.open_drift().unwrap().len(), 0);
    assert!(store.document_drifted("doc").unwrap());
    let approval = store
        .get_approval(&format!("drift-adopt-{NOW}-doc"))
        .unwrap();
    assert_eq!(approval.state, "pending");
}

#[test]
fn overwrite_republishes_the_approved_revision_and_clears_the_flag() {
    let (store, approved) = approved_store();
    let external = External::new("Outside\n", true);
    store.reconcile_with(NOW, route(&external)).unwrap();
    let before = store.current_content("doc").unwrap().unwrap();
    store.overwrite_with("doc", &external).unwrap();
    assert_eq!(store.current_content("doc").unwrap().unwrap(), before);
    assert!(!store.document_drifted("doc").unwrap());
    assert_eq!(store.open_drift().unwrap().len(), 0);
    let published = external.published.lock().unwrap().clone().unwrap();
    assert_eq!(published, approved);
    assert_eq!(external.puts.load(Ordering::SeqCst), 1);
}

#[test]
fn adapter_without_edit_detection_never_marks_drift() {
    let (store, _) = approved_store();
    let external = External::new("Outside\n", false);
    assert_eq!(store.reconcile_with(NOW, route(&external)).unwrap(), 0);
    assert!(!store.document_drifted("doc").unwrap());
    assert_eq!(external.observes.load(Ordering::SeqCst), 0);
    assert_eq!(store.open_drift().unwrap().len(), 0);
}

struct FailOnce {
    calls: AtomicUsize,
    observes: AtomicUsize,
    published: SqliteStore,
}

impl ContentStore for FailOnce {
    fn content_capabilities(&self) -> ContentCapabilities {
        ContentCapabilities {
            external_edit_detection: true,
            ..ContentCapabilities::default()
        }
    }

    fn observe_revision(&self, doc_id: &str, _revision_id: &str) -> Result<Revision, StoreError> {
        self.observes.fetch_add(1, Ordering::SeqCst);
        let mut revision = revision("Outside\n");
        revision.doc_id = doc_id.to_string();
        Ok(revision)
    }

    fn put_revision(&self, revision: &Revision) -> Result<(), StoreError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Err(StoreError::Backend("offline".into()));
        }
        self.published.put_revision(revision)
    }
}

#[test]
fn outbox_publishes_once_after_drift_handling() {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let approved = stage(&store, "Approved\n");
    approve(Arc::clone(&store));
    let remote = FailOnce {
        calls: AtomicUsize::new(0),
        observes: AtomicUsize::new(0),
        published: SqliteStore::in_memory().unwrap(),
    };
    let route = |name: &str| -> Option<&dyn ContentStore> { (name == "remote").then_some(&remote) };
    assert_eq!(store.reconcile_with(NOW, route).unwrap(), 1);
    assert!(store.document_drifted("doc").unwrap());
    assert_eq!(remote.observes.load(Ordering::SeqCst), 1);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 0);
    assert_eq!(store.sweep_content(NOW, route).unwrap(), 0);
    assert_eq!(store.sweep_content(NOW, route).unwrap(), 0);
    assert_eq!(store.sweep_content(NOW + 1, route).unwrap(), 1);
    assert_eq!(store.sweep_content(NOW + 2, route).unwrap(), 0);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        remote
            .published
            .read_revision("doc", "revision", &approved.digest)
            .unwrap(),
        approved
    );
}
