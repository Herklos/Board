//! Domain-template HTTP routes.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::RealClock;
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::Agent;
use hboard_core::store::Store;
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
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

fn catalogue_matches_disk(listed: &Value) {
    let templates_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates");
    let mut on_disk = BTreeSet::new();
    for entry in fs::read_dir(&templates_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.path().join("template.yaml").is_file() {
            on_disk.insert(entry.file_name().to_string_lossy().into_owned());
        }
    }
    let listed = listed.as_array().unwrap();
    for item in listed {
        let id = field(item, "id").as_str().unwrap();
        assert_ne!(field(item, "title").as_str().unwrap_or(""), "", "{id}");
        assert!(on_disk.contains(id), "{id}");
        let mut workflows = BTreeSet::new();
        let folder = templates_dir.join(id).join("workflows");
        if folder.is_dir() {
            for workflow in fs::read_dir(folder).unwrap() {
                let workflow = workflow.unwrap();
                if workflow.path().extension().is_some_and(|ext| ext == "yaml") {
                    workflows.insert(
                        workflow
                            .path()
                            .file_stem()
                            .unwrap()
                            .to_string_lossy()
                            .into_owned(),
                    );
                }
            }
        }
        let returned: BTreeSet<_> = field(item, "workflows")
            .as_array()
            .unwrap()
            .iter()
            .map(|workflow| field(workflow, "id").as_str().unwrap().to_owned())
            .collect();
        assert_eq!(returned, workflows, "{id}");
    }
    assert_eq!(listed.len(), on_disk.len(), "{on_disk:?}");
}

fn code(body: &Value) -> String {
    field(field(body, "error"), "code")
        .as_str()
        .unwrap_or("")
        .to_owned()
}

fn tree(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let meta = fs::symlink_metadata(&path).unwrap();
        if meta.file_type().is_symlink() {
            out.push((
                rel,
                format!("link:{}", fs::read_link(&path).unwrap().display()),
            ));
        } else if meta.is_dir() {
            out.push((rel, "dir".into()));
            walk(root, &path, out);
        } else {
            out.push((
                rel,
                format!(
                    "file:{}",
                    hex::encode(Sha256::digest(fs::read(&path).unwrap()))
                ),
            ));
        }
    }
}

