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
    UnknownRole(String),
    /// no project given and several projects are configured
    ProjectRequired,
    UnknownProject(String),
    Store(String),
}

impl TokenError {
    pub fn code(&self) -> &'static str {
        match self {
            TokenError::Exists => "exists",
            TokenError::UnknownRole(_) => "unknown_role",
            TokenError::ProjectRequired => "project_required",
            TokenError::UnknownProject(_) => "unknown_project",
            TokenError::Store(_) => "store",
        }
    }
    pub fn message(&self) -> String {
        match self {
            TokenError::Exists => "a token already exists for this role/machine".into(),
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

pub fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn new_token(role: &str) -> String {
    format!("hb-{}-{}", role, hex::encode(rand::random::<[u8; 16]>()))
}

fn agent_id(role: &str, machine: &str) -> String {
    format!("{}-{}", role, machine)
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
    }
}

/// Create a token for role/machine, stamped with `created_at` (daemon clock).
/// Err(Exists) when an active token for the same role/machine already exists.
/// The insert runs in one transaction with a purge of any revoked row of the
/// same id, so re-enrolling after a revoke works.
pub fn create_token(
    store: &dyn Store,
    role: &str,
    machine: &str,
    project: &str,
    created_at: &str,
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
        Ok(serde_json::json!({"ok": true}))
    })?;
    Ok((
        token,
        make_agent(&role, &machine, &project, hash, &created_at),
    ))
}

/// Revoke: soft delete at time `at`. The token is refused on its next call
/// (bad_token); a lease it holds is NOT freed at once — it expires normally.
pub fn revoke_token(
    store: &dyn Store,
    role: &str,
    machine: &str,
    at: &str,
) -> Result<bool, TokenError> {
    Ok(store.revoke_agent(role, machine, at)?)
}

/// Rotate in one transaction: purge the old row, insert the new one.
pub fn rotate_token(
    store: &dyn Store,
    role: &str,
    machine: &str,
    project: &str,
    created_at: &str,
) -> Result<String, TokenError> {
    let new = new_token(role);
    let hash = hash_token(&new);
    let role = role.to_string();
    let machine = machine.to_string();
    let project = project.to_string();
    let created_at = created_at.to_string();
    store.transact(&mut |tx| {
        let err = |e: StoreError| serde_json::json!({"code": "store", "message": e.to_string()});
        tx.delete_agent(&role, &machine).map_err(err)?;
        tx.create_agent(&make_agent(
            &role,
            &machine,
            &project,
            hash.clone(),
            &created_at,
        ))
        .map_err(err)?;
        Ok(serde_json::json!({"ok": true}))
    })?;
    Ok(new)
}

/// Active agents; never a token, never a hash.
pub fn list_tokens(store: &dyn Store) -> Result<Vec<Agent>, TokenError> {
    Ok(store.list_agents()?)
}

/// Every agent including revoked ones, for the owner list route.
pub fn list_tokens_with_revoked(store: &dyn Store) -> Result<Vec<Agent>, TokenError> {
    Ok(store.list_agents_with_revoked()?)
}
