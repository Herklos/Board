#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! N3: questions travel from the holder to a coordinator, then to the person.

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::engine::clock::{Clock, FakeClock};
use hboard_core::engine::machine::{Engine, EngineConfig, EngineError};
use hboard_core::store::{Agent, Event, Question, Step, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn hash_token(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

fn agent(id: &str, role: &str, token: &str) -> Agent {
    Agent {
        id: id.into(),
        role: role.into(),
        machine: "laptop".into(),
        token_hash: hash_token(token),
        last_seen_at: None,
        project: String::new(),
        created_at: None,
        revoked_at: None,
        memberships: None,
    }
}

fn open(coordinator: bool) -> (Arc<Engine>, Arc<SqliteStore>, Arc<FakeClock>) {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let mut cfg = EngineConfig::default();
    if coordinator {
        cfg.role_tools.insert(
            "lead".into(),
            vec![
                "join".into(),
                "claim_next".into(),
                "read_item".into(),
                "answer_question".into(),
                "pass_up".into(),
            ],
        );
    }
    let engine = Arc::new(Engine::new(
        Arc::<SqliteStore>::clone(&store),
        Arc::<FakeClock>::clone(&clock),
        cfg,
    ));
    store
        .create_agent(&agent("builder-laptop", "builder", "builder-token"))
        .unwrap();
    if coordinator {
        store
            .create_agent(&agent("lead-laptop", "lead", "lead-token"))
            .unwrap();
    }
    let rec = hboard_core::store::Record {
        id: "default#1".into(),
        project: "default".into(),
        kind: "task".into(),
        status: "open".into(),
        fields_json: serde_json::json!({ "title": "T", "criterion": "[test] c", "cited": [] })
            .to_string(),
        links_json: "[]".into(),
        team: Some("implementation".into()),
        workflow: Some("coding-task".into()),
        run_id: Some("run-1".into()),
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "2026-11-30T00:00:00Z".into(),
        updated_at: "2026-11-30T00:00:00Z".into(),
        domains: Vec::new(),
    };
    store.create_record(&rec).unwrap();
    store
        .create_step(&Step {
            id: "step-1".into(),
            run_id: "run-1".into(),
            record_id: "default#1".into(),
            flow_index: 0,
            name: String::new(),
            role: "builder".into(),
            team: "implementation".into(),
            state: "queued".into(),
            attempt: 0,
            max_attempts: 3,
            lease_owner: None,
            lease_expires_at: None,
            last_activity_at: None,
            next_run_at: None,
            commit_sha: None,
            payload_json: None,
        })
        .unwrap();
    (engine, store, clock)
}

fn join_as(engine: &Engine, token: &str, role: &str, key: &str) -> String {
    let joined = engine
        .join(
            token,
            "test",
            "claude-sonnet",
            None,
            "implementation",
            role,
            key,
        )
        .unwrap();
    joined
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

fn hold(engine: &Engine) -> String {
    let sid = join_as(engine, "builder-token", "builder", "j-builder");
    let claimed = engine.claim_next(&sid, Some("default#1"), "c1").unwrap();
    assert_eq!(claimed.json_field("step_id"), "step-1", "{claimed}");
    sid
}

fn refusal(err: EngineError) -> String {
    match err {
        EngineError::Tool(tool) => tool.code,
        EngineError::Store(err) => panic!("store error: {err:?}"),
    }
}

fn events(store: &SqliteStore, kind: &str) -> Vec<Event> {
    store
        .list_events_since("default", 0)
        .unwrap()
        .into_iter()
        .filter(|event| event.kind == kind)
        .collect()
}

fn i15(store: &SqliteStore) -> Vec<String> {
    hboard_core::testing::check_invariants(store, "default")
        .into_iter()
        .filter(|line| line.starts_with("I15"))
        .collect()
}

fn qid(result: &serde_json::Value) -> String {
    result
        .get("question_id")
        .and_then(serde_json::Value::as_str)
        .unwrap()
        .to_string()
}

fn pin_lease(store: &SqliteStore, clock: &FakeClock, sid: &str, expires_in: i64) {
    let mut step = store.get_step("step-1").unwrap();
    step.state = "leased".into();
    step.lease_owner = Some(sid.to_string());
    step.lease_expires_at = Some(clock.plus_seconds(expires_in));
    step.last_activity_at = Some(clock.now_string());
    store.update_step(&step).unwrap();
}

async fn serve(engine: Arc<Engine>, clock: Arc<FakeClock>) -> (String, String) {
    let secret = "ui-secret-n3".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(Arc::clone(&engine), clock, secret.clone());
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
    (format!("http://{addr}"), secret)
}

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("hboard-n3-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn copy_dir(src: &Path, dst: &Path) {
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

fn run_cli(home: &Path, cwd: &Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn field<'a>(stdout: &'a str, prefix: &str) -> &'a str {
    stdout
        .lines()
        .find_map(|line| line.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("no '{prefix}' line in: {stdout}"))
}

struct StopDaemon(Option<tokio::process::Child>);

impl Drop for StopDaemon {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.start_kill();
        }
    }
}

#[test]
fn ask_reaches_coordinator_first() {
    let (engine, store, _) = open(true);
    let sid = hold(&engine);
    let asked = engine.ask(&sid, "step-1", "which file?", "ask-1").unwrap();
    assert_eq!(
        asked.get("state").and_then(serde_json::Value::as_str),
        Some("open")
    );
    assert!(store
        .list_questions_by_state("default", "passed")
        .unwrap()
        .is_empty());
    let id = qid(&asked);
    let lead = join_as(&engine, "lead-token", "lead", "j-lead");
    let answered = engine
        .answer_question(&lead, &id, "src/lib.rs", "ans-1")
        .unwrap();
    assert_eq!(
        answered.get("answer").and_then(serde_json::Value::as_str),
        Some("src/lib.rs")
    );
    let item = engine.read_item(&sid, "default#1").unwrap();
    let questions = item
        .get("questions")
        .and_then(serde_json::Value::as_array)
        .unwrap();
    assert_eq!(questions.len(), 1);
    assert_eq!(
        questions
            .first()
            .unwrap()
            .get("answer")
            .and_then(serde_json::Value::as_str),
        Some("src/lib.rs")
    );
    let ask_events = events(&store, "ask");
    assert_eq!(ask_events.len(), 1);
    let body = ask_events
        .first()
        .unwrap()
        .result_json
        .clone()
        .unwrap_or_default();
    assert!(!body.contains("which file?"));
    let answer_events = events(&store, "answer_question");
    assert_eq!(answer_events.len(), 1);
    let answer_body = answer_events
        .first()
        .unwrap()
        .result_json
        .clone()
        .unwrap_or_default();
    assert!(!answer_body.contains("src/lib.rs"));
}

#[tokio::test]
#[expect(clippy::too_many_lines, reason = "the inbox scenario is one sequence")]
async fn pass_up_reaches_person_inbox() {
    let (engine, _store, clock) = open(true);
    let sid = hold(&engine);
    let lead = join_as(&engine, "lead-token", "lead", "j-lead");
    let first = qid(&engine.ask(&sid, "step-1", "first?", "a1").unwrap());
    clock.advance(2);
    let second = qid(&engine.ask(&sid, "step-1", "second?", "a2").unwrap());
    let (base, secret) = serve(Arc::clone(&engine), Arc::clone(&clock)).await;
    let client = reqwest::Client::new();
    let before = client
        .get(format!("{base}/v1/needs-you"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .send()
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert_eq!(
        before
            .get("questions")
            .and_then(serde_json::Value::as_array)
            .unwrap()
            .len(),
        0,
        "needs-you starts with no passed questions"
    );
    engine
        .pass_up(&lead, &first, "see the person", "p1")
        .unwrap();
    engine
        .pass_up(&lead, &second, "see the person", "p2")
        .unwrap();
    clock.advance(2);
    let third = qid(&engine.ask(&sid, "step-1", "still open?", "a3").unwrap());
    let bytes = client
        .get(format!("{base}/v1/needs-you"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let inbox: serde_json::Value = serde_json::from_str(&bytes).unwrap();
    let questions_json = inbox.json_field("questions").to_string().replace(
        r#""record":{"domains":["default"],"id":"default#1","kind":"task","status":"open","title":"T","workflow":"coding-task"}"#,
        r#""record":{"id":"default#1","kind":"task","status":"open","title":"T","workflow":"coding-task","domains":["default"]}"#,
    );
    let expected = format!(
        r#"{{"approvals":[],"needs_check":[],"holds":[],"waiting_spec_rows":[],"drift":[],"questions":{questions_json},"stuck_sessions":[]}}"#
    );
    assert_eq!(bytes, expected);
    assert!(bytes.contains(r#""asked_by_role":"builder""#));
    assert!(bytes.contains(r#""pass_up_note":"see the person""#));
    let questions = inbox
        .get("questions")
        .and_then(serde_json::Value::as_array)
        .unwrap();
    assert_eq!(questions.len(), 2);
    assert!(inbox
        .get("approvals")
        .and_then(serde_json::Value::as_array)
        .is_some());
    let ids: Vec<&str> = questions
        .iter()
        .map(|row| row.get("id").and_then(serde_json::Value::as_str).unwrap())
        .collect();
    assert_eq!(ids.first().copied(), Some(first.as_str()));
    assert_eq!(ids.get(1).copied(), Some(second.as_str()));
    for row in questions {
        assert_eq!(
            row.get("kind").and_then(serde_json::Value::as_str),
            Some("question")
        );
        assert_eq!(
            row.get("state").and_then(serde_json::Value::as_str),
            Some("passed")
        );
        assert!(row.get("answer").is_none());
        assert_ne!(
            row.get("id").and_then(serde_json::Value::as_str),
            Some("default#1")
        );
    }
    assert!(!ids.contains(&third.as_str()));
    engine
        .answer_question_as_person(&first, "the first file")
        .unwrap();
    let after = client
        .get(format!("{base}/v1/needs-you"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .send()
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    let left = after
        .get("questions")
        .and_then(serde_json::Value::as_array)
        .unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(
        left.first()
            .unwrap()
            .get("id")
            .and_then(serde_json::Value::as_str),
        Some(second.as_str())
    );
    let item = engine.read_item(&sid, "default#1").unwrap();
    let all = item
        .get("questions")
        .and_then(serde_json::Value::as_array)
        .unwrap();
    assert_eq!(all.len(), 2);
    let answered = all
        .iter()
        .find(|row| row.get("id").and_then(serde_json::Value::as_str) == Some(first.as_str()))
        .unwrap();
    assert_eq!(
        answered.get("answer").and_then(serde_json::Value::as_str),
        Some("the first file")
    );
}

#[tokio::test]
async fn ask_without_coordinator_goes_to_person() {
    let (engine, _, clock) = open(false);
    let sid = hold(&engine);
    let asked = engine.ask(&sid, "step-1", "which file?", "ask-1").unwrap();
    assert_eq!(
        asked.get("state").and_then(serde_json::Value::as_str),
        Some("passed")
    );
    let (base, secret) = serve(Arc::clone(&engine), clock).await;
    let inbox = reqwest::Client::new()
        .get(format!("{base}/v1/needs-you"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .send()
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    let questions = inbox
        .get("questions")
        .and_then(serde_json::Value::as_array)
        .unwrap();
    assert_eq!(questions.len(), 1);
    assert_eq!(
        questions
            .first()
            .unwrap()
            .get("id")
            .and_then(serde_json::Value::as_str),
        Some(qid(&asked).as_str())
    );
    assert_eq!(
        questions
            .first()
            .unwrap()
            .get("question")
            .and_then(serde_json::Value::as_str),
        Some("which file?")
    );
    assert!(questions.first().unwrap().get("answer").is_none());
}

#[test]
fn answer_visible_in_read_item() {
    let (engine, _, _) = open(true);
    let sid = hold(&engine);
    let lead = join_as(&engine, "lead-token", "lead", "j-lead");
    let open_id = qid(&engine.ask(&sid, "step-1", "still open?", "a1").unwrap());
    let answered_id = qid(&engine.ask(&sid, "step-1", "which file?", "a2").unwrap());
    engine
        .answer_question(&lead, &answered_id, "src/lib.rs", "ans")
        .unwrap();
    let item = engine.read_item(&sid, "default#1").unwrap();
    let questions = item
        .get("questions")
        .and_then(serde_json::Value::as_array)
        .unwrap();
    assert_eq!(questions.len(), 1);
    assert!(questions
        .iter()
        .all(|row| row.json_field("id").as_str() != Some(open_id.as_str())));
    let answered = questions
        .iter()
        .find(|row| row.get("id").and_then(serde_json::Value::as_str) == Some(answered_id.as_str()))
        .unwrap();
    assert_eq!(
        answered.get("state").and_then(serde_json::Value::as_str),
        Some("answered")
    );
    assert_eq!(
        answered.get("answer").and_then(serde_json::Value::as_str),
        Some("src/lib.rs")
    );
}

#[test]
fn non_coordinator_cannot_answer() {
    let (engine, _, _) = open(true);
    let sid = hold(&engine);
    let id = qid(&engine.ask(&sid, "step-1", "which file?", "a1").unwrap());
    assert_eq!(
        refusal(engine.answer_question(&sid, &id, "no", "ans").unwrap_err()),
        "not_coordinator"
    );
    assert_eq!(
        refusal(engine.pass_up(&sid, &id, "note", "up").unwrap_err()),
        "not_coordinator"
    );
    assert_eq!(
        refusal(
            engine
                .answer_question(&sid, "missing", "no", "ans2")
                .unwrap_err()
        ),
        "not_coordinator"
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "the owner route checks are one sequence"
)]
async fn person_answer_requires_cookie() {
    let (engine, store, clock) = open(false);
    let when = clock.now_string();
    store
        .create_question(&Question {
            id: "q-passed".into(),
            project: "default".into(),
            record_id: "default#1".into(),
            step_id: "step-1".into(),
            asked_by_session: "sess".into(),
            asked_by_role: None,
            pass_up_note: None,
            state: "passed".into(),
            question: "which file?".into(),
            answer: None,
            answered_by: None,
            created_at: when.clone(),
            answered_at: None,
        })
        .unwrap();
    store
        .create_question(&Question {
            id: "q-open".into(),
            project: "default".into(),
            record_id: "default#1".into(),
            step_id: "step-1".into(),
            asked_by_session: "sess".into(),
            asked_by_role: None,
            pass_up_note: None,
            state: "open".into(),
            question: "hidden?".into(),
            answer: None,
            answered_by: None,
            created_at: when.clone(),
            answered_at: None,
        })
        .unwrap();
    store
        .create_question(&Question {
            id: "q-big".into(),
            project: "default".into(),
            record_id: "default#1".into(),
            step_id: "step-1".into(),
            asked_by_session: "sess".into(),
            asked_by_role: None,
            pass_up_note: None,
            state: "passed".into(),
            question: "oversized target".into(),
            answer: None,
            answered_by: None,
            created_at: when,
            answered_at: None,
        })
        .unwrap();
    let (base, secret) = serve(Arc::clone(&engine), clock).await;
    let client = reqwest::Client::new();
    let no_cookie = client
        .post(format!("{base}/v1/owner/questions/answer"))
        .json(&serde_json::json!({"question_id": "q-passed", "answer": "x"}))
        .send()
        .await
        .unwrap();
    assert_eq!(no_cookie.status(), 401);
    let body = no_cookie.json::<serde_json::Value>().await.unwrap();
    assert_eq!(body.json_field("error").json_field("code"), "no_ui_cookie");
    let bearer = client
        .post(format!("{base}/v1/owner/questions/answer"))
        .header("Authorization", "Bearer builder-token")
        .json(&serde_json::json!({"question_id": "q-passed", "answer": "x"}))
        .send()
        .await
        .unwrap();
    assert_eq!(bearer.status(), 403);
    let body = bearer.json::<serde_json::Value>().await.unwrap();
    assert_eq!(
        body.json_field("error").json_field("code"),
        "wrong_credential"
    );
    let empty = client
        .post(format!("{base}/v1/owner/questions/answer"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(empty.status(), 400);
    let body = empty.json::<serde_json::Value>().await.unwrap();
    assert_eq!(body.json_field("error").json_field("code"), "bad_answer");
    let listed = client
        .get(format!("{base}/v1/owner/questions"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .send()
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    let rows = listed
        .get("questions")
        .and_then(serde_json::Value::as_array)
        .unwrap();
    let ids: Vec<&str> = rows
        .iter()
        .map(|row| row.get("id").and_then(serde_json::Value::as_str).unwrap())
        .collect();
    assert!(ids.contains(&"q-passed"));
    assert!(ids.contains(&"q-big"));
    assert!(!ids.contains(&"q-open"));
    assert!(rows.iter().all(|row| row.get("answer").is_none()));
    let too_big = client
        .post(format!("{base}/v1/owner/questions/answer"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .json(&serde_json::json!({"question_id": "q-big", "answer": "z".repeat(8193)}))
        .send()
        .await
        .unwrap();
    assert_eq!(too_big.status(), 413);
    let body = too_big.json::<serde_json::Value>().await.unwrap();
    assert_eq!(body.json_field("error").json_field("code"), "too_large");
    let ok = client
        .post(format!("{base}/v1/owner/questions/answer"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .json(&serde_json::json!({"question_id": "q-passed", "answer": "src/lib.rs"}))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), 200);
    let body = ok.json::<serde_json::Value>().await.unwrap();
    assert_eq!(
        body.get("answer").and_then(serde_json::Value::as_str),
        Some("src/lib.rs")
    );
    assert_eq!(
        body.get("answered_by").and_then(serde_json::Value::as_str),
        Some("person")
    );
}

#[test]
fn question_calls_are_idempotent() {
    let (engine, store, _) = open(false);
    let sid = hold(&engine);
    let first = engine.ask(&sid, "step-1", "which file?", "ask-1").unwrap();
    let second = engine.ask(&sid, "step-1", "other words", "ask-1").unwrap();
    assert_eq!(first, second);
    assert_eq!(events(&store, "ask").len(), 1);
    let body = events(&store, "ask")
        .first()
        .unwrap()
        .result_json
        .clone()
        .unwrap_or_default();
    assert!(!body.contains("which file?"));
    let id = qid(&first);
    let answered = engine.answer_question_as_person(&id, "src/lib.rs").unwrap();
    let replay = engine.answer_question_as_person(&id, "elsewhere").unwrap();
    assert_eq!(answered, replay);
    assert_eq!(
        answered.get("answer").and_then(serde_json::Value::as_str),
        Some("src/lib.rs")
    );
    assert_eq!(events(&store, "answer_question").len(), 1);
    let stored = events(&store, "answer_question")
        .first()
        .unwrap()
        .result_json
        .clone()
        .unwrap_or_default();
    assert!(!stored.contains("src/lib.rs"));
    assert!(events(&store, "answer_question")
        .first()
        .unwrap()
        .session_id
        .is_none());
}

#[test]
fn person_answer_replay_returns_the_first_answer() {
    let (engine, store, _) = open(false);
    let sid = hold(&engine);
    let id = qid(&engine.ask(&sid, "step-1", "which file?", "ask-1").unwrap());
    let first = engine.answer_question_as_person(&id, "CANARY").unwrap();
    let second = engine
        .answer_question_as_person(&id, &"x".repeat(9000))
        .unwrap();
    assert_eq!(first, second);
    assert_eq!(
        second.get("answer").and_then(serde_json::Value::as_str),
        Some("CANARY")
    );
    assert_eq!(
        store.get_question(&id).unwrap().answer.as_deref(),
        Some("CANARY")
    );
    assert_eq!(events(&store, "answer_question").len(), 1);
}

#[test]
fn question_and_answer_byte_limits() {
    let (engine, _, _) = open(false);
    let sid = hold(&engine);
    assert_eq!(
        refusal(
            engine
                .ask(&sid, "step-1", &"a".repeat(2049), "big")
                .unwrap_err()
        ),
        "too_large"
    );
    assert_eq!(
        refusal(engine.ask(&sid, "step-1", "", "empty").unwrap_err()),
        "bad_question"
    );
    assert_eq!(
        refusal(engine.ask(&sid, "step-1", "\u{0001}", "ctrl").unwrap_err()),
        "bad_question"
    );
    let asked = engine
        .ask(&sid, "step-1", &"b".repeat(2048), "okq")
        .unwrap();
    assert_eq!(
        asked.get("state").and_then(serde_json::Value::as_str),
        Some("passed")
    );
    let id = qid(&asked);
    assert_eq!(
        refusal(engine.answer_question_as_person(&id, "").unwrap_err()),
        "bad_answer"
    );
    assert_eq!(
        refusal(
            engine
                .answer_question_as_person(&id, &"c".repeat(8193))
                .unwrap_err()
        ),
        "too_large"
    );
    let answered = engine
        .answer_question_as_person(&id, &"d".repeat(8192))
        .unwrap();
    assert_eq!(
        answered
            .get("answer")
            .and_then(serde_json::Value::as_str)
            .unwrap()
            .len(),
        8192
    );
}

#[test]
fn pass_up_note_is_limited() {
    let (engine, store, _) = open(true);
    let sid = hold(&engine);
    let lead = join_as(&engine, "lead-token", "lead", "j-lead");
    let id = qid(&engine
        .ask(&sid, "step-1", "need a person", "ask-1")
        .unwrap());
    assert_eq!(
        refusal(
            engine
                .pass_up(&lead, &id, &"n".repeat(2049), "big")
                .unwrap_err()
        ),
        "too_large"
    );
    let passed = engine.pass_up(&lead, &id, "see the person", "p1").unwrap();
    assert_eq!(
        passed.get("state").and_then(serde_json::Value::as_str),
        Some("passed")
    );
    assert!(passed.get("note").is_none());
    let row = store.get_question(&id).unwrap();
    assert_eq!(row.question, "need a person");
    assert!(row.answer.is_none());
    assert_eq!(events(&store, "pass_up").len(), 1);
    let body = events(&store, "pass_up")
        .first()
        .unwrap()
        .result_json
        .clone()
        .unwrap_or_default();
    assert!(!body.contains("see the person"));
    assert!(!body.contains("need a person"));
    let replay = engine.pass_up(&lead, &id, "other note", "p1").unwrap();
    assert_eq!(replay, passed);
    let again = engine.pass_up(&lead, &id, &"n".repeat(2049), "p2").unwrap();
    assert_eq!(
        again.get("state").and_then(serde_json::Value::as_str),
        Some("passed")
    );
    assert_eq!(events(&store, "pass_up").len(), 1);
}

#[test]
fn unanswered_cap_counts_open_and_passed() {
    for coordinator in [false, true] {
        let (engine, store, _) = open(coordinator);
        let sid = hold(&engine);
        for n in 0..5 {
            engine
                .ask(&sid, "step-1", &format!("q{n}"), &format!("k{n}"))
                .unwrap();
        }
        assert_eq!(
            refusal(engine.ask(&sid, "step-1", "q5", "k5").unwrap_err()),
            "too_large"
        );
        let first = store.list_questions_for_step("step-1").unwrap();
        let id = first.first().unwrap().id.clone();
        if coordinator {
            let lead = join_as(&engine, "lead-token", "lead", "j-lead");
            engine.answer_question(&lead, &id, "yes", "ans").unwrap();
        } else {
            engine.answer_question_as_person(&id, "yes").unwrap();
        }
        engine.ask(&sid, "step-1", "q6", "k6").unwrap();
    }
}

#[test]
fn non_holder_cannot_ask() {
    let (engine, store, _) = open(false);
    let sid = join_as(&engine, "builder-token", "builder", "j-builder");
    assert_eq!(
        refusal(
            engine
                .ask(&sid, "step-1", "which file?", "early")
                .unwrap_err()
        ),
        "not_holder"
    );
    engine.claim_next(&sid, Some("default#1"), "c1").unwrap();
    store
        .create_agent(&agent("builder-other", "builder", "other-token"))
        .unwrap();
    let other = join_as(&engine, "other-token", "builder", "j-other");
    assert_eq!(
        refusal(
            engine
                .ask(&other, "step-1", "which file?", "stolen")
                .unwrap_err()
        ),
        "not_holder"
    );
}

#[test]
fn submit_and_approval_and_reopen_withdraw_questions() {
    let (engine, store, _) = open(false);
    let sid = hold(&engine);
    let id = qid(&engine.ask(&sid, "step-1", "before submit", "aq").unwrap());
    engine
        .submit(&sid, "step-1", "abc123", "ok", "sub")
        .unwrap();
    let step = store.get_step("step-1").unwrap();
    assert_eq!(step.state, "verifying");
    assert!(step.lease_owner.is_some());
    assert_eq!(store.get_question(&id).unwrap().state, "withdrawn");
    assert!(i15(&store).is_empty(), "{:?}", i15(&store));

    let (engine, store, _) = open(false);
    let sid = hold(&engine);
    let id = qid(&engine.ask(&sid, "step-1", "before approval", "aq").unwrap());
    engine
        .request_approval(&sid, "step-1", "please approve", "ra")
        .unwrap();
    let step = store.get_step("step-1").unwrap();
    assert_eq!(step.state, "awaiting_approval");
    assert!(step.lease_owner.is_none());
    assert_eq!(store.get_question(&id).unwrap().state, "withdrawn");

    let (engine, store, clock) = open(false);
    let sid = hold(&engine);
    let id = qid(&engine.ask(&sid, "step-1", "before withdraw", "aq").unwrap());
    store
        .create_step(&Step {
            id: "step-quiet".into(),
            run_id: "run-1".into(),
            record_id: "default#1".into(),
            flow_index: 1,
            name: String::new(),
            role: "builder".into(),
            team: "implementation".into(),
            state: "leased".into(),
            attempt: 0,
            max_attempts: 3,
            lease_owner: Some(sid.clone()),
            lease_expires_at: Some(clock.plus_seconds(7200)),
            last_activity_at: Some(clock.now_string()),
            next_run_at: None,
            commit_sha: None,
            payload_json: None,
        })
        .unwrap();
    engine
        .withdraw("default#1", "done elsewhere", "w1")
        .unwrap();
    let asked = store.get_step("step-1").unwrap();
    assert_eq!(asked.state, "needs_check");
    assert!(asked.lease_owner.is_none());
    assert_eq!(store.get_question(&id).unwrap().state, "withdrawn");
    let quiet = store.get_step("step-quiet").unwrap();
    assert_eq!(quiet.state, "leased");
    assert_eq!(quiet.lease_owner.as_deref(), Some(sid.as_str()));

    let (engine, store, _) = open(false);
    let sid = hold(&engine);
    let id = qid(&engine.ask(&sid, "step-1", "before reopen", "aq").unwrap());
    engine.reopen("default#1", "trunk moved", "r1").unwrap();
    let step = store.get_step("step-1").unwrap();
    assert_eq!(step.state, "needs_check");
    assert!(step.lease_owner.is_none());
    assert_eq!(store.get_question(&id).unwrap().state, "withdrawn");
}

#[test]
fn inactivity_does_not_sweep_open_or_passed_questions() {
    for coordinator in [false, true] {
        let (engine, store, clock) = open(coordinator);
        let sid = hold(&engine);
        let asked = engine.ask(&sid, "step-1", "waiting?", "aq").unwrap();
        let expect = if coordinator { "open" } else { "passed" };
        assert_eq!(
            asked.get("state").and_then(serde_json::Value::as_str),
            Some(expect)
        );
        pin_lease(&store, &clock, &sid, 7200);
        clock.advance(2500);
        engine.tick().unwrap();
        let step = store.get_step("step-1").unwrap();
        assert_eq!(step.state, "leased", "{expect}");
        assert_eq!(events(&store, "sweep").len(), 0, "{expect}");
    }
}

#[test]
fn lease_expiry_still_sweeps_and_withdraws_questions() {
    let (engine, store, clock) = open(false);
    let sid = hold(&engine);
    let id = qid(&engine.ask(&sid, "step-1", "waiting?", "aq").unwrap());
    pin_lease(&store, &clock, &sid, -5);
    engine.tick().unwrap();
    let step = store.get_step("step-1").unwrap();
    assert_eq!(step.state, "needs_check");
    assert!(step.lease_owner.is_none());
    assert_eq!(store.get_question(&id).unwrap().state, "withdrawn");
    assert_eq!(events(&store, "sweep").len(), 1);
    assert_eq!(events(&store, "question_withdrawn").len(), 1);
    assert!(i15(&store).is_empty(), "{:?}", i15(&store));
}

#[test]
fn answered_and_withdrawn_question_invariant() {
    let (engine, store, clock) = open(false);
    let _ = engine;
    let now = clock.now_string();
    store
        .create_step(&Step {
            id: "step-leased".into(),
            run_id: "run-1".into(),
            record_id: "default#1".into(),
            flow_index: 1,
            name: String::new(),
            role: "builder".into(),
            team: "implementation".into(),
            state: "leased".into(),
            attempt: 0,
            max_attempts: 3,
            lease_owner: Some("sess".into()),
            lease_expires_at: Some(clock.plus_seconds(100)),
            last_activity_at: Some(now.clone()),
            next_run_at: None,
            commit_sha: None,
            payload_json: None,
        })
        .unwrap();
    store
        .create_step(&Step {
            id: "step-verifying".into(),
            run_id: "run-1".into(),
            record_id: "default#1".into(),
            flow_index: 2,
            name: String::new(),
            role: "builder".into(),
            team: "implementation".into(),
            state: "verifying".into(),
            attempt: 0,
            max_attempts: 3,
            lease_owner: Some("sess".into()),
            lease_expires_at: None,
            last_activity_at: Some(now.clone()),
            next_run_at: None,
            commit_sha: None,
            payload_json: None,
        })
        .unwrap();
    let row =
        |id: &str, step_id: &str, state: &str, answer: Option<&str>, by: Option<&str>| Question {
            id: id.into(),
            project: "default".into(),
            record_id: "default#1".into(),
            step_id: step_id.into(),
            asked_by_session: "sess".into(),
            asked_by_role: None,
            pass_up_note: None,
            state: state.into(),
            question: "q".into(),
            answer: answer.map(str::to_string),
            answered_by: by.map(str::to_string),
            created_at: now.clone(),
            answered_at: None,
        };
    store
        .create_question(&row("q-empty", "step-1", "answered", None, None))
        .unwrap();
    store
        .create_question(&row("q-leased", "step-leased", "withdrawn", None, None))
        .unwrap();
    store
        .create_question(&row(
            "q-verifying",
            "step-verifying",
            "withdrawn",
            None,
            None,
        ))
        .unwrap();
    let lines = i15(&store);
    assert!(
        lines.iter().any(|line| line.contains("q-empty")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|line| line.contains("q-leased")),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.contains("q-verifying")),
        "{lines:?}"
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "the CLI scenario is one sequence on a throwaway daemon"
)]
async fn questions_cli_lists_and_answers() {
    tokio::time::timeout(std::time::Duration::from_secs(90), async {
        let home = temp_dir("cli-home");
        let project = temp_dir("cli-proj");
        copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
        let roles = project.join(".hboard/roles.yaml");
        let text = std::fs::read_to_string(&roles).unwrap();
        std::fs::write(&roles, text.replace("[read, write, shell]", "[read, write, shell, coordinate]")).unwrap();
        let db_path = project.join("board.db");
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        std::fs::write(
            home.join(".hboard/daemon.yaml"),
            format!(
                "listen: 127.0.0.1:0\nsweep_interval_secs: 3600\nlease_build_minutes: 120\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
                project.display(),
                db_path.display()
            ),
        )
        .unwrap();
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .arg("daemon")
            .env("HOME", &home)
            .env("RUST_LOG", "off")
            .current_dir(&project)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut guard = StopDaemon(Some(child));
        child = guard.0.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        guard.0 = Some(child);
        let mut reader = tokio::io::BufReader::new(stdout);
        let mut line = String::new();
        {
            use tokio::io::AsyncBufReadExt as _;
            reader.read_line(&mut line).await.unwrap();
        }
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt as _;
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });
        assert!(line.starts_with("listening on "), "first line: {line:?}");
        let base = format!(
            "http://{}",
            line.trim().strip_prefix("listening on ").unwrap()
        );
        let secret_path = home.join(".hboard/ui-secret");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&secret_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "ui secret mode is {mode:o}");
        }
        let secret = std::fs::read_to_string(&secret_path).unwrap();
        let secret = secret.trim();
        let filed = run_cli(
            &home,
            &project,
            &[
                "file",
                "--url",
                &base,
                "--project",
                "default",
                "--kind",
                "task",
                "--title",
                "T",
                "--criterion",
                "[test] x",
                "--workflow",
                "coding-task",
            ],
        );
        assert!(filed.status.success(), "{}", String::from_utf8_lossy(&filed.stderr));
        let record = field(&String::from_utf8_lossy(&filed.stdout), "record: ").to_string();
        let tokened = run_cli(
            &home,
            &project,
            &["token", "create", "--role", "builder", "--machine", "m1", "--project", "default"],
        );
        assert!(tokened.status.success(), "{}", String::from_utf8_lossy(&tokened.stderr));
        let token = field(&String::from_utf8_lossy(&tokened.stdout), "token: ").to_string();
        let client = reqwest::Client::new();
        let join = client
            .post(format!("{base}/v1/call/join"))
            .header("Authorization", format!("Bearer {token}"))
            .header("Idempotency-Key", "j1")
            .json(&serde_json::json!({"harness":"test","model":"claude-sonnet","team":"implementation","role":"builder"}))
            .send()
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        let sid = join.json_field("result").json_field("session_id").as_str().unwrap().to_string();
        let claimed = client
            .post(format!("{base}/v1/call/claim_next"))
            .header("Authorization", format!("Bearer {token}"))
            .header("Idempotency-Key", "c1")
            .json(&serde_json::json!({"session_id": sid, "record_id": record}))
            .send()
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        let step_id = claimed.json_field("result").json_field("step_id").as_str().unwrap();
        let asked = client
            .post(format!("{base}/v1/call/ask"))
            .header("Authorization", format!("Bearer {token}"))
            .header("Idempotency-Key", "ask1")
            .json(&serde_json::json!({"session_id": sid, "step_id": step_id, "question": "which file?"}))
            .send()
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        assert_eq!(asked.json_field("ok"), true, "{asked}");
        let id = asked.json_field("result").json_field("question_id").as_str().unwrap().to_string();
        assert_eq!(asked.json_field("result").json_field("state"), "open");
        let passed = client.post(format!("{base}/v1/call/pass_up"))
            .bearer_auth(&token)
            .json(&serde_json::json!({"session_id": sid, "question_id": id, "note": "The check needs a path."}))
            .send().await.unwrap().json::<serde_json::Value>().await.unwrap();
        assert_eq!(passed.json_field("ok"), true, "{passed}");
        let inbox = client.get(format!("{base}/v1/needs-you"))
            .header("Cookie", format!("hboard_ui={secret}"))
            .send().await.unwrap().json::<serde_json::Value>().await.unwrap();
        let questions = inbox.json_field("questions").as_array().unwrap();
        let question = questions.first().unwrap();
        assert_eq!(question.json_field("asked_by_role"), "builder");
        assert_eq!(question.json_field("pass_up_note"), "The check needs a path.");
        let listed = run_cli(&home, &project, &["questions", "--url", &base, "list"]);
        assert!(listed.status.success(), "{}", String::from_utf8_lossy(&listed.stderr));
        let list_out = String::from_utf8_lossy(&listed.stdout);
        assert!(list_out.contains(&id), "{list_out}");
        assert!(list_out.contains("which file?"), "{list_out}");
        assert!(!list_out.contains(secret), "{list_out}");
        let answered = run_cli(
            &home,
            &project,
            &["questions", "--url", &base, "answer", &id, "--answer", "CANARY"],
        );
        assert!(answered.status.success(), "{}", String::from_utf8_lossy(&answered.stderr));
        let answer_out = String::from_utf8_lossy(&answered.stdout);
        assert!(answer_out.contains(&id), "{answer_out}");
        assert!(answer_out.contains("answered"), "{answer_out}");
        assert!(!answer_out.contains("CANARY"), "{answer_out}");
        let item = client
            .post(format!("{base}/v1/call/read_item"))
            .header("Authorization", format!("Bearer {token}"))
            .json(&serde_json::json!({"session_id": sid, "record_id": record}))
            .send()
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        let questions = item.json_field("result").json_field("questions");
        let rows = questions.as_array().unwrap();
        let row = rows.iter().find(|row| row.get("id").and_then(serde_json::Value::as_str) == Some(id.as_str())).unwrap();
        assert_eq!(row.get("answer").and_then(serde_json::Value::as_str), Some("CANARY"));
        let record_view = client.get(format!("{base}/v1/records/{}", record.replace('#', "%23")))
            .header("Cookie", format!("hboard_ui={secret}"))
            .send().await.unwrap().json::<serde_json::Value>().await.unwrap();
        assert_eq!(record_view.json_field("questions"), item.json_field("result").json_field("questions"));
        if let Some(child) = guard.0.as_mut() {
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
    })
    .await
    .expect("questions cli timed out");
}

#[test]
fn questions_cli_daemon_down_exits_2() {
    let home = temp_dir("down");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["questions", "--url", "http://127.0.0.1:1", "list"])
        .env("HOME", &home)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("hboard up"), "{err}");
}

#[test]
fn open_question_is_not_in_a_role_view() {
    let (engine, _, _) = open(true);
    let asker = hold(&engine);
    let lead = join_as(&engine, "lead-token", "lead", "lead-visibility");
    let id = qid(&engine
        .ask(&asker, "step-1", "private", "ask-visibility")
        .unwrap());
    for session in [&asker, &lead] {
        assert_eq!(
            engine
                .read_item(session, "default#1")
                .unwrap()
                .json_field("questions"),
            &serde_json::json!([])
        );
    }
    engine
        .pass_up(&lead, &id, "owner only", "up-visibility")
        .unwrap();
    assert_eq!(
        engine
            .read_item(&lead, "default#1")
            .unwrap()
            .json_field("questions"),
        &serde_json::json!([])
    );
    let asker_view = engine.read_item(&asker, "default#1").unwrap();
    assert!(!asker_view.to_string().contains("owner only"));
}

#[tokio::test]
async fn owner_record_shows_questions_in_every_state() {
    let (engine, store, clock) = open(true);
    for state in ["open", "passed", "answered", "withdrawn"] {
        store
            .create_question(&Question {
                id: state.into(),
                project: "default".into(),
                record_id: "default#1".into(),
                step_id: "step-1".into(),
                asked_by_session: "session".into(),
                asked_by_role: Some("builder".into()),
                pass_up_note: None,
                state: state.into(),
                question: format!("{state} question"),
                answer: (state == "answered").then(|| "the answer".into()),
                answered_by: (state == "answered").then(|| "person".into()),
                created_at: clock.now_string(),
                answered_at: (state == "answered").then(|| clock.now_string()),
            })
            .unwrap();
    }
    let (base, secret) = serve(engine, clock).await;
    let result = reqwest::Client::new()
        .get(format!("{base}/v1/records/default%231"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    let states = result.json_field("questions").as_array().unwrap();
    assert_eq!(
        states
            .iter()
            .map(|q| q.json_field("state").as_str().unwrap())
            .collect::<Vec<_>>(),
        ["answered", "open", "passed", "withdrawn"]
    );
    let open = states
        .iter()
        .find(|q| q.json_field("state") == "open")
        .unwrap();
    assert!(open.json_field("answer").is_null());
}

#[tokio::test]
async fn pass_up_note_is_stored_cleaned_and_shown() {
    let (engine, store, clock) = open(true);
    let asker = hold(&engine);
    let lead = join_as(&engine, "lead-token", "lead", "lead-note");
    let id = qid(&engine
        .ask(&asker, "step-1", "which path?", "ask-note")
        .unwrap());
    engine
        .pass_up(&lead, &id, "  <img onerror=canary>\0\u{001b}  ", "up-note")
        .unwrap();
    assert_eq!(
        store.get_question(&id).unwrap().pass_up_note.as_deref(),
        Some("<img onerror=canary>")
    );
    let (base, secret) = serve(engine, clock).await;
    let client = reqwest::Client::new();
    for path in ["/v1/needs-you", "/v1/owner/questions"] {
        let response = client
            .get(format!("{base}{path}"))
            .header("Cookie", format!("hboard_ui={secret}"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        let item = response
            .json_field("questions")
            .as_array()
            .unwrap()
            .first()
            .unwrap();
        assert_eq!(item.json_field("pass_up_note"), "<img onerror=canary>");
        assert_eq!(item.json_field("asked_by_role"), "builder");
    }
}

#[test]
fn pass_up_note_over_two_kib_is_refused() {
    let (engine, store, _) = open(true);
    let asker = hold(&engine);
    let lead = join_as(&engine, "lead-token", "lead", "lead-large");
    let id = qid(&engine
        .ask(&asker, "step-1", "which path?", "ask-large")
        .unwrap());
    for size in [2049, 100 * 1024] {
        let note = format!("<img onerror=canary>\0{}", "x".repeat(size));
        assert_eq!(
            refusal(engine.pass_up(&lead, &id, &note, "up-large").unwrap_err()),
            "too_large"
        );
        let row = store.get_question(&id).unwrap();
        assert_eq!(row.state, "open");
        assert!(row.pass_up_note.is_none());
    }
}

#[tokio::test]
async fn same_text_replay_is_200() {
    let (engine, _, clock) = open(false);
    let asker = hold(&engine);
    let id = qid(&engine
        .ask(&asker, "step-1", "which path?", "ask-replay")
        .unwrap());
    let (base, secret) = serve(engine, clock).await;
    let client = reqwest::Client::new();
    let mut replies = Vec::new();
    for answer in ["src/lib.rs", "src/lib.rs", "elsewhere"] {
        let reply = client
            .post(format!("{base}/v1/owner/questions/answer"))
            .header("Cookie", format!("hboard_ui={secret}"))
            .json(&serde_json::json!({"question_id": id, "answer": answer}))
            .send()
            .await
            .unwrap();
        assert_eq!(reply.status(), 200);
        replies.push(reply.json::<serde_json::Value>().await.unwrap());
    }
    assert!(replies
        .windows(2)
        .all(|pair| matches!(pair, [left, right] if left == right)));
}

#[tokio::test]
async fn withdrawn_question_still_refuses() {
    let (engine, store, clock) = open(false);
    let asker = hold(&engine);
    let id = qid(&engine
        .ask(&asker, "step-1", "which path?", "ask-withdrawn")
        .unwrap());
    let mut row = store.get_question(&id).unwrap();
    row.state = "withdrawn".into();
    store.update_question(&row).unwrap();
    let (base, secret) = serve(engine, clock).await;
    let reply = reqwest::Client::new()
        .post(format!("{base}/v1/owner/questions/answer"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .json(&serde_json::json!({"question_id": id, "answer": "too late"}))
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), 409);
    assert_eq!(
        reply
            .json::<serde_json::Value>()
            .await
            .unwrap()
            .json_field("error")
            .json_field("code"),
        "wrong_state"
    );
}
