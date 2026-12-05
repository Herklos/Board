#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! WO-26 aggregate inbox through real SQLite stores and daemon routes.

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::engine::clock::{Clock, FakeClock, RealClock};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::content::{content_digest, ContentCapabilities, ContentStore, Revision};
use hboard_core::store::{
    Agent, Approval, Event, Hold, Question, Record, Session, SessionLoop, Step, Store, StoreError,
};
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const SECRET: &str = "ui-secret-canary";
const KEYS: [&str; 7] = [
    "approvals",
    "needs_check",
    "holds",
    "waiting_spec_rows",
    "drift",
    "questions",
    "stuck_sessions",
];

fn record(project: &str, suffix: &str, kind: &str, now: &str) -> Record {
    Record {
        id: format!("{project}#{suffix}"),
        project: project.into(),
        kind: kind.into(),
        status: "open".into(),
        fields_json: json!({"title": suffix}).to_string(),
        links_json: "[]".into(),
        team: None,
        workflow: None,
        run_id: None,
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: now.into(),
        updated_at: now.into(),
        domains: Vec::new(),
    }
}

fn step(id: String, record_id: String, state: &str) -> Step {
    Step {
        id,
        record_id,
        state: state.into(),
        run_id: "fixture".into(),
        flow_index: 0,
        name: "builder.implement".into(),
        role: "builder".into(),
        team: "implementation".into(),
        attempt: 0,
        max_attempts: 3,
        lease_owner: None,
        lease_expires_at: None,
        last_activity_at: None,
        next_run_at: None,
        commit_sha: None,
        payload_json: None,
    }
}

fn pending(store: &dyn Store, id: &str, step: &Step, now: &str) {
    store
        .create_approval(&Approval {
            id: id.into(),
            step_id: step.id.clone(),
            summary: "Review this item".into(),
            summary_hash: "decision-fingerprint".into(),
            state: "pending".into(),
            decided_by: None,
            decided_at: None,
            note: None,
            created_at: Some(now.into()),
        })
        .unwrap();
}

fn seed_queue(store: &SqliteStore, project: &str, now: &str, count: usize) {
    for index in 0..count {
        let kind = if index == 0 { "epic" } else { "task" };
        let rec = record(project, &format!("item-{index}"), kind, now);
        store.create_record(&rec).unwrap();
        let mut pending_step = step(format!("gate-{index}"), rec.id.clone(), "awaiting_approval");
        if index == 0 {
            pending_step.name = "gate:approve".into();
            pending_step.role = "person".into();
        }
        store.create_step(&pending_step).unwrap();
        pending(
            store,
            &format!("{project}-approval-{index}"),
            &pending_step,
            now,
        );
        if index == 0 {
            let fields = json!({"title": "Plan a change"});
            store
                .stage_content_proposal(
                    &format!("{project}-approval-{index}"),
                    "sqlite",
                    &Revision {
                        doc_id: rec.id.clone(),
                        revision_id: "proposal".into(),
                        kind: kind.into(),
                        digest: content_digest("Proposed", &fields),
                        body: "Proposed".into(),
                        fields,
                        links: json!([]),
                        author: "fixture".into(),
                        created_at: now.into(),
                    },
                )
                .unwrap();
        }
        store
            .create_step(&step(
                format!("check-{index}"),
                rec.id.clone(),
                "needs_check",
            ))
            .unwrap();
        store
            .set_hold(&Hold {
                target: rec.id.clone(),
                reason: "Owner review".into(),
                who: "engine".into(),
                since: now.into(),
            })
            .unwrap();
        store
            .create_record(&record(project, &format!("spec-{index}"), "spec_row", now))
            .unwrap();
        store
            .create_question(&Question {
                id: format!("q-{index}"),
                project: project.into(),
                record_id: rec.id,
                step_id: pending_step.id,
                asked_by_session: "fixture-session".into(),
                asked_by_role: Some("builder".into()),
                pass_up_note: Some("Owner input requested".into()),
                state: "passed".into(),
                question: "Which test?".into(),
                answer: None,
                answered_by: None,
                created_at: now.into(),
                answered_at: None,
            })
            .unwrap();
    }
}