#[test]
fn list_preview_and_unknown_project() {
    let root = scratch("list");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    fs::write(repo.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    write_daemon(
        &root,
        &project_yaml("alpha", &repo, &root.join(".hboard/alpha.db"), None),
    );
    let daemon = spawn(root);
    let listed = owner(
        &daemon,
        reqwest::Method::GET,
        "/v1/domain-templates?project=alpha",
    )
    .send()
    .unwrap();
    assert_eq!(listed.status(), 200);
    let body: Value = listed.json().unwrap();
    let template = field(&body, "templates")
        .as_array()
        .unwrap()
        .iter()
        .find(|item| field(item, "id") == "code")
        .unwrap();
    assert_eq!(field(template, "title"), "Code");
    catalogue_matches_disk(field(&body, "templates"));
    assert_eq!(field(template, "activated"), false);
    let suggested = field(template, "parameters")
        .as_array()
        .and_then(|items| items.first())
        .map(|item| field(item, "suggested"));
    assert_eq!(suggested, Some(&Value::String("cargo test".into())));
    let playable = field(template, "workflows")
        .as_array()
        .and_then(|items| items.first())
        .and_then(|item| field(item, "playable_with").as_array());
    assert!(playable.is_some_and(|roles| roles.iter().any(|role| role == "builder")));

    let omitted = owner(&daemon, reqwest::Method::GET, "/v1/domain-templates")
        .send()
        .unwrap();
    assert_eq!(omitted.status(), 404);
    assert_eq!(code(&omitted.json().unwrap()), "unknown_project");

    let missing = owner(
        &daemon,
        reqwest::Method::GET,
        "/v1/domain-templates?project=nope",
    )
    .send()
    .unwrap();
    assert_eq!(missing.status(), 404);
    assert_eq!(code(&missing.json().unwrap()), "unknown_project");

    let before = tree(&repo);
    let preview = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/preview?project=alpha",
    )
    .json(&json!({"roles": "all", "params": {"check": "cargo test"}}))
    .send()
    .unwrap();
    assert_eq!(preview.status(), 200, "{}", preview.text().unwrap());
    let plan: Value = preview.json().unwrap();
    assert_eq!(field(&plan, "ok"), true);
    assert!(field(field(&plan, "plan"), "roles_added")
        .as_array()
        .unwrap()
        .iter()
        .any(|role| role == "builder"));
    assert_eq!(tree(&repo), before);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the refusal table is one contract point and stays in one test"
)]
fn refusals_idempotency_and_errors() {
    let root = scratch("auth");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    write_daemon(
        &root,
        &project_yaml("alpha", &repo, &root.join(".hboard/alpha.db"), None),
    );
    let daemon = spawn(root);
    let url = format!(
        "{}/v1/domain-templates/code/activate?project=alpha",
        daemon.base
    );
    let body = json!({"roles": "all", "params": {"check": "cargo test"}});
    let anon = client()
        .post(&url)
        .header("Origin", &daemon.base)
        .header("Idempotency-Key", "anon")
        .json(&body)
        .send()
        .unwrap();
    assert_eq!(anon.status(), 403);
    assert_eq!(code(&anon.json().unwrap()), "local_owner_required");
    let store = SqliteStore::open(daemon.root.join(".hboard/alpha.db").to_str().unwrap()).unwrap();
    store
        .create_agent(&Agent {
            id: "builder-enrolled".into(),
            role: "builder".into(),
            machine: "fixture".into(),
            token_hash: hex::encode(Sha256::digest("enrolled-role-token")),
            last_seen_at: None,
            project: String::new(),
            created_at: None,
            revoked_at: None,
            memberships: None,
        })
        .unwrap();
    let role = client()
        .post(&url)
        .header("Authorization", "Bearer enrolled-role-token")
        .header("Origin", &daemon.base)
        .header("Idempotency-Key", "role-key")
        .json(&body)
        .send()
        .unwrap();
    assert_eq!(role.status(), 403);
    assert_eq!(code(&role.json().unwrap()), "wrong_credential");
    for path in [
        "/v1/domain-templates/code/preview?project=alpha",
        "/v1/domain-templates/code/deactivate?project=alpha",
    ] {
        let refused = client()
            .post(format!("{}{path}", daemon.base))
            .header("Authorization", "Bearer enrolled-role-token")
            .header("Origin", &daemon.base)
            .header("Idempotency-Key", path)
            .json(&body)
            .send()
            .unwrap();
        assert_eq!(refused.status(), 403, "{path}");
        assert_eq!(code(&refused.json().unwrap()), "wrong_credential");
    }

    let codes = owner(&daemon, reqwest::Method::POST, "/v1/owner/pair-codes")
        .json(&json!({"label": "phone"}))
        .send()
        .unwrap();
    assert_eq!(codes.status(), 200, "{}", codes.text().unwrap());
    let pair: Value = codes.json().unwrap();
    let paired = client()
        .post(format!("{}/pair", daemon.base))
        .header("Origin", &daemon.base)
        .json(&json!({"code": field(&pair, "code")}))
        .send()
        .unwrap();
    assert_eq!(paired.status(), 200);
    let paired: Value = paired.json().unwrap();
    let token = field(&paired, "token").as_str().unwrap().to_owned();
    let device = client()
        .post(&url)
        .header("Authorization", format!("Bearer {token}"))
        .header("Origin", &daemon.base)
        .header("Idempotency-Key", "device-key")
        .json(&body)
        .send()
        .unwrap();
    assert_eq!(device.status(), 403);
    assert_eq!(code(&device.json().unwrap()), "local_owner_required");
    for path in [
        "/v1/domain-templates/code/preview?project=alpha",
        "/v1/domain-templates/code/deactivate?project=alpha",
    ] {
        let refused = client()
            .post(format!("{}{path}", daemon.base))
            .header("Authorization", format!("Bearer {token}"))
            .header("Origin", &daemon.base)
            .header("Idempotency-Key", path)
            .json(&body)
            .send()
            .unwrap();
        assert_eq!(refused.status(), 403, "{path}");
        assert_eq!(code(&refused.json().unwrap()), "local_owner_required");
    }
    let garbage = client()
        .post(format!(
            "{}/v1/domain-templates/code/deactivate?project=alpha",
            daemon.base
        ))
        .header("Cookie", format!("hboard_ui={}", daemon.secret))
        .header("Origin", &daemon.base)
        .header("Idempotency-Key", "not-json")
        .body("not-json")
        .send()
        .unwrap();
    assert_eq!(garbage.status(), 400);
    assert_eq!(code(&garbage.json().unwrap()), "invalid_json");

    let foreign = client()
        .post(format!(
            "{}/v1/domain-templates/code/activate?project=alpha",
            daemon.base
        ))
        .header("Cookie", format!("hboard_ui={}", daemon.secret))
        .header("Origin", "http://evil.example")
        .header("Idempotency-Key", "foreign")
        .json(&body)
        .send()
        .unwrap();
    assert_eq!(foreign.status(), 403);
    assert_eq!(code(&foreign.json().unwrap()), "foreign_origin");

    let missing_key = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .json(&body)
    .send()
    .unwrap();
    assert_eq!(missing_key.status(), 400);
    assert_eq!(code(&missing_key.json().unwrap()), "bad_idempotency_key");
    let blank_key = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "   ")
    .json(&body)
    .send()
    .unwrap();
    assert_eq!(blank_key.status(), 400);
    assert_eq!(code(&blank_key.json().unwrap()), "bad_idempotency_key");

    let missing_param = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "missing-param")
    .json(&json!({"roles": "all", "params": {}}))
    .send()
    .unwrap();
    assert_eq!(missing_param.status(), 422);
    assert_eq!(code(&missing_param.json().unwrap()), "missing_parameter");
    assert!(!repo.join(".hboard/domains.yaml").exists());
    assert!(!daemon.root.join(".hboard/settings.db").exists());

    let unknown_role = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/preview?project=alpha",
    )
    .json(&json!({"roles": ["no-such-role"], "params": {"check": "cargo test"}}))
    .send()
    .unwrap();
    assert_eq!(unknown_role.status(), 422);
    assert_eq!(code(&unknown_role.json().unwrap()), "unknown_role");

    let unplayable = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/preview?project=alpha",
    )
    .json(&json!({"roles": ["reviewer"], "params": {"check": "cargo test"}}))
    .send()
    .unwrap();
    assert_eq!(unplayable.status(), 422);
    assert_eq!(code(&unplayable.json().unwrap()), "no_playable_workflow");

    let unknown_template = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/nope/preview?project=alpha",
    )
    .json(&json!({"roles": "none", "params": {}}))
    .send()
    .unwrap();
    assert_eq!(unknown_template.status(), 422);
    assert_eq!(code(&unknown_template.json().unwrap()), "unknown_template");

    let first = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "same")
    .json(&body)
    .send()
    .unwrap();
    assert_eq!(first.status(), 200, "{}", first.text().unwrap());
    let saved: Value = first.json().unwrap();
    assert_eq!(field(&saved, "restart_required"), true);
    let replay = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "same")
    .json(&body)
    .send()
    .unwrap();
    assert_eq!(replay.status(), 200);
    assert_eq!(replay.json::<Value>().unwrap(), saved);
    let clash = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "same")
    .json(&json!({"roles": "none", "params": {"check": "cargo test"}}))
    .send()
    .unwrap();
    assert_eq!(clash.status(), 409);
    assert_eq!(code(&clash.json().unwrap()), "idempotency_conflict");
}

