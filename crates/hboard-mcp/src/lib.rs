//! hboard-mcp: the stdio MCP shim. Speaks JSON-RPC 2.0 to the harness and
//! forwards tool calls to the owner daemon over HTTP. No daemon dependencies.

pub mod shim;

pub use shim::run_shim;
