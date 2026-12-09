//! Local login must be able to save the daemon port. A paired device,
//! an agent token, a foreign origin, and a missing session must not.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::missing_assert_message,
    clippy::unwrap_used,
    reason = "integration tests use panics as assertions"
)]

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("hboard-h1b-{}-{id}", std::process::id()));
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

fn fixture() -> Scratch {
    let root = Scratch::new();
    let data = root.0.join(".hboard");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hboard");
    let project = root.0.join("project");
    copy_config(&example, &project.join(".hboard"));
    std::fs::create_dir(&data).unwrap();
    std::fs::write(
        data.join("daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            data.join("board.db").display()
        ),
    )
    .unwrap();
    root
}

struct Daemon {
    child: tokio::process::Child,
    base: String,
    secret: String,
    config: PathBuf,
}

async fn start(root: &Scratch) -> Daemon {
    use tokio::io::AsyncBufReadExt as _;
    let data = root.0.join(".hboard");
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &root.0)
        .env("HBOARD_URL", "http://127.0.0.1:9")
        .env("RUST_LOG", "off")
        .current_dir(root.0.join("project"))
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut output = tokio::io::BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    tokio::time::timeout(Duration::from_secs(15), output.read_line(&mut line))
        .await
        .unwrap()
        .unwrap();
    let listen = line.trim().strip_prefix("listening on ").unwrap();
    assert!(!listen.ends_with(":7878"));
    let secret = std::fs::read_to_string(data.join("ui-secret"))
        .unwrap()
        .trim()
        .to_owned();
    Daemon {
        child,
        base: format!("http://{listen}"),
        secret,
        config: data.join("daemon.yaml"),
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
}

async fn login(daemon: &Daemon) -> String {
    let response = client()
        .post(format!("{}/login", daemon.base))
        .header("Origin", &daemon.base)
        .header("Content-Type", "application/json")
        .body(format!(r#"{{"secret":"{}"}}"#, daemon.secret))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let cookie = response
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    assert!(cookie.starts_with("hboard_ui="));
    assert_ne!(cookie, format!("hboard_ui={}", daemon.secret));
    cookie
}

async fn patch(
    daemon: &Daemon,
    cookie: Option<&str>,
    origin: &str,
    body: &Value,
) -> reqwest::Response {
    let mut request = client()
        .patch(format!("{}/v1/settings/address", daemon.base))
        .header("Origin", origin)
        .header("Idempotency-Key", "h1b-port")
        .json(body);
    if let Some(cookie) = cookie {
        request = request.header("Cookie", cookie);
    }
    request.send().await.unwrap()
}

async fn code(response: reqwest::Response, status: u16, expected: &str) {
    assert_eq!(response.status(), status);
    let text = response.text().await.unwrap();
    assert!(text.contains(expected), "{text}");
}

#[tokio::test]
async fn local_login_saves_the_port_and_other_callers_do_not() {
    let root = fixture();
    let original = std::fs::read_to_string(root.0.join(".hboard/daemon.yaml")).unwrap();
    let daemon = start(&root).await;
    let session = login(&daemon).await;

    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);

    let denied = patch(
        &daemon,
        Some(&session),
        "http://evil.example",
        &json!({"port": port}),
    )
    .await;
    code(denied, 403, "foreign_origin").await;
    assert_eq!(std::fs::read_to_string(&daemon.config).unwrap(), original);

    let missing = patch(&daemon, None, &daemon.base, &json!({"port": port})).await;
    code(missing, 403, "local_owner_required").await;

    let session_token = session.strip_prefix("hboard_ui=").unwrap();
    let as_bearer = client()
        .patch(format!("{}/v1/settings/address", daemon.base))
        .header("Origin", &daemon.base)
        .header("Idempotency-Key", "h1b-login-bearer")
        .bearer_auth(session_token)
        .json(&json!({"port": port}))
        .send()
        .await
        .unwrap();
    code(as_bearer, 403, "local_owner_required").await;
    assert_eq!(std::fs::read_to_string(&daemon.config).unwrap(), original);

    let created = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args([
            "token",
            "create",
            "--role",
            "builder",
            "--machine",
            "m1",
            "--project",
            "default",
        ])
        .env("HOME", &root.0)
        .env("HBOARD_URL", &daemon.base)
        .env("RUST_LOG", "off")
        .current_dir(root.0.join("project"))
        .output()
        .unwrap();
    assert!(created.status.success(), "token create failed");
    let agent_token = String::from_utf8_lossy(&created.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("token: "))
        .unwrap()
        .to_owned();
    let agent = client()
        .patch(format!("{}/v1/settings/address", daemon.base))
        .header("Origin", &daemon.base)
        .header("Idempotency-Key", "h1b-agent")
        .bearer_auth(agent_token)
        .json(&json!({"port": port}))
        .send()
        .await
        .unwrap();
    code(agent, 403, "local_owner_required").await;
    assert_eq!(std::fs::read_to_string(&daemon.config).unwrap(), original);

    let unknown = client()
        .patch(format!("{}/v1/settings/address", daemon.base))
        .header("Origin", &daemon.base)
        .header("Idempotency-Key", "h1b-unknown")
        .bearer_auth("hb-builder-x")
        .json(&json!({"port": port}))
        .send()
        .await
        .unwrap();
    code(unknown, 403, "wrong_credential").await;
    assert_eq!(std::fs::read_to_string(&daemon.config).unwrap(), original);

    let saved = patch(
        &daemon,
        Some(&session),
        &daemon.base,
        &json!({"port": port}),
    )
    .await;
    assert_eq!(saved.status(), 200);
    let body: Value = saved.json().await.unwrap();
    assert_eq!(body["ok"], true);
    assert_eq!(body["restart_required"], true);
    assert_eq!(body["url"], format!("http://127.0.0.1:{port}"));
    let revised = std::fs::read_to_string(&daemon.config).unwrap();
    assert!(revised.contains(&format!("127.0.0.1:{port}")));
    assert_ne!(revised, original);
}

#[tokio::test]
async fn paired_device_cannot_save_the_port() {
    use hboard_core::engine::clock::Clock as _;
    use hboard_core::engine::clock::RealClock;
    use hboard_core::store::devices::{Device, DeviceStore as _};

    let root = fixture();
    let token = "paired-device-token";
    hboard_sqlite::devices::DevicesDb::open(root.0.join(".hboard/devices.db").to_str().unwrap())
        .unwrap()
        .create_device(&Device {
            id: "paired".into(),
            label: "Phone".into(),
            token_hash: hboard::tokens::hash_token(token),
            created_at: RealClock.plus_seconds(0),
            last_seen: None,
            revoked_at: None,
        })
        .unwrap();
    let daemon = start(&root).await;
    let original = std::fs::read_to_string(&daemon.config).unwrap();
    let response = patch(
        &daemon,
        Some(&format!("hboard_ui={token}")),
        &daemon.base,
        &json!({"port": 8123}),
    )
    .await;
    code(response, 403, "local_owner_required").await;
    assert_eq!(std::fs::read_to_string(&daemon.config).unwrap(), original);
    let _ = daemon.child;
}

#[test]
fn readme_does_not_backtick_a_bare_check_script() {
    let readme =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/README.md"))
            .unwrap();
    for (index, part) in readme.split('`').enumerate() {
        if index % 2 == 1 {
            let path = Path::new(part);
            let bare = path.components().count() == 1
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("ts"))
                && path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .is_some_and(|stem| stem.starts_with("check-"));
            assert!(!bare, "bare script name inside backticks: {part}");
        }
    }
}
