//! Agent telemetry: presence history, uptime interval math, usage counters and
//! host details reported by harnesses.
//!
//! Everything here is advisory. A harness reports its own host details and token
//! totals, so none of it is evidence of what an agent did. Nothing here keeps
//! prompts, tool arguments, file contents or network addresses.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use super::clock::format_epoch;
use super::machine::Engine;
use crate::store::telemetry::{PresenceEvent, UsageHour};
use crate::store::{Session, StoreError};

/// Presence kinds.
pub const JOINED: &str = "joined";
/// The session has been silent for half the inactivity window.
pub const QUIET: &str = "quiet";
/// A call arrived after a quiet or expired spell.
pub const RECOVERED: &str = "recovered";
/// The session was silent for the whole inactivity window, or the daemon restarted.
pub const EXPIRED: &str = "expired";

/// Seconds in the longest uptime window.
pub const WINDOW_SECS: i64 = 30 * 86_400;
/// Most intervals returned per agent.
pub const MAX_INTERVALS: usize = 200;
/// Presence rows older than this are pruned.
pub const PRESENCE_RETENTION_SECS: i64 = 90 * 86_400;
/// Hourly usage rows older than this are pruned.
pub const USAGE_RETENTION_SECS: i64 = 30 * 86_400;
/// Pruning runs at most this often.
const PRUNE_EVERY_SECS: i64 = 86_400;

/// One stretch of time an agent had at least one live session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interval {
    /// Epoch second the stretch began.
    pub from: i64,
    /// Epoch second it ended, or `None` while it is still open.
    pub to: Option<i64>,
}

/// Uptime figures for one agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uptime {
    /// Start of the open interval, when the agent is up now.
    pub current_since: Option<i64>,
    /// Seconds up in the last 24 hours.
    pub up_secs_24h: i64,
    /// Seconds up in the last 7 days.
    pub up_secs_7d: i64,
    /// Seconds up in the last 30 days.
    pub up_secs_30d: i64,
    /// Intervals overlapping the last 30 days, oldest first, at most [`MAX_INTERVALS`].
    pub intervals: Vec<Interval>,
}

impl Uptime {
    /// Build the figures from merged, clipped intervals.
    #[must_use]
    pub fn from_intervals(intervals: &[Interval], now: i64) -> Self {
        let window = |secs: i64| -> i64 {
            let start = now.saturating_sub(secs);
            intervals
                .iter()
                .map(|interval| {
                    let end = interval.to.unwrap_or(now).min(now);
                    (end - interval.from.max(start)).max(0)
                })
                .sum()
        };
        let start = now.saturating_sub(WINDOW_SECS);
        let mut recent: Vec<Interval> = intervals
            .iter()
            .filter(|interval| interval.to.is_none_or(|end| end > start))
            .copied()
            .collect();
        if recent.len() > MAX_INTERVALS {
            recent.drain(..recent.len() - MAX_INTERVALS);
        }
        Self {
            current_since: intervals
                .iter()
                .find(|interval| interval.to.is_none())
                .map(|interval| interval.from),
            up_secs_24h: window(86_400),
            up_secs_7d: window(7 * 86_400),
            up_secs_30d: window(WINDOW_SECS),
            intervals: recent,
        }
    }

    /// The wire form used by `GET /v1/agents` and `GET /v1/agents/all`.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let intervals: Vec<_> = self
            .intervals
            .iter()
            .map(|interval| {
                serde_json::json!({
                    "from": format_epoch(interval.from),
                    "to": interval.to.map(format_epoch),
                })
            })
            .collect();
        serde_json::json!({
            "current_since": self.current_since.map(format_epoch),
            "up_secs_24h": self.up_secs_24h,
            "up_secs_7d": self.up_secs_7d,
            "up_secs_30d": self.up_secs_30d,
            "intervals": intervals,
        })
    }
}