#[test]
fn merge_isolation_symlink_and_relative_config() {
    let root = scratch("merge");
    let alpha = root.join("alpha");
    let beta = root.join("beta");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hboard");
    copy_dir(&example, &alpha.join(".hboard"));
    fs::create_dir_all(&beta).unwrap();
    let rel = "relboard";
    fs::create_dir_all(beta.join(rel)).unwrap();
    fs::write(beta.join(rel).join("roles-target.yaml"), "roles: {}\n").unwrap();
    std::os::unix::fs::symlink("roles-target.yaml", beta.join(rel).join("roles.yaml")).unwrap();
    write_daemon(
        &root,
        &format!(
            "{}{}",
            project_yaml("alpha", &alpha, &root.join(".hboard/alpha.db"), None),
            project_yaml("beta", &beta, &root.join(".hboard/beta.db"), Some(rel))
        ),
    );
    let daemon = spawn(root);
    let beta_before = tree(&beta);
    let merged = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "merge")
    .json(&json!({"roles": "all", "params": {"check": "cargo test"}}))
    .send()
    .unwrap();
    assert_eq!(merged.status(), 200, "{}", merged.text().unwrap());
    let merged: Value = merged.json().unwrap();
    let kept = field(field(&merged, "result"), "roles_kept")
        .as_array()
        .map_or(0, Vec::len);
    let conflicts = field(field(&merged, "result"), "conflicts")
        .as_array()
        .map_or(0, Vec::len);
    assert!(kept + conflicts > 0);
    assert_eq!(tree(&beta), beta_before);
    assert!(!beta.join(".hboard").exists());

    let broken = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=beta",
    )
    .header("Idempotency-Key", "symlink-fail")
    .json(&json!({"roles": "all", "params": {"check": "cargo test"}}))
    .send()
    .unwrap();
    assert_eq!(broken.status(), 422);
    assert_eq!(code(&broken.json().unwrap()), "template_failed");
    assert!(beta
        .join(rel)
        .join("roles.yaml")
        .symlink_metadata()
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(tree(&beta), beta_before);
    fs::remove_file(beta.join(rel).join("roles.yaml")).unwrap();
    fs::write(beta.join(rel).join("roles.yaml"), "roles: {}\n").unwrap();

    let relative = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=beta",
    )
    .header("Idempotency-Key", "relative")
    .json(&json!({"roles": "all", "params": {"check": "true"}}))
    .send()
    .unwrap();
    let status = relative.status();
    let text = relative.text().unwrap();
    assert_eq!(status, 200, "{text}");
    let body: Value = serde_json::from_str(&text).unwrap();
    for path in field(field(&body, "result"), "written").as_array().unwrap() {
        let rel_path = path.as_str().unwrap();
        assert!(rel_path.starts_with("relboard/"), "{rel_path}");
        assert!(!rel_path.starts_with('/'));
    }
    assert!(beta.join(rel).join("domains.yaml").is_file());
    assert!(!beta.join(".hboard").exists());
}

