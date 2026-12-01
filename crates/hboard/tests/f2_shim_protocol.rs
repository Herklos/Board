#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! F2.11: shim protocol version negotiation (spawned binary).

use hboard::JsonField;
use std::io::Write;
use std::process::{Command, Stdio};

fn exchange(lines: &[serde_json::Value]) -> Vec<serde_json::Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["mcp"])
        .env("HBOARD_TOKEN", "t")
        .env("HBOARD_URL", "http://127.0.0.1:1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for l in lines {
            let _ = writeln!(stdin, "{l}");
        }
    }
    let output = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

const REVISIONS: &[&str] = &[
    "2026-07-28",
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
];

#[test]
fn negotiates_client_version() {
    let out = exchange(&[
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
    ]);
    assert_eq!(
        out.first()
            .expect("in range")
            .json_field("result")
            .json_field("protocolVersion"),
        "2025-06-18"
    );
}

#[test]
fn unknown_version_gets_newest_supported() {
    let out = exchange(&[
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"1900-01-01"}}),
    ]);
    assert_eq!(
        out.first()
            .expect("in range")
            .json_field("result")
            .json_field("protocolVersion"),
        "2026-07-28"
    );
}

#[test]
fn unsupported_meta_version_gets_32022() {
    // _meta lives in params._meta (RequestParams._meta per the 2026-07-28 schema).
    let out = exchange(&[serde_json::json!({
        "jsonrpc":"2.0","id":1,"method":"tools/list",
        "params": {"_meta": {"io.modelcontextprotocol/protocolVersion": "1900-01-01"}}
    })]);
    assert_eq!(
        out.first()
            .expect("in range")
            .json_field("error")
            .json_field("code"),
        -32022
    );
    assert!(out
        .first()
        .expect("in range")
        .json_field("error")
        .json_field("data")
        .json_field("supported")
        .as_array()
        .unwrap()
        .contains(&serde_json::json!("2026-07-28")));
}

#[test]
fn meta_version_supported_is_served() {
    let out = exchange(&[serde_json::json!({
        "jsonrpc":"2.0","id":1,"method":"tools/list",
        "params": {"_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": {"name":"t","version":"0"}
        }}
    })]);
    assert!(
        out.first().expect("in range").get("result").is_some(),
        "supported version must be served"
    );
    assert!(out
        .first()
        .expect("in range")
        .json_field("result")
        .json_field("tools")
        .is_array());
}

#[test]
fn top_level_meta_is_ignored() {
    let out = exchange(&[serde_json::json!({
        "jsonrpc":"2.0","id":1,"method":"tools/list",
        "_meta": {"io.modelcontextprotocol/protocolVersion": "1900-01-01"}
    })]);
    assert!(
        out.first().expect("in range").get("result").is_some(),
        "top-level _meta must be ignored"
    );
}

#[test]
fn modern_results_carry_result_type_and_server_info() {
    for method in ["tools/list", "tools/call"] {
        let params = if method == "tools/call" {
            serde_json::json!({"name":"join","arguments":{}, "_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"}})
        } else {
            serde_json::json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"}})
        };
        let out = exchange(&[
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}),
        ]);
        assert_eq!(
            out.first()
                .expect("in range")
                .json_field("result")
                .json_field("resultType"),
            "complete",
            "{method} must carry resultType under 2026-07-28"
        );
        assert_eq!(
            out.first()
                .expect("in range")
                .json_field("result")
                .json_field("_meta")
                .json_field("io.modelcontextprotocol/serverInfo")
                .json_field("name"),
            "hboard"
        );
    }
}

#[test]
fn legacy_results_have_no_result_type() {
    let out = exchange(&[serde_json::json!({
        "jsonrpc":"2.0","id":1,"method":"tools/list",
        "params": {"_meta": {"io.modelcontextprotocol/protocolVersion": "2025-11-25"}}
    })]);
    assert!(out
        .first()
        .expect("in range")
        .json_field("result")
        .get("resultType")
        .is_none());
}

#[test]
fn server_discover_lists_supported_versions() {
    let out = exchange(&[
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"server/discover","params":{}}),
    ]);
    let versions = out
        .first()
        .expect("in range")
        .json_field("result")
        .json_field("supportedVersions")
        .as_array()
        .unwrap();
    for v in REVISIONS {
        assert!(
            versions.contains(&serde_json::json!(v)),
            "discover must list {v}"
        );
    }
    assert_eq!(
        out.first()
            .expect("in range")
            .json_field("result")
            .json_field("_meta")
            .json_field("io.modelcontextprotocol/serverInfo")
            .json_field("name"),
        "hboard"
    );
}

/// One test per supported revision covering initialize, tools/list, tools/call.
#[test]
fn initialize_list_call_per_revision() {
    for v in REVISIONS {
        let out = exchange(&[
            serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":v}}),
            serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            serde_json::json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"join","arguments":{}}}),
        ]);
        assert_eq!(out.len(), 3, "revision {v} must answer all three");
        assert_eq!(
            out.first()
                .expect("in range")
                .json_field("result")
                .json_field("protocolVersion"),
            *v
        );
        assert!(
            out.get(1)
                .expect("in range")
                .json_field("result")
                .json_field("tools")
                .as_array()
                .unwrap()
                .len()
                > 5
        );
        assert_eq!(
            out.get(2)
                .expect("in range")
                .json_field("result")
                .json_field("isError"),
            true
        ); // daemon down -> tool error, still a valid response
    }
}

#[test]
fn codex_comment_names_role() {
    // The codex TOML comment must name the role, not the skill.
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let tmp =
        std::env::temp_dir().join(format!("hboard-codex-{}", N.fetch_add(1, Ordering::SeqCst)));
    let dst = tmp.join(".hboard");
    let _ = std::fs::create_dir_all(&dst);
    let src =
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("examples/hboard");
    let _ = std::fs::create_dir_all(&dst);
    for entry in std::fs::read_dir(&src).unwrap() {
        let e = entry.unwrap();
        let _ = std::fs::copy(e.path(), dst.join(e.file_name()));
    }
    let out = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(["grants", "reviewer", "--harness", "codex"])
        .current_dir(&tmp)
        .output()
        .unwrap();
    let toml = String::from_utf8_lossy(&out.stdout);
    assert!(
        toml.contains("role 'reviewer'"),
        "comment must name the role: {}",
        toml.lines().next().unwrap_or("")
    );
    assert!(!toml.contains("role 'verify'"), "must not name the skill");
    let _ = std::fs::remove_dir_all(&tmp);
}
