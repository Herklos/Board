#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! W4-1: on a wildcard listen (`0.0.0.0/::`) the Origin/Host check also accepts
//! the loopback names on the same port (127.0.0.1, localhost, [`::1`]), so a
//! loopback browser or `hboard pair` on the daemon host works even though the
//! bound address is 0.0.0.0:<port>. Every other host stays refused (DNS
//! rebinding keeps the attacker's name in Host), and non-loopback,
//! non-tailnet peers still get 403 `source_not_allowed` from the peer check.

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-w4-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let to = dst.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
}

const SECRET: &str = "w4-ui-secret";

/// Serve the real router on loopback, with `own_addr` pretending the given
/// listen address (a wildcard for the W4-1 cases).
async fn serve_with_own_addr(own_addr: &str, public_url: Option<&str>) -> String {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let engine = Arc::new(Engine::new(
        store,
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    ));
    let mut state = ApiState::single(engine, clock, SECRET.to_string());
    state.own_addr = own_addr.to_string();
    state.public_url = public_url.map(std::string::ToString::to_string);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(Arc::new(state));
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    format!("http://{addr}")
}

async fn login_with(
    client: &reqwest::Client,
    base: &str,
    host: Option<&str>,
    origin: Option<&str>,
) -> reqwest::Response {
    let mut req = client
        .post(format!("{base}/login"))
        .json(&json!({"secret": SECRET}));
    if let Some(h) = host {
        req = req.header(reqwest::header::HOST, h);
    }
    if let Some(o) = origin {
        req = req.header(reqwest::header::ORIGIN, o);
    }
    req.send().await.unwrap()
}

#[tokio::test]
async fn w4_1_wildcard_listen_accepts_loopback_names_on_same_port() {
    let base = serve_with_own_addr("0.0.0.0:7878", Some("http://100.64.7.7:7878")).await;
    let client = reqwest::Client::new();
    // Loopback names on the listen port are accepted (W4-1).
    for h in ["127.0.0.1:7878", "localhost:7878", "[::1]:7878"] {
        let r = login_with(&client, &base, Some(h), None).await;
        assert_eq!(r.status(), 200, "Host {h}: {:?}", r.status());
        assert!(r.headers().get("set-cookie").is_some(), "Host {h}");
    }
    // The public_url host is still accepted.
    let r = login_with(&client, &base, Some("100.64.7.7:7878"), None).await;
    assert_eq!(r.status(), 200, "public_url host");
    // Origin variants: loopback names and public_url.
    for o in [
        "http://127.0.0.1:7878",
        "http://localhost:7878",
        "http://[::1]:7878",
        "http://100.64.7.7:7878",
    ] {
        let r = login_with(&client, &base, None, Some(o)).await;
        assert_eq!(r.status(), 200, "Origin {o}");
    }
    // Refused: any other host (DNS rebinding) and any other port.
    for h in ["evil.example:7878", "127.0.0.1:9999", "localhost:80"] {
        let r = login_with(&client, &base, Some(h), None).await;
        assert_eq!(r.status(), 403, "Host {h}");
        let v: Value = r.json().await.unwrap();
        assert_eq!(
            v.json_field("error").json_field("code"),
            "foreign_origin",
            "Host {h}: {v}"
        );
    }
    for o in ["http://evil.example", "http://127.0.0.1:9999"] {
        let r = login_with(&client, &base, None, Some(o)).await;
        assert_eq!(r.status(), 403, "Origin {o}");
        let v: Value = r.json().await.unwrap();
        assert_eq!(
            v.json_field("error").json_field("code"),
            "foreign_origin",
            "Origin {o}: {v}"
        );
    }
}

#[tokio::test]
async fn w4_1_non_wildcard_listen_does_not_gain_loopback_alias() {
    // Control: a specific (non-wildcard) listen address does NOT accept
    // 127.0.0.1 on the same port — the alias exists only for wildcards.
    let base = serve_with_own_addr("100.64.9.9:7878", None).await;
    let client = reqwest::Client::new();
    let r = login_with(&client, &base, Some("100.64.9.9:7878"), None).await;
    assert_eq!(r.status(), 200, "own address still accepted");
    let r = login_with(&client, &base, Some("127.0.0.1:7878"), None).await;
    assert_eq!(
        r.status(),
        403,
        "loopback alias must not apply off-wildcard"
    );
    let v: Value = r.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "foreign_origin");
}

// ---------- real process: wildcard daemon ----------

struct Daemon {
    port: u16,
    home: PathBuf,
    child: tokio::process::Child,
}

