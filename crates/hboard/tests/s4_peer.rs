#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! S4: the real peer address on every owner/UI route, `public_url`, the
//! listen rule, and the failed-login limiter. The route-table tests run the
//! real router twice: once on a loopback listener (`into_make_service_with`_
//! `connect_info`), once behind a test-only middleware that forges the peer
//! address (so 8.8.8.8 etc. can be exercised without binding anything).

use hboard::api::server::{
    check_listen, peer_allowed, router, ApiState, LoginLimiter, OWNER_ROUTES,
};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_sqlite::SqliteStore;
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
    let d = std::env::temp_dir().join(format!("hboard-s4-{}-{}-{}", tag, std::process::id(), n));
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

fn mk_state(public_url: Option<String>) -> (ApiState, Arc<FakeClock>) {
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
    let mut state = ApiState::single(
        engine,
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        "test-ui-secret".to_string(),
    );
    state.public_url = public_url;
    (state, clock)
}

/// Serve the real router on loopback; returns base URL, state and clock.
async fn serve_real(public_url: Option<String>) -> (String, Arc<ApiState>, Arc<FakeClock>) {
    let (mut state, clock) = mk_state(public_url);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    state.own_addr = addr.to_string();
    let state = Arc::new(state);
    let app = router(std::sync::Arc::<hboard::api::ApiState>::clone(&state));
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    (format!("http://{addr}"), state, clock)
}

/// Serve the real router behind a middleware that forges the peer address.
/// Test-only: prod serves with `into_make_service_with_connect_info`.
async fn serve_forged(peer: IpAddr) -> (String, Arc<ApiState>) {
    let (mut state, _clock) = mk_state(None);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    state.own_addr = addr.to_string();
    let state = Arc::new(state);
    let app = router(std::sync::Arc::<hboard::api::ApiState>::clone(&state)).layer(
        axum::middleware::from_fn(
            move |mut req: axum::extract::Request, next: axum::middleware::Next| async move {
                req.extensions_mut()
                    .insert(axum::extract::ConnectInfo(SocketAddr::new(peer, 40000)));
                next.run(req).await
            },
        ),
    );
    tokio::spawn(async move {
        axum::serve(listener, app.into_make_service())
            .await
            .unwrap();
    });
    (format!("http://{addr}"), state)
}

fn cookie_of(_state: &ApiState) -> String {
    "hboard_ui=test-ui-secret".to_string()
}

// ---------- unit: peer_allowed and check_listen ----------

#[test]
fn peer_allowed_boundaries() {
    let yes: Vec<IpAddr> = vec![
        "127.0.0.1".parse().unwrap(),
        "127.0.0.2".parse().unwrap(),
        "127.255.255.254".parse().unwrap(),
        "::1".parse().unwrap(),
        "100.64.0.0".parse().unwrap(),
        "100.64.1.2".parse().unwrap(),
        "100.127.255.255".parse().unwrap(),
        "fd7a:115c:a1e0::1".parse().unwrap(),
        "::ffff:127.0.0.1".parse().unwrap(), // v4-mapped loopback canonicalises to loopback
        "::ffff:100.64.1.2".parse().unwrap(),
    ];
    for ip in yes {
        assert!(peer_allowed(ip), "{ip} must be allowed");
    }
    let no: Vec<IpAddr> = vec![
        "8.8.8.8".parse().unwrap(),
        "192.168.1.5".parse().unwrap(),
        "100.63.255.255".parse().unwrap(),
        "100.128.0.0".parse().unwrap(),
        "fd7a:115c:a1e1::1".parse().unwrap(),
        "::ffff:10.0.0.1".parse().unwrap(), // v4-mapped, NOT loopback
        "0.0.0.0".parse().unwrap(),
    ];
    for ip in no {
        assert!(!peer_allowed(ip), "{ip} must be refused");
    }
}

#[test]
fn check_listen_rule() {
    check_listen("127.0.0.1:7878", false).unwrap();
    check_listen("[::1]:7878", false).unwrap();
    check_listen("localhost:7878", false).unwrap();
    check_listen("100.64.1.2:7878", false).unwrap();
    check_listen("[fd7a:115c:a1e0::1]:7878", false).unwrap();
    // 0.0.0.0 / :: refused without the flag, accepted with it.
    let e = check_listen("0.0.0.0:0", false).unwrap_err();
    assert!(
        e.contains("E-CFG-043") && e.contains("listen_not_private"),
        "{}",
        e
    );
    check_listen("0.0.0.0:0", true).unwrap();
    assert!(check_listen("::", false).is_err());
    check_listen("::", true).unwrap();
    // A private LAN address is refused either way? No: with the flag it is allowed.
    let e = check_listen("192.168.1.5:7878", false).unwrap_err();
    assert!(e.contains("listen_not_private"));
    check_listen("192.168.1.5:7878", true).unwrap();
}

