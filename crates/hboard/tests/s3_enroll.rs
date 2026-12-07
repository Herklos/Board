#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! S3: owner token routes, `hboard token` as a client of a running daemon,
//! `hboard enroll`, and `HBOARD_AUTOSTART` in the shim. In-process route tests
//! use an in-memory store on a real listener; process tests spawn the real
//! binary with a temp HOME (project = HOME, .hboard/ copied from the repo)
//! and port 0.

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Store};
use hboard_sqlite::SqliteStore;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-s3-{}-{}-{}", tag, std::process::id(), n));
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

// ---------- in-process route tests ----------

struct Harness {
    base: String,
    store: Arc<SqliteStore>,
    ui_secret: String,
}

async fn start_in_process() -> Harness {
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let engine = Arc::new(Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    ));
    let ui_secret = "test-ui-secret".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut state = ApiState::single(engine, clock, ui_secret.clone());
    state.own_addr = addr.to_string();
    let app = router(Arc::new(state));
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    Harness {
        base: format!("http://{addr}"),
        store,
        ui_secret,
    }
}

fn cookie(h: &Harness) -> String {
    format!("hboard_ui={}", h.ui_secret)
}

#[tokio::test]
async fn owner_routes_gate_credentials() {
    let h = start_in_process().await;
    let client = reqwest::Client::new();
    let body = serde_json::json!({"role": "builder", "machine": "m"});
    // No credential at all: 401 no_ui_cookie (POST and GET).
    let r = client
        .post(format!("{}/v1/owner/tokens", h.base))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    let v: serde_json::Value = r.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "no_ui_cookie");
    let r = client
        .get(format!("{}/v1/owner/tokens", h.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    // A role token on an owner route: 403 wrong_credential.
    let r = client
        .post(format!("{}/v1/owner/tokens", h.base))
        .header("Cookie", cookie(&h))
        .header("Authorization", "Bearer hb-builder-abcdef")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    let v: serde_json::Value = r.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "wrong_credential");
    let r = client
        .get(format!("{}/v1/owner/tokens", h.base))
        .header("Authorization", "Bearer hb-builder-abcdef")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    // A foreign Origin on a POST with a valid cookie: 403 foreign_origin.
    let r = client
        .post(format!("{}/v1/owner/tokens", h.base))
        .header("Cookie", cookie(&h))
        .header("Origin", "http://evil.example")
        .header("Host", "evil.example")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    let v: serde_json::Value = r.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "foreign_origin");
}

