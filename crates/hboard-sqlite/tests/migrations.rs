#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! C1: schema migrations — fresh, legacy upgrade, newer-than-binary refusal.

use hboard_core::store::{SessionLoop, Store};
use hboard_sqlite::{SqliteStore, SCHEMA_VERSION};

fn temp_db(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("hboard-mig-it-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.join("board.db")
}

fn schema_version(store: &SqliteStore) -> i64 {
    store.debug_schema_version().unwrap()
}

fn database_at(tag: &str, version: i64) -> (std::path::PathBuf, rusqlite::Connection) {
    let path = temp_db(tag);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);",
    )
    .unwrap();
    let migrations: Vec<_> = hboard_sqlite::MIGRATIONS
        .iter()
        .filter(|(number, _, _)| *number <= version)
        .collect();
    assert!(
        !migrations.is_empty() || version == 0,
        "version {version} is not a known migration"
    );
    for (number, name, sql) in migrations {
        conn.execute_batch(sql).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, '')",
            rusqlite::params![number, name],
        )
        .unwrap();
    }
    (path, conn)
}

#[test]
fn fresh_database_reaches_latest_version() {
    let path = temp_db("fresh");
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
}

#[test]
fn legacy_fixture_upgrades_with_data_intact() {
    let path = temp_db("legacy");
    // Build a legacy database: v1 tables, rows, no schema_migrations.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let fixture = include_str!("fixtures/v1.sql");
        conn.execute_batch(fixture).unwrap();
    }
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    let rec = store.get_record("default#1").unwrap();
    assert!(rec.fields_json.contains("legacy row"));
    let agent = store.get_agent_by_token_hash("deadbeef").unwrap();
    assert!(agent.is_some());
}

#[test]
fn v4_database_upgrades_to_agent_created_revoked() {
    let (path, conn) = database_at("v4", 4);
    conn.execute(
        "INSERT INTO agents (id, role, machine, token_hash, last_seen_at, project) VALUES ('builder-laptop', 'builder', 'laptop', 'cafe', NULL, 'default')",
        [],
    )
    .unwrap();
    drop(conn);
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    // Migration 5 added created_at/revoked_at; the pre-migration row is
    // intact and active, with NULL created/revoked.
    let agent = store.get_agent_by_token_hash("cafe").unwrap().unwrap();
    assert_eq!(agent.id, "builder-laptop");
    assert!(agent.created_at.is_none());
    assert!(agent.revoked_at.is_none());
    // S3 soft revoke: the hash stops authenticating, but the row is listed
    // with its revoked stamp.
    assert!(store
        .revoke_agent("builder", "laptop", "1700000000")
        .unwrap());
    assert!(store.get_agent_by_token_hash("cafe").unwrap().is_none());
    let all = store.list_agents_with_revoked().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(
        all.first().expect("one agent").revoked_at.as_deref(),
        Some("1700000000")
    );
    assert!(store.list_agents().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn newer_database_is_refused() {
    let path = temp_db("newer");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(hboard_sqlite::debug_v1_schema())
            .unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations VALUES (999, 'future', '');",
        )
        .unwrap();
    }
    let r = SqliteStore::open(path.to_str().unwrap());
    assert!(r.is_err());
    assert!(
        r.err()
            .map_or_default(|e| e.to_string())
            .contains("database_newer_than_binary"),
        "must refuse with database_newer_than_binary"
    );
}

#[test]
fn v5_database_upgrades_to_approval_created_at() {
    let (path, conn) = database_at("v5", 5);
    conn.execute(
        "INSERT INTO approvals (id, step_id, summary, summary_hash, state, decided_by, decided_at, note) VALUES ('appr-old', 'default#1:0', 'old spec', 'hash', 'pending', NULL, NULL, NULL)",
        [],
    )
    .unwrap();
    drop(conn);
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    let old = store.get_approval("appr-old").unwrap();
    assert_eq!(old.id, "appr-old");
    assert!(old.created_at.is_none(), "pre-migration row: NULL");
    // serde omits the field for None.
    let v = serde_json::to_value(&old).unwrap();
    assert!(v.get("created_at").is_none(), "{v}");
    // A new approval stores its created_at and reads it back.
    let a = hboard_core::store::Approval {
        id: "appr-new".into(),
        step_id: "default#1:0".into(),
        summary: "new".into(),
        summary_hash: "h".into(),
        state: "pending".into(),
        decided_by: None,
        decided_at: None,
        note: None,
        created_at: Some("2026-12-01T08:18:00Z".into()),
    };
    store.create_approval(&a).unwrap();
    let back = store.get_approval("appr-new").unwrap();
    assert_eq!(back.created_at.as_deref(), Some("2026-12-01T08:18:00Z"));
}

