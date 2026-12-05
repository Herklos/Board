//! WO-16 owner API contracts and credential redaction.

#![allow(
    clippy::unwrap_used,
    reason = "integration tests use panics as assertions"
)]

use hboard::api::server::{load_active_devices, router, ApiState};
use hboard::tokens::hash_token;
use hboard::JsonField;
use hboard_core::{
    config::{daemon::ProjectConfig, workflows::BoardConfig},
    engine::{
        clock::{format_epoch, FakeClock, SharedClock},
        machine::{Engine, EngineConfig},
    },
    store::{devices::Device, Agent, Session, Store},
};
use hboard_sqlite::SqliteStore;
use serde_json::Value;
use std::{net::SocketAddr, path::Path, sync::Arc};

const NOW: i64 = 1_700_000_000;
const ROLE_TOKEN: &str = "wo16-role-secret-canary";
const DEVICE_TOKEN: &str = "wo16-device-secret-canary";
const UI_SECRET: &str = "wo16-ui-secret-canary";

fn engine(project: &str, clock: SharedClock, store: Arc<SqliteStore>) -> Arc<Engine> {
    let mut board =
        BoardConfig::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hboard"))
            .unwrap();
    board.roles.roles.get_mut("planner").unwrap().description = None;
    Arc::new(Engine::new(
        store,
        clock,
        EngineConfig {
            board,
            project: project.into(),
            ..EngineConfig::default()
        },
    ))
}

