//! Agent telemetry tables: presence history, usage counters and host details.
//!
//! Advisory data only. Nothing here stores prompts, tool arguments, file
//! contents or network addresses.

use hboard_core::{
    engine::clock::parse_epoch,
    store::{telemetry::PresenceEvent, StoreError},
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
    usage_before_day: &str,
) -> Result<(), StoreError> {
    // The newest row of a session stays so a long-lived session keeps its state.
    c.execute(
        "DELETE FROM session_presence WHERE at < ?1
         AND id NOT IN (SELECT MAX(id) FROM session_presence GROUP BY session_id)",
        params![presence_before],
    )
    .map_err(sql_err)?;
    let _ = usage_before_day;
    Ok(())
}
