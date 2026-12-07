use super::{config, opencode, opencode::state::Health, t3};
use hboard::doctor::{Check, Level};
use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;

fn check(level: Level, subject: impl Into<String>) -> Check {
    Check {
        level,
        subject: subject.into(),
        remedy: String::new(),
    }
}

fn opencode_binary(path: Option<&OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?).find_map(|dir| {
        let candidate = std::path::absolute(dir.join("opencode")).ok()?;
        let metadata = candidate.metadata().ok()?;
        (metadata.is_file() && metadata.permissions().mode() & 0o111 != 0).then_some(candidate)
    })
}

async fn opencode_version(binary: &Path, path: &OsStr, deadline: Duration) -> Option<String> {
    let mut child = tokio::process::Command::new(binary)
        .arg("--version")
        .env_clear()
        .env("PATH", path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?.take(129);
    let mut output = Vec::new();
    tokio::time::timeout(deadline, async {
        stdout.read_to_end(&mut output).await?;
        child.wait().await
    })
    .await
    .ok()?
    .ok()?
    .success()
    .then_some(())?;
    if output.len() > 128 {
        return None;
    }
    let version = std::str::from_utf8(&output).ok()?.trim();
    let mut parts = version.split('.');
    for _ in 0..3 {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
    }
    parts.next().is_none().then(|| version.to_owned())
}

async fn opencode_checks(
    name: &str,
    path: Option<&OsStr>,
    deadline: Duration,
    checks: &mut Vec<Check>,
) {
    let Some((path, binary)) = path.and_then(|path| Some((path, opencode_binary(Some(path))?)))
    else {
        checks.push(check(
            Level::Fail,
            format!("E-RUN-080: runner {name} OpenCode executable not found"),
        ));
        return;
    };
    checks.push(check(
        Level::Ok,
        format!(
            "runner {name} OpenCode executable: {}",
            binary.to_string_lossy().escape_debug()
        ),
    ));
    let finding = match opencode_version(&binary, path, deadline).await.as_deref() {
        Some(super::opencode::VERSION) => check(Level::Ok, format!("runner {name} OpenCode version matches {}", super::opencode::VERSION)),
        Some(_) => Check {
            level: Level::Warn,
            subject: format!("E-RUN-081: runner {name} OpenCode version differs from {}", super::opencode::VERSION),
            remedy: "Use the pinned version or run the PL-87 probe in docs/notes/PL-87-opencode-serve.md before revising the pin".into(),
        },
        None => check(Level::Warn, format!("E-RUN-082: runner {name} OpenCode version unreadable or timed out")),
    };
    checks.push(finding);
}

fn valid_render(settings: &opencode::Settings) -> bool {
    let Ok(body) = opencode::render_config(settings) else {
        return false;
    };
    let Some(mut tail) = body.strip_prefix("{\"permission\":{") else {
        return false;
    };
    for (index, (pattern, rule)) in settings.rules.iter().enumerate() {
        let separator = if index == 0 { "" } else { "," };
        let action = match rule {
            opencode::Rule::Allow => "allow",
            opencode::Rule::Deny => "deny",
        };
        let expected = format!("{separator}{}:\"{action}\"", serde_json::json!(pattern));
        let Some(rest) = tail.strip_prefix(&expected) else {
            return false;
        };
        tail = rest;
    }
    tail.starts_with("},\"mcp\":")
        && !body.contains(&settings.hboard_token)
        && serde_json::from_str::<serde_json::Value>(&body).is_ok_and(|value| {
            value
                .pointer("/mcp/hboard/environment/HBOARD_TOKEN")
                .and_then(serde_json::Value::as_str)
                == Some("{env:HBOARD_TOKEN}")
        })
}

fn example_render(
    cwd: &Path,
    role: &str,
    instance: &config::Instance,
    state_path: PathBuf,
) -> bool {
    let Ok(tools) = config::granted_tools(cwd, role) else {
        return false;
    };
    let Ok(billing) = instance.billing_mode() else {
        return false;
    };
    let Ok(binary) = std::env::current_exe() else {
        return false;
    };
    valid_render(&opencode::Settings {
        id: String::new(),
        cwd: cwd.into(),
        binary: "opencode".into(),
        hboard_binary: binary.with_file_name(format!("hboard{}", std::env::consts::EXE_SUFFIX)),
        hboard_url: String::new(),
        hboard_token: "pl122-doctor-placeholder-not-a-credential".into(),
        domains: instance.domains.as_ref().map(|domains| domains.join(",")),
        state_path,
        journal: PathBuf::new(),
        billing,
        rules: opencode::render_permissions(&tools),
    })
}

async fn mapping_checks(
    runner_file: &Path,
    config: &config::Config,
    instance_name: &str,
    instance: &config::Instance,
    client: Option<&reqwest::Client>,
    checks: &mut Vec<Check>,
) {
    let root = runner_file.parent().unwrap_or_else(|| Path::new("."));
    let name = display_name(instance_name);
    for (project, role, cwd) in config.opencode_roles(instance_name) {
        let state_path = opencode::state::path(root, instance_name, project, role);
        let legacy = opencode::state::legacy_path(root, instance_name, project, role);
        if std::fs::symlink_metadata(legacy).is_ok() {
            checks.push(check(
                Level::Warn,
                format!(
                    "runner {name} {project}/{role}: E-RUN-105: ignoring legacy OpenCode state"
                ),
            ));
        }
        let (level, render) = if example_render(cwd, role, instance, state_path.clone()) {
            (Level::Ok, "OpenCode configuration valid")
        } else {
            (Level::Fail, "E-RUN-083: invalid OpenCode configuration")
        };
        checks.push(check(
            level,
            format!("runner {name} {project}/{role}: {render}"),
        ));
        let (level, health) = match opencode::state::probe(&state_path, client).await {
            Ok(Health::Absent) => (Level::Info, "OpenCode server absent"),
            Ok(Health::Stale) => (Level::Warn, "E-RUN-085: stale OpenCode state file"),
            Ok(Health::Protected) => (Level::Ok, "OpenCode health requires authentication (401)"),
            Err("E-RUN-084") => (Level::Fail, "E-RUN-084: invalid OpenCode state file"),
            Err("E-RUN-086") => (Level::Fail, "E-RUN-086: OpenCode health unreachable"),
            Err("E-RUN-087") => (
                Level::Fail,
                "E-RUN-087: OpenCode health accepts unauthenticated requests",
            ),
            Err("E-RUN-088") => (Level::Fail, "E-RUN-088: unexpected OpenCode health status"),
            Err(code) => (Level::Fail, code),
        };
        checks.push(check(
            level,
            format!("runner {name} {project}/{role}: {health}"),
        ));
    }
}

fn display_name(name: &str) -> &str {
    if config::identifier(name) {
        name
    } else {
        "(invalid name)"
    }
}

fn t3_checks(instance: &config::Instance, checks: &mut Vec<Check>) {
    if !reqwest::Url::parse(&instance.url).is_ok_and(|url| t3::is_loopback(&url))
        || instance.t3_target.is_none()
    {
        checks.push(check(
            Level::Fail,
            "E-RUN-131: T3 target or loopback origin invalid",
        ));
    }
    if instance
        .version_pin
        .as_deref()
        .is_some_and(|pin| !t3::build_matches(pin))
    {
        checks.push(check(
            Level::Fail,
            "E-RUN-127: configured T3 build differs from the runner pin",
        ));
    }
    if !instance.secret_env.as_deref().is_some_and(|name| {
        std::env::var(name)
            .is_ok_and(|value| !value.is_empty() && value.bytes().all(|b| b.is_ascii_graphic()))
    }) {
        let variable = instance.secret_env.as_deref().unwrap_or("(unset)");
        checks.push(check(
            Level::Fail,
            format!("E-RUN-134: T3 pairing environment variable {variable} missing or unusable"),
        ));
    }
    if instance
        .oauth_client_id_env
        .as_deref()
        .is_some_and(|name| t3::client_id_from_env(name).is_err())
    {
        let variable = instance.oauth_client_id_env.as_deref().unwrap_or("(unset)");
        checks.push(check(
            Level::Fail,
            format!(
                "E-RUN-134: T3 OAuth client ID environment variable {variable} missing or unusable"
            ),
        ));
    }
    checks.push(check(
        Level::Warn,
        "E-RUN-135: T3 server build, MCP reachability and OAuth scopes not verified",
    ));
}

fn acp_binary(command: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    let candidate = PathBuf::from(command);
    if candidate.components().count() != 1 {
        return candidate.is_file().then_some(candidate);
    }
    std::env::split_paths(path?).find_map(|dir| {
        let candidate = dir.join(command);
        candidate.is_file().then_some(candidate)
    })
}

fn acp_token_checks(name: &str, roles: &[(String, Option<String>)], checks: &mut Vec<Check>) {
    for (role, variable) in roles {
        match variable {
            None => checks.push(check(
                Level::Fail,
                format!("E-RUN-149: runner {name} role {role} agent_token_env is absent"),
            )),
            Some(variable) => {
                let set = std::env::var(variable).is_ok_and(|value| !value.is_empty());
                let state = if set { "is set" } else { "is unset or empty" };
                checks.push(check(
                    if set { Level::Ok } else { Level::Fail },
                    format!(
                        "E-RUN-149: runner {name} role {role} agent_token_env {variable} {state}"
                    ),
                ));
            }
        }
    }
}

fn acp_checks(
    name: &str,
    instance: &config::Instance,
    path: Option<&OsStr>,
    allow: &[String],
    token_envs: &[(String, Option<String>)],
    checks: &mut Vec<Check>,
) {
    let Some(command) = instance.command.as_deref() else {
        checks.push(check(
            Level::Fail,
            format!("E-RUN-141: runner {name} ACP executable not found"),
        ));
        return;
    };
    let Some(binary) = acp_binary(command, path) else {
        checks.push(check(
            Level::Fail,
            format!("E-RUN-141: runner {name} ACP executable not found"),
        ));
        return;
    };
    checks.push(check(
        Level::Ok,
        format!(
            "runner {name} ACP executable: {}",
            binary.to_string_lossy().escape_debug()
        ),
    ));
    match super::acp::Agent::audit(&binary, &instance.args, allow) {
        Ok(audit) => {
            checks.push(check(
                Level::Ok,
                format!("runner {name} ACP protocol version 1"),
            ));
            if audit.file_mode_ok && audit.token_occurrences == 0 {
                checks.push(check(
                    Level::Ok,
                    format!(
                        "E-RUN-147: runner {name} MCP credential file mode 0600; token occurrences {}",
                        audit.token_occurrences
                    ),
                ));
            } else {
                checks.push(check(
                    Level::Fail,
                    format!("E-RUN-147: runner {name} MCP credential file"),
                ));
            }
            if !audit.env_observed {
                checks.push(check(
                    Level::Warn,
                    format!("E-RUN-148: runner {name} ACP environment was not observed"),
                ));
            } else if audit.unexpected_env.is_empty() {
                checks.push(check(
                    Level::Ok,
                    format!(
                        "E-RUN-148: runner {name} ACP environment allowlist {}",
                        allow.join(",")
                    ),
                ));
            } else {
                checks.push(check(
                    Level::Fail,
                    format!(
                        "E-RUN-148: runner {name} ACP environment {}",
                        audit.unexpected_env.join(",")
                    ),
                ));
            }
            checks.push(check(
                Level::Warn,
                format!("E-RUN-144: runner {name} ACP model stop after cancel is not verified"),
            ));
        }
        Err(_) => checks.push(check(
            Level::Fail,
            format!("E-RUN-145: runner {name} ACP dry run"),
        )),
    }
    acp_token_checks(name, token_envs, checks);
}

/// Inspect configuration and probe health without starting or authenticating a session.
pub async fn inspect(path: &Path) -> Vec<Check> {
    let owner_path = std::env::var_os("PATH");
    inspect_with_path(path, owner_path.as_deref()).await
}

async fn inspect_with_path(path: &Path, owner_path: Option<&OsStr>) -> Vec<Check> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return vec![check(Level::Info, "runner not configured")]
        }
        Err(_) => return vec![check(Level::Fail, "E-RUN-001")],
    };
    let config = match config::Config::parse(&text) {
        Ok(config) => config,
        Err(code) => return vec![check(Level::Fail, code)],
    };
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(2))
        .build();
    let mut checks = Vec::new();
    for (instance_name, instance) in &config.adapters {
        let kind = instance.kind.as_deref().unwrap_or(instance_name);
        let is_opencode = kind == "opencode";
        let name = display_name(instance_name);
        match instance.billing_mode() {
            Ok(_) => checks.push(check(
                Level::Info,
                format!(
                    "runner {name} billing: {}",
                    instance.billing.as_deref().unwrap_or_default()
                ),
            )),
            Err(code) => checks.push(check(Level::Fail, format!("{code}: runner {name} billing"))),
        }
        if let Err(code) = instance.validate_endpoint() {
            checks.push(check(
                Level::Fail,
                format!("{code}: runner {name} endpoint"),
            ));
            if !is_opencode && kind != "t3" && kind != "acp" {
                continue;
            }
        }
        if kind == "acp" {
            let allow = config.acp_env(instance_name);
            let token_envs = config.acp_token_envs(instance_name);
            acp_checks(name, instance, owner_path, &allow, &token_envs, &mut checks);
            continue;
        }
        if kind == "t3" {
            t3_checks(instance, &mut checks);
            continue;
        }
        if is_opencode {
            opencode_checks(name, owner_path, Duration::from_secs(2), &mut checks).await;
            mapping_checks(
                path,
                &config,
                instance_name,
                instance,
                client.as_ref().ok(),
                &mut checks,
            )
            .await;
            continue;
        }
        let response = match &client {
            Ok(client) => client
                .head(format!("{}/health", instance.url.trim_end_matches('/')))
                .send()
                .await
                .ok(),
            Err(_) => None,
        };
        if let Some(response) = response.filter(|response| response.status().is_success()) {
            checks.push(check(Level::Ok, format!("runner {name} reachable")));
            if let Some(pin) = &instance.version_pin {
                let version = response
                    .headers()
                    .get("x-hboard-adapter-version")
                    .and_then(|value| value.to_str().ok());
                let (level, status) = match version {
                    Some(version) if version == pin => (Level::Ok, "version matches pin"),
                    Some(_) => (Level::Warn, "E-RUN-025: version differs from pin"),
                    None => (Level::Warn, "E-RUN-026: version not reported"),
                };
                checks.push(check(level, format!("runner {name} {status}")));
            }
        } else {
            checks.push(check(
                Level::Warn,
                format!("E-RUN-024: runner {name} health unavailable"),
            ));
        }
    }
    append_validation(config, &mut checks);
    checks
}