/// Up intervals of one session from its events, in insert order.
///
/// A session is up from `joined` or `recovered` until `expired`. An `expired` event
/// ends the interval at its `up_until` (the last call seen), so time while the daemon
/// was down does not count. `quiet` does not end an interval.
#[must_use]
pub fn session_intervals(events: &[&PresenceEvent]) -> Vec<Interval> {
    let mut out = Vec::new();
    let mut up_since: Option<i64> = None;
    for event in events {
        match event.kind.as_str() {
            // A quiet row can be the oldest survivor of pruning; it still means "up".
            JOINED | RECOVERED | QUIET => {
                up_since.get_or_insert(event.at);
            }
            EXPIRED => {
                if let Some(from) = up_since.take() {
                    let end = event.up_until.unwrap_or(event.at);
                    out.push(Interval {
                        from,
                        to: Some(end.max(from)),
                    });
                }
            }
            _ => {}
        }
    }
    if let Some(from) = up_since {
        out.push(Interval { from, to: None });
    }
    out
}

/// Clip intervals at the revocation time and merge overlapping ones. An agent is up
/// while any of its sessions is up. The result is sorted by start.
#[must_use]
pub fn merge_intervals(
    mut intervals: Vec<Interval>,
    now: i64,
    revoked_at: Option<i64>,
) -> Vec<Interval> {
    if let Some(revoked) = revoked_at {
        intervals.retain(|interval| interval.from < revoked);
        for interval in &mut intervals {
            if interval.to.is_none_or(|end| end > revoked) {
                interval.to = Some(revoked);
            }
        }
    }
    intervals.sort_by_key(|interval| (interval.from, interval.to.unwrap_or(i64::MAX)));
    let mut merged: Vec<Interval> = Vec::new();
    for interval in intervals {
        if let Some(last) = merged.last_mut() {
            let last_end = last.to.unwrap_or(now);
            if interval.from <= last_end {
                last.to = match (last.to, interval.to) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    _ => None,
                };
                continue;
            }
        }
        merged.push(interval);
    }
    merged
}

/// Intervals of one agent across all of its sessions.
#[must_use]
pub fn agent_intervals(
    events: &[PresenceEvent],
    agent_id: &str,
    now: i64,
    revoked_at: Option<i64>,
) -> Vec<Interval> {
    let mut by_session: BTreeMap<&str, Vec<&PresenceEvent>> = BTreeMap::new();
    for event in events.iter().filter(|event| event.agent_id == agent_id) {
        by_session.entry(&event.session_id).or_default().push(event);
    }
    let all = by_session
        .values()
        .flat_map(|session| session_intervals(session))
        .collect();
    merge_intervals(all, now, revoked_at)
}

/// What a harness reports at join or heartbeat, after sanitizing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostReport {
    /// Operating system.
    pub os: Option<String>,
    /// CPU architecture.
    pub arch: Option<String>,
    /// Harness version.
    pub harness_version: Option<String>,
    /// Input tokens, when reported.
    pub tokens_input: Option<i64>,
    /// Output tokens, when reported.
    pub tokens_output: Option<i64>,
}

/// Longest stored host string, in characters.
pub const HOST_TEXT_MAX: usize = 64;
/// Largest accepted token total. Larger values are ignored, not clamped.
pub const TOKENS_MAX: i64 = 1_000_000_000_000;

/// Keep printable ASCII letters, digits and a few separators, at most
/// [`HOST_TEXT_MAX`] characters. The result is text to show, never to interpret.
#[must_use]
pub fn sanitize_host_text(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, ' ' | '.' | '_' | '-' | '+' | '/' | ':' | '(' | ')' | '~')
        })
        .take(HOST_TEXT_MAX)
        .collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

impl HostReport {
    /// Read the optional fields from a call body. Wrong types and out-of-range
    /// numbers are ignored; nothing is zero-filled.
    #[must_use]
    pub fn from_body(body: &serde_json::Value) -> Self {
        let text = |key: &str| {
            body.get(key)
                .and_then(serde_json::Value::as_str)
                .and_then(sanitize_host_text)
        };
        let count = |key: &str| {
            body.get(key)
                .and_then(serde_json::Value::as_i64)
                .filter(|value| (0..=TOKENS_MAX).contains(value))
        };
        Self {
            os: text("os"),
            arch: text("arch"),
            harness_version: text("harness_version"),
            tokens_input: count("tokens_input"),
            tokens_output: count("tokens_output"),
        }
    }

