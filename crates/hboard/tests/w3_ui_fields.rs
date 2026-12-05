#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! Work order 3 item 4: the additive UI fields G1-G5 of
//! `app/docs/UI_API_REQUESTS.md` (ui/U8).

use hboard::api::server::{router, summary_hash, ApiState};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Approval, Event, Hold, Record, Step, Store};
use hboard_sqlite::SqliteStore;
use std::sync::Arc;

struct D {
    base: String,
    client: reqwest::Client,
    project: String,
    store: Arc<SqliteStore>,
}

fn record(project: &str, id: &str, kind: &str, status: &str, title: &str) -> Record {
    Record {
        id: id.into(),
        project: project.into(),
        kind: kind.into(),
        status: status.into(),
        fields_json: serde_json::json!({"title": title, "criterion": "[test] x", "cited": []})
            .to_string(),
        links_json: "[]".into(),
        team: Some("implementation".into()),
        workflow: Some("coding-task".into()),
        run_id: None,
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "2026-11-30T00:00:00Z".into(),
        updated_at: "2026-11-30T00:00:00Z".into(),
        domains: Vec::new(),
    }
}

fn step(id: &str, record_id: &str, flow_index: i64, state: &str) -> Step {
    Step {
        id: id.into(),
        run_id: format!("run-{record_id}"),
        record_id: record_id.into(),
        flow_index,
        name: "builder.implement".into(),
        role: "builder".into(),
        team: "implementation".into(),
        state: state.into(),
        attempt: 1,
        max_attempts: 3,
        lease_owner: None,
        lease_expires_at: None,
        last_activity_at: Some("2026-12-01T08:18:00Z".into()),
        next_run_at: None,
        commit_sha: None,
        payload_json: Some("{}".into()),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "the field fixture is one setup sequence"
)]
async fn start(project: &str) -> D {
    const UI_SECRET: &str = "w3-ui-secret";
    let id = |n: &str| format!("{project}#{n}");
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(
        &std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("examples/hboard"),
    )
    .unwrap();
    let engine = Arc::new(Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: project.into(),
            ..EngineConfig::default()
        },
    ));
    // Records: one with steps+approval+hold, two plain ones for pagination,
    // one with no steps at all.
    store
        .create_record(&record(
            project,
            &id("1"),
            "task",
            "on_hold",
            "Publish the release notes",
        ))
        .unwrap();
    for (number, title) in [("4", "No steps"), ("2", "Second"), ("3", "Third")] {
        store
            .create_record(&record(project, &id(number), "task", "open", title))
            .unwrap();
    }
    // Holds: one record hold, one team hold (G3: team holds get no record).
    store
        .set_hold(&Hold {
            target: id("1"),
            reason: "Waiting for release notes".into(),
            who: "owner".into(),
            since: "2026-12-01T08:30:00Z".into(),
        })
        .unwrap();
    store
        .set_hold(&Hold {
            target: "team:core".into(),
            reason: "Review staffing".into(),
            who: "owner".into(),
            since: "2026-12-01T08:35:00Z".into(),
        })
        .unwrap();
    let mut untitled = record(project, &id("2"), "task", "open", "");
    untitled.workflow = None;
    untitled.fields_json = "{}".into();
    store.update_record(&untitled).unwrap();
    for target in [id("2"), id("ghost")] {
        store
            .set_hold(&Hold {
                target,
                reason: "Waiting for details".into(),
                who: "owner".into(),
                since: "2026-12-01T08:40:00Z".into(),
            })
            .unwrap();
    }
    // Steps on default#1 (flow order 3 then 1 to prove ordering) and an
    // approval on the gate step.
    store
        .create_step(&step("s-gate", &id("1"), 3, "awaiting_approval"))
        .unwrap();
    store
        .create_step(&step("s-build", &id("1"), 1, "accepted"))
        .unwrap();
    let summary = "Confirm the release checklist";
    store
        .create_approval(&Approval {
            id: "a12".into(),
            step_id: "s-gate".into(),
            summary: summary.into(),
            summary_hash: summary_hash(summary),
            state: "pending".into(),
            decided_by: None,
            decided_at: None,
            note: None,
            // W3-4 follow-up a: stored on the row (migration 6).
            created_at: Some("2026-12-01T08:18:00Z".into()),
        })
        .unwrap();
    // An approval whose step does not exist: expansion must be absent.
    store
        .create_approval(&Approval {
            id: "a13".into(),
            step_id: "s-missing".into(),
            summary: "orphan".into(),
            summary_hash: summary_hash("orphan"),
            state: "pending".into(),
            decided_by: None,
            decided_at: None,
            note: None,
            created_at: None,
        })
        .unwrap();
    // Use a different event time to verify the API reads the approval row.
    store
        .append_event(&Event {
            seq: 0, // assigned by the store
            at: "2026-12-01T08:18:01Z".into(),
            project: project.into(),
            record_id: Some(id("1")),
            step_id: Some("s-gate".into()),
            session_id: None,
            kind: "request_approval".into(),
            idempotency_key: None,
            result_json: Some(
                serde_json::json!({"approval_id": "a12", "step_id": "s-gate"}).to_string(),
            ),
        })
        .unwrap();
    for (seq_at, kind) in [
        ("2026-12-01T08:18:00Z", "record.filed"),
        ("2026-12-01T08:20:00Z", "step.submitted"),
    ] {
        store
            .append_event(&Event {
                seq: 0,
                at: seq_at.into(),
                project: project.into(),
                record_id: Some(id("1")),
                step_id: None,
                session_id: None,
                kind: kind.into(),
                idempotency_key: None,
                result_json: None,
            })
            .unwrap();
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(engine, clock, UI_SECRET.into());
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
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::COOKIE,
        format!("hboard_ui={UI_SECRET}").parse().unwrap(),
    );
    D {
        base: format!("http://{addr}"),
        project: project.into(),
        store,
        client: reqwest::Client::builder()
            .default_headers(headers)
            .build()
            .unwrap(),
    }
}