fn enroll_agent(store: &SqliteStore, id: &str, revoked: bool) {
    store
        .create_agent(&Agent {
            id: id.into(),
            role: "builder".into(),
            machine: id.into(),
            token_hash: hash_token(if revoked { id } else { ROLE_TOKEN }),
            last_seen_at: Some(format_epoch(NOW)),
            project: "other".into(),
            created_at: Some(NOW.to_string()),
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    store.set_agent_domains(id, &["code".into()]).unwrap();
}

fn seed_agent(store: &SqliteStore, id: &str, revoked_at: Option<String>) {
    enroll_agent(store, id, revoked_at.is_some());
    store
        .create_session(&Session {
            id: format!("{id}-session"),
            agent_id: id.into(),
            role: "builder".into(),
            team: "implementation".into(),
            harness: "codex".into(),
            model: "<declared model>".into(),
            model_family: "openai".into(),
            machine: id.into(),
            joined_at: format_epoch(NOW),
            last_call_at: format_epoch(NOW),
            skill: None,
        })
        .unwrap();
    if let Some(at) = revoked_at {
        assert!(
            store.revoke_agent("builder", id, &at).unwrap(),
            "fixture enrollment must be active"
        );
    }
}

async fn serve(mut state: ApiState) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    state.own_addr = addr.to_string();
    tokio::spawn(async move {
        axum::serve(
            listener,
            router(Arc::new(state)).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    format!("http://{addr}")
}

async fn get_owner_views(base: &str) -> Vec<Value> {
    let client = reqwest::Client::new();
    let mut views = Vec::new();
    for route in [
        "/v1/settings",
        "/v1/about",
        "/v1/agents?project=other",
        "/v1/agents/all",
    ] {
        let url = format!("{base}{route}");
        let refused = client
            .get(&url)
            .bearer_auth(ROLE_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(refused.status(), 403, "{route} must refuse a role bearer");
        assert!(
            refused.text().await.unwrap().contains("wrong_credential"),
            "{route} must explain the credential mismatch"
        );

        let response = client
            .get(&url)
            .header("Cookie", format!("hboard_ui={DEVICE_TOKEN}"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            200,
            "{route} must accept a paired-device cookie"
        );
        let body = response.text().await.unwrap();
        for secret in [ROLE_TOKEN, DEVICE_TOKEN, UI_SECRET] {
            assert!(!body.contains(secret), "{route} leaked a credential");
            assert!(
                !body.contains(&hash_token(secret)),
                "{route} leaked a credential hash"
            );
        }
        assert!(
            !body.contains("unpublished-device-label"),
            "{route} exposed a device record"
        );
        views.push(serde_json::from_str(&body).unwrap());
    }
    views
}

#[tokio::test]
async fn owner_views_project_health_and_redact_credentials() {
    let fake_clock = Arc::new(FakeClock::new(NOW));
    let clock: SharedClock = Arc::<FakeClock>::clone(&fake_clock);
    let default_store = Arc::new(SqliteStore::in_memory().unwrap());
    seed_agent(&default_store, "active-machine", None);
    let default = engine("default", SharedClock::clone(&clock), default_store);
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    seed_agent(&store, "active-machine", None);
    seed_agent(&store, "revoked-machine", Some(NOW.to_string()));
    let other = engine("other", SharedClock::clone(&clock), store);
    let elapsed = other.config.lease.inactivity_secs / 2 + 1;
    let mut state = ApiState::single(default, clock, UI_SECRET.into());
    state.engines.push(other);
    state
        .devices
        .create_device(&Device {
            id: "device".into(),
            label: "unpublished-device-label".into(),
            token_hash: hash_token(DEVICE_TOKEN),
            created_at: format_epoch(NOW),
            last_seen: Some(format_epoch(NOW)),
            revoked_at: None,
        })
        .unwrap();
    state.active_devices = Arc::new(std::sync::Mutex::new(load_active_devices(&*state.devices)));
    fake_clock.advance(elapsed);
    let base = serve(state).await;
    let views = get_owner_views(&base).await;
    let [settings, about, agents, all] = views.as_slice() else {
        panic!("one response per owner view");
    };
    let all = all.json_field("identities").as_array().unwrap();
    let first = all.first().unwrap();
    assert_eq!(first.json_field("id"), "active-machine");
    assert_eq!(first.json_field("total_live_sessions"), 2);
    assert_eq!(first.json_field("projects").as_array().unwrap().len(), 2);
    assert_eq!(first.json_field("machines").as_array().unwrap().len(), 1);
    assert_eq!(settings.json_field("editable"), false);
    assert_eq!(settings.json_field("projects").as_array().unwrap().len(), 2);
    assert_eq!(
        about.json_field("versions").json_field("schema_version"),
        hboard_sqlite::SCHEMA_VERSION
    );
    assert_eq!(agents.json_field("project"), "other");
    let roles = agents.json_field("roles").as_array().unwrap();
    assert!(roles
        .iter()
        .any(|role| role.json_field("health").json_field("no_live_session") == true));
    let planner = roles
        .iter()
        .find(|role| role.json_field("name") == "planner")
        .unwrap();
    assert_eq!(planner.json_field("description"), &Value::Null);
    assert_eq!(
        planner
            .json_field("health")
            .json_field("missing_description"),
        true
    );
    let identities = agents.json_field("identities").as_array().unwrap();
    let [active, revoked] = identities.as_slice() else {
        panic!("two enrolled machines");
    };
    assert_eq!(active.json_field("live_session_count"), 1);
    let projects = active.json_field("projects").as_array().unwrap();
    let membership = projects.first().unwrap();
    assert_eq!(membership.json_field("role"), "builder");
    let session = membership
        .json_field("sessions")
        .as_array()
        .unwrap()
        .first()
        .unwrap();
    assert_eq!(session.json_field("model"), "<declared model>");
    assert_eq!(session.json_field("health"), "quiet");
    assert_eq!(revoked.json_field("live_session_count"), 0);
    assert!(revoked
        .json_field("machines")
        .as_array()
        .unwrap()
        .iter()
        .any(|machine| machine.json_field("revoked_at").is_string()));
}

#[tokio::test]
async fn joined_sessions_expose_attach_in_wire_order() {
    let clock: SharedClock = Arc::new(FakeClock::new(NOW));
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    enroll_agent(&store, "adapter-machine", false);
    let engine = engine("other", SharedClock::clone(&clock), store);
    for (harness, model) in [("codex", "gpt-5"), ("claude-code", "claude-sonnet-4")] {
        engine
            .join(
                ROLE_TOKEN,
                harness,
                model,
                None,
                "implementation",
                "builder",
                harness,
            )
            .unwrap();
    }

    let base = serve(ApiState::single(engine, clock, UI_SECRET.into())).await;
    let client = reqwest::Client::new();
    let cookie = format!("hboard_ui={UI_SECRET}");
    let body = client
        .get(format!("{base}/v1/agents?project=other"))
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    let agents: Value = serde_json::from_str(&body).unwrap();
    let identities = agents.json_field("identities").as_array().unwrap();
    let projects = identities
        .first()
        .unwrap()
        .json_field("projects")
        .as_array()
        .unwrap();
    let sessions = projects
        .first()
        .unwrap()
        .json_field("sessions")
        .as_array()
        .unwrap();
    let [first, second] = sessions.as_slice() else {
        panic!("expected two joined sessions");
    };
    let keys = [
        "harness",
        "health",
        "id",
        "last_seen_at",
        "loop",
        "session_adapter",
        "machine",
        "model",
        "model_family",
        "started_at",
    ];
    for session in sessions {
        assert_eq!(session.json_field("session_adapter"), "attach");
        // WO-37 adds keys after the original ones: the original keys keep their
        // names, types and wire order as a prefix of the object.
        assert!(session.as_object().unwrap().len() >= keys.len());
        let fields = keys.map(|key| {
            format!(
                r#""{key}":{}"#,
                session.as_object().unwrap().get(key).unwrap()
            )
        });
        assert!(
            body.contains(&format!("{{{}", fields.join(","))),
            "{session}"
        );
    }
    assert_ne!(first.json_field("harness"), second.json_field("harness"));

    let settings = client
        .get(format!("{base}/v1/settings"))
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(settings.contains(r#""adapter":"sqlite""#), "{settings}");
    assert!(!settings.contains("session_adapter"), "{settings}");
}

#[test]
fn settings_paths_omit_project_paths_outside_the_data_dir() {
    let dir = std::env::temp_dir().join(format!("hboard-wo16-paths-{}", std::process::id()));
    let data = dir.join(".hboard");
    std::fs::create_dir_all(&data).unwrap();
    let external = dir.join("external-config");
    std::fs::create_dir(&external).unwrap();
    let db = data.join("board.db");
    std::fs::write(&db, "").unwrap();
    std::os::unix::fs::symlink(&external, data.join("linked-config")).unwrap();
    let project = ProjectConfig {
        name: "test".into(),
        repo_path: String::new(),
        git_remote: None,
        trunk: "main".into(),
        adapter: "sqlite".into(),
        db_path: db.to_string_lossy().into(),
        config_dir: Some(data.join("linked-config").to_string_lossy().into()),
        content: std::collections::BTreeMap::new(),
        canon: hboard_core::config::daemon::CanonConfig::default(),
        inherits: Vec::new(),
    };
    let paths = format!("{:?}", hboard::api::SettingsPaths::new(&data, &[project]));
    std::fs::remove_dir_all(dir).unwrap();
    assert!(paths.contains("board.db"));
    assert!(!paths.contains("external-config"));
}
