#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Work order 3 item 4: the additive UI fields G1-G5 of
//! app/docs/UI_API_REQUESTS.md (ui/U8). One test per field; fields are absent
//! when the association or the data is unavailable.

use hboard::api::server::{router, summary_hash, ApiState};
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Approval, Event, Hold, Record, Step, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

struct D {
    base: String,
    store: Arc<SqliteStore>,
    ui_secret: String,
}

fn record(id: &str, kind: &str, status: &str, title: &str) -> Record {
    Record {
        id: id.into(),
        project: "default".into(),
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
    }
}

fn step(id: &str, record_id: &str, flow_index: i64, state: &str) -> Step {
    Step {
        id: id.into(),
        run_id: format!("run-{}", record_id),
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

async fn start() -> D {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(
        &std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("examples/hboard"),
    )
    .unwrap();
    let engine = Arc::new(Engine::new(
        store.clone(),
        clock.clone(),
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    ));
    store
        .create_agent(&Agent {
            id: "b".into(),
            role: "builder".into(),
            machine: "m".into(),
            token_hash: hash_token("b-tok"),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
        })
        .unwrap();
    // Records: one with steps+approval+hold, two plain ones for pagination,
    // one with no steps at all.
    store
        .create_record(&record(
            "default#1",
            "task",
            "on_hold",
            "Publish the release notes",
        ))
        .unwrap();
    store
        .create_record(&record("default#2", "task", "open", "Second"))
        .unwrap();
    store
        .create_record(&record("default#3", "task", "open", "Third"))
        .unwrap();
    store
        .create_record(&record("default#4", "task", "open", "No steps"))
        .unwrap();
    // Holds: one record hold, one team hold (G3: team holds get no record).
    store
        .set_hold(&Hold {
            target: "default#1".into(),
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
    // An unresolved record hold (G3: no record expansion, target preserved).
    store
        .set_hold(&Hold {
            target: "default#ghost".into(),
            reason: "Missing record".into(),
            who: "owner".into(),
            since: "2026-12-01T08:40:00Z".into(),
        })
        .unwrap();
    // Steps on default#1 (flow order 3 then 1 to prove ordering) and an
    // approval on the gate step.
    store
        .create_step(&step("s-gate", "default#1", 3, "awaiting_approval"))
        .unwrap();
    store
        .create_step(&step("s-build", "default#1", 1, "accepted"))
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
    // Events for G2/G5: a request_approval event carrying the approval id in
    // result_json, plus two plain events for pagination.
    store
        .append_event(&Event {
            seq: 0, // assigned by the store
            at: "2026-12-01T08:18:00Z".into(),
            project: "default".into(),
            record_id: Some("default#1".into()),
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
                project: "default".into(),
                record_id: Some("default#1".into()),
                step_id: None,
                session_id: None,
                kind: kind.into(),
                idempotency_key: None,
                result_json: None,
            })
            .unwrap();
    }

    let ui_secret = "w3-ui-secret".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(engine, clock, ui_secret.clone());
    state.own_addr = addr.to_string();
    let app = router(Arc::new(state));
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap()
    });
    D {
        base: format!("http://{}", addr),
        store,
        ui_secret,
    }
}

fn cookie(d: &D) -> String {
    format!("hboard_ui={}", d.ui_secret)
}

async fn get_json(client: &reqwest::Client, d: &D, path: &str) -> (u16, serde_json::Value) {
    let r = client
        .get(format!("{}{}", d.base, path))
        .header("Cookie", cookie(d))
        .send()
        .await
        .unwrap();
    let status = r.status().as_u16();
    let v = r.json().await.unwrap();
    (status, v)
}

// ---------- G1: approval record and step ----------

#[tokio::test]
async fn g1_approval_expands_step_and_record_missing_association_absent() {
    let d = start().await;
    let client = reqwest::Client::new();
    let (status, v) = get_json(&client, &d, "/v1/needs-you?project=default").await;
    assert_eq!(status, 200);
    let approvals = v["approvals"].as_array().unwrap();
    assert_eq!(approvals.len(), 2);
    let a12 = approvals.iter().find(|a| a["id"] == "a12").unwrap();
    // Existing fields preserved.
    assert_eq!(a12["step_id"], "s-gate");
    assert_eq!(a12["state"], "pending");
    assert!(a12["summary_hash"].is_string());
    // G1: nested step matches step_id; record is the step's record.
    // W3-4 follow-up b: only the documented fields travel on the poll.
    assert_eq!(a12["step"]["id"], "s-gate");
    assert_eq!(a12["step"]["name"], "builder.implement");
    assert_eq!(a12["step"]["role"], "builder");
    assert_eq!(a12["step"]["flow_index"], 3);
    assert_eq!(a12["step"]["state"], "awaiting_approval");
    let step_keys: Vec<&str> = a12["step"]
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.as_str())
        .collect();
    assert_eq!(
        step_keys,
        ["flow_index", "id", "name", "role", "state"],
        "slim step keys: {step_keys:?}"
    );
    assert_eq!(a12["record"]["id"], "default#1");
    assert_eq!(a12["record"]["title"], "Publish the release notes");
    assert_eq!(a12["record"]["kind"], "task");
    assert_eq!(a12["record"]["workflow"], "coding-task");
    assert_eq!(a12["record"]["status"], "on_hold");
    let rec_keys: Vec<&str> = a12["record"]
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.as_str())
        .collect();
    assert_eq!(
        rec_keys,
        ["id", "kind", "status", "title", "workflow"],
        "slim record keys: {rec_keys:?}"
    );
    // fields_json / links_json / hold_json never travel on the poll.
    for k in [
        "fields_json",
        "links_json",
        "hold_json",
        "project",
        "version",
    ] {
        assert!(a12["record"].get(k).is_none(), "record.{k} present: {a12}");
    }
    for k in [
        "payload_json",
        "lease_owner",
        "record_id",
        "run_id",
        "attempt",
    ] {
        assert!(a12["step"].get(k).is_none(), "step.{k} present: {a12}");
    }
    // The orphan approval keeps its fields but has no step/record keys.
    let a13 = approvals.iter().find(|a| a["id"] == "a13").unwrap();
    assert_eq!(a13["step_id"], "s-missing");
    assert!(a13.get("step").is_none(), "{a13}");
    assert!(a13.get("record").is_none(), "{a13}");
}

