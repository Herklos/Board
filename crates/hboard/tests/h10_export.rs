#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! H10: NDJSON export. A scenario is exported; counts match the database, no
//! token hash appears in any output, two exports of an unchanged database
//! are identical except `exported_at`, and --since filters events only. Plus
//! one real-binary CLI run.

use hboard::export::export_project;
use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::{Clock, FakeClock};
use hboard_core::engine::machine::{Engine, EngineConfig};
use hboard_core::store::{Agent, Store};
use hboard_sqlite::{SqliteStore, SCHEMA_VERSION};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn repo_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-h10-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct F {
    engine: Engine,
    store: Arc<SqliteStore>,
    clock: Arc<FakeClock>,
    db: PathBuf,
}

/// A scenario with events of several kinds, one verdict, one approval.
fn scenario() -> F {
    let dir = temp_dir("db");
    let store = Arc::new(SqliteStore::open(dir.join("board.db").to_str().unwrap()).unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let board = BoardConfig::load(&repo_root().join("examples/hboard")).unwrap();
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    );
    for (id, role, tok) in [
        ("b", "builder", "b-tok-secret"),
        ("r", "reviewer", "r-tok-secret"),
    ] {
        store
            .create_agent(&Agent {
                id: id.into(),
                role: role.into(),
                machine: "m".into(),
                token_hash: hash_token(tok),
                last_seen_at: None,
                project: String::new(),
                created_at: None,
                revoked_at: None,
                memberships: None,
            })
            .unwrap();
        store.set_agent_domains(id, &["code".into()]).unwrap();
    }
    let r = engine
        .file_record(
            "task",
            "coding-task",
            "T1",
            "[test] x",
            &[],
            "default#src",
            "f1",
        )
        .unwrap();
    let rec = r.json_field("record_id").as_str().unwrap().to_string();
    let b = engine
        .join(
            "b-tok-secret",
            "t",
            "claude-sonnet",
            None,
            "implementation",
            "builder",
            "j1",
        )
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    let c = engine.claim_next(&b, Some(&rec), "c1").unwrap();
    let step = c.json_field("step_id").as_str().unwrap().to_string();
    engine
        .submit(
            &b,
            &step,
            "aaa111",
            r#"{"check":"cargo test","exit_code":0}"#,
            "s1",
        )
        .unwrap();
    let rj = engine
        .join(
            "r-tok-secret",
            "t",
            "gpt-5",
            None,
            "implementation",
            "reviewer",
            "j2",
        )
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    engine.claim_next(&rj, Some(&rec), "c2").unwrap();
    engine
        .verify(&rj, &step, "accept", Some("lgtm"), None, None, "v1")
        .unwrap();
    F {
        engine,
        store,
        clock,
        db: dir.join("board.db"),
    }
}

