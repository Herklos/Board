//! S3: the token operations behind both the owner HTTP routes and the direct
//! CLI path. Token format `hb-<role>-<32 hex>`; only the SHA-256 hash is
//! stored. A token is printed exactly once, by whoever created it.
//! Revocation is a soft delete (migration 5): the row stays so the owner list
//! can show created/revoked, but the token stops authenticating at once. A
//! lease held by a revoked token is NOT freed at once — it expires normally.

use hboard_core::store::{Agent, Store, StoreError};
use sha2::{Digest, Sha256};

/// Typed errors the routes and the CLI share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    /// role/machine already has an active token
    Exists,
    /// The role is not listed in `roles.yaml`. The string is the role name.
    UnknownRole(String),
    /// Domains missing from the project's catalog.
    UnknownDomain(String),
    /// The domain request has the wrong shape or contains no names.
    InvalidDomains,
    /// no project given and several projects are configured
    ProjectRequired,
    /// The project is not listed in `daemon.yaml`. The string is the project name.
    UnknownProject(String),
    /// A store call failed. The string is the store error text.
    Store(String),
}

impl TokenError {
    /// Returns the stable code: `exists`, `unknown_role`, `project_required`, `unknown_project`, or `store`.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            TokenError::Exists => "exists",
            TokenError::UnknownRole(_) => "unknown_role",
            TokenError::UnknownDomain(_) => "unknown_domain",
            TokenError::InvalidDomains => "invalid_domains",
            TokenError::ProjectRequired => "project_required",
            TokenError::UnknownProject(_) => "unknown_project",
            TokenError::Store(_) => "store",
        }
    }
    /// Returns the message shown to the operator.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            TokenError::Exists => "a token already exists for this role/machine".into(),
            TokenError::UnknownDomain(names) => format!("unknown domains: {names}"),
            TokenError::InvalidDomains => "domains must contain at least one name".into(),
            TokenError::UnknownRole(r) => format!("unknown_role '{r}': not in roles.yaml"),
            TokenError::ProjectRequired => {
                "project_required: pass --project <name> (daemon.yaml lists several)".into()
            }
            TokenError::UnknownProject(n) => {
                format!("unknown_project '{n}': not in daemon.yaml")
            }
            TokenError::Store(e) => e.clone(),
        }
    }
}

impl From<StoreError> for TokenError {
    fn from(e: StoreError) -> Self {
        TokenError::Store(e.to_string())
    }
}