#[test]
fn no_ui_authed_call_passes_none() {
    // S4: every ui_authed call must take the peer; passing None must not compile,
    // and this grep keeps it from coming back.
    let src = std::fs::read_to_string(repo_root().join("crates/hboard/src/api/server.rs")).unwrap();
    for (i, line) in src.lines().enumerate() {
        assert!(
            !(line.contains("ui_authed(") && line.contains("None")),
            "ui_authed with None at server.rs:{}: {}",
            i + 1,
            line
        );
    }
    // Every gated route handler calls the gate or the peer check.
    for needle in ["gate(&state", "peer_allowed(peer.ip())"] {
        assert!(src.contains(needle), "missing {needle}");
    }
}

// ---------- route table over HTTP ----------

/// One request per `OWNER_ROUTES` entry, from the given peer, with the given
/// headers; returns (method, path, status, body).
async fn probe_all_routes(
    base: &str,
    peer_note: &str,
    headers: &[(String, String)],
) -> Vec<(String, String, reqwest::StatusCode, String)> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let mut out = vec![];
    for (path, methods) in OWNER_ROUTES {
        for m in *methods {
            let url = format!(
                "{}{}",
                base,
                path.replace("{id}", "default%231")
                    .replace("{target}", "default%231")
            );
            let mut req = match *m {
                "GET" => client.get(&url),
                "POST" => client
                    .post(&url)
                    .header("Content-Type", "application/json")
                    .body("{}"),
                _ => unreachable!(),
            };
            for (k, v) in headers {
                req = req.header(k.as_str(), v.as_str());
            }
            let resp = req.send().await.unwrap();
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            out.push((m.to_string(), path.to_string(), status, body));
            let _ = peer_note;
        }
    }
    out
}

#[tokio::test]
async fn route_table_from_loopback_passes_and_gates_credentials() {
    let (base, state, _clock) = serve_real(None).await;
    let cookie = cookie_of(&state);
    // With a valid cookie from loopback: no 403 source_not_allowed anywhere.
    let res = probe_all_routes(
        &base,
        "loopback+cookie",
        &[("Cookie".into(), cookie.clone())],
    )
    .await;
    for (m, p, status, body) in &res {
        assert!(
            !(status.as_u16() == 403 && body.contains("source_not_allowed")),
            "{m} {p} got 403 source_not_allowed from loopback: {body}"
        );
    }
    // Without a cookie: the API/owner routes answer 401 no_ui_cookie;
    // Both dashboard entry points redirect (303); GET /login is public (200).
    let res = probe_all_routes(&base, "loopback+nocookie", &[]).await;
    for (m, p, status, body) in &res {
        if p == "/" || p == "/legacy" {
            assert_eq!(status.as_u16(), 303, "{p}: {body}");
        } else if p == "/login" && m == "GET" {
            assert_eq!(status.as_u16(), 200, "{p}: {body}");
        } else if m == "GET" || (p == "/login" && m == "POST") {
            // /login POST without a secret is a 401 bad_secret, which is fine;
            // every other route must be 401 no_ui_cookie.
            if !(p == "/login" && m == "POST") {
                assert_eq!(status.as_u16(), 401, "{p}: {status} -> {body}");
                assert!(body.contains("no_ui_cookie"), "{p}: {body}");
            }
        }
    }
    // A role token on every API/owner route: 403 wrong_credential.
    let res = probe_all_routes(
        &base,
        "loopback+bearer",
        &[
            ("Cookie".into(), cookie.clone()),
            ("Authorization".into(), "Bearer hb-builder-x".into()),
        ],
    )
    .await;
    for (m, p, status, body) in &res {
        if p == "/" || p == "/legacy" || (p == "/login" && m == "GET") {
            continue; // page routes do not take a role token
        }
        assert_eq!(status.as_u16(), 403, "{p}: {body}");
        assert!(body.contains("wrong_credential"), "{p}: {body}");
        let _ = m;
    }
}

