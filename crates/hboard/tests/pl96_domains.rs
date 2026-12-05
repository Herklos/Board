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
    fn new(label: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("hboard-domains-{label}-{}", std::process::id()));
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
    let fixture = Fixture::new("persistence");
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

impl Daemon {
    async fn get(&self, path: &str) -> (u16, String, Value) {
        let response = reqwest::Client::new()
            .get(format!("{}{path}", self.base))
            .header("Cookie", &self.cookie)
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let text = response.text().await.unwrap();
        let value = serde_json::from_str(&text).unwrap();
        (status, text, value)
    }
}

#[tokio::test]
async fn owner_reads_domain_catalog_and_filters_each_list() {
    let fixture = Fixture::new("owner-api");
    let file = fixture.0.join("catalog/.hboard/domains.yaml");
    let hostile = "<script>alert(1)</script>";
    let source = std::fs::read_to_string(&file).unwrap().replace(
        "title: Code",
        &format!("title: '{hostile}'\n    credentials: [BUILD_CREDENTIAL_NAME]"),
    );
    std::fs::write(&file, source).unwrap();
    let mut daemon = fixture.start().await;
    let plain = daemon.file("plain", "Plain", None).await;
    id(&plain);
    let response = daemon.get("/v1/domains?project=plain").await;
    assert_eq!(response.0, 200);
    assert_eq!(response.2.json_field("default_domain"), "default");
    let default = array(&response.2, "domains").first().unwrap();
    assert_eq!(default.json_field("items_total"), 1);
    assert_eq!(default.json_field("items_open"), 1);

    let store = fixture.store("catalog");
    seed_domain_lists(&daemon, &store).await;
    let catalog = daemon.get("/v1/domains?project=catalog").await.2;
    let domains = array(&catalog, "domains");
    let names: Vec<_> = domains
        .iter()
        .map(|domain| domain["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["code", "product", "growth", "security", "ops"]);
    let code = domains.first().unwrap();
    assert_eq!(code["title"], hostile);
    assert_eq!(code["credentials"], json!(["BUILD_CREDENTIAL_NAME"]));
    assert!(
        domains
            .iter()
            .skip(1)
            .all(|domain| domain["credentials"] == json!([])),
        "{catalog}"
    );

    PAGE_STATEMENTS.with(|count| count.set(0));
    store.trace_statements(Some(trace)).unwrap();
    let counts = store.domain_counts("catalog", "", "").unwrap();
    store.trace_statements(None).unwrap();
    assert_eq!(PAGE_STATEMENTS.with(Cell::get), 1);
    assert_eq!(counts.get("code").map(|count| count.items_total), Some(6));
    assert_eq!(
        counts.get("code").map(|count| count.waiting_approvals),
        Some(2)
    );

    assert_domain_lists(&daemon, domains).await;
    let page = daemon
        .get("/v1/board?project=catalog&domain=product&limit=1")
        .await
        .2;
    assert_eq!(array(&page, "records").len(), 1);
    assert!(page.json_field("next_after").is_string(), "{page}");
    log_projection("catalog", &catalog.to_string());
    daemon.child.kill().await.unwrap();
}

async fn seed_domain_lists(daemon: &Daemon, store: &SqliteStore) {
    use hboard_core::store::{Hold, Question};
    for (title, names) in [
        ("Code only", vec!["code"]),
        ("Product only", vec!["product"]),
        ("Both", vec!["code", "product"]),
    ] {
        let result = daemon.file("catalog", title, Some(json!(names))).await;
        let record = store.get_record(id(&result)).unwrap();
        store
            .set_hold(&Hold {
                target: record.id.clone(),
                reason: "Owner review".into(),
                who: "person".into(),
                since: record.created_at.clone(),
            })
            .unwrap();
        if title != "Both" {
            continue;
        }
        for kind in ["roadmap_phase", "epic", "decision", "release"] {
            let mut item = record.clone();
            item.id = format!("catalog#{kind}");
            item.kind = kind.into();
            item.workflow = None;
            item.run_id = None;
            item.status = "open".into();
            item.fields_json = json!({"title": kind, "goal": kind, "horizon": "now"}).to_string();
            store.create_record(&item).unwrap();
        }
        store
            .create_question(&Question {
                id: "question-both".into(),
                project: "catalog".into(),
                record_id: record.id,
                step_id: "fixture-step".into(),
                asked_by_session: "fixture-session".into(),
                asked_by_role: None,
                pass_up_note: None,
                state: "passed".into(),
                question: "Can this ship?".into(),
                answer: None,
                answered_by: None,
                created_at: record.created_at,
                answered_at: None,
            })
            .unwrap();
    }
}

async fn assert_domain_lists(daemon: &Daemon, domains: &[Value]) {
    for endpoint in [
        "board",
        "needs-you",
        "needs-you/all",
        "roadmap",
        "documents",
        "releases",
        "owner/questions",
    ] {
        let path = format!("/v1/{endpoint}?project=catalog");
        for (query, status, code) in [
            ("domain=absent", 404, "unknown_domain"),
            ("domain=code&doma%69n=product", 400, "invalid_domain_filter"),
            ("domain=code%2Cproduct", 400, "invalid_domain_filter"),
        ] {
            let response = daemon.get(&format!("{path}&{query}")).await;
            assert_eq!(response.0, status, "{endpoint} {query}: {}", response.1);
            assert_eq!(
                response.2.json_field("error").json_field("code"),
                code,
                "{endpoint}: {}",
                response.1
            );
        }
        for (domain, count) in [("code", 2), ("product", 2), ("growth", 0)] {
            let response = daemon.get(&format!("{path}&domain={domain}")).await;
            assert_eq!(response.0, 200, "{endpoint}: {}", response.1);
            let value = &response.2;
            assert_domain_list(endpoint, domain, count, value, domains);
            if domain == "code" || matches!(endpoint, "board" | "needs-you") {
                log_projection(&format!("{endpoint} {domain}"), &response.1);
            }
        }
    }
}

fn array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.json_field(key).as_array().unwrap()
}

fn assert_domain_list(
    endpoint: &str,
    domain: &str,
    count: usize,
    value: &Value,
    domains: &[Value],
) {
    let rows = match endpoint {
        "board" => {
            let rows = array(value, "records");
            let counts = domains
                .iter()
                .find(|row| row.json_field("name") == domain)
                .unwrap();
            assert_eq!(
                counts.json_field("items_total"),
                rows.len(),
                "{domain}: {value}"
            );
            let titles: Vec<String> = rows
                .iter()
                .filter(|row| row.json_field("kind") == "task")
                .map(|row| {
                    let fields: Value =
                        serde_json::from_str(row.json_field("fields_json").as_str().unwrap())
                            .unwrap();
                    fields.json_field("title").as_str().unwrap().to_owned()
                })
                .collect();
            let exclusive = if domain == "code" {
                "Code only"
            } else {
                "Product only"
            };
            assert_eq!(
                titles.iter().any(|title| title == exclusive),
                count > 0,
                "{domain}: {value}"
            );
            assert_eq!(
                titles.iter().any(|title| title == "Both"),
                count > 0,
                "{domain}: {value}"
            );
            assert_eq!(
                rows.len(),
                if count == 0 { 0 } else { count + 4 },
                "{domain}: {value}"
            );
            return;
        }
        "needs-you" => {
            assert_eq!(array(value, "holds").len(), count, "{domain}: {value}");
            return;
        }
        "needs-you/all" => {
            assert_eq!(
                value.json_field("totals").json_field("holds"),
                count,
                "{domain}: {value}"
            );
            let project = array(value, "projects")
                .iter()
                .find(|row| row.json_field("project") == "catalog")
                .unwrap();
            assert_eq!(array(project, "holds").len(), count, "{domain}: {value}");
            return;
        }
        "roadmap" => {
            assert_eq!(
                array(value, "later").len(),
                usize::from(count > 0),
                "{domain}: {value}"
            );
            array(value, "now")
        }
        "documents" => array(value, "documents"),
        "releases" => array(value, "releases"),
        "owner/questions" => array(value, "questions"),
        _ => panic!("missing assertions for {endpoint}"),
    };
    assert_eq!(
        rows.len(),
        usize::from(count > 0),
        "{endpoint} {domain}: {value}"
    );
}

fn log_projection(label: &str, body: &str) {
    use std::io::Write as _;
    writeln!(std::io::stdout().lock(), "{label} {body}").unwrap();
}

fn permission_token(fixture: &Fixture, role: &str, machine: &str, domains: &str) -> String {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args([
            "token",
            "create",
            "--project",
            "catalog",
            "--role",
            role,
            "--machine",
            machine,
            "--domain",
            domains,
        ])
        .env("HOME", &fixture.0)
        .current_dir(fixture.0.join("catalog"))
        .output()
        .unwrap();
    assert!(output.status.success(), "token creation failed");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("token: "))
        .unwrap()
        .into()
}