// ---------- W4-2: pre-migration backup copies ----------

fn bak_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap().to_string_lossy();
            n.starts_with("board.db.pre-v") && n.ends_with(".bak")
        })
        .collect()
}

#[test]
fn w4_2_v5_database_gets_consistent_pre_v5_backup_and_migrates() {
    let (path, conn) = database_at("w42v5", 5);
    conn.execute(
        "INSERT INTO approvals (id, step_id, summary, summary_hash, state, decided_by, decided_at, note) VALUES ('appr-old', 'default#1:0', 'old spec', 'hash', 'pending', NULL, NULL, NULL)",
        [],
    )
    .unwrap();
    drop(conn);
    let dir = path.parent().unwrap().to_path_buf();
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    // The migrated database is at the binary's version.
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    // The copy exists, is named after the SOURCE version, opens at schema 5
    // and carries the pre-migration row.
    let bak = std::path::PathBuf::from(format!("{}.pre-v5.bak", path.display()));
    assert_eq!(store.pre_migration_backup(), Some(bak.as_path()));
    assert!(bak.exists(), "{}", bak.display());
    {
        let b = rusqlite::Connection::open(&bak).unwrap();
        let v: i64 = b
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(v, 5, "backup is the pre-migration image");
        let n: i64 = b
            .query_row(
                "SELECT count(*) FROM approvals WHERE id='appr-old'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "backup carries the data");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&bak).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "backup mode is {:o}", mode & 0o777);
    }
    // A second start does not create another copy.
    drop(store);
    let store2 = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert!(store2.pre_migration_backup().is_none());
    let baks = bak_files(&dir);
    assert_eq!(
        baks.len(),
        1,
        "exactly one copy per source version: {baks:?}"
    );
}

#[test]
fn w4_2_existing_backup_is_skipped_not_overwritten() {
    let (path, conn) = database_at("w42skip", 5);
    conn.execute(
        "INSERT INTO approvals (id, step_id, summary, summary_hash, state, decided_by, decided_at, note) VALUES ('appr-old', 'default#1:0', 'old spec', 'hash', 'pending', NULL, NULL, NULL)",
        [],
    )
    .unwrap();
    drop(conn);
    let bak = std::path::PathBuf::from(format!("{}.pre-v5.bak", path.display()));
    std::fs::write(&bak, "sentinel").unwrap();
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    // The migration still runs; the existing copy is left untouched.
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    assert_eq!(
        std::fs::read_to_string(&bak).unwrap(),
        "sentinel",
        "existing copy must be skipped"
    );
    assert!(store.pre_migration_backup().is_none());
}

#[test]
fn w4_2_fresh_database_makes_no_backup() {
    let path = temp_db("w42fresh");
    let dir = path.parent().unwrap().to_path_buf();
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    assert!(store.pre_migration_backup().is_none());
    assert!(bak_files(&dir).is_empty(), "no backup for a fresh database");
}

// ---------- E7 (work order 7): every historical schema upgrades with one backup ----------

#[test]
fn e7_every_historical_version_upgrades_with_one_own_version_backup() {
    let historical: Vec<i64> = hboard_sqlite::MIGRATIONS
        .iter()
        .map(|(version, _, _)| *version)
        .filter(|version| *version < SCHEMA_VERSION)
        .collect();
    for v in historical {
        let (path, conn) = database_at(&format!("e7v{v}"), v);
        // realistic data: a record and an agent
        conn.execute(
            "INSERT INTO records (id, project, kind, status, fields_json, links_json, version, created_at, updated_at) VALUES ('default#1','default','task','open','{}','[]',1,'t','t')",
            [],
        )
        .unwrap();
        drop(conn);
        let dir = path.parent().unwrap().to_path_buf();
        let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
        assert_eq!(
            schema_version(&store),
            SCHEMA_VERSION,
            "v{v} upgrades to current"
        );
        // exactly one backup, named after the SOURCE version
        let baks: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("bak"))
            })
            .collect();
        assert_eq!(baks.len(), 1, "v{v}: exactly one .bak: {baks:?}");
        let bak = baks.first().expect("one backup").path();
        let expect = format!("board.db.pre-v{v}.bak");
        assert_eq!(bak.file_name().unwrap().to_string_lossy(), expect, "v{v}");
        // the backup opens at its own version and carries the data
        let b = rusqlite::Connection::open(&bak).unwrap();
        let bv: i64 = b
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(bv, v, "backup of v{v} opens at v{v}");
        let n: i64 = b
            .query_row("SELECT count(*) FROM records", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "v{v} backup carries the row");
        drop(b);
        drop(store);
    }
}

