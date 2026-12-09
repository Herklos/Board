#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! C8: one daemon, several projects. Project resolution via X-HBoard-Project
//! (`HBOARD_PROJECT` in the shim), `project_required` with no header and several
//! projects, `wrong_project` for a token of another project, per-project
//! isolation of items/events/approvals and of the sweeper.

use hboard::api::server::{router, ApiState};
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Record, Step, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;

#[path = "../src/runner/mod.rs"]
pub mod runner;
use runner::{Failure, QueueKey, QueueSource as _};

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn mk_engine(project: &str, store: Arc<SqliteStore>, clock: Arc<FakeClock>) -> Arc<Engine> {
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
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

fn agent(id: &str, role: &str, token: &str, project: &str) -> Agent {
    Agent {
        id: id.into(),
        role: role.into(),
        machine: "laptop".into(),
        token_hash: hash_token(token),
        last_seen_at: None,
        project: project.into(),
        created_at: None,
        revoked_at: None,
        memberships: None,
    }
}

fn record(project: &str, id: &str) -> Record {
    Record {
        id: id.into(),
        project: project.into(),
        kind: "task".into(),
        status: "open".into(),
        fields_json: serde_json::json!({"title": id, "criterion": "[test] x", "cited": []})
            .to_string(),
        links_json: "[]".into(),
        team: Some("implementation".into()),
        workflow: Some("coding-task".into()),
        run_id: None,
        frozen_digest: None,
        hold_json: None,
        version: 1,
        created_at: "2026-11-30T00:00:00Z".into(),
        updated_at: "2026-11-30T00:00:00Z".into(),
        domains: vec!["code".into()],
    }
}

struct Daemon {
    base: String,
    engines: Vec<Arc<Engine>>,
    stores: Vec<Arc<SqliteStore>>,
    ui_secret: String,
    state: Arc<ApiState>,
    requests: RequestLog,
    restart_listener: Option<std::net::TcpListener>,
    shutdown: tokio::sync::oneshot::Sender<()>,
    server: tokio::task::JoinHandle<()>,
}

async fn start_two_projects() -> Daemon {
    start_projects(false).await
}

#[tokio::test]
async fn http_queue_wakes_revokes_and_only_reads_queue() {
    let mut daemon = start_two_projects().await;
    let token = "hb-runner-client-canary";
    let store = daemon.stores.first().unwrap();
    store
        .create_agent(&agent("queue-client", "runner", token, "alpha"))
        .unwrap();
    store
        .set_agent_domains("queue-client", &["code".into()])
        .unwrap();
    let origin = reqwest::Url::parse(&daemon.base).unwrap();
    let mut key = QueueKey {
        project: "alpha".into(),
        role: "builder".into(),
        team: "implementation".into(),
        domains: vec!["product".into()],
        harness: "fixture".into(),
        model_family: "fixture".into(),
    };
    let (source, key) = tokio::task::spawn_blocking(move || {
        let mut source = runner::http::HttpQueue::new(&origin, token.into()).unwrap();
        assert!(matches!(
            source.claimable(&key, Duration::ZERO),
            Err(Failure::DomainNotHeld)
        ));
        key.domains = vec!["code".into()];
        assert_eq!(source.claimable(&key, Duration::ZERO).unwrap(), 0);
        (source, key)
    })
    .await
    .unwrap();
    let pending = tokio::task::spawn_blocking(move || {
        let mut source = source;
        assert_eq!(source.claimable(&key, Duration::from_secs(5)).unwrap(), 1);
        (source, key)
    });
    wait_for_queue(&daemon).await;
    daemon
        .engines
        .first()
        .unwrap()
        .file_record(
            "task",
            "coding-task",
            "wake",
            "fixture",
            &[],
            "alpha#src",
            "client-wake",
        )
        .unwrap();
    daemon.state.work_wake.notify_waiters();
    let (source, key) = tokio::time::timeout(Duration::from_secs(2), pending)
        .await
        .unwrap()
        .unwrap();
    daemon.shutdown.send(()).unwrap();
    daemon.server.await.unwrap();
    let (source, key) = assert_no_work(source, key, false).await;
    assert_eq!(
        std::net::TcpListener::bind(&daemon.state.own_addr)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::AddrInUse,
        "the daemon's address must stay reserved during shutdown",
    );
    let listener = daemon.restart_listener.take().unwrap();
    listener.set_nonblocking(true).unwrap();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    let (shutdown, stop) = tokio::sync::oneshot::channel();
    daemon.shutdown = shutdown;
    daemon.server = serve(
        listener,
        Arc::clone(&daemon.state),
        Arc::clone(&daemon.requests),
        stop,
    );
    let (source, key) = assert_no_work(source, key, true).await;
    let pending = tokio::task::spawn_blocking(move || {
        let mut source = source;
        let failure = source.claimable(&key, Duration::from_secs(5)).unwrap_err();
        assert!(matches!(failure, Failure::Unauthorized));
        assert!(!format!("{failure:?}").contains(token));
    });
    wait_for_queue(&daemon).await;
    assert!(store
        .revoke_agent_hash(&hash_token(token), &daemon.state.clock.now_string())
        .unwrap());
    daemon.state.work_wake.notify_waiters();
    tokio::time::timeout(Duration::from_secs(2), pending)
        .await
        .unwrap()
        .unwrap();
    let requests = daemon.requests.lock().unwrap();
    assert_eq!(requests.len(), 5);
    assert!(requests
        .iter()
        .all(|(method, path)| *method == axum::http::Method::GET && path == "/v1/runner/queue"));
}

async fn assert_no_work(
    mut source: runner::http::HttpQueue,
    key: QueueKey,
    online: bool,
) -> (runner::http::HttpQueue, QueueKey) {
    tokio::task::spawn_blocking(move || {
        let result = source.claimable(&key, Duration::from_secs(1));
        if online {
            assert_eq!(
                result.unwrap(),
                0,
                "an unchanged snapshot must not start work after restart"
            );
        } else {
            assert!(
                matches!(result, Err(Failure::Unavailable)),
                "an offline daemon must yield a transient error"
            );
        }
        (source, key)
    })
    .await
    .unwrap()
}

async fn wait_for_queue(daemon: &Daemon) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while daemon.state.runner_waits.available_permits() == 32 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn runner_cli_reports_counts_and_redacts_authentication_errors() {
    let daemon = start_two_projects().await;
    let token = "hb-runner-cli-canary";
    let store = daemon.stores.first().unwrap();
    store
        .create_agent(&agent("cli-runner", "runner", token, "alpha"))
        .unwrap();
    store
        .set_agent_domains("cli-runner", &["code".into()])
        .unwrap();
    let base = daemon.base.clone();
    tokio::task::spawn_blocking(move || {
        let home = std::env::temp_dir().join(format!("pl114-{}", rand::random::<u64>()));
        let dir = home.join(".hboard");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("roles.yaml"),
            "roles: {builder: {skill: skills/example}}",
        )
        .unwrap();
        let config = format!(
            "queue: {{url: '{base}', token_env: PL114_TEST_TOKEN}}\n\
             adapters: {{fake: {{url: 'http://localhost', billing: local}}}}\n\
             projects:\n  alpha:\n    builder: {{adapter: fake, harness: fixture, \
             cwd: '{}', team: implementation, domains: [code], model_family: fixture}}\n",
            home.display()
        );
        let run = |credential: Option<&str>| {
            let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"));
            command
                .arg("runner")
                .env("HOME", &home)
                .env_remove("PL114_TEST_TOKEN");
            if let Some(value) = credential {
                command.env("PL114_TEST_TOKEN", value);
            }
            command.output().unwrap()
        };
        let path = dir.join("runner.yaml");
        std::fs::write(&path, config.replace(", model_family: fixture", "")).unwrap();
        let missing_family = run(Some(token));
        assert!(!missing_family.status.success());
        assert!(String::from_utf8_lossy(&missing_family.stderr).contains("E-RUN-010"));
        std::fs::write(&path, config).unwrap();
        let missing = run(None);
        assert!(!missing.status.success());
        assert!(String::from_utf8_lossy(&missing.stderr).contains("E-RUN-011"));
        let good = run(Some(token));
        assert!(
            good.status.success(),
            "{}",
            String::from_utf8_lossy(&good.stderr)
        );
        assert_eq!(
            good.stdout,
            b"PROJECT\tROLE\tCLAIMABLE\nalpha\tbuilder\t0\n"
        );
        let bad_token = "hb-runner-rejected-canary";
        let bad = run(Some(bad_token));
        assert!(!bad.status.success());
        assert_eq!(bad.stdout, b"");
        let error = String::from_utf8_lossy(&bad.stderr);
        assert!(error.contains("E-RUN-013"));
        assert!(!error.contains(bad_token));
        std::fs::remove_dir_all(home).unwrap();
    })
    .await
    .unwrap();
    assert_eq!(daemon.requests.lock().unwrap().len(), 2);
}

#[cfg(unix)]
struct DriveFixture {
    home: std::path::PathBuf,
    queue_token: String,
    mcp_token: String,
    child: Option<std::process::Child>,
}

