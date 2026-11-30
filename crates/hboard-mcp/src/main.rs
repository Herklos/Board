//! hboard-mcp: standalone binary that only runs the shim.

#[tokio::main]
async fn main() -> Result<(), String> {
    hboard_mcp::run_shim().await
}
