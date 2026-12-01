#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! S1: the embedded app bundle under /app/ — content types, path safety
//! (raw and double-encoded), the `HBOARD_APP_DIR` override, the /app/ header
//! set vs the legacy pages, cache rules, /v1/status "app" field, and a
//! real-process refusal when the override folder has no index.html.

use hboard::api::server::{router, ApiState, CSP};
use hboard::app::{hash_files, APP_CSP, APP_FILES};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_sqlite::SqliteStore;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-s1-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct D {
    base: String,
    ui_secret: String,
    _listener_guard: (),
}

/// Serve the router on 127.0.0.1:0 with the given `app_dir` override.
async fn fixture(tag: &str, app_dir: Option<PathBuf>) -> D {
    let dir = temp_dir(tag);
    let store = Arc::new(SqliteStore::open(dir.join("board.db").to_str().unwrap()).unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let engine = Engine::new(
        store,
        clock,
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    );
    let ui_secret = format!("s1-secret-{tag}");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(
        Arc::new(engine),
        Arc::new(FakeClock::new(1_700_000_000)),
        ui_secret.clone(),
    );
    state.own_addr = addr.to_string();
    state.app_dir = app_dir;
    let app = router(Arc::new(state));
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    D {
        base: format!("http://{addr}"),
        ui_secret,
        _listener_guard: (),
    }
}

/// A fixture app dir with one file per content-type extension plus a hashed js.
fn fixture_dir(tag: &str) -> PathBuf {
    let d = temp_dir(tag);
    std::fs::create_dir_all(d.join("assets")).unwrap();
    std::fs::write(d.join("index.html"), "<html>s1 fixture</html>").unwrap();
    std::fs::write(d.join("assets/app-a1b2c3d4.js"), "// js").unwrap();
    std::fs::write(d.join("style.css"), "body{}").unwrap();
    std::fs::write(d.join("icon.svg"), "<svg/>").unwrap();
    std::fs::write(d.join("pic.png"), b"\x89PNG fake").unwrap();
    d
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

/// Raw HTTP/1.1 GET over TCP so the request line keeps dot/percent segments
/// that a URL parser would normalise away.
async fn raw_get(base: &str, raw_path: &str) -> (u16, String, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let addr = base.strip_prefix("http://").unwrap();
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(
        format!("GET {raw_path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .await
    .unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).to_string();
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let (head, body) = match text.split_once("\r\n\r\n") {
        Some((h, b)) => (h.to_string(), b.to_string()),
        None => (text.clone(), String::new()),
    };
    (status, head, body)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn app_serves_dir_bundle_with_content_types() {
    let d = fixture_dir("ct");
    let fx = fixture("ct", Some(d)).await;
    let c = client();
    for (path, ct) in [
        ("/app/", "text/html; charset=utf-8"),
        ("/app/index.html", "text/html; charset=utf-8"),
        (
            "/app/assets/app-a1b2c3d4.js",
            "text/javascript; charset=utf-8",
        ),
        ("/app/style.css", "text/css; charset=utf-8"),
        ("/app/icon.svg", "image/svg+xml"),
        ("/app/pic.png", "image/png"),
    ] {
        let r = c.get(format!("{}{}", fx.base, path)).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 200, "{path}");
        assert_eq!(
            r.headers().get("content-type").unwrap().to_str().unwrap(),
            ct,
            "{path}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn app_traversal_and_encoded_paths_are_404() {
    let fx = fixture("trav", None).await; // embedded placeholder
    for raw in [
        "/app/../v1/status",
        "/app/%2e%2e/%2e%2e/etc/passwd",
        "/app/..%2f..%2fetc%2fpasswd",
        "/app/%252e%252e/x",
        "/app/assets/..%5c..",
        "/app//etc/passwd",
        "/app/%00",
    ] {
        let (status, _head, body) = raw_get(&fx.base, raw).await;
        assert_eq!(status, 404, "{raw} -> {status}");
        assert!(
            !body.contains("root:") && !body.contains("\"ok\""),
            "{} leaked content: {}",
            raw,
            body.get(..body.len().min(120)).expect("in range")
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn app_dir_edit_seen_between_requests() {
    let d = temp_dir("edit");
    std::fs::write(d.join("index.html"), "version one").unwrap();
    let fx = fixture("edit", Some(d.clone())).await;
    let c = client();
    let r = c.get(format!("{}/app/", fx.base)).send().await.unwrap();
    let b1 = r.text().await.unwrap();
    assert!(b1.contains("version one"), "{b1}");
    std::fs::write(d.join("index.html"), "version two").unwrap();
    let r = c.get(format!("{}/app/", fx.base)).send().await.unwrap();
    let b2 = r.text().await.unwrap();
    assert!(b2.contains("version two"), "{b2}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn app_dir_symlink_out_is_404() {
    let d = temp_dir("sym");
    std::fs::write(d.join("index.html"), "ok").unwrap();
    std::os::unix::fs::symlink("/etc/passwd", d.join("secret.txt")).unwrap();
    let fx = fixture("sym", Some(d)).await;
    let (status, _h, body) = raw_get(&fx.base, "/app/secret.txt").await;
    assert_eq!(status, 404, "{status}");
    assert!(
        !body.contains("root:"),
        "leaked: {}",
        body.get(..body.len().min(80)).expect("in range")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn app_headers_cache_rules_and_legacy_pages_unchanged() {
    let d = fixture_dir("hdr");
    let fx = fixture("hdr", Some(d)).await;
    let c = client();
    // /app/ : its own CSP byte for byte, nosniff, no-referrer, no-cache, ETag.
    let r = c.get(format!("{}/app/", fx.base)).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(
        r.headers()
            .get("content-security-policy")
            .unwrap()
            .to_str()
            .unwrap(),
        APP_CSP
    );
    assert_eq!(
        r.headers()
            .get("x-content-type-options")
            .unwrap()
            .to_str()
            .unwrap(),
        "nosniff"
    );
    assert_eq!(
        r.headers()
            .get("referrer-policy")
            .unwrap()
            .to_str()
            .unwrap(),
        "no-referrer"
    );
    assert_eq!(
        r.headers().get("cache-control").unwrap().to_str().unwrap(),
        "no-cache"
    );
    let etag = r
        .headers()
        .get("etag")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    // If-None-Match -> 304.
    let r = c
        .get(format!("{}/app/", fx.base))
        .header("if-none-match", &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 304, "etag {etag}");
    // Hashed asset: immutable, no no-store.
    let r = c
        .get(format!("{}/app/assets/app-a1b2c3d4.js", fx.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 200);
    let cc = r.headers().get("cache-control").unwrap().to_str().unwrap();
    assert_eq!(cc, "public, max-age=31536000, immutable", "{cc}");
    assert_ne!(cc, "no-store");
    assert_eq!(
        r.headers()
            .get("content-security-policy")
            .unwrap()
            .to_str()
            .unwrap(),
        APP_CSP
    );
    // Legacy pages keep today's CSP and no-store byte for byte.
    for p in ["/login", "/legacy"] {
        let r = c
            .get(format!("{}{}", fx.base, p))
            .header("cookie", format!("hboard_ui={}", fx.ui_secret))
            .send()
            .await
            .unwrap();
        assert_eq!(
            r.headers()
                .get("content-security-policy")
                .unwrap()
                .to_str()
                .unwrap(),
            CSP,
            "{p}"
        );
        assert_eq!(
            r.headers().get("cache-control").unwrap().to_str().unwrap(),
            "no-store",
            "{p}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn app_redirect_methods_fallback_404() {
    let d = fixture_dir("redir");
    let fx = fixture("redir", Some(d)).await;
    let c = client();
    // GET /app -> 308 to /app/ (redirects not followed).
    let r = c.get(format!("{}/app", fx.base)).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 308, "{}", r.status());
    assert_eq!(
        r.headers().get("location").unwrap().to_str().unwrap(),
        "/app/"
    );
    // Other methods on /app/ -> 405.
    let r = c.post(format!("{}/app/", fx.base)).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 405, "{}", r.status());
    // Extensionless unknown path -> index.html fallback with 200.
    let r = c
        .get(format!("{}/app/somepage", fx.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert!(r.text().await.unwrap().contains("s1 fixture"));
    // Unknown path with an extension -> 404.
    let r = c
        .get(format!("{}/app/missing.png", fx.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 404);
    // HEAD works.
    let r = c.head(format!("{}/app/", fx.base)).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 200);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn embedded_bundle_served_and_status_reports_app() {
    let fx = fixture("emb", None).await;
    let c = client();
    let r = c.get(format!("{}/app/", fx.base)).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(
        r.headers().get("content-type").expect("header"),
        "text/html; charset=utf-8"
    );
    let (_, index) = APP_FILES
        .iter()
        .find(|(path, _)| *path == "index.html")
        .unwrap();
    assert_eq!(r.bytes().await.unwrap().as_ref(), *index);
    let hashed = APP_FILES
        .iter()
        .map(|(path, _)| *path)
        .filter(|path| hboard::app::is_hashed_name(path));
    for p in hashed {
        let r = c
            .get(format!("{}/app/{}", fx.base, p))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200, "{p}");
        assert_eq!(
            r.headers().get("cache-control").unwrap().to_str().unwrap(),
            "public, max-age=31536000, immutable",
            "{p}"
        );
    }
    // /v1/status reports the app block of the bundle build.rs picked.
    let r = c
        .get(format!("{}/v1/status", fx.base))
        .header("cookie", format!("hboard_ui={}", fx.ui_secret))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 200);
    let v: serde_json::Value = r.json().await.unwrap();
    assert_eq!(
        v.json_field("app").json_field("source").as_str().unwrap(),
        env!("HB_APP_SOURCE"),
        "{}",
        v.json_field("app")
    );
    let expected_hash = hash_files(APP_FILES.iter().map(|&(p, b)| (p, b)));
    assert_eq!(
        v.json_field("app").json_field("hash").as_str().unwrap(),
        expected_hash,
        "{}",
        v.json_field("app")
    );
    let h = v.json_field("app").json_field("hash").as_str().unwrap();
    assert_eq!(h.len(), 16, "{h}");
    assert!(h.chars().all(|c| c.is_ascii_hexdigit()), "{h}");
    // /v1/* behaves as before without a cookie.
    let r = c
        .get(format!("{}/v1/status", fx.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 401);
}

#[test]
fn app_dir_missing_index_refuses_start_before_binding() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let home = temp_dir("ref-home");
    let proj = temp_dir("ref-proj");
    // Copy the repo's .hboard as the project config.
    copy_dir(&repo_root().join(".hboard"), &proj.join(".hboard"));
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            proj.display(),
            proj.join("board.db").display()
        ),
    )
    .unwrap();
    let empty = temp_dir("ref-empty-appdir"); // no index.html
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &home)
        .env("HBOARD_APP_DIR", &empty)
        .current_dir(&proj)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Must exit on its own within 2 s, before printing "listening on".
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(2),
            "did not refuse in 2s"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let mut out = String::new();
    if let Some(mut so) = child.stdout.take() {
        let mut r = BufReader::new(&mut so);
        let mut l = String::new();
        while r.read_line(&mut l).unwrap() > 0 {
            out.push_str(&l);
            l.clear();
        }
    }
    let mut err = String::new();
    if let Some(mut se) = child.stderr.take() {
        use std::io::Read;
        let _ = se.read_to_string(&mut err);
    }
    assert!(
        status.code().is_some() && status.code() != Some(0),
        "status: {status:?}"
    );
    assert!(!out.contains("listening on"), "bound anyway: {out}");
    assert!(
        out.contains("E-CFG-041") || err.contains("E-CFG-041"),
        "E-CFG-041 missing: out={out:?} err={err:?}"
    );
    assert!(
        out.contains("HBOARD_APP_DIR") || err.contains("HBOARD_APP_DIR"),
        "variable not named: {err}"
    );
}

#[tokio::test]
async fn app_dir_override_serves_built_bundle_and_reports_status() {
    let dir = temp_dir("built-app");
    let index = "<!DOCTYPE html><html><body>Built app</body></html>";
    let asset = "assets/app-0123456789abcdef.js";
    let script = "console.log(1)";
    std::fs::create_dir(dir.join("assets")).unwrap();
    std::fs::write(dir.join("index.html"), index).unwrap();
    std::fs::write(dir.join(asset), script).unwrap();
    let (home, addr, mut child) = app_daemon(Some(&dir), "127.0.0.1:0").await;
    let c = client();
    let r = c.get(format!("http://{addr}/app/")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.text().await.unwrap(), index);
    let r = c
        .get(format!("http://{addr}/app/{asset}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(
        r.headers().get("cache-control").expect("header"),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(r.text().await.unwrap(), script);

    let secret = std::fs::read_to_string(home.join(".hboard/ui-secret")).unwrap();
    let r = c
        .get(format!("http://{addr}/v1/status"))
        .header("Cookie", format!("hboard_ui={}", secret.trim()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let v: serde_json::Value = r.json().await.unwrap();
    let expected_hash =
        hash_files([(asset, script.as_bytes()), ("index.html", index.as_bytes())].into_iter());
    assert_eq!(
        *v.json_field("app"),
        serde_json::json!({
            "source": "dir",
            "hash": expected_hash,
            "embedded_source": env!("HB_APP_SOURCE")
        })
    );
    assert_bundle_cli(&home, &addr, "dir");
    child.kill().await.unwrap();
}

#[tokio::test]
async fn cli_reports_the_embedded_bundle_without_an_override() {
    let (home, addr, mut child) = app_daemon(None, "127.0.0.1:0").await;
    assert_bundle_cli(&home, &addr, env!("HB_APP_SOURCE"));
    child.kill().await.unwrap();
}

#[tokio::test]
async fn real_app_root_redirects_allowed_peers_and_keeps_legacy_protected() {
    let dir = temp_dir("root-app");
    std::fs::write(dir.join("index.html"), "<html>Real app</html>").unwrap();
    let (_home, addr, mut child) = app_daemon(Some(&dir), "0.0.0.0:0").await;
    let port = addr.parse::<std::net::SocketAddr>().unwrap().port();
    let base = format!("http://127.0.0.1:{port}");
    let client = client();
    for (path, location) in [
        ("/", "/app/"),
        ("/?project=x&next=a%2Fb", "/app/?project=x&next=a%2Fb"),
    ] {
        let response = client.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(response.status(), 303);
        assert_eq!(
            response.headers().get("location").expect("header"),
            location
        );
        assert_eq!(
            response.headers().get("cache-control").expect("header"),
            "no-store"
        );
    }
    let response = client.get(format!("{base}/legacy")).send().await.unwrap();
    assert_eq!(response.status(), 303);
    assert_eq!(
        response.headers().get("location").expect("header"),
        "/login"
    );

    // Connecting a UDP socket selects the machine's LAN address without
    // sending a packet. The HTTP probe then originates from that address.
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    socket.connect("192.0.2.1:80").unwrap();
    let lan = socket.local_addr().unwrap().ip();
    assert!(!hboard::api::server::peer_allowed(lan), "{lan}");
    let response = reqwest::Client::builder()
        .local_address(lan)
        .no_proxy()
        .build()
        .unwrap()
        .get(format!("http://{lan}:{port}/?project=x"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    let body: serde_json::Value = response.json().await.unwrap();
    assert_eq!(
        body.json_field("error").json_field("code"),
        "source_not_allowed"
    );
    child.kill().await.unwrap();
}

#[tokio::test]
async fn root_without_override_follows_the_embedded_bundle_source() {
    let (home, addr, mut child) = app_daemon(None, "127.0.0.1:0").await;
    let url = format!("http://{addr}/?project=default");
    let client = client();
    let response = client.get(&url).send().await.unwrap();
    assert_eq!(response.status(), 303);
    if env!("HB_APP_SOURCE") == "placeholder" {
        assert_eq!(
            response.headers().get("location").expect("header"),
            "/login"
        );
        let secret = std::fs::read_to_string(home.join(".hboard/ui-secret")).unwrap();
        let response = client
            .get(&url)
            .header("Cookie", format!("hboard_ui={}", secret.trim()))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let html = response.text().await.unwrap();
        assert!(html.contains("<h2>Needs you</h2>"));
        assert!(html.contains("action='/v1/records?project=default'"));
    } else {
        assert_eq!(
            response.headers().get("location").expect("header"),
            "/app/?project=default"
        );
        assert_eq!(
            response.headers().get("cache-control").expect("header"),
            "no-store"
        );
    }
    child.kill().await.unwrap();
}

fn assert_bundle_cli(home: &Path, addr: &str, served: &str) {
    let embedded = env!("HB_APP_SOURCE");
    let level = if embedded == "placeholder" {
        "warn"
    } else {
        "info"
    };
    let url = format!("http://{addr}");
    for args in [&["doctor"][..], &["status", "--url", &url][..]] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .args(args)
            .env("HOME", home)
            .output()
            .unwrap();
        let stdout = String::from_utf8(out.stdout).unwrap();
        let line = stdout
            .lines()
            .find(|line| line.starts_with(&format!("{level} embedded app bundle: {embedded}")))
            .unwrap_or_else(|| panic!("missing embedded app row in {args:?}: {stdout}"));
        if embedded == "placeholder" {
            assert!(line.contains("bash app/scripts/build.sh"), "{line}");
            assert!(line.contains("cargo build --release"), "{line}");
        }
        if args.first().copied() == Some("status") {
            assert!(out.status.success(), "status command failed");
            assert!(
                stdout
                    .lines()
                    .any(|line| line == format!("app.source: {served}")),
                "missing app.source line"
            );
        }
    }
}

async fn app_daemon(dir: Option<&Path>, listen: &str) -> (PathBuf, String, tokio::process::Child) {
    use std::process::Stdio;
    use tokio::io::AsyncBufReadExt;

    let home = temp_dir("ok-home");
    let proj = temp_dir("ok-proj");
    copy_dir(&repo_root().join(".hboard"), &proj.join(".hboard"));
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: {listen}\nlisten_all_interfaces: true\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            proj.display(),
            proj.join("board.db").display()
        ),
    )
    .unwrap();
    let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"));
    cmd.arg("daemon")
        .env("HOME", &home)
        .env_remove("HBOARD_APP_DIR")
        .current_dir(&proj)
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = dir {
        cmd.env("HBOARD_APP_DIR", dir);
    }
    let mut child = cmd.spawn().unwrap();
    let mut stdout = tokio::io::BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        stdout.read_line(&mut line),
    )
    .await
    .unwrap()
    .unwrap();
    let addr = line.trim_end().strip_prefix("listening on ").unwrap();
    (home, addr.into(), child)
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