#[cfg(unix)]
impl DriveFixture {
    fn new(daemon: &Daemon, kind: &str, cap: u64) -> Self {
        let nonce = rand::random::<u64>();
        let home = std::env::temp_dir().join(format!("pl120-{nonce}"));
        let queue_token = format!("queue-canary-{nonce}");
        let mcp_token = format!("mcp-canary-{nonce}");
        let store = daemon.stores.first().unwrap();
        store
            .create_agent(&agent("drive-runner", "runner", &queue_token, "alpha"))
            .unwrap();
        store
            .set_agent_domains("drive-runner", &["code".into()])
            .unwrap();
        let dir = home.join(".hboard");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("roles.yaml"),
            "roles: {builder: {skill: skills/example}}",
        )
        .unwrap();
        std::fs::write(dir.join("runner.yaml"), format!(
            "queue: {{url: '{}', token_env: PL120_QUEUE}}\n\
             adapters: {{instance: {{kind: {kind}, url: 'http://localhost', billing: local, secret_env: PL120_MCP}}}}\n\
             projects:\n  alpha:\n    builder: {{adapter: instance, harness: {kind}, \
             cwd: '{}', team: implementation, domains: [code], model_family: fixture, \
             acknowledged_untested: true, limits: {{daily_starts: {cap}, cooldown_seconds: 2}}}}\n",
            daemon.base, home.display(),
        )).unwrap();
        Self {
            home,
            queue_token,
            mcp_token,
            child: None,
        }
    }

    fn command(&self, action: &str) -> std::process::Command {
        let mut command = if action == "doctor" {
            std::process::Command::new(env!("CARGO_BIN_EXE_hboard-runner"))
        } else {
            let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"));
            command.arg("runner");
            command
        };
        let parent_path = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(
            std::iter::once(self.home.clone()).chain(std::env::split_paths(&parent_path)),
        )
        .unwrap();
        command
            .arg(action)
            .env("HOME", &self.home)
            .env("PL120_QUEUE", &self.queue_token)
            .env("PL120_MCP", &self.mcp_token)
            .env("HBOARD_DOMAINS", "must-not-be-inherited")
            .env("PATH", path);
        command
    }

    fn start(&mut self) {
        self.child = Some(
            self.command("run")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap(),
        );
    }

    fn install_opencode(&self, daemon: &Daemon) {
        use std::os::unix::fs::PermissionsExt as _;
        let script = self.home.join("opencode");
        let server = include_str!("../src/runner/opencode/fake.py")
            .replace("http://127.0.0.1:1", &daemon.base)
            .replace(
                "Join and work the queue.",
                "Join as builder and work the queue via HBoard MCP.",
            )
            .replace("case.get(\"version\", \"1.19.6\")", "version")
            .replace(
                "if case.get(\"exclusive_fixture\"):",
                "version = case.get(\"first_version\", case.get(\"version\", \"1.19.6\"))\n\
                 if \"first_version\" in case:\n\
                 \x20   try:\n\
                 \x20       (root / \"first-version-used\").touch(exist_ok=False)\n\
                 \x20   except FileExistsError:\n\
                 \x20       version = \"1.19.6\"\n\
                 if case.get(\"exclusive_fixture\"):",
            );
        if cfg!(target_os = "macos") {
            // Darwin reports the interpreter of a shebang as the executable.
            // Embed the installed Python in a native executable named opencode.
            let python = std::process::Command::new("python3")
                .args([
                    "-c",
                    concat!(
                        "import os, sys, sysconfig as c; ",
                        "print(sys.prefix); ",
                        "print(os.path.join(c.get_config_var('PYTHONFRAMEWORKPREFIX') ",
                        "or c.get_config_var('LIBDIR'), c.get_config_var('LDLIBRARY')))"
                    ),
                ])
                .output()
                .unwrap();
            assert!(python.status.success(), "{python:?}");
            let paths = String::from_utf8(python.stdout).unwrap();
            let (prefix, library) = paths.trim_end().split_once('\n').unwrap();
            let source = self.home.join("fake-launcher.c");
            let python_script = self.home.join("fake-opencode.py");
            std::fs::write(&python_script, server).unwrap();
            let script_path = python_script.to_str().unwrap();
            std::fs::write(
                &source,
                format!(
                    r#"
#include <dlfcn.h>
#include <stdlib.h>
int main(int argc, char **argv) {{
    setenv("PYTHONHOME", {prefix:?}, 1);
    setenv("PYTHONDONTWRITEBYTECODE", "1", 1);
    void *lib = dlopen({library:?}, RTLD_NOW | RTLD_GLOBAL);
    if (!lib) return 101;
    int (*run)(int, char **) = dlsym(lib, "Py_BytesMain");
    if (!run) return 102;
    char **args = calloc((size_t)argc + 2, sizeof(char *));
    if (!args) return 103;
    args[0] = argv[0];
    args[1] = {script_path:?};
    for (int i = 1; i < argc; ++i) args[i + 1] = argv[i];
    return run(argc + 1, args);
}}
"#
                ),
            )
            .unwrap();
            // The runner tests change SDKROOT and friends for the whole process; the fixture
            // compiler must not inherit them.
            let compile = std::process::Command::new("cc")
                .env_remove("SDKROOT")
                .env_remove("CPATH")
                .env_remove("LIBRARY_PATH")
                .env_remove("MANPATH")
                .arg(&source)
                .arg("-o")
                .arg(&script)
                .status()
                .unwrap();
            assert!(
                compile.success(),
                "failed to build OpenCode fixture: {compile}"
            );
        } else {
            std::fs::write(&script, server).unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    fn opencode_case(&self, mut settings: serde_json::Value) {
        use sha2::{Digest as _, Sha256};
        settings.as_object_mut().unwrap().insert(
            "digest".into(),
            hex::encode(Sha256::digest(self.mcp_token.as_bytes())).into(),
        );
        let temp = self.home.join("case.tmp");
        std::fs::write(&temp, settings.to_string()).unwrap();
        std::fs::rename(temp, self.home.join("case.json")).unwrap();
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.home.join(".hboard/runner/runner.log")).unwrap_or_default()
    }

    async fn until(&self, label: &str) {
        tokio::time::timeout(Duration::from_secs(12), async {
            while !self.log().contains(label) {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .unwrap();
    }

    async fn finish(&mut self) {
        let child = self.child.as_mut().unwrap();
        tokio::time::timeout(Duration::from_secs(8), async {
            while child.try_wait().unwrap().is_none() {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .unwrap();
        let out = self.child.take().unwrap().wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
        self.check_files(&self.home);
    }

    fn check_files(&self, directory: &std::path::Path) {
        use std::os::unix::fs::PermissionsExt as _;
        let runtime = self.home.join(".hboard/runner");
        if directory.starts_with(&runtime) {
            assert_eq!(
                directory.metadata().unwrap().permissions().mode() & 0o777,
                0o700,
                "runtime directories must be private"
            );
        }
        for entry in std::fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                self.check_files(&entry.path());
            } else if entry.file_type().unwrap().is_file() {
                if directory.starts_with(&runtime) {
                    assert_eq!(
                        entry.metadata().unwrap().permissions().mode() & 0o777,
                        0o600,
                        "runtime files must be private"
                    );
                }
                let bytes = std::fs::read(entry.path()).unwrap();
                for token in [
                    self.queue_token.as_str(),
                    self.mcp_token.as_str(),
                    RECOVERY_PASSWORD,
                ] {
                    assert!(
                        !bytes
                            .windows(token.len())
                            .any(|part| part == token.as_bytes()),
                        "credential leaked to a fixture file"
                    );
                }
            }
        }
    }
}

#[cfg(unix)]
impl Drop for DriveFixture {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = self.command("stop").status();
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

#[cfg(unix)]
fn drive_work(daemon: &Daemon) {
    daemon
        .engines
        .first()
        .unwrap()
        .file_record(
            "task",
            "coding-task",
            "drive",
            "fixture",
            &[],
            "alpha#src",
            "drive-file",
        )
        .unwrap();
    daemon.state.work_wake.notify_waiters();
}

#[cfg(unix)]
struct RecoveryChild(std::process::Child);

#[cfg(unix)]
const RECOVERY_PASSWORD: &str = "7878787878787878787878787878787878787878787878787878787878787878";

#[cfg(unix)]
impl Drop for RecoveryChild {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[cfg(unix)]
fn recovery_write(path: &std::path::Path, value: impl AsRef<[u8]>) {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .unwrap()
        .write_all(value.as_ref())
        .unwrap();
}

#[cfg(unix)]
async fn recovery_server(
    fixture: &DriveFixture,
    daemon: &Daemon,
    name: &str,
) -> (RecoveryChild, u16) {
    let executable = fixture.home.join(name);
    if name != "opencode" {
        std::fs::copy(fixture.home.join("opencode"), &executable).unwrap();
    }
    let config = fixture.home.join("recovery-config");
    if !config.exists() {
        std::fs::write(&config, r#"{
          "permission":{"*":"deny","hboard_join":"allow","hboard_claim_next":"allow"},
          "mcp":{"hboard":{"environment":{"HBOARD_TOKEN":"{env:HBOARD_TOKEN}","HBOARD_URL":"{env:HBOARD_URL}"}}}
        }"#).unwrap();
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = RecoveryChild(
        std::process::Command::new(executable)
            .args([
                "serve",
                "--hostname",
                "127.0.0.1",
                "--port",
                &port.to_string(),
            ])
            .current_dir(&fixture.home)
            .env("HOME", &fixture.home)
            .env("HBOARD_URL", &daemon.base)
            .env("HBOARD_TOKEN", &fixture.mcp_token)
            .env("OPENCODE_CONFIG", config)
            .env("OPENCODE_SERVER_PASSWORD", RECOVERY_PASSWORD)
            .spawn()
            .unwrap(),
    );
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if client
                .get(format!("http://127.0.0.1:{port}/global/health"))
                .send()
                .await
                .is_ok_and(|response| response.status() == 401)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    (child, port)
}

#[cfg(unix)]
fn recovery_runtime(fixture: &DriveFixture) -> std::path::PathBuf {
    use std::os::unix::fs::DirBuilderExt as _;
    let runtime = fixture.home.join(".hboard/runner");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&runtime)
        .unwrap();
    runtime
}

#[cfg(unix)]
async fn recovery_wait_exit(child: &mut RecoveryChild) {
    tokio::time::timeout(Duration::from_secs(8), async {
        while child.0.try_wait().unwrap().is_none() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn runner_stops_obsolete_password_before_starting_again() {
    let daemon = start_two_projects().await;
    let mut fixture = DriveFixture::new(&daemon, "opencode", 2);
    fixture.install_opencode(&daemon);
    fixture
        .opencode_case(serde_json::json!({"events": "question.asked", "exclusive_fixture": true}));
    let runtime = recovery_runtime(&fixture);
    let (mut child, port) = recovery_server(&fixture, &daemon, "opencode").await;
    let state = runtime.join("opencode.instance.alpha.builder.json");
    let pid = child.0.id();
    let executable = std::process::Command::new("/bin/ps")
        .args(["-ww", "-p", &pid.to_string(), "-o", "comm="])
        .output()
        .unwrap();
    recovery_write(
        &state.with_extension("identity"),
        String::from_utf8(executable.stdout).unwrap().trim(),
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    recovery_write(
        &state,
        serde_json::json!({"pid":pid,"port":port,"started_at":now,"version":"1.19.6"}).to_string(),
    );
    fixture.start();
    fixture.until("E-RUN-124").await;
    recovery_wait_exit(&mut child).await;
    let intent = runtime.join("intents/instance.builder.json");
    let ended: serde_json::Value = serde_json::from_slice(&std::fs::read(intent).unwrap()).unwrap();
    assert_eq!(ended.get("state").unwrap(), "ended");
    assert_eq!(ended.get("outcome").unwrap(), "stopped");
    assert_eq!(ended.get("reason").unwrap(), "obsolete_password");
    assert!(!state.exists());
    drive_work(&daemon);
    fixture.until(" started").await;
    let replacement: serde_json::Value =
        serde_json::from_slice(&std::fs::read(state).unwrap()).unwrap();
    assert_ne!(replacement.get("pid").unwrap(), pid);
    assert_eq!(fixture.log().matches(" started").count(), 1);
    assert!(fixture.command("stop").status().unwrap().success());
    fixture.finish().await;
}

#[cfg(unix)]
#[tokio::test]
async fn runner_recovers_only_a_unique_fenced_opencode() {
    for (name, duplicate) in [("opencode", false), ("foreign", false), ("opencode", true)] {
        let daemon = start_two_projects().await;
        let mut fixture = DriveFixture::new(&daemon, "opencode", 1);
        fixture.install_opencode(&daemon);
        fixture.opencode_case(serde_json::json!({
            "events": "question.asked", "exclusive_fixture": !duplicate
        }));
        let runtime = recovery_runtime(&fixture);
        let fence = runtime.join("opencode.instance.alpha.builder.launching");
        recovery_write(&fence, []);
        let (mut child, _) = recovery_server(&fixture, &daemon, name).await;
        let mut second = if duplicate {
            Some(recovery_server(&fixture, &daemon, name).await.0)
        } else {
            None
        };
        if name == "opencode" {
            drive_work(&daemon);
        }
        fixture.start();
        if let Some(second) = &mut second {
            fixture.until("E-RUN-121").await;
            assert!(second.0.try_wait().unwrap().is_none());
            assert!(child.0.try_wait().unwrap().is_none());
            assert!(fence.exists());
            assert!(!fixture.log().contains(" started"));
        } else if name == "opencode" {
            recovery_wait_exit(&mut child).await;
            fixture.until("E-RUN-125").await;
            fixture.until(" started").await;
            assert!(!fence.exists());
            assert_eq!(fixture.log().matches(" started").count(), 1);
            assert!(
                fixture.log().find("E-RUN-125").unwrap() < fixture.log().find(" started").unwrap()
            );
        } else {
            tokio::time::timeout(Duration::from_secs(8), async {
                while fence.exists() {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            })
            .await
            .unwrap();
            assert!(child.0.try_wait().unwrap().is_none());
        }
        assert!(fixture.command("stop").status().unwrap().success());
        fixture.finish().await;
    }
}

#[cfg(unix)]
#[tokio::test]
async fn runner_run_fake_holds_cap_and_exits_on_revocation() {
    let daemon = start_two_projects().await;
    let mut fixture = DriveFixture::new(&daemon, "fake", 1);
    let config = fixture.home.join(".hboard/runner.yaml");
    let yaml = std::fs::read_to_string(&config).unwrap();
    std::fs::write(
        config,
        yaml.replace(
            "adapter: instance",
            "adapter: instance, metadata_token_env: PL120_MCP",
        ),
    )
    .unwrap();
    daemon
        .stores
        .first()
        .unwrap()
        .create_agent(&agent("drive-role", "builder", &fixture.mcp_token, "alpha"))
        .unwrap();
    fixture.start();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(fixture.log(), "");
    drive_work(&daemon);
    fixture.until("ended done").await;
    let directory = reqwest::Client::new()
        .get(format!("{}/v1/agents?project=alpha", daemon.base))
        .header("Cookie", format!("hboard_ui={}", daemon.ui_secret))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert!(directory
        .json_field("roles")
        .as_array()
        .unwrap()
        .iter()
        .any(|row| {
            let runner = row.json_field("runner");
            runner.json_field("adapter") == "fake"
                && runner.json_field("adapter_instance") == "instance"
                && runner.json_field("limits").json_field("daily_starts") == 1
        }));
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(fixture.log().matches(" started").count(), 1);
    assert!(daemon
        .stores
        .first()
        .unwrap()
        .revoke_agent_hash(
            &hash_token(&fixture.queue_token),
            &daemon.state.clock.now_string(),
        )
        .unwrap());
    fixture.until("alpha/builder queue stopped E-RUN-013").await;
    fixture.finish().await;
    assert!(daemon
        .requests
        .lock()
        .unwrap()
        .iter()
        .all(|(method, path)| *method == axum::http::Method::GET
            && matches!(path.as_str(), "/v1/runner/queue" | "/v1/agents")));
}

#[cfg(unix)]
#[tokio::test]
async fn runner_run_opencode_writes_exact_permissions_for_each_role() {
    use runner::opencode::{render_permissions, Rule};
    for (role, tools, grants) in [
        ("builder", "write", &["hboard_submit"][..]),
        ("reviewer", "test", &["hboard_verify"][..]),
        (
            "coordinator",
            "coordinate",
            &["hboard_answer_question", "hboard_pass_up"][..],
        ),
        ("observer", "", &[][..]),
    ] {
        let daemon = start_two_projects().await;
        let mut fixture = DriveFixture::new(&daemon, "opencode", 1);
        fixture.install_opencode(&daemon);
        fixture.opencode_case(serde_json::json!({}));
        let config = fixture.home.join(".hboard/runner.yaml");
        let text = std::fs::read_to_string(&config).unwrap();
        std::fs::write(
            &config,
            text.replace("    builder:", &format!("    {role}:")),
        )
        .unwrap();
        std::fs::write(
            fixture.home.join(".hboard/roles.yaml"),
            format!("roles: {{{role}: {{skill: skills/example, tools: [{tools}]}}}}"),
        )
        .unwrap();
        let binary = fixture.home.join(if cfg!(target_os = "macos") {
            "fake-opencode.py"
        } else {
            "opencode"
        });
        let script = std::fs::read_to_string(&binary).unwrap();
        std::fs::write(
            binary,
            script.replace("Join as builder", &format!("Join as {role}")),
        )
        .unwrap();
        drive_work(&daemon);
        let store = daemon.stores.first().unwrap();
        let mut step = store
            .list_queued_steps("alpha", "builder", "implementation")
            .unwrap()
            .remove(0);
        step.role = role.into();
        store.update_step(&step).unwrap();
        fixture.start();
        fixture.until("ended done").await;
        let body: serde_json::Value = serde_json::from_slice(
            &std::fs::read(fixture.home.join(format!(
                ".hboard/runner/opencode.instance.alpha.{role}.config.json"
            )))
            .unwrap(),
        )
        .unwrap();
        let mut expected = serde_json::Map::new();
        for (name, rule) in render_permissions(&[]) {
            expected.insert(
                name,
                match rule {
                    Rule::Allow => "allow",
                    Rule::Deny => "deny",
                }
                .into(),
            );
        }
        for name in grants {
            expected.insert((*name).into(), "allow".into());
        }
        assert_eq!(
            body.get("permission"),
            Some(&serde_json::Value::Object(expected)),
            "{role}"
        );
        assert!(fixture.command("stop").status().unwrap().success());
        fixture.finish().await;
    }
}

#[cfg(unix)]
#[tokio::test]
async fn runner_run_opencode_reloads_permissions_after_role_edit() {
    let daemon = start_two_projects().await;
    let mut fixture = DriveFixture::new(&daemon, "opencode", 2);
    fixture.install_opencode(&daemon);
    fixture.opencode_case(serde_json::json!({}));
    let roles = fixture.home.join(".hboard/roles.yaml");
    let config = fixture
        .home
        .join(".hboard/runner/opencode.instance.alpha.builder.config.json");
    std::fs::write(
        &roles,
        "roles: {builder: {skill: skills/example, tools: [test]}}",
    )
    .unwrap();
    drive_work(&daemon);
    fixture.start();
    fixture.until("ended done").await;
    let permissions = || {
        let body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
        body.get("permission").unwrap().clone()
    };
    let before = permissions();
    assert_eq!(
        before
            .get("hboard_submit")
            .and_then(serde_json::Value::as_str),
        Some("allow")
    );
    assert_eq!(
        before
            .get("hboard_verify")
            .and_then(serde_json::Value::as_str),
        Some("allow")
    );
    let temp = roles.with_extension("tmp");
    std::fs::write(&temp, "roles: {builder: {skill: skills/example}}").unwrap();
    std::fs::rename(temp, roles).unwrap();
    tokio::time::timeout(Duration::from_secs(12), async {
        while fixture.log().matches("ended done").count() < 2 {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    let mut expected = before;
    expected
        .as_object_mut()
        .unwrap()
        .remove("hboard_verify")
        .unwrap();
    assert_eq!(permissions(), expected);
    assert!(fixture.command("stop").status().unwrap().success());
    fixture.finish().await;
}

#[cfg(unix)]
#[tokio::test]
async fn runner_run_rejects_agent_scope_before_opencode_and_redacts_canaries() {
    let daemon = start_two_projects().await;
    let fixture = DriveFixture::new(&daemon, "opencode", 1);
    let store = daemon.stores.first().unwrap();
    store
        .create_agent(&agent(
            "scope-agent",
            "builder",
            &fixture.mcp_token,
            "alpha",
        ))
        .unwrap();
    store
        .set_agent_domains("scope-agent", &["product".into()])
        .unwrap();
    let path = fixture.home.join(".hboard/runner.yaml");
    let config = std::fs::read_to_string(&path)
        .unwrap()
        .replace(
            "secret_env: PL120_MCP",
            "secret_env: PL120_MCP, domains: [code]",
        )
        .replace("domains: [code], model_family", "model_family");
    std::fs::write(path, config).unwrap();
    let mut command = fixture.command("run");
    let out = tokio::task::spawn_blocking(move || command.output().unwrap())
        .await
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("E-RUN-071"));
    for token in [&fixture.queue_token, &fixture.mcp_token] {
        assert!(!String::from_utf8_lossy(&out.stdout).contains(token));
        assert!(!String::from_utf8_lossy(&out.stderr).contains(token));
    }
    assert!(!fixture
        .home
        .join(".hboard/runner/opencode.instance.alpha.builder.config.json")
        .exists());
    fixture.check_files(&fixture.home);
}

#[cfg(unix)]
#[tokio::test]
async fn runner_opencode_domains_state_and_doctor() {
    use std::os::unix::fs::PermissionsExt as _;
    for open in [false, true] {
        let daemon = start_two_projects().await;
        let mut fixture = DriveFixture::new(&daemon, "opencode", 1);
        fixture.install_opencode(&daemon);
        let root = fixture.home.join(".hboard");
        let path = root.join("runner.yaml");
        let runtime = root.join("runner");
        let state = runtime.join("opencode.instance.alpha.builder.json");
        let config = std::fs::read_to_string(&path)
            .unwrap()
            .replace(
                "secret_env: PL120_MCP",
                "secret_env: PL120_MCP, domains: [code]",
            )
            .replace("domains: [code], model_family", "model_family");
        std::fs::write(path, config).unwrap();
        let store = daemon.stores.first().unwrap();
        store
            .create_agent(&agent(
                "scope-agent",
                "builder",
                &fixture.mcp_token,
                "alpha",
            ))
            .unwrap();
        store
            .set_agent_domains("scope-agent", &["code".into(), "product".into()])
            .unwrap();
        let doctor = |fixture: &DriveFixture, exit_code, labels: &[&str]| {
            let output = fixture.command("doctor").output().unwrap();
            let stdout = String::from_utf8(output.stdout).unwrap();
            for label in labels {
                assert!(stdout.contains(label), "{stdout}");
            }
            assert_eq!(output.status.code(), Some(exit_code), "{stdout}");
            for token in [&fixture.queue_token, &fixture.mcp_token] {
                assert!(!stdout.contains(token));
                assert!(!String::from_utf8_lossy(&output.stderr).contains(token));
            }
        };
        let files = || {
            let mut paths = std::fs::read_dir(&fixture.home)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect::<Vec<_>>();
            paths.sort();
            paths
        };
        let before = files();
        doctor(&fixture, 0, &["configuration valid", "server absent"]);
        let legacy = root.join("opencode.instance.alpha.builder.json");
        std::fs::write(&legacy, "ignored even when malformed").unwrap();
        doctor(&fixture, 0, &["E-RUN-105", "server absent"]);
        std::fs::remove_file(legacy).unwrap();
        let roles = root.join("roles.yaml");
        let declaration = std::fs::read(&roles).unwrap();
        std::fs::write(&roles, "roles: {}").unwrap();
        doctor(&fixture, 2, &["E-RUN-083"]);
        assert_eq!(before, files());
        std::fs::write(roles, declaration).unwrap();
        fixture.opencode_case(serde_json::json!({
            "domains": "code", "events": "question.asked", "check_state": true,
            "no_health_auth": open
        }));
        drive_work(&daemon);
        fixture.start();
        fixture.until(" started").await;
        let body = std::fs::read(&state).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value.as_object().unwrap().len(), 4);
        for field in ["pid", "port", "started_at"] {
            assert!(value.get(field).unwrap().as_u64().unwrap() > 0);
        }
        assert_eq!(value.get("version").unwrap(), "1.19.6");
        assert_eq!(
            state.metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
        let health = if open {
            "E-RUN-087"
        } else {
            "authentication (401)"
        };
        doctor(&fixture, if open { 2 } else { 0 }, &[health]);
        assert!(fixture.command("stop").status().unwrap().success());
        fixture.finish().await;
        assert!(!state.exists());
        std::fs::write(&state, body).unwrap();
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o600)).unwrap();
        doctor(&fixture, 0, &["E-RUN-085"]);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn runner_charges_uncertain_intent_and_refuses_corrupt_quota() {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    let daemon = start_two_projects().await;
    let mut fixture = DriveFixture::new(&daemon, "fake", 1);
    drive_work(&daemon);
    let runtime = fixture.home.join(".hboard/runner");
    let intents = runtime.join("intents");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&intents)
        .unwrap();
    let path = intents.join("instance.builder.json");
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    std::fs::write(&path, serde_json::json!({
        "version": 1, "id": 42, "at": at, "state": "starting",
        "counts": {"day": at / 86400, "starts": 1, "failures": 0, "retry_at": 0, "last_start": at}
    }).to_string()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    fixture.start();
    fixture.until("E-RUN-104").await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!fixture.log().contains(" started"));
    let state: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        state
            .pointer("/counts/starts")
            .and_then(serde_json::Value::as_u64),
        Some(1)
    );
    assert_eq!(
        state.get("reason").and_then(serde_json::Value::as_str),
        Some("unknown")
    );
    assert!(fixture.command("stop").status().unwrap().success());
    fixture.finish().await;
    std::fs::write(&path, "corrupt").unwrap();
    assert!(fixture.command("resume").status().unwrap().success());
    let output = fixture.command("run").output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("E-RUN-101"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "corrupt");
}

#[cfg(unix)]
#[tokio::test]
async fn runner_adopts_open_code_after_sigkill_without_replay() {
    struct ServerCleanup(u64);
    impl Drop for ServerCleanup {
        fn drop(&mut self) {
            let _ = std::process::Command::new("/bin/kill")
                .args(["-TERM", &self.0.to_string()])
                .status();
        }
    }

    let daemon = start_two_projects().await;
    let mut fixture = DriveFixture::new(&daemon, "opencode", 1);
    fixture.install_opencode(&daemon);
    fixture.opencode_case(serde_json::json!({"events": "silent", "busy": true}));
    drive_work(&daemon);
    fixture.start();
    fixture.until(" started").await;
    let state = fixture
        .home
        .join(".hboard/runner/opencode.instance.alpha.builder.json");
    let original = std::fs::read(&state).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&original).unwrap();
    let _server = ServerCleanup(value.get("pid").unwrap().as_u64().unwrap());
    let mut first = fixture.child.take().unwrap();
    first.kill().unwrap();
    assert!(!first.wait().unwrap().success());
    fixture.start();
    tokio::time::timeout(Duration::from_secs(8), async {
        while !fixture.log().contains("OpenCode session adopted") {
            if fixture
                .child
                .as_mut()
                .unwrap()
                .try_wait()
                .unwrap()
                .is_some()
            {
                let result = fixture.child.take().unwrap().wait_with_output().unwrap();
                panic!("restarted runner exited: {result:?}");
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("missing adoption: {}", fixture.log()));
    assert_eq!(std::fs::read(&state).unwrap(), original);
    assert_eq!(fixture.log().matches(" started").count(), 1);
    let requests = std::fs::read_to_string(fixture.home.join("requests")).unwrap();
    assert_eq!(
        requests
            .lines()
            .filter(|line| *line == "create_session")
            .count(),
        1
    );
    assert_eq!(
        requests
            .lines()
            .filter(|line| *line == "/session/ses_fake/prompt_async")
            .count(),
        1
    );
    assert!(fixture.command("stop").status().unwrap().success());
    fixture.finish().await;
    let intent = fixture
        .home
        .join(".hboard/runner/intents/instance.builder.json");
    let body = std::fs::read_to_string(intent).unwrap();
    assert!(body.contains("\"state\":\"ended\""));
    assert!(body.contains("\"outcome\":\"stopped\""));
}

#[cfg(all(unix, feature = "failpoints"))]
#[tokio::test]
async fn runner_sigkill_between_intent_and_launch_keeps_daily_charge() {
    let daemon = start_two_projects().await;
    let mut fixture = DriveFixture::new(&daemon, "opencode", 1);
    fixture.install_opencode(&daemon);
    fixture.opencode_case(serde_json::json!({}));
    drive_work(&daemon);
    fixture.child = Some(
        fixture
            .command("run")
            .env("HBOARD_FAILPOINT", "runner_after_starting")
            .spawn()
            .unwrap(),
    );
    let path = fixture
        .home
        .join(".hboard/runner/intents/instance.builder.json");
    tokio::time::timeout(Duration::from_secs(8), async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    let body = std::fs::read_to_string(&path).unwrap();
    assert!(body.contains("\"state\":\"starting\""));
    let mut crashed = fixture.child.take().unwrap();
    crashed.kill().unwrap();
    assert!(!crashed.wait().unwrap().success());
    fixture.start();
    fixture.until("E-RUN-104").await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!fixture.home.join("requests").exists());
    assert!(!fixture.log().contains(" started"));
    assert!(fixture.command("stop").status().unwrap().success());
    fixture.finish().await;
}

#[cfg(unix)]
#[tokio::test]
async fn runner_counts_lost_session_without_signalling_foreign_pid() {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    struct Foreign(std::process::Child);
    impl Drop for Foreign {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let daemon = start_two_projects().await;
    let mut fixture = DriveFixture::new(&daemon, "opencode", 1);
    let runtime = fixture.home.join(".hboard/runner");
    let intents = runtime.join("intents");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&intents)
        .unwrap();
    let mut foreign = Foreign(
        std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap(),
    );
    let pid = foreign.0.id();
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let state = runtime.join("opencode.instance.alpha.builder.json");
    let intent = intents.join("instance.builder.json");
    let write = |path: &std::path::Path, value: &str| {
        std::fs::write(path, value).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    };
    write(
        &state,
        &serde_json::json!({"pid": pid, "port": 1, "started_at": at, "version": "1.19.6"})
            .to_string(),
    );
    write(&state.with_extension("identity"), "opencode");
    write(&intent, &serde_json::json!({
        "version": 1, "id": 42, "at": at, "state": "started", "session": "ses_fake",
        "server": [pid, 1], "counts": {"day": at / 86400, "starts": 1, "failures": 0, "retry_at": 0, "last_start": at}
    }).to_string());
    fixture.start();
    fixture.until("E-RUN-107").await;
    assert!(fixture.command("stop").status().unwrap().success());
    fixture.finish().await;
    assert!(foreign.0.try_wait().unwrap().is_none());
    assert!(!state.exists());
    let recovered: serde_json::Value =
        serde_json::from_slice(&std::fs::read(intent).unwrap()).unwrap();
    assert_eq!(
        recovered
            .pointer("/counts/failures")
            .and_then(serde_json::Value::as_u64),
        Some(1)
    );
    assert_eq!(
        recovered.get("outcome").and_then(serde_json::Value::as_str),
        Some("failed")
    );
    assert_eq!(
        recovered.get("reason").and_then(serde_json::Value::as_str),
        Some("lost_after_restart")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn runner_run_opencode_reoffers_unchanged_work_after_failed_start() {
    let daemon = start_two_projects().await;
    let mut fixture = DriveFixture::new(&daemon, "opencode", 2);
    fixture.install_opencode(&daemon);
    fixture.opencode_case(serde_json::json!({"first_version": "0.0.0"}));
    drive_work(&daemon);
    let earliest_start_day = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        / 86_400;
    fixture.start();
    let counts = |log: &str| {
        (
            log.matches("E-RUN-031").count(),
            log.matches(" started").count(),
            log.matches("ended done").count(),
        )
    };
    let observed = {
        let result = tokio::time::timeout(Duration::from_secs(45), async {
            loop {
                let observed = counts(&fixture.log());
                if observed.2 > 0 {
                    break observed;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await;
        result.unwrap_or_else(|_| {
            panic!(
                "timed out waiting for runner progress; (failed, started, done) = {:?}",
                counts(&fixture.log())
            )
        })
    };
    assert_eq!(observed, (1, 1, 1), "(failed, started, done)");
    let state: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            fixture
                .home
                .join(".hboard/runner/intents/instance.builder.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let count = |key| state.pointer(key).and_then(serde_json::Value::as_u64);
    let starts = count("/counts/starts");
    // The failed attempt may belong to the previous UTC quota window.
    let may_have_rolled_over = count("/counts/day").is_some_and(|day| day > earliest_start_day);
    assert!(
        starts == Some(2) || (may_have_rolled_over && starts == Some(1)),
        "daily cap includes the failed start; starts = {starts:?}, possible UTC rollover = {may_have_rolled_over}"
    );
    assert!(fixture.command("stop").status().unwrap().success());
    fixture.finish().await;
}

#[cfg(unix)]
#[tokio::test]
async fn runner_run_waiting_opencode_session_is_not_restarted_and_stops_cleanly() {
    let daemon = start_two_projects().await;
    let mut fixture = DriveFixture::new(&daemon, "opencode", 6);
    fixture.install_opencode(&daemon);
    fixture.opencode_case(serde_json::json!({"events": "question.asked"}));
    drive_work(&daemon);
    fixture.start();
    fixture.until(" started").await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        fixture.log().lines().count(),
        1,
        "human wait is not terminal"
    );
    assert!(fixture.command("stop").status().unwrap().success());
    fixture.finish().await;
    assert!(fixture.log().contains("stop requested"));
    let requests = std::fs::read_to_string(fixture.home.join("requests")).unwrap();
    assert_eq!(
        requests.matches("/session/ses_fake/prompt_async").count(),
        1
    );
    assert!(
        requests.contains("/session/ses_fake/abort"),
        "live session was not interrupted"
    );
}

#[tokio::test]
async fn runner_queue_wait_times_out_wakes_and_refuses_at_capacity() {
    let daemon = start_two_projects().await;
    let token = "hb-runner-fixture-wait";
    let store = daemon.stores.first().unwrap();
    store
        .create_agent(&agent("runner-fixture", "runner", token, "alpha"))
        .unwrap();
    store
        .set_agent_domains("runner-fixture", &["code".into()])
        .unwrap();
    let client = reqwest::Client::new();
    let url = format!("{}/v1/runner/queue?project=alpha&role=builder&team=implementation&domains=code&model_family=fixture", daemon.base);
    let narrowed = client
        .get(url.replace("domains=code", "domains=code,product"))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(narrowed.status(), reqwest::StatusCode::FORBIDDEN);
    assert_eq!(
        narrowed
            .json::<serde_json::Value>()
            .await
            .unwrap()
            .json_field("error")
            .json_field("code"),
        "domain_not_held"
    );
    let before: serde_json::Value = client
        .get(&url)
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let wait = format!(
        "{url}&wait=1&since={}",
        before.json_field("version").as_str().unwrap()
    );
    let start = tokio::time::Instant::now();
    let unchanged: serde_json::Value = client
        .get(&wait)
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(start.elapsed() >= std::time::Duration::from_secs(1));
    assert_eq!(before, unchanged);
    let full = daemon.state.runner_waits.try_acquire_many(32).unwrap();
    let refused = client.get(&wait).bearer_auth(token).send().await.unwrap();
    assert_eq!(refused.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        refused
            .json::<serde_json::Value>()
            .await
            .unwrap()
            .json_field("error")
            .json_field("code"),
        "runner_wait_limit"
    );
    drop(full);
    let wait = wait.replace("&wait=1", "&wait=30");
    let send = client.get(&wait).bearer_auth(token);
    let pending = tokio::spawn(async move { send.send().await.unwrap() });
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while daemon.state.runner_waits.available_permits() == 32 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    daemon
        .engines
        .first()
        .unwrap()
        .file_record(
            "task",
            "coding-task",
            "wake",
            "fixture",
            &[],
            "alpha#src",
            "wake-file",
        )
        .unwrap();
    daemon.state.work_wake.notify_waiters();
    let after: serde_json::Value = tokio::time::timeout(std::time::Duration::from_secs(2), pending)
        .await
        .unwrap()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(after.json_field("count"), 1);
    assert_ne!(before.json_field("version"), after.json_field("version"));
}

#[tokio::test]
async fn runner_queue_uses_join_family_resolution_and_rejects_revoked_tokens() {
    let daemon = start_two_projects().await;
    let token = "hb-runner-fixture-not-a-production-credential";
    let store = daemon.stores.first().unwrap();
    store
        .create_agent(&agent("runner-fixture", "runner", token, "alpha"))
        .unwrap();
    store
        .set_agent_domains("runner-fixture", &["code".into()])
        .unwrap();
    let client = reqwest::Client::new();
    let url = format!(
        "{}/v1/runner/queue?project=alpha&role=builder&team=main&domains=code",
        daemon.base
    );
    let missing = client.get(&url).bearer_auth(token).send().await.unwrap();
    assert_eq!(missing.status(), reqwest::StatusCode::BAD_REQUEST);
    assert_eq!(
        missing
            .json::<serde_json::Value>()
            .await
            .unwrap()
            .json_field("error")
            .json_field("code"),
        "unknown_model"
    );
    let url = format!("{url}&model_family=fixture");
    let accepted = client.get(&url).bearer_auth(token).send().await.unwrap();
    assert_eq!(accepted.status(), reqwest::StatusCode::OK);
    let body = accepted.text().await.unwrap();
    assert!(!body.contains(token));
    let value: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value.json_field("count"), 0);
    assert_eq!(value.as_object().unwrap().len(), 2);
    let version = value.json_field("version").as_str().unwrap();
    let request = client
        .get(format!("{url}&since={version}&wait=5"))
        .bearer_auth(token);
    let pending = tokio::spawn(async move { request.send().await.unwrap() });
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while daemon.state.runner_waits.available_permits() == 32 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let response = client
        .post(format!("{}/v1/owner/tokens/revoke", daemon.base))
        .header("Cookie", format!("hboard_ui={}", daemon.ui_secret))
        .json(&serde_json::json!({"machine": "laptop", "role": "runner", "project": "alpha"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let agent = store
        .list_agents_with_revoked()
        .unwrap()
        .into_iter()
        .find(|agent| agent.id == "runner-fixture")
        .unwrap();
    assert_eq!(agent.revoked_at, Some(daemon.state.clock.now_string()));
    let response = tokio::time::timeout(std::time::Duration::from_millis(750), pending)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
    assert!(!response.text().await.unwrap().contains(token));
}

async fn reported_runner(request: reqwest::RequestBuilder) -> serde_json::Value {
    request
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap()
        .json_field("roles")
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row.json_field("name") == "builder")
        .unwrap()
        .json_field("runner")
        .clone()
}

#[cfg(unix)]
#[tokio::test]
async fn opencode_runner_publishes_observed_server_status() {
    let daemon = start_two_projects().await;
    let mut fixture = DriveFixture::new(&daemon, "opencode", 1);
    fixture.install_opencode(&daemon);
    fixture.opencode_case(serde_json::json!({"events": "question.asked"}));
    let store = daemon.stores.first().unwrap();
    store
        .create_agent(&agent(
            "scope-agent",
            "builder",
            &fixture.mcp_token,
            "alpha",
        ))
        .unwrap();
    store
        .set_agent_domains("scope-agent", &["code".into()])
        .unwrap();
    let client = reqwest::Client::new();
    let wait_for = |state, version| {
        let request = client
            .get(format!("{}/v1/agents?project=alpha", daemon.base))
            .header("Cookie", format!("hboard_ui={}", daemon.ui_secret));
        async move {
            tokio::time::timeout(std::time::Duration::from_secs(8), async {
                loop {
                    let metadata = reported_runner(request.try_clone().unwrap()).await;
                    if metadata
                        .get("server_state")
                        .and_then(serde_json::Value::as_str)
                        == Some(state)
                    {
                        assert_eq!(
                            metadata.get("version").and_then(serde_json::Value::as_str),
                            version
                        );
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("missing server state {state}"));
        }
    };
    fixture.start();
    wait_for("down", None).await;
    drive_work(&daemon);
    wait_for("up", Some("1.19.6")).await;
    assert!(fixture.command("stop").status().unwrap().success());
    fixture.finish().await;
}

#[tokio::test]
async fn runner_metadata_is_scoped_and_advisory() {
    let daemon = start_two_projects().await;
    let token = "hb-runner-fixture-metadata";
    let store = daemon.stores.first().unwrap();
    store
        .create_agent(&agent("runner-fixture", "runner", token, "alpha"))
        .unwrap();
    store
        .set_agent_domains("runner-fixture", &["code".into()])
        .unwrap();
    let client = reqwest::Client::new();
    let directory = |project| {
        client
            .get(format!("{}/v1/agents?project={project}", daemon.base))
            .header("Cookie", format!("hboard_ui={}", daemon.ui_secret))
    };
    let poll = |adapter: &str, instance: &str| {
        client
            .get(format!(
        "{}/v1/runner/queue?project=alpha&role=builder&team=main&domains=code&model_family=fixture",
        daemon.base
    ))
            .bearer_auth(token)
            .header("x-hboard-runner-adapter", adapter)
            .header("x-hboard-runner-instance", instance)
            .header("x-hboard-runner-daily-starts", "2")
            .header("x-hboard-runner-cooldown-seconds", "300")
            .header("x-hboard-runner-consecutive-failures", "3")
    };
    assert!(reported_runner(directory("alpha")).await.is_null());
    let valid = || poll("fake", "fixture");
    let legacy = valid()
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    valid()
        .header("x-hboard-runner-role-token", "b-tok")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    valid()
        .header("x-hboard-runner-role-token", "a-tok")
        .header("x-hboard-runner-daily-tokens", "0")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert!(reported_runner(directory("alpha")).await.is_null());
    for (adapter, instance) in [("unknown", "fixture"), ("fake", "unexpected/instance")] {
        poll(adapter, instance)
            .header("x-hboard-runner-role-token", "a-tok")
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        assert!(reported_runner(directory("alpha")).await.is_null());
    }
    let accepted = valid()
        .header("x-hboard-runner-role-token", "a-tok")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert_eq!(accepted, legacy);
    let active = reported_runner(directory("alpha")).await;
    assert_eq!(active.json_field("mode"), "driven");
    assert_eq!(active.json_field("state"), "active");
    assert_eq!(active.json_field("adapter_instance"), "fixture");
    assert_eq!(active.json_field("limits").json_field("daily_starts"), 2);
    assert!(reported_runner(directory("beta")).await.is_null());
    valid()
        .header("x-hboard-runner-role-token", "a-tok")
        .header("x-hboard-runner-daily-starts", "0")
        .query(&[("wait", 60)])
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(reported_runner(directory("alpha")).await, active);
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    assert_eq!(
        reported_runner(directory("alpha"))
            .await
            .json_field("state"),
        "stopped"
    );
    check_opencode_declarations(|| directory("alpha"), poll, legacy).await;
}

async fn check_opencode_declarations(
    directory: impl Fn() -> reqwest::RequestBuilder,
    poll: impl Fn(&str, &str) -> reqwest::RequestBuilder,
    legacy: serde_json::Value,
) {
    for (adapter, state, version, expected_state, expected_version) in [
        ("opencode", "up", "1.19.6", Some("up"), Some("1.19.6")),
        ("opencode", "idle", "<script>", Some("idle"), None),
        ("opencode", "broken", "1.19.6", None, Some("1.19.6")),
        ("fake", "up", "1.19.6", None, None),
    ] {
        let response = poll(adapter, "fixture")
            .header("x-hboard-runner-role-token", "a-tok")
            .header("x-hboard-runner-server-state", state)
            .header("x-hboard-runner-version", version)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        assert_eq!(response, legacy, "declaration must not change the queue");
        let metadata = reported_runner(directory()).await;
        assert_eq!(
            metadata
                .get("server_state")
                .and_then(serde_json::Value::as_str),
            expected_state,
            "unexpected state for {adapter} declaration {state:?}"
        );
        assert_eq!(
            metadata.get("version").and_then(serde_json::Value::as_str),
            expected_version,
            "unexpected version for {adapter} declaration {version:?}"
        );
    }
    poll("opencode", "fixture")
        .header("x-hboard-runner-role-token", "a-tok")
        .header("x-hboard-runner-server-state", "down")
        .header("x-hboard-runner-server-state", "up")
        .header("x-hboard-runner-version", "1.19.6")
        .header("x-hboard-runner-version", "1.19.7")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let metadata = reported_runner(directory()).await;
    assert!(metadata.get("server_state").is_none(), "duplicate state");
    assert!(metadata.get("version").is_none(), "duplicate version");
}

async fn start_projects(three: bool) -> Daemon {
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let store_a = Arc::new(SqliteStore::in_memory().unwrap());
    let store_b = Arc::new(SqliteStore::in_memory().unwrap());
    // alpha's builder token; beta also has a token stamped alpha (shared db case).
    store_a
        .create_agent(&agent("a1", "builder", "a-tok", "alpha"))
        .unwrap();
    store_b
        .create_agent(&agent("b1", "builder", "b-tok", "beta"))
        .unwrap();
    store_b
        .create_agent(&agent("a-in-b", "builder", "a-tok", "alpha"))
        .unwrap();
    store_a.set_agent_domains("a1", &["code".into()]).unwrap();
    for id in ["b1", "a-in-b"] {
        store_b.set_agent_domains(id, &["code".into()]).unwrap();
    }
    let mut engines = vec![
        mk_engine(
            "alpha",
            std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store_a),
            std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        ),
        mk_engine(
            "beta",
            std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store_b),
            std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        ),
    ];
    if three {
        engines.push(mk_engine(
            "gamma",
            Arc::new(SqliteStore::in_memory().unwrap()),
            Arc::clone(&clock),
        ));
    }
    let ui_secret = "test-ui-secret".to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let listener = listener.into_std().unwrap();
    // Keep the same socket bound when the serving task drops its handle.
    let restart_listener = listener.try_clone().unwrap();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    let state = ApiState {
        engine: std::sync::Arc::<hboard_core::engine::Engine>::clone(
            engines.first().expect("in range"),
        ),
        engines: engines.clone(),
        clock,
        ui_secret: ui_secret.clone(),
        rate: std::sync::Mutex::new(std::collections::HashMap::new()),
        decide_seq: std::sync::atomic::AtomicU64::new(0),
        started_at: 1_700_000_000,
        last_sweep: std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0)),
        db_paths: std::collections::HashMap::new(),
        listen_all_interfaces: false,
        settings_paths: hboard::api::SettingsPaths::default(),
        own_addr: addr.to_string(), // H8: Origin/Host check target
        app: hboard::app::AppInfo::embedded(), // S1
        app_dir: None,              // S1
        public_url: None,           // S4
        login_attempts: hboard::api::server::LoginLimiter::default(), // S4
        devices: std::sync::Arc::new(
            hboard_sqlite::devices::DevicesDb::in_memory().unwrap(), // test code
        ), // S5
        active_devices: std::sync::Arc::new(
            std::sync::Mutex::new(std::collections::HashMap::new()),
        ), // S5
        device_idle_secs: 90 * 86_400, // S5
        daemon_config: hboard_core::config::DaemonConfig::default(),
        work_wake: hboard::work_wait::new_wake(),
        runner_waits: tokio::sync::Semaphore::new(32),
        runner_metadata: hboard::api::RunnerMetadata::default(),
        stopping: hboard::work_wait::new_stopping(),
    };
    let state = Arc::new(state);
    let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (shutdown, stop) = tokio::sync::oneshot::channel();
    let server = serve(listener, Arc::clone(&state), Arc::clone(&requests), stop);
    Daemon {
        base: format!("http://{addr}"),
        engines,
        stores: vec![store_a, store_b],
        ui_secret,
        state,
        requests,
        restart_listener: Some(restart_listener),
        shutdown,
        server,
    }
}

type RequestLog = Arc<std::sync::Mutex<Vec<(axum::http::Method, String)>>>;

fn serve(
    listener: tokio::net::TcpListener,
    state: Arc<ApiState>,
    requests: RequestLog,
    stop: tokio::sync::oneshot::Receiver<()>,
) -> tokio::task::JoinHandle<()> {
    let app = router(state).layer(axum::middleware::from_fn(
        move |request: axum::extract::Request, next: axum::middleware::Next| {
            requests
                .lock()
                .unwrap()
                .push((request.method().clone(), request.uri().path().into()));
            next.run(request)
        },
    ));
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .with_graceful_shutdown(async {
            let _ = stop.await;
        })
        .await
        .unwrap();
    })
}

async fn call(
    d: &Daemon,
    tool: &str,
    token: &str,
    project: Option<&str>,
    body: serde_json::Value,
) -> (reqwest::StatusCode, serde_json::Value) {
    let client = reqwest::Client::new();
    let mut req = client
        .post(format!("{}/v1/call/{}", d.base, tool))
        .bearer_auth(token)
        .header("Idempotency-Key", format!("k-{}", rand::random::<u64>()))
        .json(&body);
    if let Some(p) = project {
        req = req.header("X-HBoard-Project", p);
    }
    let resp = req.send().await.unwrap();
    let status = resp.status();
    let v = resp.json().await.unwrap();
    (status, v)
}

async fn join(d: &Daemon, token: &str, project: Option<&str>) -> serde_json::Value {
    let (_, v) = call(
        d,
        "join",
        token,
        project,
        serde_json::json!({"harness": "test", "model": "claude-sonnet", "team": "implementation", "role": "builder"}),
    )
    .await;
    v
}

#[tokio::test]
async fn project_required_without_header_when_several_projects() {
    let d = start_two_projects().await;
    let (status, v) = call(
        &d,
        "join",
        "a-tok",
        None,
        serde_json::json!({"harness": "t", "model": "claude-sonnet", "team": "implementation", "role": "builder"}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST);
    assert_eq!(v.json_field("error").json_field("code"), "project_required");
    // One project configured: no header needed (covered by the f1 tests via
    // ApiState::single); here an unknown name is refused.
    let (status, v) = call(
        &d,
        "join",
        "a-tok",
        Some("gamma"),
        serde_json::json!({"harness": "t", "model": "claude-sonnet", "team": "implementation", "role": "builder"}),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
    assert_eq!(v.json_field("error").json_field("code"), "unknown_project");
}

#[tokio::test]
async fn wrong_project_for_a_token_of_another_project() {
    let d = start_two_projects().await;
    // a-tok exists in beta's store but is stamped alpha.
    let v = join(&d, "a-tok", Some("beta")).await;
    assert_eq!(v.json_field("ok"), false);
    assert_eq!(v.json_field("error").json_field("code"), "wrong_project");
    // The same token against its own project works.
    let v = join(&d, "a-tok", Some("alpha")).await;
    assert_eq!(v.json_field("ok"), true);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "isolation of items, approvals, and events is one scenario"
)]
async fn two_projects_are_isolated() {
    let d = start_two_projects().await;
    // Same local record id in both projects.
    d.stores
        .first()
        .expect("in range")
        .create_record(&record("alpha", "alpha#1"))
        .unwrap();
    d.stores
        .get(1)
        .expect("in range")
        .create_record(&record("beta", "beta#1"))
        .unwrap();
    // An approval in alpha only.
    let a = join(&d, "a-tok", Some("alpha")).await;
    let sid = a
        .json_field("result")
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    d.engines
        .first()
        .expect("in range")
        .start_run("alpha#1", "coding-task", "sr-a")
        .unwrap();
    let step_id = d
        .engines
        .first()
        .expect("in range")
        .claim_next(&sid, Some("alpha#1"), "c-a")
        .unwrap()
        .json_field("step_id")
        .as_str()
        .unwrap()
        .to_string();
    d.engines
        .first()
        .expect("in range")
        .request_approval(&sid, &step_id, "approve alpha work", "ap-a")
        .unwrap();

    // list_items per project.
    let (_, va) = call(
        &d,
        "list_items",
        "a-tok",
        Some("alpha"),
        serde_json::json!({"session_id": sid}),
    )
    .await;
    let items_a = va.json_field("result").to_string();
    assert!(items_a.contains("alpha#1"), "alpha items: {items_a}");
    assert!(!items_a.contains("beta#1"), "alpha saw beta: {items_a}");
    let b = join(&d, "b-tok", Some("beta")).await;
    let sid_b = b
        .json_field("result")
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    let (_, vb) = call(
        &d,
        "list_items",
        "b-tok",
        Some("beta"),
        serde_json::json!({"session_id": sid_b}),
    )
    .await;
    let items_b = vb.json_field("result").to_string();
    assert!(items_b.contains("beta#1"));
    assert!(!items_b.contains("alpha#1"));

    // needs-you (approvals) per project.
    let client = reqwest::Client::new();
    let ra: serde_json::Value = client
        .get(format!("{}/v1/needs-you?project=alpha", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ra.json_field("approvals").as_array().unwrap().len(), 1);
    let rb: serde_json::Value = client
        .get(format!("{}/v1/needs-you?project=beta", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rb.json_field("approvals").as_array().unwrap().len(), 0);

    // Events per project.
    let ea: serde_json::Value = client
        .get(format!("{}/v1/events?project=alpha", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let eb: serde_json::Value = client
        .get(format!("{}/v1/events?project=beta", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_ne!(
        ea.json_field("events").as_array().map(Vec::len),
        Some(0),
        "alpha events"
    );
    // Every event in beta's view belongs to project beta (no alpha leakage).
    assert!(eb
        .json_field("events")
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e.json_field("project") == "beta"));
}

#[tokio::test]
async fn sweeper_runs_per_project() {
    let d = start_two_projects().await;
    // A leased step with an expired lease in each project.
    for (i, proj) in ["alpha", "beta"].iter().enumerate() {
        d.stores
            .get(i)
            .expect("project")
            .create_record(&record(proj, &format!("{proj}#1")))
            .unwrap();
        d.stores
            .get(i)
            .expect("project")
            .create_step(&Step {
                id: format!("{proj}#step"),
                run_id: format!("{proj}#run"),
                record_id: format!("{proj}#1"),
                flow_index: 0,
                name: "builder.implement".into(),
                role: "builder".into(),
                team: "implementation".into(),
                state: "leased".into(),
                attempt: 0,
                max_attempts: 3,
                lease_owner: Some(format!("sess-{proj}")),
                lease_expires_at: Some("2000-01-01T00:00:00Z".into()),
                last_activity_at: None,
                next_run_at: None,
                commit_sha: None,
                payload_json: None,
            })
            .unwrap();
    }
    // Sweep only alpha.
    d.engines.first().expect("in range").tick().unwrap();
    assert_eq!(
        d.stores
            .first()
            .expect("in range")
            .get_step("alpha#step")
            .unwrap()
            .state,
        "needs_check"
    );
    // beta untouched.
    assert_eq!(
        d.stores
            .get(1)
            .expect("in range")
            .get_step("beta#step")
            .unwrap()
            .state,
        "leased"
    );
}

#[tokio::test]
async fn named_identity_joins_each_assigned_role_and_revokes_everywhere() {
    let d = start_projects(true).await;
    let client = reqwest::Client::new();
    let create = || {
        client.post(format!("{}/v1/owner/tokens", d.base))
            .header("Cookie", format!("hboard_ui={}", d.ui_secret))
            .json(&serde_json::json!({"machine": "shared", "memberships": {"alpha": "builder", "beta": "reviewer"}}))
    };
    let created: serde_json::Value = create().send().await.unwrap().json().await.unwrap();
    let token = created
        .json_field("result")
        .json_field("token")
        .as_str()
        .unwrap();
    let duplicate: serde_json::Value = create().send().await.unwrap().json().await.unwrap();
    assert_eq!(duplicate.json_field("error").json_field("code"), "exists");

    let mut sessions = Vec::new();
    for (project, role) in [("alpha", "builder"), ("beta", "reviewer")] {
        let (_, joined) = call(
            &d,
            "join",
            token,
            Some(project),
            serde_json::json!({
                "harness": "test", "model": "claude-sonnet", "team": "implementation", "role": role
            }),
        )
        .await;
        assert_eq!(joined.json_field("ok"), true, "{joined}");
        assert_eq!(
            d.engines
                .iter()
                .find(|e| e.config.project == project)
                .unwrap()
                .authenticate(token)
                .unwrap()
                .role,
            role
        );
        sessions.push((
            project,
            joined.json_field("result").json_field("session_id").clone(),
        ));
    }
    let wrong = join(&d, token, Some("gamma")).await;
    assert_eq!(
        wrong.json_field("error").json_field("code"),
        "wrong_project"
    );

    let listing = client
        .get(format!("{}/v1/owner/tokens", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!listing.contains(token));
    assert!(!listing.contains(&hash_token(token)));

    let revoked: serde_json::Value = client
        .post(format!("{}/v1/owner/tokens/revoke", d.base))
        .header("Cookie", format!("hboard_ui={}", d.ui_secret))
        .json(&serde_json::json!({"machine": "shared", "role": "builder", "project": "alpha"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(revoked.json_field("ok"), true, "{revoked}");
    for (project, session) in sessions {
        let (_, refused) = call(
            &d,
            "list_items",
            token,
            Some(project),
            serde_json::json!({"session_id": session}),
        )
        .await;
        assert_eq!(refused.json_field("error").json_field("code"), "bad_token");
    }
}

#[test]
fn second_insert_failure_soft_revokes_the_first() {
    let store = SqliteStore::in_memory().unwrap();
    // Two entries pointing at one SQLite database force the second INSERT
    // to fail on its unique token hash, after the first INSERT succeeded.
    let stores: [(&str, &dyn Store); 2] = [("alpha", &store), ("beta", &store)];
    let memberships = [
        ("alpha".into(), "builder".into()),
        ("beta".into(), "reviewer".into()),
    ]
    .into();
    let result = hboard::tokens::create_identity(
        &stores,
        "duplicate-db",
        &memberships,
        "2023-11-14T22:13:20Z",
    );
    assert_eq!(result.unwrap_err().code(), "store");
    let rows = store.list_agents_with_revoked().unwrap();
    assert_eq!(rows.len(), 1);
    let agent = rows.first().unwrap();
    assert!(agent.revoked_at.is_some());
    assert!(store
        .get_agent_by_token_hash(&agent.token_hash)
        .unwrap()
        .is_none());
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one enrollment sequence checks both harnesses and project counts"
)]
async fn enroll_writes_golden_project_configs_and_one_credential_per_harness() {
    let daemon = start_projects(true).await;
    let home = std::env::temp_dir().join(format!("hboard-pl51-{}", rand::random::<u64>()));
    let config = home.join(".hboard");
    std::fs::create_dir_all(&config).unwrap();
    hboard::first_run::write_private_file(&config.join("ui-secret"), daemon.ui_secret.as_bytes())
        .unwrap();
    let codex_home = home.join("codex");
    let enroll = |harness: &str, machine: &str, projects: &[&str]| {
        tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .args([
                "enroll",
                "builder",
                "--machine",
                machine,
                "--harness",
                harness,
                "--dir",
            ])
            .arg(home.join(machine))
            .arg("--json")
            .args(projects.iter().flat_map(|project| ["--project", *project]))
            .current_dir(repo_root())
            .env("HOME", &home)
            .env("CODEX_HOME", &codex_home)
            .env("HBOARD_URL", &daemon.base)
            .output()
    };
    for (harness, path, golden) in [
        (
            "claude-code",
            ".mcp.json",
            include_str!("golden/enroll-multi.mcp.json"),
        ),
        (
            "codex",
            "builder.toml",
            include_str!("golden/enroll-multi.toml"),
        ),
    ] {
        let output = enroll(harness, harness, &["alpha", "beta"]).await.unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            result.json_field("projects"),
            &serde_json::json!(["alpha", "beta"])
        );
        assert!(result.get("token").is_none());
        let env = std::fs::read_to_string(result.json_field("env_file").as_str().unwrap()).unwrap();
        let token = env
            .lines()
            .find_map(|line| line.strip_prefix("HBOARD_TOKEN="))
            .unwrap();
        let generated = std::fs::read_to_string(home.join(harness).join(path)).unwrap();
        assert!(
            !generated.contains(token),
            "harness configuration contains a credential"
        );
        assert_eq!(generated, golden);
        for project in ["alpha", "beta"] {
            assert_eq!(
                join(&daemon, token, Some(project)).await.json_field("ok"),
                true
            );
        }
        let refused = join(&daemon, token, Some("gamma")).await;
        assert_eq!(
            refused.json_field("error").json_field("code"),
            "wrong_project"
        );
    }
    assert_eq!(
        std::fs::read_to_string(codex_home.join("hboard-builder.config.toml")).unwrap(),
        include_str!("golden/enroll-multi.toml"),
    );
    let output = enroll("claude-code", "legacy", &["alpha"]).await.unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(home.join("legacy/.mcp.json")).unwrap(),
        include_str!("golden/enroll-single.mcp.json"),
    );
    let output = enroll("codex", "legacy-codex", &["alpha"]).await.unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(home.join("legacy-codex/builder.toml")).unwrap(),
        format!("{}\n", include_str!("golden/builder.toml").trim_end()),
    );
    for (path, golden) in [
        (
            home.join("legacy/builder.settings.json"),
            include_str!("golden/enroll-single.settings.json"),
        ),
        (
            home.join("claude-code/builder.settings.json"),
            include_str!("golden/enroll-multi.settings.json"),
        ),
        (
            codex_home.join("hooks.json"),
            include_str!("golden/enroll-codex.hooks.json"),
        ),
    ] {
        let contents = std::fs::read_to_string(path).unwrap();
        assert_eq!(contents, golden);
        assert!(!contents.contains("hb-builder-"));
    }
    let codex_hooks = codex_home.join("hooks.json");
    let mut edited: serde_json::Value =
        serde_json::from_str(include_str!("golden/enroll-codex.hooks.json")).unwrap();
    let manual = serde_json::json!({"hooks":[{"type":"command","command":"echo hand-written"}]});
    edited
        .pointer_mut("/hooks/Stop")
        .unwrap()
        .as_array_mut()
        .unwrap()
        .insert(0, manual);
    let edited = serde_json::to_string_pretty(&edited).unwrap();
    std::fs::write(&codex_hooks, &edited).unwrap();
    let output = enroll("codex", "third-codex", &["alpha", "beta"])
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read_to_string(codex_hooks).unwrap(), edited);
    std::fs::remove_dir_all(home).unwrap();
}
