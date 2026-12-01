//! S5: device sessions and pairing codes. A separate store from the project
//! `Store`: `~/.hboard/devices.db` holds device tokens and pair codes, both
//! only as SHA-256 hashes. The trait lives here; the SQLite implementation
//! lives in hboard-sqlite (rusqlite stays in one crate).

use super::StoreError;
use serde::{Deserialize, Serialize};

/// A paired device. `token_hash` is the only credential material stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    /// Primary key of the paired device.
    pub id: String,
    /// Human name chosen when the device was paired.
    pub label: String,
    /// SHA-256 of the device token. The raw token is never stored.
    pub token_hash: String,
    /// When the device was paired, RFC 3339 UTC from the daemon clock.
    pub created_at: String,
    /// Last activity (daemon clock, epoch seconds as text); written at most
    /// once per 60 s per device.
    pub last_seen: Option<String>,
    /// Set when revoked; a revoked device is refused on its next call.
    pub revoked_at: Option<String>,
}

/// A pairing code row. Only `code_hash` is stored, never the code itself.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairCode {
    /// SHA-256 of the pairing code. The code itself is not stored.
    pub code_hash: String,
    /// Human name for the device this code will pair.
    pub label: String,
    /// When the code was minted, RFC 3339 UTC from the daemon clock.
    pub created_at: String,
    /// When the code stops being usable, RFC 3339 UTC. Compared as text to `now`.
    pub expires_at: String,
    /// Daemon time when the code was consumed. None while it is still unused.
    pub used_at: Option<String>,
}

/// The device store: one database file, its own schema version, no project
/// data. Backup, restore and export leave it out (it is not a project db).
pub trait DeviceStore: Send + Sync {
    /// Schema version of the file (1 today).
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read the schema version.
    fn schema_version(&self) -> Result<i64, StoreError>;

    // Devices
    /// Insert a paired device row.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_device(&self, d: &Device) -> Result<(), StoreError>;
    /// The active device for this token hash (revoked rows do not match).
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read. No active
    /// row is `Ok(None)`, not an error.
    fn get_device_by_token_hash(&self, hash: &str) -> Result<Option<Device>, StoreError>;
    /// All devices including revoked ones, for the owner list route.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot list devices.
    fn list_devices(&self) -> Result<Vec<Device>, StoreError>;
    /// Soft-revoke at time `at`; returns false when no active row matched.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the revoke.
    fn revoke_device(&self, id: &str, at: &str) -> Result<bool, StoreError>;
    /// Record activity at time `at`.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write `last_seen`.
    fn touch_device(&self, id: &str, at: &str) -> Result<(), StoreError>;

    // Pairing codes
    /// Insert a pairing-code row. Only the hash is stored.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot write the row.
    fn create_pair_code(&self, c: &PairCode) -> Result<(), StoreError>;
    /// Is this code hash valid and unused right now (for the GET /pair page,
    /// which must not consume the code)?
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read the code.
    fn pair_code_usable(&self, code_hash: &str, now: &str) -> Result<bool, StoreError>;
    /// Consume the code atomically: one UPDATE ... WHERE `used_at` IS NULL AND
    /// `expires_at` > now; true only when exactly one row changed.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot apply the update.
    fn consume_pair_code(&self, code_hash: &str, now: &str) -> Result<bool, StoreError>;
    /// The label of a code (for the confirmation page), if usable.
    ///
    /// # Errors
    ///
    /// Returns `StoreError::Backend` when the adapter cannot read the label.
    /// An unusable or missing code is `Ok(None)`.
    fn pair_code_label(&self, code_hash: &str, now: &str) -> Result<Option<String>, StoreError>;
}
