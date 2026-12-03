#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "integration tests use panics as assertions"
)]

//! WO-30 (N5): landing proof on the exact tree. Every test uses a real
//! temporary git repository built with the git CLI.

use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::landing::LandingRepo;
use hboard_core::engine::machine::{Engine, EngineConfig, EngineError, LandingProof};
use hboard_core::store::{Agent, Store};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A temporary directory removed when the guard drops.
struct TempRoot(PathBuf);

impl TempRoot {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("hboard-wo30-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempRoot(dir)
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _removed = std::fs::remove_dir_all(&self.0);
    }
}

fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    hex::encode(h.finalize())
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn commit(dir: &Path, message: &str) -> String {
    git(
        dir,
        &[
            "-c",
            "user.name=hboard-test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--allow-empty",
            "-q",
            "-m",
            message,
        ],
    );
    git(dir, &["rev-parse", "HEAD"])
}

fn init_repo(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main"]);
    commit(dir, "initial");
}

/// A board with builder, reviewer and lander roles and a flow that ends in a land entry.
fn write_board(root: &Path) -> PathBuf {
    let board = root.join(".hboard");
    std::fs::create_dir_all(board.join("workflows")).unwrap();
    std::fs::write(
        board.join("roles.yaml"),
        r#"roles:
  builder: { description: "Builds.", skill: build, tools: [read, write, shell], reads: [task], writes: [task], worktree: true, worktree_glob: ".hboard/worktrees/builder/**", check: "cargo test" }
  reviewer: { description: "Reviews.", skill: verify, tools: [read, test], reads: [task], writes: [], independent_of: builder, check: "cargo test" }
  lander: { description: "Lands accepted work.", skill: plan, tools: [read, spec, land], reads: [task], writes: [task], check: "make check" }
"#,
    )
    .unwrap();
    std::fs::write(
        board.join("teams.yaml"),
        "teams:\n  implementation: { roles: [builder, reviewer, lander], workflows: [landing-task] }\n",
    )
    .unwrap();
    std::fs::write(
        board.join("workflows/landing-task.yaml"),
        r"name: landing-task
applies_to: task
flow:
  - step: builder.implement
  - step: reviewer.verify
    on_reject: builder.implement
    max_loops: 3
    on_exhausted: human
  - land:
      by: lander
",
    )
    .unwrap();
    board
}

struct F {
    engine: Engine,
    store: Arc<SqliteStore>,
    clock: Arc<FakeClock>,
    repo: PathBuf,
    root: TempRoot,
}

fn fixture(tag: &str) -> F {
    let root = TempRoot::new(tag);
    let repo = root.0.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    init_repo(&repo);
    let board = BoardConfig::load(&write_board(&repo)).unwrap();
    let store = Arc::new(SqliteStore::open(repo.join("board.db").to_str().unwrap()).unwrap());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let clock = Arc::new(FakeClock::new(i64::try_from(now.as_secs()).unwrap()));
    let cfg = EngineConfig {
        board,
        project: "default".into(),
        ..EngineConfig::default()
    };
    let cfg = EngineConfig {
        landing_repo: Some(LandingRepo {
            path: repo.clone(),
            trunk: "main".into(),
        }),
        ..cfg
    };
    let engine = Engine::new(
        std::sync::Arc::<hboard_sqlite::SqliteStore>::clone(&store),
        std::sync::Arc::<hboard_core::engine::FakeClock>::clone(&clock),
        cfg,
    );
    for (id, role, token) in [
        ("b-lap", "builder", "b-tok"),
        ("r-lap", "reviewer", "r-tok"),
        ("l-lap", "lander", "l-tok"),
    ] {
        store
            .create_agent(&Agent {
                id: id.into(),
                role: role.into(),
                machine: "laptop".into(),
                token_hash: hash_token(token),
                last_seen_at: None,
                project: String::new(),
                created_at: None,
                revoked_at: None,
                memberships: None,
            })
            .unwrap();
    }
    F {
        engine,
        store,
        clock,
        repo,
        root,
    }
}

