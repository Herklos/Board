#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! PL-12: content routing codes. Each fixture asserts the `file:line: message` text.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use hboard_core::config::routing::{route_views, validate_routing, AdapterCatalog, AdapterProfile};
use hboard_core::config::DaemonConfig;
use hboard_core::store::content::{sqlite_content_capabilities, ContentCapabilities};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("hboard-route-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn problems(yaml: &str, catalog: &AdapterCatalog) -> Vec<String> {
    let dir = temp_dir("yaml");
    let path = dir.join("daemon.yaml");
    std::fs::write(&path, yaml).unwrap();
    let cfg = DaemonConfig::load(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let file = path.display().to_string();
    validate_routing(&file, &text, &cfg, catalog)
        .into_iter()
        .map(|problem| format!("{}:{}: {}", problem.file, problem.line, problem.message))
        .collect()
}

fn assert_one(yaml: &str, catalog: &AdapterCatalog, message: &str) {
    let found = problems(yaml, catalog);
    assert_eq!(found.len(), 1, "{found:?}");
    let line = found.first().unwrap();
    let printed = line
        .split_once(": ")
        .map_or(line.as_str(), |(_, rest)| rest);
    assert_eq!(printed, message, "{line}");
    let (file, rest) = line.split_once(':').unwrap();
    let (number, _) = rest.split_once(':').unwrap();
    let source = std::fs::read_to_string(file).unwrap();
    let reported: usize = number.parse().unwrap();
    let body = source.lines().nth(reported.saturating_sub(1)).unwrap_or("");
    assert!(
        !body.trim().is_empty(),
        "reported line {reported} is empty in {line}"
    );
}

fn yaml_with(header: &str, body: &str) -> String {
    let mut yaml = header.to_string();
    yaml.push_str(body);
    yaml
}

fn project(adapter: &str, content: &str) -> String {
    format!(
        "projects:\n  - name: demo\n    repo_path: .\n    trunk: main\n    adapter: {adapter}\n    db_path: board.db\n{content}"
    )
}

fn fake_catalog(transactions: bool, capabilities: ContentCapabilities) -> AdapterCatalog {
    let mut catalog = AdapterCatalog::builtin();
    catalog.register(
        "fake",
        AdapterProfile {
            built: true,
            transactions,
            capabilities,
        },
    );
    catalog
}

#[test]
fn missing_content_section_uses_sqlite() {
    let yaml = project("sqlite", "");
    let found = problems(&yaml, &AdapterCatalog::builtin());
    assert!(found.is_empty(), "{found:?}");
    let dir = temp_dir("views");
    let path = dir.join("daemon.yaml");
    std::fs::write(&path, &yaml).unwrap();
    let cfg = DaemonConfig::load(&path).unwrap();
    let project = cfg.projects.first().unwrap();
    let views = route_views(project, &cfg);
    let view = views.first().unwrap();
    assert_eq!(views.len(), 1);
    assert_eq!(view.group, "default");
    assert_eq!(view.adapter, "sqlite");
    assert!(view.capabilities.contains(&"durable_write"));
    assert!(view.capabilities.contains(&"markdown_body"));
    assert!(view.capabilities.contains(&"typed_links"));
    assert!(!view.capabilities.contains(&"external_edit_detection"));
}

#[test]
fn unknown_adapter_name() {
    let yaml = project("sqlite", "    content:\n      roadmap: ghost\n");
    assert_one(
        &yaml,
        &AdapterCatalog::builtin(),
        "E-CFG-050: unknown adapter 'ghost'",
    );
}

#[test]
fn capability_refusal() {
    let mut caps = sqlite_content_capabilities();
    caps.typed_links = false;
    let yaml = yaml_with(
        "adapters:\n  notes:\n    type: fake\n",
        &project("sqlite", "    content:\n      roadmap: notes\n"),
    );
    assert_one(
        &yaml,
        &fake_catalog(true, caps),
        "E-CFG-051: adapter 'notes' lacks typed_links required by 'roadmap'",
    );
}

#[test]
fn engine_adapter_without_transactions() {
    let yaml = yaml_with(
        "adapters:\n  remote:\n    type: fake\n",
        &project("remote", ""),
    );
    assert_one(
        &yaml,
        &fake_catalog(false, sqlite_content_capabilities()),
        "E-CFG-052: engine adapter 'remote' does not report transactions",
    );
}

#[test]
fn credential_written_in_the_file() {
    let yaml = "adapters:\n  notes:\n    type: sqlite\n    api_key: literal-secret\n";
    assert_one(
        yaml,
        &AdapterCatalog::builtin(),
        "E-CFG-053: credential 'api_key' is written in the file; use an environment variable name",
    );
}

#[test]
fn environment_variable_name_is_allowed() {
    let yaml = "adapters:\n  notes:\n    type: sqlite\n    api_key_env: ANYTYPE_KEY\n";
    let found = problems(yaml, &AdapterCatalog::builtin());
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn content_group_names_an_unknown_kind() {
    let yaml = project("sqlite", "    content:\n      task: sqlite\n");
    assert_one(
        &yaml,
        &AdapterCatalog::builtin(),
        "E-CFG-054: content group 'task' names a kind that does not exist",
    );
}

#[test]
fn adapter_type_is_not_built() {
    let yaml = yaml_with(
        "adapters:\n  remote:\n    type: anytype\n",
        &project("remote", ""),
    );
    assert_one(
        &yaml,
        &AdapterCatalog::builtin(),
        "E-CFG-055: adapter type 'anytype' is not built",
    );
}
