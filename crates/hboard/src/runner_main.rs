//! Owner-local runner executable, deliberately not part of the daemon's module graph.

pub mod runner;

use std::io::{self, Write as _};
use std::time::Duration;

use runner::QueueSource as _;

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
    let plan = runner::config::load(&root.join("runner.yaml"))?;
    let queue = plan.queue.ok_or_else(|| io::Error::other("E-RUN-011"))?;
    let mut counts = Vec::new();
    for (_, role) in plan.roles {
        let key = role.queue_key();
        let count = queue
            .source()?
            .claimable(key, Duration::ZERO)
            .map_err(|reason| io::Error::other(reason.queue_code()))?;
        counts.push((key.project.clone(), key.role.clone(), count));
    }
    let mut output = io::stdout().lock();
    for (project, role, count) in counts {
        writeln!(output, "{project}/{role}: {count}")?;
    }
    Ok(())
}