impl Daemon {
    async fn permission_call(&self, token: &str, tool: &str, key: &str, body: Value) -> Value {
        reqwest::Client::new()
            .post(format!("{}/v1/call/{tool}", self.base))
            .header("X-HBoard-Project", "catalog")
            .bearer_auth(token)
            .header("Idempotency-Key", key)
            .json(&body)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    async fn permission_join(&self, token: &str, role: &str, model: &str, key: &str) -> String {
        let response = self
            .permission_call(
                token,
                "join",
                key,
                json!({
                    "harness": "test", "model": model, "role": role, "team": "implementation",
                }),
            )
            .await;
        assert_eq!(response.json_field("ok"), &json!(true), "{response}");
        response
            .json_field("result")
            .json_field("session_id")
            .as_str()
            .unwrap()
            .into()
    }
}

#[tokio::test]
async fn verifying_without_item_test_grant_is_skipped_not_held() {
    let fixture = Fixture::new("verify-grant-denial");
    let path = fixture.0.join("catalog/.hboard/domains.yaml");
    let catalog = std::fs::read_to_string(&path).unwrap();
    let without_test = catalog.replacen("[read, write, shell, test]", "[read, write, shell]", 1);
    assert_ne!(
        catalog, without_test,
        "fixture must remove the code test grant"
    );
    std::fs::write(path, without_test).unwrap();
    let daemon = fixture.start().await;
    let builder_token = permission_token(&fixture, "builder", "build", "code");
    let verifier_token = permission_token(&fixture, "reviewer", "review", "code");
    let builder = daemon
        .permission_join(&builder_token, "builder", "claude", "join-build")
        .await;
    let verifier = daemon
        .permission_join(&verifier_token, "reviewer", "gpt", "join-review")
        .await;
    let record = daemon
        .file("catalog", "Verify denial", Some(json!(["code"])))
        .await;
    let record_id = id(&record);
    let claim = daemon
        .permission_call(
            &builder_token,
            "claim_next",
            "claim",
            json!({
                "session_id": builder, "record_id": record_id,
            }),
        )
        .await;
    let step = claim
        .json_field("result")
        .json_field("step_id")
        .as_str()
        .unwrap();
    let submit = daemon
        .permission_call(
            &builder_token,
            "submit",
            "submit",
            json!({
                "session_id": builder, "step_id": step, "commit": "abc123",
                "evidence": json!({"check": "cargo test", "exit_code": 0}).to_string(),
            }),
        )
        .await;
    assert_eq!(submit.json_field("ok"), &json!(true), "{submit}");
    for (tool, expected) in [
        (
            "peek_work",
            json!({"leased": [], "claimable": 0, "held_back": 0}),
        ),
        ("claim_next", json!({"step_id": null})),
    ] {
        let response = daemon
            .permission_call(
                &verifier_token,
                tool,
                tool,
                json!({
                    "session_id": verifier,
                }),
            )
            .await;
        assert_eq!(
            response.json_field("result"),
            &expected,
            "{tool}: {response}"
        );
    }
    let explicit = daemon
        .permission_call(
            &verifier_token,
            "claim_next",
            "explicit",
            json!({
                "session_id": verifier, "record_id": record_id,
            }),
        )
        .await;
    assert_eq!(
        explicit.json_field("error").json_field("code"),
        "domain_grant_denied"
    );
    assert_eq!(
        fixture.store("catalog").get_step(step).unwrap().state,
        "verifying"
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "the real daemon flow follows one item through its lifecycle"
)]
#[expect(
    clippy::print_stdout,
    reason = "nocapture provides redacted wire evidence for the report"
)]
async fn effective_permissions_with_shipped_catalog() {
    let fixture = Fixture::new("effective-permissions");
    let daemon = fixture.start().await;
    let narrow_token = permission_token(&fixture, "builder", "narrow", "code");
    let wide_token = permission_token(&fixture, "builder", "wide", "code,ops");
    let verifier_token = permission_token(&fixture, "reviewer", "verifier", "code,ops");
    let releaser_token = permission_token(&fixture, "releaser", "releaser", "code,ops");
    let narrow = daemon
        .permission_join(&narrow_token, "builder", "claude", "join-narrow")
        .await;
    let wide = daemon
        .permission_join(&wide_token, "builder", "claude", "join-wide")
        .await;
    let verifier = daemon
        .permission_join(&verifier_token, "reviewer", "gpt", "join-verifier")
        .await;
    let releaser = daemon
        .permission_join(&releaser_token, "releaser", "claude", "join-releaser")
        .await;
    let both = daemon
        .file("catalog", "Both", Some(json!(["code", "ops"])))
        .await;
    let single = daemon
        .file("catalog", "Single", Some(json!(["code"])))
        .await;
    let store = fixture.store("catalog");
    let restricted = daemon
        .file("catalog", "Restricted", Some(json!(["product"])))
        .await;
    let restricted_id = id(&restricted);
    let restricted_token = permission_token(&fixture, "builder", "restricted", "product");
    let restricted_session = daemon
        .permission_join(&restricted_token, "builder", "claude", "join-restricted")
        .await;
    let refused = daemon
        .permission_call(
            &restricted_token,
            "claim_next",
            "restricted-claim",
            json!({"session_id": restricted_session, "record_id": restricted_id}),
        )
        .await;
    assert_eq!(
        refused.json_field("error").json_field("code"),
        "domain_grant_denied"
    );
    let steps = store.list_steps_for_record(restricted_id).unwrap();
    assert_eq!(steps.len(), 1);
    let restricted_step = steps.first().unwrap();
    assert_eq!(restricted_step.state, "queued");
    assert!(restricted_step.lease_owner.is_none());
    let peek = daemon
        .permission_call(
            &restricted_token,
            "peek_work",
            "restricted-peek",
            json!({"session_id": restricted_session}),
        )
        .await;
    assert_eq!(
        peek.json_field("result"),
        &json!({"leased": [], "claimable": 0, "held_back": 0})
    );
    let scan = daemon
        .permission_call(
            &restricted_token,
            "claim_next",
            "restricted-scan",
            json!({"session_id": restricted_session}),
        )
        .await;
    assert_eq!(scan.json_field("result"), &json!({"step_id": null}));
    let mut legacy = store.get_session(&wide).unwrap();
    legacy.id = "legacy-session".into();
    store.create_session(&legacy).unwrap();
    assert_eq!(
        store.session_domains(&legacy.id).unwrap(),
        Vec::<String>::new()
    );
    let denied = daemon
        .permission_call(
            &narrow_token,
            "claim_next",
            "deny-claim",
            json!({
                "session_id": narrow, "record_id": id(&both)
            }),
        )
        .await;
    assert_eq!(
        denied.json_field("error").json_field("code"),
        &json!("domain_not_held")
    );
    assert_eq!(
        denied.json_field("error").json_field("rule"),
        &json!("Item domains [code, ops] are not all held by session domains [code].")
    );
    let legacy_denied = daemon
        .permission_call(
            &wide_token,
            "claim_next",
            "deny-legacy-claim",
            json!({
                "session_id": legacy.id, "record_id": id(&both)
            }),
        )
        .await;
    assert_eq!(legacy_denied, denied);
    let next = daemon
        .permission_call(
            &narrow_token,
            "claim_next",
            "next",
            json!({
                "session_id": narrow
            }),
        )
        .await;
    assert_eq!(
        next.json_field("result").json_field("record_id"),
        id(&single)
    );
    let claim = daemon
        .permission_call(
            &wide_token,
            "claim_next",
            "wide-claim",
            json!({
                "session_id": wide, "record_id": id(&both)
            }),
        )
        .await;
    assert_eq!(
        claim.json_field("result").json_field("record_id"),
        id(&both)
    );
    let step = claim.json_field("result").json_field("step_id");
    let submit = daemon
        .permission_call(
            &wide_token,
            "submit",
            "submit",
            json!({
                "session_id": wide, "step_id": step, "commit": "abc123", "evidence": json!({"check": "cargo test", "exit_code": 0}).to_string(),
            }),
        )
        .await;
    assert_eq!(submit.json_field("ok"), &json!(true), "{submit}");
    let self_verify = daemon
        .permission_call(
            &wide_token,
            "verify",
            "self-verify",
            json!({
                "session_id": wide, "step_id": step, "decision": "accept",
            }),
        )
        .await;
    assert_eq!(
        self_verify.json_field("error").json_field("code"),
        &json!("self_verify")
    );
    let verification_claim = daemon
        .permission_call(
            &verifier_token,
            "claim_next",
            "verify-claim",
            json!({"session_id": verifier, "record_id": id(&both)}),
        )
        .await;
    assert_eq!(
        verification_claim
            .json_field("result")
            .json_field("step_id"),
        step
    );
    let finish = daemon
        .permission_call(
            &verifier_token,
            "verify",
            "verify",
            json!({
                "session_id": verifier, "step_id": step, "decision": "accept",
            }),
        )
        .await;
    assert_eq!(finish.json_field("ok"), &json!(true), "{finish}");

    let mut release = store.get_record(id(&single)).unwrap();
    release.kind = "release".into();
    release.run_id = None;
    release.id = "catalog#release-code".into();
    store.create_record(&release).unwrap();
    let read = daemon
        .permission_call(
            &releaser_token,
            "read_item",
            "read-release",
            json!({
                "session_id": releaser, "record_id": release.id,
            }),
        )
        .await;
    assert_eq!(
        read.json_field("result")
            .json_field("record")
            .json_field("kind"),
        "release"
    );
    let denied_write = daemon.permission_call(&releaser_token, "add_fact", "deny-release", json!({
        "session_id": releaser, "record_id": release.id, "kind": "note", "text": "Release evidence",
    })).await;
    assert_eq!(
        denied_write.json_field("error").json_field("code"),
        &json!("domain_grant_denied")
    );
    release.id = "catalog#release-code-ops".into();
    release.domains.push("ops".into());
    store.create_record(&release).unwrap();
    let union_write = daemon.permission_call(&releaser_token, "add_fact", "allow-release", json!({
        "session_id": releaser, "record_id": release.id, "kind": "note", "text": "Release evidence",
    })).await;
    assert_eq!(union_write.json_field("ok"), &json!(true), "{union_write}");
    println!("explicit claim refusal: {denied}");
    println!(
        "wide claim: {}",
        json!({"ok": claim.json_field("ok"), "record_id": id(&both)})
    );
    println!("write refusal: {denied_write}");
}

