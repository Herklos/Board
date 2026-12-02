#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! S5: device sessions and pairing. `hboard pair` mints a 128-bit code on
//! the daemon (owner credential); the other device opens /pair?code=... (a
//! confirmation page that never consumes the code) and POSTs /pair, which
//! consumes the code atomically and returns a device token once. The token
//! then works as the UI cookie or a Bearer credential on every owner route;
//! the file secret counts from loopback only. Revocation and idle expiry
//! refuse the next call. Only hashes are stored; the log never sees a code,
//! a token or a query string.

use hboard::api::server::{peer_allowed, router, ApiState};
use hboard::tokens::hash_token;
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
    let d = std::env::temp_dir().join(format!("hboard-s5-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const SECRET: &str = "s5-ui-secret";

fn mk_state() -> (ApiState, Arc<FakeClock>) {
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
    let state = ApiState::single(
        engine,
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        SECRET.to_string(),
    );
    (state, clock)
}

/// Serve the real router on loopback (real peer address), with a tweak hook.
async fn serve_real_with(
    tweak: impl FnOnce(&mut ApiState),
) -> (String, Arc<ApiState>, Arc<FakeClock>) {
    let (mut state, clock) = mk_state();
    tweak(&mut state);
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

async fn serve_real() -> (String, Arc<ApiState>, Arc<FakeClock>) {
    serve_real_with(|_| {}).await
}

/// Serve the real router behind a middleware that forges the peer address.
async fn serve_forged(peer: IpAddr) -> (String, Arc<ApiState>) {
    let (mut state, _clock) = mk_state();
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

fn owner_cookie() -> String {
    format!("hboard_ui={SECRET}")
}

/// Mint a pairing code through the owner route; returns the code.
async fn mint_code(client: &reqwest::Client, base: &str) -> String {
    let resp = client
        .post(format!("{base}/v1/owner/pair-codes"))
        .header("Cookie", owner_cookie())
        .header("Origin", base)
        .json(&serde_json::json!({ "label": "phone" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200, "mint failed: {:?}", resp.status());
    let v: serde_json::Value = resp.json().await.unwrap();
    v.json_field("code").as_str().unwrap().to_string()
}

fn quiet_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

struct OpenedPair {
    status: u16,
    body: String,
}

/// GET the printed link without letting reqwest drop the pairing cookie.
async fn open_pair_link(base: &str, code: &str) -> OpenedPair {
    let client = quiet_client();
    let link = format!("{base}/pair?code={code}");
    let first = client.get(&link).send().await.unwrap();
    if first.status() != reqwest::StatusCode::SEE_OTHER {
        return OpenedPair {
            status: first.status().as_u16(),
            body: first.text().await.unwrap(),
        };
    }
    let loc = first
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .to_string();
    let cookie = first
        .headers()
        .get(reqwest::header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let page = format!("{base}{loc}");
    let second = client
        .get(&page)
        .header(reqwest::header::COOKIE, cookie)
        .send()
        .await
        .unwrap();
    OpenedPair {
        status: second.status().as_u16(),
        body: second.text().await.unwrap(),
    }
}

/// POST /pair with a code; returns (status, body text).
async fn pair_post(client: &reqwest::Client, base: &str, code: &str) -> (u16, String) {
    let resp = client
        .post(format!("{base}/pair"))
        .header("Origin", base)
        .json(&serde_json::json!({ "code": code }))
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.text().await.unwrap())
}

/// Pair once; returns (device token, device id).
async fn pair_once(client: &reqwest::Client, base: &str) -> (String, String) {
    let code = mint_code(client, base).await;
    let (status, body) = pair_post(client, base, &code).await;
    assert_eq!(status, 200, "pair failed: {body}");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    (
        v.json_field("token").as_str().unwrap().to_string(),
        v.json_field("device_id").as_str().unwrap().to_string(),
    )
}

// ---------- pairing code lifecycle ----------

#[tokio::test]
async fn pair_code_valid_299s_refused_at_301() {
    let (base, _state, clock) = serve_real().await;
    let client = reqwest::Client::new();
    let code = mint_code(&client, &base).await;
    let code2 = mint_code(&client, &base).await; // same t0, expires t0+300
                                                 // GET page works and does not consume.
    let page = open_pair_link(&base, &code).await;
    assert_eq!(page.status, 200);
    assert!(page.body.contains("phone"));
    clock.advance(299);
    let (status, body) = pair_post(&client, &base, &code).await;
    assert_eq!(status, 200, "code must be valid at 299 s: {body}");
    clock.advance(1); // now t0+300: expires_at == now is expired
    let (status, body) = pair_post(&client, &base, &code2).await;
    assert_eq!(status, 403, "code must be refused at 300 s: {body}");
    assert!(body.contains("bad_code"));
}

#[tokio::test]
async fn pair_get_page_never_consumes_the_code() {
    let (base, _state, _clock) = serve_real().await;
    let client = reqwest::Client::new();
    let code = mint_code(&client, &base).await;
    for _ in 0..3 {
        let page = open_pair_link(&base, &code).await;
        assert_eq!(page.status, 200);
    }
    // Still usable afterwards.
    let (status, _) = pair_post(&client, &base, &code).await;
    assert_eq!(status, 200);
    // And now consumed: the GET page says invalid/used, POST refuses.
    let page = open_pair_link(&base, &code).await;
    assert_eq!(page.status, 403);
    let (status, _) = pair_post(&client, &base, &code).await;
    assert_eq!(status, 403);
}

/// W12-1: a missing or spent pairing link is a real page. Unknown, used and
/// expired share one sentence. A JSON POST keeps the old body byte for byte.
#[tokio::test]
async fn pair_missing_and_spent_pages_and_json_post_unchanged() {
    let (base, _state, clock) = serve_real().await;
    let client = quiet_client();
    let incomplete = "This pairing link is incomplete.";
    let spent =
        "This pairing link was already used or has expired. Ask for a new one with hboard pair.";
    let bad_json = r#"{"error":{"code":"bad_code","next":"Run `hboard pair` again on the daemon host.","rule":"This pairing code is invalid, used or expired."},"ok":false}"#;

    let missing = client.get(format!("{base}/pair")).send().await.unwrap();
    assert_eq!(missing.status(), 400, "missing code stays 400");
    let missing_body = missing.text().await.unwrap();
    assert!(
        missing_body.contains("<meta name='viewport'"),
        "viewport: {missing_body}"
    );
    assert!(
        missing_body.contains(incomplete),
        "incomplete sentence: {missing_body}"
    );
    assert!(
        missing_body.contains("href=\"/app/\""),
        "forward link: {missing_body}"
    );
    assert!(
        missing_body.contains(">Open HBoard</a>"),
        "link text: {missing_body}"
    );

    let used = mint_code(&client, &base).await;
    let (status, _) = pair_post(&client, &base, &used).await;
    assert_eq!(status, 200, "first pair must succeed");
    let used_page = client
        .get(format!("{base}/pair?code={used}"))
        .send()
        .await
        .unwrap();
    assert_eq!(used_page.status(), 403, "spent link stays 403");
    let used_body = used_page.text().await.unwrap();
    assert!(used_body.contains(spent), "shared sentence: {used_body}");
    assert!(
        used_body.contains("<meta name='viewport'"),
        "viewport: {used_body}"
    );
    assert!(
        used_body.contains("href=\"/app/\""),
        "forward link: {used_body}"
    );
    assert!(
        !used_body.contains(&used),
        "page must not print the code: {used_body}"
    );

    let unknown = client
        .get(format!("{base}/pair?code=deadbeef"))
        .send()
        .await
        .unwrap();
    assert_eq!(unknown.status(), 403, "unknown code stays 403");
    let unknown_body = unknown.text().await.unwrap();
    assert_eq!(unknown_body, used_body, "unknown and used share one page");

    let expired = mint_code(&client, &base).await;
    clock.advance(300);
    let expired_page = client
        .get(format!("{base}/pair?code={expired}"))
        .send()
        .await
        .unwrap();
    assert_eq!(expired_page.status(), 403, "expired code stays 403");
    assert_eq!(
        expired_page.text().await.unwrap(),
        used_body,
        "expired, used and unknown share one page"
    );

    for code in [&used, &expired, "deadbeef"] {
        let (status, body) = pair_post(&client, &base, code).await;
        assert_eq!(status, 403, "json post {code}: {body}");
        assert_eq!(body, bad_json, "json body changed: {body}");
    }

    let form = client
        .post(format!("{base}/pair"))
        .header("Origin", &base)
        .form(&[("code", used.as_str())])
        .send()
        .await
        .unwrap();
    assert_eq!(form.status(), 403, "form post of a spent code stays 403");
    let form_body = form.text().await.unwrap();
    assert_eq!(form_body, used_body, "form post uses the shared page");
}

/// W8-3: the /pair confirmation control is a 44 px touch target — the page
/// is confirmed with a thumb on the pairing phone.
#[tokio::test]
async fn pair_page_controls_are_at_least_44px() {
    let (base, _state, _clock) = serve_real().await;
    let client = reqwest::Client::new();
    let code = mint_code(&client, &base).await;
    let page = open_pair_link(&base, &code).await;
    assert_eq!(page.status, 200);
    let body = page.body;
    assert!(body.contains("<button"), "pair button present: {body}");
    assert!(
        body.contains("min-height:44px"),
        "44 px touch target CSS missing on /pair: {body}"
    );
}

/// W10-3: the printed link 303s to a code-less page. Later URLs, including
/// the form POST, do not carry the code. Replaying the code is still refused.
#[tokio::test]
async fn pairing_link_drops_the_code_from_later_urls() {
    let (base, _state, _clock) = serve_real().await;
    let client = quiet_client();
    let code = mint_code(&client, &base).await;
    let link = format!("{base}/pair?code={code}");
    let first = client.get(&link).send().await.unwrap();
    assert_eq!(first.status(), 303);
    let loc = first
        .headers()
        .get(reqwest::header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(loc, "/pair");
    let set_cookie = first
        .headers()
        .get(reqwest::header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set_cookie.starts_with(&format!("hboard_pair={code};")));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Strict"));
    assert!(set_cookie.contains("Path=/pair"));
    assert!(set_cookie.contains("Max-Age=300"));
    let page_url = format!("{base}{loc}");
    let cookie = set_cookie.split(';').next().unwrap();
    let page = client
        .get(&page_url)
        .header(reqwest::header::COOKIE, cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(page.status(), 200);
    let html = page.text().await.unwrap();
    assert!(html.contains(&format!("value=\"{code}\"")));
    let post_url = format!("{base}/pair");
    let posted = client
        .post(&post_url)
        .header("Origin", &base)
        .header(reqwest::header::COOKIE, cookie)
        .form(&[("code", code.as_str())])
        .send()
        .await
        .unwrap();
    assert_eq!(posted.status(), 303);
    let posted_loc = posted
        .headers()
        .get(reqwest::header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(posted_loc, "/app/");
    let cleared = posted
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .any(|v| v.contains("hboard_pair=;") && v.contains("Max-Age=0"));
    assert!(cleared, "POST must delete the pairing cookie");
    for url in [loc, &page_url, &post_url, posted_loc] {
        assert!(!url.contains(&code), "{url}");
        assert!(!url.contains("code="), "{url}");
    }
    let (status, body) = pair_post(&client, &base, &code).await;
    assert_eq!(status, 403, "{body}");
    assert!(body.contains("bad_code"));
    let replay = client.get(&link).send().await.unwrap();
    assert_eq!(replay.status(), 403);
    assert!(replay.headers().get(reqwest::header::SET_COOKIE).is_none());
}

#[tokio::test]
async fn pair_concurrent_posts_exactly_one_winner() {
    let (base, _state, _clock) = serve_real().await;
    let client = reqwest::Client::new();
    let code = mint_code(&client, &base).await;
    let mut handles = vec![];
    for _ in 0..20 {
        let client = client.clone();
        let base = base.clone();
        let code = code.clone();
        handles.push(tokio::spawn(async move {
            pair_post(&client, &base, &code).await
        }));
    }
    let mut wins = 0;
    let mut refused = 0;
    for h in handles {
        let (status, body) = h.await.unwrap();
        match status {
            200 => wins += 1,
            // Losers get bad_code until the shared /login-style limiter
            // trips, then 429 rate_limited: both refuse the pair.
            403 => {
                assert!(body.contains("bad_code"), "{body}");
                refused += 1;
            }
            429 => {
                assert!(body.contains("rate_limited"), "{body}");
                refused += 1;
            }
            other => panic!("unexpected status {other}: {body}"),
        }
    }
    assert_eq!(wins, 1, "exactly one pair must win");
    assert_eq!(refused, 19);
}

#[tokio::test]
async fn pair_bad_codes_hit_the_limiter_429() {
    let (base, _state, _clock) = serve_real().await;
    let client = reqwest::Client::new();
    for i in 0..5 {
        let (status, _) = pair_post(&client, &base, "deadbeef").await;
        assert_eq!(status, 403, "attempt {i}");
    }
    let resp = client
        .post(format!("{base}/pair"))
        .header("Origin", &base)
        .json(&serde_json::json!({ "code": "deadbeef" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 429);
    assert!(resp.headers().get("retry-after").is_some());
}

#[tokio::test]
async fn pair_post_rejects_role_token_and_foreign_origin() {
    let (base, _state, _clock) = serve_real().await;
    let client = reqwest::Client::new();
    let code = mint_code(&client, &base).await;
    // A role token on /pair is the wrong credential.
    let r = client
        .post(format!("{base}/pair"))
        .header("Origin", &base)
        .header("Authorization", "Bearer hb_role_token")
        .json(&serde_json::json!({ "code": code }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("wrong_credential"));
    // Cross-site POST: foreign Origin -> 403 foreign_origin, code NOT consumed.
    let r = client
        .post(format!("{base}/pair"))
        .header("Origin", "https://evil.example.com")
        .header("Host", base.trim_start_matches("http://"))
        .json(&serde_json::json!({ "code": code }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("foreign_origin"));
    let (status, _) = pair_post(&client, &base, &code).await;
    assert_eq!(status, 200, "the code must survive the CSRF attempt");
}

/// W3-2: a successful /pair FORM post answers 303 to /app/ with the session
/// cookie; the JSON branch is unchanged (token once, no redirect).
#[tokio::test]
async fn pair_form_post_redirects_to_app_and_json_stays_token_once() {
    let (base, _state, _clock) = serve_real().await;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let code = mint_code(&client, &base).await;
    let resp = client
        .post(format!("{base}/pair"))
        .header("Origin", &base)
        .form(&[("code", code.as_str())])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 303);
    assert_eq!(resp.headers().get("location").unwrap(), "/app/");
    let sc = resp
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(sc.contains("hboard_ui="));
    // The cookie works on an owner route immediately.
    let token = sc
        .split(';')
        .next()
        .unwrap()
        .strip_prefix("hboard_ui=")
        .unwrap()
        .to_string();
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Cookie", format!("hboard_ui={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    // JSON branch unchanged: token once, no Location header.
    let code2 = mint_code(&client, &base).await;
    let resp = client
        .post(format!("{base}/pair"))
        .header("Origin", &base)
        .json(&serde_json::json!({ "code": code2 }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert!(resp.headers().get("location").is_none());
    let v: serde_json::Value = resp.json().await.unwrap();
    assert!(v.json_field("token").is_string() && v.json_field("device_id").is_string());
}

// ---------- device sessions on owner routes ----------

#[tokio::test]
async fn device_token_works_as_cookie_and_bearer_on_owner_routes() {
    let (base, _state, _clock) = serve_real().await;
    let client = reqwest::Client::new();
    let (token, _id) = pair_once(&client, &base).await;
    // Cookie form.
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Cookie", format!("hboard_ui={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    // Bearer form.
    let r = client
        .get(format!("{base}/v1/owner/devices"))
        .header("Authorization", format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    // A role token is still refused on the same routes.
    let r = client
        .get(format!("{base}/v1/owner/devices"))
        .header("Authorization", "Bearer hb_not_a_device")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("wrong_credential"));
}

#[tokio::test]
async fn revoked_device_refused_on_next_call_cookie_and_bearer() {
    let (base, _state, _clock) = serve_real().await;
    let client = reqwest::Client::new();
    let (token, id) = pair_once(&client, &base).await;
    let cookie = format!("hboard_ui={token}");
    // Works before revoke.
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    // Revoke through the owner route (file secret, loopback).
    let r = client
        .post(format!("{base}/v1/owner/devices/{id}/revoke"))
        .header("Cookie", owner_cookie())
        .header("Origin", &base)
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    // Cookie: 403 device_expired on the very next call.
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("device_expired"));
    // Bearer: same.
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Authorization", format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("device_expired"));
    // Revoking again: unknown_device.
    let r = client
        .post(format!("{base}/v1/owner/devices/{id}/revoke"))
        .header("Cookie", owner_cookie())
        .header("Origin", &base)
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
}

#[tokio::test]
async fn idle_expired_device_refused() {
    let (base, _state, clock) = serve_real_with(|s| s.device_idle_secs = 100).await;
    let client = reqwest::Client::new();
    let (token, _id) = pair_once(&client, &base).await;
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Cookie", format!("hboard_ui={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    clock.advance(101);
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Cookie", format!("hboard_ui={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("device_expired"));
}

#[tokio::test]
async fn login_mints_device_cookie_never_the_file_secret() {
    let (base, _state, _clock) = serve_real().await;
    let client = reqwest::Client::new();
    let r = client
        .post(format!("{base}/login"))
        .header("Origin", &base)
        .json(&serde_json::json!({ "secret": SECRET }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let cookie = r
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let token = cookie
        .split(';')
        .next()
        .unwrap()
        .strip_prefix("hboard_ui=")
        .unwrap()
        .to_string();
    assert_ne!(token, SECRET, "the cookie must not carry the file secret");
    // The device cookie works on gated routes...
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Cookie", format!("hboard_ui={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    // ...and the file secret cookie still works from loopback.
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Cookie", owner_cookie())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
}

#[tokio::test]
async fn file_secret_from_tailnet_peer_gets_pair_required_not_a_session() {
    // Tailnet peer (allowed by the peer check, but not loopback).
    let (base, _state) = serve_forged("100.64.9.9".parse().unwrap()).await;
    let client = reqwest::Client::new();
    // Correct secret from a non-loopback peer: 403 pair_required.
    let r = client
        .post(format!("{base}/login"))
        .header("Origin", &base)
        .json(&serde_json::json!({ "secret": SECRET }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("pair_required"));
    // The file secret cookie is not accepted from a non-loopback peer.
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Cookie", owner_cookie())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    assert!(r.text().await.unwrap().contains("no_ui_cookie"));
    // A device token minted on a different daemon is unknown here.
    let (base2, _s2, _c2) = serve_real().await;
    let client2 = reqwest::Client::new();
    let (token, _id) = pair_once(&client2, &base2).await;
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Authorization", format!("Bearer {token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403); // wrong_credential: unknown to this daemon
}

#[tokio::test]
async fn loopback_peer_any_127_address_can_log_in() {
    let (base, _state) = serve_forged("127.0.0.5".parse().unwrap()).await;
    let client = reqwest::Client::new();
    let r = client
        .post(format!("{base}/login"))
        .header("Origin", &base)
        .json(&serde_json::json!({ "secret": SECRET }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers().get("set-cookie").is_some());
}

#[tokio::test]
async fn owner_list_devices_never_exposes_hash_or_token() {
    let (base, _state, _clock) = serve_real().await;
    let client = reqwest::Client::new();
    let (token, id) = pair_once(&client, &base).await;
    let r = client
        .get(format!("{base}/v1/owner/devices"))
        .header("Cookie", owner_cookie())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let body = r.text().await.unwrap();
    assert!(body.contains(&id), "list must show the device id: {body}");
    assert!(body.contains("phone"), "list must show the label: {body}");
    assert!(!body.contains(&token), "list must not contain the token");
    assert!(
        !body.contains(&hash_token(&token)),
        "list must not contain the token hash"
    );
}

#[tokio::test]
async fn new_owner_routes_require_owner_credential_and_peer() {
    let (base, _state, _clock) = serve_real().await;
    let client = reqwest::Client::new();
    // No cookie at all.
    for (method, path) in [
        ("POST", "/v1/owner/pair-codes"),
        ("GET", "/v1/owner/devices"),
        ("POST", "/v1/owner/devices/dev-x/revoke"),
    ] {
        let req = match method {
            "POST" => client.post(format!("{base}{path}")),
            _ => client.get(format!("{base}{path}")),
        };
        let r = req.header("Origin", &base).send().await.unwrap();
        assert_eq!(r.status(), 401, "{method} {path}");
        assert!(r.text().await.unwrap().contains("no_ui_cookie"));
    }
    // Role token.
    let r = client
        .post(format!("{base}/v1/owner/pair-codes"))
        .header("Origin", &base)
        .header("Authorization", "Bearer hb_role_x")
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("wrong_credential"));
    // Refused peer (public IP): 403 source_not_allowed even with the cookie.
    let (base2, _s) = serve_forged("8.8.8.8".parse().unwrap()).await;
    let r = client
        .get(format!("{base2}/v1/owner/devices"))
        .header("Cookie", owner_cookie())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("source_not_allowed"));
    assert!(peer_allowed("100.64.1.1".parse().unwrap()));
}

// ---------- storage: only hashes on disk, file mode 0600 ----------

#[tokio::test]
async fn devices_db_file_holds_only_hashes_and_is_mode_600() {
    let dir = temp_dir("db");
    let db_path = dir.join("devices.db");
    let (base, state, _clock) = serve_real_with(|s| {
        s.devices =
            Arc::new(hboard_sqlite::devices::DevicesDb::open(db_path.to_str().unwrap()).unwrap());
    })
    .await;
    let client = reqwest::Client::new();
    let code = mint_code(&client, &base).await;
    let (token, _id) = pair_once(&client, &base).await;
    drop(state);
    // Read the db file and its WAL sidecar: no code, no token, no query form.
    let mut bytes = std::fs::read(&db_path).unwrap_or_default();
    for suffix in ["-wal", "-shm"] {
        let p = format!("{}{}", db_path.display(), suffix);
        if let Ok(b) = std::fs::read(&p) {
            bytes.extend_from_slice(&b);
        }
    }
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains(&code), "db file contains the pair code");
    assert!(!text.contains(&token), "db file contains the device token");
    assert!(!text.contains("code="), "db file contains a query string");
    assert!(
        text.contains(&hash_token(&code)),
        "hash of the code must be stored"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&db_path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "devices.db mode is {:o}", mode & 0o777);
    }
}

// ---------- real process: daemon creates devices.db; CLI pair/devices ----------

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

/// Start the real daemon with a temp HOME; returns (base, child, home).
async fn start_daemon(tag: &str) -> (String, tokio::process::Child, PathBuf) {
    let home = temp_dir(tag);
    let project = temp_dir(&format!("{tag}-proj"));
    copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
    let db_path = project.join("board.db");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    let daemon_yaml = format!(
        "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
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
    assert!(line.starts_with("listening on "), "first line: {line:?}");
    let addr = line.trim().strip_prefix("listening on ").unwrap();
    (format!("http://{addr}"), child, home)
}

fn run_cli(
    home: &Path,
    cwd: &Path,
    args: &[&str],
    extra_env: &[(&str, &str)],
) -> std::process::Output {
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"));
    cmd.args(args)
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(cwd);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

#[tokio::test]
async fn real_daemon_creates_devices_db_0600() {
    let (_base, child, home) = start_daemon("db600").await;
    let mut child = child;
    let db = home.join(".hboard/devices.db");
    // The daemon opens devices.db before binding, so it exists by the time
    // "listening on" was printed; wait briefly anyway.
    let mut found = false;
    for _ in 0..50 {
        if db.exists() {
            found = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(found, "devices.db was not created");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&db).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "devices.db mode is {:o}", mode & 0o777);
    }
    let _ = child.kill().await;
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "the QR and devices round trip is one scripted sequence"
)]
async fn cli_pair_qr_sends_link_to_qrencode_stdin_not_argv_and_devices_roundtrip() {
    let (base, child, home) = start_daemon("cli").await;
    let mut child = child;
    let work = temp_dir("cliwork");
    // Fake qrencode: records argv and stdin, prints a marker.
    let bin = work.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let stdin_file = work.join("qrencode.stdin");
    let argv_file = work.join("qrencode.argv");
    let script = format!(
        "#!/bin/sh\nprintf '%s' \"$*\" > '{}'\ncat > '{}'\nprintf 'QR-MARKER'\n",
        argv_file.display(),
        stdin_file.display()
    );
    std::fs::write(bin.join("qrencode"), &script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(bin.join("qrencode"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    // hboard pair --qr: the link goes to qrencode's stdin, never its argv.
    let out = run_cli(
        &home,
        &work,
        &["pair", "--qr", "--label", "phone", "--url", &base],
        &[("PATH", &path)],
    );
    assert!(
        out.status.success(),
        "pair --qr failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        stdout.contains("/pair?code="),
        "stdout must show the link: {stdout}"
    );
    assert!(
        stdout.contains("QR-MARKER"),
        "the QR must be printed: {stdout}"
    );
    let qstdin = std::fs::read_to_string(&stdin_file).unwrap();
    let qargv = std::fs::read_to_string(&argv_file).unwrap();
    assert!(
        qstdin.contains("/pair?code="),
        "qrencode stdin must be the link: {qstdin}"
    );
    assert!(
        !qargv.contains("code="),
        "the link must not be in qrencode argv: {qargv}"
    );
    let code = qstdin.split("code=").nth(1).unwrap().trim().to_string();

    // --no-qr: no qrencode invocation at all.
    std::fs::remove_file(&stdin_file).unwrap();
    std::fs::remove_file(&argv_file).unwrap();
    let out = run_cli(
        &home,
        &work,
        &["pair", "--no-qr", "--url", &base],
        &[("PATH", &path)],
    );
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(stdout.contains("/pair?code="));
    assert!(!stdout.contains("QR-MARKER"));
    assert!(!argv_file.exists(), "qrencode must not run with --no-qr");

    // Open the link on the "other device": GET page, then POST /pair.
    let client = reqwest::Client::new();
    let page = open_pair_link(&base, &code).await;
    assert_eq!(page.status, 200);
    let r = client
        .post(format!("{base}/pair"))
        .header("Origin", &base)
        .json(&serde_json::json!({ "code": code }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let v: serde_json::Value = r.json().await.unwrap();
    let dev_token = v.json_field("token").as_str().unwrap().to_string();
    let dev_id = v.json_field("device_id").as_str().unwrap().to_string();

    // The device token works on an owner route.
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Cookie", format!("hboard_ui={dev_token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    // hboard devices list shows it (no secret in the output).
    let out = run_cli(&home, &work, &["devices", "list", "--url", &base], &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        stdout.contains(&dev_id),
        "list must show {dev_id}: {stdout}"
    );
    assert!(stdout.contains("phone"));
    assert!(
        !stdout.contains(&dev_token),
        "list must not print the token"
    );

    // hboard devices revoke by unique prefix refuses the token at once.
    let prefix = dev_id.get(..12).expect("in range");
    let out = run_cli(
        &home,
        &work,
        &["devices", "revoke", prefix, "--url", &base],
        &[],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r = client
        .get(format!("{base}/v1/status"))
        .header("Cookie", format!("hboard_ui={dev_token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("device_expired"));

    // hboard pair with no daemon answering exits 2.
    let out = run_cli(&home, &work, &["pair", "--url", "http://127.0.0.1:1"], &[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("hboard up"));

    let _ = child.kill().await;
}
