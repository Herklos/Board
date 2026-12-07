//! Owner-local runner executable, deliberately not part of the daemon's module graph.

pub mod runner;

use std::io::{self, Write as _};
use std::time::Duration;

use runner::QueueSource as _;

fn main() -> Result<(), io::Error> {
    let action = std::env::args_os().nth(1);
    if action.as_deref().is_some_and(|arg| arg == "--version") {
        return hboard::report::ignore_closed_pipe(writeln!(
            io::stdout().lock(),
            "hboard-runner {}",
            hboard::VERSION_STRING
        ));
    }
    let home = std::env::var_os("HOME").ok_or_else(|| io::Error::other("E-RUN-001"))?;
    let root = std::path::PathBuf::from(home).join(".hboard");
    if action.as_deref().is_some_and(|arg| arg == "doctor") {
        let checks = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_redacted| io::Error::other("E-RUN-012"))?
            .block_on(runner::doctor::inspect(&root.join("runner.yaml")));
        if std::env::args_os()
            .nth(2)
            .is_some_and(|arg| arg == "--json")
        {
            let rows: Vec<_> = checks.iter().map(hboard::doctor::Check::to_json).collect();
            hboard::report::ignore_closed_pipe(
                serde_json::to_writer(io::stdout().lock(), &rows).map_err(|error| {
                    io::Error::new(error.io_error_kind().unwrap_or(io::ErrorKind::Other), error)
                }),
            )?;
        } else {
            use io::Write as _;
            let mut out = io::stdout().lock();
            for check in &checks {
                hboard::report::ignore_closed_pipe(writeln!(out, "{}", check.line()))?;
            }
        }
        std::process::exit(hboard::doctor::exit_code(&checks));
    }
    if action.as_deref().is_some_and(|arg| arg == "stop") {
        return runner::request_stop(&root);
    }
    let plan = runner::config::load(&root.join("runner.yaml"))?;
    if action.as_deref().is_some_and(|arg| arg == "run") {
        return runner::drive::run(root, plan);
    }
    let queue = plan.queue.ok_or_else(|| io::Error::other("E-RUN-011"))?;
    let mut counts = Vec::new();
    for (name, role) in plan.roles {
        let instance = plan
            .adapters
            .get(&name)
            .ok_or_else(|| io::Error::other("E-RUN-005"))?;
        let mut source = queue.source()?;
        role.declare_queue(
            &mut source,
            instance.kind.as_deref().unwrap_or(&name),
            &name,
        );
        let key = role.queue_key();
        let count = source
            .claimable(key, Duration::ZERO)
            .map_err(|reason| io::Error::other(reason.queue_code()))?;
        counts.push((key.project.clone(), key.role.clone(), count));
    }
    let mut output = io::stdout().lock();
    for (project, role, count) in counts {
        hboard::report::ignore_closed_pipe(writeln!(output, "{project}/{role}: {count}"))?;
    }
    Ok(())
}
