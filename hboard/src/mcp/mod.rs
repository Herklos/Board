//! The stdio MCP shim: speaks JSON-RPC 2.0 to the harness, forwards to the daemon.

pub mod shim;

pub use shim::run_shim;
