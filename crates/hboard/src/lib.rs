//! hboard: the daemon binary crate. Thin glue over hboard-core, hboard-sqlite, hboard-mcp.

pub mod api;
pub mod store;
pub mod web;

/// Documented mapping from a role's tool grants to board tools, using the
/// shared table in hboard-mcp (`hboard_mcp::tools::TOOLS`) so the shim's
/// tools/list and the generated grants share one source:
/// `write` -> submit, `test` -> verify, neither -> neither (planner);
/// every role gets the `All` tools. Landing tools are granted to no role today.
pub fn board_tools_for(role: &hboard_core::config::workflows::Role) -> Vec<String> {
    use hboard_mcp::tools::{ToolGate, TOOLS};
    TOOLS
        .iter()
        .filter(|t| match t.gate {
            ToolGate::All => true,
            ToolGate::Write => role.tools.iter().any(|g| g == "write"),
            ToolGate::Test => role.tools.iter().any(|g| g == "test"),
            ToolGate::Landing => false,
        })
        .map(|t| t.name.to_string())
        .collect()
}
