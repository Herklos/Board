//! One CLI error line: `<path>: <CODE>: <message> -> <next>`.

/// A line already produced by [`line`].
#[must_use]
pub fn line(path: &str, code: &str, message: &str, next: &str) -> String {
    format!("{path}: {code}: {message} -> {next}")
}

/// Render any error as one CLI line. A line from [`line`] is kept as-is.
#[must_use]
pub fn render(err: &(dyn std::error::Error + 'static)) -> String {
    let text = err.to_string();
    if let Some(rest) = text.strip_prefix("backend: ") {
        if is_rendered(rest) {
            return rest.to_string();
        }
    }
    if is_rendered(&text) {
        return text;
    }
    if let Some((code, message)) = text.split_once([':', ' ']) {
        if code.starts_with("E-CFG-") && is_code(code) {
            return line(
                "-",
                code,
                message.trim_start(),
                &format!("see hboard explain {code}"),
            );
        }
    }
    if let Some(io) = err.downcast_ref::<std::io::Error>() {
        if io.kind() == std::io::ErrorKind::AddrInUse {
            return line(
                "-",
                "E-RUN-038",
                "the listen address is already in use",
                "run hboard status or change listen",
            );
        }
        if io.raw_os_error().is_some() {
            return line(
                "-",
                "E-CLI-004",
                &io.to_string(),
                "check the path and permissions",
            );
        }
    }
    if let Some((message, step)) = text.split_once("; run ") {
        return line("-", "E-CLI-001", message, &format!("run {step}"));
    }
    line("-", "E-CLI-001", &text, "see hboard explain E-CLI-001")
}

/// Whether the listen address asks the OS to assign a port.
#[must_use]
pub fn is_port_zero(listen: &str) -> bool {
    listen
        .rsplit_once(':')
        .is_some_and(|(_, port)| port.parse::<u16>() == Ok(0))
}

/// Bind failure, named with the listen address, before any background work.
#[must_use]
pub fn listen_failure(listen: &str, error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::AddrInUse {
        if is_port_zero(listen) {
            return line(
                listen,
                "E-RUN-039",
                &format!("no free port for {listen}"),
                "free some local connections, or set a fixed listen port in ~/.hboard/daemon.yaml",
            );
        }
        line(
            listen,
            "E-RUN-038",
            &format!("{listen} is already in use"),
            "run hboard status or change listen",
        )
    } else {
        line(
            listen,
            "E-RUN-039",
            &error.to_string(),
            "check listen in daemon.yaml",
        )
    }
}

/// Bind failure on a specific address that also refuses connections.
#[must_use]
pub fn listen_unavailable(listen: &str) -> String {
    line(
        listen,
        "E-RUN-038",
        &format!(
            "{listen} cannot be bound and refuses connections; the port is unavailable, likely reserved or blocked"
        ),
        "set another listen port in ~/.hboard/daemon.yaml, then run hboard up",
    )
}

/// Filesystem failure that names the path it touched.
#[must_use]
pub fn path_failure(path: &str, error: &dyn std::fmt::Display, next: &str) -> String {
    line(path, "E-CLI-004", &error.to_string(), next)
}

/// Pick an explicit project, or the only configured one.
///
/// # Errors
/// Returns a message when the name is unknown or several projects exist and none was named.
pub fn select_project<'a>(names: &'a [&str], requested: Option<&str>) -> Result<&'a str, String> {
    if let Some(name) = requested {
        return names
            .iter()
            .copied()
            .find(|item| *item == name)
            .ok_or_else(|| format!("no project '{name}' in daemon.yaml"));
    }
    if let [only] = names {
        return Ok(*only);
    }
    Err("project_required: pass --project <name> (daemon.yaml lists several)".to_string())
}

/// A closed stdout pipe is a successful end of output. Any other write error is kept.
///
/// # Errors
/// Returns `result` when it is not a broken pipe.
pub fn ignore_closed_pipe(result: std::io::Result<()>) -> std::io::Result<()> {
    match result {
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        other => other,
    }
}

/// The direct-database notice. Callers pass stderr so it is not a result line.
///
/// # Errors
/// Returns the write error.
pub fn write_direct_db(mut out: impl std::io::Write) -> std::io::Result<()> {
    writeln!(out, "{}", serde_json::json!({"event": "direct_db"}))
}

fn is_rendered(text: &str) -> bool {
    let Some((path, rest)) = text.split_once(": ") else {
        return false;
    };
    !path.is_empty()
        && rest
            .split_once(": ")
            .is_some_and(|(code, tail)| is_code(code) && tail.contains(" -> "))
}

