//! The single source of truth for `HBoard`'s board tools.
//!
//! The MCP shim's `tools/list` is derived from `TOOLS` here, and the hboard
//! binary imports this table to generate the per-role harness grant files
//! (the role-gate mapping itself lives in the hboard crate), so the two can
//! never drift apart. The shim does no per-role filtering.

use serde_json::{json, Value};

/// Which role-tool category grants a board tool in generated harness files.
/// Interpreted by the hboard crate, not by the shim.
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
    /// Roles that list `coordinate` in `roles.yaml` get these tools.
    /// Shipped examples leave it unassigned.
    Coordinate,
    /// Work-loop tools. Omitted from generated grants so existing files stay
    /// byte-identical. The daemon still accepts them for every role.
    Loop,
    /// Roles that have `write` and a product kind in `writes`.
    Product,
}

/// One board tool: name, role gate, description, and whether it is
/// experimental (listed only when `HBOARD_EXPERIMENTAL=1`).
#[derive(Debug, Clone, Copy)]
pub struct ToolSpec {
    /// Tool name, also the daemon route.
    pub name: &'static str,
    /// Which role category grants this tool.
    pub gate: ToolGate,
    /// Text shown in `tools/list`.
    pub description: &'static str,
    /// Listed only when `HBOARD_EXPERIMENTAL=1`.
    pub experimental: bool,
}

/// Order is the tools/list order.
pub const TOOLS: &[ToolSpec] = &[
    ToolSpec {
        name: "join",
        gate: ToolGate::All,
        description: "Join the board. Call this first; keep the session id.",
        experimental: false,
    },
    ToolSpec {
        name: "claim_next",
        gate: ToolGate::All,
        description: "Claim the next queued step for your role and team. An empty claim has step_id null and reason blocked_by:<clause>, no_team_match, awaiting_human_gate, or no_work, limited to your role, project, and team.",
        experimental: false,
    },
    ToolSpec {
        name: "heartbeat",
        gate: ToolGate::All,
        description: "Renew the lease of a step you hold.",
        experimental: false,
    },
    ToolSpec {
        name: "request_approval",
        gate: ToolGate::All,
        description: "Ask a person to approve. For a held papercut triage step, give the triage summary. A suggested fix goes to the owner, and an observation closes. Never approve yourself.",
        experimental: false,
    },
    ToolSpec {
        name: "record_learning",
        gate: ToolGate::All,
        description: "Record a learning.",
        experimental: false,
    },
    ToolSpec {
        name: "report_papercut",
        gate: ToolGate::All,
        description: "Report friction in a skill or step. Summarize in your own words. Never paste prompts, tool arguments, file contents or secrets. The daily limit per session defaults to 20 and resets at midnight UTC.",
        experimental: false,
    },
    ToolSpec {
        name: "read_item",
        gate: ToolGate::All,
        description: "Read one record with its verdicts and questions.",
        experimental: false,
    },
    ToolSpec {
        name: "list_items",
        gate: ToolGate::All,
        description: "List records by kind, status or team.",
        experimental: false,
    },
    ToolSpec {
        name: "add_fact",
        gate: ToolGate::All,
        description: "Record a typed judgement fact on a record.",
        experimental: false,
    },
    ToolSpec {
        name: "ask",
        gate: ToolGate::All,
        description: "Ask a question about the step you hold. It stays leased.",
        experimental: true,
    },
    ToolSpec {
        name: "answer_question",
        gate: ToolGate::Coordinate,
        description: "Answer an open question. Requires the coordinate grant.",
        experimental: true,
    },
    ToolSpec {
        name: "pass_up",
        gate: ToolGate::Coordinate,
        description: "Pass an open question to the person. Requires the coordinate grant.",
        experimental: true,
    },
    ToolSpec {
        name: "submit",
        gate: ToolGate::Write,
        description: "Submit a commit for a step you hold.",
        experimental: false,
    },
    ToolSpec {
        name: "verify",
        gate: ToolGate::Test,
        description: "Verify a submitted step: accept, reject or blocked.",
        experimental: false,
    },
    ToolSpec {
        name: "propose_document",
        gate: ToolGate::Product,
        description: "Propose a product document draft for the product-change workflow.",
        experimental: false,
    },
    ToolSpec {
        name: "landing_acquire",
        gate: ToolGate::Landing,
        description: "Take the per-trunk landing lease for one accepted record.",
        experimental: true,
    },
    ToolSpec {
        name: "landing_record",
        gate: ToolGate::Landing,
        description: "Record a landing proof for the accepted step the run reached last: landed (checked against git on the daemon) or conflict (the step is reopened with the failure).",
        experimental: true,
    },
    ToolSpec {
        name: "peek_work",
        gate: ToolGate::Loop,
        description: "Report claimable work for this session without leasing it.",
        experimental: true,
    },
    ToolSpec {
        name: "wait_for_work",
        gate: ToolGate::Loop,
        description: "Wait until claimable work appears or the wait ends.",
        experimental: true,
    },
];

/// Names of every board tool, in table order.
#[must_use]
pub fn tool_names() -> Vec<&'static str> {
    TOOLS.iter().map(|t| t.name).collect()
}

/// Names of the tools the shim lists by default (experimental tools excluded).
#[must_use]
pub fn listed_tool_names() -> Vec<&'static str> {
    TOOLS
        .iter()
        .filter(|t| !t.experimental)
        .map(|t| t.name)
        .collect()
}

