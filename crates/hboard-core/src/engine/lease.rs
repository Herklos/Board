//! Lease durations and inactivity limits (configurable via daemon.yaml).

/// Lease / sweeper configuration.
#[derive(Debug, Clone)]
pub struct LeaseConfig {
    /// Build lease seconds (default 2 hours).
    pub lease_build_secs: i64,
    /// Review lease seconds (default 30 minutes).
    pub lease_review_secs: i64,
    /// Inactivity limit seconds (default 40 minutes).
    pub inactivity_secs: i64,
    /// Per-harness cap on simultaneously leased steps (default 2).
    pub max_leased_per_harness: i64,
    /// Approval reminder hours (default 24).
    pub approval_reminder_hours: i64,
}

impl Default for LeaseConfig {
    fn default() -> Self {
        LeaseConfig {
            lease_build_secs: 2 * 3600,
            lease_review_secs: 30 * 60,
            inactivity_secs: 40 * 60,
            max_leased_per_harness: 2,
            approval_reminder_hours: 24,
        }
    }
}
