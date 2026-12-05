//! Domain usage attribution and persistence through an isolated daemon.
#![allow(
    clippy::unwrap_used,
    reason = "fixture failures should stop the integration test"
)]

use hboard_core::store::{telemetry::UsageDelta, Session, Store};
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use tokio::io::AsyncBufReadExt;

fn seed_run(store: &SqliteStore, now: &str) {
    let record = serde_json::from_value(json!({
        "id": "default#both", "project": "default", "kind": "task", "status": "open",
        "fields_json": "{}", "links_json": "[]", "version": 1,
        "created_at": now, "updated_at": now, "domains": ["code", "product"]
    }))
    .unwrap();
    store.create_record(&record).unwrap();
    let run = serde_json::from_value(json!({
        "id": "run-both", "record_id": "default#both", "workflow": "fixture",
        "yaml_snapshot": "{}", "yaml_hash": "fixture", "state": "done", "created_at": now
    }))
    .unwrap();
    store.create_run(&run).unwrap();
}

fn seed_session(store: &SqliteStore, now: &str, id: &str, domains: &[String], calls: i64) {
    let yesterday = previous_day(now);
    store
        .create_session(&Session {
            id: id.into(),
            agent_id: "fixture".into(),
            role: "executor".into(),
            team: "fixture".into(),
            harness: "fixture".into(),
            model: "fixture".into(),
            model_family: "fixture".into(),
            machine: "fixture".into(),
            joined_at: yesterday.clone(),
            last_call_at: now.into(),
            skill: None,
        })
        .unwrap();
    if !domains.is_empty() {
        store.set_session_domains("default", id, domains).unwrap();
    }
    store
        .add_usage(&[UsageDelta {
            hour: now.get(..13).unwrap().into(),
            session_id: id.into(),
            tool: "heartbeat".into(),
            calls,
        }])
        .unwrap();
    store
        .set_session_tokens_at(id, Some(2), Some(1), &yesterday)
        .unwrap();
    store
        .set_session_tokens_at(id, Some(11), Some(4), now)
        .unwrap();
}

fn previous_day(now: &str) -> String {
    hboard_core::engine::clock::format_epoch(hboard_core::engine::clock::parse_epoch(now) - 86_400)
}

fn copy_config(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let destination = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_config(&entry.path(), &destination);
        } else {
            std::fs::copy(entry.path(), destination).unwrap();
        }
    }
}

fn fixture() -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let home = std::env::temp_dir().join(format!("hboard-pl101-{}", std::process::id()));
    std::fs::create_dir(&home).unwrap();
    let data = home.join(".hboard");
    std::fs::create_dir(&data).unwrap();
    let repo = home.join("repo");
    let config = repo.join(".hboard");
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hboard");
    copy_config(&example, &config);
    let db = data.join("board.db");
    std::fs::write(
        data.join("daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            repo.display(),
            db.display()
        ),
    )
    .unwrap();
    (home, repo, db)
}

#[tokio::test]
async fn domain_usage_survives_daemon_restart() {
    let (home, repo, db) = fixture();
    let client = reqwest::Client::new();
    for pass in 0..2 {
        let mut daemon = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .arg("daemon")
            .env("HOME", &home)
            .current_dir(&repo)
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
        let now = hboard_core::engine::clock::format_epoch(
            i64::try_from(std::time::UNIX_EPOCH.elapsed().unwrap().as_secs()).unwrap(),
        );
        if pass == 0 {
            let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
            seed_session(&store, &now, "legacy-session", &[], 4);
            seed_session(&store, &now, "scoped-session", &["product".into()], 7);
            seed_run(&store, &now);
        }
        for (query, status, code) in [
            ("domain=code", 200, ""),
            ("domain=product", 200, ""),
            ("domain=missing", 404, "unknown_domain"),
            ("domain=code&domain=code", 400, "invalid_domain_filter"),
            ("domain=code%2Cmissing", 400, "invalid_domain_filter"),
        ] {
            let response = client
                .get(format!("{base}/v1/domains/usage?{query}"))
                .header("Cookie", format!("hboard_ui={}", secret.trim()))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status().as_u16(), status);
            let body: Value = response.json().await.unwrap();
            if status == 200 {
                let days = body.get("days").and_then(Value::as_object).unwrap();
                let day = days.get(now.get(..10).unwrap()).unwrap();
                assert_eq!(day.get("runs"), Some(&json!(1)));
                let calls = if query == "domain=code" { 4 } else { 7 };
                let roles =
                    json!({"executor": {"calls": calls, "tokens_input": 9, "tokens_output": 3}});
                assert_eq!(day.get("roles"), Some(&roles));
                let yesterday = previous_day(&now);
                assert_eq!(
                    days.get(yesterday.get(..10).unwrap())
                        .and_then(|day| day.get("roles")),
                    Some(&json!({"executor": {"calls": 0, "tokens_input": 2, "tokens_output": 1}}))
                );
                assert_eq!(days.len(), 30);
            } else {
                assert_eq!(
                    body.pointer("/error/code").and_then(Value::as_str),
                    Some(code)
                );
            }
        }
        if pass == 1 {
            let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
                .args(["usage", "--domain", "product", "--url", &base])
                .env("HOME", &home)
                .output()
                .await
                .unwrap();
            assert!(output.status.success());
            let body: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(body.get("domain").and_then(Value::as_str), Some("product"));
        }
        daemon.kill().await.unwrap();
    }
    std::fs::remove_dir_all(home).unwrap();
}
