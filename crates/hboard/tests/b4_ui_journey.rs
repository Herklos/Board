#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! B4: full UI journey through a real daemon process and a browser-like
//! client (cookie jar, urlencoded forms, 303 redirects followed). Wrong
//! password shows an error and is never a 415/500; login; empty board; New
//! item through the form; an agent claims and submits through /v1/call (the
//! shim's own path); `request_approval` lands in Needs you; approve through
//! the form; the record advances; release a hold; logout; protected pages
//! redirect to /login. H8: security headers on every page, and record text
//! containing <script> renders inert.

use hboard::JsonField;
use hboard_core::store::{Hold, Store};
use hboard_sqlite::SqliteStore;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-b4-{}-{}-{}", tag, std::process::id(), n));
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

fn run_cli(home: &Path, cwd: &Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn field<'a>(stdout: &'a str, prefix: &str) -> &'a str {
    stdout
        .lines()
        .find_map(|l| l.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("no '{prefix}' line in: {stdout}"))
}

const CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

fn assert_headers(h: &reqwest::header::HeaderMap, page: &str) {
    assert_eq!(
        h.get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some(CSP),
        "CSP on {page}"
    );
    assert_eq!(
        h.get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff"),
        "{page}"
    );
    assert_eq!(
        h.get("referrer-policy").and_then(|v| v.to_str().ok()),
        Some("no-referrer"),
        "{page}"
    );
    assert_eq!(
        h.get("cache-control").and_then(|v| v.to_str().ok()),
        Some("no-store"),
        "{page}"
    );
}

