//! Owner-local runner executable, deliberately not part of the daemon's module graph.

pub mod runner;

use std::io::{self, Write as _};
use std::time::Duration;

use runner::QueueSource as _;

fn main() -> std::process::ExitCode {
    match execute() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn configuration(path: &std::path::Path) -> io::Result<()> {
    if path
        .try_exists()
        .map_err(|_redacted| io::Error::other("E-RUN-001"))?
    {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "Runner not configured: {}; see hboard explain E-RUN-001",
        path.display()
    )))
}

fn execute() -> io::Result<()> {
    let action = std::env::args_os().nth(1);
    if action.as_deref().is_some_and(|arg| arg == "--version") {
        return writeln!(
            io::stdout().lock(),
            "hboard-runner {}",
            hboard::VERSION_STRING
        );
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
            serde_json::to_writer(io::stdout().lock(), &rows)?;
        } else {
            use io::Write as _;
            let mut out = io::stdout().lock();
            for check in &checks {
                writeln!(out, "{}", check.line())?;
            }
        }
        std::process::exit(hboard::doctor::exit_code(&checks));
    }
    if action.as_deref().is_some_and(|arg| arg == "stop") {
        return runner::request_stop(&root);
    }
    let path = root.join("runner.yaml");
    configuration(&path)?;
    let plan = runner::config::load(&path)?;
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
        writeln!(output, "{project}/{role}: {count}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_configuration_names_expected_file() {
        let path = std::env::temp_dir().join(format!("missing-runner-{}.yaml", std::process::id()));
        let error = super::configuration(&path).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "Runner not configured: {}; see hboard explain E-RUN-001",
                path.display()
            )
        );
    }
}
