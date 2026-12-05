//! Row types for agent telemetry: presence history, usage counters, host details.
//!
//! Nothing here holds prompts, tool arguments, file contents or network addresses.

/// One session lifecycle event. Rows are append-only and pruned after 90 days.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresenceEvent {
    /// Insert order. Zero before the row is stored.
    pub id: i64,
    /// Session the event belongs to.
    pub session_id: String,
    /// Agent the session was opened with.
    pub agent_id: String,
    /// `joined`, `quiet`, `recovered` or `expired`.
    pub kind: String,
    /// Epoch seconds at which the transition happened.
    pub at: i64,
    /// For `expired`: the last epoch second the session was known to be alive.
    /// The up interval ends here, not at `at`.
    pub up_until: Option<i64>,
    /// Why the event was written, for example `inactive` or `daemon_restart`.
    pub reason: String,
}

/// A batch increment of engine calls, attributed to the UTC hour it happened in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageDelta {
    /// UTC hour, `YYYY-MM-DDTHH`.
    pub hour: String,
    /// Session that made the calls.
    pub session_id: String,
    /// Tool name from the fixed tool list.
    pub tool: String,
    /// Calls added.
    pub calls: i64,
}

/// One row of the per-agent usage rollup. Hour buckets sum to days and to rolling windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageHour {
    /// UTC hour, `YYYY-MM-DDTHH`.
    pub hour: String,
    /// Agent the calls are attributed to.
    pub agent_id: String,
    /// Tool name.
    pub tool: String,
    /// Calls in that hour.
    pub calls: i64,
}

/// A UTC day's session usage, summed for one role in one domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DomainUsageDay {
    /// UTC date, `YYYY-MM-DD`.
    pub day: String,
    /// Role reported when joining.
    pub role: String,
    /// Calls in this day.
    pub calls: i64,
    /// Change in reported input tokens.
    pub tokens_input: i64,
    /// Change in reported output tokens.
    pub tokens_output: i64,
}

/// Host details and harness-reported counters for one session. Absent values stay `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionTelemetry {
    /// Session the values belong to.
    pub session_id: String,
    /// Operating system reported at join.
    pub os: Option<String>,
    /// CPU architecture reported at join.
    pub arch: Option<String>,
    /// Harness version reported at join.
    pub harness_version: Option<String>,
    /// Engine calls counted for this session.
    pub calls: i64,
    /// Input tokens the harness reported, when it did.
    pub tokens_input: Option<i64>,
    /// Output tokens the harness reported, when it did.
    pub tokens_output: Option<i64>,
}
