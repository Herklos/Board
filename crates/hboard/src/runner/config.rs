use super::{Billing, Limits, QueueKey, RoleRunner};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Config {
    pub(super) queue: Option<QueueConfig>,
    pub(super) adapters: BTreeMap<String, Instance>,
    projects: BTreeMap<String, BTreeMap<String, Mapping>>,
}

/// Daemon origin and runner credential reference.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueConfig {
    pub(super) url: String,
    token_env: String,
}

impl QueueConfig {
    pub(super) fn endpoint(&self) -> &str {
        &self.url
    }

    pub(super) fn credential(&self) -> io::Result<String> {
        std::env::var(&self.token_env)
            .ok()
            .filter(|value| !value.is_empty() && value.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or_else(|| io::Error::other("E-RUN-011"))
    }

    /// Create an independent cursor for one role.
    ///
    /// # Errors
    /// Returns a sanitized configuration or initialization code.
    pub fn source(&self) -> io::Result<super::http::HttpQueue> {
        let url = origin(&self.url).ok_or_else(|| io::Error::other("E-RUN-003"))?;
        super::http::HttpQueue::new(&url, self.credential()?)
    }
}
/// Adapter endpoint and credential reference (not a credential).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    /// Validated HTTP(S) origin.
    pub url: String,
    /// Name of the environment variable reserved for the adapter.
    pub secret_env: Option<String>,
    /// Optional environment variable naming an existing T3 OAuth client ID.
    pub oauth_client_id_env: Option<String>,
    /// Owner-declared billing mode.
    pub billing: Option<String>,
    /// Adapter implementation; defaults to the instance name.
    pub kind: Option<String>,
    /// Expected version from the adapter pin.
    pub version_pin: Option<String>,
    /// Optional domain narrowing shared by this instance's mappings.
    pub domains: Option<Vec<String>>,
    /// Explicit T3 project and model for this instance.
    pub t3_target: Option<super::t3::Target>,
    /// Optional `OpenCode` active-turn duration, in seconds.
    pub max_seconds: Option<i64>,
    /// ACP executable. Ignored by other adapters.
    #[serde(default)]
    pub command: Option<String>,
    /// Arguments for the ACP executable.
    #[serde(default)]
    pub args: Vec<String>,
}

/// Refusal and exact owner-facing opt-in text.
pub const SUBSCRIPTION_REFUSAL: &str = "E-RUN-022: Unattended Claude on a subscription raises an unresolved Anthropic terms-of-service question (plans 09 and 11). Review the current terms and, if you decide to proceed, set subscription_optin: true on this role.";

const UNVERIFIED: &[&str] = &["acp", "opencode", "t3"];

impl Instance {
    /// Parse only the declaration, never the credential environment.
    ///
    /// # Errors
    /// Returns a sanitized code for a missing or unknown declaration.
    pub fn billing_mode(&self) -> Result<Billing, &'static str> {
        match self.billing.as_deref() {
            None => Err("E-RUN-020"),
            Some("api_key") => Ok(Billing::ApiKey),
            Some("subscription") => Ok(Billing::Subscription),
            Some("local") => Ok(Billing::Local),
            Some(_) => Err("E-RUN-021"),
        }
    }

    fn guard(&self, mapping: &Mapping) -> Result<Billing, &'static str> {
        let mode = self.billing_mode()?;
        if mode == Billing::Subscription
            && (mapping.harness.eq_ignore_ascii_case("claude")
                || mapping
                    .model_family
                    .to_ascii_lowercase()
                    .starts_with("claude"))
            && !mapping.subscription_optin
        {
            return Err(SUBSCRIPTION_REFUSAL);
        }
        if (UNVERIFIED.contains(&self.kind.as_deref().unwrap_or(&mapping.adapter))
            || UNVERIFIED.contains(&mapping.adapter.as_str()))
            && !mapping.acknowledged_untested
        {
            return Err("E-RUN-023");
        }
        Ok(mode)
    }
}