#[test]
fn neutral_env_loads_without_evaluating_shell_syntax() {
    use hboard::first_run::{detect_shell, env_assignments, env_load_line};
    let home = temp_dir("neutral-env");
    let path = home.join("with 'quote and \\ backslash.env");
    let value = r"a b=$(false) 'quoted' \tail=";
    let block = env_assignments(&[("HBOARD_PROJECT", value)]).unwrap();
    assert_eq!(block, format!("HBOARD_PROJECT={value}\n"));
    std::fs::write(&path, block).unwrap();
    for shell in ["bash", "zsh", "fish"] {
        let line = env_load_line(detect_shell(Some(shell)).unwrap(), &path);
        let output = std::process::Command::new(shell)
            .args([
                "-c",
                &format!("{line}\ntest \"$HBOARD_PROJECT\" = \"$EXPECTED\""),
            ])
            .env("EXPECTED", value)
            .env("HOME", &home)
            .env_remove("HBOARD_PROJECT")
            .output();
        match output {
            Ok(output) => assert!(output.status.success(), "{shell} loader failed"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && shell != "bash" => {}
            Err(error) => panic!("cannot run {shell}: {error}"),
        }
    }
    std::fs::remove_dir_all(home).unwrap();
}

fn enrolled_token(path: &std::path::Path) -> String {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("HBOARD_TOKEN="))
        .unwrap()
        .to_owned()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "the owner token lifecycle is one scripted sequence"
)]
async fn owner_token_lifecycle_and_list_never_leaks_secret() {
    async fn post(
        client: &reqwest::Client,
        base: &str,
        cookie: &str,
        path: &str,
        body: &serde_json::Value,
    ) -> reqwest::Response {
        client
            .post(format!("{base}{path}"))
            .header("Cookie", cookie)
            .json(body)
            .send()
            .await
            .unwrap()
    }
    let h = start_in_process().await;
    let client = reqwest::Client::new();
    let ck = cookie(&h);
    // Create: the token appears in this response only.
    let r = post(
        &client,
        &h.base,
        &ck,
        "/v1/owner/tokens",
        &serde_json::json!({"role": "builder", "machine": "lap"}),
    )
    .await;
    assert_eq!(r.status(), 200);
    let v: serde_json::Value = r.json().await.unwrap();
    let token = v
        .json_field("result")
        .json_field("token")
        .as_str()
        .unwrap()
        .to_string();
    assert!(token.starts_with("hb-builder-"));
    assert_eq!(v.json_field("result").json_field("project"), "default");
    let hash = hboard::tokens::hash_token(&token);
    // The token now authenticates.
    assert!(h.store.get_agent_by_token_hash(&hash).unwrap().is_some());
    // Create again: 409 exists.
    let r = post(
        &client,
        &h.base,
        &ck,
        "/v1/owner/tokens",
        &serde_json::json!({"role": "builder", "machine": "lap"}),
    )
    .await;
    assert_eq!(r.status(), 409);
    let v: serde_json::Value = r.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "exists");
    // Unknown role: 400 unknown_role.
    let r = post(
        &client,
        &h.base,
        &ck,
        "/v1/owner/tokens",
        &serde_json::json!({"role": "nope", "machine": "x"}),
    )
    .await;
    assert_eq!(r.status(), 400);
    let v: serde_json::Value = r.json().await.unwrap();
    assert_eq!(v.json_field("error").json_field("code"), "unknown_role");
    // List: role/machine/project/created/last_seen/revoked, never token/hash.
    let r = client
        .get(format!("{}/v1/owner/tokens", h.base))
        .header("Cookie", cookie(&h))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let text = r.text().await.unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let arr = v.json_field("result").as_array().unwrap();
    assert_eq!(arr.len(), 1);
    let a = &arr.first().expect("in range");
    assert_eq!(a.json_field("role"), "builder");
    assert_eq!(a.json_field("machine"), "lap");
    assert_eq!(a.json_field("project"), "default");
    assert!(
        a.json_field("created").is_string(),
        "created stamp present: {text}"
    );
    assert!(a.json_field("last_seen").is_null());
    assert!(a.json_field("revoked").is_null());
    assert!(
        !text.contains("hb-"),
        "list body must not contain a token: {text}"
    );
    assert!(
        !text.contains(&hash),
        "list body must not contain a hash: {text}"
    );
    assert!(!text.contains("token_hash"));
    // Rotate: new token, old one refused on its next call.
    let r = post(
        &client,
        &h.base,
        &ck,
        "/v1/owner/tokens/rotate",
        &serde_json::json!({"role": "builder", "machine": "lap"}),
    )
    .await;
    assert_eq!(r.status(), 200);
    let v: serde_json::Value = r.json().await.unwrap();
    let token2 = v
        .json_field("result")
        .json_field("token")
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(token, token2);
    assert!(h.store.get_agent_by_token_hash(&hash).unwrap().is_none());
    assert!(h
        .store
        .get_agent_by_token_hash(&hboard::tokens::hash_token(&token2))
        .unwrap()
        .is_some());
    // Revoke: soft — the row stays visible to the owner list with a stamp,
    // but the token no longer authenticates.
    let r = post(
        &client,
        &h.base,
        &ck,
        "/v1/owner/tokens/revoke",
        &serde_json::json!({"role": "builder", "machine": "lap"}),
    )
    .await;
    assert_eq!(r.status(), 200);
    assert!(h
        .store
        .get_agent_by_token_hash(&hboard::tokens::hash_token(&token2))
        .unwrap()
        .is_none());
    assert!(h.store.list_agents().unwrap().is_empty());
    let all = h.store.list_agents_with_revoked().unwrap();
    assert_eq!(all.len(), 1);
    assert!(all.first().expect("in range").revoked_at.is_some());
    // Re-enroll after a revoke works (create purges the revoked row).
    let r = post(
        &client,
        &h.base,
        &ck,
        "/v1/owner/tokens",
        &serde_json::json!({"role": "builder", "machine": "lap"}),
    )
    .await;
    assert_eq!(r.status(), 200);
    let v: serde_json::Value = r.json().await.unwrap();
    let token3 = v.json_field("result").json_field("token").as_str().unwrap();
    assert!(h
        .store
        .get_agent_by_token_hash(&hboard::tokens::hash_token(token3))
        .unwrap()
        .is_some());
    // The owner list still shows exactly one row (the revoked one was purged
    // by the re-create), now active again.
    let r = client
        .get(format!("{}/v1/owner/tokens", h.base))
        .header("Cookie", cookie(&h))
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = r.json().await.unwrap();
    assert_eq!(v.json_field("result").as_array().unwrap().len(), 1);
    assert!(v
        .json_field("result")
        .get(0)
        .expect("in range")
        .json_field("revoked")
        .is_null());
}