/// Whether experimental tools are listed (`HBOARD_EXPERIMENTAL=1`).
#[must_use]
pub fn experimental_enabled() -> bool {
    std::env::var("HBOARD_EXPERIMENTAL").is_ok_and(|v| v == "1")
}

fn props(p: &Value) -> Value {
    json!({ "type": "object", "properties": p })
}

fn papercut_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "session_id": {"type":"string"},
            "record_id": {"type":"string", "description":"Active item held by this session. Required when multiple items are held."},
            "skill_or_step": {"type":"string", "maxLength":1000},
            "what_happened": {"type":"string", "maxLength":1000},
            "context": {"type":"string", "maxLength":1000},
            "suggested_fix": {"type":"string", "maxLength":1000},
            "severity": {"type":"string", "enum":["low","medium","high"]}
        },
        "required": ["session_id","skill_or_step","what_happened","context","severity"]
    })
}

/// Full MCP tool definitions for `tools/list`, built from `TOOLS`.
/// Experimental tools are included only when `include_experimental` is set
/// (the shim sets it from `HBOARD_EXPERIMENTAL=1`).
#[must_use]
pub fn board_tool_definitions(include_experimental: bool) -> Vec<Value> {
    let schema = |name: &str| -> Value {
        match name {
            "join" => props(&json!({
                "harness": {"type":"string"}, "model": {"type":"string"}, "model_family": {"type":"string"},
                "team": {"type":"string"}, "role": {"type":"string"},
                "skill": {"type":"object", "required":["name","digest"], "additionalProperties":false, "properties":{"name":{"type":"string","pattern":"^[A-Za-z0-9_-]{1,64}$"},"digest":{"type":"string","pattern":"^[A-Fa-f0-9]{64}$"}}},
                "domains": {"type":"array", "items":{"type":"string"}, "minItems":1},
                "os": {"type":"string"}, "arch": {"type":"string"}, "harness_version": {"type":"string"},
                "tokens_input": {"type":"integer"}, "tokens_output": {"type":"integer"}
            })),
            "claim_next" | "read_item" => props(&json!({
                "session_id": {"type":"string"}, "record_id": {"type":"string"}
            })),
            "heartbeat" => props(&json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"},
                "tokens_input": {"type":"integer"}, "tokens_output": {"type":"integer"}
            })),
            "submit" => props(&json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"},
                "commit": {"type":"string"}, "evidence": {"type":"string"}
            })),
            "verify" => props(&json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"}, "decision": {"type":"string"},
                "note": {"type":"string"}, "reason_code": {"type":"string"}, "failing_clause": {"type":"string"}
            })),
            "propose_document" => props(&json!({
                "session_id": {"type":"string"}, "kind": {"type":"string"}, "body": {"type":"string"},
                "fields": {"type":"object"}, "record_id": {"type":"string"}
            })),
            "request_approval" => props(&json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"}, "summary": {"type":"string"}
            })),
            "report_papercut" => papercut_schema(),
            "record_learning" => props(&json!({
                "session_id": {"type":"string"}, "text": {"type":"string"}, "record_id": {"type":"string"}
            })),
            "add_fact" => props(&json!({
                "session_id": {"type":"string"}, "record_id": {"type":"string"},
                "kind": {"type":"string"}, "text": {"type":"string"}, "supersedes": {"type":"string"}
            })),
            "ask" => props(&json!({
                "session_id": {"type":"string"}, "step_id": {"type":"string"},
                "question": {"type":"string"}
            })),
            "answer_question" => props(&json!({
                "session_id": {"type":"string"}, "question_id": {"type":"string"},
                "answer": {"type":"string"}
            })),
            "pass_up" => props(&json!({
                "session_id": {"type":"string"}, "question_id": {"type":"string"},
                "note": {"type":"string"}
            })),
            "list_items" => props(&json!({
                "session_id": {"type":"string"}, "kind": {"type":"string"}, "status": {"type":"string"},
                "team": {"type":"string"}, "limit": {"type":"number"}
            })),
            "landing_acquire" => props(&json!({
                "session_id": {"type":"string"}, "record_id": {"type":"string"}, "trunk": {"type":"string"}
            })),
            "landing_record" => json!({
                "type": "object",
                "properties": {
                    "session_id": {"type":"string"},
                    "step_id": {"type":"string"},
                    "trunk_sha": {"type":"string", "pattern":"^[0-9a-f]{40,64}$"},
                    "tree_sha": {"type":"string", "pattern":"^[0-9a-f]{40,64}$"},
                    "check": {"type":"object", "required": ["command", "exit_code"], "properties": {
                        "command": {"type":"string"}, "exit_code": {"type":"integer"}}},
                    "result": {"type":"string", "enum": ["landed", "conflict"]},
                    "detail": {"type":"string"}
                },
                "required": ["session_id", "step_id", "result"],
                "if": {"properties": {"result": {"const": "landed"}}},
                "then": {"required": ["trunk_sha", "tree_sha", "check"]}
            }),
            "peek_work" => props(&json!({ "session_id": {"type":"string"} })),
            "wait_for_work" => props(&json!({
                "session_id": {"type":"string"}, "seconds": {"type":"number"}
            })),
            other => props(&json!({ "session_id": {"type":"string"}, "_unknown": other })),
        }
    };
    TOOLS
        .iter()
        .filter(|t| include_experimental || !t.experimental)
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": schema(t.name),
            })
        })
        .collect()
}
