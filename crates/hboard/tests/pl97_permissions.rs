//! Baseline permissions of shipped configurations.

#![allow(
    clippy::unwrap_used,
    reason = "snapshot failures should panic in tests"
)]

use hboard_core::config::workflows::{role_class, BoardConfig, RoleClass};
use serde_json::{json, Value};
use std::path::Path;

#[test]
fn role_class_is_optional_and_invalid_values_have_a_config_error() {
    let dir = std::env::temp_dir().join(format!("hboard-role-class-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("roles.yaml");
    for (field, expected) in [
        ("", None),
        (", class: manager", Some(RoleClass::Manager)),
        (", class: executor", Some(RoleClass::Executor)),
        (", class: validator", Some(RoleClass::Validator)),
    ] {
        std::fs::write(&file, format!("roles: {{example: {{skill: plan{field}}}}}")).unwrap();
        let board = BoardConfig::load(&dir).unwrap();
        assert_eq!(
            board.roles.roles.get("example").map(role_class),
            Some(expected)
        );
    }
    for invalid in ["administrator", "[]"] {
        std::fs::write(
            &file,
            format!("roles: {{example: {{skill: plan, class: {invalid}}}}}"),
        )
        .unwrap();
        let error = BoardConfig::load(&dir).unwrap_err();
        assert!(error.starts_with("E-CFG-078:"), "{error}");
        assert!(error.contains("omit class"), "{error}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_shipped_role_has_a_class() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for dir in [".hboard", "examples/hboard"] {
        let board = BoardConfig::load(&root.join(dir)).unwrap();
        for (name, role) in &board.roles.roles {
            assert!(
                role_class(role).is_some(),
                "{dir}: role {name} has no class"
            );
        }
    }
}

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
                    "harness_permissions": hboard::grants::grants_claude_code(role).get("permissions").unwrap(),
                }),
            );
        }
        snapshot.insert(dir.to_owned(), Value::Object(roles));
    }
    let mut actual = serde_json::to_string_pretty(&snapshot).unwrap();
    actual.push('\n');
    assert_eq!(
        include_str!("../../../docs/PL97_PERMISSION_SNAPSHOT.json"),
        actual
    );
}
