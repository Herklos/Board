//! Record domain memberships and the one-time assignment of legacy rows.

use crate::{sql_err, SqliteStore};
use hboard_core::{config::domains::DEFAULT_DOMAIN, store::StoreError};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

pub(crate) const MIGRATION: &str = "
    CREATE UNIQUE INDEX records_project_id ON records(project, id);
    CREATE TABLE record_domains (
        project TEXT NOT NULL,
        record_id TEXT NOT NULL,
        domain TEXT NOT NULL CHECK (domain <> ''),
        PRIMARY KEY(project, record_id, domain),
        FOREIGN KEY(project, record_id) REFERENCES records(project, id) ON UPDATE CASCADE ON DELETE CASCADE
    );
    CREATE INDEX record_domains_project_domain ON record_domains(project, domain);
    CREATE TABLE legacy_record_domains (
        record_id TEXT PRIMARY KEY REFERENCES records(id) ON DELETE CASCADE
    );
    INSERT INTO record_domains SELECT project, id, 'default' FROM records;
    INSERT INTO legacy_record_domains SELECT id FROM records;
    CREATE TRIGGER record_domains_on_create
    AFTER INSERT ON records BEGIN
        INSERT INTO record_domains VALUES (NEW.project, NEW.id, 'default');
    END;
    CREATE TRIGGER record_domains_keep_one
    BEFORE DELETE ON record_domains
    WHEN EXISTS (SELECT 1 FROM records WHERE id = OLD.record_id)
         AND NOT EXISTS (
             SELECT 1 FROM record_domains
             WHERE project = OLD.project AND record_id = OLD.record_id AND domain <> OLD.domain
         )
    BEGIN
        SELECT RAISE(ABORT, 'last_domain');
    END;
";

pub(crate) const SCOPE_MIGRATION: &str = "
    CREATE TABLE agent_domains (
        project TEXT NOT NULL,
        agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
        domain TEXT NOT NULL CHECK (domain <> ''),
        PRIMARY KEY(project, agent_id, domain)
    );
    CREATE TABLE session_domains (
        project TEXT NOT NULL,
        session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        domain TEXT NOT NULL CHECK (domain <> ''),
        PRIMARY KEY(project, session_id, domain)
    );
    CREATE INDEX agent_domains_by_agent ON agent_domains(agent_id, domain);
    CREATE INDEX session_domains_by_session ON session_domains(session_id, domain);
    CREATE TRIGGER agent_domains_on_create
    AFTER INSERT ON agents BEGIN
        INSERT INTO agent_domains VALUES (NEW.project, NEW.id, 'default');
    END;
";

fn read_scope(conn: &Connection, sql: &str, id: &str) -> Result<Vec<String>, StoreError> {
    let mut statement = conn.prepare(sql).map_err(sql_err)?;
    let rows = statement
        .query_map([id], |row| row.get(0))
        .map_err(sql_err)?;
    rows.collect::<Result<_, _>>().map_err(sql_err)
}

pub(crate) fn agent_domains(conn: &Connection, id: &str) -> Result<Vec<String>, StoreError> {
    read_scope(
        conn,
        "SELECT domain FROM agent_domains WHERE agent_id = ?1 ORDER BY domain",
        id,
    )
}

pub(crate) fn session_domains(conn: &Connection, id: &str) -> Result<Vec<String>, StoreError> {
    read_scope(
        conn,
        "SELECT domain FROM session_domains WHERE session_id = ?1 ORDER BY domain",
        id,
    )
}

fn scope_json(scope: &[String]) -> Result<String, StoreError> {
    if scope.is_empty() {
        return Err(StoreError::Conflict("last_domain".into()));
    }
    Ok(serde_json::to_string(scope)?)
}