impl D {
    async fn get(&self, path: &str, query: &[(&str, &str)]) -> (u16, serde_json::Value) {
        let r = self
            .client
            .get(format!("{}{path}", self.base))
            .query(&[("project", self.project.as_str())])
            .query(query)
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }
}

// ---------- G1: approval record and step ----------

#[tokio::test]
async fn g1_approval_expands_step_and_record_missing_association_absent() {
    let d = start("default").await;
    let (status, v) = d.get("/v1/needs-you", &[]).await;
    assert_eq!(status, 200);
    let approvals = v.json_field("approvals").as_array().unwrap();
    assert_eq!(approvals.len(), 2);
    let a12 = approvals
        .iter()
        .find(|a| a.json_field("id") == "a12")
        .unwrap();
    // Existing fields preserved.
    assert_eq!(a12.json_field("step_id"), "s-gate");
    assert_eq!(a12.json_field("state"), "pending");
    assert!(a12.json_field("summary_hash").is_string());
    assert_eq!(
        *a12.json_field("step"),
        serde_json::json!({"id": "s-gate", "name": "builder.implement", "role": "builder",
            "flow_index": 3, "state": "awaiting_approval"})
    );
    assert_eq!(
        *a12.json_field("record"),
        serde_json::json!({"id": "default#1", "title": "Publish the release notes",
            "kind": "task", "workflow": "coding-task", "status": "on_hold", "domains": ["default"]})
    );
    // The orphan approval keeps its fields but has no step/record keys.
    let a13 = approvals
        .iter()
        .find(|a| a.json_field("id") == "a13")
        .unwrap();
    assert_eq!(a13.json_field("step_id"), "s-missing");
    assert!(a13.get("step").is_none(), "{a13}");
    assert!(a13.get("record").is_none(), "{a13}");
}

// ---------- G2: approval creation time ----------

