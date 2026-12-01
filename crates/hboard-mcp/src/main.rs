//! hboard-mcp: standalone binary that only runs the shim.

/// H11: full version string, `<semver> (<git sha>[-dirty], schema 0)`.
pub const VERSION_STRING: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " (",
    env!("HB_GIT_SHA"),
    env!("HB_GIT_DIRTY"),
    ", schema 0)"
);

#[expect(
    clippy::print_stdout,
    reason = "--version writes the version line to stdout"
)]
#[tokio::main]
async fn main() -> Result<(), String> {
    // H11: hboard-mcp --version / -V prints the version and exits.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("hboard-mcp {VERSION_STRING}");
        return Ok(());
    }
    hboard_mcp::run_shim().await
}