fn join(f: &F, token: &str, model: &str, role: &str, key: &str) -> String {
    f.engine
        .join(token, "test", model, None, "implementation", role, key)
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

/// Files a task, builds it, and has an independent reviewer accept it. Returns
/// the record id and the accepted step id. The run then waits to land.
fn accepted_step(f: &F, tag: &str) -> (String, String) {
    let filed = f
        .engine
        .file_record(
            "task",
            "landing-task",
            "Land me",
            "[test] passes",
            &[],
            "default#phase1",
            &format!("{tag}-file"),
        )
        .unwrap();
    let rec_id = filed.json_field("record_id").as_str().unwrap().to_string();
    let step_id = filed.json_field("step_id").as_str().unwrap().to_string();
    let b = join(f, "b-tok", "claude-sonnet", "builder", &format!("{tag}-jb"));
    f.engine
        .claim_next(&b, Some(&rec_id), &format!("{tag}-claim"))
        .unwrap();
    let head = git(&f.repo, &["rev-parse", "HEAD"]);
    f.engine
        .submit(
            &b,
            &step_id,
            &head,
            r#"{"check":"cargo test","exit_code":0}"#,
            &format!("{tag}-submit"),
        )
        .unwrap();
    let r = join(f, "r-tok", "gpt-5", "reviewer", &format!("{tag}-jr"));
    f.engine
        .verify(
            &r,
            &step_id,
            "accept",
            Some("ok"),
            None,
            None,
            &format!("{tag}-verify"),
        )
        .unwrap();
    (rec_id, step_id)
}

/// Builds the flow up to the landing request and checks the run is waiting.
fn waiting_to_land(f: &F, tag: &str) -> (String, String) {
    let (rec_id, step_id) = accepted_step(f, tag);
    let lander = join(f, "l-tok", "claude-sonnet", "lander", &format!("{tag}-jl"));
    let read = f.engine.read_item(&lander, &rec_id).unwrap();
    assert_eq!(
        read.json_field("landing_step_id").as_str(),
        Some(step_id.as_str()),
        "read_item names the step to land"
    );
    (rec_id, step_id)
}

fn code_of(e: EngineError) -> String {
    match e {
        EngineError::Tool(t) => t.code,
        other @ EngineError::Store(_) => panic!("expected a tool refusal, got {other:?}"),
    }
}

fn proof<'a>(step_id: &'a str, trunk_sha: &'a str, tree_sha: &'a str) -> LandingProof<'a> {
    LandingProof {
        step_id,
        trunk_sha,
        tree_sha,
        check_command: "make check",
        check_exit_code: 0,
        result: "landed",
        detail: None,
    }
}

fn run_state(f: &F, rec_id: &str) -> String {
    let rec = f.store.get_record(rec_id).unwrap();
    let steps = f.store.list_steps_for_record(&rec.id).unwrap();
    let run_id = steps.first().unwrap().run_id.clone();
    f.store.get_run(&run_id).unwrap().state
}

#[test]
fn landing_records_exact_tree() {
    let f = fixture("exact");
    let (rec_id, step_id) = waiting_to_land(&f, "exact");
    let lander = join(&f, "l-tok", "claude-sonnet", "lander", "exact-jl2");
    f.engine
        .landing_acquire(&lander, &rec_id, "main", "exact-acq")
        .unwrap();
    let trunk_sha = git(&f.repo, &["rev-parse", "HEAD"]);
    let tree_sha = git(&f.repo, &["rev-parse", "HEAD^{tree}"]);
    let lr = f
        .engine
        .landing_record(
            &lander,
            &proof(&step_id, &trunk_sha, &tree_sha),
            "exact-rec",
        )
        .unwrap();
    assert_eq!(lr.json_field("status").as_str(), Some("landed"));
    assert_eq!(f.store.get_record(&rec_id).unwrap().status, "landed");
    assert_eq!(run_state(&f, &rec_id), "done");
    let lease = f
        .store
        .get_landing_lease("default", "main")
        .unwrap()
        .unwrap();
    assert!(lease.holder_session.is_none(), "landing releases the lease");
    let retry = f
        .engine
        .landing_record(&lander, &proof(&step_id, "HEAD", "HEAD"), "exact-rec")
        .unwrap();
    assert_eq!(retry, lr);
    let another = join(&f, "l-tok", "gpt-5", "lander", "exact-jl3");
    let (another_record, _) = waiting_to_land(&f, "exact-next");
    f.engine
        .landing_acquire(&another, &another_record, "main", "exact-next-acq")
        .unwrap();
}