/// Validated adapters and role state machines, ready for dependency injection.
#[derive(Debug)]
pub struct Plan {
    /// Read-only queue connection.
    pub queue: Option<QueueConfig>,
    /// Adapter instances keyed by their owner-declared name.
    pub adapters: BTreeMap<String, Instance>,
    /// Role runners paired with their configured adapter instance name.
    pub roles: Vec<(String, RoleRunner)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    adapter: String,
    metadata_token_env: Option<String>,
    harness: String,
    cwd: PathBuf,
    team: String,
    #[serde(default)]
    domains: Vec<String>,
    #[serde(default)]
    model_family: String,
    #[serde(default)]
    limits: Limits,
    #[serde(default)]
    subscription_optin: bool,
    #[serde(default)]
    acknowledged_untested: bool,
    /// ACP child environment allowlist. Empty means PATH, HOME, LANG, and TERM.
    #[serde(default)]
    env: Vec<String>,
    /// Name of the environment variable holding this role's enrolled agent token.
    /// The runner reads it into the MCP env file and does not mint a token.
    #[serde(default)]
    agent_token_env: Option<String>,
}

pub(super) fn identifier(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn env_name(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn origin(text: &str) -> Option<reqwest::Url> {
    let url = reqwest::Url::parse(text).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && matches!(url.path(), "" | "/"))
    .then_some(url)
}

impl Config {
    pub(super) fn opencode_roles<'a>(
        &'a self,
        instance: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a str, &'a Path)> {
        self.projects.iter().flat_map(move |(project, roles)| {
            roles.iter().filter_map(move |(role, mapping)| {
                (mapping.adapter == instance && identifier(project) && identifier(role))
                    .then_some((project.as_str(), role.as_str(), mapping.cwd.as_path()))
            })
        })
    }

    pub(super) fn parse(text: &str) -> Result<Self, &'static str> {
        serde_yaml::from_str(text).map_err(|_redacted| "E-RUN-002")
    }

    pub(super) fn acp_token_envs(&self, adapter: &str) -> Vec<(String, Option<String>)> {
        self.projects
            .values()
            .flat_map(|roles| {
                roles
                    .iter()
                    .filter(|(role, mapping)| mapping.adapter == adapter && !role.is_empty())
                    .map(|(role, mapping)| (role.clone(), mapping.agent_token_env.clone()))
            })
            .collect()
    }

    pub(super) fn acp_env(&self, adapter: &str) -> Vec<String> {
        let listed = self
            .projects
            .values()
            .flat_map(|roles| roles.values())
            .find(|mapping| mapping.adapter == adapter)
            .map_or_default(|mapping| mapping.env.clone());
        if listed.is_empty() {
            super::acp::default_env()
        } else {
            listed
        }
    }

    pub(super) fn role_limits(&self) -> impl Iterator<Item = (&str, &str, &Limits)> {
        self.projects.iter().flat_map(|(project, roles)| {
            roles.iter().filter_map(move |(role, mapping)| {
                (identifier(project) && identifier(role)).then_some((
                    project.as_str(),
                    role.as_str(),
                    &mapping.limits,
                ))
            })
        })
    }
}

impl Instance {
    pub(super) fn opencode_max_seconds(&self, name: &str) -> Result<u64, &'static str> {
        match self.max_seconds {
            None => Ok(super::opencode::DEFAULT_MAX_SECONDS),
            Some(seconds) if matches!(self.kind.as_deref().unwrap_or(name), "opencode" | "acp") => {
                u64::try_from(seconds)
                    .ok()
                    .filter(|seconds| (1..=600).contains(seconds))
                    .ok_or("E-RUN-004")
            }
            Some(_) => Err("E-RUN-004"),
        }
    }

    pub(super) fn validate_endpoint(&self) -> Result<(), &'static str> {
        let instance = self;
        if instance.domains.as_ref().is_some_and(|domains| {
            domains.is_empty() || domains.iter().any(|name| !identifier(name))
        }) {
            return Err("E-RUN-070");
        }
        if origin(&instance.url).is_none() {
            return Err("E-RUN-003");
        }
        if instance
            .secret_env
            .iter()
            .chain(&instance.oauth_client_id_env)
            .any(|name| !env_name(name))
        {
            return Err("E-RUN-004");
        }
        Ok(())
    }
}

pub(super) fn granted_tools(cwd: &Path, role: &str) -> Result<Vec<String>, &'static str> {
    let source =
        std::fs::read_to_string(cwd.join(".hboard/roles.yaml")).map_err(|_redacted| "E-RUN-007")?;
    let declared: hboard_core::config::workflows::RolesFile =
        serde_yaml::from_str(&source).map_err(|_redacted| "E-RUN-007")?;
    declared
        .roles
        .get(role)
        .map(hboard::board_tools_for)
        .ok_or("E-RUN-007")
}

