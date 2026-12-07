#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! F2.7: grants fully derived from roles.yaml, with golden files.

use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn stage(test_name: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let tmp = std::env::temp_dir().join(format!("hboard-f2grants-{test_name}-{n}"));
    let dst = tmp.join(".hboard");
    if dst.exists() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    let _ = std::fs::create_dir_all(&dst);
    let src =
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("examples/hboard");
    copy_dir(&src, &dst);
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

fn run_grants(dir: &std::path::Path, role: &str, harness: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["grants", role, "--harness", harness])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn allow_list(json: &serde_json::Value) -> Vec<String> {
    json.json_field("permissions")
        .json_field("allow")
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn builder_lacks_verify() {
    let dir = stage("builder_lacks_verify");
    let json: serde_json::Value =
        serde_json::from_str(&run_grants(&dir, "builder", "claude-code")).unwrap();
    let allow = allow_list(&json);
    assert!(allow.iter().any(|a| a == "mcp__hboard__submit"));
    assert!(!allow.iter().any(|a| a == "mcp__hboard__verify"));
}

#[test]
fn claude_reviewer_advertises_lease_based_submit() {
    let dir = stage("claude_reviewer_advertises_lease_based_submit");
    let json: serde_json::Value =
        serde_json::from_str(&run_grants(&dir, "reviewer", "claude-code")).unwrap();
    let allow = allow_list(&json);
    assert!(allow.iter().any(|a| a == "mcp__hboard__verify"));
    assert!(allow.iter().any(|a| a == "mcp__hboard__submit"));
}

#[test]
fn reviewer_can_run_check_command() {
    let dir = stage("reviewer_can_run_check_command");
    let json: serde_json::Value =
        serde_json::from_str(&run_grants(&dir, "reviewer", "claude-code")).unwrap();
    let allow = allow_list(&json);
    // check comes from roles.yaml: reviewer check = "cargo test"
    assert!(
        allow.iter().any(|a| a == "Bash(cargo test)"),
        "allow was {allow:?}"
    );
    assert!(!allow.iter().any(|a| a == "Bash"));
}

#[test]
fn codex_reviewer_has_verify() {
    let dir = stage("codex_reviewer_has_verify");
    let toml = run_grants(&dir, "reviewer", "codex");
    assert!(toml.contains("mcp__hboard__verify") || toml.contains("\"verify\""));
    assert!(!toml.contains("\"submit\""));
}

#[test]
fn codex_mcp_config_is_toml_not_json() {
    // C11: `hboard mcp-config --harness codex` prints a TOML
    // [mcp_servers.hboard] block, not a JSON document.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["mcp-config", "--harness", "codex"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(s.contains("[mcp_servers.hboard]"), "not TOML: {s}");
    assert!(s.contains("command = \"hboard\""));
    assert!(s.contains("env_vars = [\"HBOARD_TOKEN\""));
    assert!(!s.trim_start().starts_with('{'), "still JSON: {s}");
    // The claude-code twin stays JSON (.mcp.json).
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["mcp-config", "--harness", "claude-code"])
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout).to_string();
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    assert_eq!(
        v.json_field("mcpServers")
            .json_field("hboard")
            .json_field("command"),
        "hboard"
    );
}

#[test]
fn codex_output_is_toml_with_enabled_tools_in_server_table() {
    let dir = stage("codex_toml");
    let toml = run_grants(&dir, "builder", "codex");
    assert!(toml.contains("[mcp_servers.hboard]"));
    // enabled_tools must be inside the server table, not top-level.
    let server_section = toml.split("[mcp_servers.hboard]").nth(1).unwrap();
    assert!(server_section.contains("enabled_tools = ["));
    assert!(server_section.contains("command = \"hboard\""));
}

#[test]
fn golden_files_match() {
    let dir = stage("golden");
    let cfg = BoardConfig::load(&dir.join(".hboard")).unwrap();
    for role in cfg.roles.roles.keys() {
        for harness in ["claude-code", "codex"] {
            let golden_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
                "tests/golden/{}.{}",
                role,
                if harness == "claude-code" {
                    "json"
                } else {
                    "toml"
                }
            ));
            let out = run_grants(&dir, role, harness);
            if golden_path.exists() {
                let golden = std::fs::read_to_string(&golden_path).unwrap();
                assert_eq!(
                    out.trim(),
                    golden.trim(),
                    "golden mismatch for {role} {harness}"
                );
            } else {
                panic!("missing golden file {}", golden_path.display());
            }
        }
    }
}