#[tokio::test]
async fn needs_you_does_no_event_queries_with_3000_unrelated_events() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    static STATEMENTS: AtomicUsize = AtomicUsize::new(0);
    static EVENT_STATEMENTS: AtomicUsize = AtomicUsize::new(0);

    fn trace(sql: &str) {
        STATEMENTS.fetch_add(1, Relaxed);
        if sql
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|token| token.eq_ignore_ascii_case("events"))
        {
            EVENT_STATEMENTS.fetch_add(1, Relaxed);
        }
    }

    let d = start("default").await;
    d.store.trace_statements(Some(trace)).unwrap();
    let (status, before) = d.get("/v1/needs-you", &[]).await;
    d.store.trace_statements(None).unwrap();
    assert_eq!(status, 200);
    let baseline = STATEMENTS.swap(0, Relaxed);
    assert!(baseline > 0, "the route must execute SQL");
    assert_eq!(EVENT_STATEMENTS.swap(0, Relaxed), 0);

    for i in 0..3000 {
        d.store
            .append_event(&Event {
                seq: 0,
                at: "2026-12-01T09:00:00Z".into(),
                project: "default".into(),
                record_id: Some("default#2".into()),
                step_id: Some(format!("s-unrelated-{i}")),
                session_id: None,
                kind: "step.submitted".into(),
                idempotency_key: Some(format!("unrelated-{i}")),
                result_json: None,
            })
            .unwrap();
    }
    d.store.trace_statements(Some(trace)).unwrap();
    let (status, after) = d.get("/v1/needs-you", &[]).await;
    d.store.trace_statements(None).unwrap();
    assert_eq!(status, 200);
    assert_eq!(after, before);
    assert_eq!(STATEMENTS.load(Relaxed), baseline);
    assert_eq!(EVENT_STATEMENTS.load(Relaxed), 0);
}

#[tokio::test]
async fn g2_approval_created_at_stored_on_row_absent_for_older_rows() {
    let d = start("default").await;
    let (status, v) = d.get("/v1/needs-you", &[]).await;
    assert_eq!(status, 200);
    let approvals = v.json_field("approvals").as_array().unwrap();
    let a12 = approvals
        .iter()
        .find(|a| a.json_field("id") == "a12")
        .unwrap();
    // The event has a different time from the approval row.
    assert_eq!(
        a12.json_field("created_at"),
        "2026-12-01T08:18:00Z",
        "{a12}"
    );
    // Legacy approvals omit the field.
    let a13 = approvals
        .iter()
        .find(|a| a.json_field("id") == "a13")
        .unwrap();
    assert!(a13.get("created_at").is_none(), "{a13}");
    // A second read returns the same value (stable).
    let (_, v2) = d.get("/v1/needs-you", &[]).await;
    let a12b = v2
        .json_field("approvals")
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a.json_field("id") == "a12")
        .unwrap();
    assert_eq!(a12b.json_field("created_at"), "2026-12-01T08:18:00Z");
}

// ---------- G3: record hold context ----------

#[tokio::test]
async fn g3_record_hold_expands_record_team_and_ghost_holds_do_not() {
    let d = start("default").await;
    let (status, v) = d.get("/v1/needs-you", &[]).await;
    assert_eq!(status, 200);
    let holds = v.json_field("holds").as_array().unwrap();
    // Record hold: original target preserved, record expanded.
    let h1 = holds
        .iter()
        .find(|h| h.json_field("target") == "default#1")
        .unwrap();
    assert_eq!(h1.json_field("reason"), "Waiting for release notes");
    assert_eq!(h1.json_field("record").json_field("id"), "default#1");
    assert_eq!(
        h1.json_field("record").json_field("title"),
        "Publish the release notes"
    );
    assert_eq!(h1.json_field("record").json_field("status"), "on_hold");
    assert!(h1.json_field("record").get("fields_json").is_none(), "{h1}");
    let untitled = holds
        .iter()
        .find(|h| h.json_field("target") == "default#2")
        .unwrap();
    assert_eq!(
        *untitled.json_field("record"),
        serde_json::json!({
            "id": "default#2", "kind": "task", "status": "open", "domains": ["default"]
        })
    );
    // Team hold: no record key.
    let ht = holds
        .iter()
        .find(|h| h.json_field("target") == "team:core")
        .unwrap();
    assert_eq!(ht.json_field("reason"), "Review staffing");
    assert!(ht.get("record").is_none(), "{ht}");
    // Unresolved record hold: target preserved, no record key.
    let hg = holds
        .iter()
        .find(|h| h.json_field("target") == "default#ghost")
        .unwrap();
    assert!(hg.get("record").is_none(), "{hg}");
}

#[tokio::test]
async fn slim_record_omits_title_for_malformed_fields() {
    let d = start("default").await;
    let mut record = d.store.get_record("default#2").unwrap();
    record.fields_json = "not json".into();
    d.store.update_record(&record).unwrap();
    let (status, body) = d.get("/v1/needs-you", &[]).await;
    assert_eq!(status, 200);
    let hold = body
        .json_field("holds")
        .as_array()
        .unwrap()
        .iter()
        .find(|hold| hold.json_field("target") == "default#2")
        .unwrap();
    assert_eq!(
        *hold.json_field("record"),
        serde_json::json!({"id": "default#2", "kind": "task", "status": "open", "domains": ["default"]})
    );
}