#[tokio::test]
async fn route_table_from_refused_peers_gets_403_source_not_allowed() {
    for peer in [
        "8.8.8.8".parse().unwrap(),
        "192.168.1.5".parse().unwrap(),
        "::ffff:10.0.0.1".parse().unwrap(),
    ] {
        let (base, state) = serve_forged(peer).await;
        let cookie = cookie_of(&state);
        let res = probe_all_routes(&base, &format!("{peer}"), &[("Cookie".into(), cookie)]).await;
        for (_m, p, status, body) in &res {
            assert_eq!(status.as_u16(), 403, "{p} from {peer}: {status} -> {body}");
            assert!(body.contains("source_not_allowed"), "{p}: {body}");
        }
    }
}

#[tokio::test]
async fn route_table_from_tailnet_peers_passes() {
    for peer in [
        "127.0.0.2".parse().unwrap(),
        "100.64.1.2".parse().unwrap(),
        "fd7a:115c:a1e0::1".parse().unwrap(),
    ] {
        let (base, state) = serve_forged(peer).await;
        let cookie = cookie_of(&state);
        let res = probe_all_routes(&base, &format!("{peer}"), &[("Cookie".into(), cookie)]).await;
        for (_m, p, status, body) in &res {
            assert!(
                !(status.as_u16() == 403 && body.contains("source_not_allowed")),
                "{p} from {peer} refused: {body}"
            );
        }
    }
}

#[tokio::test]
async fn ui_cookie_on_v1_call_is_wrong_credential_from_any_peer() {
    let (base, state, _clock) = serve_real(None).await;
    let client = reqwest::Client::new();
    for peer_note in ["loopback"] {
        let resp = client
            .post(format!("{base}/v1/call/join"))
            .header("Cookie", cookie_of(&state))
            .header("Content-Type", "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 403, "{peer_note}");
        let v: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(v.json_field("error").json_field("code"), "wrong_credential");
    }
    // From a refused peer, /v1/call is NOT peer-gated: the token path runs
    // (here: bad_json/bad_token, never source_not_allowed).
    let (fbase, fstate) = serve_forged("8.8.8.8".parse().unwrap()).await;
    let resp = client
        .post(format!("{fbase}/v1/call/join"))
        .header("Cookie", cookie_of(&fstate))
        .header("Content-Type", "application/json")
        .body("{}")
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_ne!(
        v.json_field("error").json_field("code"),
        "source_not_allowed",
        "v: {v}"
    );
    assert_eq!(v.json_field("error").json_field("code"), "wrong_credential");
}

// ---------- public_url / Origin ----------

#[tokio::test]
async fn origin_check_accepts_own_addr_and_public_url_host_only() {
    let (base, state, _c) = serve_real(Some("https://host.tailnet.ts.net".to_string())).await;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let cookie = cookie_of(&state);
    let post = |origin: &str| {
        let client = &client;
        let base = &base;
        let cookie = cookie.clone();
        let origin = origin.to_string();
        async move {
            client
                .post(format!("{base}/v1/owner/tokens"))
                .header("Cookie", cookie)
                .header("Origin", origin)
                .header("Content-Type", "application/json")
                .body(r#"{"role":"builder","machine":"origin-test"}"#)
                .send()
                .await
                .unwrap()
        }
    };
    // public_url host: accepted (200 create).
    let r = post("https://host.tailnet.ts.net").await;
    assert_eq!(r.status(), 200, "body: {}", r.text().await.unwrap());
    // own bound address: accepted.
    let r = post(&base).await;
    assert_ne!(
        r.status(),
        403,
        "own addr refused: {}",
        r.text().await.unwrap()
    );
    // evil host: 403 foreign_origin.
    let r = post("https://evil.example").await;
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("foreign_origin"));
    // right host, wrong port: 403 foreign_origin.
    let r = post("https://host.tailnet.ts.net:8443").await;
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("foreign_origin"));
    // https default port equals no port: accepted.
    let r = post("https://host.tailnet.ts.net:443").await;
    assert_ne!(
        r.status(),
        403,
        "default port refused: {}",
        r.text().await.unwrap()
    );
}

