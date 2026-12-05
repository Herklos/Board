//! Owner-local runner executable, deliberately not part of the daemon's module graph.

pub mod runner;

use std::io;

fn main() -> Result<(), io::Error> {
    let home = std::env::var_os("HOME").ok_or_else(|| io::Error::other("E-RUN-001"))?;
    let root = std::path::PathBuf::from(home).join(".hboard");
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "stop") {
        std::fs::create_dir_all(&root).map_err(|_redacted| io::Error::other("E-RUN-001"))?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(root.join("runner.stop"))
            .map_err(|_redacted| io::Error::other("E-RUN-001"))?;
        return Ok(());
    }
    let _roles = runner::config::load(&root.join("runner.yaml"))?;
    Err(io::Error::other(
        "Queue source unavailable in this build (PL-114); no session started",
    ))
}