// ---------- follow-up b: absent-when-unavailable on the slim projections ----------

#[test]
fn slim_projections_omit_fields_when_unavailable() {
    use hboard::api::server::{slim_record, slim_step};
    let mut r = record("default#9", "task", "open", "T");
    r.workflow = None;
    r.fields_json = "{}".into();
    let v = slim_record(&r);
    assert_eq!(v["id"], "default#9");
    assert_eq!(v["kind"], "task");
    assert_eq!(v["status"], "open");
    assert!(v.get("workflow").is_none(), "{v}");
    assert!(v.get("title").is_none(), "{v}");
    // Unparseable fields_json: no title, no panic.
    r.fields_json = "not json".into();
    let v = slim_record(&r);
    assert!(v.get("title").is_none(), "{v}");
    // The step projection always has exactly the five documented keys.
    let sv = slim_step(&step("s-x", "default#9", 0, "open"));
    assert_eq!(sv.as_object().unwrap().len(), 5, "{sv}");
    assert_eq!(sv["id"], "s-x");
    assert_eq!(sv["flow_index"], 0);
}

// ---------- G2: approval creation time ----------

#[tokio::test]
async fn g2_approval_created_at_stored_on_row_absent_for_older_rows() {
    let d = start().await;
    let client = reqwest::Client::new();
    let (status, v) = get_json(&client, &d, "/v1/needs-you?project=default").await;
    assert_eq!(status, 200);
    let approvals = v["approvals"].as_array().unwrap();
    let a12 = approvals.iter().find(|a| a["id"] == "a12").unwrap();
    // The fixture's request_approval event for a12 is at 2026-12-01T08:18:00Z.
    assert_eq!(a12["created_at"], "2026-12-01T08:18:00Z", "{a12}");
    // a13 has no request_approval event: the field is omitted entirely.
    let a13 = approvals.iter().find(|a| a["id"] == "a13").unwrap();
    assert!(a13.get("created_at").is_none(), "{a13}");
    // A second read returns the same value (stable).
    let (_, v2) = get_json(&client, &d, "/v1/needs-you?project=default").await;
    let a12b = v2["approvals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "a12")
        .unwrap();
    assert_eq!(a12b["created_at"], "2026-12-01T08:18:00Z");
}

// ---------- G3: record hold context ----------

#[tokio::test]
async fn g3_record_hold_expands_record_team_and_ghost_holds_do_not() {
    let d = start().await;
    let client = reqwest::Client::new();
    let (status, v) = get_json(&client, &d, "/v1/needs-you?project=default").await;
    assert_eq!(status, 200);
    let holds = v["holds"].as_array().unwrap();
    // Record hold: original target preserved, record expanded.
    let h1 = holds.iter().find(|h| h["target"] == "default#1").unwrap();
    assert_eq!(h1["reason"], "Waiting for release notes");
    assert_eq!(h1["record"]["id"], "default#1");
    // Slim projection (follow-up b): title is extracted from fields_json, and
    // the full record fields stay off the polled payload.
    assert_eq!(h1["record"]["title"], "Publish the release notes");
    assert_eq!(h1["record"]["status"], "on_hold");
    let rec_keys: Vec<&str> = h1["record"]
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.as_str())
        .collect();
    assert_eq!(
        rec_keys,
        ["id", "kind", "status", "title", "workflow"],
        "slim record keys: {rec_keys:?}"
    );
    assert!(h1["record"].get("fields_json").is_none(), "{h1}");
    assert!(h1["record"].get("hold_json").is_none(), "{h1}");
    // Team hold: no record key.
    let ht = holds.iter().find(|h| h["target"] == "team:core").unwrap();
    assert_eq!(ht["reason"], "Review staffing");
    assert!(ht.get("record").is_none(), "{ht}");
    // Unresolved record hold: target preserved, no record key.
    let hg = holds
        .iter()
        .find(|h| h["target"] == "default#ghost")
        .unwrap();
    assert!(hg.get("record").is_none(), "{hg}");
}