fn is_code(code: &str) -> bool {
    let Some(rest) = code.strip_prefix("E-") else {
        return false;
    };
    let mut parts = rest.split('-');
    let prefix = parts.next().unwrap_or("");
    let digits = parts.next().unwrap_or("");
    parts.next().is_none()
        && !prefix.is_empty()
        && prefix.bytes().all(|b| b.is_ascii_uppercase())
        && !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listen_in_use_names_the_address_and_the_next_step() {
        let error = std::io::Error::from(std::io::ErrorKind::AddrInUse);
        let text = listen_failure("127.0.0.1:9", &error);
        assert_eq!(
            text,
            "127.0.0.1:9: E-RUN-038: 127.0.0.1:9 is already in use -> run hboard status or change listen"
        );
    }

    #[test]
    fn unavailable_port_names_the_address_and_the_next_step() {
        let text = listen_unavailable("127.0.0.1:55555");
        assert!(text.starts_with("127.0.0.1:55555: E-RUN-038: "), "{text}");
        assert!(text.contains("refuses connections"), "{text}");
        assert!(text.contains("is unavailable"), "{text}");
        assert!(!text.contains("nothing is listening"), "{text}");
        assert!(text.contains("daemon.yaml, then run hboard up"), "{text}");
        assert!(!text.contains("7878"), "{text}");
        assert!(is_rendered(&text));
    }

    #[test]
    fn port_zero_in_use_is_an_allocation_failure() {
        let error = std::io::Error::from(std::io::ErrorKind::AddrInUse);
        let text = listen_failure("127.0.0.1:0", &error);
        assert!(text.contains("E-RUN-039"), "{text}");
        assert!(text.contains("no free port"), "{text}");
        assert!(!text.contains("already in use"), "{text}");
    }

    #[test]
    fn recovery_step_is_not_repeated_in_rendered_errors() {
        let error: Box<dyn std::error::Error> = "configuration missing; run hboard init".into();
        assert_eq!(
            render(error.as_ref()),
            "-: E-CLI-001: configuration missing -> run hboard init"
        );
        let error = std::io::Error::from(std::io::ErrorKind::AddrInUse);
        assert_eq!(render(&error).matches("run hboard status").count(), 1);
    }

    #[test]
    fn path_failure_keeps_the_path_and_the_system_text() {
        let text = path_failure(
            "/tmp/missing",
            &"Read-only file system (os error 30)",
            "create the directory",
        );
        assert!(text.starts_with("/tmp/missing: E-CLI-004: Read-only file system"));
        assert!(text.ends_with("-> create the directory"));
    }

    #[test]
    fn render_moves_a_trailing_run_instruction_to_the_next_step() {
        let err = std::io::Error::other(".hboard/ not found; run hboard init");
        let text = render(&err);
        assert!(text.contains(": E-CLI-001: .hboard/ not found -> run hboard init"));
    }

    #[test]
    fn closed_stdout_is_not_a_failure() {
        let closed = std::io::Error::new(std::io::ErrorKind::BrokenPipe, "pipe");
        ignore_closed_pipe(Err(closed)).unwrap();
        let other = std::io::Error::other("disk");
        assert_eq!(
            ignore_closed_pipe(Err(other)).unwrap_err().kind(),
            std::io::ErrorKind::Other
        );
    }

    #[test]
    fn one_project_is_inferred_and_direct_db_is_one_stderr_line() {
        assert_eq!(select_project(&["only"], None).unwrap(), "only");
        assert_eq!(
            select_project(&["a", "b"], None).unwrap_err(),
            "project_required: pass --project <name> (daemon.yaml lists several)"
        );
        assert_eq!(select_project(&["a", "b"], Some("b")).unwrap(), "b");
        let mut buf = Vec::new();
        write_direct_db(&mut buf).unwrap();
        assert_eq!(buf, b"{\"event\":\"direct_db\"}\n");
    }

    #[test]
    fn render_keeps_a_line_that_already_uses_the_format() {
        let err = std::io::Error::other(line("-", "E-CLI-001", "same", "next"));
        assert_eq!(render(&err), "-: E-CLI-001: same -> next");
    }

    #[test]
    fn render_preserves_the_configuration_code() {
        let err = std::io::Error::other("E-CFG-082: daemon.yaml: unknown field");
        assert_eq!(
            render(&err),
            "-: E-CFG-082: daemon.yaml: unknown field -> see hboard explain E-CFG-082"
        );
    }
}
