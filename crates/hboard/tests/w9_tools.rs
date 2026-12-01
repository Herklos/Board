#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! W9: the shim's tools/list and the generated grants share one source
//! (`hboard_mcp::tools::TOOLS`). This test fails if a `board_tools_for` tool is
//! missing from tools/list, or a tools/list tool is missing from the table.

use hboard::board_tools_for;
use hboard::JsonField;
use hboard_mcp::tools::{listed_tool_names, tool_names};
use std::io::Write;
use std::process::{Command, Stdio};

fn shim_tool_names() -> Vec<String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["mcp"])
        .env("HBOARD_TOKEN", "w9-test-token")
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(
            stdin,
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{{\"protocolVersion\":\"2024-11-05\",\"capabilities\":{{}},\"clientInfo\":{{\"name\":\"t\",\"version\":\"0\"}}}}}}"
        )
        .unwrap();
        writeln!(
            stdin,
            "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{{}}}}"
        )
        .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let line = stdout
        .lines()
        .find(|l| l.contains("\"id\":2"))
        .expect("tools/list reply");
    let v: serde_json::Value = serde_json::from_str(line).unwrap();
    v.json_field("result")
        .json_field("tools")
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.json_field("name").as_str().unwrap().to_string())
        .collect()
}

#[test]
fn tools_list_matches_the_shared_table() {
    // Default run (no HBOARD_EXPERIMENTAL): exactly the non-experimental tools.
    let listed = shim_tool_names();
    let table = listed_tool_names();
    assert_eq!(
        listed, table,
        "tools/list must be exactly the non-experimental hboard_mcp::tools::TOOLS"
    );
    assert!(
        listed.iter().any(|n| n == "add_fact"),
        "add_fact must be in tools/list"
    );
    assert!(
        !listed.iter().any(|n| n.starts_with("landing_")),
        "experimental landing tools must be hidden without HBOARD_EXPERIMENTAL=1"
    );
}

#[test]
fn every_granted_tool_is_in_tools_list() {
    let listed = shim_tool_names();
    let examples =
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("examples/hboard");
    let roles: hboard_core::config::workflows::RolesFile = {
        let text = std::fs::read_to_string(examples.join("roles.yaml")).unwrap();
        serde_yaml::from_str(&text).unwrap()
    };
    for (role_name, role) in &roles.roles {
        for tool in board_tools_for(role) {
            assert!(
                listed.contains(&tool),
                "role {role_name} is granted {tool} but tools/list does not list it"
            );
        }
    }
    // Inverse: every tools/list name comes from the shared table, and every
    // table name that any role can be granted is covered above.
    for name in &listed {
        assert!(
            tool_names().contains(&name.as_str()),
            "tools/list has {name} which is not in hboard_mcp::tools::TOOLS"
        );
    }
}
