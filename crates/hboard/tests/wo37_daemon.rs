//! WO-37 through the daemon process: role text editing, and telemetry across a restart.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::type_complexity,
    reason = "integration tests use panics as assertions and read whole scenarios top to bottom"
)]

use hboard::JsonField;
use hboard_core::store::{Agent, Store};
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("hboard-wo37-{}-{id}", std::process::id()));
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
    root: Scratch,
    base: String,
    secret: String,
}

async fn start(root: &Scratch) -> (tokio::process::Child, String) {
    use tokio::io::AsyncBufReadExt as _;
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &root.0)
        .env("RUST_LOG", "off")
        .current_dir(root.0.join("project"))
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
    // Keep draining so the daemon never blocks on a full pipe.
    tokio::spawn(async move {
        let mut rest = String::new();
        while output.read_line(&mut rest).await.is_ok_and(|n| n > 0) {
            rest.clear();
        }
    });
    let base = format!(
        "http://{}",
        line.trim().strip_prefix("listening on ").unwrap()
    );
    (child, base)
}

async fn real_daemon(root: Scratch) -> Daemon {
    let (child, base) = start(&root).await;
    let secret = std::fs::read_to_string(root.0.join(".hboard/ui-secret"))
        .unwrap()
        .trim()
        .to_owned();
    Daemon {
        child,
        root,
        base,
        secret,
    }
}

impl Daemon {
    /// Stop the daemon and start it again over the same data directory.
    async fn restart(&mut self) {
        self.child.kill().await.unwrap();
        let (child, base) = start(&self.root).await;
        self.child = child;
        self.base = base;
    }

    fn cookie(&self) -> String {
        format!("hboard_ui={}", self.secret)
    }

    async fn get(&self, path: &str) -> Value {
        reqwest::Client::new()
            .get(format!("{}{path}", self.base))
            .header("Cookie", self.cookie())
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    fn patch_role(&self, role: &str, key: &str, body: &Value) -> reqwest::RequestBuilder {
        reqwest::Client::new()
            .patch(format!("{}/v1/roles/{role}", self.base))
            .header("Cookie", self.cookie())
            .header("Origin", &self.base)
            .header("Idempotency-Key", key)
            .json(body)
    }

    fn settings_db(&self) -> PathBuf {
        self.root.0.join(".hboard/settings.db")
    }

    fn role_events(&self) -> Vec<(String, String, String, Option<String>, Option<String>)> {
        if !self.settings_db().exists() {
            return Vec::new();
        }
        hboard_sqlite::settings::read_role_events_for_test(&self.settings_db())
            .unwrap_or_default()
            .into_iter()
            .map(|(actor, _, role, field, old, new)| (actor, role, field, old, new))
            .collect()
    }

    async fn call(&self, token: &str, tool: &str, body: Value) -> Value {
        reqwest::Client::new()
            .post(format!("{}/v1/call/{tool}", self.base))
            .bearer_auth(token)
            .header("Idempotency-Key", format!("wo37-{tool}-{body}"))
            .json(&body)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }
}

fn fixture() -> Scratch {
    let root = Scratch::new();
    let data = root.0.join(".hboard");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hboard");
    let project = root.0.join("project");
    copy_config(&example, &project.join(".hboard"));
    std::fs::create_dir(&data).unwrap();
    std::fs::write(data.join("daemon.yaml"), format!(
        "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
        project.display(), data.join("board.db").display()
    )).unwrap();
    root
}

fn seed_agents(root: &Scratch, machines: &[&str]) {
    let store = SqliteStore::open(root.0.join(".hboard/board.db").to_str().unwrap()).unwrap();
    for machine in machines {
        store
            .create_agent(&Agent {
                id: format!("builder-{machine}"),
                role: "builder".into(),
                machine: (*machine).into(),
                token_hash: hex::encode(Sha256::digest(format!("token-{machine}"))),
                last_seen_at: None,
                project: String::new(),
                created_at: None,
                revoked_at: None,
                memberships: None,
            })
            .unwrap();
        store
            .set_agent_domains(&format!("builder-{machine}"), &["code".into()])
            .unwrap();
    }
}

async fn assert_error(response: reqwest::Response, status: u16, code: &str) -> Value {
    let actual_status = response.status();
    let body: Value = response.json().await.unwrap();
    assert_eq!(actual_status, status, "{body}");
    assert_eq!(body.json_field("error").json_field("code"), code, "{body}");
    body
}

fn role<'a>(directory: &'a Value, name: &str) -> &'a Value {
    directory
        .json_field("roles")
        .as_array()
        .unwrap()
        .iter()
        .find(|role| role.json_field("name") == name)
        .unwrap()
}

