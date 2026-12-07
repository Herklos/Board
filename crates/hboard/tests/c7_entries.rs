#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! C7: gate (D10), file and land flow entries run end to end.

use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig, EngineError};
use hboard_core::store::{Agent, Record, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

struct F {
    engine: Engine,
    store: Arc<SqliteStore>,
}

fn fixture() -> F {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let mut board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    board
        .domains
        .domains
        .get_mut("code")
        .unwrap()
        .grants
        .as_mut()
        .unwrap()
        .writes
        .push("roadmap_phase".into());
    let cfg = EngineConfig {
        board,
        project: "default".into(),
        ..EngineConfig::default()
    };
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        clock,
        cfg,
    );
    for (id, role, token) in [
        ("b-lap", "builder", "b-tok"),
        ("r-lap", "reviewer", "r-tok"),
        ("p-lap", "planner", "p-tok"),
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

fn join(f: &F, token: &str, model: &str, role: &str, team: &str, key: &str) -> String {
    f.engine
        .join(token, "t", model, None, team, role, key)
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

fn record(id: &str, kind: &str, status: &str, team: &str, cited: &serde_json::Value) -> Record {
    Record {
        id: id.into(),
        project: "default".into(),
        kind: kind.into(),
        status: status.into(),
        fields_json: serde_json::json!({"title": id, "criterion": "[test] x", "cited": cited})
            .to_string(),
        links_json: "[]".into(),
        team: Some(team.into()),
        workflow: None,
        run_id: None,
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "2026-11-30T00:00:00Z".into(),
        updated_at: "2026-11-30T00:00:00Z".into(),
        domains: vec!["code".into()],
    }
}

fn tool_code(e: EngineError) -> String {
    match e {
        EngineError::Tool(t) => t.code,
        other @ EngineError::Store(_) => panic!("expected tool error, got {other:?}"),
    }
}

#[test]
#[expect(
    clippy::many_single_char_names,
    reason = "the scenario uses one-letter record ids"
)]
fn spec_change_approval_unblocks_task() {
    let f = fixture();
    // A task citing a draft spec row is not claimable.
    f.store
        .create_record(&record(
            "default#spec1",
            "spec_row",
            "draft",
            "product",
            &serde_json::json!([]),
        ))
        .unwrap();
    f.store
        .create_record(&record(
            "default#t1",
            "task",
            "open",
            "implementation",
            &serde_json::json!(["default#spec1"]),
        ))
        .unwrap();
    let run = f
        .engine
        .start_run("default#t1", "coding-task", "sr1")
        .unwrap();
    let task_step = run.json_field("step_id").as_str().unwrap().to_string();
    let b = join(
        &f,
        "b-tok",
        "claude-sonnet",
        "builder",
        "implementation",
        "j1",
    );
    let blocked = f.engine.claim_next(&b, None, "c1").unwrap();
    assert_eq!(
        blocked.json_field("reason").as_str(),
        Some("blocked_by:spec_rows_approved")
    );

    // Run spec-change on the spec row: planner drafts, reviewer (verification
    // stage) accepts, the human.approve gate is reached.
    let sr = f
        .engine
        .start_run("default#spec1", "spec-change", "sr2")
        .unwrap();
    let draft_step = sr.json_field("step_id").as_str().unwrap().to_string();
    let p = join(&f, "p-tok", "claude-sonnet", "planner", "product", "j2");
    f.engine
        .claim_next(&p, Some("default#spec1"), "c2")
        .unwrap();
    let error = f
        .engine
        .submit(&p, &draft_step, "", "spec text", "s1")
        .unwrap_err();
    assert_eq!(tool_code(error), "no_commit");
    let leased = f.store.get_step(&draft_step).unwrap();
    assert_eq!(leased.state, "leased");
    assert_eq!(leased.lease_owner.as_deref(), Some(p.as_str()));
    assert!(leased.commit_sha.is_none());
    f.engine
        .submit(&p, &draft_step, "c1", "spec text", "s1")
        .unwrap();
    let r = join(&f, "r-tok", "gpt-5", "reviewer", "product", "j3");
    f.engine
        .verify(&r, &draft_step, "accept", None, None, None, "v1")
        .unwrap();
    // A gate step exists, awaiting_approval, with a pending approval.
    let approvals = f.store.list_pending_approvals("default").unwrap();
    assert_eq!(approvals.len(), 1);
    let appr = &approvals.first().expect("in range");
    assert_eq!(appr.created_at.as_deref(), Some("2023-11-14T22:13:20Z"));
    let gate_step = f.store.get_step(&appr.step_id).unwrap();
    assert_eq!(gate_step.name, "gate:human.approve");
    assert_eq!(gate_step.role, "human");
    assert_eq!(gate_step.state, "awaiting_approval");
    // Gate steps are never offered by claim_next.
    let r2 = f.engine.claim_next(&r, None, "c3").unwrap();
    assert_ne!(
        r2.json_field("step_id").as_str().unwrap_or(""),
        appr.step_id.as_str()
    );
    // The person approves: then.status approved lands on the spec row.
    let d = f
        .engine
        .decide_approval(&appr.id, "approve", None, "d1")
        .unwrap();
    assert_eq!(d.json_field("state"), "approved");
    assert_eq!(d.json_field("step_state"), "accepted");
    assert_eq!(
        f.store.get_record("default#spec1").unwrap().status,
        "approved"
    );
    // Now the builder can claim the task step.
    let c = f.engine.claim_next(&b, None, "c4").unwrap();
    assert_eq!(*c.json_field("step_id"), task_step);
}

#[test]
fn bad_evidence() {
    let f = fixture();
    f.store
        .create_record(&record(
            "default#phase1",
            "roadmap_phase",
            "open",
            "product",
            &serde_json::json!([]),
        ))
        .unwrap();
    let run = f
        .engine
        .start_run("default#phase1", "roadmap-planning", "sr")
        .unwrap();
    let draft = run.json_field("step_id").as_str().unwrap().to_string();
    let p = join(&f, "p-tok", "claude-sonnet", "planner", "product", "j1");
    f.engine
        .claim_next(&p, Some("default#phase1"), "c1")
        .unwrap();
    // draft_phase is followed by a gate: free-text evidence is fine here.
    f.engine
        .submit(&p, &draft, "c1", "phase plan", "s1")
        .unwrap();
    let appr = f
        .store
        .list_pending_approvals("default")
        .unwrap()
        .first()
        .expect("in range")
        .id
        .clone();
    f.engine
        .decide_approval(&appr, "approve", None, "d1")
        .unwrap();
    // decompose is followed by a file entry: free text is refused.
    let decomp = f
        .store
        .list_queued_steps("default", "planner", "product")
        .unwrap()
        .into_iter()
        .find(|s| s.name == "planner.decompose")
        .unwrap();
    f.engine
        .claim_next(&p, Some("default#phase1"), "c2")
        .unwrap();
    let e = f
        .engine
        .submit(&p, &decomp.id, "c2", "no items here", "s2")
        .unwrap_err();
    assert_eq!(tool_code(e), "bad_evidence");
    assert_eq!(f.store.get_step(&decomp.id).unwrap().state, "leased");
    // Evidence without valid item fields is also refused.
    let e = f
        .engine
        .submit(&p, &decomp.id, "c3", r#"{"items": [{"title": 1}]}"#, "s3")
        .unwrap_err();
    assert_eq!(tool_code(e), "bad_evidence");
}

struct Daemon {
    base: String,
    engine: Arc<Engine>,
    store: Arc<SqliteStore>,
    ui_secret: String,
}

async fn start_daemon(code_grants_task: bool) -> Daemon {
    use hboard::api::server::{router, ApiState};
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let mut board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let code_writes = &mut board
        .domains
        .domains
        .get_mut("code")
        .unwrap()
        .grants
        .as_mut()
        .unwrap()
        .writes;
    code_writes.push("roadmap_phase".into());
    if !code_grants_task {
        code_writes.retain(|kind| kind != "task");
    }
    board
        .domains
        .domains
        .get_mut("product")
        .unwrap()
        .grants
        .as_mut()
        .unwrap()
        .writes
        .push("roadmap_phase".into());
    let engine = Arc::new(Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    ));
    for (id, role, token) in [("b-lap", "builder", "b-tok"), ("p-lap", "planner", "p-tok")] {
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
            .set_agent_domains(
                id,
                &["code", "growth", "product", "security", "ops"].map(str::to_owned),
            )
            .unwrap();
    }
    let ui_secret = "test-ui-secret".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(
        std::sync::Arc::<hboard_core::engine::Engine>::clone(&engine),
        clock,
        ui_secret.clone(),
    );
    state.own_addr = addr.to_string(); // H8: Origin/Host check target
    let app = router(Arc::new(state));
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    Daemon {
        base: format!("http://{addr}"),
        engine,
        store,
        ui_secret,
    }
}

async fn call_tool(
    d: &Daemon,
    tool: &str,
    token: &str,
    body: serde_json::Value,
) -> serde_json::Value {
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{}/v1/call/{}", d.base, tool))
        .bearer_auth(token)
        .header("Idempotency-Key", format!("t-{}", rand::random::<u64>()))
        .json(&body)
        .send()
        .await
        .unwrap();
    resp.json().await.unwrap()
}

async fn web_decide(d: &Daemon, approval_id: &str, decision: &str) -> serde_json::Value {
    let appr = d.store.get_approval(approval_id).unwrap();
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{}/v1/approvals/{}/decide", d.base, approval_id))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .json(&serde_json::json!({
            "decision": decision,
            "summary_hash": appr.summary_hash,
        }))
        .send()
        .await
        .unwrap();
    resp.json().await.unwrap()
}