#[test]
fn landing_refuses_tree_mismatch() {
    let f = fixture("tree");
    let (rec_id, step_id) = waiting_to_land(&f, "tree");
    let lander = join(&f, "l-tok", "claude-sonnet", "lander", "tree-jl2");
    f.engine
        .landing_acquire(&lander, &rec_id, "main", "tree-acq")
        .unwrap();
    let trunk_sha = git(&f.repo, &["rev-parse", "HEAD"]);
    let wrong_tree = "0123456789abcdef0123456789abcdef01234567";
    let e = f
        .engine
        .landing_record(
            &lander,
            &proof(&step_id, &trunk_sha, wrong_tree),
            "tree-rec",
        )
        .unwrap_err();
    assert_eq!(code_of(e), "tree_mismatch");
    assert_eq!(run_state(&f, &rec_id), "awaiting_landing");
    assert_eq!(f.store.get_record(&rec_id).unwrap().status, "open");
}

#[test]
fn landing_refuses_unreachable_sha() {
    let f = fixture("unreach");
    let (rec_id, step_id) = waiting_to_land(&f, "unreach");
    let lander = join(&f, "l-tok", "claude-sonnet", "lander", "unreach-jl2");
    f.engine
        .landing_acquire(&lander, &rec_id, "main", "unreach-acq")
        .unwrap();
    // A commit on a side branch that trunk does not contain.
    git(&f.repo, &["checkout", "-q", "-b", "side"]);
    let side_sha = commit(&f.repo, "side only");
    let side_tree = git(&f.repo, &["rev-parse", "HEAD^{tree}"]);
    git(&f.repo, &["checkout", "-q", "main"]);
    let e = f
        .engine
        .landing_record(
            &lander,
            &proof(&step_id, &side_sha, &side_tree),
            "unreach-rec",
        )
        .unwrap_err();
    assert_eq!(code_of(e), "unreachable_sha");
    // A well-formed sha that does not exist at all.
    let missing = "1".repeat(40);
    let e = f
        .engine
        .landing_record(
            &lander,
            &proof(&step_id, &missing, &missing),
            "unreach-rec2",
        )
        .unwrap_err();
    assert_eq!(code_of(e), "unreachable_sha");
    assert_eq!(run_state(&f, &rec_id), "awaiting_landing");
}

#[test]
fn landing_rejects_non_hex_sha() {
    let f = fixture("hex");
    let (rec_id, step_id) = waiting_to_land(&f, "hex");
    let lander = join(&f, "l-tok", "claude-sonnet", "lander", "hex-jl2");
    f.engine
        .landing_acquire(&lander, &rec_id, "main", "hex-acq")
        .unwrap();
    let good = git(&f.repo, &["rev-parse", "HEAD"]);
    let bad: [String; 7] = [
        "HEAD".into(),
        "main".into(),
        good[..12].into(),
        "A".repeat(40),
        "g".repeat(40),
        "a".repeat(65),
        "--upload-pack=/bin/false".into(),
    ];
    for (n, sha) in bad.iter().enumerate() {
        let e = f
            .engine
            .landing_record(&lander, &proof(&step_id, sha, &good), &format!("hex-{n}"))
            .unwrap_err();
        assert_eq!(code_of(e), "bad_sha", "trunk_sha {sha:?}");
        let e = f
            .engine
            .landing_record(&lander, &proof(&step_id, &good, sha), &format!("hext-{n}"))
            .unwrap_err();
        assert_eq!(code_of(e), "bad_sha", "tree_sha {sha:?}");
    }
    assert_eq!(run_state(&f, &rec_id), "awaiting_landing");
}

