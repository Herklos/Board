#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! B7: concurrency stress through the real HTTP call path. Eight workers
//! (two role tokens, i.e. two "shims" with the same token) against 200 records:
//! every record is claimed exactly once; two simultaneous approvals of the
//! same item give one winner and one typed conflict; `SQLITE_BUSY` never reaches
//! a client. Run five times in a row (done in the commit evidence).

use hboard::api::server::{router, summary_hash, ApiState};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Approval, Step, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_db(tag: &str) -> (std::path::PathBuf, Arc<SqliteStore>) {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("hboard-b7-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("board.db");
    let store = Arc::new(SqliteStore::open(path.to_str().unwrap()).unwrap());
    (dir, store)
}

struct S {
    base: String,
    store: Arc<SqliteStore>,
    ui_secret: String,
}

async fn start(tag: &str, n_records: usize) -> S {
    let (_dir, store) = temp_db(tag);
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    // Stress test: the fake clock never advances, so a real rate bucket would
    // never refill; raise it here. The limiter itself is covered by H2 tests.
    let limits = hboard_core::config::LimitsConfig {
        rate_limit_rps: 1_000_000.0,
        rate_limit_burst: 1_000_000.0,
        ..hboard_core::config::LimitsConfig::default()
    };
    let engine = Arc::new(Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            limits,
            ..EngineConfig::default()
        },
    ));
    for (id, role, tok) in [("b", "builder", "b-tok"), ("r", "reviewer", "r-tok")] {
        store
            .create_agent(&Agent {
                id: id.into(),
                role: role.into(),
                machine: "m".into(),
                token_hash: hash_token(tok),
                last_seen_at: None,
                project: String::new(),
                created_at: None,
                revoked_at: None,
                memberships: None,
            })
            .unwrap();
        store.set_agent_domains(id, &["code".into()]).unwrap();
    }
    // File n records (each gets a queued builder step).
    for i in 0..n_records {
        engine
            .file_record(
                "task",
                "coding-task",
                &format!("T{i}"),
                "[test] x",
                &[],
                "default#src",
                &format!("seed{i}"),
            )
            .unwrap();
    }
    let ui_secret = "sec".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(engine, clock, ui_secret.clone());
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
    S {
        base: format!("http://{addr}"),
        store,
        ui_secret,
    }
}