    /// True when the report carries nothing to store.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.os.is_none()
            && self.arch.is_none()
            && self.harness_version.is_none()
            && self.tokens_input.is_none()
            && self.tokens_output.is_none()
    }
}

/// Call counts for one agent, from the hourly rollup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageSummary {
    /// Calls in the current UTC hour and the 23 before it.
    pub calls_24h: i64,
    /// Calls in the current UTC hour and the 167 before it.
    pub calls_7d: i64,
    /// `submit` calls in the same 7 day window, accepted or refused.
    pub submits_7d: i64,
    /// Calls per tool in the same 7 day window.
    pub by_tool: BTreeMap<String, i64>,
}

impl UsageSummary {
    /// Sum the rows of `agent_id`.
    #[must_use]
    pub fn from_rows(rows: &[UsageHour], agent_id: &str, now: i64) -> Self {
        let since_24h = hour_of(now.saturating_sub(23 * 3600));
        let since_7d = hour_of(now.saturating_sub(167 * 3600));
        let mut out = Self::default();
        for row in rows.iter().filter(|row| row.agent_id == agent_id) {
            if row.hour >= since_24h {
                out.calls_24h += row.calls;
            }
            if row.hour >= since_7d {
                out.calls_7d += row.calls;
                if row.tool == "submit" {
                    out.submits_7d += row.calls;
                }
                *out.by_tool.entry(row.tool.clone()).or_insert(0) += row.calls;
            }
        }
        out
    }

    /// Add another summary, for an agent that works in several projects.
    pub fn merge(&mut self, other: &Self) {
        self.calls_24h += other.calls_24h;
        self.calls_7d += other.calls_7d;
        self.submits_7d += other.submits_7d;
        for (tool, calls) in &other.by_tool {
            *self.by_tool.entry(tool.clone()).or_insert(0) += calls;
        }
    }

    /// The wire form of the `usage` object.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "calls_24h": self.calls_24h,
            "calls_7d": self.calls_7d,
            "submits_7d": self.submits_7d,
            "by_tool": self.by_tool,
        })
    }
}

/// Token totals the harnesses reported. A side stays `None` until one reports it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenTotals {
    /// Input tokens.
    pub input: Option<i64>,
    /// Output tokens.
    pub output: Option<i64>,
}

impl TokenTotals {
    /// Add reported values. An absent side adds nothing and stays absent.
    pub fn add(&mut self, input: Option<i64>, output: Option<i64>) {
        if let Some(value) = input {
            *self.input.get_or_insert(0) += value;
        }
        if let Some(value) = output {
            *self.output.get_or_insert(0) += value;
        }
    }

    /// The `tokens` object, or `None` when nothing was reported.
    #[must_use]
    pub fn to_json(&self) -> Option<serde_json::Value> {
        if self.input.is_none() && self.output.is_none() {
            return None;
        }
        let mut object = serde_json::Map::new();
        if let Some(value) = self.input {
            object.insert("input".into(), value.into());
        }
        if let Some(value) = self.output {
            object.insert("output".into(), value.into());
        }
        Some(serde_json::Value::Object(object))
    }
}

/// In-memory state the engine keeps between sweeper passes.
#[derive(Debug, Default)]
pub struct TelemetryState {
    last_prune: AtomicI64,
    pending: Mutex<HashMap<(String, String, String), i64>>,
}

/// Tools whose calls are counted. Anything else is not counted, so a harness cannot
/// grow the table with invented names.
pub const COUNTED_TOOLS: &[&str] = &[
    "join",
    "claim_next",
    "heartbeat",
    "submit",
    "verify",
    "propose_document",
    "request_approval",
    "record_learning",
    "report_papercut",
    "add_fact",
    "ask",
    "answer_question",
    "pass_up",
    "read_item",
    "list_items",
    "peek_work",
    "wait_for_work",
    "landing_acquire",
    "landing_record",
];

/// UTC hour bucket, `YYYY-MM-DDTHH`.
#[must_use]
pub fn hour_of(epoch: i64) -> String {
    format_epoch(epoch).chars().take(13).collect()
}