/// Start the real daemon on a wildcard listen with `listen_all_interfaces` and a
/// tailnet `public_url`; returns the bound port and a kill-on-drop child.
async fn start_wildcard_daemon(tag: &str) -> Daemon {
    let home = temp_dir(tag);
    let project = temp_dir(&format!("{tag}-proj"));
    copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
    let db_path = project.join("board.db");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    let daemon_yaml = format!(
        "listen: 0.0.0.0:0\nlisten_all_interfaces: true\npublic_url: http://100.64.7.7:7878\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
        project.display(),
        db_path.display()
    );
    std::fs::write(home.join(".hboard/daemon.yaml"), daemon_yaml).unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &home)
        .env("RUST_LOG", "off")
        .current_dir(&project)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = tokio::io::BufReader::new(stdout);
    let mut line = String::new();
    {
        use tokio::io::AsyncBufReadExt as _;
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            reader.read_line(&mut line),
        )
        .await
        .unwrap()
        .unwrap();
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
    assert!(
        line.starts_with("listening on 0.0.0.0:"),
        "wildcard listen expected, first line: {line:?}"
    );
    let port: u16 = line
        .trim()
        .strip_prefix("listening on 0.0.0.0:")
        .unwrap()
        .parse()
        .unwrap();
    Daemon { port, home, child }
}

fn ui_secret(home: &Path) -> String {
    std::fs::read_to_string(home.join(".hboard/ui-secret"))
        .unwrap()
        .trim()
        .to_string()
}

#[tokio::test]
async fn w4_1_real_wildcard_daemon_loopback_pair_login_and_refusals() {
    let d = start_wildcard_daemon("real-a").await;
    let mut child = d.child;
    let loopback = format!("http://127.0.0.1:{}", d.port);
    // (a1) `hboard pair` over loopback succeeds: its POST /v1/owner/pair-codes
    // carries Host 127.0.0.1:<port> against the wildcard bound address.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["pair", "--no-qr", "--url", &loopback])
        .env("HOME", &d.home)
        .env("RUST_LOG", "off")
        .current_dir(&d.home)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "hboard pair failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("/pair?code="),
        "pair link printed: {stdout}"
    );
    // The printed link prefers public_url (the address the phone can reach).
    assert!(
        stdout.contains("http://100.64.7.7:7878/pair?code="),
        "link uses public_url: {stdout}"
    );
    // (a2) a loopback JSON login succeeds and sets the cookie.
    let client = reqwest::Client::new();
    let secret = ui_secret(&d.home);
    let r = client
        .post(format!("{loopback}/login"))
        .json(&json!({"secret": secret}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200, "loopback login: {:?}", r.status());
    assert!(r.headers().get("set-cookie").is_some());
    // (a3) a POST with a foreign Origin is refused.
    let r = client
        .post(format!("{loopback}/login"))
        .json(&json!({"secret": secret}))
        .header(reqwest::header::ORIGIN, "http://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "evil Origin");
    let v: Value = r.json().await.unwrap();
    assert_eq!(
        v.json_field("error").json_field("code"),
        "foreign_origin",
        "{v}"
    );
    // (a4) a foreign Host (no Origin) is refused.
    let r = client
        .post(format!("{loopback}/login"))
        .json(&json!({"secret": secret}))
        .header(reqwest::header::HOST, format!("evil.example:{}", d.port))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "evil Host");
    let v: Value = r.json().await.unwrap();
    assert_eq!(
        v.json_field("error").json_field("code"),
        "foreign_origin",
        "{v}"
    );
    let _ = child.kill().await;
}

#[tokio::test]
async fn w4_1_real_non_loopback_peer_gets_source_not_allowed() {
    // The machine's primary non-loopback IPv4 (a UDP connect sends no packet).
    let lan: std::net::Ipv4Addr = {
        let s = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
        s.connect("192.0.2.1:80").unwrap();
        match s.local_addr().unwrap().ip() {
            IpAddr::V4(v4) => v4,
            other @ IpAddr::V6(_) => panic!("no IPv4 route: {other}"),
        }
    };
    assert!(!lan.is_loopback(), "test needs a non-loopback address");
    let o = lan.octets();
    assert!(
        !(o.first().copied().expect("in range") == 100
            && (o.get(1).copied().expect("in range") & 0xC0) == 0x40),
        "test needs a non-tailnet address, got {lan}"
    );
    let d = start_wildcard_daemon("real-b").await;
    let mut child = d.child;
    // (b) from the machine's non-loopback address the routes answer
    // source_not_allowed — the peer check runs before the Origin check.
    let url = format!("http://{}:{}", lan, d.port);
    let client = reqwest::Client::builder()
        .local_address(IpAddr::V4(lan))
        .build()
        .unwrap();
    let secret = ui_secret(&d.home);
    let r = client
        .post(format!("{url}/login"))
        .json(&json!({"secret": secret}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "non-loopback login: {:?}", r.status());
    let v: Value = r.json().await.unwrap();
    assert_eq!(
        v.json_field("error").json_field("code"),
        "source_not_allowed",
        "{v}"
    );
    let r = client
        .get(format!("{url}/v1/needs-you"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "non-loopback needs-you");
    let v: Value = r.json().await.unwrap();
    assert_eq!(
        v.json_field("error").json_field("code"),
        "source_not_allowed",
        "{v}"
    );
    let _ = child.kill().await;
}