// ---------- real-process tests ----------

/// A spawned daemon. `home` is the daemon home. `project` is the repo.
struct Daemon {
    child: tokio::process::Child,
    base: String,
    home: PathBuf,
    project: PathBuf,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

/// Temp HOME holds only daemon.yaml. The project directory holds `.hboard/`
/// from the repo and is the daemon's cwd, so the two are not the same tree.
async fn spawn_daemon(tag: &str) -> Daemon {
    spawn_daemon_at(tag, None).await
}

async fn spawn_daemon_at(tag: &str, listen: Option<String>) -> Daemon {
    let home = temp_dir(tag);
    let project = temp_dir(&format!("{tag}-proj"));
    copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
    let listen = listen.unwrap_or_else(|| "127.0.0.1:0".into());
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: {}\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}/board.db\n",
            listen,
            project.display(),
            project.display()
        ),
    )
    .unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &home)
        .env("RUST_LOG", "off")
        .current_dir(&project)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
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
    Daemon {
        child,
        base: format!("http://{addr}"),
        home,
        project,
    }
}

/// Run the real binary once; returns (exit code, stdout, stderr).
fn run_cli(home: &Path, args: &[&str], extra_env: &[(&str, &str)]) -> (i32, String, String) {
    run_in(home, home, args, extra_env)
}