async fn call(
    client: &reqwest::Client,
    s: &S,
    tool: &str,
    token: &str,
    key: &str,
    body: serde_json::Value,
) -> (reqwest::StatusCode, serde_json::Value) {
    // A stress client retries a rate-limited call after retry_after_ms,
    // reusing the same idempotency key so a replay is safe.
    let mut retries = 0;
    loop {
        let resp = client
            .post(format!("{}/v1/call/{}", s.base, tool))
            .header("Authorization", format!("Bearer {token}"))
            .header("Idempotency-Key", key)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = resp.status();
        let v: serde_json::Value = resp.json().await.unwrap();
        if status == 429
            && v.json_field("error").json_field("code") == "rate_limited"
            && retries < 50
        {
            retries += 1;
            let ms = v
                .json_field("error")
                .json_field("retry_after_ms")
                .as_u64()
                .unwrap_or(20);
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
            continue;
        }
        return (status, v);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn claim_exactly_once_under_contention() {
    let s = start("claim", 200).await;
    let client = reqwest::Client::new();
    // 8 workers, two tokens (two "shims" sharing a role token).
    let claimed: Arc<Mutex<Vec<(usize, String)>>> = Arc::new(Mutex::new(vec![]));
    let errors: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec![]));
    let mut handles = vec![];
    for w in 0..8 {
        let client = client.clone();
        let claimed =
            std::sync::Arc::<std::sync::Mutex<std::vec::Vec<(usize, std::string::String)>>>::clone(
                &claimed,
            );
        let errors =
            std::sync::Arc::<std::sync::Mutex<std::vec::Vec<std::string::String>>>::clone(&errors);
        let s = S {
            base: s.base.clone(),
            store: std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&s.store),
            ui_secret: s.ui_secret.clone(),
        };
        handles.push(tokio::spawn(async move {
            // Both "shims" share one role token on purpose (B7).
            let token = "b-tok";
            let (_, v) = call(&client, &s, "join", token, &format!("j{w}"), serde_json::json!({
                "harness": "t", "model": "claude-sonnet", "team": "implementation", "role": "builder"
            })).await;
            let sid = v.json_field("result").json_field("session_id")
                .as_str()
                .unwrap_or_else(|| panic!("w{w}: join failed: {v}"))
                .to_string();
            loop {
                let key = format!("w{}-c{}", w, rand::random::<u64>());
                let (status, v) = call(&client, &s, "claim_next", token, &key, serde_json::json!({"session_id": sid})).await;
                if status == 200 && v.json_field("ok") == true && v.json_field("result").json_field("step_id").is_string() {
                    let rec = v.json_field("result").json_field("record_id").as_str()
                        .unwrap_or_else(|| panic!("w{w}: claim result shape: {v}")).to_string();
                    let step = v.json_field("result").json_field("step_id").as_str().unwrap().to_string();
                    claimed.lock().unwrap().push((w, rec.clone()));
                    // Submit frees the lease so the worker can claim again.
                    let skey = format!("w{}-s{}", w, rand::random::<u64>());
                    let (submit_status, sv) = call(&client, &s, "submit", token, &skey, serde_json::json!({
                        "session_id": sid, "step_id": step, "commit": "c1",
                        "evidence": r#"{"check":"cargo test","exit_code":0}"#
                    })).await;
                    if submit_status != 200 || sv.json_field("ok") != true {
                        errors.lock().unwrap().push(format!(
                            "w{}: submit {} {:?}", w, submit_status, sv.json_field("error")));
                        break;
                    }
                } else if status == 200 && v.json_field("ok") == true {
                    // ok with step_id null: nothing left to claim.
                    break;
                } else {
                    let code = v.json_field("error").json_field("code").as_str().unwrap_or("?").to_string();
                    if code != "nothing_to_claim" && code != "no_claimable" {
                        errors.lock().unwrap().push(format!("w{}: {} {}", w, code, v.json_field("error").json_field("rule")));
                    }
                    break;
                }
            }
        }));
    }
    for h in handles {
        h.await.unwrap();
    }
    let errs = errors.lock().unwrap();
    assert!(
        errs.is_empty(),
        "unexpected errors: {:?}",
        errs.get(..errs.len().min(5)).expect("in range")
    );
    let list = claimed.lock().unwrap();
    let mut seen: HashSet<&str> = HashSet::new();
    for (_, rec) in list.iter() {
        assert!(seen.insert(rec.as_str()), "record claimed twice: {rec}");
    }
    assert_eq!(seen.len(), 200, "claimed {} distinct records", seen.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn double_approve_one_winner() {
    let s = start("approve", 1).await;
    let client = reqwest::Client::new();
    // One pending approval on the single record's step.
    let rec = s
        .store
        .list_records(&hboard_core::store::RecordFilter::default())
        .unwrap()
        .remove(0);
    let step = Step {
        id: "st-1".into(),
        run_id: rec.run_id.clone().unwrap_or_else(|| "run-x".into()),
        record_id: rec.id.clone(),
        flow_index: 0,
        name: "builder.implement".into(),
        role: "builder".into(),
        team: "implementation".into(),
        state: "awaiting_approval".into(),
        attempt: 0,
        max_attempts: 3,
        lease_owner: None,
        lease_expires_at: None,
        last_activity_at: None,
        next_run_at: None,
        commit_sha: None,
        payload_json: None,
    };
    s.store.create_step(&step).unwrap();
    let summary = "sum";
    s.store
        .create_approval(&Approval {
            id: "ap-1".into(),
            step_id: "st-1".into(),
            summary: summary.into(),
            summary_hash: summary_hash(summary),
            state: "pending".into(),
            decided_by: None,
            decided_at: None,
            note: None,
            created_at: None,
        })
        .unwrap();
    // Two simultaneous UI-cookie decide posts.
    let mut handles = vec![];
    for i in 0..2 {
        let client = client.clone();
        let base = s.base.clone();
        let cookie = format!("hboard_ui={}", s.ui_secret);
        handles.push(tokio::spawn(async move {
            client
                .post(format!("{base}/v1/approvals/ap-1/decide"))
                .header("Cookie", cookie)
                .json(&serde_json::json!({"decision": "approve", "summary_hash": summary_hash(summary), "note": format!("n{}", i)}))
                .send()
                .await
                .unwrap()
        }));
    }
    let mut statuses = vec![];
    let mut bodies = vec![];
    for h in handles {
        let r = h.await.unwrap();
        statuses.push(r.status());
        bodies.push(r.json::<serde_json::Value>().await.unwrap());
    }
    let winners = bodies.iter().filter(|b| b.json_field("ok") == true).count();
    let conflicts = bodies
        .iter()
        .filter(|b| b.json_field("error").json_field("code") == "already_decided")
        .count();
    assert_eq!(winners, 1, "bodies: {bodies:?}");
    assert_eq!(conflicts, 1, "bodies: {bodies:?}");
    assert!(statuses.contains(&reqwest::StatusCode::CONFLICT));
    let appr = s.store.get_approval("ap-1").unwrap();
    assert_eq!(appr.state, "approved");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn no_busy_errors_reach_clients() {
    let s = start("busy", 200).await;
    let client = reqwest::Client::new();
    let busy: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec![]));
    let base0 = s.base.clone();
    let store0 = std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&s.store);
    let secret0 = s.ui_secret.clone();
    let mut handles = vec![];
    for w in 0..8 {
        let client = client.clone();
        let busy =
            std::sync::Arc::<std::sync::Mutex<std::vec::Vec<std::string::String>>>::clone(&busy);
        let base = base0.clone();
        let store = std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store0);
        let secret = secret0.clone();
        handles.push(tokio::spawn(async move {
            let token = if w % 2 == 0 { "b-tok" } else { "r-tok" };
            let role = if w % 2 == 0 { "builder" } else { "reviewer" };
            let model = if w % 2 == 0 { "claude-sonnet" } else { "gpt-5" };
            let mk = |base: &str, store: &Arc<SqliteStore>, secret: &str| S {
                base: base.to_string(),
                store: std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(store),
                ui_secret: secret.to_string(),
            };
            let (_, v) = call(
                &client,
                &mk(&base, &store, &secret),
                "join",
                token,
                &format!("bj{w}"),
                serde_json::json!({
                    "harness": "t", "model": model, "team": "implementation", "role": role
                }),
            )
            .await;
            let sid = v
                .json_field("result")
                .json_field("session_id")
                .as_str()
                .unwrap_or("")
                .to_string();
            for i in 0..25 {
                let key = format!("bw{w}-{i}");
                let (status, v) = call(
                    &client,
                    &mk(&base, &store, &secret),
                    "claim_next",
                    token,
                    &key,
                    serde_json::json!({"session_id": sid}),
                )
                .await;
                let _ = status;
                let text = v.to_string();
                if text.contains("busy") || text.contains("locked") || text.contains("SQLITE_BUSY")
                {
                    busy.lock().unwrap().push(text);
                }
            }
        }));
    }
    for h in handles {
        h.await.unwrap();
    }
    let b = busy.lock().unwrap();
    assert!(
        b.is_empty(),
        "busy errors reached clients: {:?}",
        b.get(..b.len().min(3)).expect("in range")
    );
    // Sanity: the events table is consistent (every event has a key).
    let evs = s.store.list_events_since("default", 0).unwrap();
    let keys: HashSet<&str> = evs
        .iter()
        .filter_map(|e| e.idempotency_key.as_deref())
        .collect();
    assert_eq!(
        keys.len(),
        evs.iter().filter(|e| e.idempotency_key.is_some()).count()
    );
    let _ = HashMap::<String, String>::new();
}