pub(super) fn validate_config(config: Config) -> Result<Plan, &'static str> {
    for (name, instance) in &config.adapters {
        instance.validate_endpoint()?;
        instance.billing_mode()?;
        instance.opencode_max_seconds(name)?;
        acp_command(name, instance)?;
    }
    let mut roles = Vec::new();
    for (project, mappings) in config.projects {
        for (role, mapping) in mappings {
            if !identifier(&project)
                || !identifier(&role)
                || !identifier(&mapping.harness)
                || !identifier(&mapping.team)
                || !mapping.cwd.is_absolute()
                || mapping
                    .metadata_token_env
                    .as_deref()
                    .is_some_and(|name| !env_name(name))
            {
                return Err("E-RUN-005");
            }
            if !identifier(&mapping.model_family) {
                return Err("E-RUN-010");
            }
            let instance = config.adapters.get(&mapping.adapter).ok_or("E-RUN-005")?;
            let mode = instance.guard(&mapping)?;
            let kind = instance.kind.as_deref().unwrap_or(&mapping.adapter);
            if mapping
                .limits
                .daily_tokens
                .is_some_and(|tokens| tokens <= 0 || !matches!(kind, "opencode" | "acp"))
            {
                return Err("E-RUN-006");
            }
            if instance.domains.is_some() && !mapping.domains.is_empty() {
                return Err("E-RUN-070");
            }
            if kind == "acp"
                && mapping
                    .env
                    .iter()
                    .any(|name| !env_name(name) || name == "HBOARD_TOKEN")
            {
                return Err("E-RUN-148");
            }
            if mapping
                .agent_token_env
                .as_deref()
                .is_some_and(|name| kind != "acp" || !env_name(name))
            {
                return Err("E-RUN-149");
            }
            if mapping.limits.daily_starts == 0
                || mapping.limits.cooldown_seconds == 0
                || mapping.limits.consecutive_failures == 0
            {
                return Err("E-RUN-006");
            }
            let tools = granted_tools(&mapping.cwd, &role)?;
            let prompt = format!("Join as {role} and work the queue via HBoard MCP.");
            let mut runner = RoleRunner::new(
                QueueKey {
                    project: project.clone(),
                    role,
                    team: mapping.team,
                    domains: instance.domains.clone().unwrap_or(mapping.domains),
                    harness: mapping.harness,
                    model_family: mapping.model_family,
                },
                mapping.cwd,
                prompt,
                mapping.limits,
            );
            runner.declared_billing = Some(mode);
            runner.metadata_token_env = mapping.metadata_token_env;
            runner.granted_tools = tools;
            if !mapping.env.is_empty() {
                runner.acp_env = mapping.env;
            }
            runner.agent_token_env = mapping.agent_token_env;
            roles.push((mapping.adapter, runner));
        }
    }
    Ok(Plan {
        queue: config.queue,
        adapters: config.adapters,
        roles,
    })
}

fn acp_command(name: &str, instance: &Instance) -> Result<(), &'static str> {
    if instance.kind.as_deref().unwrap_or(name) != "acp" {
        return Ok(());
    }
    let command = instance.command.as_deref().ok_or("E-RUN-141")?;
    let unsafe_text =
        |text: &str| text.is_empty() || text.bytes().any(|byte| byte == 0 || byte == b'\n');
    if unsafe_text(command) || instance.args.iter().any(|arg| unsafe_text(arg)) {
        return Err("E-RUN-141");
    }
    Ok(())
}

fn validate(text: &str) -> Result<Plan, &'static str> {
    validate_config(Config::parse(text)?)
}

