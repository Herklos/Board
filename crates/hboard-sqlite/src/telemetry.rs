//! Agent telemetry tables: presence history, usage counters and host details.
//!
//! Advisory data only. Nothing here stores prompts, tool arguments, file
//! contents or network addresses.

use hboard_core::{
    engine::clock::parse_epoch,
    store::{
        telemetry::{PresenceEvent, SessionTelemetry, UsageDelta, UsageHour},
        StoreError,
    },
};
use rusqlite::{params, Connection, OptionalExtension};

use crate::sql_err;

/// Migration 14: session lifecycle events.
pub(crate) const PRESENCE_MIGRATION: &str = "CREATE TABLE session_presence (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    at INTEGER NOT NULL,
    up_until INTEGER,
    reason TEXT NOT NULL DEFAULT ''
);
CREATE INDEX session_presence_session ON session_presence(session_id, id);
CREATE INDEX session_presence_at ON session_presence(at);";

pub(crate) fn record_presence(c: &Connection, event: &PresenceEvent) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO session_presence (session_id, agent_id, kind, at, up_until, reason)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            event.session_id,
            event.agent_id,
            event.kind,
            event.at,
            event.up_until,
            event.reason
        ],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn list_presence_states(c: &Connection) -> Result<Vec<(String, String)>, StoreError> {
    let mut statement = c
        .prepare(
            "SELECT session_id, kind FROM session_presence
             WHERE id IN (SELECT MAX(id) FROM session_presence GROUP BY session_id)",
        )
        .map_err(sql_err)?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(sql_err)?;
    rows.collect::<Result<_, _>>().map_err(sql_err)
}

pub(crate) fn list_presence(c: &Connection) -> Result<Vec<PresenceEvent>, StoreError> {
    let mut statement = c
        .prepare(
            "SELECT id, session_id, agent_id, kind, at, up_until, reason
             FROM session_presence ORDER BY id",
        )
        .map_err(sql_err)?;
    let rows = statement
        .query_map([], |row| {
            Ok(PresenceEvent {
                id: row.get(0)?,
                session_id: row.get(1)?,
                agent_id: row.get(2)?,
                kind: row.get(3)?,
                at: row.get(4)?,
                up_until: row.get(5)?,
                reason: row.get(6)?,
            })
        })
        .map_err(sql_err)?;
    rows.collect::<Result<_, _>>().map_err(sql_err)
}