#[test]
fn landing_refuses_wrong_check() {
    let f = fixture("check");
    let (rec_id, step_id) = waiting_to_land(&f, "check");
    let lander = join(&f, "l-tok", "claude-sonnet", "lander", "check-jl2");
    f.engine
        .landing_acquire(&lander, &rec_id, "main", "check-acq")
        .unwrap();
    let trunk_sha = git(&f.repo, &["rev-parse", "HEAD"]);
    let tree_sha = git(&f.repo, &["rev-parse", "HEAD^{tree}"]);
    let mut p = proof(&step_id, &trunk_sha, &tree_sha);
    p.check_command = "true";
    let e = f
        .engine
        .landing_record(&lander, &p, "check-rec")
        .unwrap_err();
    assert_eq!(code_of(e), "check_mismatch");
    p.check_command = "make check";
    p.check_exit_code = 1;
    let e = f
        .engine
        .landing_record(&lander, &p, "check-rec2")
        .unwrap_err();
    assert_eq!(code_of(e), "check_failed");
}

#[test]
fn conflict_reopens_item_with_failure() {
    let f = fixture("conflict");
    let (rec_id, step_id) = waiting_to_land(&f, "conflict");
    let lander = join(&f, "l-tok", "claude-sonnet", "lander", "conflict-jl2");
    f.engine
        .landing_acquire(&lander, &rec_id, "main", "conflict-acq")
        .unwrap();
    let hostile = format!("<img onerror=canary>\0\u{001b}{}", "x".repeat(100 * 1024));
    let expected: String = hostile.chars().take(2048).collect();
    let mut p = proof(&step_id, "", "");
    p.result = "conflict";
    p.detail = Some(&hostile);
    let cr = f
        .engine
        .landing_record(&lander, &p, "conflict-rec")
        .unwrap();
    assert_eq!(cr.json_field("landing_conflicts").as_i64(), Some(1));
    let step = f.store.get_step(&step_id).unwrap();
    assert_eq!(step.state, "queued");
    assert_eq!(step.attempt, 1);
    assert_eq!(run_state(&f, &rec_id), "running");
    let lease = f
        .store
        .get_landing_lease("default", "main")
        .unwrap()
        .unwrap();
    assert!(lease.holder_session.is_none());
    let read = f.engine.read_item(&lander, &rec_id).unwrap();
    let failures = read.json_field("landing_failures");
    let first = failures.as_array().unwrap().first().unwrap();
    assert_eq!(
        first.get("failure").and_then(|v| v.as_str()),
        Some(expected.as_str())
    );
    assert_eq!(
        first.get("step_id").and_then(|v| v.as_str()),
        Some(step_id.as_str())
    );
}

#[test]
fn landing_lease_is_exclusive() {
    let f = fixture("lease");
    let (rec_id, step_id) = waiting_to_land(&f, "lease");
    let l1 = join(&f, "l-tok", "claude-sonnet", "lander", "lease-jl1");
    let l2 = join(&f, "l-tok", "gpt-5", "lander", "lease-jl2");
    f.engine
        .landing_acquire(&l1, &rec_id, "main", "lease-a1")
        .unwrap();
    let e = f
        .engine
        .landing_acquire(&l2, &rec_id, "main", "lease-a2")
        .unwrap_err();
    assert_eq!(code_of(e), "landing_lease_held");
    let trunk_sha = git(&f.repo, &["rev-parse", "HEAD"]);
    let tree_sha = git(&f.repo, &["rev-parse", "HEAD^{tree}"]);
    // A session that does not hold the lease cannot record.
    let e = f
        .engine
        .landing_record(&l2, &proof(&step_id, &trunk_sha, &tree_sha), "lease-r2")
        .unwrap_err();
    assert_eq!(code_of(e), "not_lease_holder");
    // The holder's lease runs out: the record is refused and the lease can be taken.
    f.clock.advance(31 * 60);
    let e = f
        .engine
        .landing_record(&l1, &proof(&step_id, &trunk_sha, &tree_sha), "lease-r1")
        .unwrap_err();
    assert_eq!(code_of(e), "lease_expired");
    f.engine
        .landing_acquire(&l2, &rec_id, "main", "lease-a3")
        .unwrap();
    f.engine
        .landing_record(&l2, &proof(&step_id, &trunk_sha, &tree_sha), "lease-r3")
        .unwrap();
    assert_eq!(run_state(&f, &rec_id), "done");
}

