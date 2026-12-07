//! Optional project domain definitions.

use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// The built-in domain used when the catalog is absent.
pub const DEFAULT_DOMAIN: &str = "default";
/// Glyphs accepted by domain definitions.
pub const DOMAIN_ICONS: &[&str] = &[
    "code", "cycle", "box", "chart", "shield", "server", "globe", "flag", "book", "spark",
    "layers", "tool",
];

/// A project's domain catalog.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainsFile {
    /// Domain assigned when an item specifies no domains.
    #[serde(default)]
    pub default_domain: String,
    /// Definitions keyed by domain name.
    pub domains: BTreeMap<String, Domain>,
    #[serde(skip)]
    order: Vec<String>,
}

impl Default for DomainsFile {
    fn default() -> Self {
        Self {
            default_domain: DEFAULT_DOMAIN.into(),
            order: vec![DEFAULT_DOMAIN.into()],
            domains: BTreeMap::from([(
                DEFAULT_DOMAIN.into(),
                Domain {
                    title: "Default".into(),
                    icon: "box".into(),
                    ..Domain::default()
                },
            )]),
        }
    }
}

/// One configured domain.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Domain {
    /// Plain-text display title.
    pub title: String,
    /// Plain-text display summary.
    pub summary: String,
    /// A glyph name from the closed list.
    pub icon: String,
    /// Names of configured workflows.
    #[serde(default)]
    pub workflows: Vec<String>,
    /// Criteria for starting work.
    #[serde(default)]
    pub ready: String,
    /// Criteria for finishing work.
    #[serde(default)]
    pub done: String,
    /// Skill directories for future domain roles.
    #[serde(default)]
    pub skills: DomainSkills,
    /// Domain-level grants.
    #[serde(default)]
    pub grants: Option<DomainGrants>,
    /// MCP server names.
    #[serde(default)]
    pub mcp: Vec<String>,
    /// Credential names.
    #[serde(default)]
    pub credentials: Vec<String>,
}

/// Paths relative to the project's skills folder.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainSkills {
    /// Manager skill.
    pub manager: Option<String>,
    /// Executor skill.
    pub executor: Option<String>,
    /// Validator skill.
    pub validator: Option<String>,
}

/// Tool and kind metadata for a domain.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainGrants {
    /// Tool categories.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Documented readable kinds. Visibility uses the role.
    #[serde(default)]
    pub reads: Vec<String>,
    /// Writable kinds.
    #[serde(default)]
    pub writes: Vec<String>,
}

impl DomainsFile {
    /// Domain definitions in catalog order.
    pub fn ordered(&self) -> impl Iterator<Item = (&str, &Domain)> {
        self.order
            .iter()
            .filter_map(|name| self.domains.get(name).map(|domain| (name.as_str(), domain)))
    }

    pub(super) fn load(dir: &Path) -> Result<Self, String> {
        let path = dir.join("domains.yaml");
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !path.is_symlink() => {
                return Ok(Self::default());
            }
            Err(error) => return Err(format!("E-CFG-001: {}: {error}", path.display())),
        };
        // Value's mapping visitor rejects duplicate keys before a typed map can overwrite them.
        let parse_error = |error: serde_yaml::Error| {
            let code = if error.to_string().contains("duplicate entry") {
                "E-CFG-076"
            } else {
                "E-CFG-002"
            };
            super::workflows::yaml_error(&path, &error, code)
        };
        let value = serde_yaml::from_str::<serde_yaml::Value>(&text).map_err(parse_error)?;
        let mut catalog: Self = serde_yaml::from_str(&text).map_err(parse_error)?;
        if let Some(domains) = value.get("domains").and_then(serde_yaml::Value::as_mapping) {
            catalog.order = domains
                .keys()
                .filter_map(serde_yaml::Value::as_str)
                .map(str::to_owned)
                .collect();
        }
        Ok(catalog)
    }
}

/// Domain allowance for one dimension of a role's grants.
#[derive(Debug, PartialEq, Eq)]
pub enum Grant<'a> {
    /// An item domain leaves the role cap unfiltered.
    Unrestricted,
    /// Explicitly permitted names.
    Names(BTreeSet<&'a str>),
}

impl Grant<'_> {
    /// Whether this grant contains the given name.
    #[must_use]
    pub fn allows(&self, name: &str) -> bool {
        match self {
            Self::Unrestricted => true,
            Self::Names(names) => names.contains(name),
        }
    }

    fn intersect<'a>(&self, cap: &'a [String]) -> Grant<'a> {
        Grant::Names(
            cap.iter()
                .map(String::as_str)
                .filter(|name| self.allows(name))
                .collect(),
        )
    }
}

/// Tool categories and record kinds granted for a single item.
#[derive(Debug, PartialEq, Eq)]
pub struct EffectiveGrant<'a> {
    /// Callable tool categories.
    pub tools: Grant<'a>,
    /// Writable record kinds.
    pub writes: Grant<'a>,
}

/// Compute the item allowance before applying role and action-specific checks.
#[must_use]
pub fn item_allowance<'a>(item_domains: &[String], catalog: &'a DomainsFile) -> EffectiveGrant<'a> {
    let domains = if item_domains.is_empty() {
        std::slice::from_ref(&catalog.default_domain)
    } else {
        item_domains
    };
    let mut tools = BTreeSet::new();
    let mut writes = BTreeSet::new();
    for name in domains {
        if let Some(domain) = catalog.domains.get(name) {
            let Some(grants) = &domain.grants else {
                return EffectiveGrant {
                    tools: Grant::Unrestricted,
                    writes: Grant::Unrestricted,
                };
            };
            tools.extend(grants.tools.iter().map(String::as_str));
            writes.extend(grants.writes.iter().map(String::as_str));
        }
    }
    EffectiveGrant {
        tools: Grant::Names(tools),
        writes: Grant::Names(writes),
    }
}

/// Intersect the role cap with the union of the item's domain grants.
#[must_use]
pub fn effective_grant<'a>(
    role: &'a super::workflows::Role,
    item_domains: &[String],
    catalog: &DomainsFile,
) -> EffectiveGrant<'a> {
    let allowance = item_allowance(item_domains, catalog);
    EffectiveGrant {
        tools: allowance.tools.intersect(&role.tools),
        writes: allowance.writes.intersect(&role.writes),
    }
}

/// Whether the session holds every domain assigned to the item.
#[must_use]
pub fn session_may_claim(session_domains: &[String], item_domains: &[String]) -> bool {
    item_domains
        .iter()
        .all(|domain| session_domains.contains(domain))
}