fn append_validation(config: config::Config, checks: &mut Vec<Check>) {
    for (instance_name, instance) in &config.adapters {
        let is_opencode = instance.kind.as_deref().unwrap_or(instance_name) == "opencode";
        let name = display_name(instance_name);
        match instance.opencode_max_seconds(instance_name) {
            Ok(seconds)
                if is_opencode || instance.kind.as_deref().unwrap_or(instance_name) == "acp" =>
            {
                checks.push(check(
                    Level::Info,
                    format!("runner {name} max_seconds={seconds}"),
                ));
            }
            Err(code) => checks.push(check(
                Level::Fail,
                format!("{code}: runner {name} max_seconds"),
            )),
            Ok(_) => {}
        }
    }
    for (project, role, limits) in config.role_limits() {
        if let Some(tokens) = limits.daily_tokens {
            checks.push(check(
                Level::Info,
                format!("runner {project}/{role}: daily_tokens={tokens}"),
            ));
        }
        checks.push(check(
            Level::Info,
            format!(
                "runner {project}/{role}: daily_starts={}, cooldown_seconds={}, consecutive_failures={}",
                limits.daily_starts, limits.cooldown_seconds, limits.consecutive_failures,
            ),
        ));
    }
    if let Err(code) = config::validate_config(config) {
        if !checks
            .iter()
            .any(|finding| finding.subject.starts_with(code))
        {
            checks.push(check(Level::Fail, code));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::head, Router};

    const T3_ORIGIN: &str = "http://127.0.0.1:1";
    const T3_TARGET: &str = ", t3_target: {project_id: test, provider: test, model: test}";
    const T3_PAIRING_ENV: &str = "HBOARD_PL111_TEST_PAIRING";
    const T3_INVALID_ENV: &str = "HBOARD_PL111_TEST_INVALID_PAIRING";
    const T3_CANARY: &str = "pl111-valid-pairing-canary";
    const T3_INVALID_CANARY: &str = "pl111-invalid-pairing-\u{0007}-canary";

    // Re-run only the current test with a private environment, leaving the
    // parent test process and its other tests untouched.
    fn in_t3_fixture_process(test: &str) -> bool {
        const MARKER: &str = "HBOARD_PL111_FIXTURE_TEST";
        let (_, test) = test.split_once("::").unwrap();
        if std::env::var(MARKER).as_deref() == Ok(test) {
            return true;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([test, "--exact"])
            .env(MARKER, test)
            .env(T3_PAIRING_ENV, T3_CANARY)
            .env(T3_INVALID_ENV, T3_INVALID_CANARY)
            .env("HBOARD_TEST_DOCTOR_EMPTY_CLIENT", "")
            .output()
            .unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "isolated test failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        false
    }

    async fn t3_report(
        origin: &str,
        target: &str,
        pin: &str,
        pairing_env: &str,
        billing: &str,
    ) -> Vec<Check> {
        report(&format!(
            "adapters: {{fixture: {{kind: t3, url: '{origin}', version_pin: '{pin}', \
             secret_env: {pairing_env}{target}{billing}}}}}\nprojects: {{}}"
        ))
        .await
    }

    fn report_text(checks: &[Check]) -> String {
        checks
            .iter()
            .map(Check::line)
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[tokio::test]
    async fn t3_checks_oauth_client_environment_locally() {
        if !in_t3_fixture_process(concat!(
            module_path!(),
            "::t3_checks_oauth_client_environment_locally"
        )) {
            return;
        }
        for (env, empty) in [
            (T3_PAIRING_ENV, false),
            ("HBOARD_TEST_DOCTOR_EMPTY_CLIENT", true),
        ] {
            let checks = t3_report(
                T3_ORIGIN,
                T3_TARGET,
                t3::PINNED_BUILD,
                T3_PAIRING_ENV,
                &format!(", billing: local, oauth_client_id_env: {env}"),
            )
            .await;
            assert_eq!(checks.iter().any(|c| c.level == Level::Fail), empty);
            let text = report_text(&checks);
            assert_eq!(text.contains("E-RUN-134: T3 OAuth client ID"), empty);
            assert_eq!(text.matches(T3_CANARY).count(), 0);
        }
    }

    #[tokio::test]
    async fn t3_valid_config_warns_only_about_unverified_server() {
        if !in_t3_fixture_process(concat!(
            module_path!(),
            "::t3_valid_config_warns_only_about_unverified_server"
        )) {
            return;
        }
        let checks = t3_report(
            T3_ORIGIN,
            T3_TARGET,
            t3::PINNED_BUILD,
            T3_PAIRING_ENV,
            ", billing: local",
        )
        .await;
        assert!(!checks.iter().any(|c| c.level == Level::Fail));
        let mut warnings = checks.iter().filter(|c| c.level == Level::Warn);
        assert!(warnings.next().unwrap().subject.starts_with("E-RUN-135:"));
        assert!(warnings.next().is_none());
    }

    #[tokio::test]
    async fn t3_redacts_valid_and_nonprintable_pairing_canaries() {
        if !in_t3_fixture_process(concat!(
            module_path!(),
            "::t3_redacts_valid_and_nonprintable_pairing_canaries"
        )) {
            return;
        }
        for (env, invalid) in [(T3_PAIRING_ENV, false), (T3_INVALID_ENV, true)] {
            let checks = t3_report(
                T3_ORIGIN,
                T3_TARGET,
                t3::PINNED_BUILD,
                env,
                ", billing: local",
            )
            .await;
            let text = report_text(&checks);
            assert!(!text.contains(T3_CANARY));
            assert!(!text.contains(T3_INVALID_CANARY));
            assert!(!text.contains("pl111-invalid-pairing-"));
            assert_eq!(
                checks
                    .iter()
                    .any(|c| c.level == Level::Fail && c.subject.starts_with("E-RUN-134:")),
                invalid
            );
        }
    }

    #[tokio::test]
    async fn t3_missing_target_or_nonloopback_origin_never_probes_health() {
        if !in_t3_fixture_process(concat!(
            module_path!(),
            "::t3_missing_target_or_nonloopback_origin_never_probes_health"
        )) {
            return;
        }
        for (origin, target) in [(T3_ORIGIN, ""), ("http://192.0.2.1:1", T3_TARGET)] {
            let checks = t3_report(
                origin,
                target,
                t3::PINNED_BUILD,
                T3_PAIRING_ENV,
                ", billing: local",
            )
            .await;
            let mut failures = checks.iter().filter(|c| c.level == Level::Fail);
            assert!(failures.next().unwrap().subject.starts_with("E-RUN-131:"));
            assert!(failures.next().is_none());
            assert!(!report_text(&checks).contains("E-RUN-024"));
        }
    }

    async fn assert_configured_build(pin: &str, differs: bool) {
        let checks = t3_report(
            T3_ORIGIN,
            T3_TARGET,
            pin,
            T3_PAIRING_ENV,
            ", billing: local",
        )
        .await;
        assert_eq!(
            checks
                .iter()
                .any(|c| c.level == Level::Fail && c.subject.starts_with("E-RUN-127:")),
            differs
        );
        if differs {
            assert!(!report_text(&checks).contains(pin));
        }
    }

    #[tokio::test]
    async fn configured_build_without_v_is_accepted() {
        assert_configured_build(t3::PINNED_BUILD, false).await;
    }

    #[tokio::test]
    async fn configured_build_with_one_v_is_accepted() {
        assert_configured_build(&format!("v{}", t3::PINNED_BUILD), false).await;
    }

    #[tokio::test]
    async fn configured_build_with_two_vs_is_refused() {
        assert_configured_build(&format!("vv{}", t3::PINNED_BUILD), true).await;
    }

    #[tokio::test]
    async fn configured_build_canary_is_refused_without_disclosure() {
        assert_configured_build("pl112-doctor-build-canary", true).await;
    }

    #[tokio::test]
    async fn t3_keeps_pl85_billing_refusals() {
        for (billing, code) in [("", "E-RUN-020"), (", billing: unknown", "E-RUN-021")] {
            let checks = t3_report(
                T3_ORIGIN,
                T3_TARGET,
                t3::PINNED_BUILD,
                T3_PAIRING_ENV,
                billing,
            )
            .await;
            assert!(checks.iter().any(|c| c.level == Level::Fail
                && c.subject == format!("{code}: runner fixture billing")));
        }
    }

    #[tokio::test]
    async fn t3_doctor_opens_no_network_connections() {
        if !in_t3_fixture_process(concat!(
            module_path!(),
            "::t3_doctor_opens_no_network_connections"
        )) {
            return;
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let checks = t3_report(
            &origin,
            T3_TARGET,
            t3::PINNED_BUILD,
            T3_PAIRING_ENV,
            ", billing: local",
        )
        .await;
        let mut count = 0;
        loop {
            match listener.accept() {
                Ok(_) => count += 1,
                Err(err) => {
                    assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);
                    break;
                }
            }
        }
        assert_eq!(count, 0);
        assert!(!checks.iter().any(|c| c.level == Level::Fail));
    }

    #[tokio::test]
    async fn t3_does_not_fall_back_to_generic_health() {
        let checks = report(
            "adapters: {t3: {url: 'http://127.0.0.1:1', billing: local, secret_env: HBOARD_PL111_ABSENT}}\nprojects: {}",
        )
        .await;
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Fail && c.subject.starts_with("E-RUN-134")));
        assert!(!checks.iter().any(|c| c.subject.contains("E-RUN-024")));
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Warn && c.subject.starts_with("E-RUN-135")));
    }

    #[tokio::test]
    async fn t3_refuses_non_loopback_and_configured_build_mismatch() {
        let checks = report(
            "adapters: {t3: {url: 'http://192.0.2.1:1', billing: local, version_pin: canary}}\nprojects: {}",
        )
        .await;
        for code in ["E-RUN-127", "E-RUN-131"] {
            assert!(checks
                .iter()
                .any(|c| c.level == Level::Fail && c.subject.starts_with(code)));
        }
        assert!(!checks.iter().any(|c| c.subject.contains("canary")));
    }

    async fn report(yaml: &str) -> Vec<Check> {
        let dir = std::env::temp_dir().join(format!("pl85-doctor-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("runner.yaml");
        std::fs::write(&path, yaml).unwrap();
        let report = inspect_with_path(&path, None).await;
        std::fs::remove_dir_all(dir).unwrap();
        report
    }

    async fn fake_version(script: &str) -> Vec<Check> {
        let dir = std::env::temp_dir().join(format!("pl92-doctor-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let binary = dir.join("opencode");
        std::fs::write(
            &binary,
            format!("#!/bin/sh\n[ \"$1\" = --version ] || exit 1\n{script}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut checks = Vec::new();
        opencode_checks(
            "fake",
            Some(dir.as_os_str()),
            Duration::from_millis(500),
            &mut checks,
        )
        .await;
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Ok && c.subject.contains(binary.to_str().unwrap())));
        std::fs::remove_dir_all(dir).unwrap();
        checks
    }

    #[tokio::test]
    async fn opencode_missing_binary_and_billing_refuse() {
        let checks =
            report("adapters: {example: {kind: opencode, url: 'http://127.0.0.1'}}\nprojects: {}")
                .await;
        for code in ["E-RUN-080", "E-RUN-020"] {
            assert!(checks
                .iter()
                .any(|c| c.level == Level::Fail && c.subject.starts_with(code)));
        }
        assert!(!checks.iter().any(|c| c.subject.contains("E-RUN-024")));
    }

    #[tokio::test]
    async fn opencode_reuses_unverified_role_guard() {
        let checks = report("adapters: {opencode: {url: 'http://127.0.0.1', billing: local}}\nprojects: {p: {r: {adapter: opencode, harness: opencode, cwd: /unused, team: t, model_family: local}}}").await;
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Info && c.subject == "runner opencode billing: local"));
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Fail && c.subject == "E-RUN-023"));
    }

    #[tokio::test]
    async fn opencode_exact_pin_passes() {
        assert!(fake_version("printf '1.19.6\\n'")
            .await
            .iter()
            .any(|c| c.level == Level::Ok && c.subject.ends_with("version matches 1.19.6")));
    }

    #[tokio::test]
    async fn opencode_pin_mismatch_points_to_probe() {
        assert!(fake_version("printf '1.19.7\\n'")
            .await
            .iter()
            .any(|c| c.level == Level::Warn
                && c.subject.starts_with("E-RUN-081")
                && c.remedy.contains("PL-87")));
    }

    #[tokio::test]
    async fn opencode_unreadable_version_redacts_canary() {
        let checks =
            fake_version("printf 'pl92-token-canary\\n'; printf 'pl92-token-canary\\n' >&2").await;
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Warn && c.subject.starts_with("E-RUN-082")));
        let json: Vec<_> = checks.iter().map(Check::to_json).collect();
        assert!(!serde_json::to_string(&json)
            .unwrap()
            .contains("pl92-token-canary"));
    }

    #[tokio::test]
    async fn opencode_version_times_out() {
        let start = std::time::Instant::now();
        let checks = fake_version("exec /bin/sleep 10").await;
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Warn && c.subject.starts_with("E-RUN-082")));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn reports_every_missing_or_unknown_billing_declaration() {
        let checks = report(
            "adapters: {first: {url: invalid}, second: {url: invalid}, third: {url: invalid, billing: unknown}}\n\
             projects:\n  p:\n    r: {adapter: first, harness: fake, cwd: /unused, team: t, model_family: local}",
        ).await;
        for expected in [
            "E-RUN-020: runner first billing",
            "E-RUN-020: runner second billing",
            "E-RUN-021: runner third billing",
        ] {
            assert!(checks
                .iter()
                .any(|c| c.level == Level::Fail && c.subject == expected));
        }
        assert!(checks.iter().any(|c| c.level == Level::Info
            && c.subject
                == "runner p/r: daily_starts=20, cooldown_seconds=300, consecutive_failures=3"));
    }

    #[test]
    fn validates_opencode_guards_without_probes() {
        for (seconds, tokens, expected) in [
            (0, 10, "E-RUN-004"),
            (601, 10, "E-RUN-004"),
            (1, 0, "E-RUN-006"),
            (600, -1, "E-RUN-006"),
        ] {
            let config = config::Config::parse(&format!(
                "adapters: {{local: {{kind: opencode, url: 'http://localhost', billing: local, max_seconds: {seconds}}}}}\n\
                 projects:\n  p:\n    r: {{adapter: local, harness: opencode, cwd: /unused, team: t, \
                 model_family: local, acknowledged_untested: true, limits: {{daily_tokens: {tokens}}}}}"
            )).unwrap();
            let mut checks = Vec::new();
            append_validation(config, &mut checks);
            assert!(checks.iter().any(
                |finding| finding.level == Level::Fail && finding.subject.starts_with(expected)
            ));
        }
    }

    #[tokio::test]
    async fn health_checks_warn_without_a_healthy_endpoint() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new()).await.unwrap();
        });
        let checks = report(&format!(
            "adapters: {{fake: {{url: 'http://{address}', billing: local}}}}\nprojects: {{}}"
        ))
        .await;
        server.abort();
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Warn && c.subject.starts_with("E-RUN-024")));
    }

    #[tokio::test]
    async fn reports_matching_mismatched_and_missing_versions_without_credentials() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let app = Router::new().route(
                "/health",
                head(|headers: axum::http::HeaderMap| async move {
                    assert!(!headers.contains_key("authorization"));
                    [("x-hboard-adapter-version", "1.2.3")]
                }),
            );
            axum::serve(listener, app).await.unwrap();
        });
        let bare = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let bare_address = bare.local_addr().unwrap();
        let bare_server = tokio::spawn(async move {
            let app = Router::new().route(
                "/health",
                head(|| async { axum::http::StatusCode::NO_CONTENT }),
            );
            axum::serve(bare, app).await.unwrap();
        });
        let checks = report(&format!(
            "adapters:\n  fake: {{url: 'http://{address}', billing: local, version_pin: '1.2.3'}}\n  mismatch: {{url: 'http://{address}', billing: api_key, secret_env: TEST_SECRET, version_pin: '9'}}\n  bare: {{url: 'http://{bare_address}', billing: subscription, version_pin: '9'}}\nprojects: {{}}",
        )).await;
        server.abort();
        bare_server.abort();
        for (level, expected) in [
            (Level::Info, "runner fake billing: local"),
            (Level::Ok, "runner fake version matches pin"),
            (
                Level::Warn,
                "runner mismatch E-RUN-025: version differs from pin",
            ),
            (Level::Warn, "runner bare E-RUN-026: version not reported"),
        ] {
            assert!(checks
                .iter()
                .any(|c| c.level == level && c.subject == expected));
        }
    }

    #[tokio::test]
    async fn acp_doctor_dry_run_reports_version() {
        let dir = std::env::temp_dir().join(format!("acp-doctor-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let env_out = dir.join("env");
        let session_out = dir.join("session");
        let fixture = dir.join("fixture.py");
        std::fs::write(&fixture, include_str!("acp/fixture.py")).unwrap();
        let path = dir.join("runner.yaml");
        std::fs::write(
            &path,
            format!(
                "adapters:\n  script:\n    url: http://127.0.0.1\n    kind: acp\n    billing: local\n    command: python3\n    args: ['{}', '--env-out', '{}', '--session-out', '{}']\nprojects: {{}}\n",
                fixture.display(),
                env_out.display(),
                session_out.display()
            ),
        )
        .unwrap();
        let marker = format!("ACP_DOCTOR_UNLISTED_{}", rand::random::<u64>());
        std::env::set_var(&marker, "present");
        let checks = inspect_with_path(&path, std::env::var_os("PATH").as_deref()).await;
        std::env::remove_var(&marker);
        std::fs::remove_dir_all(&dir).unwrap();
        let text = checks
            .iter()
            .map(|check| check.subject.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("ACP protocol version 1"), "{text}");
        assert!(text.contains("E-RUN-144"), "{text}");
        assert!(text.contains("ACP executable:"), "{text}");
        assert!(
            text.contains(
                "E-RUN-147: runner script MCP credential file mode 0600; token occurrences 0"
            ),
            "{text}"
        );
        assert!(
            text.contains("E-RUN-148: runner script ACP environment allowlist PATH,HOME,LANG,TERM"),
            "{text}"
        );
        assert!(!text.contains(&marker), "{text}");
    }

    #[tokio::test]
    async fn acp_doctor_ignores_sdk_variables_reinjected_by_python() {
        let dir = std::env::temp_dir().join(format!("acp-doctor-sdk-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let env_out = dir.join("env");
        let session_out = dir.join("session");
        let fixture = dir.join("fixture.py");
        std::fs::write(&fixture, include_str!("acp/fixture.py")).unwrap();
        let path = dir.join("runner.yaml");
        std::fs::write(
            &path,
            format!(
                "adapters:\n  script:\n    url: http://127.0.0.1\n    kind: acp\n    billing: local\n    command: python3\n    args: ['{}', '--env-out', '{}', '--session-out', '{}']\nprojects: {{}}\n",
                fixture.display(),
                env_out.display(),
                session_out.display()
            ),
        )
        .unwrap();
        let platform = ["CPATH", "LIBRARY_PATH", "MANPATH", "SDKROOT"];
        let prior: Vec<_> = platform
            .iter()
            .map(|name| (*name, std::env::var_os(name)))
            .collect();
        for name in platform {
            std::env::set_var(name, "/usr/share/man");
        }
        let checks = inspect_with_path(&path, std::env::var_os("PATH").as_deref()).await;
        for (name, value) in prior {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
        let text = checks
            .iter()
            .map(|check| check.subject.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            text.contains("E-RUN-148: runner script ACP environment allowlist PATH,HOME,LANG,TERM"),
            "{text}"
        );
        assert!(
            !text.contains("E-RUN-148: runner script ACP environment CPATH")
                && !text.contains("LIBRARY_PATH")
                && !text.contains("MANPATH")
                && !text.contains("SDKROOT"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn acp_doctor_reports_an_unlisted_variable_the_child_saw() {
        let dir = std::env::temp_dir().join(format!("acp-doctor-env-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let env_out = dir.join("env");
        let session_out = dir.join("session");
        let fixture = dir.join("fixture.py");
        std::fs::write(&fixture, include_str!("acp/fixture.py")).unwrap();
        let marker = format!("ACP_DOCTOR_LEAK_{}", rand::random::<u64>());
        let path = dir.join("runner.yaml");
        std::fs::write(
            &path,
            format!(
                "adapters:\n  script:\n    url: http://127.0.0.1\n    kind: acp\n    billing: local\n    command: python3\n    args: ['{}', '--env-out', '{}', '--session-out', '{}', '--mention', '{}']\nprojects: {{}}\n",
                fixture.display(),
                env_out.display(),
                session_out.display(),
                marker
            ),
        )
        .unwrap();
        std::env::set_var(&marker, "present");
        let checks = inspect_with_path(&path, std::env::var_os("PATH").as_deref()).await;
        std::env::remove_var(&marker);
        std::fs::remove_dir_all(&dir).unwrap();
        let text = checks
            .iter()
            .map(|check| check.subject.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            text.contains(&format!(
                "E-RUN-148: runner script ACP environment {marker}"
            )),
            "{text}"
        );
    }

    #[tokio::test]
    async fn acp_doctor_names_the_agent_token_variable_without_its_value() {
        let dir = std::env::temp_dir().join(format!("acp-doctor-token-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let fixture = dir.join("fixture.py");
        std::fs::write(&fixture, include_str!("acp/fixture.py")).unwrap();
        let variable = format!("HBOARD_ROLE_{}", rand::random::<u64>());
        let secret = format!("{:032x}", rand::random::<u128>());
        let path = dir.join("runner.yaml");
        std::fs::write(
            &path,
            format!(
                "adapters:\n  script:\n    url: http://127.0.0.1\n    kind: acp\n    billing: local\n    command: python3\n    args: ['{}']\nprojects:\n  demo:\n    builder:\n      adapter: script\n      harness: acp\n      cwd: '{}'\n      team: implementation\n      model_family: local\n      acknowledged_untested: true\n      agent_token_env: {variable}\n",
                fixture.display(),
                dir.display()
            ),
        )
        .unwrap();
        std::env::remove_var(&variable);
        let missing = inspect_with_path(&path, std::env::var_os("PATH").as_deref()).await;
        let missing_text = missing
            .iter()
            .map(|check| check.subject.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        std::env::set_var(&variable, &secret);
        let present = inspect_with_path(&path, std::env::var_os("PATH").as_deref()).await;
        std::env::remove_var(&variable);
        std::fs::remove_dir_all(&dir).unwrap();
        let present_text = present
            .iter()
            .map(|check| check.subject.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            missing_text.contains(&format!(
                "E-RUN-149: runner script role builder agent_token_env {variable} is unset or empty"
            )),
            "{missing_text}"
        );
        assert!(
            present_text.contains(&format!(
                "E-RUN-149: runner script role builder agent_token_env {variable} is set"
            )),
            "{present_text}"
        );
        assert!(present_text.contains("MCP credential file mode 0600"));
        assert!(!present_text.contains(&secret));
        assert!(!missing_text.contains(&secret));
    }
}
