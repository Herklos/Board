//! Record domain memberships and the one-time assignment of legacy rows.

use crate::{sql_err, SqliteStore};
use hboard_core::{config::domains::DEFAULT_DOMAIN, store::StoreError};
use rusqlite::{params, TransactionBehavior};

pub(crate) const MIGRATION: &str = "
    CREATE TABLE record_domains (
        project TEXT NOT NULL,
        record_id TEXT NOT NULL REFERENCES records(id) ON DELETE CASCADE,
        domain TEXT NOT NULL CHECK (domain <> ''),
        PRIMARY KEY(project, record_id, domain)
    );
    CREATE INDEX record_domains_project_domain ON record_domains(project, domain);
    CREATE TABLE legacy_record_domains (
        record_id TEXT PRIMARY KEY REFERENCES records(id) ON DELETE CASCADE
    );
    INSERT INTO record_domains SELECT project, id, 'default' FROM records;
    INSERT INTO legacy_record_domains SELECT id FROM records;
";

impl SqliteStore {
    /// Assign migrated records to the configured default exactly once.
    ///
    /// # Errors
    /// Returns a store error if the assignment cannot be committed.
    pub fn assign_legacy_record_domains(
        &self,
        project: &str,
        domain: &str,
    ) -> Result<(), StoreError> {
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
        tx.commit().map_err(sql_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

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
        crate::run_migrations(&conn, None, crate::MIGRATIONS.split_last().unwrap().1, 16).unwrap();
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
        store.assign_legacy_record_domains("board", "code").unwrap();
        store.assign_legacy_record_domains("board", "ops").unwrap();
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