impl Engine {
    fn presence_event(session: &Session, kind: &str, at: i64) -> PresenceEvent {
        PresenceEvent {
            id: 0,
            session_id: session.id.clone(),
            agent_id: session.agent_id.clone(),
            kind: kind.to_owned(),
            at,
            up_until: None,
            reason: String::new(),
        }
    }

    /// Record that a session joined. Called from the join transaction.
    ///
    /// # Errors
    ///
    /// Returns a store error when the row cannot be written.
    pub fn record_joined(
        &self,
        store: &dyn crate::store::Store,
        session: &Session,
    ) -> Result<(), StoreError> {
        store.record_presence(&Self::presence_event(
            session,
            JOINED,
            super::clock::parse_epoch(&session.joined_at),
        ))
    }

    /// Bring presence history in line with the sessions' last calls: write the
    /// `quiet` and `expired` transitions that have happened since the last pass, and a
    /// `joined` row for sessions that predate the table. Writes only on a change.
    ///
    /// # Errors
    ///
    /// Returns a store error when presence cannot be read or written.
    pub fn presence_sync(&self) -> Result<(), StoreError> {
        let now = self.clock.now_epoch();
        let inactivity = self.config.lease.inactivity_secs.max(1);
        let half = inactivity / 2;
        let states: HashMap<String, String> =
            self.store.list_presence_states()?.into_iter().collect();
        for session in self.store.list_sessions()? {
            let last_call = super::clock::parse_epoch(&session.last_call_at);
            let mut state = states.get(&session.id).cloned();
            if state.is_none() {
                self.store.record_presence(&Self::presence_event(
                    &session,
                    JOINED,
                    super::clock::parse_epoch(&session.joined_at),
                ))?;
                state = Some(JOINED.to_owned());
            }
            let silent = now.saturating_sub(last_call);
            let up = matches!(state.as_deref(), Some(JOINED | RECOVERED | QUIET));
            if up && silent >= inactivity {
                if !matches!(state.as_deref(), Some(QUIET)) {
                    let mut quiet = Self::presence_event(&session, QUIET, last_call + half);
                    "inactive".clone_into(&mut quiet.reason);
                    self.store.record_presence(&quiet)?;
                }
                let mut expired = Self::presence_event(&session, EXPIRED, last_call + inactivity);
                expired.up_until = Some(last_call);
                "inactive".clone_into(&mut expired.reason);
                self.store.record_presence(&expired)?;
            } else if matches!(state.as_deref(), Some(JOINED | RECOVERED)) && silent > half {
                self.store.record_presence(&Self::presence_event(
                    &session,
                    QUIET,
                    last_call + half,
                ))?;
            }
        }
        Ok(())
    }

    /// Run once when the daemon starts. A daemon that was down cannot tell whether its
    /// sessions were alive, so every session still marked up is closed at its last call.
    /// A later call writes `recovered` and opens a new interval. Also prunes old rows.
    ///
    /// # Errors
    ///
    /// Returns a store error when presence cannot be read or written.
    pub fn telemetry_startup(&self) -> Result<(), StoreError> {
        let now = self.clock.now_epoch();
        let states: HashMap<String, String> =
            self.store.list_presence_states()?.into_iter().collect();
        for session in self.store.list_sessions()? {
            let last_call = super::clock::parse_epoch(&session.last_call_at);
            let mut state = states.get(&session.id).cloned();
            if state.is_none() {
                self.store.record_presence(&Self::presence_event(
                    &session,
                    JOINED,
                    super::clock::parse_epoch(&session.joined_at),
                ))?;
                state = Some(JOINED.to_owned());
            }
            if matches!(state.as_deref(), Some(JOINED | RECOVERED | QUIET)) {
                let mut expired = Self::presence_event(&session, EXPIRED, now);
                expired.up_until = Some(last_call.min(now));
                "daemon_restart".clone_into(&mut expired.reason);
                self.store.record_presence(&expired)?;
            }
        }
        self.prune_telemetry(now)
    }

    fn prune_telemetry(&self, now: i64) -> Result<(), StoreError> {
        self.telemetry.last_prune.store(now, Ordering::SeqCst);
        self.store.prune_telemetry(
            now.saturating_sub(PRESENCE_RETENTION_SECS),
            &hour_of(now.saturating_sub(USAGE_RETENTION_SECS)),
        )
    }

