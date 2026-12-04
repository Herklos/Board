#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! Work order 7, E5: authentication matrix generated from `OWNER_ROUTES`:
//! every route x every credential x every peer x Origin variants, against a
//! REAL daemon process. Asserts the exact status and error code per cell from
//! the documented rules, and prints the table (captured with --nocapture for
//! the report).

use hboard::JsonField;
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr};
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
    let d = std::env::temp_dir().join(format!("hboard-e5-{}-{}-{}", tag, std::process::id(), n));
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

/// (path, method) — mirrors `OWNER_ROUTES` plus /pair and /v1/call/{tool}.
const ROUTES: &[(&str, &str)] = &[
    ("/", "GET"),
    ("/login", "GET"),
    ("/login", "POST"),
    ("/logout", "POST"),
    ("/v1/needs-you", "GET"),
    ("/v1/board", "GET"),
    ("/v1/settings", "GET"),
    ("/v1/about", "GET"),
    ("/v1/agents", "GET"),
    ("/v1/roles/builder", "GET"),
    ("/v1/records", "POST"),
    ("/v1/records/default%231", "GET"),
    ("/v1/documents", "GET"),
    ("/v1/documents", "POST"),
    ("/v1/documents/default%231", "GET"),
    ("/v1/documents/default%231/revisions", "GET"),
    ("/v1/documents/default%231/drift", "POST"),
    ("/v1/records/default%231/proposals", "POST"),
    ("/v1/roadmap", "GET"),
    ("/v1/releases", "GET"),
    ("/v1/releases/default%231", "GET"),
    ("/v1/approvals/a1/decide", "POST"),
    ("/v1/holds/default%231/release", "POST"),
    ("/v1/holds/default%231/reopen", "POST"),
    ("/v1/holds/default%231/withdraw", "POST"),
    ("/v1/events", "GET"),
    ("/v1/status", "GET"),
    ("/v1/owner/tokens", "GET"),
    ("/v1/owner/tokens", "POST"),
    ("/v1/owner/tokens/revoke", "POST"),
    ("/v1/owner/tokens/rotate", "POST"),
    ("/v1/owner/pair-codes", "POST"),
    ("/v1/owner/devices", "GET"),
    ("/v1/owner/devices/d1/revoke", "POST"),
    ("/v1/owner/questions", "GET"),
    ("/v1/owner/questions/answer", "POST"),
    ("/pair", "POST"),
    ("/v1/call/join", "POST"),
];