#[test]
fn domain_in_use_then_closed() {
    let root = scratch("open");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let db = root.join(".hboard/board.db");
    write_daemon(&root, &project_yaml("alpha", &repo, &db, None));
    let daemon = spawn(root);
    let activated = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "open-activate")
    .json(&json!({"roles": "all", "params": {"check": "cargo test"}}))
    .send()
    .unwrap();
    assert_eq!(activated.status(), 200, "{}", activated.text().unwrap());
    let store = Arc::new(SqliteStore::open(db.to_str().unwrap()).unwrap());
    let shared = Arc::clone(&store);
    let shared: Arc<dyn Store> = shared;
    let engine = Engine::new(
        shared,
        Arc::new(RealClock),
        EngineConfig {
            board: BoardConfig::load(&repo.join(".hboard")).unwrap(),
            project: "alpha".into(),
            ..EngineConfig::default()
        },
    );
    let mut record_ids = Vec::new();
    for index in 0..21 {
        let filed = engine
            .file_record(
                "task",
                "coding-task",
                "Open",
                "stays open",
                &[],
                "alpha#src",
                &format!("l9a-open-{index}"),
            )
            .unwrap();
        let record_id = filed.json_field("record_id").as_str().unwrap().to_owned();
        store
            .replace_record_domains(&record_id, &["code".into()])
            .unwrap();
        record_ids.push(record_id);
    }
    let blocked = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/deactivate?project=alpha",
    )
    .header("Idempotency-Key", "blocked")
    .json(&json!({}))
    .send()
    .unwrap();
    let blocked_status = blocked.status();
    let blocked: Value = blocked.json().unwrap();
    assert_eq!(blocked_status, 409, "{blocked}");
    assert_eq!(field(field(&blocked, "error"), "code"), "domain_in_use");
    let shown = field(field(&blocked, "error"), "open_records")
        .as_array()
        .unwrap();
    assert_eq!(shown.len(), 20, "at most 20 ids are listed");
    assert_eq!(field(field(&blocked, "error"), "count"), 21);
    assert!(repo.join(".hboard/domains.yaml").is_file());
    for record_id in &record_ids {
        let mut record = store.get_record(record_id).unwrap();
        record.status = "done".into();
        store.update_record(&record).unwrap();
    }
    let cleared = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/deactivate?project=alpha",
    )
    .header("Idempotency-Key", "cleared")
    .json(&json!({}))
    .send()
    .unwrap();
    assert_eq!(cleared.status(), 200, "{}", cleared.text().unwrap());
    let cleared: Value = cleared.json().unwrap();
    assert_eq!(field(&cleared, "restart_required"), true);
}

