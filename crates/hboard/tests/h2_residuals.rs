//! H2 residuals: a workflow file already on disk stays playable, and a template idempotency key does not cross requests.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Daemon {
    child: Child,
    root: PathBuf,
    base: String,
    secret: String,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn workdir(root: &Path) -> PathBuf {
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    work
}

fn scratch(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("hboard-l9a-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

fn write_daemon(root: &Path, projects: &str) {
    fs::create_dir_all(root.join(".hboard")).unwrap();
    fs::write(
        root.join(".hboard/daemon.yaml"),
        format!("listen: 127.0.0.1:0\nprojects:\n{projects}"),
    )
    .unwrap();
}

fn project_yaml(name: &str, repo: &Path, db: &Path, config_dir: Option<&str>) -> String {
    let config = config_dir.map_or_default(|dir| format!("    config_dir: {dir}\n"));
    format!(
        "  - name: {name}\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n{config}",
        repo.display(),
        db.display()
    )
}

fn spawn(root: PathBuf) -> Daemon {
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &root)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env("RUST_LOG", "off")
        .current_dir(workdir(&root))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let listen = line
        .trim()
        .strip_prefix("listening on ")
        .unwrap_or_else(|| {
            let mut err = String::new();
            let _ = std::io::Read::read_to_string(child.stderr.as_mut().unwrap(), &mut err);
            panic!("daemon said {line:?}; stderr {err}");
        });
    if let Some(mut err) = child.stderr.take() {
        std::thread::spawn(move || {
            let mut ignored = Vec::new();
            let _ = std::io::Read::read_to_end(&mut err, &mut ignored);
        });
    }
    let base = format!("http://{listen}");
    let secret = fs::read_to_string(root.join(".hboard/ui-secret"))
        .unwrap()
        .trim()
        .to_owned();
    Daemon {
        child,
        root,
        base,
        secret,
    }
}

fn client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap()
}

fn owner(
    daemon: &Daemon,
    method: reqwest::Method,
    path: &str,
) -> reqwest::blocking::RequestBuilder {
    client()
        .request(method, format!("{}{path}", daemon.base))
        .header("Cookie", format!("hboard_ui={}", daemon.secret))
        .header("Origin", &daemon.base)
}

fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    value.get(key).unwrap_or(&Value::Null)
}

fn code(body: &Value) -> String {
    field(field(body, "error"), "code")
        .as_str()
        .unwrap_or("")
        .to_owned()
}

fn not_playable_ids(plan: &Value) -> Vec<(String, Vec<String>)> {
    field(plan, "workflows_not_playable")
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let missing = field(item, "missing")
                .as_array()
                .unwrap()
                .iter()
                .map(|name| name.as_str().unwrap().to_owned())
                .collect();
            (field(item, "id").as_str().unwrap().to_owned(), missing)
        })
        .collect()
}