fn read_lines(p: &std::path::Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(p)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn export_counts_match_db_and_no_token_hash() {
    let f = scenario();
    let out = temp_dir("out");
    let m = export_project(
        &*f.store,
        "default",
        &out,
        None,
        &f.clock.now_string(),
        f.store.schema_version().unwrap(),
    )
    .unwrap();
    // counts match the database
    let mut db_events = 0i64;
    let mut since = 0i64;
    loop {
        let b = f.store.list_events_since("default", since).unwrap();
        if b.is_empty() {
            break;
        }
        since = b.last().unwrap().seq + 1;
        db_events += i64::try_from(b.len()).expect("count fits");
    }
    let ev = read_lines(&out.join("events.ndjson"));
    assert_eq!(
        i64::try_from(ev.len()).expect("count fits"),
        db_events,
        "one line per event"
    );
    assert_eq!(
        m.value.json_field("row_counts").json_field("records"),
        1,
        "one record exported"
    );
    assert_eq!(m.value.json_field("row_counts").json_field("steps"), 1);
    assert_eq!(
        m.value.json_field("row_counts").json_field("verdicts"),
        1,
        "one verdict exported"
    );
    assert_eq!(m.value.json_field("row_counts").json_field("runs"), 1);
    // events sorted by seq, each line carries the idempotency key when set
    for w in ev.windows(2) {
        assert!(
            w.first()
                .expect("in range")
                .json_field("seq")
                .as_i64()
                .unwrap()
                < w.get(1)
                    .expect("in range")
                    .json_field("seq")
                    .as_i64()
                    .unwrap()
        );
    }
    assert!(ev.iter().any(|e| e.json_field("idempotency_key") == "v1"));
    // manifest has sha256 per file and row counts
    assert_eq!(m.value.json_field("files").as_array().unwrap().len(), 8);
    // no token hash or raw token in any output file
    for e in std::fs::read_dir(&out).unwrap() {
        let bytes = std::fs::read(e.unwrap().path()).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains(&hash_token("b-tok-secret")),
            "token hash leaked"
        );
        assert!(
            !text.contains(&hash_token("r-tok-secret")),
            "token hash leaked"
        );
        assert!(!text.contains("b-tok-secret"), "raw token leaked");
    }
    // ndjson files are mode 0600
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let md = std::fs::metadata(out.join("events.ndjson")).unwrap();
        assert_eq!(md.permissions().mode() & 0o777, 0o600);
    }
}

#[test]
fn export_two_runs_identical_except_exported_at() {
    let f = scenario();
    let out1 = temp_dir("out1");
    let out2 = temp_dir("out2");
    let sv = f.store.schema_version().unwrap();
    export_project(
        &*f.store,
        "default",
        &out1,
        None,
        "2026-01-01T00:00:00Z",
        sv,
    )
    .unwrap();
    export_project(
        &*f.store,
        "default",
        &out2,
        None,
        "2026-01-02T00:00:00Z",
        sv,
    )
    .unwrap();
    for name in [
        "events.ndjson",
        "records.ndjson",
        "steps.ndjson",
        "verdicts.ndjson",
        "approvals.ndjson",
        "facts.ndjson",
        "sessions.ndjson",
        "runs.ndjson",
    ] {
        assert_eq!(
            std::fs::read(out1.join(name)).unwrap(),
            std::fs::read(out2.join(name)).unwrap(),
            "{name} differs between two exports of an unchanged db"
        );
    }
    let m1: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out1.join("manifest.json")).unwrap())
            .unwrap();
    let m2: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out2.join("manifest.json")).unwrap())
            .unwrap();
    assert_ne!(m1.json_field("exported_at"), m2.json_field("exported_at"));
    assert_eq!(
        m1.json_field("files"),
        m2.json_field("files"),
        "file hashes identical"
    );
    assert_eq!(m1.json_field("row_counts"), m2.json_field("row_counts"));
    assert_eq!(*m1.json_field("schema_version"), SCHEMA_VERSION);
}