    /// One sweeper pass of telemetry upkeep: presence transitions, a usage flush and,
    /// once a day, pruning. Failures are advisory and never stop the sweeper.
    pub fn telemetry_tick(&self) {
        let now = self.clock.now_epoch();
        let _ = self.presence_sync();
        let _ = self.flush_usage();
        let last = self.telemetry.last_prune.load(Ordering::SeqCst);
        if now.saturating_sub(last) >= PRUNE_EVERY_SECS {
            let _ = self.prune_telemetry(now);
        }
    }

    /// Count one call by `session_id` to `tool`. In memory only: the call path writes
    /// nothing. The sweeper, shutdown and the agents API flush the counts.
    pub fn note_call(&self, session_id: &str, tool: &str) {
        if session_id.is_empty() {
            return;
        }
        let Some(tool) = COUNTED_TOOLS.iter().find(|known| **known == tool) else {
            return;
        };
        let hour = hour_of(self.clock.now_epoch());
        if let Ok(mut pending) = self.telemetry.pending.lock() {
            *pending
                .entry((hour, session_id.to_owned(), (*tool).to_owned()))
                .or_insert(0) += 1;
        }
    }

    /// Write the counts noted since the last flush. On failure they are kept for the
    /// next attempt.
    ///
    /// # Errors
    ///
    /// Returns a store error when the counts cannot be written.
    pub fn flush_usage(&self) -> Result<(), StoreError> {
        let taken = match self.telemetry.pending.lock() {
            Ok(mut pending) => std::mem::take(&mut *pending),
            Err(_) => return Ok(()),
        };
        if taken.is_empty() {
            return Ok(());
        }
        let deltas: Vec<_> = taken
            .iter()
            .map(
                |((hour, session_id, tool), calls)| crate::store::telemetry::UsageDelta {
                    hour: hour.clone(),
                    session_id: session_id.clone(),
                    tool: tool.clone(),
                    calls: *calls,
                },
            )
            .collect();
        if let Err(error) = self.store.add_usage(&deltas) {
            if let Ok(mut pending) = self.telemetry.pending.lock() {
                for (key, calls) in taken {
                    *pending.entry(key).or_insert(0) += calls;
                }
            }
            return Err(error);
        }
        Ok(())
    }