// ---------- G4: record steps ----------

#[tokio::test]
async fn g4_record_detail_includes_steps_in_run_flow_order() {
    let d = start("default").await;
    // default#1 has s-build (flow 1) and s-gate (flow 3): flow order, not
    // creation order.
    let (status, v) = d.get("/v1/records/default%231", &[]).await;
    assert_eq!(status, 200);
    assert_eq!(v.json_field("record").json_field("id"), "default#1");
    assert!(v.get("verdicts").is_some(), "verdicts preserved");
    let steps = v.json_field("steps").as_array().unwrap();
    let ids: Vec<&str> = steps
        .iter()
        .map(|s| s.json_field("id").as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["s-build", "s-gate"], "flow order: {ids:?}");
    let gate = &steps.get(1).expect("in range");
    assert_eq!(gate.json_field("flow_index"), 3);
    assert_eq!(gate.json_field("name"), "builder.implement");
    assert_eq!(gate.json_field("state"), "awaiting_approval");
    assert_eq!(gate.json_field("record_id"), "default#1");
    assert_eq!(gate.json_field("run_id"), "run-default#1");
    // A record with no steps gets steps: [].
    let (status, v) = d.get("/v1/records/default%234", &[]).await;
    assert_eq!(status, 200);
    assert_eq!(v.json_field("steps").as_array().unwrap().len(), 0);
    // Missing record: unchanged 404 shape (no steps key).
    let (status, v) = d.get("/v1/records/default%23nope", &[]).await;
    assert_eq!(status, 404);
    assert!(v.get("steps").is_none());
}

// ---------- G5: pagination ----------

fn record_ids(body: &serde_json::Value) -> Vec<&str> {
    body.json_field("records")
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.json_field("id").as_str().unwrap())
        .collect()
}