// ---------- G4: record steps ----------

#[tokio::test]
async fn g4_record_detail_includes_steps_in_run_flow_order() {
    let d = start().await;
    let client = reqwest::Client::new();
    // default#1 has s-build (flow 1) and s-gate (flow 3): flow order, not
    // creation order.
    let (status, v) = get_json(&client, &d, "/v1/records/default%231?project=default").await;
    assert_eq!(status, 200);
    assert_eq!(v["record"]["id"], "default#1");
    assert!(v.get("verdicts").is_some(), "verdicts preserved");
    let steps = v["steps"].as_array().unwrap();
    let ids: Vec<&str> = steps.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["s-build", "s-gate"], "flow order: {ids:?}");
    let gate = &steps[1];
    assert_eq!(gate["flow_index"], 3);
    assert_eq!(gate["name"], "builder.implement");
    assert_eq!(gate["state"], "awaiting_approval");
    assert_eq!(gate["record_id"], "default#1");
    assert_eq!(gate["run_id"], "run-default#1");
    // A record with no steps gets steps: [].
    let (status, v) = get_json(&client, &d, "/v1/records/default%234?project=default").await;
    assert_eq!(status, 200);
    assert_eq!(v["steps"].as_array().unwrap().len(), 0);
    // Missing record: unchanged 404 shape (no steps key).
    let (status, v) = get_json(&client, &d, "/v1/records/default%23nope?project=default").await;
    assert_eq!(status, 404);
    assert!(v.get("steps").is_none());
}