/// A call after a quiet or expired spell starts a new up interval. Runs inside the
/// transaction that already stamps `last_call_at`: one indexed read, and a write
/// only on a state change.
pub(crate) fn presence_on_activity(
    c: &Connection,
    session_id: &str,
    at: &str,
) -> Result<(), StoreError> {
    let last: Option<String> = c
        .query_row(
            "SELECT kind FROM session_presence WHERE session_id=?1 ORDER BY id DESC LIMIT 1",
            params![session_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(sql_err)?;
    if !matches!(last.as_deref(), Some("quiet" | "expired")) {
        return Ok(());
    }
    let agent: Option<String> = c
        .query_row(
            "SELECT agent_id FROM sessions WHERE id=?1",
            params![session_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(sql_err)?;
    let Some(agent_id) = agent else {
        return Ok(());
    };
    record_presence(
        c,
        &PresenceEvent {
            id: 0,
            session_id: session_id.to_owned(),
            agent_id,
            kind: "recovered".into(),
            at: parse_epoch(at),
            up_until: None,
            reason: String::new(),
        },
    )
}

pub(crate) fn prune_telemetry(
    c: &Connection,
    presence_before: i64,
    usage_before_hour: &str,
) -> Result<(), StoreError> {
    // The newest row of a session stays so a long-lived session keeps its state.
    c.execute(
        "DELETE FROM session_presence WHERE at < ?1
         AND id NOT IN (SELECT MAX(id) FROM session_presence GROUP BY session_id)",
        params![presence_before],
    )
    .map_err(sql_err)?;
    c.execute(
        "DELETE FROM usage_hourly WHERE hour < ?1",
        params![usage_before_hour],
    )
    .map_err(sql_err)?;
    c.execute(
        "DELETE FROM session_usage_daily WHERE day < substr(?1, 1, 10)",
        params![usage_before_hour],
    )
    .map_err(sql_err)?;
    Ok(())
}

/// Migration 15: call counters and reported token totals.
pub(crate) const USAGE_MIGRATION: &str =
    "ALTER TABLE sessions ADD COLUMN calls INTEGER NOT NULL DEFAULT 0;
ALTER TABLE sessions ADD COLUMN tokens_input INTEGER;
ALTER TABLE sessions ADD COLUMN tokens_output INTEGER;
CREATE TABLE usage_hourly (
    hour TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    tool TEXT NOT NULL,
    calls INTEGER NOT NULL,
    PRIMARY KEY (hour, agent_id, tool)
);";

pub(crate) fn add_usage(c: &Connection, deltas: &[UsageDelta]) -> Result<(), StoreError> {
    if deltas.is_empty() {
        return Ok(());
    }
    // A savepoint works both on a bare connection and inside the engine's transaction.
    c.execute_batch("SAVEPOINT add_usage").map_err(sql_err)?;
    let result = deltas.iter().try_for_each(|delta| add_one(c, delta));
    match result {
        Ok(()) => c.execute_batch("RELEASE add_usage").map_err(sql_err),
        Err(error) => {
            let _ = c.execute_batch("ROLLBACK TO add_usage; RELEASE add_usage");
            Err(error)
        }
    }
}

fn add_one(c: &Connection, delta: &UsageDelta) -> Result<(), StoreError> {
    let agent: Option<String> = c
        .query_row(
            "SELECT agent_id FROM sessions WHERE id=?1",
            params![delta.session_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(sql_err)?;
    let Some(agent_id) = agent else {
        return Ok(());
    };
    c.execute(
        "UPDATE sessions SET calls = calls + ?2 WHERE id=?1",
        params![delta.session_id, delta.calls],
    )
    .map_err(sql_err)?;
    c.execute(
        "INSERT INTO usage_hourly (hour, agent_id, tool, calls) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(hour, agent_id, tool) DO UPDATE SET calls = calls + excluded.calls",
        params![delta.hour, agent_id, delta.tool, delta.calls],
    )
    .map_err(sql_err)?;
    crate::domain_usage::add_calls(c, &delta.hour, &delta.session_id, delta.calls)
}

pub(crate) fn list_usage_hours(
    c: &Connection,
    since_hour: &str,
) -> Result<Vec<UsageHour>, StoreError> {
    let mut statement = c
        .prepare("SELECT hour, agent_id, tool, calls FROM usage_hourly WHERE hour >= ?1")
        .map_err(sql_err)?;
    let rows = statement
        .query_map(params![since_hour], |row| {
            Ok(UsageHour {
                hour: row.get(0)?,
                agent_id: row.get(1)?,
                tool: row.get(2)?,
                calls: row.get(3)?,
            })
        })
        .map_err(sql_err)?;
    rows.collect::<Result<_, _>>().map_err(sql_err)
}

pub(crate) fn list_session_telemetry(c: &Connection) -> Result<Vec<SessionTelemetry>, StoreError> {
    let mut statement = c
        .prepare(
            "SELECT id, calls, tokens_input, tokens_output, os, arch, harness_version FROM sessions",
        )
        .map_err(sql_err)?;
    let rows = statement
        .query_map([], |row| {
            Ok(SessionTelemetry {
                session_id: row.get(0)?,
                calls: row.get(1)?,
                tokens_input: row.get(2)?,
                tokens_output: row.get(3)?,
                os: row.get(4)?,
                arch: row.get(5)?,
                harness_version: row.get(6)?,
            })
        })
        .map_err(sql_err)?;
    rows.collect::<Result<_, _>>().map_err(sql_err)
}

pub(crate) fn set_session_tokens(
    c: &Connection,
    session_id: &str,
    input: Option<i64>,
    output: Option<i64>,
    at: Option<&str>,
) -> Result<(), StoreError> {
    if input.is_none() && output.is_none() {
        return Ok(());
    }
    c.execute_batch("SAVEPOINT report_tokens")
        .map_err(sql_err)?;
    let result =
        crate::domain_usage::report_tokens(c, at, session_id, input, output).and_then(|()| {
            c.execute(
                "UPDATE sessions SET tokens_input = COALESCE(?2, tokens_input),
         tokens_output = COALESCE(?3, tokens_output) WHERE id=?1",
                params![session_id, input, output],
            )
            .map_err(sql_err)
        });
    match result {
        Ok(_) => c.execute_batch("RELEASE report_tokens").map_err(sql_err),
        Err(error) => {
            let _ = c.execute_batch("ROLLBACK TO report_tokens; RELEASE report_tokens");
            Err(error)
        }
    }
}

/// Migration 16: host details a harness reports at join. No network addresses.
pub(crate) const HOST_MIGRATION: &str = "ALTER TABLE sessions ADD COLUMN os TEXT;
ALTER TABLE sessions ADD COLUMN arch TEXT;
ALTER TABLE sessions ADD COLUMN harness_version TEXT;";

pub(crate) fn set_session_host(
    c: &Connection,
    session_id: &str,
    os: Option<&str>,
    arch: Option<&str>,
    harness_version: Option<&str>,
) -> Result<(), StoreError> {
    c.execute(
        "UPDATE sessions SET os = COALESCE(?2, os), arch = COALESCE(?3, arch),
         harness_version = COALESCE(?4, harness_version) WHERE id=?1",
        params![session_id, os, arch, harness_version],
    )
    .map_err(sql_err)?;
    Ok(())
}