#[test]
fn e7_downgrade_is_refused_with_a_clear_message() {
    // A database stamped with a version NEWER than this binary (what an
    // older binary would face after a downgrade) is refused, and no backup
    // is written for a refused open.
    let (path, conn) = database_at("e7down", SCHEMA_VERSION);
    conn.execute(
        "INSERT INTO schema_migrations (version, name, applied_at) VALUES (999, 'future', '')",
        [],
    )
    .unwrap();
    drop(conn);
    let dir = path.parent().unwrap().to_path_buf();
    let msg = match SqliteStore::open(path.to_str().unwrap()) {
        Ok(_) => panic!("newer-than-binary database must be refused"),
        Err(e) => format!("{e:?}"),
    };
    assert!(
        msg.contains("database_newer_than_binary"),
        "refusal names the problem: {msg}"
    );
    let baks: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".bak"))
        .collect();
    assert!(baks.is_empty(), "refused open writes no backup: {baks:?}");
}

#[test]
fn v7_content_upgrade_keeps_legacy_data_and_pre_upgrade_copy() {
    let (path, conn) = database_at("v7-content", 7);
    conn.execute_batch(include_str!("fixtures/v7-content.sql"))
        .unwrap();
    drop(conn);

    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(
        schema_version(&store),
        SCHEMA_VERSION,
        "verified upgrade state"
    );
    assert_eq!(
        store.get_record("legacy-content").unwrap().kind,
        "task",
        "verified upgrade state"
    );
    assert_eq!(
        store.current_content("legacy-content").unwrap(),
        None,
        "verified upgrade state"
    );

    let backup = store.pre_migration_backup().unwrap();
    assert!(
        backup.ends_with("board.db.pre-v7.bak"),
        "snapshot is named for the source schema"
    );
    let snapshot = rusqlite::Connection::open(backup).unwrap();
    let version: i64 = snapshot
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
            r.get(0)
        })
        .unwrap();
    let legacy: String = snapshot
        .query_row(
            "SELECT kind FROM records WHERE id='legacy-content'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(version, 7, "verified upgrade state");
    assert_eq!(legacy, "task", "verified upgrade state");
    let count: i64 = snapshot
        .query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE name='publish_outbox'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "verified upgrade state");
    drop(snapshot);
    drop(store);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn session_loops_upgrade_from_schema_9_and_reopen() {
    let (path, conn) = database_at("loops9", 9);
    drop(conn);
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    store
        .upsert_session_loop(&SessionLoop {
            session_id: "sess-1".into(),
            continues_without_progress: 2,
            idle_used_secs: 15,
            state: "waiting".into(),
            reason: String::new(),
            progress_seq: 4,
        })
        .unwrap();
    drop(store);
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    let row = store.get_session_loop("sess-1").unwrap().unwrap();
    assert_eq!(
        row.continues_without_progress, 2,
        "continues survive reopen"
    );
    assert_eq!(row.idle_used_secs, 15, "idle survives reopen");
    assert_eq!(row.progress_seq, 4, "progress seq survives reopen");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn schema_9_database_keeps_its_row_and_writes_pre_v9_backup() {
    let (path, conn) = database_at("v9-questions", 9);
    conn.execute(
        "INSERT INTO records (id, project, kind, status, fields_json, links_json, version, created_at, updated_at) VALUES ('default#9','default','task','open','{\"title\":\"kept\"}','[]',1,'t','t')",
        [],
    )
    .unwrap();
    drop(conn);
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    let rec = store.get_record("default#9").unwrap();
    assert!(rec.fields_json.contains("kept"));
    assert!(store.list_questions("default").unwrap().is_empty());
    let bak = std::path::PathBuf::from(format!("{}.pre-v9.bak", path.display()));
    assert_eq!(store.pre_migration_backup(), Some(bak.as_path()));
    assert!(bak.exists(), "{}", bak.display());
    let snapshot = rusqlite::Connection::open(&bak).unwrap();
    let version: i64 = snapshot
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(version, 9, "backup is the pre-questions image");
    let n: i64 = snapshot
        .query_row(
            "SELECT count(*) FROM records WHERE id='default#9'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1, "backup carries the schema-9 row");
    let questions: i64 = snapshot
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name='questions'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(questions, 0, "schema 9 has no questions table");
    drop(snapshot);
    drop(store);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn asked_by_role_survives_the_session() {
    let (path, old) = database_at("question-metadata", 12);
    old.execute_batch(
        "INSERT INTO sessions (id, agent_id, role, team, harness, model, model_family, machine, joined_at, last_call_at)
         VALUES ('s','a','builder','team','test','model','family','machine','t','t');
         INSERT INTO questions (id, project, record_id, step_id, asked_by_session, state, question, created_at)
         VALUES ('q','default','default#1','step','s','passed','which file?','t'),
                ('unknown','default','default#1','step','gone','open','which test?','t');",
    ).unwrap();
    drop(old);
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    let backup = rusqlite::Connection::open(store.pre_migration_backup().unwrap()).unwrap();
    assert_eq!(
        backup
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
        12
    );
    assert_eq!(
        backup
            .query_row("SELECT count(*) FROM questions", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        2
    );

    let upgraded = rusqlite::Connection::open(&path).unwrap();
    upgraded
        .execute("DELETE FROM sessions WHERE id='s'", [])
        .unwrap();
    let question = store.get_question("q").unwrap();
    assert_eq!(question.asked_by_role.as_deref(), Some("builder"));
    assert_eq!(question.question, "which file?");
    assert!(question.pass_up_note.is_none());
    assert!(store
        .get_question("unknown")
        .unwrap()
        .asked_by_role
        .is_none());
}

#[test]
fn pre_skill_session_migrates_without_identity() {
    let (path, old) = database_at("legacy-skill", 20);
    old.execute_batch(
        "INSERT INTO sessions (id, agent_id, role, team, harness, model, model_family, machine, joined_at, last_call_at)
         VALUES ('s','a','builder','team','test','model','family','machine','t','t');",
    ).unwrap();
    drop(old);
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    assert_eq!(store.get_session("s").unwrap().skill, None);
    let sessions = store.list_sessions().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions.first().unwrap().skill, None);
    drop(store);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn record_tags_are_backfilled_from_existing_fields() {
    let (path, old) = database_at("tags-backfill", 21);
    old.execute(
        "INSERT INTO records (id, project, kind, status, fields_json, links_json, version, created_at, updated_at)
         VALUES ('default#tagged','default','decision','open',?1,'[]',1,'t','t')",
        [r#"{"tags":["Hello","Hello","World"]}"#],
    )
    .unwrap();
    drop(old);
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    assert_eq!(schema_version(&store), SCHEMA_VERSION);
    assert_eq!(
        store.record_tag_index("default#tagged").unwrap(),
        vec!["hello".to_string(), "world".to_string()]
    );
    drop(store);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn historical_tag_shapes_are_safe_on_migration_and_write() {
    let (path, old) = database_at("historical-tags", 21);
    let shapes = [
        ("scalar", r#"{"tags":"offline"}"#),
        ("object", r#"{"tags":{"label":"offline"}}"#),
        ("null", r#"{"tags":null}"#),
        ("number", r#"{"tags":17}"#),
        (
            "mixed",
            r#"{"tags":["\tOffline\r\n","offline",17,null,{},[],true,"\u2003LOCAL\u00a0"]}"#,
        ),
    ];
    for (id, fields) in shapes {
        old.execute(
            "INSERT INTO records (id, project, kind, status, fields_json, links_json, version, created_at, updated_at)
             VALUES (?1,'default','task','open',?2,'[]',1,'t','t')",
            rusqlite::params![id, fields],
        ).unwrap();
    }
    drop(old);
    let store = SqliteStore::open(path.to_str().unwrap()).unwrap();
    for (id, fields) in shapes {
        let expected = if id == "mixed" {
            vec!["local", "offline"]
        } else {
            vec![]
        };
        assert_eq!(
            store.record_tag_index(id).unwrap(),
            expected,
            "migrated {id}"
        );
        let mut record = store.get_record(id).unwrap();
        record.id = format!("{id}-created");
        record.fields_json = "{}".into();
        store.create_record(&record).unwrap();
        record.fields_json = fields.into();
        store.update_record(&record).unwrap();
        assert_eq!(
            store.record_tag_index(&record.id).unwrap(),
            expected,
            "updated {id}"
        );
        record.id = format!("{id}-inserted");
        store.create_record(&record).unwrap();
        assert_eq!(
            store.record_tag_index(&record.id).unwrap(),
            expected,
            "created {id}"
        );
    }
    drop(store);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}
