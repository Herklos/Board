//! WO-28 timing settings through the daemon process.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::{parse_epoch, RealClock};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Store};
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("hboard-wo28-{}-{id}", std::process::id()));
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

async fn real_daemon(root: Scratch) -> Daemon {
    address_daemon(root, "").await
}

async fn address_daemon(root: Scratch, failpoint: &str) -> Daemon {
    use tokio::io::AsyncBufReadExt as _;
    let data = root.0.join(".hboard");
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &root.0)
        .env("RUST_LOG", "off")
        .env("HBOARD_FAILPOINT", failpoint)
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
        root,
        base,
        secret,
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
        "listen: 127.0.0.1:0\nlease_build_minutes: 120\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
        project.display(), data.join("board.db").display()
    )).unwrap();
    root
}

fn seed_builder(root: &Scratch) -> String {
    let data = root.0.join(".hboard");
    let store = Arc::new(SqliteStore::open(data.join("board.db").to_str().unwrap()).unwrap());
    store
        .create_agent(&Agent {
            id: "builder-fixture".into(),
            role: "builder".into(),
            machine: "fixture".into(),
            token_hash: hex::encode(Sha256::digest("builder-fixture-token")),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store
        .set_agent_domains("builder-fixture", &["code".into()])
        .unwrap();
    file_task(root, store, "file-fixture")
}

fn file_task(root: &Scratch, store: Arc<SqliteStore>, key: &str) -> String {
    let engine = Engine::new(
        store,
        Arc::new(RealClock),
        EngineConfig {
            board: BoardConfig::load(&root.0.join("project/.hboard")).unwrap(),
            project: "default".into(),
            ..EngineConfig::default()
        },
    );
    engine
        .file_record(
            "task",
            "coding-task",
            "Timing fixture",
            "[test] timing",
            &[],
            "default#src",
            key,
        )
        .unwrap()
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_owned()
}

async fn call(daemon: &Daemon, tool: &str, body: Value) -> Value {
    let reply: Value = reqwest::Client::new()
        .post(format!("{}/v1/call/{tool}", daemon.base))
        .bearer_auth("builder-fixture-token")
        .header("Idempotency-Key", format!("timing-{tool}-{body}"))
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reply.json_field("ok"), true, "{reply}");
    reply.json_field("result").clone()
}

#[tokio::test]
async fn override_is_applied_at_daemon_start() {
    let root = fixture();
    let record = seed_builder(&root);
    hboard_sqlite::settings::apply_changes(
        &root.0.join(".hboard/settings.db"),
        "local-ui",
        123,
        ("seed", "seed"),
        &[("lease_build_minutes", Some(17), 120)],
    )
    .unwrap();
    let mut daemon = real_daemon(root).await;
    let joined = call(&daemon, "join", json!({
        "harness": "claude-code", "model": "claude-sonnet-4", "team": "implementation", "role": "builder"
    })).await;
    let now = hboard_core::engine::clock::Clock::now_epoch(&RealClock);
    let claim = call(
        &daemon,
        "claim_next",
        json!({
            "session_id": joined.json_field("session_id"), "record_id": record
        }),
    )
    .await;
    let expires = parse_epoch(claim.json_field("lease_expires_at").as_str().unwrap());
    let after = hboard_core::engine::clock::Clock::now_epoch(&RealClock);
    assert!((now + 17 * 60..=after + 17 * 60).contains(&expires));
    daemon.child.kill().await.unwrap();
}

impl Daemon {
    async fn settings(&self) -> Value {
        reqwest::Client::new()
            .get(format!("{}/v1/settings", self.base))
            .header("Cookie", format!("hboard_ui={}", self.secret))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    fn patch(&self, key: &str, body: &Value) -> reqwest::RequestBuilder {
        reqwest::Client::new()
            .patch(format!("{}/v1/settings", self.base))
            .header("Cookie", format!("hboard_ui={}", self.secret))
            .header("Origin", &self.base)
            .header("Idempotency-Key", key)
            .json(body)
    }
}

#[tokio::test]
async fn get_settings_shows_pending_restart_only_when_value_differs_from_running() {
    let mut daemon = real_daemon(fixture()).await;
    for (request, value, pending) in [("changed", 17, true), ("same", 120, false)] {
        daemon
            .patch(request, &json!({"lease_build_minutes": value}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        let reply = daemon.settings().await;
        let timing = reply.json_field("timing").json_field("lease_build_minutes");
        assert_eq!(timing.json_field("value"), value);
        assert_eq!(timing.json_field("running_value"), 120);
        assert_eq!(timing.json_field("restart_required"), pending);
    }
    daemon.child.kill().await.unwrap();
}

impl Daemon {
    fn settings_db(&self) -> PathBuf {
        self.root.0.join(".hboard/settings.db")
    }

    fn events(&self) -> String {
        use std::fmt::Write as _;

        let audit =
            hboard_sqlite::settings::read_timing_rows_for_test(&self.settings_db()).unwrap();
        let mut events = String::new();
        for (actor, key, old, new, _, _) in audit.events {
            writeln!(events, "{actor}|{key}|{old}|{new}").unwrap();
        }
        events
    }
}

async fn assert_error(response: reqwest::Response, status: u16, code: &str) {
    let actual_status = response.status();
    let body: Value = response.json().await.unwrap();
    assert_eq!(actual_status, status, "{body}");
    assert_eq!(body.json_field("error").json_field("code"), code, "{body}");
}

#[tokio::test]
async fn patch_changes_a_listed_key_and_records_an_event() {
    let mut daemon = real_daemon(fixture()).await;
    let reply = daemon
        .patch("set", &json!({"lease_build_minutes": 17}))
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), 200);
    let settings = daemon.settings().await;
    let timing = settings
        .json_field("timing")
        .json_field("lease_build_minutes");
    assert_eq!(timing.json_field("source"), "app");
    assert_eq!(timing.json_field("value"), 17);
    assert_eq!(daemon.events(), "local-ui|lease_build_minutes|120|17\n");
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn patch_refuses_every_unlisted_key_with_its_code() {
    let mut daemon = real_daemon(fixture()).await;
    for key in [
        "listen",
        "public_url",
        "token",
        "repo_path",
        "adapter",
        "nonsense",
    ] {
        let response = daemon.patch(key, &json!({(key): 12})).send().await.unwrap();
        assert_error(response, 422, "setting_not_editable").await;
    }
    assert!(
        hboard_sqlite::settings::read_overrides(&daemon.settings_db())
            .unwrap()
            .is_empty()
    );
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn patch_is_all_or_nothing() {
    let mut daemon = real_daemon(fixture()).await;
    let response = daemon
        .patch(
            "atomic",
            &json!({"inactivity_minutes": 17, "lease_build_minutes": 0}),
        )
        .send()
        .await
        .unwrap();
    assert_error(response, 422, "setting_range").await;
    assert!(
        hboard_sqlite::settings::read_overrides(&daemon.settings_db())
            .unwrap()
            .is_empty()
    );
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn patch_requires_owner_credential_and_origin() {
    let mut daemon = real_daemon(fixture()).await;
    let body = json!({"lease_build_minutes": 17});
    for (cookie, origin, id, status) in [
        (None, daemon.base.as_str(), Some("test"), 401),
        (
            Some(daemon.secret.as_str()),
            "https://foreign.invalid",
            Some("test"),
            403,
        ),
        (
            Some(daemon.secret.as_str()),
            daemon.base.as_str(),
            None,
            400,
        ),
    ] {
        let mut request = reqwest::Client::new()
            .patch(format!("{}/v1/settings", daemon.base))
            .header("Origin", origin)
            .json(&body);
        if let Some(cookie) = cookie {
            request = request.header("Cookie", format!("hboard_ui={cookie}"));
        }
        if let Some(id) = id {
            request = request.header("Idempotency-Key", id);
        }
        assert_eq!(request.send().await.unwrap().status(), status);
    }
    assert!(
        hboard_sqlite::settings::read_overrides(&daemon.settings_db())
            .unwrap()
            .is_empty()
    );
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn reset_restores_the_file_value() {
    let mut daemon = real_daemon(fixture()).await;
    for (id, value) in [("set", json!(17)), ("reset", Value::Null)] {
        daemon
            .patch(id, &json!({"lease_build_minutes": value}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    }
    let settings = daemon.settings().await;
    let timing = settings
        .json_field("timing")
        .json_field("lease_build_minutes");
    assert_eq!(timing.json_field("source"), "file");
    assert_eq!(timing.json_field("value"), 120);
    assert!(
        hboard_sqlite::settings::read_overrides(&daemon.settings_db())
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        daemon.events(),
        "local-ui|lease_build_minutes|120|17\nlocal-ui|lease_build_minutes|17|120\n"
    );
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn replay_is_idempotent_and_changed_body_conflicts() {
    let mut daemon = real_daemon(fixture()).await;
    for _ in 0..2 {
        assert_eq!(
            daemon
                .patch("replay", &json!({"lease_build_minutes": 17}))
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
    }
    let response = daemon
        .patch("replay", &json!({"lease_build_minutes": 18}))
        .send()
        .await
        .unwrap();
    assert_error(response, 409, "idempotency_conflict").await;
    assert_eq!(daemon.events(), "local-ui|lease_build_minutes|120|17\n");
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn new_lease_uses_the_changed_duration() {
    let root = fixture();
    let first = seed_builder(&root);
    let db = root.0.join(".hboard/board.db");
    let store = Arc::new(SqliteStore::open(db.to_str().unwrap()).unwrap());
    let second = file_task(&root, Arc::clone(&store), "second-fixture");
    let mut daemon = real_daemon(root).await;
    let joined = call(&daemon, "join", json!({
        "harness": "claude-code", "model": "claude-sonnet-4", "team": "implementation", "role": "builder"
    })).await;
    let session = joined.json_field("session_id");
    let first_claim = call(
        &daemon,
        "claim_next",
        json!({"session_id": session, "record_id": first}),
    )
    .await;
    daemon
        .patch("set", &json!({"lease_build_minutes": 17}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    daemon.child.kill().await.unwrap();

    let mut restarted = real_daemon(daemon.root).await;
    let first_step = first_claim.json_field("step_id").as_str().unwrap();
    assert_eq!(
        store
            .get_step(first_step)
            .unwrap()
            .lease_expires_at
            .as_deref(),
        first_claim.json_field("lease_expires_at").as_str()
    );
    let clock: &dyn hboard_core::engine::clock::Clock = &RealClock;
    let before = clock.now_epoch();
    let second_claim = call(
        &restarted,
        "claim_next",
        json!({"session_id": session, "record_id": second}),
    )
    .await;
    let after = clock.now_epoch();
    let expires =
        |claim: &Value| parse_epoch(claim.json_field("lease_expires_at").as_str().unwrap());
    assert!((before + 17 * 60..=after + 17 * 60).contains(&expires(&second_claim)));

    let before = clock.now_epoch();
    call(
        &restarted,
        "heartbeat",
        json!({"session_id": session, "step_id": first_step}),
    )
    .await;
    let after = clock.now_epoch();
    let renewed = store
        .get_step(first_step)
        .unwrap()
        .lease_expires_at
        .unwrap();
    assert!((before + 120 * 60..=after + 120 * 60).contains(&parse_epoch(&renewed)));
    restarted.child.kill().await.unwrap();
}

fn seed_overrides(root: &Scratch, changes: &[hboard_sqlite::settings::TimingChange<'_>]) {
    hboard_sqlite::settings::apply_changes(
        &root.0.join(".hboard/settings.db"),
        "local-ui",
        123,
        ("seed", "seed"),
        changes,
    )
    .unwrap();
}

#[tokio::test]
async fn sweeper_uses_the_overridden_inactivity_window() {
    use hboard_core::engine::clock::Clock as _;
    let root = fixture();
    let record = seed_builder(&root);
    let db = root.0.join(".hboard/board.db");
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    let mut daemon = real_daemon(root).await;
    let joined = call(&daemon, "join", json!({
        "harness": "claude-code", "model": "claude-sonnet-4", "team": "implementation", "role": "builder"
    })).await;
    let claim = call(
        &daemon,
        "claim_next",
        json!({
            "session_id": joined.json_field("session_id"), "record_id": record
        }),
    )
    .await;
    let mut step = store
        .get_step(claim.json_field("step_id").as_str().unwrap())
        .unwrap();
    daemon.child.kill().await.unwrap();
    step.last_activity_at = Some(RealClock.plus_seconds(-120));
    store.update_step(&step).unwrap();
    seed_overrides(&daemon.root, &[("inactivity_minutes", Some(1), 40)]);
    let mut daemon = real_daemon(daemon.root).await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while store.get_step(&step.id).unwrap().state != "needs_check" {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn approval_order_uses_the_overridden_reminder_window() {
    use hboard_core::engine::clock::Clock as _;
    use hboard_core::store::Approval;
    let root = fixture();
    let record = seed_builder(&root);
    let db = root.0.join(".hboard/board.db");
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    let steps = store.list_steps_for_record(&record).unwrap();
    let step = steps.first().unwrap();
    for (id, age) in [("older", 7200), ("newer", 1800)] {
        store
            .create_approval(&Approval {
                id: id.into(),
                step_id: step.id.clone(),
                summary: id.into(),
                summary_hash: id.into(),
                state: "pending".into(),
                decided_by: None,
                decided_at: None,
                note: None,
                created_at: Some(RealClock.plus_seconds(-age)),
            })
            .unwrap();
    }
    seed_overrides(&root, &[("approval_reminder_hours", Some(1), 24)]);
    let mut daemon = real_daemon(root).await;
    let reply: Value = reqwest::Client::new()
        .get(format!("{}/v1/needs-you?project=default", daemon.base))
        .header("Cookie", format!("hboard_ui={}", daemon.secret))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let rows = reply.json_field("approvals").as_array().unwrap();
    assert_eq!(rows.first().unwrap().json_field("id"), "older");
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn device_session_uses_the_overridden_idle_window() {
    use hboard_core::engine::clock::Clock as _;
    use hboard_core::store::devices::{Device, DeviceStore};
    let root = fixture();
    let token = "device-fixture-token";
    let db = root.0.join(".hboard/devices.db");
    hboard_sqlite::devices::DevicesDb::open(db.to_str().unwrap())
        .unwrap()
        .create_device(&Device {
            id: "fixture".into(),
            label: "Fixture".into(),
            token_hash: hex::encode(Sha256::digest(token)),
            created_at: RealClock.plus_seconds(-172_800),
            last_seen: None,
            revoked_at: None,
        })
        .unwrap();
    seed_overrides(&root, &[("device_idle_days", Some(1), 90)]);
    let mut daemon = real_daemon(root).await;
    for _ in 0..2 {
        let response = reqwest::Client::new()
            .get(format!("{}/v1/settings", daemon.base))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        assert_error(response, 403, "device_expired").await;
    }
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn doctor_reports_an_override_that_differs_from_the_file() {
    let root = fixture();
    seed_overrides(
        &root,
        &[
            ("lease_build_minutes", Some(17), 120),
            ("inactivity_minutes", Some(40), 40),
        ],
    );
    let mut daemon = real_daemon(root).await;
    let cli = |command: &str| {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"));
        cmd.arg(command)
            .env("HOME", &daemon.root.0)
            .current_dir(daemon.root.0.join("project"));
        cmd
    };
    let doctor = cli("doctor").output().unwrap();
    let stdout = String::from_utf8(doctor.stdout).unwrap();
    assert_eq!(doctor.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("timing override lease_build_minutes = 17 (file/default 120)"),
        "{stdout}"
    );
    assert!(
        !stdout.contains("timing override inactivity_minutes"),
        "{stdout}"
    );

    let status = cli("status")
        .args(["--json", "--url", &daemon.base])
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(
        *status.json_field("timing_overrides"),
        json!([
            {"key": "lease_build_minutes", "file_value": 120, "value": 17}
        ])
    );
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn timing_settings_and_audit_exclude_secrets_paths_and_urls() {
    let root = fixture();
    seed_builder(&root);
    let url = "https://private-settings-canary.invalid";
    let path = root
        .0
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    {
        use std::io::Write as _;
        let mut yaml = std::fs::OpenOptions::new()
            .append(true)
            .open(root.0.join(".hboard/daemon.yaml"))
            .unwrap();
        writeln!(yaml, "public_url: {url}").unwrap();
    }
    let mut daemon = real_daemon(root).await;
    let request_path = "/tmp/wo28b";
    let id = format!("{url}{request_path}/{}", daemon.secret);
    daemon
        .patch(&id, &json!({"lease_build_minutes": 17}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let rejected = daemon
        .patch("rejected", &json!({"repo_path": path, "public_url": url}))
        .send()
        .await
        .unwrap();
    assert_error(rejected, 422, "setting_not_editable").await;
    let db = daemon.settings_db();
    let rows = hboard_sqlite::settings::read_timing_rows_for_test(&db).unwrap();
    assert_eq!(rows.events.len(), 1);
    assert_eq!(rows.requests.len(), 1);
    assert_eq!(rows.overrides.len(), 1);
    let bytes = std::fs::read(db).unwrap();
    let dump = String::from_utf8_lossy(&bytes);
    let timing = daemon.settings().await.json_field("timing").to_string();
    for canary in [
        daemon.secret.as_str(),
        "builder-fixture-token",
        url,
        path.as_str(),
        request_path,
    ] {
        assert!(!timing.contains(canary));
        assert!(!dump.contains(canary));
        assert!(!format!("{rows:?}").contains(canary));
    }
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn corrupt_settings_database_falls_back_to_the_file() {
    let root = fixture();
    std::fs::write(
        root.0.join(".hboard/settings.db"),
        "unreadable SQLite contents",
    )
    .unwrap();
    let mut daemon = real_daemon(root).await;
    let settings = daemon.settings().await;
    assert!(settings
        .json_field("timing_error")
        .as_str()
        .unwrap()
        .contains("could not be read"));
    let timing = settings
        .json_field("timing")
        .json_field("lease_build_minutes");
    assert_eq!(timing.json_field("value"), 120);
    assert_eq!(timing.json_field("running_value"), 120);
    assert_eq!(timing.json_field("source"), "file");
    daemon.child.kill().await.unwrap();
}

#[tokio::test]
async fn get_settings_keeps_the_owner_fields() {
    use std::io::Write as _;

    let root = fixture();
    let data = root.0.join(".hboard").canonicalize().unwrap();
    let config_dir = data.join("project-config");
    let public_url = "https://owner-settings.example";
    copy_config(&root.0.join("project/.hboard"), &config_dir);
    let daemon_config = data.join("daemon.yaml");
    {
        let mut yaml = std::fs::OpenOptions::new()
            .append(true)
            .open(&daemon_config)
            .unwrap();
        writeln!(
            yaml,
            "    config_dir: {}\npublic_url: {public_url}",
            config_dir.display()
        )
        .unwrap();
    }
    let mut daemon = real_daemon(root).await;
    let settings = daemon.settings().await;
    assert_eq!(settings.json_field("public_url"), public_url);
    assert_eq!(settings.json_field("data_dir"), data.to_str().unwrap());
    assert_eq!(
        settings.json_field("daemon_config"),
        daemon_config.to_str().unwrap()
    );
    let project = settings
        .json_field("projects")
        .as_array()
        .unwrap()
        .first()
        .unwrap();
    assert_eq!(project.json_field("name"), "default");
    assert_eq!(
        project.json_field("config_dir"),
        config_dir.to_str().unwrap()
    );
    assert_eq!(
        project.json_field("db_path"),
        data.join("board.db").to_str().unwrap()
    );
    assert!(settings
        .json_field("timing")
        .json_field("lease_build_minutes")
        .is_object());
    daemon.child.kill().await.unwrap();
}

fn ephemeral_listener() -> std::net::TcpListener {
    loop {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        if listener.local_addr().unwrap().port() != 7878 {
            return listener;
        }
    }
}

#[test]
fn init_fixed_port_refuses_invalid_and_occupied_ports_and_preserves_existing_file() {
    let root = Scratch::new();
    let project = root.0.join("project");
    std::fs::create_dir(&project).unwrap();
    let occupied = ephemeral_listener();
    let port = occupied.local_addr().unwrap().port();
    let config = root.0.join(".hboard/daemon.yaml");
    let init = |port: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .args(["init", "--port", port])
            .env("HOME", &root.0)
            .env("HBOARD_URL", format!("http://127.0.0.1:{port}"))
            .env_remove("HBOARD_TOKEN")
            .current_dir(&project)
            .output()
            .unwrap()
    };
    for invalid in ["0", "1023", "65536"] {
        let reply = init(invalid);
        assert!(!reply.status.success());
        assert!(String::from_utf8_lossy(&reply.stderr).contains("--port"));
        assert!(!config.exists());
    }
    let reply = init(&port.to_string());
    assert!(!reply.status.success());
    assert!(String::from_utf8_lossy(&reply.stderr).contains("cannot reserve daemon port"));
    assert!(!config.exists());

    drop(occupied);
    let reply = init(&port.to_string());
    assert!(reply.status.success());
    let saved = std::fs::read_to_string(&config).unwrap();
    let listen_line = saved.lines().find(|line| {
        line.split_once(':').is_some_and(|(key, value)| {
            key.trim() == "listen" && value.contains(&format!("127.0.0.1:{port}"))
        })
    });
    assert!(listen_line.is_some(), "{saved}");
    let reply = init(
        &ephemeral_listener()
            .local_addr()
            .unwrap()
            .port()
            .to_string(),
    );
    assert!(!reply.status.success());
    assert!(String::from_utf8_lossy(&reply.stderr).contains("edit the listen line"));
    assert_eq!(std::fs::read_to_string(&config).unwrap(), saved);
}

impl Daemon {
    fn patch_address(&self, key: &str, body: &Value) -> reqwest::RequestBuilder {
        reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap()
            .patch(format!("{}/v1/settings/address", self.base))
            .header("Cookie", format!("hboard_ui={}", self.secret))
            .header("Origin", &self.base)
            .header("Idempotency-Key", key)
            .json(body)
    }

    async fn save_address(&self, port: u16) -> Value {
        self.patch_address("edit", &json!({"port": port}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn address_edit_preserves_file_and_audits_once_without_restarting() {
    use std::os::unix::fs::PermissionsExt as _;

    let root = fixture();
    let path = root.0.join(".hboard/daemon.yaml");
    let running = ephemeral_listener();
    let running_port = running.local_addr().unwrap().port();
    let original = std::fs::read_to_string(&path).unwrap().replace(
        "listen: 127.0.0.1:0",
        &format!("# listener\nlisten:  '127.0.0.1:{running_port}'  # keep 127.0.0.1:0"),
    );
    std::fs::write(&path, &original).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    drop(running);
    let mut daemon = real_daemon(root).await;
    let reply = daemon
        .patch_address("same", &json!({"port": running_port}))
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), 200);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

    let free = ephemeral_listener();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let want = json!({
        "ok": true, "restart_required": true, "restart_command": "hboard restart",
        "url": format!("http://127.0.0.1:{port}"),
    });
    let revised = original.replacen(
        &format!("'127.0.0.1:{running_port}'"),
        &format!("'127.0.0.1:{port}'"),
        1,
    );
    assert_eq!(daemon.save_address(port).await, want);

    // Replays skip the bind check and return the original response.
    let now_occupied = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    assert_eq!(daemon.save_address(port).await, want);
    assert_error(
        daemon
            .patch_address("edit", &json!({"port": running_port}))
            .send()
            .await
            .unwrap(),
        409,
        "idempotency_conflict",
    )
    .await;
    assert_eq!(std::fs::read_to_string(&path).unwrap(), revised);
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
    let settings = daemon.settings().await;
    assert_eq!(
        settings.json_field("daemon_address"),
        &json!({
            "listen": format!("127.0.0.1:{port}"), "url": want.json_field("url"), "file": "daemon.yaml",
        })
    );
    assert_eq!(
        settings.json_field("listen"),
        daemon.base.strip_prefix("http://").unwrap()
    );
    let events = hboard_sqlite::settings::read_address_events(&daemon.settings_db()).unwrap();
    let changes: Vec<_> = events
        .iter()
        .map(|(actor, _, old, new)| (actor.as_str(), *old, *new))
        .collect();
    assert_eq!(
        changes,
        [
            ("local-ui (reconciled)", running_port, running_port),
            ("local-ui", running_port, port),
        ]
    );
    daemon.child.kill().await.unwrap();
    drop(now_occupied);
    let mut restarted = real_daemon(daemon.root).await;
    assert_eq!(restarted.base, want.json_field("url").as_str().unwrap());
    assert_error(
        restarted
            .patch_address("edit", &json!({"port": running_port}))
            .send()
            .await
            .unwrap(),
        409,
        "idempotency_conflict",
    )
    .await;
    restarted.child.kill().await.unwrap();
}

#[tokio::test]
async fn address_edit_rejects_devices_occupied_ports_and_invalid_bodies_without_leaking_secrets() {
    use hboard_core::engine::clock::Clock as _;
    use hboard_core::store::devices::{Device, DeviceStore};

    let root = fixture();
    let token = "device-fixture-token";
    let db = root.0.join(".hboard/devices.db");
    hboard_sqlite::devices::DevicesDb::open(db.to_str().unwrap())
        .unwrap()
        .create_device(&Device {
            id: "fixture".into(),
            label: "Fixture".into(),
            token_hash: hboard::tokens::hash_token(token),
            created_at: RealClock.plus_seconds(0),
            last_seen: None,
            revoked_at: None,
        })
        .unwrap();
    let path = root.0.join(".hboard/daemon.yaml");
    let original = std::fs::read_to_string(&path).unwrap();
    let mut daemon = real_daemon(root).await;
    let occupied = ephemeral_listener();
    let port = occupied.local_addr().unwrap().port();
    let reply = daemon
        .patch_address("denied", &json!({"port": port}))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), 403);
    let error = reply.text().await.unwrap();
    assert!(error.contains("local_owner_required"));
    assert!(!error.contains(token));
    assert!(!error.contains(&daemon.secret));
    // The device cookie remains unauthorized even on loopback.
    let response = reqwest::Client::new()
        .patch(format!("{}/v1/settings/address", daemon.base))
        .header("Cookie", format!("hboard_ui={token}"))
        .header("Origin", &daemon.base)
        .header("Idempotency-Key", "device-cookie")
        .json(&json!({"port": port}))
        .send()
        .await
        .unwrap();
    assert_error(response, 403, "local_owner_required").await;
    assert_error(
        daemon
            .patch_address("occupied", &json!({"port": port}))
            .send()
            .await
            .unwrap(),
        409,
        "port_in_use",
    )
    .await;
    for invalid in [json!(1023), json!(65536), json!(-1), json!(token)] {
        let reply = daemon
            .patch_address("invalid", &json!({"port": invalid}))
            .send()
            .await
            .unwrap();
        assert_eq!(reply.status(), 422);
        let error = reply.text().await.unwrap();
        assert!(error.contains("invalid_port"));
        assert!(!error.contains(token));
        assert!(!error.contains(&daemon.secret));
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

    let public_bind = original.replacen("listen: 127.0.0.1:0", "listen: 0.0.0.0:0", 1);
    std::fs::write(&path, &public_bind).unwrap();
    assert_error(
        daemon
            .patch_address("unsafe-bind", &json!({"port": port}))
            .send()
            .await
            .unwrap(),
        422,
        "E-CFG-043",
    )
    .await;
    assert_eq!(std::fs::read_to_string(path).unwrap(), public_bind);
    daemon.child.kill().await.unwrap();
}

fn free_address_port() -> u16 {
    ephemeral_listener().local_addr().unwrap().port()
}

#[tokio::test]
async fn saved_address_is_probed_unless_it_is_active() {
    let daemon = real_daemon(fixture()).await;
    let active = daemon
        .base
        .rsplit_once(':')
        .unwrap()
        .1
        .parse::<u16>()
        .unwrap();
    let port = free_address_port();
    daemon.save_address(port).await;
    let _occupied = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    assert_error(
        daemon
            .patch_address("new", &json!({"port": port}))
            .send()
            .await
            .unwrap(),
        409,
        "port_in_use",
    )
    .await;
    assert_eq!(
        daemon
            .patch_address("active", &json!({"port": active}))
            .send()
            .await
            .unwrap()
            .status(),
        200,
    );
}

#[tokio::test]
async fn missing_address_file_reports_active_listener() {
    let daemon = real_daemon(fixture()).await;
    std::fs::remove_file(daemon.root.0.join(".hboard/daemon.yaml")).unwrap();
    let settings = daemon.settings().await;
    assert_eq!(
        settings.json_field("daemon_address").json_field("url"),
        &daemon.base
    );
}

#[tokio::test]
async fn address_edit_handles_indented_and_flow_mappings() {
    let mut results = Vec::new();
    for flow in [false, true] {
        let root = fixture();
        let path = root.0.join(".hboard/daemon.yaml");
        let text = std::fs::read_to_string(&path).unwrap();
        let text = if flow {
            let config: Value = serde_yaml::from_str(&text).unwrap();
            config.to_string()
        } else {
            let mut indented = String::new();
            for line in text.split_inclusive('\n') {
                indented.push_str("  ");
                indented.push_str(line);
            }
            indented
        };
        std::fs::write(&path, &text).unwrap();
        let daemon = real_daemon(root).await;
        let port = free_address_port();
        let response = daemon
            .patch_address("format", &json!({"port": port}))
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap();
        let saved = std::fs::read_to_string(path).unwrap();
        let correct_file = if flow {
            saved == text
        } else {
            saved == text.replacen("127.0.0.1:0", &format!("127.0.0.1:{port}"), 1)
        };
        results.push((status, body, correct_file));
    }
    let [(indented, success, updated), (flow, rejected, preserved)] = results.as_slice() else {
        panic!("expected both YAML layouts");
    };
    assert_eq!((*indented, *flow), (200, 409), "{success} / {rejected}");
    assert!(*updated && *preserved);
    let error = rejected.json_field("error");
    assert_eq!(error.json_field("code"), "daemon_config_unavailable");
    assert!(
        error
            .get("message")
            .and_then(Value::as_str)
            .is_some_and(|message| {
                message.contains("daemon.yaml") && message.contains("listen")
            }),
        "{error}"
    );
}

#[cfg(feature = "failpoints")]
#[tokio::test]
async fn address_edit_recovers_a_crash_with_either_key() {
    for key in ["interrupted", "fresh"] {
        let mut daemon = address_daemon(fixture(), "address_after_rename").await;
        let port = free_address_port();
        let error = daemon
            .patch_address("interrupted", &json!({"port": port}))
            .send()
            .await
            .unwrap_err();
        assert!(!error.is_timeout(), "{error}");
        let exit = tokio::time::timeout(Duration::from_secs(10), daemon.child.wait())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(exit.code(), Some(86));
        let daemon = real_daemon(daemon.root).await;
        assert_eq!(daemon.base, format!("http://127.0.0.1:{port}"));
        let response = daemon
            .patch_address(key, &json!({"port": port}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let audit = hboard_sqlite::settings::read_address_events(&daemon.settings_db()).unwrap();
        assert_eq!(audit.len(), 1);
        let event = audit.first().unwrap();
        assert!(event.0.contains("reconciled"), "{event:?}");
        assert_eq!(event.3, port);
        let replay = daemon
            .patch_address(key, &json!({"port": port}))
            .send()
            .await
            .unwrap();
        assert_eq!(replay.status(), 200);
        assert_eq!(
            hboard_sqlite::settings::read_address_events(&daemon.settings_db()).unwrap(),
            audit
        );
    }
}

#[cfg(feature = "failpoints")]
#[tokio::test]
async fn address_edit_restores_file_on_commit_failure() {
    let mut daemon = address_daemon(fixture(), "address_commit_error").await;
    let path = daemon.root.0.join(".hboard/daemon.yaml");
    let original = std::fs::read_to_string(&path).unwrap();
    let port = free_address_port();
    let response = daemon
        .patch_address("commit", &json!({"port": port}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 500);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    daemon.child.kill().await.unwrap();

    let daemon = real_daemon(daemon.root).await;
    let retry = daemon
        .patch_address("commit", &json!({"port": port}))
        .send()
        .await
        .unwrap();
    assert_eq!(retry.status(), 200);
    let audit = hboard_sqlite::settings::read_address_events(&daemon.settings_db()).unwrap();
    assert_eq!(audit.len(), 1);
    let event = audit.first().unwrap();
    assert_eq!(event.0, "local-ui");
    assert_eq!(event.3, port);
}

#[cfg(feature = "failpoints")]
#[tokio::test]
async fn address_edit_refuses_a_concurrent_file_change() {
    let daemon = address_daemon(fixture(), "address_before_rename").await;
    let path = daemon.root.0.join(".hboard/daemon.yaml");
    let original = std::fs::read_to_string(&path).unwrap();
    let port = free_address_port();
    assert_error(
        daemon
            .patch_address("race", &json!({"port": port}))
            .send()
            .await
            .unwrap(),
        409,
        "daemon_config_changed",
    )
    .await;
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        format!("{original}# concurrent edit\n")
    );
}