#[test]
fn deactivation_lists_deleted_paths_and_keeps_the_other_domain() {
    let root = scratch("kept");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    write_daemon(
        &root,
        &project_yaml("alpha", &repo, &root.join(".hboard/alpha.db"), None),
    );
    let daemon = spawn(root);
    for (template, key) in [("code", "kept-code"), ("product", "kept-product")] {
        let activated = owner(
            &daemon,
            reqwest::Method::POST,
            &format!("/v1/domain-templates/{template}/activate?project=alpha"),
        )
        .header("Idempotency-Key", key)
        .json(&json!({"roles": "all", "params": {"check": "cargo test"}}))
        .send()
        .unwrap();
        assert_eq!(activated.status(), 200, "{}", activated.text().unwrap());
    }
    let product_workflow = repo.join(".hboard/workflows/product-change.yaml");
    assert!(product_workflow.is_file());
    let reply = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/deactivate?project=alpha",
    )
    .header("Idempotency-Key", "kept-off")
    .json(&json!({}))
    .send()
    .unwrap();
    let reply_status = reply.status();
    let body: Value = reply.json().unwrap();
    assert_eq!(reply_status, 200, "{body}");
    assert!(field(&body, "restart_command").is_null());
    let removed = field(&body, "removed").as_array().unwrap();
    let kept = field(&body, "kept").as_array().unwrap();
    assert!(removed
        .iter()
        .all(|path| path.as_str() != Some(".hboard/domains.yaml")));
    for path in removed {
        let rel = path.as_str().unwrap();
        assert!(!rel.starts_with('/'), "{rel}");
        assert!(!rel.contains(".."), "{rel}");
        assert!(!repo.join(rel).exists(), "removed path still exists: {rel}");
    }
    assert!(kept.iter().any(|item| {
        field(item, "path")
            .as_str()
            .unwrap_or("")
            .ends_with("roles.yaml")
            && !field(item, "reason").as_str().unwrap_or("").is_empty()
    }));
    for item in kept {
        let rel = field(item, "path").as_str().unwrap();
        assert!(!rel.starts_with('/'), "{rel}");
        assert!(repo.join(rel).exists(), "kept path missing: {rel}");
    }
    let domains = fs::read_to_string(repo.join(".hboard/domains.yaml")).unwrap();
    assert!(domains.contains("product"));
    assert!(!domains.contains("\n  code:"));
    assert!(product_workflow.is_file());
}

#[test]
fn concurrent_activations_see_each_other() {
    let root = scratch("race-concurrent");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    write_daemon(
        &root,
        &project_yaml("alpha", &repo, &root.join(".hboard/alpha.db"), None),
    );
    let daemon = spawn(root);
    let base = daemon.base.clone();
    let secret = daemon.secret.clone();
    let send = |template: &str, key: &str| {
        client()
            .post(format!(
                "{base}/v1/domain-templates/{template}/activate?project=alpha"
            ))
            .header("Cookie", format!("hboard_ui={secret}"))
            .header("Origin", &base)
            .header("Idempotency-Key", key)
            .json(&json!({"roles": "all", "params": {"check": "cargo test"}}))
            .send()
            .unwrap()
    };
    let (left, right) = std::thread::scope(|scope| {
        let first = scope.spawn(|| send("code", "race-code"));
        let second = scope.spawn(|| send("product", "race-product"));
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_eq!(left.status(), 200, "{}", left.text().unwrap());
    assert_eq!(right.status(), 200, "{}", right.text().unwrap());
    let domains = fs::read_to_string(repo.join(".hboard/domains.yaml")).unwrap();
    assert!(domains.contains("code"));
    assert!(domains.contains("product"));
}

#[test]
fn absolute_config_dir_conflicts_stay_inside_the_project() {
    let root = scratch("abs");
    let repo = root.join("repo");
    let outside = root.join("outside");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&outside).unwrap();
    write_daemon(
        &root,
        &project_yaml(
            "alpha",
            &repo,
            &root.join(".hboard/alpha.db"),
            Some(outside.to_str().unwrap()),
        ),
    );
    let daemon = spawn(root);
    let body = json!({"roles": "all", "params": {"check": "cargo test"}});
    let first = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "abs-1")
    .json(&body)
    .send()
    .unwrap();
    let first_status = first.status();
    let first_text = first.text().unwrap();
    assert_eq!(first_status, 200, "{first_text}");
    assert!(
        !first_text.contains(outside.to_str().unwrap()),
        "{first_text}"
    );
    let second = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/preview?project=alpha",
    )
    .json(&body)
    .send()
    .unwrap();
    let second_status = second.status();
    let second_text = second.text().unwrap();
    assert_eq!(second_status, 200, "{second_text}");
    assert!(
        !second_text.contains(outside.to_str().unwrap()),
        "{second_text}"
    );
    assert!(!repo.join(".hboard").exists());
    let product = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/product/activate?project=alpha",
    )
    .header("Idempotency-Key", "abs-product")
    .json(&json!({"roles": "all", "params": {}}))
    .send()
    .unwrap();
    assert_eq!(product.status(), 200, "{}", product.text().unwrap());
    let off = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/deactivate?project=alpha",
    )
    .header("Idempotency-Key", "abs-off")
    .json(&json!({}))
    .send()
    .unwrap();
    let off_status = off.status();
    let off_body: Value = off.json().unwrap();
    assert_eq!(off_status, 200, "{off_body}");
    let kept = field(&off_body, "kept").as_array().unwrap();
    assert!(kept.iter().any(|item| {
        let path = field(item, "path").as_str().unwrap_or("");
        !path.starts_with('/') && outside.join(path).exists()
    }));
    assert!(!off_body.to_string().contains(outside.to_str().unwrap()));
}