#[tokio::test]
async fn role_text_edits_apply_on_top_of_the_config_and_are_audited() {
    let mut daemon = real_daemon(fixture()).await;
    let before = daemon.get("/v1/roles/builder").await;
    assert_eq!(before.json_field("sources").json_field("title"), "config");
    assert_eq!(
        before.json_field("sources").json_field("description"),
        "config"
    );
    assert_eq!(before.json_field("title"), "builder");
    assert_eq!(
        before.json_field("editable_fields"),
        &json!(["title", "description"])
    );

    let reply: Value = daemon
        .patch_role(
            "builder",
            "set",
            &json!({"title": "  Lead builder ", "description": "Ships the work."}),
        )
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reply.json_field("ok"), true);
    assert_eq!(reply.json_field("restart_required"), false);
    assert_eq!(reply.json_field("role").json_field("title"), "Lead builder");

    let after = daemon.get("/v1/roles/builder").await;
    assert_eq!(after.json_field("title"), "Lead builder");
    assert_eq!(after.json_field("description"), "Ships the work.");
    assert_eq!(after.json_field("sources").json_field("title"), "override");
    // The access boundary is exactly what the config says.
    for key in ["tools", "reads", "writes", "independent_of", "teams"] {
        assert_eq!(after.json_field(key), before.json_field(key), "{key}");
    }
    // The agent directory shows the same text.
    let directory = daemon.get("/v1/agents").await;
    assert_eq!(
        role(&directory, "builder").json_field("title"),
        "Lead builder"
    );
    assert_eq!(role(&directory, "reviewer").json_field("title"), "reviewer");
    let mut events = daemon.role_events();
    events.sort();
    assert_eq!(
        events,
        vec![
            (
                "local-ui".to_owned(),
                "builder".to_owned(),
                "description".to_owned(),
                None,
                Some("Ships the work.".to_owned())
            ),
            (
                "local-ui".to_owned(),
                "builder".to_owned(),
                "title".to_owned(),
                None,
                Some("Lead builder".to_owned())
            ),
        ]
    );

    // The override survives a restart; null removes it.
    daemon.restart().await;
    assert_eq!(
        daemon.get("/v1/roles/builder").await.json_field("title"),
        "Lead builder"
    );
    daemon
        .patch_role("builder", "reset", &json!({"title": null}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let reset = daemon.get("/v1/roles/builder").await;
    assert_eq!(reset.json_field("title"), "builder");
    assert_eq!(reset.json_field("sources").json_field("title"), "config");
    assert_eq!(
        reset.json_field("sources").json_field("description"),
        "override"
    );
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn role_patch_refuses_access_fields_and_applies_nothing() {
    let mut daemon = real_daemon(fixture()).await;
    for (key, value) in [
        ("tools", json!(["read", "write", "shell", "test"])),
        ("reads", json!(["task"])),
        ("writes", json!(["vision"])),
        ("independent_of", json!(null)),
        ("teams", json!(["implementation"])),
        ("name", json!("renamed")),
        ("skill", json!("other")),
    ] {
        let response = daemon
            .patch_role("reviewer", key, &json!({(key): value}))
            .send()
            .await
            .unwrap();
        let body = assert_error(response, 422, "role_field_not_editable").await;
        assert_eq!(body.json_field("error").json_field("key"), key);
    }
    // One editable and one refused field: the whole request is refused.
    let response = daemon
        .patch_role(
            "reviewer",
            "mixed",
            &json!({"title": "Quality gate", "tools": ["write"]}),
        )
        .send()
        .await
        .unwrap();
    assert_error(response, 422, "role_field_not_editable").await;
    let reviewer = daemon.get("/v1/roles/reviewer").await;
    assert_eq!(reviewer.json_field("title"), "reviewer");
    assert_eq!(reviewer.json_field("tools"), &json!(["read", "test"]));
    assert_eq!(reviewer.json_field("independent_of"), "builder");
    assert_eq!(daemon.role_events().len(), 0);
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn role_patch_error_codes_and_idempotency() {
    let mut daemon = real_daemon(fixture()).await;
    let long = "x".repeat(401);
    for (key, role, body, status, code) in [
        ("e1", "builder", json!({}), 400, "invalid_role_object"),
        (
            "e2",
            "builder",
            json!(["title"]),
            400,
            "invalid_role_object",
        ),
        ("e3", "builder", json!({"title": 5}), 422, "role_field_type"),
        (
            "e4",
            "builder",
            json!({"description": true}),
            422,
            "role_field_type",
        ),
        (
            "e5",
            "builder",
            json!({"description": long}),
            422,
            "role_field_length",
        ),
        (
            "e6",
            "builder",
            json!({"title": "  "}),
            422,
            "role_field_length",
        ),
        (
            "e7",
            "builder",
            json!({"title": "a\u{1b}[31mb"}),
            422,
            "role_field_invalid",
        ),
        ("e8", "nobody", json!({"title": "x"}), 404, "role_not_found"),
    ] {
        let response = daemon.patch_role(role, key, &body).send().await.unwrap();
        assert_error(response, status, code).await;
    }
    let response = reqwest::Client::new()
        .patch(format!("{}/v1/roles/builder", daemon.base))
        .header("Cookie", daemon.cookie())
        .header("Origin", &daemon.base)
        .header("Content-Type", "application/json")
        .body("{not json")
        .header("Idempotency-Key", "bad-json")
        .send()
        .await
        .unwrap();
    assert_error(response, 400, "invalid_json").await;
    let missing_key = reqwest::Client::new()
        .patch(format!("{}/v1/roles/builder", daemon.base))
        .header("Cookie", daemon.cookie())
        .header("Origin", &daemon.base)
        .json(&json!({"title": "x"}))
        .send()
        .await
        .unwrap();
    assert_error(missing_key, 400, "bad_idempotency_key").await;
    let unknown = reqwest::Client::new()
        .get(format!("{}/v1/roles/nobody", daemon.base))
        .header("Cookie", daemon.cookie())
        .send()
        .await
        .unwrap();
    assert_error(unknown, 404, "role_not_found").await;

    // A replay is accepted without a second event; a changed body under the same key conflicts.
    for _ in 0..2 {
        assert_eq!(
            daemon
                .patch_role("builder", "same", &json!({"title": "Maker"}))
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
    }
    let response = daemon
        .patch_role("builder", "same", &json!({"title": "Other"}))
        .send()
        .await
        .unwrap();
    assert_error(response, 409, "idempotency_conflict").await;
    // The same body under a different role name is a different request.
    let response = daemon
        .patch_role("reviewer", "same", &json!({"title": "Maker"}))
        .send()
        .await
        .unwrap();
    assert_error(response, 409, "idempotency_conflict").await;
    assert_eq!(daemon.role_events().len(), 1);
    assert_eq!(
        daemon.get("/v1/roles/builder").await.json_field("title"),
        "Maker"
    );
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn role_patch_requires_the_owner_credential_and_origin() {
    let mut daemon = real_daemon(fixture()).await;
    seed_agents(&daemon.root, &["laptop"]);
    let body = json!({"title": "x"});
    let client = reqwest::Client::new();
    let url = format!("{}/v1/roles/builder", daemon.base);
    let no_cookie = client
        .patch(&url)
        .header("Origin", &daemon.base)
        .header("Idempotency-Key", "a")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_error(no_cookie, 401, "no_ui_cookie").await;
    let foreign = client
        .patch(&url)
        .header("Cookie", daemon.cookie())
        .header("Origin", "https://foreign.invalid")
        .header("Idempotency-Key", "b")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_error(foreign, 403, "foreign_origin").await;
    let role_token = client
        .patch(&url)
        .bearer_auth("token-laptop")
        .header("Origin", &daemon.base)
        .header("Idempotency-Key", "c")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_error(role_token, 403, "wrong_credential").await;
    let read_without_cookie = client.get(&url).send().await.unwrap();
    assert_eq!(read_without_cookie.status(), 401);
    assert_eq!(daemon.role_events().len(), 0);
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn two_sessions_on_two_machines_across_a_daemon_restart() {
    let root = fixture();
    seed_agents(&root, &["laptop", "server"]);
    let mut daemon = real_daemon(root).await;
    let laptop = daemon
        .call(
            "token-laptop",
            "join",
            json!({"harness": "claude-code", "model": "claude-sonnet-4", "team": "implementation",
                   "role": "builder", "os": "Linux 6.8", "arch": "x86_64",
                   "harness_version": "2.1.0", "tokens_input": 900, "tokens_output": 100}),
        )
        .await;
    let server = daemon
        .call(
            "token-server",
            "join",
            json!({"harness": "codex", "model": "gpt-5", "team": "implementation", "role": "builder",
                   "os": "Darwin 24", "arch": "arm64"}),
        )
        .await;
    let laptop_session = laptop.json_field("result").json_field("session_id").clone();
    let server_session = server.json_field("result").json_field("session_id").clone();
    for _ in 0..3 {
        daemon
            .call(
                "token-laptop",
                "list_items",
                json!({"session_id": laptop_session}),
            )
            .await;
    }
    daemon
        .call(
            "token-server",
            "list_items",
            json!({"session_id": server_session}),
        )
        .await;
    tokio::time::sleep(Duration::from_millis(2200)).await;

    let identity = |directory: &Value, id: &str| -> Value {
        directory
            .json_field("identities")
            .as_array()
            .unwrap()
            .iter()
            .find(|identity| identity.json_field("id") == id)
            .unwrap()
            .clone()
    };
    let before = daemon.get("/v1/agents").await;
    let laptop_before = identity(&before, "builder-laptop");
    let server_before = identity(&before, "builder-server");
    assert_eq!(laptop_before.json_field("usage").json_field("calls_7d"), 4);
    assert_eq!(server_before.json_field("usage").json_field("calls_7d"), 2);
    assert!(laptop_before
        .json_field("uptime")
        .json_field("current_since")
        .is_string());
    assert!(server_before
        .json_field("uptime")
        .json_field("current_since")
        .is_string());
    let machine = |identity: &Value| identity.json_field("machines").as_array().unwrap()[0].clone();
    assert_eq!(machine(&laptop_before).json_field("os"), "Linux 6.8");
    assert_eq!(machine(&server_before).json_field("arch"), "arm64");
    assert_eq!(
        laptop_before.json_field("tokens"),
        &json!({"input": 900, "output": 100})
    );
    assert_eq!(server_before.get("tokens"), None);

    // Stop the daemon with the counts still in memory: shutdown must not be needed
    // for the directory read to be current, and a kill loses at most the unflushed counts.
    daemon.restart().await;
    let restarted = daemon.get("/v1/agents").await;
    let laptop_down = identity(&restarted, "builder-laptop");
    let intervals = laptop_down
        .json_field("uptime")
        .json_field("intervals")
        .as_array()
        .unwrap();
    assert_eq!(intervals.len(), 1, "{laptop_down}");
    assert!(
        intervals[0].json_field("to").is_string(),
        "restart closes the interval at the last call: {laptop_down}"
    );
    assert_eq!(
        laptop_down.json_field("uptime").json_field("current_since"),
        &Value::Null
    );
    // The directory read flushed the counts before the restart, so they survived the kill.
    assert_eq!(laptop_down.json_field("usage").json_field("calls_7d"), 4);

    // The harness comes back: a new interval opens.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    daemon
        .call(
            "token-laptop",
            "list_items",
            json!({"session_id": laptop_session}),
        )
        .await;
    let after = daemon.get("/v1/agents").await;
    let laptop_after = identity(&after, "builder-laptop");
    let server_after = identity(&after, "builder-server");
    let reopened = laptop_after
        .json_field("uptime")
        .json_field("intervals")
        .as_array()
        .unwrap();
    assert_eq!(reopened.len(), 2, "{laptop_after}");
    assert_eq!(reopened[1].json_field("to"), &Value::Null);
    assert!(laptop_after
        .json_field("uptime")
        .json_field("current_since")
        .is_string());
    assert_eq!(
        server_after
            .json_field("uptime")
            .json_field("current_since"),
        &Value::Null
    );
    // The settings and agents views keep working for old readers.
    let all = daemon.get("/v1/agents/all").await;
    assert_eq!(all.json_field("identities").as_array().unwrap().len(), 2);
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn skill_identity_survives_daemon_restart() {
    let root = fixture();
    seed_agents(&root, &["laptop"]);
    let mut daemon = real_daemon(root).await;
    let base =
        json!({"harness":"codex", "model":"gpt-5", "team":"implementation", "role":"builder"});
    let mut invalid = base.clone();
    invalid["skill"] = json!({"name":"review", "digest":"too-short"});
    let refused = daemon.call("token-laptop", "join", invalid).await;
    assert_eq!(refused["error"]["code"], "invalid_skill");
    assert!(!refused.to_string().contains("too-short"));
    let mut expected = Vec::new();
    for skill in [
        None,
        Some(json!({"name":"review-v2", "digest":"a".repeat(64)})),
        Some(json!({"name":"review-v2", "digest":"b".repeat(64)})),
    ] {
        let mut body = base.clone();
        if let Some(value) = &skill {
            body["skill"] = value.clone();
            body["tokens_input"] = json!(50);
        }
        let response = daemon.call("token-laptop", "join", body).await;
        let id = response
            .json_field("result")
            .json_field("session_id")
            .clone();
        assert!(id.is_string());
        expected.push((id, skill));
    }
    let _ = daemon.get("/v1/agents").await; // Flush join counts before the hard restart.
    daemon.restart().await;
    for path in ["/v1/agents", "/v1/agents/all"] {
        let directory = daemon.get(path).await;
        let identity = &directory["identities"][0];
        let usage = identity["usage_by_skill"].as_array().unwrap();
        assert_eq!(usage.len(), 3);
        assert_eq!(usage[0], json!({"skill":null, "calls":1}));
        for (row, (_, skill)) in usage[1..].iter().zip(&expected[1..]) {
            assert_eq!(row["skill"], *skill.as_ref().unwrap());
            assert_eq!(row["calls"], 1);
            assert_eq!(row["tokens"]["input"], 50);
        }
        let sessions = identity["projects"][0]["sessions"].as_array().unwrap();
        for (id, skill) in &expected {
            let session = sessions
                .iter()
                .find(|row| row.get("id") == Some(id))
                .unwrap();
            assert_eq!(session.get("skill"), skill.as_ref());
        }
    }
    let doctor = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .env("HOME", &daemon.root.0)
        .arg("doctor")
        .output()
        .await
        .unwrap();
    let stdout = String::from_utf8(doctor.stdout).unwrap();
    for (id, skill) in &expected {
        let id = id.as_str().unwrap();
        let line = stdout.lines().find(|line| line.contains(id)).unwrap();
        if let Some(skill) = skill {
            assert!(line.contains(&format!(
                "skill review-v2@{}",
                skill["digest"].as_str().unwrap()
            )));
        } else {
            assert!(!line.contains(" skill "));
        }
    }
    daemon.child.kill().await.unwrap();
}