/// Read only owner configuration; never include raw YAML or parse errors in diagnostics.
///
/// # Errors
/// Returns a sanitized code if the input cannot be read or validated.
pub fn load(path: &Path) -> io::Result<Plan> {
    let text = std::fs::read_to_string(path).map_err(|_redacted| io::Error::other("E-RUN-001"))?;
    let plan = validate(&text).map_err(io::Error::other)?;
    let queue = plan
        .queue
        .as_ref()
        .ok_or_else(|| io::Error::other("E-RUN-011"))?;
    if origin(&queue.url).is_none() {
        return Err(io::Error::other("E-RUN-003"));
    }
    if !env_name(&queue.token_env) {
        return Err(io::Error::other("E-RUN-011"));
    }
    queue.credential()?;
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(yaml: &str) -> Option<&'static str> {
        validate(yaml).err()
    }

    #[test]
    fn runner_role_rules_use_only_the_declared_gates() {
        let home = std::env::temp_dir().join(format!("pl121-{}", rand::random::<u64>()));
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        std::fs::write(
            home.join(".hboard/roles.yaml"),
            "roles:\n  builder: {skill: s, tools: [write]}\n  reviewer: {skill: s, tools: [test]}\n  coordinator: {skill: s, tools: [coordinate]}\n  observer: {skill: s}\n",
        )
        .unwrap();
        let floor = super::super::opencode::render_permissions(&[]);
        assert!(floor.iter().any(|(name, rule)| name == "hboard_submit"
            && matches!(rule, super::super::opencode::Rule::Allow)));
        for (role, extra) in [
            ("builder", &[][..]),
            ("reviewer", &["hboard_verify"][..]),
            (
                "coordinator",
                &["hboard_answer_question", "hboard_pass_up"][..],
            ),
            ("observer", &[][..]),
        ] {
            let rules =
                super::super::opencode::render_permissions(&granted_tools(&home, role).unwrap());
            let added: Vec<_> = rules
                .iter()
                .filter(|(name, _)| !floor.iter().any(|(base, _)| base == name))
                .collect();
            assert_eq!(
                added
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>(),
                extra
            );
            assert!(added
                .iter()
                .all(|(_, rule)| matches!(rule, super::super::opencode::Rule::Allow)));
        }
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn billing_declaration_required_and_closed() {
        for (field, expected) in [
            ("", Some("E-RUN-020")),
            (", billing: invalid", Some("E-RUN-021")),
            (", billing: local", None),
            (", billing: api_key", None),
            (", billing: subscription", None),
        ] {
            assert_eq!(
                code(&format!(
                    "adapters: {{fake: {{url: 'http://localhost'{field}}}}}\nprojects: {{}}"
                )),
                expected
            );
        }
    }

    #[test]
    fn claude_subscription_requires_role_opt_in() {
        let mut config: Config =
            serde_yaml::from_str(&mapping(&std::env::temp_dir(), "fake", 1)).unwrap();
        let instance = config.adapters.get_mut("fake").unwrap();
        let role = config.projects.get_mut("p").unwrap().get_mut("r").unwrap();
        role.harness = "claude".into();
        assert_eq!(instance.guard(role), Ok(Billing::Local));
        instance.billing = Some("subscription".into());
        assert_eq!(instance.guard(role), Err(SUBSCRIPTION_REFUSAL));
        role.subscription_optin = true;
        assert_eq!(instance.guard(role), Ok(Billing::Subscription));
    }

    #[test]
    fn unverified_registry_requires_acknowledgement() {
        assert_eq!(UNVERIFIED, ["acp", "opencode", "t3"]);
        let mut config: Config =
            serde_yaml::from_str(&mapping(&std::env::temp_dir(), "fake", 1)).unwrap();
        let instance = config.adapters.get_mut("fake").unwrap();
        let role = config.projects.get_mut("p").unwrap().get_mut("r").unwrap();
        for kind in UNVERIFIED {
            instance.kind = Some((*kind).into());
            for billing in ["api_key", "subscription", "local"] {
                instance.billing = Some(billing.into());
                role.acknowledged_untested = false;
                assert_eq!(instance.guard(role), Err("E-RUN-023"));
                role.acknowledged_untested = true;
                assert_eq!(instance.guard(role), instance.billing_mode());
            }
        }
    }

    #[test]
    fn t3_claude_subscription_requires_both_role_declarations() {
        let mut config: Config =
            serde_yaml::from_str(&mapping(&std::env::temp_dir(), "fake", 1)).unwrap();
        let instance = config.adapters.get_mut("fake").unwrap();
        instance.kind = Some("t3".into());
        instance.billing = Some("subscription".into());
        let role = config.projects.get_mut("p").unwrap().get_mut("r").unwrap();
        role.model_family = "claude-sonnet".into();
        role.acknowledged_untested = true;
        assert_eq!(instance.guard(role), Err(SUBSCRIPTION_REFUSAL));
        role.subscription_optin = true;
        role.acknowledged_untested = false;
        assert_eq!(instance.guard(role), Err("E-RUN-023"));
        role.acknowledged_untested = true;
        assert_eq!(instance.guard(role), Ok(Billing::Subscription));
    }

    fn mapping(cwd: &Path, adapter: &str, cap: u64) -> String {
        format!(
            "adapters: {{fake: {{url: 'http://localhost', billing: local}}}}\n\
             projects:\n  p:\n    r: {{adapter: {adapter}, harness: fake, cwd: '{}', \
             team: t, model_family: local, limits: {{daily_starts: {cap}}}}}",
            cwd.display()
        )
    }

    #[test]
    fn e_run_001_unreadable() {
        let missing = std::env::temp_dir().join(format!("missing-{}", rand::random::<u64>()));
        assert_eq!(load(&missing).err().unwrap().to_string(), "E-RUN-001");
    }

    #[test]
    fn e_run_002_closed_schema() {
        assert_eq!(
            code("adapters: {fake: {url: 'http://localhost', secret: CANARY_VALUE}}\nprojects: {}"),
            Some("E-RUN-002")
        );
    }

    #[test]
    fn e_run_003_url_has_credentials() {
        assert_eq!(
            code("adapters: {fake: {url: 'http://user:CANARY_VALUE@localhost'}}\nprojects: {}"),
            Some("E-RUN-003")
        );
    }

    #[test]
    fn e_run_004_not_an_env_name() {
        assert_eq!(
            code("adapters: {fake: {url: 'http://localhost', secret_env: 'KEY=CANARY_VALUE'}}\nprojects: {}"),
            Some("E-RUN-004")
        );
    }

    #[test]
    fn agent_token_env_is_only_a_name_on_acp() {
        let cwd = std::env::temp_dir();
        let unused = format!(
            "adapters: {{fake: {{url: 'http://localhost', billing: local}}}}\n\
             projects:\n  p:\n    r: {{adapter: fake, harness: fake, cwd: '{}', \
             team: t, model_family: local, agent_token_env: HBOARD_ROLE_TOKEN}}",
            cwd.display()
        );
        assert_eq!(code(&unused), Some("E-RUN-149"));
        let malformed = format!(
            "adapters: {{script: {{url: 'http://127.0.0.1', kind: acp, billing: local, command: python3}}}}\n\
             projects:\n  p:\n    r: {{adapter: script, harness: acp, cwd: '{}', team: t, \
             model_family: local, acknowledged_untested: true, agent_token_env: '1BAD'}}",
            cwd.display()
        );
        assert_eq!(code(&malformed), Some("E-RUN-149"));
        let home = std::env::temp_dir().join(format!("acp-token-env-{}", rand::random::<u64>()));
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        std::fs::write(
            home.join(".hboard/roles.yaml"),
            "roles:\n  builder: {skill: s, tools: [write]}\n",
        )
        .unwrap();
        let accepted = format!(
            "adapters: {{script: {{url: 'http://127.0.0.1', kind: acp, billing: local, command: python3}}}}\n\
             projects:\n  p:\n    builder: {{adapter: script, harness: acp, cwd: '{}', team: t, \
             model_family: local, acknowledged_untested: true, agent_token_env: HBOARD_ROLE_TOKEN}}",
            home.display()
        );
        let plan = validate(&accepted).unwrap();
        let stored = plan
            .roles
            .first()
            .map(|(_, role)| role.agent_token_env.as_deref());
        assert_eq!(stored, Some(Some("HBOARD_ROLE_TOKEN")));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn e_run_005_unknown_adapter() {
        assert_eq!(
            code(&mapping(&std::env::temp_dir(), "unknown", 1)),
            Some("E-RUN-005")
        );
    }

    #[test]
    fn e_run_006_zero_limit() {
        assert_eq!(
            code(&mapping(&std::env::temp_dir(), "fake", 0)),
            Some("E-RUN-006")
        );
    }

    #[test]
    fn e_run_007_missing_roles() {
        let missing = std::env::temp_dir().join(format!("missing-{}", rand::random::<u64>()));
        assert_eq!(code(&mapping(&missing, "fake", 1)), Some("E-RUN-007"));
    }

    #[test]
    fn fixed_prompt_uses_only_declared_role_key() {
        let root = std::env::temp_dir().join(format!("runner-role-{}", rand::random::<u64>()));
        std::fs::create_dir_all(root.join(".hboard")).unwrap();
        std::fs::write(
            root.join(".hboard/roles.yaml"),
            "roles: {r: {skill: skills/example, description: UNSENT_CANARY}}",
        )
        .unwrap();
        let plan = validate(&mapping(&root, "fake", 1)).unwrap();
        assert_eq!(plan.roles.len(), 1);
        let (adapter, role) = plan.roles.first().unwrap();
        assert_eq!(adapter, "fake");
        assert_eq!(
            plan.adapters
                .get(adapter)
                .map(|instance| instance.url.as_str()),
            Some("http://localhost")
        );
        assert_eq!(
            role.initial_text,
            "Join as r and work the queue via HBoard MCP."
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
