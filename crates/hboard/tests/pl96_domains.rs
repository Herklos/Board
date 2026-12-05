#![allow(clippy::unwrap_used, reason = "integration test assertions")]
//! Domain creation and persistence through a real daemon.

use hboard::JsonField;
use hboard_core::store::Store;
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use std::cell::Cell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncBufReadExt as _;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("hboard-pl96-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let data = root.join(".hboard");
        std::fs::create_dir(&data).unwrap();
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hboard");
        let mut yaml = String::from("listen: 127.0.0.1:0\nprojects:\n");
        for project in ["plain", "catalog"] {
            let repo = root.join(project);
            let config = repo.join(".hboard");
            copy_config(&example, &config);
            if project == "plain" {
                std::fs::remove_file(config.join("domains.yaml")).unwrap();
            }
            writeln!(
                yaml,
                "  - name: {project}\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}",
                repo.display(),
                data.join(format!("{project}.db")).display(),
            ).unwrap();
        }
        std::fs::write(data.join("daemon.yaml"), yaml).unwrap();
        Self(root)
    }

    async fn start(&self) -> Daemon {
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .arg("daemon")
            .env("HOME", &self.0)
            .current_dir(self.0.join("catalog"))
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut stdout = tokio::io::BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(10), stdout.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        let base = format!(
            "http://{}",
            line.trim().strip_prefix("listening on ").unwrap()
        );
        let secret = std::fs::read_to_string(self.0.join(".hboard/ui-secret")).unwrap();
        Daemon {
            child,
            base,
            cookie: format!("hboard_ui={}", secret.trim()),
        }
    }

    fn store(&self, project: &str) -> SqliteStore {
        SqliteStore::open(
            self.0
                .join(format!(".hboard/{project}.db"))
                .to_str()
                .unwrap(),
        )
        .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ignored = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_config(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for file in std::fs::read_dir(from).unwrap() {
        let file = file.unwrap();
        let target = to.join(file.file_name());
        if file.file_type().unwrap().is_dir() {
            copy_config(&file.path(), &target);
        } else {
            std::fs::copy(file.path(), target).unwrap();
        }
    }
}

struct Daemon {
    child: tokio::process::Child,
    base: String,
    cookie: String,
}

impl Daemon {
    async fn file(&self, project: &str, title: &str, domains: Option<Value>) -> (u16, Value) {
        let mut body = json!({
            "kind": "task", "title": title, "criterion": "[test] domain smoke",
            "workflow": "coding-task", "source": format!("{project}#fixtures"),
        });
        if let Some(domains) = domains {
            body.as_object_mut()
                .unwrap()
                .insert("domains".into(), domains);
        }
        let response = reqwest::Client::new()
            .post(format!("{}/v1/records?project={project}", self.base))
            .header("Cookie", &self.cookie)
            .header("Origin", &self.base)
            .json(&body)
            .send()
            .await
            .unwrap();
        (response.status().as_u16(), response.json().await.unwrap())
    }

    async fn board(&self) -> String {
        reqwest::Client::new()
            .get(format!("{}/v1/board?project=catalog&limit=2", self.base))
            .header("Cookie", &self.cookie)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .text()
            .await
            .unwrap()
    }
}

fn id(result: &(u16, Value)) -> &str {
    assert_eq!(result.0, 200, "{}", result.1);
    result
        .1
        .json_field("result")
        .json_field("record_id")
        .as_str()
        .unwrap()
}

fn assert_domains(store: &SqliteStore, id: &str, expected: &[&str]) {
    use std::io::Write as _;

    let record = store.get_record(id).unwrap();
    assert_eq!(record.domains, expected, "{id}");
    writeln!(
        std::io::stdout().lock(),
        "{}: {}",
        record.project,
        record.domains.join(", ")
    )
    .unwrap();
}

thread_local! {
    static PAGE_STATEMENTS: Cell<usize> = const { Cell::new(0) };
}

fn trace(_sql: &str) {
    PAGE_STATEMENTS.with(|count| count.set(count.get() + 1));
}

#[tokio::test]
async fn projects_create_and_persist_domains_across_restart() {
    let fixture = Fixture::new();
    let mut daemon = fixture.start().await;
    let plain = daemon.file("plain", "No catalog", None).await;
    let default = daemon.file("catalog", "Catalog default", None).await;
    let single = daemon
        .file("catalog", "One domain", Some(json!(["ops"])))
        .await;
    let multiple = daemon
        .file(
            "catalog",
            "Two domains",
            Some(json!(["ops", "code", "ops"])),
        )
        .await;

    for (domains, code) in [
        (json!(["absent"]), "unknown_domain"),
        (json!([]), "last_domain"),
    ] {
        let (status, error) = daemon.file("catalog", "Refused", Some(domains)).await;
        assert_eq!(status, 409, "{error}");
        assert_eq!(
            error.json_field("error").json_field("code"),
            code,
            "{error}"
        );
    }

    daemon.child.kill().await.unwrap();
    let mut daemon = fixture.start().await;
    let plain_store = fixture.store("plain");
    let store = fixture.store("catalog");
    for (store, result, domains) in [
        (&plain_store, &plain, &["default"][..]),
        (&store, &default, &["code"][..]),
        (&store, &single, &["ops"][..]),
        (&store, &multiple, &["code", "ops"][..]),
    ] {
        assert_domains(store, id(result), domains);
    }

    PAGE_STATEMENTS.with(|count| count.set(0));
    store.trace_statements(Some(trace)).unwrap();
    let page = store.list_records_page("catalog", None, Some(2)).unwrap();
    store.trace_statements(None).unwrap();
    assert_eq!(PAGE_STATEMENTS.with(Cell::get), 1);
    assert_eq!(page.len(), 2);
    assert_eq!(
        store
            .list_records_page("catalog", None, None)
            .unwrap()
            .len(),
        3
    );

    let body = daemon.board().await;
    assert_eq!(body.matches(r#""domains":"#).count(), 2, "{body}");
    assert_eq!(
        body.matches(r#""workflow":"coding-task","domains":"#)
            .count(),
        2,
        "{body}"
    );
    daemon.child.kill().await.unwrap();
}