fn seed_stuck(store: &SqliteStore, project: &str, now: &str) {
    store
        .create_agent(&Agent {
            id: "fixture-agent".into(),
            role: "builder".into(),
            machine: "fixture-machine".into(),
            token_hash: "stored-token-hash-canary".into(),
            last_seen_at: None,
            project: project.into(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store
        .create_session(&Session {
            id: "fixture-session".into(),
            agent_id: "fixture-agent".into(),
            role: "builder".into(),
            team: "implementation".into(),
            harness: "fixture-harness".into(),
            model: "fixture".into(),
            model_family: "fixture".into(),
            machine: "fixture-machine".into(),
            joined_at: now.into(),
            last_call_at: now.into(),
            skill: None,
        })
        .unwrap();
    store
        .upsert_session_loop(&SessionLoop {
            session_id: "fixture-session".into(),
            continues_without_progress: 3,
            idle_used_secs: 0,
            state: "stopped".into(),
            reason: "no_progress".into(),
            progress_seq: 0,
        })
        .unwrap();
    store
        .append_event(&Event {
            seq: 0,
            project: project.into(),
            record_id: None,
            step_id: None,
            session_id: Some("fixture-session".into()),
            kind: "loop_stopped".into(),
            at: now.into(),
            idempotency_key: Some("loop-stop:fixture-session:no_progress:3:0".into()),
            result_json: None,
        })
        .unwrap();
}

struct Edited(Revision);

impl ContentStore for Edited {
    fn content_capabilities(&self) -> ContentCapabilities {
        ContentCapabilities {
            external_edit_detection: true,
            ..ContentCapabilities::default()
        }
    }

    fn observe_revision(&self, _: &str, _: &str) -> Result<Revision, StoreError> {
        Ok(self.0.clone())
    }
}

fn seed_drift(store: &Arc<SqliteStore>, project: &str, clock: &Arc<dyn Clock>) {
    let now = clock.now_string();
    let doc = record(project, "policy", "decision", &now);
    store.create_record(&doc).unwrap();
    let mut gate = step("policy-gate".into(), doc.id.clone(), "awaiting_approval");
    gate.name = "gate:approve".into();
    gate.role = "person".into();
    store.create_step(&gate).unwrap();
    pending(store.as_ref(), "policy-approval", &gate, &now);
    let fields = json!({});
    let approved = Revision {
        doc_id: doc.id,
        revision_id: "approved".into(),
        kind: "decision".into(),
        digest: content_digest("Approved", &fields),
        body: "Approved".into(),
        fields,
        links: json!([]),
        author: "fixture".into(),
        created_at: now,
    };
    store
        .stage_content("policy-approval", "remote", &approved)
        .unwrap();
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(store),
        Arc::clone(clock),
        EngineConfig {
            project: project.into(),
            ..EngineConfig::default()
        },
    );
    engine
        .decide_approval("policy-approval", "approve", None, "policy-decision")
        .unwrap();
    let modified = Edited(Revision {
        digest: content_digest("Edited", &approved.fields),
        body: "Edited".into(),
        ..approved
    });
    let adapter: &dyn ContentStore = &modified;
    assert_eq!(
        store
            .reconcile_with(clock.now_epoch(), |_| Some(adapter))
            .unwrap(),
        1,
        "the edited mirror must produce one drift item"
    );
}

async fn get(base: &str, path: &str, secret: &str) -> Value {
    reqwest::Client::new()
        .get(format!("{base}{path}"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn in_process(names: &[&str], count: usize) -> String {
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(1_700_000_000));
    let engines: Vec<_> = names
        .iter()
        .map(|name| {
            let store = Arc::new(SqliteStore::in_memory().unwrap());
            seed_queue(&store, name, &clock.now_string(), count);
            if count == 1 {
                seed_stuck(&store, name, &clock.now_string());
                seed_drift(&store, name, &clock);
            }
            Arc::new(Engine::new(
                store,
                Arc::clone(&clock),
                EngineConfig {
                    project: (*name).into(),
                    ..EngineConfig::default()
                },
            ))
        })
        .collect();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(Arc::clone(engines.first().unwrap()), clock, SECRET.into());
    state.engines = engines;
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
    format!("http://{addr}")
}

async fn assert_union(base: &str, secret: &str, names: &[&str], aggregate: &Value) {
    let slots = aggregate.json_field("projects").as_array().unwrap();
    assert_eq!(slots.len(), names.len(), "one slot per configured project");
    for (name, slot) in names.iter().zip(slots) {
        assert_eq!(
            slot.json_field("project").as_str(),
            Some(*name),
            "config order"
        );
        let project = get(base, &format!("/v1/needs-you?project={name}"), secret).await;
        for key in KEYS {
            let mut list = project.json_field(key).clone();
            for item in list.as_array_mut().unwrap() {
                item.as_object_mut()
                    .unwrap()
                    .entry("project")
                    .or_insert_with(|| json!(name));
            }
            assert_eq!(slot.json_field(key), &list, "{name} {key}");
            assert_eq!(
                aggregate.json_field("totals").json_field(key).as_u64(),
                Some(u64::try_from(names.len()).unwrap()),
                "one item per project for {key}"
            );
        }
    }
}

#[tokio::test]
async fn all_equals_union_of_per_project() {
    let names = ["zeta", "alpha"];
    let base = in_process(&names, 1).await;
    let aggregate = get(&base, "/v1/needs-you/all", SECRET).await;
    let approval = aggregate.pointer("/projects/0/approvals/0").unwrap();
    assert!(
        approval.json_field("pm_diff").as_str().is_some(),
        "the union covers a real WO-27 diff"
    );
    assert_union(&base, SECRET, &names, &aggregate).await;
}

#[tokio::test]
async fn role_bearer_gets_403() {
    let base = in_process(&["default"], 0).await;
    let response = reqwest::Client::new()
        .get(format!("{base}/v1/needs-you/all"))
        .bearer_auth("role-token-canary")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    assert_eq!(
        response
            .json::<Value>()
            .await
            .unwrap()
            .json_field("error")
            .json_field("code"),
        "wrong_credential"
    );
}

#[tokio::test]
async fn single_project_daemon_returns_one_slot() {
    let base = in_process(&["default"], 1).await;
    let aggregate = get(&base, "/v1/needs-you/all", SECRET).await;
    assert_union(&base, SECRET, &["default"], &aggregate).await;
}

#[tokio::test]
async fn aggregate_does_not_expose_credentials() {
    let base = in_process(&["default"], 1).await;
    let aggregate = get(&base, "/v1/needs-you/all", SECRET).await;
    let body = aggregate.to_string();
    for secret in [
        SECRET,
        "stored-token-hash-canary",
        "role-token-canary",
        "token_hash",
        "ui_secret",
    ] {
        assert!(!body.contains(secret), "{secret} appeared in the response");
    }
}

#[tokio::test]
async fn acting_uses_the_items_own_project() {
    let base = in_process(&["alpha", "beta"], 1).await;
    let aggregate = get(&base, "/v1/needs-you/all", SECRET).await;
    let slot = aggregate
        .json_field("projects")
        .as_array()
        .unwrap()
        .first()
        .unwrap();
    let approval = slot
        .json_field("approvals")
        .as_array()
        .unwrap()
        .first()
        .unwrap();
    let id = approval.json_field("id").as_str().unwrap();
    let client = reqwest::Client::new();
    for (project, status) in [
        ("beta", 404),
        (approval.json_field("project").as_str().unwrap(), 200),
    ] {
        let result = client.post(format!("{base}/v1/approvals/{id}/decide?project={project}"))
            .header("Cookie", format!("hboard_ui={SECRET}")).header("Origin", &base)
            .json(&json!({"summary_hash": approval.json_field("summary_hash"), "decision": "approve"}))
            .send().await.unwrap();
        assert_eq!(
            result.status().as_u16(),
            status,
            "{}",
            result.text().await.unwrap()
        );
    }
    let fresh = get(&base, "/v1/needs-you/all", SECRET).await;
    assert_eq!(fresh.json_field("totals").json_field("approvals"), 1);
}

#[tokio::test]
async fn five_project_inbox_cost_is_bounded() {
    let base = in_process(&["zeta", "alpha", "beta", "delta", "omega"], 60).await;
    let started = std::time::Instant::now();
    let aggregate = tokio::time::timeout(
        Duration::from_secs(3),
        get(&base, "/v1/needs-you/all", SECRET),
    )
    .await
    .unwrap();
    assert!(started.elapsed() < Duration::from_secs(3));
    for section in [
        "approvals",
        "needs_check",
        "holds",
        "waiting_spec_rows",
        "questions",
    ] {
        assert_eq!(aggregate.json_field("totals").json_field(section), 300);
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("hboard-wo26-{}-{id}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ignored = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_config(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let to = target.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_config(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

struct Daemon {
    child: tokio::process::Child,
    _root: Scratch,
    base: String,
    secret: String,
}

async fn real_daemon(failing: bool) -> Daemon {
    use std::fmt::Write as _;
    use tokio::io::AsyncBufReadExt as _;

    let root = Scratch::new();
    let data = root.0.join(".hboard");
    std::fs::create_dir(&data).unwrap();
    let mut config = "listen: 127.0.0.1:0\nsweep_interval_secs: 3600\nprojects:\n".to_owned();
    let clock: Arc<dyn Clock> = Arc::new(RealClock);
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hboard");
    for name in ["zeta", "alpha", "beta"] {
        let repo = root.0.join(name);
        let db = repo.join("board.db");
        copy_config(&example, &repo.join(".hboard"));
        writeln!(config, "  - name: {name}\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}", repo.display(), db.display()).unwrap();
        if failing && name == "alpha" {
            std::fs::write(&db, "not a SQLite database").unwrap();
        } else {
            let store = Arc::new(SqliteStore::open(db.to_str().unwrap()).unwrap());
            seed_queue(&store, name, &clock.now_string(), 1);
            seed_stuck(&store, name, &clock.now_string());
            seed_drift(&store, name, &clock);
        }
        if failing && name == "zeta" {
            config.push_str("    inherits:\n      - from: alpha\n        kinds: [vision]\n");
        }
    }
    std::fs::write(data.join("daemon.yaml"), config).unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &root.0)
        .env("RUST_LOG", "off")
        .current_dir(root.0.join("zeta"))
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut output = tokio::io::BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    tokio::time::timeout(Duration::from_secs(10), output.read_line(&mut line))
        .await
        .unwrap()
        .unwrap();
    let base = format!(
        "http://{}",
        line.trim().strip_prefix("listening on ").unwrap()
    );
    let secret = std::fs::read_to_string(data.join("ui-secret"))
        .unwrap()
        .trim()
        .to_owned();
    Daemon {
        child,
        _root: root,
        base,
        secret,
    }
}

#[tokio::test]
async fn one_failing_project_does_not_fail_the_rest() {
    let mut daemon = real_daemon(true).await;
    let aggregate = get(&daemon.base, "/v1/needs-you/all", &daemon.secret).await;
    let slots = aggregate.json_field("projects").as_array().unwrap();
    assert!(matches!(slots.as_slice(), [zeta, alpha, beta]
        if zeta.json_field("project") == "zeta" && beta.json_field("project") == "beta"
        && *alpha == json!({"project": "alpha", "error": "store_error"})));
    for key in KEYS {
        assert_eq!(aggregate.json_field("totals").json_field(key), 2);
    }
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
#[expect(
    clippy::print_stdout,
    reason = "paste the credential-free real daemon response into the report"
)]
async fn real_daemon_three_projects_every_kind() {
    let mut daemon = real_daemon(false).await;
    let aggregate = get(&daemon.base, "/v1/needs-you/all", &daemon.secret).await;
    assert_union(
        &daemon.base,
        &daemon.secret,
        &["zeta", "alpha", "beta"],
        &aggregate,
    )
    .await;
    println!("{aggregate}");
    daemon.child.kill().await.unwrap();
}