#[test]
fn h2_existing_workflow_file_stays_playable() {
    let root = scratch("h2-missing");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    write_daemon(
        &root,
        &project_yaml("alpha", &repo, &root.join(".hboard/alpha.db"), None),
    );
    let daemon = spawn(root);
    let activated = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "activate-code")
    .json(&json!({"roles": "all", "params": {"check": "cargo test"}}))
    .send()
    .unwrap();
    assert_eq!(activated.status(), 200, "{}", activated.text().unwrap());
    let listed = owner(
        &daemon,
        reqwest::Method::GET,
        "/v1/domain-templates?project=alpha",
    )
    .send()
    .unwrap();
    let listed: Value = listed.json().unwrap();
    assert!(field(&listed, "workflows_not_playable").is_null());
    let code = field(&listed, "templates")
        .as_array()
        .unwrap()
        .iter()
        .find(|item| field(item, "id").as_str() == Some("code"))
        .unwrap();
    assert_eq!(field(code, "activated"), true);
    let preview = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/security/preview?project=alpha",
    )
    .json(&json!({"roles": ["reviewer"], "params": {"check": "cargo test"}}))
    .send()
    .unwrap();
    assert_eq!(preview.status(), 200, "{}", preview.text().unwrap());
    let preview: Value = preview.json().unwrap();
    let plan = field(&preview, "plan");
    let playable = field(plan, "workflows_playable");
    assert!(
        playable
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str() == Some("coding-task")),
        "{plan}"
    );
    let blocked = not_playable_ids(plan);
    assert!(
        blocked.iter().all(|(id, _)| id != "coding-task"),
        "coding-task was listed not playable: {blocked:?}"
    );
    assert!(
        blocked.iter().any(|(id, missing)| {
            id == "roadmap-change"
                && (missing.as_slice() == ["roadmapper", "challenger"]
                    || missing.as_slice() == ["challenger", "roadmapper"])
        }),
        "{blocked:?}"
    );
    let domains = fs::read_to_string(repo.join(".hboard/domains.yaml")).unwrap();
    assert!(!domains.contains("name: security") && !domains.contains("security:"));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "each idempotency crossing is one assertion in this audit"
)]
fn h2_template_idempotency_stays_on_one_request() {
    let root = scratch("h2-idem");
    let alpha = root.join("alpha");
    let beta = root.join("beta");
    fs::create_dir_all(&alpha).unwrap();
    fs::create_dir_all(&beta).unwrap();
    write_daemon(
        &root,
        &format!(
            "{}{}",
            project_yaml("alpha", &alpha, &root.join(".hboard/alpha.db"), None),
            project_yaml("beta", &beta, &root.join(".hboard/beta.db"), None)
        ),
    );
    let daemon = spawn(root);
    let body = json!({"roles": "all", "params": {"check": "cargo test"}});
    let post = |path: &str, key: &str, payload: &Value| {
        let response = owner(&daemon, reqwest::Method::POST, path)
            .header("Idempotency-Key", key)
            .json(payload)
            .send()
            .unwrap();
        let status = response.status().as_u16();
        let json: Value = response.json().unwrap();
        (status, json)
    };
    let (status, _) = post(
        "/v1/domain-templates/code/preview?project=alpha",
        "shared",
        &body,
    );
    assert_eq!(status, 200);
    let (status, first) = post(
        "/v1/domain-templates/code/activate?project=alpha",
        "shared",
        &body,
    );
    assert_eq!(status, 200, "{first}");
    let (status, replay) = post(
        "/v1/domain-templates/code/activate?project=alpha",
        "shared",
        &body,
    );
    assert_eq!(status, 200);
    assert_eq!(replay, first);
    let (status, clash) = post(
        "/v1/domain-templates/code/deactivate?project=alpha",
        "shared",
        &json!({}),
    );
    assert_eq!(status, 409, "{clash}");
    assert_eq!(code(&clash), "idempotency_conflict");
    assert!(fs::read_to_string(alpha.join(".hboard/domains.yaml"))
        .unwrap()
        .contains("code"));
    let (status, other) = post(
        "/v1/domain-templates/security/activate?project=alpha",
        "shared",
        &body,
    );
    assert_eq!(status, 409, "{other}");
    assert_eq!(code(&other), "idempotency_conflict");
    assert!(!fs::read_to_string(alpha.join(".hboard/domains.yaml"))
        .unwrap()
        .contains("security:"));
    let (status, project) = post(
        "/v1/domain-templates/code/activate?project=beta",
        "shared",
        &body,
    );
    assert_eq!(status, 409, "{project}");
    assert_eq!(code(&project), "idempotency_conflict");
    assert!(!beta.join(".hboard/domains.yaml").exists());
    let (status, roles) = post(
        "/v1/domain-templates/ops/activate?project=alpha",
        "roles",
        &json!({"roles": "all", "params": {}}),
    );
    assert_eq!(status, 200, "{roles}");
    let (status, changed) = post(
        "/v1/domain-templates/ops/activate?project=alpha",
        "roles",
        &json!({"roles": "none", "params": {}}),
    );
    assert_eq!(status, 409, "{changed}");
    assert_eq!(code(&changed), "idempotency_conflict");
    let (status, failed) = post(
        "/v1/domain-templates/security/activate?project=alpha",
        "repair",
        &json!({"roles": "all", "params": {}}),
    );
    assert_eq!(status, 422, "{failed}");
    assert_eq!(code(&failed), "missing_parameter");
    assert!(!fs::read_to_string(alpha.join(".hboard/domains.yaml"))
        .unwrap()
        .contains("security:"));
    let (status, repaired) = post(
        "/v1/domain-templates/security/activate?project=alpha",
        "repair",
        &body,
    );
    assert_eq!(status, 200, "{repaired}");
    assert!(fs::read_to_string(alpha.join(".hboard/domains.yaml"))
        .unwrap()
        .contains("security:"));
    let key_128 = "k".repeat(128);
    let (status, exact) = post(
        "/v1/domain-templates/growth/activate?project=alpha",
        &key_128,
        &json!({"roles": "all", "params": {}}),
    );
    assert_eq!(status, 200, "{exact}");
    let (status, over) = post(
        "/v1/domain-templates/growth/deactivate?project=alpha",
        &"k".repeat(129),
        &json!({}),
    );
    assert_eq!(status, 400, "{over}");
    assert_eq!(code(&over), "bad_idempotency_key");
    assert!(fs::read_to_string(alpha.join(".hboard/domains.yaml"))
        .unwrap()
        .contains("growth"));
    let (status, empty) = post(
        "/v1/domain-templates/growth/deactivate?project=alpha",
        "",
        &json!({}),
    );
    assert_eq!(status, 400, "{empty}");
    assert_eq!(code(&empty), "bad_idempotency_key");
}
