use super::config;
use hboard::doctor::{Check, Level};
use std::path::Path;
use std::time::Duration;

fn check(level: Level, subject: impl Into<String>) -> Check {
    Check {
        level,
        subject: subject.into(),
        remedy: String::new(),
    }
}

/// Inspect configuration and probe health without starting or authenticating a session.
pub async fn inspect(path: &Path) -> Vec<Check> {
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
    for (name, instance) in &config.adapters {
        let name = if config::identifier(name) {
            name.as_str()
        } else {
            "(invalid name)"
        };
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
    for (project, role, limits) in config.role_limits() {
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
    checks
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::head, Router};

    async fn report(yaml: &str) -> Vec<Check> {
        let dir = std::env::temp_dir().join(format!("pl85-doctor-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("runner.yaml");
        std::fs::write(&path, yaml).unwrap();
        let report = inspect(&path).await;
        std::fs::remove_dir_all(dir).unwrap();
        report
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
}
