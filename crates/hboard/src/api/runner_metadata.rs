use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::http::HeaderMap;
use hboard_core::engine::machine::Engine;
use serde_json::{json, Value};

const MARGIN_SECONDS: u64 = 5;

/// One observation per configured project and role, discarded on restart.
#[derive(Debug, Default)]
pub struct RunnerMetadata(Mutex<HashMap<String, HashMap<String, Observation>>>);

#[derive(Debug)]
struct Observation {
    received: Instant,
    lifetime: Duration,
    adapter: &'static str,
    instance: String,
    limits: Value,
    server_state: Option<&'static str>,
    version: Option<String>,
}

fn single<'a>(headers: &'a HeaderMap, name: &'static str) -> Option<&'a str> {
    let values = headers.get_all(name);
    let mut values = values.iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

fn cap(headers: &HeaderMap, name: &'static str) -> Option<u64> {
    let text = single(headers, name)?;
    if text.starts_with('0') || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // Keep numbers exact in the browser's JSON number representation.
    text.parse()
        .ok()
        .filter(|n| (1..=9_007_199_254_740_991).contains(n))
}

fn version(text: &str) -> bool {
    let parts = text.split('.');
    text.len() <= 32
        && parts.clone().count() == 3
        && parts
            .into_iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

impl Observation {
    fn parse(headers: &HeaderMap, wait: u64) -> Option<Self> {
        let adapter = match single(headers, "x-hboard-runner-adapter")? {
            "t3" => "t3",
            "opencode" => "opencode",
            "acp" => "acp",
            "fake" => "fake",
            _ => return None,
        };
        let instance = single(headers, "x-hboard-runner-instance")?;
        if instance.is_empty()
            || instance.len() > 64
            || !instance
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return None;
        }
        let mut limits = serde_json::Map::new();
        for (field, header) in [
            ("daily_starts", "x-hboard-runner-daily-starts"),
            ("cooldown_seconds", "x-hboard-runner-cooldown-seconds"),
            (
                "consecutive_failures",
                "x-hboard-runner-consecutive-failures",
            ),
            ("daily_tokens", "x-hboard-runner-daily-tokens"),
        ] {
            if field == "daily_tokens" && !headers.contains_key(header) {
                continue;
            }
            limits.insert(field.into(), cap(headers, header)?.into());
        }
        Some(Self {
            received: Instant::now(),
            lifetime: Duration::from_secs(2 * wait + MARGIN_SECONDS),
            adapter,
            instance: instance.into(),
            limits: Value::Object(limits),
            server_state: if adapter == "opencode" {
                match single(headers, "x-hboard-runner-server-state") {
                    Some("up") => Some("up"),
                    Some("idle") => Some("idle"),
                    Some("down") => Some("down"),
                    _ => None,
                }
            } else {
                None
            },
            version: if adapter == "opencode" || adapter == "acp" {
                single(headers, "x-hboard-runner-version")
                    .filter(|value| version(value))
                    .map(str::to_owned)
            } else {
                None
            },
        })
    }
}

impl RunnerMetadata {
    pub(super) fn observe(&self, engine: &Engine, role: &str, headers: &HeaderMap, wait: u64) {
        let Some(observation) = Observation::parse(headers, wait) else {
            return;
        };
        // The queue bearer is project-scoped, but cannot vouch for a specific
        // role. This separate credential affects only the observation.
        let Some(token) = single(headers, "x-hboard-runner-role-token")
            .or_else(|| {
                (!headers.contains_key("x-hboard-runner-role-token"))
                    .then(|| single(headers, "x-hboard-agent-scope-token"))
                    .flatten()
            })
            .filter(|token| !token.is_empty() && token.len() <= 256)
        else {
            return;
        };
        let Ok(Some(agent)) = engine
            .store
            .get_agent_by_token_hash(&crate::tokens::hash_token(token))
        else {
            return;
        };
        if agent.project != engine.config.project
            || agent.role != role
            || agent.role == "runner"
            || !engine.config.board.roles.roles.contains_key(&agent.role)
        {
            return;
        }
        if let Ok(mut projects) = self.0.lock() {
            let roles = projects.entry(agent.project).or_default();
            if roles
                .get(&agent.role)
                .is_none_or(|old| old.received <= observation.received)
            {
                roles.insert(agent.role, observation);
            }
        }
    }

    pub(super) fn annotate(&self, project: &str, roles: &mut [Value]) {
        let Ok(projects) = self.0.lock() else { return };
        let Some(entries) = projects.get(project) else {
            return;
        };
        for role in roles {
            let Some(entry) = role["name"].as_str().and_then(|name| entries.get(name)) else {
                continue;
            };
            let fresh = entry.received.elapsed() < entry.lifetime;
            let mut runner = serde_json::Map::from_iter([
                ("mode".into(), json!("driven")),
                ("adapter".into(), json!(entry.adapter)),
                ("adapter_instance".into(), json!(entry.instance)),
                (
                    "state".into(),
                    json!(if fresh { "active" } else { "stopped" }),
                ),
                ("limits".into(), entry.limits.clone()),
            ]);
            if fresh {
                if let Some(state) = entry.server_state {
                    runner.insert("server_state".into(), json!(state));
                }
                if let Some(version) = &entry.version {
                    runner.insert("version".into(), json!(version));
                }
            }
            role["runner"] = Value::Object(runner);
        }
    }
}