pub(crate) fn set_agent_domains(
    conn: &Connection,
    id: &str,
    scope: &[String],
) -> Result<(), StoreError> {
    let scope = scope_json(scope)?;
    conn.execute(
        "INSERT INTO agent_domains
         SELECT agents.project, agents.id, value FROM agents, json_each(?2)
         WHERE agents.id = ?1 ON CONFLICT DO NOTHING",
        params![id, scope],
    )
    .map_err(sql_err)?;
    conn.execute(
        "DELETE FROM agent_domains WHERE agent_id = ?1
         AND domain NOT IN (SELECT value FROM json_each(?2))",
        params![id, scope],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn set_session_domains(
    conn: &Connection,
    project: &str,
    id: &str,
    scope: &[String],
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO session_domains SELECT ?1, ?2, value FROM json_each(?3)",
        params![project, id, scope_json(scope)?],
    )
    .map_err(sql_err)?;
    Ok(())
}

pub(crate) fn replace_memberships(
    conn: &Connection,
    project: &str,
    id: &str,
    domains: &[String],
) -> Result<(), StoreError> {
    if domains.is_empty() {
        return Err(StoreError::Conflict("last_domain".into()));
    }
    let members = serde_json::to_string(domains).map_err(StoreError::Json)?;
    conn.execute(
        "INSERT INTO record_domains (project, record_id, domain)
         SELECT ?1, ?2, value FROM json_each(?3) WHERE true ON CONFLICT DO NOTHING",
        params![project, id, members],
    )
    .map_err(sql_err)?;
    conn.execute(
        "DELETE FROM record_domains WHERE project = ?1 AND record_id = ?2
         AND domain NOT IN (SELECT value FROM json_each(?3))",
        params![project, id, members],
    )
    .map_err(sql_err)?;
    Ok(())
}

impl SqliteStore {
    /// Replace the record's domain memberships and finalize any legacy assignment.
    ///
    /// # Errors
    /// An empty list returns the conflict code `last_domain`. A missing
    /// record or a database failure also returns a store error.
    pub fn replace_record_domains(&self, id: &str, domains: &[String]) -> Result<(), StoreError> {
        let mut conn = self.lock()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let project: String = tx
            .query_row("SELECT project FROM records WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(sql_err)?
            .ok_or_else(|| StoreError::NotFound(format!("record {id}")))?;
        replace_memberships(&tx, &project, id, domains)?;
        tx.execute(
            "DELETE FROM legacy_record_domains WHERE record_id = ?1",
            [id],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)
    }

    /// Assign migrated record and token memberships to the configured default exactly once.
    ///
    /// # Errors
    /// Returns a store error if the assignment cannot be committed.
    pub fn assign_legacy_domains(&self, project: &str, domain: &str) -> Result<(), StoreError> {
        let mut conn = self.lock()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        if domain != DEFAULT_DOMAIN {
            tx.execute(
                "INSERT INTO record_domains (project, record_id, domain)
                 SELECT project, id, ?2 FROM records JOIN legacy_record_domains ON record_id = id
                 WHERE project = ?1 ON CONFLICT DO NOTHING",
                params![project, domain],
            )
            .map_err(sql_err)?;
            tx.execute(
                "DELETE FROM record_domains WHERE project = ?1 AND domain = ?2
                 AND record_id IN (SELECT record_id FROM legacy_record_domains)",
                params![project, DEFAULT_DOMAIN],
            )
            .map_err(sql_err)?;
        }
        tx.execute(
            "DELETE FROM legacy_record_domains
             WHERE record_id IN (SELECT id FROM records WHERE project = ?1)",
            [project],
        )
        .map_err(sql_err)?;
        tx.execute(
            "INSERT INTO agent_domains
             SELECT ?1, id, ?2 FROM agents
             WHERE (project = ?1 OR project = '')
             AND NOT EXISTS (SELECT 1 FROM agent_domains WHERE agent_id = agents.id)",
            params![project, domain],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_token_scopes_are_assigned_once() {
        let conn = Connection::open_in_memory().unwrap();
        let old_migrations: Vec<_> = crate::MIGRATIONS
            .iter()
            .copied()
            .filter(|(version, _, _)| *version <= 18)
            .collect();
        crate::run_migrations(&conn, None, &old_migrations, 18).unwrap();
        conn.execute_batch(
            "INSERT INTO agents (id, role, machine, token_hash, project)
             VALUES ('first','builder','one','first-fixture','board'),
                    ('second','builder','two','second-fixture','board');",
        )
        .unwrap();
        crate::run_migrations(&conn, None, crate::MIGRATIONS, crate::SCHEMA_VERSION).unwrap();
        assert_eq!(agent_domains(&conn, "first").unwrap(), Vec::<String>::new());
        let store = SqliteStore {
            conn: std::sync::Arc::new(std::sync::Mutex::new(conn)),
            in_tx: std::sync::atomic::AtomicBool::new(false),
            pre_migration_backup: None,
        };
        for default in ["code", "code", "product"] {
            store.assign_legacy_domains("board", default).unwrap();
            let conn = store.lock().unwrap();
            for id in ["first", "second"] {
                assert_eq!(agent_domains(&conn, id).unwrap(), ["code"]);
            }
        }
    }

    #[test]
    fn old_records_get_the_configured_default_once_without_column_changes() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../tests/fixtures/v1.sql"))
            .unwrap();
        conn.execute(
            "INSERT INTO records (id, project, kind, status, fields_json, links_json, team, workflow, run_id, frozen_digest, hold_json, version, created_at, updated_at)
             VALUES ('legacy','board','task','open','{}','[]','team','flow','run','digest','{}',12,'created','updated')",
            [],
        ).unwrap();
        let old_migrations: Vec<_> = crate::MIGRATIONS
            .iter()
            .copied()
            .filter(|(version, _, _)| *version <= 16)
            .collect();
        crate::run_migrations(&conn, None, &old_migrations, 16).unwrap();
        let columns = || -> Vec<rusqlite::types::Value> {
            conn.query_row("SELECT * FROM records WHERE id = 'legacy'", [], |row| {
                (0..row.as_ref().column_count())
                    .map(|index| row.get(index))
                    .collect()
            })
            .unwrap()
        };
        let before = columns();
        crate::run_migrations(&conn, None, crate::MIGRATIONS, crate::SCHEMA_VERSION).unwrap();
        let initial: String = conn
            .query_row("SELECT domain FROM record_domains", [], |row| row.get(0))
            .unwrap();
        assert_eq!(initial, "default");
        let store = SqliteStore {
            conn: std::sync::Arc::new(std::sync::Mutex::new(conn)),
            in_tx: std::sync::atomic::AtomicBool::new(false),
            pre_migration_backup: None,
        };
        store.assign_legacy_domains("board", "code").unwrap();
        store.assign_legacy_domains("board", "ops").unwrap();
        let conn = store.lock().unwrap();
        let after: Vec<rusqlite::types::Value> = conn
            .query_row("SELECT * FROM records WHERE id = 'legacy'", [], |row| {
                (0..row.as_ref().column_count())
                    .map(|index| row.get(index))
                    .collect()
            })
            .unwrap();
        let domain: String = conn
            .query_row(
                "SELECT domain FROM record_domains WHERE record_id = 'legacy'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM record_domains", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 2);
        assert_eq!(domain, "code");
        assert_eq!(before, after);
    }
}

#[cfg(test)]
mod page_tests {
    use crate::{record_rows, row_to_record, SqliteStore};
    use hboard_core::store::{Record, Store};

    fn task(id: &str, domains: &[&str]) -> Record {
        Record {
            id: id.into(),
            project: "board".into(),
            kind: "task".into(),
            status: "open".into(),
            fields_json: "{}".into(),
            links_json: "[]".into(),
            team: None,
            workflow: None,
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: "2026-12-05T00:00:00Z".into(),
            updated_at: "2026-12-05T00:00:00Z".into(),
            domains: domains.iter().map(|name| (*name).into()).collect(),
        }
    }

    #[test]
    fn one_prepared_statement_reads_a_page_with_domains() {
        let store = SqliteStore::in_memory().unwrap();
        for (id, domains) in [
            ("a", &["ops", "code"][..]),
            ("b", &["product"][..]),
            ("c", &[][..]),
        ] {
            store.create_record(&task(id, domains)).unwrap();
        }
        let conn = store.lock().unwrap();
        let sql = record_rows(
            "SELECT * FROM records WHERE project = ?1 ORDER BY created_at, id LIMIT 2",
            "ORDER BY page.created_at, page.id",
        );
        let mut statement = conn.prepare(&sql).unwrap();
        let records = statement
            .query_map(["board"], row_to_record)
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert!(matches!(records.as_slice(), [first, second]
            if first.id == "a" && first.domains == ["code", "ops"]
            && second.id == "b" && second.domains == ["product"]));
        drop(statement);
        drop(conn);
        let page = store
            .list_records_page("board", Some(("2026-12-05T00:00:00Z", "b")), Some(2))
            .unwrap();
        assert!(
            matches!(page.as_slice(), [record] if record.id == "c" && record.domains == ["default"])
        );
    }

    #[test]
    fn grouped_counts_use_memberships_record_status_and_current_leases() {
        let store = SqliteStore::in_memory().unwrap();
        let mut paper = task("paper", &["code", "product"]);
        paper.kind = "papercut".into();
        let mut done = task("done", &["code"]);
        done.status = "done".into();
        store.create_record(&paper).unwrap();
        store.create_record(&done).unwrap();
        {
            let conn = store.lock().unwrap();
            conn.execute_batch("
                INSERT INTO agents (id, role, machine, token_hash, last_seen_at) VALUES
                  ('agent', 'builder', 'fixture', 'fixture', '15');
                INSERT INTO sessions (id, agent_id, role, team, harness, model, model_family, machine, joined_at, last_call_at) VALUES
                  ('live', 'agent', 'builder', 'team', 'fixture', 'fixture', 'fixture', 'fixture', '01', '15'),
                  ('stale', 'agent', 'builder', 'team', 'fixture', 'fixture', 'fixture', 'fixture', '01', '10'),
                  ('expired', 'agent', 'builder', 'team', 'fixture', 'fixture', 'fixture', 'fixture', '01', '15');
                INSERT INTO steps (id, run_id, record_id, flow_index, role, team, state, max_attempts, lease_owner, lease_expires_at) VALUES
                  ('first', 'run', 'paper', 0, 'builder', 'team', 'leased', 1, 'live', '25'),
                  ('second', 'run', 'done', 0, 'builder', 'team', 'leased', 1, 'live', '25'),
                  ('stale', 'run', 'paper', 1, 'builder', 'team', 'leased', 1, 'stale', '25'),
                  ('expired', 'run', 'paper', 2, 'builder', 'team', 'leased', 1, 'expired', '20');
                INSERT INTO approvals (id, step_id, summary, summary_hash, state) VALUES
                  ('pending', 'first', 'Review', 'fixture', 'pending'),
                  ('decided', 'second', 'Review', 'fixture', 'approved');
                INSERT INTO holds VALUES ('paper', 'Review', 'person', '12'),
                  ('team:team', 'Review', 'person', '12');
            ").unwrap();
        }
        let counts = store.domain_counts("board", "10", "20").unwrap();
        for (domain, total) in [("code", 2), ("product", 1)] {
            assert_eq!(
                counts.get(domain),
                Some(&hboard_core::store::DomainCounts {
                    items_open: 1,
                    items_total: total,
                    waiting_approvals: 2,
                    sessions_live: 1,
                    papercuts_open: 1,
                }),
                "{domain}"
            );
        }
    }

    #[test]
    fn removing_last_domain_is_refused_and_keeps_memberships() {
        let store = SqliteStore::in_memory().unwrap();
        store.create_record(&task("a", &["ops", "code"])).unwrap();
        store.replace_record_domains("a", &["code".into()]).unwrap();
        let err = store.replace_record_domains("a", &[]).unwrap_err();
        assert!(
            matches!(err, hboard_core::store::StoreError::Conflict(code) if code == "last_domain")
        );
        assert_eq!(store.get_record("a").unwrap().domains, ["code"]);
    }
}

const DOMAIN_COUNTS: &str = "
    WITH members AS (
        SELECT d.domain, r.id, r.kind,
               r.status NOT IN ('done','failed','withdrawn','approved','rejected','released','landed','superseded') AS open
        FROM record_domains d JOIN records r ON r.project=d.project AND r.id=d.record_id
        WHERE d.project=?1
    ), attention AS (
        SELECT m.domain, COUNT(*) AS waiting FROM (
            SELECT s.record_id FROM approvals a JOIN steps s ON s.id=a.step_id
            WHERE a.state='pending'
            UNION ALL
            SELECT target FROM holds
        ) a JOIN members m ON m.id=a.record_id GROUP BY m.domain
    ), live AS (
        SELECT m.domain, COUNT(DISTINCT s.id) AS sessions
        FROM members m JOIN steps st ON st.record_id=m.id
        JOIN sessions s ON s.id=st.lease_owner
        JOIN agents a ON a.id=s.agent_id AND a.revoked_at IS NULL AND a.role=s.role
        WHERE st.lease_expires_at>?3 AND s.last_call_at>?2
        GROUP BY m.domain
    )
    SELECT m.domain, SUM(m.open), COUNT(*), COALESCE(a.waiting, 0),
           COALESCE(l.sessions, 0), SUM(m.open AND m.kind='papercut')
    FROM members m LEFT JOIN attention a ON a.domain=m.domain
    LEFT JOIN live l ON l.domain=m.domain GROUP BY m.domain
";

pub(crate) fn domain_counts(
    conn: &Connection,
    project: &str,
    active_after: &str,
    now: &str,
) -> Result<std::collections::BTreeMap<String, hboard_core::store::DomainCounts>, StoreError> {
    let mut statement = conn.prepare(DOMAIN_COUNTS).map_err(sql_err)?;
    let rows = statement
        .query_map(params![project, active_after, now], |row| {
            Ok((
                row.get(0)?,
                hboard_core::store::DomainCounts {
                    items_open: row.get(1)?,
                    items_total: row.get(2)?,
                    waiting_approvals: row.get(3)?,
                    sessions_live: row.get(4)?,
                    papercuts_open: row.get(5)?,
                },
            ))
        })
        .map_err(sql_err)?;
    rows.map(|row| row.map_err(sql_err)).collect()
}

fn domain_rows<T>(
    conn: &Connection,
    project: &str,
    domain: &str,
    sql: &str,
    row: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, StoreError> {
    let mut statement = conn.prepare(sql).map_err(sql_err)?;
    let rows = statement
        .query_map(params![project, domain], row)
        .map_err(sql_err)?;
    rows.map(|row| row.map_err(sql_err)).collect()
}

pub(crate) fn domain_inbox(
    conn: &Connection,
    project: &str,
    domain: &str,
) -> Result<hboard_core::store::DomainInbox, StoreError> {
    use hboard_core::store::{ContentDrift, DomainInbox, Hold};

    Ok(DomainInbox {
        approvals: domain_rows(conn, project, domain, &format!(
            "SELECT {} FROM approvals WHERE state='pending' AND step_id IN (
             SELECT st.id FROM steps st JOIN record_domains d ON d.record_id=st.record_id
             WHERE d.project=?1 AND d.domain=?2) ORDER BY id", crate::APPROVAL_COLS
        ), crate::row_to_approval)?,
        needs_check: domain_rows(conn, project, domain,
            "SELECT st.* FROM steps st JOIN record_domains d ON d.record_id=st.record_id
             WHERE d.project=?1 AND d.domain=?2 AND st.state='needs_check' ORDER BY st.rowid",
            crate::row_to_step,
        )?,
        holds: domain_rows(conn, project, domain,
            "SELECT target, reason, who, since FROM holds
             JOIN record_domains d ON d.record_id=target WHERE d.project=?1 AND d.domain=?2 ORDER BY target",
            |row| Ok(Hold { target: row.get(0)?, reason: row.get(1)?, who: row.get(2)?, since: row.get(3)? }),
        )?,
        drift: domain_rows(conn, project, domain,
            "SELECT doc_id, external_digest, detected_at FROM content_drift
             JOIN record_domains d ON d.record_id=doc_id
             WHERE d.project=?1 AND d.domain=?2 AND choice IS NULL ORDER BY detected_at, doc_id",
            |row| Ok(ContentDrift { doc_id: row.get(0)?, external_digest: row.get(1)?, detected_at: row.get(2)? }),
        )?,
    })
}

pub(crate) fn domain_questions(
    conn: &Connection,
    project: &str,
    domain: &str,
) -> Result<Vec<hboard_core::store::Question>, StoreError> {
    domain_rows(
        conn,
        project,
        domain,
        &format!(
            "SELECT {} FROM questions WHERE project=?1 AND state='passed'
         AND record_id IN (SELECT record_id FROM record_domains WHERE project=?1 AND domain=?2)
         ORDER BY created_at, id",
            crate::QUESTION_COLS
        ),
        crate::row_to_question,
    )
}
