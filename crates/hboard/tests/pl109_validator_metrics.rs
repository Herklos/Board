//! Real daemon reporting over verification history persisted by the engine.
#![allow(
    clippy::unwrap_used,
    reason = "fixture failures should stop the integration test"
)]

use hboard_core::engine::clock::RealClock;
use hboard_core::store::{Agent, Event, Record, Step, Store};
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use tokio::io::AsyncBufReadExt;

const ENDPOINT: &str = "/v1/domains/validator-metrics";

fn copy_config(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_config(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), dest).unwrap();
        }
    }
}

struct Calls<'a> {
    client: reqwest::Client,
    base: &'a str,
}

impl Calls<'_> {
    async fn call(&self, role: &str, tool: &str, key: &str, body: Value) -> Value {
        let mut response: Value = self
            .client
            .post(format!("{}/v1/call/{tool}", self.base))
            .bearer_auth(format!("fixture-{role}"))
            .header("Idempotency-Key", key)
            .json(&body)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            response.get("ok").and_then(Value::as_bool),
            Some(true),
            "{response}"
        );
        response.get_mut("result").unwrap().take()
    }
}

async fn session(store: &SqliteStore, calls: &Calls<'_>, role: &str, model: &str) -> String {
    let token = format!("fixture-{role}");
    store
        .create_agent(&Agent {
            id: role.into(),
            role: role.into(),
            machine: "fixture".into(),
            token_hash: hex::encode(Sha256::digest(token.as_bytes())),
            last_seen_at: None,
            project: "default".into(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store.set_agent_domains(role, &["code".into()]).unwrap();
    calls
        .call(
            role,
            "join",
            role,
            json!({
                "harness":"fixture", "model": model, "role": role, "team": "implementation",
            }),
        )
        .await
        .get("session_id")
        .and_then(Value::as_str)
        .unwrap()
        .to_owned()
}

async fn seed_history(db: &Path, base: &str) {
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    let calls = Calls {
        client: reqwest::Client::new(),
        base,
    };
    let builder = session(&store, &calls, "builder", "claude-sonnet").await;
    let reviewer = session(&store, &calls, "reviewer", "gpt-5").await;
    for (name, domains, submissions) in [
        (
            "catch",
            vec!["code", "product"],
            vec!["original", "changed"],
        ),
        ("reversal", vec!["code", "product"], vec!["same", "same"]),
    ] {
        let id = format!("default#{name}");
        let now = hboard_core::engine::clock::Clock::now_string(&RealClock);
        let record: Record = serde_json::from_value(json!({
            "id": id, "project": "default", "kind": "task", "status": "open",
            "fields_json": "{\"criterion\":\"[test] demo\"}", "links_json": "[]",
            "version": 1, "created_at": now, "updated_at": now, "domains": ["code"],
        }))
        .unwrap();
        store.create_record(&record).unwrap();
        let step: Step = serde_json::from_value(json!({
            "id": name, "record_id": id, "run_id": name, "flow_index": 0,
            "name": "", "role": "builder", "team": "implementation",
            "state": "queued", "attempt": 0, "max_attempts": 3,
        }))
        .unwrap();
        store.create_step(&step).unwrap();
        for (index, evidence) in submissions.iter().enumerate() {
            assert_eq!(
                calls
                    .call(
                        "builder",
                        "claim_next",
                        &format!("{name}-claim-{index}"),
                        json!({"session_id": builder, "record_id": id})
                    )
                    .await
                    .get("step_id")
                    .and_then(Value::as_str),
                Some(name),
                "{name} claim #{index} should select its step"
            );
            calls.call("builder", "submit", &format!("{name}-submit-{index}"),
                json!({"session_id": builder, "step_id": name, "commit": "abc123", "evidence": evidence})).await;
            let last = index + 1 == submissions.len();
            let decision = if last { "accept" } else { "reject" };
            let verdict = calls
                .call(
                    "reviewer",
                    "verify",
                    &format!("{name}-verify-{index}"),
                    json!({"session_id": reviewer, "step_id":name, "decision":decision,
                    "failing_clause": (!last).then_some("[test] demo")}),
                )
                .await;
            assert_eq!(
                verdict.get("decision").and_then(Value::as_str),
                Some(decision),
                "{name} verification #{index} should record {decision}"
            );
        }
        store
            .replace_record_domains(
                &id,
                &domains.into_iter().map(str::to_owned).collect::<Vec<_>>(),
            )
            .unwrap();
        if name == "catch" {
            append_fixture_event(
                &store,
                &now,
                id,
                name,
                "gate_decision",
                &json!({"state": "declined"}),
            );
        }
    }
}

fn seed_legacy_history(db: &Path) {
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    let id = "default#legacy";
    let now = hboard_core::engine::clock::Clock::now_string(&RealClock);
    let record: Record = serde_json::from_value(json!({
        "id": id, "project": "default", "kind": "task", "status": "open",
        "fields_json": "{}", "links_json": "[]", "version": 1,
        "created_at": now, "updated_at": now, "domains": ["code"],
    }))
    .unwrap();
    store.create_record(&record).unwrap();
    for (step, event, result) in [
        ("legacy-first", "verify", json!({"decision": "accept"})),
        ("legacy-retry", "submit", json!({"commit": "abc123"})),
        ("legacy-retry", "verify", json!({"decision": "reject"})),
        ("legacy-retry", "submit", json!({"commit": "abc123"})),
        ("legacy-retry", "verify", json!({"decision": "accept"})),
    ] {
        append_fixture_event(&store, &now, id.into(), step, event, &result);
    }
}

fn append_fixture_event(
    store: &dyn Store,
    at: &str,
    id: String,
    step: &str,
    kind: &str,
    result: &Value,
) {
    store
        .append_event(&Event {
            seq: 0,
            at: at.into(),
            project: "default".into(),
            record_id: Some(id),
            step_id: Some(step.into()),
            session_id: None,
            kind: kind.into(),
            idempotency_key: None,
            result_json: Some(result.to_string()),
        })
        .unwrap();
}

async fn start(home: &Path, repo: &Path) -> (tokio::process::Child, String, String) {
    let mut daemon = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", home)
        .current_dir(repo)
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdout = tokio::io::BufReader::new(daemon.stdout.take().unwrap());
    let mut line = String::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        stdout.read_line(&mut line),
    )
    .await
    .unwrap()
    .unwrap();
    let base = format!(
        "http://{}",
        line.trim().strip_prefix("listening on ").unwrap()
    );
    let secret = std::fs::read_to_string(home.join(".hboard/ui-secret")).unwrap();
    (daemon, base, secret)
}

async fn check_api(base: &str, secret: &str) -> Value {
    let client = reqwest::Client::new();
    let mut product = Value::Null;
    for (query, status, code) in [
        ("", 200, ""),
        ("domain=product", 200, ""),
        ("domain=missing", 404, "unknown_domain"),
        ("domain=code&doma%69n=product", 400, "invalid_domain_filter"),
        ("domain=code%2Cproduct", 400, "invalid_domain_filter"),
    ] {
        let response = client
            .get(format!("{base}{ENDPOINT}?{query}"))
            .header("Cookie", format!("hboard_ui={}", secret.trim()))
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status().as_u16(),
            status,
            "unexpected status for {query:?}"
        );
        let body: Value = response.json().await.unwrap();
        if status != 200 {
            assert_eq!(
                body.pointer("/error/code").and_then(Value::as_str),
                Some(code),
                "unexpected error for {query:?}"
            );
            continue;
        }
        let is_product = !query.is_empty();
        assert_eq!(
            body.get("domain").and_then(Value::as_str),
            Some(if is_product { "product" } else { "code" }),
            "unexpected domain for {query:?}"
        );
        let first = u32::from(!is_product);
        assert_eq!(
            body.get("totals"),
            Some(&json!({
                "counts": {"verdicts": 4 + 3 * first, "accepted": 2 + 2 * first,
                "rejected": 2 + first,
                    "blocked": 0, "first_pass_acceptances": first, "productive_catches": 1,
                "reversals": 1, "accepted_then_owner_rejected": 1},
                "reversal_rate": 1.0 / f64::from(2 + first),
            })),
            "unexpected metrics for {query:?}"
        );
        let days = body.get("days").and_then(Value::as_array).unwrap();
        assert_eq!(
            days.len(),
            30,
            "the report includes every UTC day for {query:?}"
        );
        for day in days {
            let counts = day.pointer("/metrics/counts").and_then(Value::as_object);
            for counter in counts.unwrap().values() {
                assert!(counter.is_u64(), "invalid daily counter for {query:?}");
            }
        }
        if is_product {
            product = body;
        }
    }
    product
}

#[tokio::test]
async fn metrics_survive_daemon_restart() {
    let home = std::env::temp_dir().join(format!("hboard-pl109-{}", std::process::id()));
    let data = home.join(".hboard");
    let repo = home.join("repo");
    std::fs::create_dir_all(&data).unwrap();
    copy_config(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hboard"),
        &repo.join(".hboard"),
    );
    let db = data.join("board.db");
    std::fs::write(data.join("daemon.yaml"), format!(
        "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
        repo.display(), db.display(),
    )).unwrap();
    seed_legacy_history(&db);
    for pass in 0..2 {
        let (mut daemon, base, secret) = start(&home, &repo).await;
        if pass == 0 {
            let legacy: Value = reqwest::Client::new()
                .get(format!("{base}{ENDPOINT}"))
                .header("Cookie", format!("hboard_ui={}", secret.trim()))
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json()
                .await
                .unwrap();
            assert_eq!(
                legacy.get("totals"),
                Some(&json!({
                    "counts": {"verdicts": 3, "accepted": 2, "rejected": 1,
                        "blocked": 0, "first_pass_acceptances": 1, "productive_catches": 0,
                        "reversals": 0, "accepted_then_owner_rejected": 0},
                    "reversal_rate": 0.0,
                })),
                "pre-existing history should count verdicts without inferring an outcome"
            );
            eprintln!("daemon legacy totals {}", legacy.get("totals").unwrap());
            seed_history(&db, &base).await;
        }
        let api = check_api(&base, &secret).await;
        let cli = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .args(["validator-metrics", "--domain", "product", "--url", &base])
            .env("HOME", &home)
            .current_dir(&repo)
            .output()
            .await
            .unwrap();
        assert!(
            cli.status.success(),
            "{}",
            String::from_utf8_lossy(&cli.stderr)
        );
        assert_eq!(serde_json::from_slice::<Value>(&cli.stdout).unwrap(), api);
        eprintln!(
            "daemon pass {pass}: API and CLI product totals {}",
            api.get("totals").unwrap()
        );
        daemon.kill().await.unwrap();
    }
    std::fs::remove_dir_all(home).unwrap();
}
