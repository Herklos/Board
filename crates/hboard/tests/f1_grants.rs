#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! F1.2: grants generated from roles.yaml.

use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use std::collections::HashMap;

// Reimplement the generator logic check via the binary output is brittle in unit
// tests; instead test through the library function by calling the binary.
fn run_grants(role_name: &str, harness: &str, hboard_dir: &std::path::Path) -> String {
    let bin = env!("CARGO_BIN_EXE_hboard");
    let out = std::process::Command::new(bin)
        .args(["grants", role_name, "--harness", harness])
        .current_dir(hboard_dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn example_dir(test_name: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let tmp = std::env::temp_dir().join(format!("hboard-grants-{test_name}-{n}"));
    let dst = tmp.join(".hboard");
    if dst.exists() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    let _ = std::fs::create_dir_all(&dst);
    copy_dir(
        &std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("examples/hboard"),
        &dst,
    );
    tmp
}

fn copy_dir(src: &std::path::Path, dst: &std::path::Path) {
    let _ = std::fs::create_dir_all(dst);
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let to = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            let _ = std::fs::copy(entry.path(), &to);
        }
    }
}

#[test]
fn generated_reviewer_cannot_write() {
    let json: serde_json::Value = serde_json::from_str(&run_grants(
        "reviewer",
        "claude-code",
        &example_dir("generated_reviewer_cannot_write"),
    ))
    .unwrap();
    let deny = json
        .json_field("permissions")
        .json_field("deny")
        .as_array()
        .unwrap();
    let allow = json
        .json_field("permissions")
        .json_field("allow")
        .as_array()
        .unwrap();
    assert!(deny.iter().any(|d| d == "Edit"), "reviewer must deny Edit");
    assert!(
        !allow
            .iter()
            .any(|a| a.as_str().unwrap().starts_with("Edit")),
        "reviewer must not allow Edit"
    );
}

#[test]
fn builder_has_no_bare_bash() {
    let json: serde_json::Value = serde_json::from_str(&run_grants(
        "builder",
        "claude-code",
        &example_dir("builder_has_no_bare_bash"),
    ))
    .unwrap();
    let allow = json
        .json_field("permissions")
        .json_field("allow")
        .as_array()
        .unwrap();
    assert!(!allow.iter().any(|a| a == "Bash"), "no bare Bash");
    assert!(
        allow
            .iter()
            .any(|a| a.as_str().unwrap().starts_with("Bash(")),
        "scoped Bash expected"
    );
    // Worktree-scoped Edit.
    assert!(allow
        .iter()
        .any(|a| a.as_str().unwrap().starts_with("Edit(")));
}

#[test]
fn unknown_role_is_an_error() {
    let bin = env!("CARGO_BIN_EXE_hboard");
    let out = std::process::Command::new(bin)
        .args(["grants", "ghost", "--harness", "claude-code"])
        .current_dir(example_dir("unknown_role_is_an_error"))
        .output()
        .unwrap();
    assert!(!out.status.success());
}

#[test]
fn codex_config_has_mcp_block() {
    let toml = run_grants(
        "builder",
        "codex",
        &example_dir("codex_config_has_mcp_block"),
    );
    assert!(toml.contains("[mcp_servers.hboard]"));
    assert!(toml.contains("command = \"hboard\""));
    assert!(toml.contains("env_vars = [\"HBOARD_TOKEN\", \"HBOARD_URL\", \"HBOARD_PROJECT\"]"));
}

#[test]
fn examples_roles_all_generate() {
    let cfg = BoardConfig::load(&example_dir("examples_roles_all_generate")).unwrap();
    for name in cfg.roles.roles.keys() {
        let out = run_grants(
            name,
            "claude-code",
            &example_dir("examples_roles_all_generate"),
        );
        assert!(
            serde_json::from_str::<serde_json::Value>(&out).is_ok(),
            "role {name} must generate valid JSON"
        );
    }
    let _ = HashMap::<String, String>::new();
}