/// `cwd` is the project directory. `SHELL` is bash unless `extra_env` overrides it.
fn run_in(
    home: &Path,
    cwd: &Path,
    args: &[&str],
    extra_env: &[(&str, &str)],
) -> (i32, String, String) {
    let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"));
    c.args(args)
        .env("HOME", home)
        .env("SHELL", "/bin/bash")
        .current_dir(cwd);
    for (k, v) in extra_env {
        c.env(k, v);
    }
    let out = c.output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn token_of(stdout: &str) -> String {
    stdout
        .lines()
        .find_map(|l| l.strip_prefix("token: "))
        .unwrap_or_else(|| panic!("no token line in: {stdout}"))
        .to_string()
}

/// Join (role from the token) then `list_items`: proves the token
/// authenticates and is authorised, end to end.
async fn call_list_items(base: &str, token: &str, role: &str) -> serde_json::Value {
    let client = reqwest::Client::new();
    let r = client
        .post(format!("{base}/v1/call/join"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Idempotency-Key", format!("s3-join-{}", token.get(..16).expect("in range")))
        .json(&serde_json::json!({"harness": "claude-code", "model": "claude-sonnet-4", "team": "implementation", "role": role}))
        .send()
        .await
        .unwrap();
    let v: serde_json::Value = r.json().await.unwrap();
    if v.json_field("ok") != true {
        return v; // auth/role failure surfaces here
    }
    let session = v
        .json_field("result")
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    let r = client
        .post(format!("{base}/v1/call/list_items"))
        .header("Authorization", format!("Bearer {token}"))
        .header(
            "Idempotency-Key",
            format!("s3-probe-{}", token.get(..16).expect("in range")),
        )
        .json(&serde_json::json!({"session_id": session}))
        .send()
        .await
        .unwrap();
    r.json().await.unwrap()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "the token CLI paths are one scripted sequence"
)]
async fn token_cli_uses_daemon_when_running_and_direct_flag_shows_direct_db() {
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        let d = spawn_daemon("cli").await;
        let env = [("HBOARD_URL", d.base.as_str())];
        // create through the daemon: no direct_db line, same output shape.
        let (code, out, err) = run_cli(
            &d.home,
            &[
                "token",
                "create",
                "--role",
                "builder",
                "--machine",
                "cli-1",
                "--project",
                "default",
            ],
            &env,
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert!(out.contains("token: hb-builder-"), "out: {out}");
        assert!(out.contains("project: default"));
        assert!(!err.contains("direct_db"), "err: {err}");
        let tok = token_of(&out);
        // list through the daemon.
        let (code, out, err) = run_cli(&d.home, &["token", "list", "--project", "default"], &env);
        assert_eq!(code, 0, "stderr: {err}");
        assert!(
            out.contains("builder-cli-1 role=builder machine=cli-1 project=default last_seen="),
            "out: {out}"
        );
        assert!(!err.contains("direct_db"));
        // The token works on /v1/call.
        let v = call_list_items(&d.base, &tok, "builder").await;
        assert_eq!(v.json_field("ok"), true, "list_items call: {v}");
        // rotate through the daemon; the old token is refused on its next call.
        let (code, out, err) = run_cli(
            &d.home,
            &[
                "token",
                "rotate",
                "--role",
                "builder",
                "--machine",
                "cli-1",
                "--project",
                "default",
            ],
            &env,
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert!(
            out.contains("rotated builder/cli-1 in project default"),
            "out: {out}"
        );
        assert!(!err.contains("direct_db"));
        let tok2 = token_of(&out);
        assert_ne!(tok, tok2);
        let v = call_list_items(&d.base, &tok, "builder").await;
        assert_eq!(v.json_field("ok"), false);
        assert_eq!(
            v.json_field("error").json_field("code"),
            "bad_token",
            "v: {v}"
        );
        let v = call_list_items(&d.base, &tok2, "builder").await;
        assert_eq!(v.json_field("ok"), true);
        // revoke through the daemon.
        let (code, out, err) = run_cli(
            &d.home,
            &["token", "revoke", "--role", "builder", "--machine", "cli-1"],
            &env,
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert!(out.contains("revoked builder/cli-1"), "out: {out}");
        assert!(!err.contains("direct_db"));
        let v = call_list_items(&d.base, &tok2, "builder").await;
        assert_eq!(v.json_field("error").json_field("code"), "bad_token");
        // --direct forces the database path: the direct_db line and the
        // warning appear, the stdout shape is unchanged.
        let (code, out, err) = run_cli(
            &d.home,
            &[
                "token",
                "create",
                "--role",
                "reviewer",
                "--machine",
                "cli-2",
                "--project",
                "default",
                "--direct",
            ],
            &env,
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert!(out.contains("token: hb-reviewer-"), "out: {out}");
        assert!(err.contains("{\"event\":\"direct_db\"}"), "err: {err}");
        assert!(err.contains("--direct uses the database"), "err: {err}");
        let tok3 = token_of(&out);
        let v = call_list_items(&d.base, &tok3, "reviewer").await;
        assert_eq!(
            v.json_field("ok"),
            true,
            "direct-created token must work: {v}"
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "the enroll flow is one scripted sequence"
)]
async fn enroll_flow_exit_codes_files_env_block_and_json() {
    tokio::time::timeout(std::time::Duration::from_secs(180), async {
        let d = spawn_daemon("enroll").await;
        let env = [("HBOARD_URL", d.base.as_str())];
        let dir = d.home.join("harness");
        std::fs::create_dir_all(&dir).unwrap();
        // Happy path: token via the route, .mcp.json written, env block once.
        let (code, out, err) = run_in(
            &d.home,
            &d.project,
            &[
                "enroll",
                "builder",
                "--machine",
                "lap",
                "--harness",
                "claude-code",
                "--dir",
                dir.to_str().unwrap(),
            ],
            &env,
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert!(
            out.contains("enrolled builder/lap in project default"),
            "out: {out}"
        );
        let env_path = d.home.join(".hboard/env/builder.env");
        let tok = enrolled_token(&env_path);
        assert!(!out.contains(&tok));
        assert!(out.contains(env_path.to_str().unwrap()));
        assert!(out.contains("wrote "), "out: {out}");
        let mcp_json = std::fs::read_to_string(dir.join(".mcp.json")).unwrap();
        assert!(mcp_json.contains("mcpServers"), "file: {mcp_json}");
        assert!(
            !mcp_json.contains("hb-"),
            "token must not be written into the file: {mcp_json}"
        );
        // The enrolled token passes the daemon.
        let v = call_list_items(&d.base, &tok, "builder").await;
        assert_eq!(v.json_field("ok"), true, "v: {v}");
        // Enrolling twice: exit 4 with the --rotate hint.
        let (code, out, err) = run_in(
            &d.home,
            &d.project,
            &["enroll", "builder", "--machine", "lap", "--harness", "none"],
            &env,
        );
        assert_eq!(code, 4, "code {code} out {out} err {err}");
        assert!(err.contains("exists"), "err: {err}");
        assert!(err.contains("--rotate"), "err: {err}");
        assert!(
            !out.contains("hb-"),
            "the existing token is never re-printed: {out}"
        );
        // --rotate replaces it; the old token is refused on its next call.
        let (code, out, err) = run_in(
            &d.home,
            &d.project,
            &[
                "enroll",
                "builder",
                "--machine",
                "lap",
                "--harness",
                "none",
                "--rotate",
            ],
            &env,
        );
        assert_eq!(code, 0, "stderr: {err}");
        let tok2 = enrolled_token(&env_path);
        assert!(!out.contains(&tok2));
        assert_ne!(tok, tok2);
        let v = call_list_items(&d.base, &tok, "builder").await;
        assert_eq!(v.json_field("error").json_field("code"), "bad_token");
        let v = call_list_items(&d.base, &tok2, "builder").await;
        assert_eq!(v.json_field("ok"), true);
        // Existing harness files are kept, content unchanged, reported as kept.
        std::fs::write(dir.join(".mcp.json"), "sentinel-content").unwrap();
        let (code, out, err) = run_in(
            &d.home,
            &d.project,
            &[
                "enroll",
                "reviewer",
                "--machine",
                "desk",
                "--harness",
                "claude-code",
                "--dir",
                dir.to_str().unwrap(),
            ],
            &env,
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert!(out.contains("kept "), "out: {out}");
        assert_eq!(
            std::fs::read_to_string(dir.join(".mcp.json")).unwrap(),
            "sentinel-content"
        );
        // --env-file: mode 600, token inside the file, never on stdout.
        let env_file = d.home.join("agent.env");
        let (code, out, err) = run_in(
            &d.home,
            &d.project,
            &[
                "enroll",
                "planner",
                "--machine",
                "p1",
                "--harness",
                "none",
                "--env-file",
                env_file.to_str().unwrap(),
            ],
            &env,
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert!(out.contains("env file: "), "out: {out}");
        assert!(
            !out.contains("hb-"),
            "token must not be printed with --env-file: {out}"
        );
        let content = std::fs::read_to_string(&env_file).unwrap();
        assert!(
            content.contains("HBOARD_TOKEN=hb-planner-"),
            "expected a neutral planner assignment"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&env_file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "env file mode {mode:o}");
        }
        // --json: one JSON object with the env file path.
        let (code, out, err) = run_in(
            &d.home,
            &d.project,
            &[
                "enroll",
                "builder",
                "--machine",
                "lap",
                "--harness",
                "none",
                "--rotate",
                "--json",
            ],
            &env,
        );
        assert_eq!(code, 0, "stderr: {err}");
        let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(v.json_field("role"), "builder");
        assert_eq!(v.json_field("machine"), "lap");
        assert_eq!(v.json_field("project"), "default");
        assert!(v.get("token").is_none());
        assert_eq!(v.json_field("env_file"), env_path.to_str().unwrap());
        assert_eq!(*v.json_field("url"), d.base);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn enroll_without_daemon_exits_2() {
    let home = temp_dir("nodemon");
    let project = temp_dir("nodemon-proj");
    copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(home.join(".hboard/daemon.yaml"), "listen: 127.0.0.1:0\n").unwrap();
    let (code, out, err) = run_in(
        &home,
        &project,
        &["enroll", "builder", "--machine", "x"],
        &[],
    );
    assert_eq!(code, 2, "code {code} out {out} err {err}");
    assert!(err.contains("start it with: hboard up"), "err: {err}");
    assert!(!out.contains("hb-"));
}

/// Run `hboard mcp` as a real process: feed the given JSON-RPC lines, close
/// stdin, and collect (exit code, stdout, stderr) with a timeout.
async fn run_shim(
    home: &Path,
    cwd: &Path,
    extra_env: &[(&str, &str)],
    lines: &[&str],
) -> (i32, String, String) {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("mcp")
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(cwd)
        .envs(extra_env.iter().map(|(k, v)| (k, v.to_string())))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    {
        use tokio::io::AsyncWriteExt as _;
        let mut stdin = child.stdin.take().unwrap();
        for l in lines {
            stdin.write_all(l.as_bytes()).await.unwrap();
            stdin.write_all(b"\n").await.unwrap();
        }
        stdin.flush().await.unwrap();
        drop(stdin); // close: the shim exits after answering
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"probe","version":"0"}}}"#;
const TOOLS_LIST: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2025-11-25"}}}"#;
fn tools_call(id: i64, tool: &str) -> String {
    tools_call_args(id, tool, &serde_json::json!({}))
}

fn tools_call_args(id: i64, tool: &str, args: &serde_json::Value) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{},"method":"tools/call","params":{{"name":"{}","arguments":{}}}}}"#,
        id,
        tool,
        serde_json::to_string(&args).unwrap()
    )
}

#[tokio::test]
async fn enrolled_token_passes_shim_probe() {
    tokio::time::timeout(std::time::Duration::from_secs(180), async {
        let d = spawn_daemon("probe").await;
        let env_url = d.base.clone();
        let (code, out, err) = run_in(
            &d.home,
            &d.project,
            &["enroll", "builder", "--machine", "lap", "--harness", "none", "--json"],
            &[("HBOARD_URL", env_url.as_str())],
        );
        assert_eq!(code, 0, "stderr: {err}");
        let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
        let token = enrolled_token(std::path::Path::new(v.json_field("env_file").as_str().unwrap()));
        // initialize + tools/list + a real join call through `hboard mcp`.
        let call = tools_call_args(
            3,
            "join",
            &serde_json::json!({"harness": "claude-code", "model": "claude-sonnet-4", "team": "implementation", "role": "builder"}),
        );
        let (code, out, err) = run_shim(
            &d.home,
            &d.project,
            &[
                ("HBOARD_URL", env_url.as_str()),
                ("HBOARD_TOKEN", token.as_str()),
                ("HBOARD_PROJECT", "default"),
            ],
            &[INIT, TOOLS_LIST, &call],
        )
        .await;
        assert_eq!(code, 0, "stderr: {err}");
        assert!(!err.contains("started daemon"), "no autostart without the var: {err}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "out: {out}");
        let r1: serde_json::Value = serde_json::from_str(lines.first().expect("in range")).unwrap();
        assert_eq!(r1.json_field("id"), 1);
        assert!(r1.json_field("result").json_field("protocolVersion").is_string(), "r1: {r1}");
        let r2: serde_json::Value = serde_json::from_str(lines.get(1).expect("in range")).unwrap();
        assert_eq!(r2.json_field("id"), 2);
        assert!(r2.json_field("result").json_field("tools").is_array(), "r2: {r2}");
        let r3: serde_json::Value = serde_json::from_str(lines.get(2).expect("in range")).unwrap();
        assert_eq!(r3.json_field("id"), 3);
        assert!(
            r3.json_field("result").json_field("isError").is_null(),
            "join through the enrolled token must succeed: {r3}"
        );
    })
    .await
    .unwrap();
}

/// A free loopback port (bind, read, drop) for the autostart daemon.yaml.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[tokio::test]
async fn autostart_starts_daemon_and_second_shim_attaches() {
    tokio::time::timeout(std::time::Duration::from_secs(180), async {
        let home = temp_dir("autostart");
        let project = temp_dir("autostart-proj");
        copy_dir(&repo_root().join(".hboard"), &project.join(".hboard"));
        let port = free_port();
        let listen = format!("127.0.0.1:{port}");
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        std::fs::write(
            home.join(".hboard/daemon.yaml"),
            format!(
                "listen: {}\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}/board.db\n",
                listen,
                project.display(),
                project.display()
            ),
        )
        .unwrap();
        let url = format!("http://127.0.0.1:{port}");
        // First shim with HBOARD_AUTOSTART=1: starts the daemon from the project.
        let call = tools_call(3, "list_items");
        let (code, out, err) = run_shim(
            &home,
            &project,
            &[
                ("HBOARD_AUTOSTART", "1"),
                ("HBOARD_URL", url.as_str()),
                ("HBOARD_TOKEN", "hb-not-enrolled"),
            ],
            &[INIT, TOOLS_LIST, &call],
        )
        .await;
        assert_eq!(code, 0, "stderr: {err}");
        assert!(
            err.contains(&format!("hboard: started daemon at {url}")),
            "stderr: {err}"
        );
        // stdout stays pure MCP: exactly the three responses.
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "out: {out}");
        // The daemon answers now, and the pid file names exactly it.
        let pid_file = home.join(".hboard/autostart.pid");
        assert!(pid_file.exists(), "pid file missing");
        let pid: u32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // The board call reached the daemon (auth refused the bogus token,
        // but the connection worked — isError, not "daemon unreachable").
        let r3: serde_json::Value = serde_json::from_str(lines.get(2).expect("in range")).unwrap();
        let text = r3.json_field("result").json_field("content").get(0).expect("in range").json_field("text").as_str().unwrap_or("");
        assert!(text.contains("bad_token"), "r3 text: {text}");
        assert!(!text.contains("daemon unreachable"), "r3 text: {text}");
        // Second shim with HBOARD_AUTOSTART=1 attaches: no new daemon, no line.
        let (code, out, err) = run_shim(
            &home,
            &project,
            &[
                ("HBOARD_AUTOSTART", "1"),
                ("HBOARD_URL", url.as_str()),
                ("HBOARD_TOKEN", "hb-not-enrolled"),
            ],
            &[INIT],
        )
        .await;
        assert_eq!(code, 0, "stderr: {err}");
        assert!(!err.contains("started daemon"), "second shim must attach: {err}");
        assert!(out.contains("\"id\":1"), "out: {out}");
        // Stop exactly the daemon the shim started.
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn without_autostart_variable_the_failure_is_todays() {
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        let home = temp_dir("noauto");
        copy_dir(&repo_root().join(".hboard"), &home.join(".hboard"));
        let port = free_port();
        std::fs::write(
            home.join(".hboard/daemon.yaml"),
            format!(
                "listen: 127.0.0.1:{}\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}/board.db\n",
                port,
                home.display(),
                home.display()
            ),
        )
        .unwrap();
        let url = format!("http://127.0.0.1:{port}");
        // No daemon, no HBOARD_AUTOSTART: initialize is answered locally, the
        // first real call fails to connect — the same error as before S3.
        let call = tools_call(2, "list_items");
        let (code, out, err) = run_shim(
            &home,
            &home,
            &[("HBOARD_URL", url.as_str()), ("HBOARD_TOKEN", "hb-x")],
            &[INIT, &call],
        )
        .await;
        assert_eq!(code, 0, "stderr: {err}");
        assert!(!err.contains("started daemon"), "err: {err}");
        assert!(!home.join(".hboard/autostart.pid").exists());
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2, "out: {out}");
        let r2: serde_json::Value = serde_json::from_str(lines.get(1).expect("in range")).unwrap();
        let text = r2.json_field("result").json_field("content").get(0).expect("in range").json_field("text").as_str().unwrap_or("");
        assert!(text.contains("daemon unreachable"), "r2 text: {text}");
    })
    .await
    .unwrap();
}

// Keep the Agent import used even if a refactor drops a literal here.
fn _agent_type_check(a: Agent) -> Agent {
    a
}