fn event_seqs(body: &serde_json::Value) -> Vec<i64> {
    body.json_field("events")
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.json_field("seq").as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn g5_board_pagination_stable_order_cursors_and_rejections() {
    let d = start("default").await;
    let (status, body) = d.get("/v1/board", &[]).await;
    assert_eq!(status, 200);
    assert_eq!(record_ids(&body).len(), 4);
    assert!(body.get("next_after").is_none(), "{body}");

    let (status, first) = d.get("/v1/board", &[("limit", "2")]).await;
    assert_eq!(status, 200);
    assert_eq!(record_ids(&first), ["default#1", "default#2"]);
    let cursor = first.json_field("next_after").as_str().unwrap();

    for query in [
        vec![("limit", "2"), ("after", cursor)],
        vec![("after", cursor)],
        vec![("after", "board-default-default#2")],
    ] {
        let (status, last) = d.get("/v1/board", &query).await;
        assert_eq!(status, 200, "{last}");
        assert_eq!(record_ids(&last), ["default#3", "default#4"]);
        assert!(last.json_field("next_after").is_null(), "{last}");
    }
    for (query, code) in [
        (("after", "garbage"), "bad_cursor"),
        (("after", "board-other-default#1"), "wrong_project_cursor"),
        (("after", "board-default-default#missing"), "bad_cursor"),
        (("after", "events-1"), "bad_cursor"),
        (("limit", "0"), "bad_limit"),
        (("limit", "x"), "bad_limit"),
    ] {
        let (status, body) = d.get("/v1/board", &[query]).await;
        assert_eq!(status, 400, "{query:?}");
        assert_eq!(*body.json_field("error").json_field("code"), code, "{body}");
    }

    let (status, body) = d
        .get("/v1/board", &[("limit", "9223372036854775807")])
        .await;
    assert_eq!(status, 200);
    assert_eq!(record_ids(&body).len(), 4);
    assert!(body.json_field("next_after").is_null(), "{body}");
}

#[tokio::test]
async fn board_cursor_round_trips_for_hyphenated_project() {
    let d = start("release-train").await;
    let (status, first) = d.get("/v1/board", &[("limit", "2")]).await;
    assert_eq!(status, 200);
    assert_eq!(record_ids(&first), ["release-train#1", "release-train#2"]);
    let cursor = first.json_field("next_after").as_str().unwrap();
    let (status, last) = d.get("/v1/board", &[("after", cursor)]).await;
    assert_eq!(status, 200, "{last}");
    assert_eq!(record_ids(&last), ["release-train#3", "release-train#4"]);

    let default = start("default").await;
    let (status, body) = default.get("/v1/board", &[("after", cursor)]).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(
        body.json_field("error").json_field("code"),
        "wrong_project_cursor"
    );
}

#[tokio::test]
async fn g5_events_pagination_since_exclusive_and_cursors() {
    let d = start("default").await;
    let (status, body) = d.get("/v1/events", &[("since", "1")]).await;
    assert_eq!(status, 200);
    assert_eq!(event_seqs(&body), [2, 3]);
    assert!(body.get("next_after").is_none(), "{body}");

    let (status, first) = d.get("/v1/events", &[("limit", "1"), ("since", "1")]).await;
    assert_eq!(status, 200);
    assert_eq!(event_seqs(&first), [2]);
    assert_eq!(first.json_field("next_after"), "events-2");
    let cursor = first.json_field("next_after").as_str().unwrap();
    let (status, last) = d
        .get(
            "/v1/events",
            &[("since", "1"), ("limit", "1"), ("after", cursor)],
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(event_seqs(&last), [3]);
    assert!(last.json_field("next_after").is_null(), "{last}");

    let (status, empty) = d
        .get("/v1/events", &[("since", "3"), ("after", cursor)])
        .await;
    assert_eq!(status, 200);
    assert!(event_seqs(&empty).is_empty(), "{empty}");
    assert!(empty.json_field("next_after").is_null(), "{empty}");

    let (status, body) = d
        .get("/v1/events", &[("after", "board-default-default#1")])
        .await;
    assert_eq!(status, 400);
    assert_eq!(body.json_field("error").json_field("code"), "bad_cursor");
}

// ---------- W8-1: no per-approval query in needs-you ----------

#[tokio::test]
async fn w8_needs_you_statement_count_does_not_grow_with_approvals() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    static STATEMENTS: AtomicUsize = AtomicUsize::new(0);

    fn trace(_sql: &str) {
        STATEMENTS.fetch_add(1, Relaxed);
    }

    let d = start("default").await;
    // The fixture has two pending approvals (a12 with a step, a13 orphan).
    d.store.trace_statements(Some(trace)).unwrap();
    let (status, v) = d.get("/v1/needs-you", &[]).await;
    d.store.trace_statements(None).unwrap();
    assert_eq!(status, 200);
    assert_eq!(v.json_field("approvals").as_array().unwrap().len(), 2);
    let with_two = STATEMENTS.swap(0, Relaxed);
    assert!(with_two > 0, "the route must execute SQL");

    // Fifty more records, each with a step and a pending approval.
    for i in 0..50 {
        let rid = format!("default#w8-{i}");
        d.store
            .create_record(&record("default", &rid, "task", "open", &format!("W8 {i}")))
            .unwrap();
        d.store
            .create_step(&step(&format!("s-w8-{i}"), &rid, 1, "awaiting_approval"))
            .unwrap();
        let summary = format!("w8 summary {i}");
        d.store
            .create_approval(&Approval {
                id: format!("a-w8-{i}"),
                step_id: format!("s-w8-{i}"),
                summary: summary.clone(),
                summary_hash: summary_hash(&summary),
                state: "pending".into(),
                decided_by: None,
                decided_at: None,
                note: None,
                created_at: None,
            })
            .unwrap();
    }
    d.store.trace_statements(Some(trace)).unwrap();
    let (status, v) = d.get("/v1/needs-you", &[]).await;
    d.store.trace_statements(None).unwrap();
    assert_eq!(status, 200);
    let approvals = v.json_field("approvals").as_array().unwrap();
    assert_eq!(approvals.len(), 52, "all pending approvals are listed");
    // Every approval still expands its step and record.
    let a = approvals
        .iter()
        .find(|a| a.json_field("id") == "a-w8-7")
        .unwrap();
    assert_eq!(a.json_field("step").json_field("id"), "s-w8-7");
    assert_eq!(a.json_field("record").json_field("id"), "default#w8-7");
    let with_52 = STATEMENTS.swap(0, Relaxed);
    assert_eq!(
        with_52, with_two,
        "needs-you must not run a query per approval: {with_two} statements with 2 approvals, {with_52} with 52"
    );
}