#[tokio::test]
async fn domain_refusals_use_names_and_absent_grants_lift_the_item_allowance() {
    let fixture = Fixture::new("effective-unrestricted");
    let catalog = fixture.0.join("catalog/.hboard/domains.yaml");
    let yaml = std::fs::read_to_string(&catalog).unwrap();
    let yaml = yaml.replace("title: Code", r#"title: '<script>alert("title")</script>'"#);
    std::fs::write(
        catalog,
        format!("{yaml}  open: {{title: Open, summary: Unrestricted, icon: box}}\n"),
    )
    .unwrap();
    let daemon = fixture.start().await;
    let token = permission_token(&fixture, "releaser", "release-fixture", "code,open");
    let session = daemon
        .permission_join(&token, "releaser", "claude", "join")
        .await;
    let task = daemon
        .file("catalog", "Source", Some(json!(["code"])))
        .await;
    let store = fixture.store("catalog");
    let mut record = store.get_record(id(&task)).unwrap();
    record.kind = "release".into();
    record.run_id = None;

    for (name, domains, expected) in [
        ("restricted", vec!["code".into()], false),
        ("mixed", vec!["code".into(), "open".into()], true),
    ] {
        record.id = format!("catalog#{name}");
        record.domains = domains;
        store.create_record(&record).unwrap();
        let reply = daemon.permission_call(&token, "add_fact", name, json!({
            "session_id": session, "record_id": record.id, "kind": "note", "text": "Release evidence",
        })).await;
        assert_eq!(reply.json_field("ok"), &json!(expected));
        if !expected {
            assert_eq!(
                reply.json_field("error").json_field("code"),
                "domain_grant_denied"
            );
            assert_eq!(
                reply.json_field("error").json_field("rule"),
                "Write kind \"release\" is denied on item domains [code]."
            );
        }
    }
}

impl Daemon {
    async fn owner_post(&self, path: &str, body: Value) -> Value {
        reqwest::Client::new()
            .post(format!("{}{path}", self.base))
            .header("Cookie", &self.cookie)
            .header("Origin", &self.base)
            .json(&body)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    async fn propose_memory(&self, marker: &str, record: Option<&str>) -> String {
        let mut proposal = json!({"kind": "memory", "body": marker, "fields": {"title": marker}});
        if let Some(record) = record {
            proposal
                .as_object_mut()
                .unwrap()
                .insert("record_id".into(), json!(record));
        } else {
            proposal
                .as_object_mut()
                .unwrap()
                .insert("domains".into(), json!(["code", "product"]));
        }
        self.owner_post("/v1/documents?project=catalog", proposal)
            .await
            .json_field("result")
            .json_field("record_id")
            .as_str()
            .unwrap()
            .into()
    }

    async fn assert_hidden_memory(&self, record: &str, marker: &str, token: &str, session: &str) {
        let url_id = record.replace('#', "%23");
        for (path, status) in [
            (format!("/v1/documents/{url_id}?project=catalog"), 404),
            (
                format!("/v1/documents/{url_id}/revisions?project=catalog"),
                200,
            ),
            (format!("/v1/records/{url_id}?project=catalog"), 404),
            ("/v1/documents?project=catalog&kind=memory".into(), 200),
            ("/v1/board?project=catalog&domain=code".into(), 200),
            ("/v1/board?project=catalog".into(), 200),
            ("/v1/needs-you?project=catalog".into(), 200),
            ("/v1/events?project=catalog".into(), 200),
        ] {
            let (actual, text, _) = self.get(&path).await;
            assert_eq!(actual, status, "{path}: {text}");
            assert!(
                !text.contains(marker),
                "draft content leaked through {path}"
            );
        }
        let direct = self
            .permission_call(
                token,
                "read_item",
                "hidden-read",
                json!({
                    "session_id": session, "record_id": record,
                }),
            )
            .await;
        assert_eq!(
            direct.json_field("error").json_field("code"),
            "no_record",
            "{direct}"
        );
        let list = self
            .permission_call(
                token,
                "list_items",
                "hidden-list",
                json!({
                    "session_id": session, "kind": "memory",
                }),
            )
            .await;
        assert_eq!(list.json_field("ok"), &json!(true), "{list}");
        assert!(!list.to_string().contains(marker), "MCP list exposed draft");
    }

    async fn approve_fixture_memory(&self, token: &str, session: &str, record: &str) {
        self.review_memory(token, session, record, "initial").await;
        self.assert_hidden_memory(record, "approved fixture note", token, session)
            .await;
        self.decide_memory(record, "approve").await;
    }

    async fn review_memory(&self, token: &str, session: &str, approved: &str, round: &str) {
        let claim = self
            .permission_call(
                token,
                "claim_next",
                &format!("memory-review-{approved}-{round}"),
                json!({
                    "session_id": session, "record_id": approved,
                }),
            )
            .await;
        let step = claim
            .json_field("result")
            .json_field("step_id")
            .as_str()
            .unwrap();
        let verify = self
            .permission_call(
                token,
                "verify",
                &format!("memory-accept-{step}"),
                json!({
                    "session_id": session, "step_id": step, "decision": "accept", "note": "fixture",
                }),
            )
            .await;
        assert_eq!(verify.json_field("ok"), &json!(true), "{verify}");
    }

    async fn assert_memory_preview(&self, fixture: &Fixture) {
        let token = permission_token(fixture, "builder", "memory-builder", "code");
        for (domains, visible) in [(json!(["code"]), false), (json!(["code", "product"]), true)] {
            let task = self.file("catalog", "Preview scope", Some(domains)).await;
            let query_id = id(&task).replace('#', "%23");
            let path = format!("/v1/canon/preview?project=catalog&task={query_id}");
            let (status, body, _) = self.get(&path).await;
            assert_eq!(status, 200, "{body}");
            assert_eq!(body.contains("approved fixture note"), visible, "{body}");
            for marker in ["unapproved fixture note", "rejected fixture note"] {
                assert!(!body.contains(marker), "canon preview exposed {marker}");
            }
            let response = reqwest::Client::new()
                .get(format!("{}{path}", self.base))
                .bearer_auth(&token)
                .send()
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                200,
                "builder-token preview remains accessible"
            );
            let body = response.text().await.unwrap();
            assert!(
                !body.contains("approved fixture note"),
                "unscoped preview exposed memory"
            );
        }
    }

    async fn assert_memory_usage(&self) {
        for domain in ["code", "product"] {
            let (status, _, usage) = self
                .get(&format!(
                    "/v1/domains/usage?project=catalog&domain={domain}"
                ))
                .await;
            assert_eq!(status, 200, "{usage}");
            let runs: u64 = usage
                .json_field("days")
                .as_object()
                .unwrap()
                .values()
                .map(|day| day.json_field("runs").as_u64().unwrap())
                .sum();
            assert_eq!(runs, 3, "DN-130 credits the three memory runs to {domain}");
        }
    }

    async fn decide_memory(&self, record: &str, decision: &str) {
        let (_, _, inbox) = self.get("/v1/needs-you?project=catalog").await;
        let approval = array(&inbox, "approvals")
            .iter()
            .find(|row| row.json_field("record").json_field("id") == record)
            .unwrap();
        let approval_id = approval.json_field("id").as_str().unwrap();
        let decision = self
            .owner_post(
                &format!("/v1/approvals/{approval_id}/decide?project=catalog"),
                json!({
                    "decision": decision, "summary_hash": approval.json_field("summary_hash"),
                }),
            )
            .await;
        assert_eq!(decision.json_field("ok"), &json!(true), "{decision}");
    }
}

fn assert_memory_exports(fixture: &Fixture) {
    let store = fixture.store("catalog");
    let out = fixture.0.join("memory-export");
    let manifest =
        hboard::export::export_project(&store, "catalog", &out, None, "fixture", 0).unwrap();
    let records = std::fs::read_to_string(out.join("records.ndjson")).unwrap();
    assert!(
        records.contains("approved fixture note"),
        "approved memory appears in record export"
    );
    for (name, _, _) in manifest.files {
        let contents = std::fs::read_to_string(out.join(&name)).unwrap();
        for marker in [
            "unapproved fixture note",
            "pending revision fixture",
            "rejected fixture note",
        ] {
            assert!(!contents.contains(marker), "{name} exposed {marker}");
        }
    }
    let rows = hboard::export::eval_rows(&store, "catalog", "code", None, false).unwrap();
    assert!(
        rows.is_empty(),
        "rejected memory is omitted from evaluation export"
    );
}

#[tokio::test]
async fn memory_reads_require_approval_across_daemon_restart() {
    let fixture = Fixture::new("memory-persistence");
    let mut daemon = fixture.start().await;
    let token = permission_token(&fixture, "critic", "memory-critic", "code,product");
    let joined = daemon
        .permission_call(
            &token,
            "join",
            "memory-critic-join",
            json!({
                "role": "critic", "team": "design", "harness": "test", "model": "gpt",
            }),
        )
        .await;
    let session = joined
        .json_field("result")
        .json_field("session_id")
        .as_str()
        .unwrap();
    let draft = daemon.propose_memory("unapproved fixture note", None).await;
    let approved = daemon.propose_memory("approved fixture note", None).await;
    for (record, marker) in [
        (&draft, "unapproved fixture note"),
        (&approved, "approved fixture note"),
    ] {
        daemon
            .assert_hidden_memory(record, marker, &token, session)
            .await;
    }
    daemon
        .approve_fixture_memory(&token, session, &approved)
        .await;
    let rejected = daemon.propose_memory("rejected fixture note", None).await;
    daemon
        .review_memory(&token, session, &rejected, "initial")
        .await;
    daemon.decide_memory(&rejected, "decline").await;
    daemon.child.kill().await.unwrap();
    let mut daemon = fixture.start().await;
    daemon
        .assert_hidden_memory(&draft, "unapproved fixture note", &token, session)
        .await;
    daemon
        .assert_hidden_memory(&rejected, "rejected fixture note", &token, session)
        .await;
    daemon.assert_memory_usage().await;
    daemon.assert_memory_preview(&fixture).await;
    let url_id = approved.replace('#', "%23");
    let (_, _, document) = daemon
        .get(&format!("/v1/documents/{url_id}?project=catalog"))
        .await;
    assert_eq!(
        document.json_field("body"),
        "approved fixture note",
        "{document}"
    );
    let direct = daemon
        .permission_call(
            &token,
            "read_item",
            "approved-read",
            json!({
                "session_id": session, "record_id": approved,
            }),
        )
        .await;
    assert_eq!(
        direct.json_field("result").json_field("body"),
        "approved fixture note",
        "{direct}"
    );
    let list = daemon
        .permission_call(
            &token,
            "list_items",
            "approved-list",
            json!({
                "session_id": session, "kind": "memory",
            }),
        )
        .await;
    assert!(list.to_string().contains("approved fixture note"), "{list}");
    daemon
        .propose_memory("pending revision fixture", Some(&approved))
        .await;
    daemon
        .review_memory(&token, session, &approved, "revision")
        .await;
    let (_, text, document) = daemon
        .get(&format!("/v1/documents/{url_id}?project=catalog"))
        .await;
    assert_eq!(
        document.json_field("body"),
        "approved fixture note",
        "{document}"
    );
    assert!(!text.contains("pending revision fixture"), "{text}");
    assert_memory_exports(&fixture);
    daemon.child.kill().await.unwrap();
}