// ---------- G5: board and event pagination ----------

#[tokio::test]
async fn g5_board_pagination_stable_order_cursors_and_rejections() {
    let d = start().await;
    let client = reqwest::Client::new();
    // No pagination params: exact current shape (no next_after key).
    let (status, v) = get_json(&client, &d, "/v1/board?project=default").await;
    assert_eq!(status, 200);
    assert_eq!(v["records"].as_array().unwrap().len(), 4);
    assert!(v.get("next_after").is_none(), "{v}");
    // limit=2: first page in (created_at, id) order + a cursor.
    let r = client
        .get(format!("{}/v1/board", d.base))
        .query(&[("project", "default"), ("limit", "2")])
        .header("Cookie", cookie(&d))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let v: serde_json::Value = r.json().await.unwrap();
    let ids: Vec<&str> = v["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["default#1", "default#2"], "{ids:?}");
    let cursor = v["next_after"].as_str().unwrap().to_string();
    assert!(cursor.starts_with("board-default-"), "{cursor}");
    // after=cursor&limit=2: the rest, each record once overall, next_after null.
    let r = client
        .get(format!("{}/v1/board", d.base))
        .query(&[
            ("project", "default"),
            ("limit", "2"),
            ("after", cursor.as_str()),
        ])
        .header("Cookie", cookie(&d))
        .send()
        .await
        .unwrap();
    let v2: serde_json::Value = r.json().await.unwrap();
    let ids2: Vec<&str> = v2["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids2, vec!["default#3", "default#4"], "{ids2:?}");
    assert_eq!(v2["next_after"], serde_json::Value::Null);
    let mut all = ids.clone();
    all.extend(ids2);
    all.sort_unstable();
    assert_eq!(
        all,
        vec!["default#1", "default#2", "default#3", "default#4"]
    );
    // after without limit: everything after the cursor, next_after null.
    let r = client
        .get(format!("{}/v1/board", d.base))
        .query(&[("project", "default"), ("after", cursor.as_str())])
        .header("Cookie", cookie(&d))
        .send()
        .await
        .unwrap();
    let v3: serde_json::Value = r.json().await.unwrap();
    assert_eq!(v3["records"].as_array().unwrap().len(), 2);
    assert_eq!(v3["next_after"], serde_json::Value::Null);
    // Rejections: 400 for malformed cursor, wrong-project cursor, bad limit.
    for (q, code) in [
        (vec![("after", "garbage".to_string())], "bad_cursor"),
        (
            vec![("after", "board-other-default#1".to_string())],
            "wrong_project_cursor",
        ),
        (vec![("after", "events-1".to_string())], "bad_cursor"),
        (vec![("limit", "0".to_string())], "bad_limit"),
        (vec![("limit", "x".to_string())], "bad_limit"),
    ] {
        let mut query: Vec<(&str, &str)> = vec![("project", "default")];
        query.extend(q.iter().map(|(k, v)| (*k, v.as_str())));
        let r = client
            .get(format!("{}/v1/board", d.base))
            .query(&query)
            .header("Cookie", cookie(&d))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400, "{q:?}");
        let v: serde_json::Value = r.json().await.unwrap();
        assert_eq!(v["error"]["code"], code, "{q:?}: {v}");
    }
}

#[tokio::test]
async fn g5_events_pagination_since_exclusive_and_cursors() {
    let d = start().await;
    let client = reqwest::Client::new();
    // No pagination params: current shape, since still exclusive.
    let (status, v) = get_json(&client, &d, "/v1/events?project=default").await;
    assert_eq!(status, 200);
    assert_eq!(v["events"].as_array().unwrap().len(), 3);
    assert!(v.get("next_after").is_none(), "{v}");
    let (_, v) = get_json(&client, &d, "/v1/events?project=default&since=1").await;
    let seqs: Vec<i64> = v["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["seq"].as_i64().unwrap())
        .collect();
    assert_eq!(seqs, vec![2, 3], "since is exclusive: {seqs:?}");
    assert!(
        v.get("next_after").is_none(),
        "no params -> no next_after: {v}"
    );
    // since=0&limit=2: first two events ascending + next_after events-2.
    let r = client
        .get(format!("{}/v1/events", d.base))
        .query(&[("project", "default"), ("since", "0"), ("limit", "2")])
        .header("Cookie", cookie(&d))
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = r.json().await.unwrap();
    let seqs: Vec<i64> = v["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["seq"].as_i64().unwrap())
        .collect();
    assert_eq!(seqs, vec![1, 2], "{seqs:?}");
    assert_eq!(v["next_after"], "events-2", "{v}");
    // after=events-2 (same project, since=0): event 3, next_after null.
    let r = client
        .get(format!("{}/v1/events", d.base))
        .query(&[
            ("project", "default"),
            ("since", "0"),
            ("after", "events-2"),
        ])
        .header("Cookie", cookie(&d))
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = r.json().await.unwrap();
    let seqs: Vec<i64> = v["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["seq"].as_i64().unwrap())
        .collect();
    assert_eq!(seqs, vec![3], "{seqs:?}");
    assert_eq!(v["next_after"], serde_json::Value::Null);
    // Malformed cursor -> 400.
    let r = client
        .get(format!("{}/v1/events", d.base))
        .query(&[("project", "default"), ("after", "board-default-default#1")])
        .header("Cookie", cookie(&d))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    let v: serde_json::Value = r.json().await.unwrap();
    assert_eq!(v["error"]["code"], "bad_cursor", "{v}");
}

// ---------- W3-4 follow-up (a): G2 is a bounded per-row read ----------

/// The needs_you handler must not scan the project's events (the UI polls it).
/// Source-level guard: the handler body contains no list_events_since call.
#[test]
fn needs_you_handler_does_not_scan_events() {
    let src =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/api/server.rs")).unwrap();
    let start = src.find("async fn needs_you(").unwrap();
    let end = src[start..].find("\n}\n").unwrap() + start;
    let body = &src[start..end];
    assert!(
        !body.contains("list_events_since"),
        "needs_you must not scan events (W3-4 follow-up a)"
    );
}

/// Behavioral bound: with thousands of unrelated events in the project,
/// needs-you still answers the approval's stored created_at correctly.
#[tokio::test]
async fn g2_created_at_is_bounded_not_event_scanning() {
    let d = start().await;
    // 3000 unrelated events (not request_approval, different steps).
    for i in 0..3000 {
        d.store
            .append_event(&Event {
                seq: 0,
                at: format!("2026-12-01T09:{:02}:{:02}Z", (i / 60) % 60, i % 60),
                project: "default".into(),
                record_id: Some("default#2".into()),
                step_id: Some(format!("s-unrelated-{i}")),
                session_id: None,
                kind: "step.submitted".into(),
                idempotency_key: Some(format!("unrelated-{i}")),
                result_json: Some("{}".into()),
            })
            .unwrap();
    }
    let client = reqwest::Client::new();
    let t0 = std::time::Instant::now();
    let (status, v) = get_json(&client, &d, "/v1/needs-you?project=default").await;
    let elapsed = t0.elapsed();
    assert_eq!(status, 200);
    let approvals = v["approvals"].as_array().unwrap();
    let a12 = approvals.iter().find(|a| a["id"] == "a12").unwrap();
    assert_eq!(a12["created_at"], "2026-12-01T08:18:00Z", "{a12}");
    let a13 = approvals.iter().find(|a| a["id"] == "a13").unwrap();
    assert!(a13.get("created_at").is_none(), "{a13}");
    // Bounded by construction (no event read); the wall-clock check is a
    // smoke guard only, generous for slow CI: 3003 events must not be
    // parsed per call.
    assert!(elapsed < std::time::Duration::from_secs(2), "{elapsed:?}");
}
