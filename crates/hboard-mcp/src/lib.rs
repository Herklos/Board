//! hboard-mcp: the stdio MCP shim. Speaks JSON-RPC 2.0 to the harness and
//! forwards tool calls to the owner daemon over HTTP. No daemon dependencies.

pub mod session_file;
pub mod shim;
pub mod tools;

pub use shim::{run_shim, run_shim_at, run_shim_with_credentials};