async fn call(
    client: &reqwest::Client,
    base: &str,
    tool: &str,
    token: &str,
    key: &str,
    body: serde_json::Value,
) -> serde_json::Value {
    let resp = client
        .post(format!("{base}/v1/call/{tool}"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Idempotency-Key", key)
        .json(&body)
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v.json_field("ok"), true, "tool {tool} failed: {v}");
    v.json_field("result").clone()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "the UI journey is one scripted sequence"
)]
async fn ui_full_journey_form_posts() {
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        let home = temp_dir("home");
        let project = temp_dir("proj");
        copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
        let db_path = project.join("board.db");
        // Seed one team hold before the daemon starts (there is no UI/tool to
        // create one); the journey releases it through the form.
        {
            let store = SqliteStore::open(db_path.to_str().unwrap()).unwrap();
            store
                .set_hold(&Hold {
                    target: "team:design".into(),
                    reason: "waiting on the owner".into(),
                    who: "owner".into(),
                    since: "2026-12-01T00:00:00Z".into(),
                })
                .unwrap();
        }
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        std::fs::write(
            home.join(".hboard/daemon.yaml"),
            format!(
                "listen: 127.0.0.1:0\nsweep_interval_secs: 5\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
                project.display(),
                db_path.display()
            ),
        )
        .unwrap();
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .arg("daemon")
            .env("HOME", &home)
            .env("RUST_LOG", "off")
            .current_dir(&project)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = tokio::io::BufReader::new(stdout);
        let mut line = String::new();
        {
            use tokio::io::AsyncBufReadExt as _;
            reader.read_line(&mut line).await.unwrap();
        }
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt as _;
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {},
                }
            }
        });
        assert!(line.starts_with("listening on "), "first line: {line:?}");
        let base = format!("http://{}", line.trim().strip_prefix("listening on ").unwrap());

        // Browser-like client: follows 303 redirects; the cookie is carried
        // by hand (reqwest cookie_store feature is not enabled).
        let client = reqwest::Client::new();
        let no_redirect = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();

        // 1. Wrong password: an error, never a 415 or 500.
        let resp = client
            .post(format!("{base}/login"))
            .form(&[("secret", "wrong-password")])
            .send()
            .await
            .unwrap();
        let code = resp.status();
        let body = resp.text().await.unwrap();
        assert!(code != 415 && code != 500, "wrong password gave {code}");
        assert!(body.contains("bad_secret") || body.to_lowercase().contains("error"), "body: {body}");

        // 2. Login with the real secret (from ~/.hboard/ui-secret).
        let secret = std::fs::read_to_string(home.join(".hboard/ui-secret")).unwrap();
        let resp = no_redirect
            .post(format!("{base}/login"))
            .form(&[("secret", secret.trim())])
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::SEE_OTHER);
        let cookie = resp
            .headers()
            .get(reqwest::header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap()
            .to_string();
        assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"), "{}", cookie);

        // 3. Empty board with headers.
        let resp = client.get(format!("{base}/legacy")).header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim())).send().await.unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        assert_headers(resp.headers(), "/ (logged in)");
        let body = resp.text().await.unwrap();
        assert!(body.contains("Needs you"), "{}", body);
        assert!(body.contains("waiting on the owner"), "hold visible: {body}");
        // W8-3: 44 px touch targets on the server-rendered board (/legacy).
        assert!(body.contains("min-height:44px"), "44 px controls on /legacy: {body}");

        // 4. New item through the form, with a <script> fixture in the title.
        let resp = no_redirect
            .post(format!("{base}/v1/records?project=default"))
            .header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim()))
            .form(&[
                ("kind", "task"),
                ("title", "<script>alert(1)</script> T1"),
                ("criterion", "[test] x"),
                ("workflow", "coding-task"),
            ])
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::SEE_OTHER, "{}", resp.status());
        let resp = client.get(format!("{base}/legacy")).header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim())).send().await.unwrap();
        let body = resp.text().await.unwrap();
        assert!(body.contains("&lt;script&gt;alert(1)&lt;/script&gt; T1"), "inert: {body}");
        assert!(!body.contains("<script>alert(1)</script>"), "raw script leaked");

        // 5. An agent claims and submits through /v1/call (the shim's path).
        let out = run_cli(&home, &project, &["token", "create", "--role", "builder", "--machine", "m", "--project", "default"]);
        assert!(out.status.success());
        let btok = field(&String::from_utf8_lossy(&out.stdout), "token: ").to_string();
        let out = run_cli(&home, &project, &["file", "--url", &base, "--project", "default", "--kind", "task", "--title", "T2", "--criterion", "[test] x", "--workflow", "coding-task"]);
        assert!(out.status.success());
        let rec_id = field(&String::from_utf8_lossy(&out.stdout), "record: ").to_string();
        let j = call(&client, &base, "join", &btok, "j1", serde_json::json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"})).await;
        let sid = j.json_field("session_id").as_str().unwrap().to_string();
        let c = call(&client, &base, "claim_next", &btok, "c1", serde_json::json!({"session_id": sid, "record_id": rec_id})).await;
        let step_id = c.json_field("step_id").as_str().unwrap().to_string();

        // 6. While still the holder, the builder requests approval; it lands
        // in Needs you.
        call(&client, &base, "request_approval", &btok, "ra1", serde_json::json!({"session_id": sid, "step_id": step_id, "summary": "change the criterion to [test] y"})).await;
        let resp = client
            .get(format!("{base}/v1/needs-you?project=default"))
            .header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim()))
            .send()
            .await
            .unwrap();
        assert_headers(resp.headers(), "/v1/needs-you");
        let ny: serde_json::Value = resp.json().await.unwrap();
        let approvals = ny.json_field("approvals").as_array().cloned().unwrap_or_default();
        assert_eq!(approvals.len(), 1, "needs-you: {ny}");
        let appr_id = approvals.first().expect("in range").json_field("id").as_str().unwrap().to_string();
        let hash = approvals.first().expect("in range").json_field("summary_hash").as_str().unwrap().to_string();
        let resp = client.get(format!("{base}/legacy")).header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim())).send().await.unwrap();
        let page = resp.text().await.unwrap();
        assert!(page.contains(&appr_id), "approval on the page: {appr_id}");

        // 7. Approve through the form (summary_hash hidden field included).
        let resp = no_redirect
            .post(format!("{base}/v1/approvals/{appr_id}/decide?project=default"))
            .header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim()))
            .form(&[("decision", "approve"), ("summary_hash", hash.as_str()), ("note", "ok")])
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::SEE_OTHER, "{}", resp.status());
        // The record advanced: no longer pending approval.
        let resp = client
            .get(format!("{base}/v1/needs-you?project=default"))
            .header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim()))
            .send()
            .await
            .unwrap();
        let ny: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(ny.json_field("approvals").as_array().map_or(0, std::vec::Vec::len), 0, "{ny}");

        // 7b. The record advanced: the builder re-claims the released step and
        // submits; the step moves to verifying.
        let c2 = call(&client, &base, "claim_next", &btok, "c2", serde_json::json!({"session_id": sid, "record_id": rec_id})).await;
        let step2 = c2.json_field("step_id").as_str().unwrap().to_string();
        assert_eq!(step2, step_id, "same step after approval: {c2}");
        let s = call(&client, &base, "submit", &btok, "s1", serde_json::json!({"session_id": sid, "step_id": step2, "commit": "aaa111", "evidence": r#"{"check":"cargo test --workspace","exit_code":0}"#})).await;
        assert_eq!(s.json_field("state"), "verifying", "submit after approval: {s}");

        // 8. Release the hold through the form.
        let resp = no_redirect
            .post(format!("{base}/v1/holds/team%3Adesign/release?project=default"))
            .header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim()))
            .form(&[("reason", "done")])
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success() || resp.status() == reqwest::StatusCode::SEE_OTHER, "{}", resp.status());
        let resp = client.get(format!("{base}/legacy")).header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim())).send().await.unwrap();
        let body = resp.text().await.unwrap();
        assert!(!body.contains("waiting on the owner"), "hold released: {body}");

        // 9. Logout, then protected pages redirect to /login.
        let resp = no_redirect
            .post(format!("{base}/logout"))
            .header(reqwest::header::COOKIE, format!("hboard_ui={}", secret.trim()))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let resp = no_redirect.get(format!("{base}/legacy")).send().await.unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::SEE_OTHER, "{}", resp.status());
        assert_eq!(
            resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()),
            Some("/login")
        );
        assert_headers(resp.headers(), "/ (logged out redirect)");

        child.kill().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn ui_pages_ok_when_logged_in() {
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        let home = temp_dir("ok-home");
        let project = temp_dir("ok-proj");
        copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
        let db_path = project.join("board.db");
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        std::fs::write(
            home.join(".hboard/daemon.yaml"),
            format!(
                "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
                project.display(),
                db_path.display()
            ),
        )
        .unwrap();
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .arg("daemon")
            .env("HOME", &home)
            .env("RUST_LOG", "off")
            .current_dir(&project)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = tokio::io::BufReader::new(stdout);
        let mut line = String::new();
        {
            use tokio::io::AsyncBufReadExt as _;
            reader.read_line(&mut line).await.unwrap();
        }
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt as _;
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {},
                }
            }
        });
        let base = format!("http://{}", line.trim().strip_prefix("listening on ").unwrap());
        let secret = std::fs::read_to_string(home.join(".hboard/ui-secret")).unwrap();
        let cookie = format!("hboard_ui={}", secret.trim());
        let client = reqwest::Client::new();
        for path in ["/legacy", "/login"] {
            let resp = client
                .get(format!("{base}{path}"))
                .header(reqwest::header::COOKIE, &cookie)
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status(), reqwest::StatusCode::OK, "{path}");
            assert_headers(resp.headers(), path);
        }
        child.kill().await.unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn ui_pages_redirect_when_logged_out() {
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        let home = temp_dir("out-home");
        let project = temp_dir("out-proj");
        copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
        let db_path = project.join("board.db");
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        std::fs::write(
            home.join(".hboard/daemon.yaml"),
            format!(
                "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
                project.display(),
                db_path.display()
            ),
        )
        .unwrap();
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .arg("daemon")
            .env("HOME", &home)
            .env("RUST_LOG", "off")
            .current_dir(&project)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = tokio::io::BufReader::new(stdout);
        let mut line = String::new();
        {
            use tokio::io::AsyncBufReadExt as _;
            reader.read_line(&mut line).await.unwrap();
        }
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt as _;
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {},
                }
            }
        });
        let base = format!("http://{}", line.trim().strip_prefix("listening on ").unwrap());
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        // Protected page without a cookie redirects to /login.
        let resp = client.get(format!("{base}/legacy")).send().await.unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::SEE_OTHER);
        assert_eq!(
            resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()),
            Some("/login")
        );
        assert_headers(resp.headers(), "/ logged out");
        // The login page itself is public.
        let resp = client.get(format!("{base}/login")).send().await.unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        assert_headers(resp.headers(), "/login logged out");
        child.kill().await.unwrap();
    })
    .await
    .unwrap();
}