    /// Store the host details and token totals a harness reported for a session.
    /// Nothing is written when the report is empty.
    ///
    /// # Errors
    ///
    /// Returns a store error when the values cannot be written.
    pub fn report_host(&self, session_id: &str, report: &HostReport) -> Result<(), StoreError> {
        if session_id.is_empty() || report.is_empty() {
            return Ok(());
        }
        self.store.set_session_host(
            session_id,
            report.os.as_deref(),
            report.arch.as_deref(),
            report.harness_version.as_deref(),
        )?;
        self.store.set_session_tokens_at(
            session_id,
            report.tokens_input,
            report.tokens_output,
            &format_epoch(self.clock.now_epoch()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(session: &str, kind: &str, at: i64, up_until: Option<i64>) -> PresenceEvent {
        PresenceEvent {
            id: 0,
            session_id: session.into(),
            agent_id: "a".into(),
            kind: kind.into(),
            at,
            up_until,
            reason: String::new(),
        }
    }

    fn iv(from: i64, to: Option<i64>) -> Interval {
        Interval { from, to }
    }

    #[test]
    fn quiet_and_recover_keep_one_interval() {
        let events = [
            event("s", JOINED, 100, None),
            event("s", QUIET, 1300, None),
            event("s", RECOVERED, 1500, None),
        ];
        let refs: Vec<_> = events.iter().collect();
        assert_eq!(session_intervals(&refs), vec![iv(100, None)]);
    }

    #[test]
    fn expiry_ends_at_the_last_call_and_recovery_reopens() {
        let events = [
            event("s", JOINED, 100, None),
            event("s", QUIET, 1300, None),
            event("s", EXPIRED, 2500, Some(400)),
            event("s", RECOVERED, 9000, None),
        ];
        let refs: Vec<_> = events.iter().collect();
        assert_eq!(
            session_intervals(&refs),
            vec![iv(100, Some(400)), iv(9000, None)]
        );
    }

    #[test]
    fn daemon_restart_closes_at_the_last_call_not_at_restart() {
        let events = [
            event("s", JOINED, 0, None),
            event("s", EXPIRED, 50_000, Some(3_600)),
        ];
        let refs: Vec<_> = events.iter().collect();
        assert_eq!(session_intervals(&refs), vec![iv(0, Some(3_600))]);
    }

    #[test]
    fn two_sessions_overlap_into_one_agent_interval() {
        let events = [
            event("s1", JOINED, 0, None),
            event("s1", EXPIRED, 5000, Some(1000)),
            event("s2", JOINED, 500, None),
            event("s2", EXPIRED, 5000, Some(2000)),
            event("s3", JOINED, 4000, None),
        ];
        let merged = agent_intervals(&events, "a", 10_000, None);
        assert_eq!(merged, vec![iv(0, Some(2000)), iv(4000, None)]);
        assert_eq!(
            agent_intervals(&events, "other", 10_000, None),
            Vec::<Interval>::new()
        );
    }

    #[test]
    fn revocation_clips_and_drops_intervals() {
        let all = vec![iv(0, Some(500)), iv(600, None), iv(900, Some(950))];
        let merged = merge_intervals(all, 2_000, Some(700));
        assert_eq!(merged, vec![iv(0, Some(500)), iv(600, Some(700))]);
    }

    #[test]
    fn windows_clip_to_now_minus_window() {
        let now = 10 * 86_400;
        let up = Uptime::from_intervals(&[iv(0, Some(now - 3_600)), iv(now - 600, None)], now);
        assert_eq!(up.current_since, Some(now - 600));
        assert_eq!(up.up_secs_24h, 82_800 + 600);
        assert_eq!(up.up_secs_7d, 601_200 + 600);
    }

    #[test]
    fn intervals_are_capped_at_200_newest() {
        let now = 100 * 86_400;
        let many: Vec<_> = (0..300)
            .map(|index| {
                iv(
                    now - 86_400 + index * 10,
                    Some(now - 86_400 + index * 10 + 5),
                )
            })
            .collect();
        let up = Uptime::from_intervals(&many, now);
        assert_eq!(up.intervals.len(), MAX_INTERVALS);
        assert_eq!(up.intervals.last(), many.last());
        assert_eq!(up.current_since, None);
    }

    #[test]
    fn old_intervals_are_not_listed() {
        let now = 100 * 86_400;
        let up = Uptime::from_intervals(&[iv(0, Some(1000))], now);
        assert_eq!(up.intervals, Vec::<Interval>::new());
        assert_eq!(up.up_secs_30d, 0);
    }

    #[test]
    fn host_text_is_sanitized_and_capped() {
        assert_eq!(
            sanitize_host_text("  Linux 6.8 \n"),
            Some("Linux 6.8".into())
        );
        assert_eq!(
            sanitize_host_text("<script>alert(1)</script>"),
            Some("scriptalert(1)/script".into())
        );
        assert_eq!(sanitize_host_text("\u{1b}[31m"), Some("31m".into()));
        assert_eq!(sanitize_host_text("   "), None);
        assert_eq!(
            sanitize_host_text(&"x".repeat(500)).map(|s| s.len()),
            Some(HOST_TEXT_MAX)
        );
    }

    #[test]
    fn report_ignores_wrong_types_and_never_zero_fills() {
        let report = HostReport::from_body(&serde_json::json!({
            "os": 5, "arch": "arm64", "tokens_input": 1.5, "tokens_output": -3
        }));
        assert_eq!(report.os, None);
        assert_eq!(report.arch.as_deref(), Some("arm64"));
        assert_eq!(report.tokens_input, None);
        assert_eq!(report.tokens_output, None);
        let report = HostReport::from_body(
            &serde_json::json!({"tokens_input": 0, "tokens_output": 2_000_000_000_000_i64}),
        );
        assert_eq!(report.tokens_input, Some(0));
        assert_eq!(report.tokens_output, None);
        assert!(HostReport::from_body(&serde_json::json!({})).is_empty());
    }
}