#[test]
fn refused_peer_cannot_activate() {
    let lan = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    lan.connect("192.0.2.1:80").unwrap();
    let IpAddr::V4(lan) = lan.local_addr().unwrap().ip() else {
        panic!("no IPv4 route");
    };
    assert!(!lan.is_loopback());
    let root = scratch("peer");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(root.join(".hboard")).unwrap();
    fs::write(
        root.join(".hboard/daemon.yaml"),
        format!(
            "listen: 0.0.0.0:0\nlisten_all_interfaces: true\nprojects:\n{}",
            project_yaml("alpha", &repo, &root.join(".hboard/alpha.db"), None)
        ),
    )
    .unwrap();
    let daemon = spawn(root);
    let port = daemon.base.rsplit(':').next().unwrap();
    let response = reqwest::blocking::Client::builder()
        .no_proxy()
        .local_address(IpAddr::V4(lan))
        .build()
        .unwrap()
        .post(format!(
            "http://{lan}:{port}/v1/domain-templates/code/activate?project=alpha"
        ))
        .header("Cookie", format!("hboard_ui={}", daemon.secret))
        .header("Idempotency-Key", "peer")
        .json(&json!({"roles": "none", "params": {}}))
        .send()
        .unwrap();
    assert_eq!(response.status(), 403);
    assert_eq!(code(&response.json().unwrap()), "source_not_allowed");
}

#[cfg(feature = "failpoints")]
#[test]
fn same_key_after_commit_crash_replays_the_stored_response() {
    use std::os::unix::process::ExitStatusExt;
    let root = scratch("crash");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    write_daemon(
        &root,
        &project_yaml("alpha", &repo, &root.join(".hboard/alpha.db"), None),
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &root)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env("HBOARD_FAILPOINT", "domain_template_replay_committed")
        .env("RUST_LOG", "off")
        .current_dir(&repo)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let base = format!(
        "http://{}",
        line.trim()
            .strip_prefix("listening on ")
            .unwrap_or_else(|| panic!("{line:?}"))
    );
    let secret = fs::read_to_string(root.join(".hboard/ui-secret"))
        .unwrap()
        .trim()
        .to_owned();
    let crashed = client()
        .post(format!(
            "{base}/v1/domain-templates/code/activate?project=alpha"
        ))
        .header("Cookie", format!("hboard_ui={secret}"))
        .header("Origin", &base)
        .header("Idempotency-Key", "crash-key")
        .json(&json!({"roles": "all", "params": {"check": "cargo test"}}))
        .send();
    let _ = crashed.unwrap_err();
    let status = child.wait().unwrap();
    assert_eq!(status.signal(), Some(6));
    assert!(repo.join(".hboard/domains.yaml").is_file());
    let daemon = spawn(root);
    let replay = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "crash-key")
    .json(&json!({"roles": "all", "params": {"check": "cargo test"}}))
    .send()
    .unwrap();
    let status = replay.status();
    let replay: Value = replay.json().unwrap();
    assert_eq!(status, 200, "{replay}");
    assert_eq!(field(&replay, "restart_required"), true);
    assert_eq!(field(&replay, "ok"), true);
}