#[tokio::test]
async fn roadmap_planning_files_tasks_end_to_end() {
    for domain in ["code", "product", "growth", "security", "ops"] {
        let evidence_domains = [domain, "code"];
        let domains = if domain == "code" {
            &["code"][..]
        } else {
            &evidence_domains[..]
        };
        roadmap_file_scenario(domain, true, Some(domains), None).await;
    }
}

#[tokio::test]
async fn workflow_file_refuses_kind_missing_from_every_inherited_domain() {
    roadmap_file_scenario("product", false, None, Some("domain_grant_denied")).await;
}

#[tokio::test]
async fn workflow_file_accepts_kind_granted_by_one_inherited_domain() {
    roadmap_file_scenario("product", true, None, None).await;
}

#[tokio::test]
async fn workflow_file_refuses_mismatched_evidence_domains() {
    roadmap_file_scenario("growth", true, Some(&["ops"]), Some("invalid_domains")).await;
}

#[expect(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    clippy::missing_assert_message,
    reason = "shared script keeps the planning lifecycle and its wire assertions together"
)]
async fn roadmap_file_scenario(
    second_domain: &str,
    code_grants_task: bool,
    evidence_domains: Option<&[&str]>,
    refusal: Option<&str>,
) {
    let d = start_daemon(code_grants_task).await;
    let mut source = record(
        "default#phase1",
        "roadmap_phase",
        "open",
        "product",
        &serde_json::json!([]),
    );
    if second_domain != "code" {
        source.domains.push(second_domain.into());
    }
    d.store.create_record(&source).unwrap();
    let run = d
        .engine
        .start_run("default#phase1", "roadmap-planning", "sr")
        .unwrap();
    let run_id = run.json_field("run_id").as_str().unwrap().to_string();

    // Planner joins over HTTP, claims, submits the draft.
    let j = call_tool(
        &d,
        "join",
        "p-tok",
        serde_json::json!({"harness": "test", "model": "claude-sonnet", "team": "product", "role": "planner"}),
    )
    .await;
    let p = j
        .json_field("result")
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    let c = call_tool(
        &d,
        "claim_next",
        "p-tok",
        serde_json::json!({"session_id": p}),
    )
    .await;
    let draft = c
        .json_field("result")
        .json_field("step_id")
        .as_str()
        .unwrap()
        .to_string();
    let s = call_tool(
        &d,
        "submit",
        "p-tok",
        serde_json::json!({"session_id": p, "step_id": draft, "evidence": "phase plan"}),
    )
    .await;
    assert_eq!(s.json_field("result").json_field("state"), "accepted");

    // First gate: the person approves through the web path.
    let appr1 = d
        .store
        .list_pending_approvals("default")
        .unwrap()
        .first()
        .expect("in range")
        .id
        .clone();
    let v = web_decide(&d, &appr1, "approve").await;
    assert_eq!(v.json_field("ok"), true);

    // decompose with two items.
    let c = call_tool(
        &d,
        "claim_next",
        "p-tok",
        serde_json::json!({"session_id": p}),
    )
    .await;
    let decomp = c
        .json_field("result")
        .json_field("step_id")
        .as_str()
        .unwrap()
        .to_string();
    let mut first = serde_json::json!({"title": "T1", "criterion": "[test] a"});
    if let Some(domains) = evidence_domains {
        first
            .as_object_mut()
            .unwrap()
            .insert("domains".into(), serde_json::json!(domains));
    }
    let evidence =
        serde_json::json!({"items": [first, {"title": "T2", "criterion": "[test] b"}]}).to_string();
    let s = call_tool(
        &d,
        "submit",
        "p-tok",
        serde_json::json!({"session_id": p, "step_id": decomp, "evidence": evidence}),
    )
    .await;
    if let Some(code) = refusal {
        assert_eq!(s.json_field("error").json_field("code"), code);
        assert_eq!(d.store.get_step(&decomp).unwrap().state, "leased");
        assert!(d
            .store
            .list_queued_steps("default", "builder", "implementation")
            .unwrap()
            .is_empty());
        assert!(d
            .store
            .list_records(&hboard_core::store::RecordFilter {
                kind: Some("task".into()),
                status: None,
                team: None,
                limit: None,
            })
            .unwrap()
            .is_empty());
        return;
    }
    assert_eq!(s.json_field("result").json_field("state"), "accepted");

    // Two task records exist, each pinned to coding-task with a queued builder step.
    let tasks: Vec<Record> = d
        .store
        .list_records(&hboard_core::store::RecordFilter {
            kind: Some("task".into()),
            status: None,
            team: None,
            limit: None,
        })
        .unwrap();
    assert_eq!(tasks.len(), 2);
    for t in &tasks {
        assert_eq!(t.domains, source.domains);
        assert_eq!(t.workflow.as_deref(), Some("coding-task"));
        let run_id_t = t.run_id.clone().unwrap();
        let r = d.store.get_run(&run_id_t).unwrap();
        assert_eq!(r.workflow, "coding-task");
        assert_ne!(r.yaml_hash, "");
        assert!(r.yaml_snapshot.contains("builder.implement"));
    }
    let queued = d
        .store
        .list_queued_steps("default", "builder", "implementation")
        .unwrap();
    assert_eq!(queued.len(), 2);

    // Second gate: approve through the web path; the run is done.
    let appr2 = d
        .store
        .list_pending_approvals("default")
        .unwrap()
        .first()
        .expect("in range")
        .id
        .clone();
    let v = web_decide(&d, &appr2, "approve").await;
    assert_eq!(v.json_field("ok"), true);
    assert_eq!(d.store.get_run(&run_id).unwrap().state, "done");
    assert_eq!(d.store.get_record("default#phase1").unwrap().status, "done");
}