#[test]
fn racing_sessions_get_only_one_lease() {
    let f = fixture("race");
    let (record, _) = waiting_to_land(&f, "race");
    let first = join(&f, "l-tok", "claude-sonnet", "lander", "race-1");
    let second = join(&f, "l-tok", "gpt-5", "lander", "race-2");
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let contenders = [(&first, "race-acq-1"), (&second, "race-acq-2")].map(|(id, key)| {
            let (barrier, engine, record) = (&barrier, &f.engine, &record);
            scope.spawn(move || {
                barrier.wait();
                engine.landing_acquire(id, record, "main", key)
            })
        });
        let [first, second] = contenders.map(|contender| contender.join().unwrap());
        let error = match (first, second) {
            (Ok(_), Err(error)) | (Err(error), Ok(_)) => error,
            results => panic!("expected exactly one lease holder, got {results:?}"),
        };
        assert_eq!(code_of(error), "landing_lease_held");
    });
}

#[cfg(unix)]
#[test]
fn git_timeout_leaves_the_landing_unwritten() {
    let f = fixture("timeout");
    let (record, step) = waiting_to_land(&f, "timeout");
    let lander = join(&f, "l-tok", "claude-sonnet", "lander", "timeout-join");
    f.engine
        .landing_acquire(&lander, &record, "main", "timeout-acquire")
        .unwrap();
    let commit = git(&f.repo, &["rev-parse", "HEAD"]);
    let tree = git(&f.repo, &["rev-parse", "HEAD^{tree}"]);
    let fifo = f.repo.join(".git/objects/info/alternates");
    assert!(Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    let error = f
        .engine
        .landing_record(&lander, &proof(&step, &commit, &tree), "timeout-record")
        .unwrap_err();
    std::fs::remove_file(fifo).unwrap();
    assert_eq!(code_of(error), "git_timeout");
    assert!(f
        .store
        .get_event_by_key("timeout-record")
        .unwrap()
        .is_none());
    assert_eq!(f.store.get_step(&step).unwrap().state, "accepted");
    assert_eq!(run_state(&f, &record), "awaiting_landing");
    assert_eq!(
        f.store
            .get_landing_lease("default", "main")
            .unwrap()
            .unwrap()
            .holder_session,
        Some(lander)
    );
}

#[test]
fn three_conflicts_hold_the_record() {
    let f = fixture("three");
    let (rec_id, step_id) = waiting_to_land(&f, "three");
    let lander = join(&f, "l-tok", "claude-sonnet", "lander", "three-jl");
    let b = join(&f, "b-tok", "claude-sonnet", "builder", "three-jb");
    let r = join(&f, "r-tok", "gpt-5", "reviewer", "three-jr");
    for round in 1..=3 {
        f.engine
            .landing_acquire(&lander, &rec_id, "main", &format!("three-acq{round}"))
            .unwrap();
        let zeros = "0".repeat(40);
        let mut p = proof(&step_id, &zeros, &zeros);
        p.result = "conflict";
        p.detail = Some("conflict");
        let cr = f
            .engine
            .landing_record(&lander, &p, &format!("three-c{round}"))
            .unwrap();
        assert_eq!(
            cr.json_field("landing_conflicts").as_i64(),
            Some(i64::from(round))
        );
        if round < 3 {
            // The builder reworks the step; the reviewer accepts; the run waits to land again.
            f.engine
                .claim_next(&b, Some(&rec_id), &format!("three-claim{round}"))
                .unwrap();
            let head = git(&f.repo, &["rev-parse", "HEAD"]);
            let new_head = commit(&f.repo, &format!("rework {round}"));
            assert_ne!(head, new_head);
            f.engine
                .submit(
                    &b,
                    &step_id,
                    &new_head,
                    r#"{"check":"cargo test","exit_code":0}"#,
                    &format!("three-sub{round}"),
                )
                .unwrap();
            f.engine
                .verify(
                    &r,
                    &step_id,
                    "accept",
                    Some("ok"),
                    None,
                    None,
                    &format!("three-v{round}"),
                )
                .unwrap();
            assert_eq!(run_state(&f, &rec_id), "awaiting_landing");
        }
    }
    let hold = f
        .store
        .get_hold(&rec_id)
        .unwrap()
        .expect("hold after three conflicts");
    assert_eq!(hold.reason, "landing_conflicts");
    assert_eq!(run_state(&f, &rec_id), "held");
    // Releasing the hold gives the step fresh tries and the run runs again.
    f.engine.release(&rec_id, "three-rel").unwrap();
    assert_eq!(run_state(&f, &rec_id), "running");
}

#[test]
fn full_pipeline_lands_on_the_real_repository() {
    let f = fixture("full");
    let (rec_id, step_id) = waiting_to_land(&f, "full");
    let lander = join(&f, "l-tok", "claude-sonnet", "lander", "full-jl2");
    f.engine
        .landing_acquire(&lander, &rec_id, "main", "full-acq")
        .unwrap();
    let trunk_sha = git(&f.repo, &["rev-parse", "HEAD"]);
    let tree_sha = git(&f.repo, &["rev-parse", "HEAD^{tree}"]);
    f.engine
        .landing_record(&lander, &proof(&step_id, &trunk_sha, &tree_sha), "full-rec")
        .unwrap();
    let rec = f.store.get_record(&rec_id).unwrap();
    let fields: serde_json::Value = serde_json::from_str(&rec.fields_json).unwrap();
    assert_eq!(
        fields.get("landed_commit").and_then(|v| v.as_str()),
        Some(trunk_sha.as_str())
    );
}

#[tokio::test]
async fn landing_proof_round_trip_through_real_daemon() {
    use serde_json::{json, Value};
    use tokio::io::AsyncBufReadExt as _;

    let f = fixture("daemon");
    let (record, step) = waiting_to_land(&f, "daemon");
    let session = join(&f, "l-tok", "claude-sonnet", "lander", "daemon-lander");
    git(&f.repo, &["branch", "release-trunk"]);
    let home = f.root.0.join("home");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(home.join(".hboard/daemon.yaml"), format!(
        "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: release-trunk\n    adapter: sqlite\n    db_path: {}\n",
        f.repo.display(), f.repo.join("board.db").display()
    )).unwrap();
    let mut daemon = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .current_dir(&f.repo)
        .env("HOME", home)
        .env("HBOARD_EXPERIMENTAL", "1")
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut output = tokio::io::BufReader::new(daemon.stdout.take().unwrap());
    let mut line = String::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        output.read_line(&mut line),
    )
    .await
    .unwrap()
    .unwrap();
    let address = line.trim().strip_prefix("listening on ").unwrap();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .unwrap();
    let acquired: Value = client
        .post(format!("http://{address}/v1/call/landing_acquire"))
        .bearer_auth("l-tok")
        .json(&json!({"session_id": session, "record_id": record}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        acquired.pointer("/result/trunk").and_then(Value::as_str),
        Some("release-trunk"),
        "{acquired}"
    );
    let trunk_sha = git(&f.repo, &["rev-parse", "HEAD"]);
    let tree_sha = git(&f.repo, &["rev-parse", "HEAD^{tree}"]);
    let landed: Value = client.post(format!("http://{address}/v1/call/landing_record"))
        .bearer_auth("l-tok")
        .json(&json!({"session_id": session, "step_id": step, "trunk_sha": trunk_sha,
          "tree_sha": tree_sha, "check": {"command": "make check", "exit_code": 0}, "result": "landed"}))
        .send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
    assert_eq!(
        landed.pointer("/result/status").and_then(Value::as_str),
        Some("landed"),
        "{landed}"
    );
    assert_eq!(f.store.get_record(&record).unwrap().status, "landed");
    daemon.kill().await.unwrap();
}