#[test]
fn export_since_filters_events_only() {
    let f = scenario();
    // Add more events after the first export point.
    let ev_before: Vec<_> = {
        let mut v = Vec::new();
        let mut since = 0;
        loop {
            let b = f.store.list_events_since("default", since).unwrap();
            if b.is_empty() {
                break;
            }
            since = b.last().unwrap().seq + 1;
            v.extend(b);
        }
        v
    };
    let mid = ev_before.get(ev_before.len() / 2).expect("mid event").seq;
    let out_full = temp_dir("full");
    let out_since = temp_dir("since");
    export_project(&*f.store, "default", &out_full, None, "T", 3).unwrap();
    export_project(&*f.store, "default", &out_since, Some(mid), "T", 3).unwrap();
    let full = read_lines(&out_full.join("events.ndjson"));
    let filt = read_lines(&out_since.join("events.ndjson"));
    assert!(filt.len() < full.len(), "--since filters events");
    assert!(
        filt.iter()
            .all(|e| e.json_field("seq").as_i64().unwrap() > mid),
        "only events after the seq"
    );
    // records are NOT filtered by --since
    assert_eq!(
        read_lines(&out_full.join("records.ndjson")).len(),
        read_lines(&out_since.join("records.ndjson")).len()
    );
    // Re-running with --since at the latest seq adds only new lines: export
    // again after one more event, with since = last exported seq.
    let last = full.last().unwrap().json_field("seq").as_i64().unwrap();
    f.engine
        .file_record(
            "task",
            "coding-task",
            "T2",
            "[test] y",
            &[],
            "default#src",
            "f2",
        )
        .unwrap();
    let out2 = temp_dir("since2");
    export_project(&*f.store, "default", &out2, Some(last), "T", 3).unwrap();
    let new_ev = read_lines(&out2.join("events.ndjson"));
    assert!(!new_ev.is_empty(), "the new events are exported");
    assert!(
        new_ev
            .iter()
            .all(|e| e.json_field("seq").as_i64().unwrap() > last),
        "re-running with --since adds only new lines"
    );
    // and the count matches the database delta exactly
    let mut total = 0i64;
    let mut since = 0;
    loop {
        let b = f.store.list_events_since("default", since).unwrap();
        if b.is_empty() {
            break;
        }
        since = b.last().unwrap().seq + 1;
        total += i64::try_from(b.len()).expect("count fits");
    }
    assert_eq!(
        i64::try_from(new_ev.len()).expect("count fits"),
        total - i64::try_from(full.len()).expect("count fits")
    );
}

fn export_cli_home(db: &std::path::Path) -> PathBuf {
    let home = temp_dir("home");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: /tmp\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            db.display()
        ),
    )
    .unwrap();
    home
}

