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
    let marker = root.join("runner/runner.stop");
    if action.as_deref().is_some_and(|arg| arg == "stop") {
        runner::request_stop(&root)?;
        return writeln!(
            io::stdout().lock(),
            "Stop requested; marker: {}",
            marker.display()
        );
    }
    if action.as_deref().is_some_and(|arg| arg == "resume") {
        let removed = clear_stop_marker(&root, &marker)?;
        let message = if removed {
            "Stop marker cleared"
        } else {
            "No stop marker present"
        };
        return writeln!(
            io::stdout().lock(),
            "{message}: {}; run hboard runner run to start",
            marker.display()
        );
    }
    let run = action.as_deref().is_some_and(|arg| arg == "run");
    if run
        && marker
            .try_exists()
            .map_err(|_redacted| io::Error::other("E-RUN-053"))?
    {
        return writeln!(
            io::stdout().lock(),
            "Stop marker present: remove {} or run hboard runner resume",
            marker.display()
        );
    }
    let path = root.join("runner.yaml");
    configuration(&path)?;
    let plan = runner::config::load(&path)?;
    if run {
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
    hboard::report::ignore_closed_pipe(writeln!(output, "PROJECT\tROLE\tCLAIMABLE"))?;
    for (project, role, count) in counts {
        hboard::report::ignore_closed_pipe(writeln!(output, "{project}\t{role}\t{count}"))?;
    }
    Ok(())
}

fn clear_stop_marker(root: &std::path::Path, marker: &std::path::Path) -> io::Result<bool> {
    if !marker
        .try_exists()
        .map_err(|_redacted| io::Error::other("E-RUN-053"))?
    {
        return Ok(false);
    }
    let _owner = runner::OwnerRun::acquire(root.into())
        .map_err(|_redacted| io::Error::other("E-RUN-052"))?;
    match std::fs::remove_file(marker) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(io::Error::other("E-RUN-053")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn resume_waits_for_owner_and_is_idempotent() {
        let root = std::env::temp_dir().join(format!("hboard-resume-{}", rand::random::<u64>()));
        let marker = root.join("runner/runner.stop");
        let owner = super::runner::OwnerRun::acquire(root.clone()).unwrap();
        super::runner::request_stop(&root).unwrap();
        assert_eq!(
            super::clear_stop_marker(&root, &marker)
                .unwrap_err()
                .to_string(),
            "E-RUN-052"
        );
        assert!(marker.is_file());
        drop(owner);
        // A concurrent fork can still own the flock's open file description
        // until exec closes the inherited close-on-exec descriptor.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            match super::clear_stop_marker(&root, &marker) {
                Ok(removed) => {
                    assert!(
                        removed,
                        "the first successful resume must remove the marker"
                    );
                    break;
                }
                Err(error)
                    if error.to_string() == "E-RUN-052" && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(error) => panic!("could not clear the stop marker after owner drop: {error}"),
            }
        }
        assert!(!super::clear_stop_marker(&root, &marker).unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }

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