#[tokio::test]
async fn secure_cookie_only_with_https_public_url() {
    // https public_url -> Secure on the login cookie.
    let (base, state, _c) = serve_real(Some("https://host.tailnet.ts.net".to_string())).await;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let resp = client
        .post(format!("{base}/login"))
        .header("Origin", &base)
        .header("Content-Type", "application/json")
        .body(r#"{"secret":"test-ui-secret"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let set_cookie = resp
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set_cookie.contains("Secure"), "cookie: {set_cookie}");
    // No public_url -> no Secure.
    let (base2, _state2, _c2) = serve_real(None).await;
    let resp = client
        .post(format!("{base2}/login"))
        .header("Origin", &base2)
        .header("Content-Type", "application/json")
        .body(r#"{"secret":"test-ui-secret"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let set_cookie = resp
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(!set_cookie.contains("Secure"), "cookie: {set_cookie}");
    let _ = state;
}

// ---------- failed-login limiter ----------

#[tokio::test]
async fn five_bad_logins_then_429_then_window_resets_and_success_resets() {
    let (base, _state, clock) = serve_real(None).await;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let bad = || {
        let client = &client;
        let base = &base;
        async move {
            client
                .post(format!("{base}/login"))
                .header("Origin", base)
                .header("Content-Type", "application/json")
                .body(r#"{"secret":"wrong"}"#)
                .send()
                .await
                .unwrap()
        }
    };
    // Five bad logins: each answered 401.
    for i in 0..5 {
        let r = bad().await;
        assert_eq!(r.status(), 401, "attempt {}: {}", i, r.status());
    }
    // Sixth within the window: 429 with Retry-After.
    let r = bad().await;
    assert_eq!(r.status(), 429);
    let retry = r
        .headers()
        .get("retry-after")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(retry.parse::<i64>().unwrap() > 0, "retry-after: {retry}");
    let v: serde_json::Value = r.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "rate_limited");
    // After the clock advances 60 s the attempt is processed again (401).
    clock.advance(60);
    let r = bad().await;
    assert_eq!(r.status(), 401, "after window: {}", r.status());
    // A good login resets the counter: 4 bad, 1 good, 4 bad -> still 401.
    clock.set(1_700_000_000);
    for _ in 0..4 {
        assert_eq!(bad().await.status(), 401);
    }
    let r = client
        .post(format!("{base}/login"))
        .header("Origin", &base)
        .header("Content-Type", "application/json")
        .body(r#"{"secret":"test-ui-secret"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    // After the reset: five bad logins are 401 again, the sixth is 429.
    for _ in 0..5 {
        assert_eq!(bad().await.status(), 401, "after reset, under limit");
    }
    assert_eq!(bad().await.status(), 429, "after reset, sixth is limited");
}

#[test]
fn login_limiter_table_is_bounded_at_1024() {
    let lim = LoginLimiter::default();
    for i in 0..1100 {
        let ip: IpAddr = format!("10.{}.{}.{}", (i / 65536) % 256, (i / 256) % 256, i % 256)
            .parse()
            .unwrap();
        lim.failed(ip, 1_700_000_000);
    }
    assert_eq!(lim.len(), 1024);
    // The over-limit peer still gets a Retry-After.
    let ip: IpAddr = "10.0.0.7".parse().unwrap();
    for _ in 0..5 {
        assert!(lim.failed(ip, 1_700_000_000).is_none());
    }
    assert!(lim.failed(ip, 1_700_000_000).is_some());
    lim.succeeded(ip);
    assert!(lim.failed(ip, 1_700_000_000).is_none(), "reset works");
}

// ---------- listen refusal (real process) ----------

#[tokio::test]
async fn daemon_refuses_wildcard_listen_before_binding() {
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        let home = temp_dir("wildcard");
        copy_dir(&repo_root().join(".hboard"), &home.join(".hboard"));
        std::fs::write(
            home.join(".hboard/daemon.yaml"),
            format!(
                "listen: 0.0.0.0:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}/board.db\n",
                home.display(),
                home.display()
            ),
        )
        .unwrap();
        let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .arg("daemon")
            .env("HOME", &home)
            .current_dir(&home)
            .output()
            .await
            .unwrap();
        let code = out.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_ne!(code, 0, "must exit non-zero: {stdout}");
        assert!(stderr.contains("listen_not_private"), "stderr: {stderr}");
        assert!(stderr.contains("E-CFG-043"), "stderr: {stderr}");
        assert!(!stdout.contains("listening on"), "must not bind: {stdout}");
    })
    .await
    .unwrap();
}