#[test]
fn export_cli_real_binary() {
    let f = scenario();
    let home = export_cli_home(&f.db);
    let out = temp_dir("cli-out");
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args([
            "export",
            "--project",
            "default",
            "--out",
            out.to_str().unwrap(),
        ])
        .env("HOME", &home)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "export failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(out.join("events.ndjson").exists());
    assert!(out.join("manifest.json").exists());
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(stdout.contains("events.ndjson"), "stdout: {stdout}");
    // unknown project exits non-zero
    let o2 = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args([
            "export",
            "--project",
            "ghost",
            "--out",
            out.to_str().unwrap(),
        ])
        .env("HOME", &home)
        .output()
        .unwrap();
    assert!(!o2.status.success());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise one export fixture through CLI filters and project scopes"
)]
fn eval_export_cli_golden() {
    use hboard_core::store::{Approval, RecordFilter};

    let f = scenario();
    let mut record = f
        .store
        .list_records(&RecordFilter::default())
        .unwrap()
        .remove(0);
    f.store
        .replace_record_domains(&record.id, &["ops".into(), "shipping".into()])
        .unwrap();
    let mut verdict = f
        .store
        .list_verdicts_for_record(&record.id)
        .unwrap()
        .remove(0);
    verdict.id = "reject".into();
    verdict.decision = "reject".into();
    verdict.note = Some("The smoke check exits with 1.".into());
    verdict.reason_code = Some("smoke_failed".into());
    verdict.failing_clause = Some("[test] x".into());
    f.store.create_verdict(&verdict).unwrap();

    let mut step = f.store.get_step(&verdict.step_id).unwrap();
    let step_name = step.name.clone();
    step.state = "awaiting_approval".into();
    f.store.update_step(&step).unwrap();
    f.store
        .create_approval(&Approval {
            id: "owner-decision".into(),
            step_id: step.id.clone(),
            summary: "Review before landing".into(),
            summary_hash: String::new(),
            state: "pending".into(),
            decided_by: None,
            decided_at: None,
            note: None,
            created_at: Some(f.clock.now_string()),
        })
        .unwrap();
    f.clock.advance(86_400);
    let token = format!("hb-builder-{}", "0123456789abcdef".repeat(2));
    f.engine
        .decide_approval("owner-decision", "decline", Some(&token), "owner-1")
        .unwrap();

    let record_id = record.id.clone();
    record.id = "papercut-1".into();
    record.kind = "papercut".into();
    let private_identifier = "fixture-internal-identifier";
    record.fields_json = serde_json::json!({
        "title": "Missing shortcut",
        "skill_or_step": "Help",
        "what_happened": "The help text omits the shortcut.",
        "context": private_identifier,
        "suggested_fix": "fixture-private-suggestion",
        "severity": "low",
        "secret": "fixture-unlisted-field"
    })
    .to_string();
    record.run_id = None;
    f.store.create_record(&record).unwrap();
    f.store
        .replace_record_domains(&record.id, &["ops".into()])
        .unwrap();

    let home = export_cli_home(&f.db);
    let config_file = home.join(".hboard/daemon.yaml");
    let original = std::fs::read_to_string(&config_file).unwrap();
    let config_dir = repo_root().join("examples/hboard");
    let config = format!("{original}    config_dir: {}\n", config_dir.display());
    std::fs::write(&config_file, &config).unwrap();
    let export = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .args(["export", "evals"])
            .args(args)
            .env("HOME", &home)
            .output()
            .unwrap()
    };
    let unknown = export(&["--domain", "shipping"]);
    assert!(!unknown.status.success());
    assert_eq!(unknown.stdout.as_slice(), b"");
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("Unknown domain"));

    let output = export(&["--domain", "ops", "--include-papercuts"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    for forbidden in [
        token.as_str(),
        &verdict.verifier_session,
        &step.id,
        &hash_token("r-tok-secret"),
        "r-tok-secret",
        "owner-decision",
        private_identifier,
        "fixture-private-suggestion",
        "fixture-unlisted-field",
    ] {
        assert!(
            stdout
                .lines()
                .chain(stderr.lines())
                .all(|line| !line.contains(forbidden)),
            "evaluation output included a private value"
        );
    }
    let normalized = stdout.replace(&record_id, "task-1");
    assert_eq!(step_name, "builder.implement");
    assert_eq!(normalized, include_str!("golden/pl107-evals.ndjson"));

    let rejections = export(&["--domain", "ops"]);
    assert!(rejections.status.success());
    assert_eq!(
        String::from_utf8_lossy(&rejections.stdout).lines().count(),
        2
    );

    let filtered = export(&["--domain", "ops", "--since", "2023-11-15"]);
    assert!(filtered.status.success());
    let filtered = String::from_utf8(filtered.stdout).unwrap();
    assert_eq!(filtered.lines().count(), 1);
    assert!(filtered.contains(r#""role":"owner""#));
    assert!(!export(&["--domain", "ops", "--since", "2023-02-29"])
        .status
        .success());

    let empty = export(&["--domain", "growth"]);
    assert!(empty.status.success());
    assert_eq!(empty.stdout.as_slice(), b"");
    assert!(String::from_utf8_lossy(&empty.stderr).contains("No evaluation examples"));

    let second_db = home.join("second.db");
    let second = SqliteStore::open(second_db.to_str().unwrap()).unwrap();
    record.id = "second#papercut".into();
    record.project = "second".into();
    second.create_record(&record).unwrap();
    second
        .replace_record_domains(&record.id, &["ops".into()])
        .unwrap();
    std::fs::write(&config_file, format!(
        "listen: 127.0.0.1:0\nprojects:\n  - name: second\n    repo_path: /tmp\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n    config_dir: {}\n{}",
        second_db.display(), config_dir.display(),
        config.split_once("projects:\n").unwrap().1
    )).unwrap();
    let shared = export(&["--domain", "ops", "--include-papercuts"]);
    assert!(shared.status.success());
    let shared = String::from_utf8(shared.stdout).unwrap();
    assert_eq!(shared.lines().count(), 4);
    assert!(shared.starts_with(&stdout));
    assert!(shared.lines().last().unwrap().contains(&record.id));
}
