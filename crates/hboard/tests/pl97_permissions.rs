//! Baseline permissions of shipped configurations.

#![allow(
    clippy::unwrap_used,
    reason = "snapshot failures should panic in tests"
)]

use hboard_core::config::workflows::BoardConfig;
use serde_json::{json, Value};
use std::path::Path;

#[test]
fn shipped_permissions_match_snapshot() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut snapshot = serde_json::Map::new();
    for dir in [".hboard", "examples/hboard"] {
        let board = BoardConfig::load(&root.join(dir)).unwrap();
        let mut roles = serde_json::Map::new();
        for (name, role) in &board.roles.roles {
            let tools = hboard::board_tools_for(role);
            roles.insert(
                name.clone(),
                json!({
                    "skill": role.skill,
                    "tools": role.tools,
                    "board_tools": tools,
                    "reads": role.reads,
                    "writes": role.writes,
                    "independent_of": role.independent_of,
                    "worktree": role.worktree,
                    "harness_permissions": hboard::grants::grants_claude_code(role)["permissions"],
                }),
            );
        }
        snapshot.insert(dir.to_owned(), Value::Object(roles));
    }
    let actual = serde_json::to_string_pretty(&snapshot).unwrap() + "\n";
    assert_eq!(
        include_str!("../../../docs/PL97_PERMISSION_SNAPSHOT.json"),
        actual
    );
}
