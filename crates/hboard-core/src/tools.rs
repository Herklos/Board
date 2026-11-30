//! The single source of truth for HBoard's board tools.
//!
//! Both the MCP shim's `tools/list` and the generated harness grant files
//! (`board_tools_for`) are derived from `TOOLS` here, so the two can never
//! drift apart. The shim lists every tool; it does no per-role filtering.

use crate::config::workflows::Role;
use serde_json::{json, Value};

/// Which role-tool category grants a board tool in generated harness files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolGate {
    /// Every role gets it.
    All,
    /// Roles with `write` (builder) get it.
    Write,
    /// Roles with `test` (reviewer) get it.
    Test,
    /// Landing tools (M4, experimental): not granted to any role today.
    Landing,
}

/// (name, gate, description). Order is the tools/list order.
pub const TOOLS: &[(&str, ToolGate, &str)] = &[
    (
        "join",
        ToolGate::All,
        "Join the board. Call this first; keep the session id.",
    ),
    (
        "claim_next",
        ToolGate::All,
        "Claim the next queued step for your role and team.",
    ),
    (
        "heartbeat",
        ToolGate::All,
        "Renew the lease of a step you hold.",
    ),
    (
        "request_approval",
        ToolGate::All,
        "Ask a person to approve. Never approve yourself.",
    ),
    ("record_learning", ToolGate::All, "Record a learning."),
    (
        "read_item",
        ToolGate::All,
        "Read one record with its verdicts.",
    ),
    (
        "list_items",
        ToolGate::All,
        "List records by kind, status or team.",
    ),
    (
        "add_fact",
        ToolGate::All,
        "Record a typed judgement fact on a record.",
    ),
    (
        "submit",
        ToolGate::Write,
        "Submit a commit for a step you hold.",
    ),
    (
        "verify",
        ToolGate::Test,
        "Verify a submitted step: accept, reject or blocked.",
    ),
    (
        "landing_acquire",
        ToolGate::Landing,
        "Take the per-trunk landing lease for one accepted record.",
    ),
    (
        "landing_record",
        ToolGate::Landing,
        "Record the landing of one accepted record on a trunk.",
    ),
];

/// Names of every board tool, in order.
pub fn tool_names() -> Vec<&'static str> {
    TOOLS.iter().map(|(n, _, _)| *n).collect()
}

/// The documented mapping from a role's tool grants to board tools:
/// `write` -> submit, `test` -> verify, neither -> neither (planner);
/// every role gets the `All` tools. Landing tools are granted to no role today.
pub fn board_tools_for(role: &Role) -> Vec<String> {
    TOOLS
        .iter()
        .filter(|(_, gate, _)| match gate {
            ToolGate::All => true,
            ToolGate::Write => role.tools.iter().any(|t| t == "write"),
            ToolGate::Test => role.tools.iter().any(|t| t == "test"),
            ToolGate::Landing => false,
        })
        .map(|(n, _, _)| n.to_string())
        .collect()
}

fn props(p: Value) -> Value {
    json!({ "type": "object", "properties": p })
}

/// Full MCP tool definitions for `tools/list`, built from `TOOLS`.
pub fn board_tool_definitions() -> Vec<Value> {
    let schema = |name: &str| -> Value {
        match name {
            "join" => props(json!({
                "harness": {"type":"string"}, "model": {"type":"string"}, "model_family": {"type":"string"},
                "team": {"type":"string"}, "role": {"type":"string"}
            })),
            "claim_next" => props(json!({
                "session_id": {"type":"string"}, "record_id": {"type":"string"}
            })),
            "heartbeat" => props(json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"}
            })),
            "submit" => props(json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"},
                "commit": {"type":"string"}, "evidence": {"type":"string"}
            })),
            "verify" => props(json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"}, "decision": {"type":"string"},
                "note": {"type":"string"}, "reason_code": {"type":"string"}, "failing_clause": {"type":"string"}
            })),
            "request_approval" => props(json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"}, "summary": {"type":"string"}
            })),
            "record_learning" => props(json!({
                "session_id": {"type":"string"}, "text": {"type":"string"}, "record_id": {"type":"string"}
            })),
            "add_fact" => props(json!({
                "session_id": {"type":"string"}, "record_id": {"type":"string"},
                "kind": {"type":"string"}, "text": {"type":"string"}, "supersedes": {"type":"string"}
            })),
            "read_item" => props(json!({
                "session_id": {"type":"string"}, "record_id": {"type":"string"}
            })),
            "list_items" => props(json!({
                "session_id": {"type":"string"}, "kind": {"type":"string"}, "status": {"type":"string"},
                "team": {"type":"string"}, "limit": {"type":"number"}
            })),
            "landing_acquire" => props(json!({
                "session_id": {"type":"string"}, "record_id": {"type":"string"}, "trunk": {"type":"string"}
            })),
            "landing_record" => props(json!({
                "session_id": {"type":"string"}, "record_id": {"type":"string"},
                "trunk": {"type":"string"}, "landed_commit": {"type":"string"}
            })),
            other => props(json!({ "session_id": {"type":"string"}, "_unknown": other })),
        }
    };
    TOOLS
        .iter()
        .map(|(name, _, desc)| {
            json!({
                "name": name,
                "description": desc,
                "inputSchema": schema(name),
            })
        })
        .collect()
}