#[cfg(feature = "failpoints")]
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the pause, the filed record, and the refusal stay in one test"
)]
/// Pauses before `open_record_ids` in the write step. It does not cover a record committed after that read.
fn deactivate_sees_a_record_filed_before_the_write() {
    let root = scratch("race-record");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let db = root.join(".hboard/alpha.db");
    write_daemon(&root, &project_yaml("alpha", &repo, &db, None));
    let gate = root.join("race-gate");
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", &root)
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .env("HBOARD_REMOVE_RACE", &gate)
        .env("RUST_LOG", "off")
        .current_dir(&repo)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let base = format!(
        "http://{}",
        line.trim()
            .strip_prefix("listening on ")
            .unwrap_or_else(|| panic!("{line:?}"))
    );
    let secret = fs::read_to_string(root.join(".hboard/ui-secret"))
        .unwrap()
        .trim()
        .to_owned();
    let activated = client()
        .post(format!(
            "{base}/v1/domain-templates/code/activate?project=alpha"
        ))
        .header("Cookie", format!("hboard_ui={secret}"))
        .header("Origin", &base)
        .header("Idempotency-Key", "race-on")
        .json(&json!({"roles": "all", "params": {"check": "cargo test"}}))
        .send()
        .unwrap();
    assert_eq!(activated.status(), 200, "{}", activated.text().unwrap());
    let posted = std::thread::spawn(move || {
        client()
            .post(format!(
                "{base}/v1/domain-templates/code/deactivate?project=alpha"
            ))
            .header("Cookie", format!("hboard_ui={secret}"))
            .header("Origin", &base)
            .header("Idempotency-Key", "race-off")
            .json(&json!({}))
            .send()
            .unwrap()
    });
    let ready = PathBuf::from(format!("{}.ready", gate.display()));
    let start = std::time::Instant::now();
    while !ready.is_file() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(ready.is_file(), "deactivate did not reach the write step");
    let store = Arc::new(SqliteStore::open(db.to_str().unwrap()).unwrap());
    let shared = Arc::clone(&store);
    let shared: Arc<dyn Store> = shared;
    let engine = Engine::new(
        shared,
        Arc::new(RealClock),
        EngineConfig {
            board: BoardConfig::load(&repo.join(".hboard")).unwrap(),
            project: "alpha".into(),
            ..EngineConfig::default()
        },
    );
    let filed = engine
        .file_record(
            "task",
            "coding-task",
            "Raced",
            "filed during deactivate",
            &[],
            "alpha#src",
            "l9a-race",
        )
        .unwrap();
    store
        .replace_record_domains(
            filed.json_field("record_id").as_str().unwrap(),
            &["code".into()],
        )
        .unwrap();
    fs::write(&gate, "go\n").unwrap();
    let reply = posted.join().unwrap();
    let status = reply.status();
    let body: Value = reply.json().unwrap();
    assert_eq!(status, 409, "{body}");
    assert_eq!(code(&body), "domain_in_use");
    assert!(fs::read_to_string(repo.join(".hboard/domains.yaml"))
        .unwrap()
        .contains("code"));
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn preview_and_activate_return_the_same_plan() {
    let root = scratch("same-plan");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    write_daemon(
        &root,
        &project_yaml("alpha", &repo, &root.join(".hboard/alpha.db"), None),
    );
    let daemon = spawn(root);
    let body = json!({"roles": "all", "params": {"check": "cargo test"}});
    let preview = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/preview?project=alpha",
    )
    .json(&body)
    .send()
    .unwrap();
    let preview_status = preview.status();
    let preview: Value = preview.json().unwrap();
    assert_eq!(preview_status, 200, "{preview}");
    let activated = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "same-plan")
    .json(&body)
    .send()
    .unwrap();
    let activated_status = activated.status();
    let activated: Value = activated.json().unwrap();
    assert_eq!(activated_status, 200, "{activated}");
    let plan = field(&preview, "plan");
    let result = field(&activated, "result");
    for key in [
        "writes",
        "roles_added",
        "roles_kept",
        "workflows_playable",
        "workflows_not_playable",
        "conflicts",
        "default_domain_becomes",
    ] {
        assert_eq!(field(plan, key), field(result, key), "{key}");
    }
}