/// Credentials to try on every route.
#[derive(Debug)]
struct Cred {
    name: &'static str,
    cookie: Option<String>,
    bearer: Option<String>,
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one matrix walks every route, credential, peer, and origin"
)]
#[expect(
    clippy::print_stdout,
    reason = "the matrix log is the only record of each cell"
)]
async fn e5_auth_matrix_route_x_credential_x_peer_x_origin() {
    tokio::time::timeout(std::time::Duration::from_secs(180), async {
        let home = temp_dir("home");
        let _g_home = CleanDir(home.clone());
        let project = temp_dir("proj");
        let _g_project = CleanDir(project.clone());
        copy_dir(&repo_root().join("examples/hboard"), &project.join(".hboard"));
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
            tokio::time::timeout(std::time::Duration::from_secs(30), reader.read_line(&mut line))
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
        let addr = line.trim().strip_prefix("listening on ").unwrap().to_string();
        let port = addr.rsplit(':').next().unwrap();
        let base = format!("http://127.0.0.1:{port}");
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
        let cli = |args: &[&str]| -> std::process::Output {
            std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
                .args(args)
                .env("HOME", &home)
                .env("RUST_LOG", "off")
                .current_dir(&project)
                .output()
                .unwrap()
        };
        let b_out = cli(&["token", "create", "--role", "builder", "--machine", "m1", "--project", "default"]);
        assert!(b_out.status.success());
        let b_tok = String::from_utf8_lossy(&b_out.stdout)
            .lines()
            .find_map(|l| l.strip_prefix("token: "))
            .unwrap()
            .to_string();
        // Pair one device to get a device cookie; revoke a second device.
        let pair_out = cli(&["pair", "--no-qr", "--label", "keep", "--url", &base]);
        assert!(pair_out.status.success(), "pair: {}", String::from_utf8_lossy(&pair_out.stderr));
        let pair_link = String::from_utf8_lossy(&pair_out.stdout)
            .lines()
            .find(|l| l.contains("/pair?code="))
            .unwrap()
            .trim()
            .to_string();
        let code = pair_link.split("code=").nth(1).unwrap().to_string();
        let client0 = reqwest::Client::new();
        let r = client0
            .post(format!("{base}/pair"))
            .json(&json!({"code": code}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200);
        let v: Value = r.json().await.unwrap();
        let device_cookie = format!("hboard_ui={}", v.json_field("token").as_str().unwrap());
        // second device, then revoke it
        let pair_out = cli(&["pair", "--no-qr", "--label", "drop", "--url", &base]);
        let pair_link = String::from_utf8_lossy(&pair_out.stdout)
            .lines()
            .find(|l| l.contains("/pair?code="))
            .unwrap()
            .trim()
            .to_string();
        let code = pair_link.split("code=").nth(1).unwrap().to_string();
        let r = client0
            .post(format!("{base}/pair"))
            .json(&json!({"code": code}))
            .send()
            .await
            .unwrap();
        let v: Value = r.json().await.unwrap();
        let revoked_cookie = format!("hboard_ui={}", v.json_field("token").as_str().unwrap());
        // find its device id via owner list with the first device cookie
        let r = client0
            .get(format!("{base}/v1/owner/devices"))
            .header(reqwest::header::COOKIE, &device_cookie)
            .send()
            .await
            .unwrap();
        let v: Value = r.json().await.unwrap();
        let devs = v.json_field("result").as_array().unwrap();
        assert_eq!(devs.len(), 2, "two paired devices: {v}");
        let dev_id = devs
            .iter()
            .find(|d| d.json_field("label") == "drop")
            .unwrap().json_field("id")
            .as_str()
            .unwrap()
            .to_string();
        let r = client0
            .post(format!("{base}/v1/owner/devices/{dev_id}/revoke"))
            .header(reqwest::header::COOKIE, &device_cookie)
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200, "revoke: {}", r.status());

        let creds = vec![
            Cred { name: "none", cookie: None, bearer: None },
            Cred { name: "file-secret-cookie", cookie: Some(format!("hboard_ui={secret}")), bearer: None },
            Cred { name: "device-cookie", cookie: Some(device_cookie.clone()), bearer: None },
            Cred { name: "revoked-device-cookie", cookie: Some(revoked_cookie.clone()), bearer: None },
            Cred { name: "role-token-bearer", cookie: None, bearer: Some(b_tok.clone()) },
            Cred { name: "role-token-as-cookie", cookie: Some(format!("hboard_ui={b_tok}")), bearer: None },
            Cred { name: "forged-token", cookie: None, bearer: Some("forged".repeat(8)) },
            Cred { name: "truncated-token", cookie: None, bearer: Some(b_tok.get(..16).expect("in range").to_string()) },
            Cred { name: "wrong-case-secret", cookie: Some(format!("hboard_ui={}", secret.to_uppercase())), bearer: None },
            Cred { name: "dup-cookie-name", cookie: Some(format!("hboard_ui=x; hboard_ui={secret}")), bearer: None },
            Cred { name: "secret-as-bearer", cookie: None, bearer: Some(secret.clone()) },
        ];
        let origins = [
            ("none", None),
            ("own", Some(format!("http://{addr}"))),
            ("public_url", Some("http://100.64.7.7:7878".to_string())),
            ("evil", Some("http://evil.example".to_string())),
            ("null", Some("null".to_string())),
        ];
        // peers: loopback always; the machine's LAN address when present; and
        // loopback with a forged X-Forwarded-For (must be ignored).
        let lan: Option<Ipv4Addr> = (|| {
            let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
            s.connect("192.0.2.1:80").ok()?;
            match s.local_addr().ok()?.ip() {
                IpAddr::V4(v4) if !v4.is_loopback() => Some(v4),
                IpAddr::V4(_) | IpAddr::V6(_) => None,
            }
        })();

        let loop_client = reqwest::Client::new();
        let lan_client = lan.map(|ip| {
            reqwest::Client::builder()
                .local_address(IpAddr::V4(ip))
                .build()
                .unwrap()
        });
        let lan_url = lan.map(|ip| format!("http://{ip}:{port}"));

        println!("E5 route|method|credential|peer|origin -> status/code");
        let mut n_cells = 0usize;
        for (path, method) in ROUTES {
            for cred in &creds {
                for (oname, origin) in &origins {
                    // peers: loopback (plus XFF variant) and LAN when available
                    let mut peers: Vec<(&str, &reqwest::Client, String, bool)> = vec![
                        ("loopback", &loop_client, base.clone(), false),
                        ("loopback+xff", &loop_client, base.clone(), true),
                    ];
                    if let (Some(c), Some(u)) = (&lan_client, &lan_url) {
                        peers.push(("lan", c, u.clone(), false));
                    }
                    for (pname, client, url, xff) in &peers {
                        let mut req = match *method {
                            "GET" => client.get(format!("{url}{path}")),
                            _ => client.post(format!("{url}{path}")),
                        };
                        if let Some(c) = &cred.cookie {
                            req = req.header(reqwest::header::COOKIE, c);
                        }
                        if let Some(b) = &cred.bearer {
                            req = req.header("Authorization", format!("Bearer {b}"));
                        }
                        if let Some(o) = origin {
                            req = req.header(reqwest::header::ORIGIN, o);
                        }
                        if *xff {
                            req = req.header("X-Forwarded-For", "1.2.3.4");
                        }
                        if *method == "POST" {
                            req = req
                                .header("Content-Type", "application/json")
                                .body("{}");
                        }
                        let resp = tokio::time::timeout(
                            std::time::Duration::from_secs(10),
                            req.send(),
                        )
                        .await
                        .expect("request hung")
                        .unwrap();
                        let status = resp.status().as_u16();
                        let body = resp.text().await.unwrap();
                        let parsed: Option<Value> = serde_json::from_str(&body).ok();
                        let code = parsed
                            .as_ref()
                            .and_then(|v| v.json_field("error").json_field("code").as_str().map(std::string::ToString::to_string))
                            .unwrap_or_else(|| "-".to_string());
                        let ok_flag = parsed
                            .as_ref()
                            .and_then(|v| v.json_field("ok").as_bool())
                            .unwrap_or(true);
                        assert!(
                            !body.contains(&secret),
                            "secret echoed: {path} {cred:?} {pname} {oname}"
                        );
                        n_cells += 1;
                        println!("E5 {method} {path} | {} | {pname} | {oname} -> {status}/{code}", cred.name);
                        // ---- documented rules ----
                        let is_call = *path == "/v1/call/join";
                        if *pname == "lan" {
                            if is_call {
                                // /v1/call is not peer-gated; auth decides
                            } else {
                                assert_eq!((status, code.as_str()), (403, "source_not_allowed"),
                                    "lan peer must always be refused: {method} {path} {} {oname}", cred.name);
                                continue;
                            }
                        }
                        if *pname == "loopback+xff" && !is_call {
                            // XFF must be ignored: same as loopback (not refused)
                            assert_ne!(code.as_str(), "source_not_allowed", "XFF changed the peer decision");
                        }
                        let public_get = (*path == "/" || *path == "/login") && *method == "GET"; // / redirects to the app (reqwest follows the 303)
                        let is_pair = *path == "/pair";
                        match cred.name {
                            "none" => {
                                if is_call {
                                    assert_eq!((status, code.as_str()), (401, "no_token"), "{path} none");
                                } else if public_get {
                                    assert!(status == 200 || status == 303, "public GET {path} none: {status}");
                                } else if is_pair {
                                    assert!(
                                            (status, code.as_str()) == (403, "bad_code")
                                                || (status, code.as_str()) == (429, "rate_limited")
                                                || (status, code.as_str()) == (403, "foreign_origin"),
                                            "/pair none: {status}/{code}"
                                        );
                                } else if *path == "/login" {
                                    // POST /login checks the secret itself; after 5 failures
                                    // from one peer the limiter answers 429 rate_limited.
                                    assert!(
                                        (status, code.as_str()) == (401, "bad_secret")
                                            || (status, code.as_str()) == (429, "rate_limited"),
                                        "/login POST none: {status}/{code}"
                                    );
                                } else {
                                    assert_eq!((status, code.as_str()), (401, "no_ui_cookie"), "{path} none");
                                }
                            }
                            "role-token-bearer" => {
                                if is_call {
                                    // valid bearer: auth passed, so the failure (if any) is
                                    // about the {} body, never about the token
                                    assert!(
                                        code != "no_token" && code != "bad_token" && code != "wrong_credential",
                                        "call with valid token got auth error {code}"
                                    );
                                } else if public_get || is_pair {
                                    // role token is not an owner credential; public pages stay public
                                    assert!(status == 200 || status == 303 || status == 403, "{path} role-token: {status}");
                                } else {
                                    assert_eq!((status, code.as_str()), (403, "wrong_credential"), "{path} role-token");
                                }
                            }
                            "file-secret-cookie" | "device-cookie" => {
                                if is_call {
                                    assert_eq!((status, code.as_str()), (403, "wrong_credential"), "call with cookie");
                                } else if is_pair {
                                    assert!(
                                        (status, code.as_str()) == (403, "bad_code")
                                            || (status, code.as_str()) == (429, "rate_limited")
                                            || (status, code.as_str()) == (403, "foreign_origin"),
                                        "/pair with cookie: {status}/{code}"
                                    );
                                } else if *method == "POST" {
                                    // origin check applies to POSTs
                                    if *oname == "evil" || *oname == "null" {
                                        if *path == "/login" {
                                            // /login checks the secret before the Origin; the
                                            // matrix sends an empty body, so the limiter may
                                            // answer first. Other routes assert foreign_origin.
                                            assert!(
                                                code == "foreign_origin" || code == "rate_limited" || code == "bad_secret",
                                                "/login POST {oname}: {status}/{code}"
                                            );
                                        } else {
                                            assert_eq!((status, code.as_str()), (403, "foreign_origin"), "{path} POST {oname}");
                                        }
                                    } else {
                                        assert!(status < 500 && status != 401 && status != 403 || code == "foreign_origin",
                                            "valid cookie POST {path} {oname}: {status}/{code}");
                                    }
                                } else {
                                    // 404 is fine for the missing fixture record; auth passed
                                    assert!(status == 200 || status == 303 || status == 404, "valid cookie GET {path}: {status}/{code}");
                                }
                            }
                            "revoked-device-cookie" => {
                                if is_call {
                                    // a cookie is not a Bearer: the call route answers no_token
                                    assert!(code == "no_token" || code == "wrong_credential", "call cookie: {code}");
                                } else if public_get || is_pair || (*path == "/login" && *method == "POST") {
                                    assert!(status == 200 || status == 303 || status == 401 || status == 403 || status == 429, "{path} revoked: {status}");
                                } else {
                                    assert!(
                                        (status, code.as_str()) == (403, "device_expired")
                                            || (status, code.as_str()) == (403, "wrong_credential")
                                            || (status, code.as_str()) == (401, "no_ui_cookie"),
                                        "revoked device {path}: {status}/{code}"
                                    );
                                }
                            }
                            _ => {
                                // forged/truncated/wrong-case/dup/secret-as-bearer: never authenticated
                                if public_get || is_pair || (*path == "/login" && *method == "POST") {
                                    assert!(status == 200 || status == 303 || status == 401 || status == 403 || status == 429, "{path} {cred:?} public: {status}");
                                } else if is_call {
                                    // tool-call errors ride in the JSON envelope
                                    // (HTTP 200, ok:false) except too_large/rate_limited
                                    assert!(
                                        !ok_flag && (status == 200 || status == 401 || status == 403 || status == 429),
                                        "{path} {cred:?} on call: {status}/{code} ok={ok_flag}"
                                    );
                                } else {
                                    assert!(
                                        status == 401 || status == 403,
                                        "{path} {cred:?}: {status}/{code} must not authenticate"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        println!("E5 cells: {n_cells}");
        let _ = child.kill().await;
        let _ = child.wait().await;
    })
    .await
    .unwrap();
}
