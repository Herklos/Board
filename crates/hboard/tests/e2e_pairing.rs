#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! Work order 7, E6: pairing and devices against a real daemon — 50
//! concurrent POSTs of one code (exactly one wins), 200 devices listed,
//! revoke racing later calls, hostile labels.

use hboard::JsonField;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Fixture guard: removes the temp dir on drop, also on panic (W6-1 pattern).
struct CleanDir(PathBuf);
impl Drop for CleanDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-e6-{}-{}-{}", tag, std::process::id(), n));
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

async fn start_daemon(tag: &str) -> (String, String, PathBuf, PathBuf, tokio::process::Child) {
    let home = temp_dir(&format!("{tag}-home"));
    let project = temp_dir(&format!("{tag}-proj"));
    copy_dir(
        &repo_root().join("examples/hboard"),
        &project.join(".hboard"),
    );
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
    let base = format!(
        "http://{}",
        line.trim().strip_prefix("listening on ").unwrap()
    );
    let mut secret = String::new();
    for _ in 0..100 {
        if let Ok(s) = std::fs::read_to_string(home.join(".hboard/ui-secret")) {
            secret = s.trim().to_string();
            if !secret.is_empty() {
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    (base, secret, home, project, child)
}

async fn mint_code(client: &reqwest::Client, base: &str, secret: &str, label: &str) -> String {
    let r = client
        .post(format!("{base}/v1/owner/pair-codes"))
        .header(reqwest::header::COOKIE, format!("hboard_ui={secret}"))
        .json(&json!({"label": label}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 200, "pair code minted");
    let v: Value = r.json().await.unwrap();
    v.json_field("code").as_str().unwrap().to_string()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "the pairing race is one scripted sequence"
)]
async fn e6_pairing_race_200_devices_revoke_race_hostile_label() {
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        let (base, secret, home, project, mut child) = start_daemon("e6").await;
        let _g_project = CleanDir(project.clone());
        let _g_home = CleanDir(home.clone());
        let client = reqwest::Client::new();
        let cookie = format!("hboard_ui={secret}");

        // --- 50 concurrent POSTs of ONE code: exactly one wins ---
        let code = mint_code(&client, &base, &secret, "race-phone").await;
        let mut handles = Vec::new();
        for i in 0..50 {
            let client = client.clone();
            let base = base.clone();
            let code = code.clone();
            handles.push(tokio::spawn(async move {
                let r = client
                    .post(format!("{base}/pair"))
                    .json(&json!({"code": code, "i": i}))
                    .send()
                    .await
                    .unwrap();
                let status = r.status().as_u16();
                let v: Value = r.json().await.unwrap();
                (
                    status,
                    v.json_field("error")
                        .json_field("code")
                        .as_str()
                        .map(std::string::ToString::to_string),
                )
            }));
        }
        let mut wins = 0;
        let mut bad = 0;
        for h in handles {
            let (status, code) = h.await.unwrap();
            if status == 200 {
                wins += 1;
            } else {
                // losers get bad_code, and after 5 failures from one peer the
                // shared failed-code limiter answers 429 rate_limited
                assert!(
                    (status == 403 && code.as_deref() == Some("bad_code"))
                        || (status == 429 && code.as_deref() == Some("rate_limited")),
                    "unexpected {status}/{code:?}"
                );
                bad += 1;
            }
        }
        assert_eq!(wins, 1, "exactly one winner: {wins} wins, {bad} refused");
        assert_eq!(bad, 49);

        // --- 200 devices: mint+pair 199 more (one already), list shows 200 ---
        for i in 0..199 {
            let code = mint_code(&client, &base, &secret, &format!("dev-{i}")).await;
            let r = client
                .post(format!("{base}/pair"))
                .json(&json!({"code": code}))
                .send()
                .await
                .unwrap();
            assert_eq!(r.status().as_u16(), 200, "pair {i}");
        }
        let r = client
            .get(format!("{base}/v1/owner/devices"))
            .header(reqwest::header::COOKIE, &cookie)
            .send()
            .await
            .unwrap();
        let v: Value = r.json().await.unwrap();
        assert_eq!(
            v.json_field("result").as_array().unwrap().len(),
            200,
            "200 devices"
        );

        // --- hostile label: HTML + long text, stored, listed, never executed ---
        let mut evil_label = "<script>alert(2)</script>".to_string();
        evil_label.push_str(&"L".repeat(500));
        let code = mint_code(&client, &base, &secret, &evil_label).await;
        let r = client
            .post(format!("{base}/pair"))
            .json(&json!({"code": code}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200, "hostile label paired");
        let r = client
            .get(format!("{base}/v1/owner/devices"))
            .header(reqwest::header::COOKIE, &cookie)
            .send()
            .await
            .unwrap();
        let body = r.text().await.unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&body)
                .unwrap()
                .json_field("result")
                .as_array()
                .unwrap()
                .len(),
            201
        );
        assert!(body.contains("alert(2)"), "label stored verbatim");
        // the HTML UI page must escape it: /legacy or devices page is JSON here;
        // check the legacy HTML does not contain a raw script tag from the label
        let r = client
            .get(format!("{base}/legacy"))
            .header(reqwest::header::COOKIE, &cookie)
            .send()
            .await
            .unwrap();
        let html = r.text().await.unwrap();
        assert!(
            !html.contains("<script>alert(2)</script>"),
            "label executed in HTML"
        );

        // --- revoke racing later calls: after revoke, the very next call is refused ---
        let r = client
            .get(format!("{base}/v1/owner/devices"))
            .header(reqwest::header::COOKIE, &cookie)
            .send()
            .await
            .unwrap();
        let v: Value = r.json().await.unwrap();
        let target = v
            .json_field("result")
            .get(0)
            .expect("in range")
            .json_field("id")
            .as_str()
            .unwrap()
            .to_string();
        // mint one more code, pair it, keep its token, then revoke
        let code = mint_code(&client, &base, &secret, "racing").await;
        let r = client
            .post(format!("{base}/pair"))
            .json(&json!({"code": code}))
            .send()
            .await
            .unwrap();
        let v: Value = r.json().await.unwrap();
        let racing_cookie = format!("hboard_ui={}", v.json_field("token").as_str().unwrap());
        let r = client
            .get(format!("{base}/v1/owner/devices"))
            .header(reqwest::header::COOKIE, &cookie)
            .send()
            .await
            .unwrap();
        let v: Value = r.json().await.unwrap();
        let rid = v
            .json_field("result")
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d.json_field("label") == "racing")
            .unwrap()
            .json_field("id")
            .as_str()
            .unwrap()
            .to_string();
        let _ = target;
        let r = client
            .post(format!("{base}/v1/owner/devices/{rid}/revoke"))
            .header(reqwest::header::COOKIE, &cookie)
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200, "device revoked");
        // the racing device's very next call is refused
        let r = client
            .get(format!("{base}/v1/status"))
            .header(reqwest::header::COOKIE, &racing_cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(
            r.status().as_u16(),
            403,
            "revoked device next call: {}",
            r.status()
        );
        let v: Value = r.json().await.unwrap();
        assert_eq!(
            v.json_field("error").json_field("code"),
            "device_expired",
            "{v}"
        );

        let _ = child.kill().await;
        let _ = child.wait().await;
    })
    .await
    .unwrap();
}