#[test]
fn preview_plan_matches_activate_and_a_symlink_parent_is_refused() {
    let root = scratch("plan");
    let repo = root.join("repo");
    let outside = root.join("outside");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(outside.join("escaped")).unwrap();
    std::os::unix::fs::symlink(&outside, repo.join("linked")).unwrap();
    write_daemon(
        &root,
        &project_yaml(
            "alpha",
            &repo,
            &root.join(".hboard/alpha.db"),
            Some("linked"),
        ),
    );
    let daemon = spawn(root);
    let body = json!({"roles": "all", "params": {"check": "cargo test"}});
    for (method_path, key) in [
        ("/v1/domain-templates/code/preview?project=alpha", None),
        (
            "/v1/domain-templates/code/activate?project=alpha",
            Some("plan-link"),
        ),
    ] {
        let mut request = owner(&daemon, reqwest::Method::POST, method_path).json(&body);
        if let Some(key) = key {
            request = request.header("Idempotency-Key", key);
        }
        let response = request.send().unwrap();
        let status = response.status();
        let text = response.text().unwrap();
        assert_eq!(status, 422, "{text}");
        assert_eq!(
            code(&serde_json::from_str(&text).unwrap()),
            "template_failed"
        );
    }
    assert!(outside.join("escaped").is_dir());
    assert!(fs::read_dir(outside.join("escaped"))
        .unwrap()
        .next()
        .is_none());
}

#[test]
/// L8 writes the live tree, validation fails, and `apply_writes` restores it.
/// A broken restore leaves the new files in place and this test fails.
fn live_edit_failure_restores_the_project_tree() {
    let root = scratch("rollback");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    write_daemon(
        &root,
        &project_yaml("alpha", &repo, &root.join(".hboard/alpha.db"), None),
    );
    let daemon = spawn(root);
    let board = repo.join(".hboard");
    fs::create_dir_all(board.join("workflows")).unwrap();
    fs::write(board.join("roles.yaml"), "roles: {}\n").unwrap();
    fs::write(
        board.join("workflows/coding-task.yaml"),
        "name: coding-task\napplies_to: task\nflow:\n  - step: missing.role\n",
    )
    .unwrap();
    let before = tree(&repo);
    let response = owner(
        &daemon,
        reqwest::Method::POST,
        "/v1/domain-templates/code/activate?project=alpha",
    )
    .header("Idempotency-Key", "rollback")
    .json(&json!({"roles": "all", "params": {"check": "cargo test"}}))
    .send()
    .unwrap();
    let status = response.status();
    let text = response.text().unwrap();
    assert_eq!(status, 422, "{text}");
    assert_ne!(
        code(&serde_json::from_str(&text).unwrap()),
        "missing_parameter"
    );
    let mut after = tree(&repo);
    after.retain(|(path, _)| path != ".hboard/.editor.lock");
    assert_eq!(after, before);
    assert!(
        !daemon.root.join(".hboard/settings.db").exists(),
        "a refusal during planning must not create settings.db"
    );
}

#[test]
fn deactivate_without_a_body_leaves_a_custom_domain() {
    let root = scratch("custom");
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    write_daemon(
        &root,
        &project_yaml("alpha", &repo, &root.join(".hboard/alpha.db"), None),
    );
    let daemon = spawn(root);
    let board = repo.join(".hboard");
    fs::create_dir_all(&board).unwrap();
    fs::write(board.join("roles.yaml"), "roles: {}\n").unwrap();
    fs::write(
        board.join("domains.yaml"),
        "default_domain: custom\ndomains:\n  custom:\n    title: Custom\n",
    )
    .unwrap();
    let before = fs::read(board.join("domains.yaml")).unwrap();
    let response = client()
        .post(format!(
            "{}/v1/domain-templates/custom/deactivate?project=alpha",
            daemon.base
        ))
        .header("Cookie", format!("hboard_ui={}", daemon.secret))
        .header("Origin", &daemon.base)
        .header("Idempotency-Key", "custom")
        .send()
        .unwrap();
    let status = response.status();
    let body: Value = response.json().unwrap();
    assert_eq!(status, 422, "{body}");
    assert_eq!(code(&body), "unknown_template");
    assert_eq!(fs::read(board.join("domains.yaml")).unwrap(), before);
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            fs::copy(entry.path(), dest).unwrap();
        }
    }
}