/// Split repeated and comma-separated domain arguments into a normalized set.
#[must_use]
pub fn domain_names(values: &[String]) -> Vec<String> {
    values
        .iter()
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Resolve a token's authority against its project catalog.
///
/// # Errors
/// Returns an error when the requested set is empty or names unknown domains.
pub fn resolve_domains(
    catalog: &hboard_core::config::domains::DomainsFile,
    requested: Option<&[String]>,
) -> Result<Vec<String>, TokenError> {
    let Some(requested) = requested else {
        return Ok(vec![catalog.default_domain.clone()]);
    };
    let domains = domain_names(requested);
    if domains.is_empty() {
        return Err(TokenError::InvalidDomains);
    }
    let unknown: Vec<_> = domains
        .iter()
        .filter(|name| !catalog.domains.contains_key(*name))
        .cloned()
        .collect();
    if !unknown.is_empty() {
        return Err(TokenError::UnknownDomain(unknown.join(", ")));
    }
    Ok(domains)
}

/// Returns the SHA-256 hex digest stored for `token`. The plaintext is not stored.
#[must_use]
pub fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn new_token(role: &str) -> String {
    format!("hb-{}-{}", role, hex::encode(rand::random::<[u8; 16]>()))
}

fn agent_id(role: &str, machine: &str) -> String {
    format!("{role}-{machine}")
}

fn make_agent(
    role: &str,
    machine: &str,
    project: &str,
    token_hash: String,
    created_at: &str,
) -> Agent {
    Agent {
        id: agent_id(role, machine),
        role: role.to_string(),
        machine: machine.to_string(),
        token_hash,
        last_seen_at: None,
        project: project.to_string(),
        created_at: Some(created_at.to_string()),
        revoked_at: None,
        memberships: None,
    }
}

/// Create a token for role/machine, stamped with `created_at` (daemon clock).
/// Err(Exists) when an active token for the same role/machine already exists.
/// The insert runs in one transaction with a purge of any revoked row of the
/// same id, so re-enrolling after a revoke works.
///
/// # Errors
///
/// Returns `TokenError::Exists` when an active token for this role and machine
/// already exists, and `TokenError::Store` when listing agents or the insert
/// transaction fails.
pub fn create_token(
    store: &dyn Store,
    role: &str,
    machine: &str,
    project: &str,
    created_at: &str,
    domains: &[String],
) -> Result<(String, Agent), TokenError> {
    if store
        .list_agents()?
        .iter()
        .any(|a| a.id == agent_id(role, machine))
    {
        return Err(TokenError::Exists);
    }
    let token = new_token(role);
    let hash = hash_token(&token);
    let role = role.to_string();
    let machine = machine.to_string();
    let project = project.to_string();
    let created_at = created_at.to_string();
    store.transact(&mut |tx| {
        let err = |e: StoreError| serde_json::json!({"code": "store", "message": e.to_string()});
        // Hard-delete only a revoked leftover (an active row would have
        // returned Exists above); then insert the new agent.
        tx.delete_agent(&role, &machine).map_err(err)?;
        tx.create_agent(&make_agent(
            &role,
            &machine,
            &project,
            hash.clone(),
            &created_at,
        ))
        .map_err(err)?;
        tx.set_agent_domains(&agent_id(&role, &machine), domains)
            .map_err(err)?;
        Ok(serde_json::json!({"ok": true}))
    })?;
    Ok((
        token,
        make_agent(&role, &machine, &project, hash, &created_at),
    ))
}

/// Revoke: soft delete at time `at`. The token is refused on its next call
/// (`bad_token`); a lease it holds is NOT freed at once — it expires normally.
///
/// # Errors
///
/// Returns `TokenError::Store` when the revoke cannot be written.
pub fn revoke_token(
    store: &dyn Store,
    role: &str,
    machine: &str,
    at: &str,
) -> Result<bool, TokenError> {
    Ok(store.revoke_agent(role, machine, at)?)
}

/// Rotate in one transaction: purge the old row, insert the new one.
///
/// # Errors
///
/// Returns `TokenError::Store` when the purge-and-insert transaction fails.
pub fn rotate_token(
    store: &dyn Store,
    role: &str,
    machine: &str,
    project: &str,
    created_at: &str,
    domains: Option<&[String]>,
    default_domain: &str,
) -> Result<String, TokenError> {
    let new = new_token(role);
    let hash = hash_token(&new);
    let role = role.to_string();
    let machine = machine.to_string();
    let project = project.to_string();
    let created_at = created_at.to_string();
    store.transact(&mut |tx| {
        let err = |e: StoreError| serde_json::json!({"code": "store", "message": e.to_string()});
        let mut scope = match domains {
            Some(domains) => domains.to_vec(),
            None => tx.agent_domains(&agent_id(&role, &machine)).map_err(err)?,
        };
        if scope.is_empty() {
            scope.push(default_domain.to_owned());
        }
        tx.delete_agent(&role, &machine).map_err(err)?;
        tx.create_agent(&make_agent(
            &role,
            &machine,
            &project,
            hash.clone(),
            &created_at,
        ))
        .map_err(err)?;
        tx.set_agent_domains(&agent_id(&role, &machine), &scope)
            .map_err(err)?;
        Ok(serde_json::json!({"ok": true}))
    })?;
    Ok(new)
}

/// Active agents; never a token, never a hash.
///
/// # Errors
///
/// Returns `TokenError::Store` when the store cannot list agents.
pub fn list_tokens(store: &dyn Store) -> Result<Vec<Agent>, TokenError> {
    Ok(store.list_agents()?)
}

/// Every agent including revoked ones, for the owner list route.
///
/// # Errors
///
/// Returns `TokenError::Store` when the store cannot list agents.
pub fn list_tokens_with_revoked(store: &dyn Store) -> Result<Vec<Agent>, TokenError> {
    Ok(store.list_agents_with_revoked()?)
}

/// Resolve a cross-project token's project-to-role assignments.
pub type Memberships = std::collections::BTreeMap<String, String>;

/// Open a lock shared by CLI and daemon operations across the configured stores.
///
/// # Errors
/// Returns an error when the lock cannot be opened or acquired.
pub fn lock_identities(db_path: &str) -> Result<std::fs::File, TokenError> {
    let path = std::path::Path::new(db_path).with_extension("identities.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|e| TokenError::Store(e.to_string()))?;
    file.lock().map_err(|e| TokenError::Store(e.to_string()))?;
    Ok(file)
}

/// Create one credential across the requested stores. The caller serializes
/// named identity mutations and validates the roles against project configs.
///
/// # Errors
/// Returns an error for duplicate names, unknown projects, or a store failure.
/// On an insert failure, attempts to revoke every preceding insert by hash.
pub fn create_identity(
    stores: &[(&str, &dyn Store)],
    name: &str,
    memberships: &Memberships,
    at: &str,
) -> Result<String, TokenError> {
    create_scoped_identity(
        stores,
        name,
        memberships,
        at,
        &std::collections::BTreeMap::new(),
    )
}

/// Create an identity with validated scope for each project.
///
/// # Errors
/// Returns an error for duplicate names, unknown projects, or a store failure.
pub fn create_scoped_identity(
    stores: &[(&str, &dyn Store)],
    name: &str,
    memberships: &Memberships,
    at: &str,
    scopes: &std::collections::BTreeMap<String, Vec<String>>,
) -> Result<String, TokenError> {
    if name.trim().is_empty() || memberships.is_empty() {
        return Err(TokenError::ProjectRequired);
    }
    let mut targets = Vec::new();
    for (project, role) in memberships {
        let (_, store) = stores
            .iter()
            .find(|(candidate, _)| candidate == project)
            .ok_or_else(|| TokenError::UnknownProject(project.clone()))?;
        targets.push((project, role, *store));
    }
    for (_, store) in stores {
        if store
            .list_agents()?
            .iter()
            .any(|a| a.memberships.is_some() && a.machine == name)
        {
            return Err(TokenError::Exists);
        }
    }

    let token = new_token("identity");
    let hash = hash_token(&token);
    let id = format!("identity:{}", hex::encode(rand::random::<[u8; 16]>()));
    for (index, (project, role, store)) in targets.iter().enumerate() {
        let mut agent = make_agent(role, name, project, hash.clone(), at);
        agent.id.clone_from(&id);
        agent.memberships = Some(memberships.clone());
        let insert = if let Some(scope) = scopes.get(*project) {
            store.transact(&mut |tx| {
                let err = |e: StoreError| serde_json::json!({"code": "store", "message": e.to_string()});
                tx.create_agent(&agent).map_err(err)?;
                tx.set_agent_domains(&agent.id, scope).map_err(err)?;
                Ok(serde_json::Value::Null)
            }).map(|_| ())
        } else {
            store.create_agent(&agent)
        };
        if let Err(error) = insert {
            let mut failures = vec![format!("project {project}: {error}")];
            for (project, _, store) in targets.iter().take(index) {
                if let Err(error) = store.revoke_agent_hash(&hash, at) {
                    failures.push(format!("rollback in {project}: {error}"));
                }
            }
            return Err(TokenError::Store(failures.join(", ")));
        }
    }
    Ok(token)
}

/// Revoke legacy role/machine rows and all memberships of matching identities.
/// An empty role selects a named identity. A project filter scopes selection,
/// while matching named identities are revoked in all their projects.
///
/// # Errors
/// Returns all store failures after trying every store.
pub fn revoke_across(
    stores: &[(&str, &dyn Store)],
    role: &str,
    machine: &str,
    at: &str,
    project_filter: Option<&str>,
) -> Result<(), TokenError> {
    let mut hashes = std::collections::BTreeSet::new();
    let mut failures = Vec::new();
    for (project, store) in stores {
        match store.list_agents() {
            Ok(agents) => hashes.extend(
                agents
                    .into_iter()
                    .filter(|a| {
                        a.machine == machine
                            && a.memberships.as_ref().is_some_and(|memberships| {
                                memberships.iter().any(|(project, assigned_role)| {
                                    project_filter.is_none_or(|filter| filter == project)
                                        && (role.is_empty() || assigned_role == role)
                                })
                            })
                    })
                    .map(|a| a.token_hash),
            ),
            Err(e) => failures.push(format!("{project}: {e}")),
        }
    }
    for (project, store) in stores {
        if !role.is_empty() && project_filter.is_none_or(|filter| filter == *project) {
            if let Err(e) = revoke_token(*store, role, machine, at) {
                failures.push(format!("{project}: {}", e.message()));
            }
        }
        for hash in &hashes {
            if let Err(e) = store.revoke_agent_hash(hash, at) {
                failures.push(format!("{project}: {e}"));
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(TokenError::Store(failures.join(", ")))
    }
}
