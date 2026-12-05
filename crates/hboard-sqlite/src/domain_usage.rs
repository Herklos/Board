//! Daily session counters used by the domain usage projection.

use hboard_core::store::{telemetry::DomainUsageDay, StoreError};
use rusqlite::{params, Connection};

use crate::sql_err;

pub(crate) const MIGRATION: &str = "
CREATE TABLE session_usage_daily (
    day TEXT NOT NULL,
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    calls INTEGER NOT NULL DEFAULT 0,
    tokens_input INTEGER NOT NULL DEFAULT 0,
    tokens_output INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, session_id)
);
INSERT INTO session_usage_daily
SELECT substr(joined_at, 1, 10), id, calls, coalesce(tokens_input, 0), coalesce(tokens_output, 0)
FROM sessions WHERE calls <> 0 OR tokens_input IS NOT NULL OR tokens_output IS NOT NULL;";

pub(crate) fn add_calls(
    c: &Connection,
    hour: &str,
    session_id: &str,
    calls: i64,
) -> Result<(), StoreError> {
    c.execute(
        "INSERT INTO session_usage_daily(day, session_id, calls) VALUES (substr(?1, 1, 10), ?2, ?3)
         ON CONFLICT(day, session_id) DO UPDATE SET calls = calls + excluded.calls",
        params![hour, session_id, calls],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn report_tokens(
    c: &Connection,
    at: Option<&str>,
    session_id: &str,
    input: Option<i64>,
    output: Option<i64>,
) -> Result<(), StoreError> {
    if input.is_none() && output.is_none() {
        return Ok(());
    }
    c.execute(
        "INSERT INTO session_usage_daily(day, session_id, tokens_input, tokens_output)
         SELECT substr(coalesce(?1, last_call_at), 1, 10), id,
            coalesce(?3 - coalesce(tokens_input, 0), 0),
            coalesce(?4 - coalesce(tokens_output, 0), 0)
         FROM sessions WHERE id = ?2
         ON CONFLICT(day, session_id) DO UPDATE SET
            tokens_input = tokens_input + excluded.tokens_input,
            tokens_output = tokens_output + excluded.tokens_output",
        params![at, session_id, input, output],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn read(
    c: &Connection,
    project: &str,
    domain: &str,
    default_domain: &str,
    since: &str,
) -> Result<Vec<DomainUsageDay>, StoreError> {
    let mut statement = c
        .prepare(
            "SELECT u.day, s.role, sum(u.calls), sum(u.tokens_input), sum(u.tokens_output)
         FROM session_usage_daily u JOIN sessions s ON s.id = u.session_id
         WHERE u.day >= ?4 AND (
            EXISTS (SELECT 1 FROM session_domains d
                    WHERE d.session_id = s.id AND d.project = ?1 AND d.domain = ?2)
            OR (?2 = ?3 AND NOT EXISTS
                (SELECT 1 FROM session_domains d WHERE d.session_id = s.id))
         ) GROUP BY u.day, s.role ORDER BY u.day, s.role",
        )
        .map_err(sql_err)?;
    let rows = statement
        .query_map(params![project, domain, default_domain, since], |row| {
            Ok(DomainUsageDay {
                day: row.get(0)?,
                role: row.get(1)?,
                calls: row.get(2)?,
                tokens_input: row.get(3)?,
                tokens_output: row.get(4)?,
            })
        })
        .map_err(sql_err)?;
    rows.collect::<Result<_, _>>().map_err(sql_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_preserves_legacy_totals_and_token_corrections() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, joined_at TEXT, last_call_at TEXT, calls INTEGER,
             tokens_input INTEGER, tokens_output INTEGER, role TEXT);
             CREATE TABLE session_domains (project TEXT, session_id TEXT, domain TEXT);
             INSERT INTO sessions VALUES ('legacy', '2026-12-01T11:00:00Z', '2026-12-02T12:00:00Z', 5, 10, NULL, 'executor');",
        )
        .unwrap();
        c.execute_batch(MIGRATION).unwrap();
        crate::telemetry::set_session_tokens(
            &c,
            "legacy",
            Some(8),
            Some(4),
            Some("2026-12-02T11:00:00Z"),
        )
        .unwrap();
        crate::telemetry::set_session_tokens(&c, "legacy", Some(8), None, None).unwrap();
        let rows: Vec<_> = read(&c, "fixture", "code", "code", "2026-12-01")
            .unwrap()
            .into_iter()
            .map(|row| (row.calls, row.tokens_input, row.tokens_output))
            .collect();
        assert_eq!(rows, [(5, 10, 0), (0, -2, 4)]);
        assert_eq!(
            read(&c, "fixture", "product", "code", "2026-12-01").unwrap(),
            []
        );
    }
}
