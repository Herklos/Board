//! H1 crash safety, proven by killing the real daemon process.
//!
//! `crash_matrix`: for every failpoint, spawn the real binary with
//! `HBOARD_FAILPOINT`=<name>, drive a scripted sequence until the process
//! aborts, restart a fresh daemon on the same database, then assert:
//! PRAGMA `integrity_check` is ok, the H4 invariants hold, and a retry of the
//! aborted call with the same idempotency key leaves exactly one effect.
//!
//! `sigkill_at_random_times`: 20 seeded runs, SIGKILL at a random delay during
//! a scripted sequence, same assertions after restart.
//!
//! Only compiled with `--features failpoints`; the production build has no
//! failpoint code path (proven by `h1_nofailpoints.rs`).

#![cfg(feature = "failpoints")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

use hboard::JsonField;
use hboard_core::store::Store;
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

const FAILPOINTS: &[&str] = &[
    "file_mid",
    "start_run_mid",
    "claim_next_mid",
    "ask_mid",
    "submit_mid",
    "request_approval_mid",
    "decide_mid",
    "verify_mid",
    "tick_mid",
    // "after commit, before the HTTP response" lives in the HTTP layer only
    // (call_tool), otherwise internal transactions at daemon startup would
    // abort before the server even listens.
    "http_after_commit",
];

const EV_OK: &str = r#"{"check":"cargo test --workspace","exit_code":0}"#;

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-h1-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let to = dst.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
}

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

struct Daemon {
    child: Child,
    home: PathBuf,
    // Kept so the project directory stays beside the child for the test.
    #[expect(
        dead_code,
        reason = "the path is owned here so the fixture outlives the child"
    )]
    proj: PathBuf,
    addr: String,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn write_home(home: &Path, proj: &Path, sweep_secs: u64, lease_minutes: i64) -> PathBuf {
    copy_dir(&repo_root().join(".hboard"), &proj.join(".hboard"));
    let db = proj.join("board.db");
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nsweep_interval_secs: {}\nlease_build_minutes: {}\nshutdown_grace_seconds: 5\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            sweep_secs,
            lease_minutes,
            proj.display(),
            db.display()
        ),
    )
    .unwrap();
    db
}

/// Spawn the daemon; `failpoint` sets `HBOARD_FAILPOINT` for the child.
fn spawn(home: &Path, proj: &Path, failpoint: Option<&str>) -> Daemon {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_hboard"));
    cmd.arg("daemon")
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(proj)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(fp) = failpoint {
        cmd.env("HBOARD_FAILPOINT", fp);
    }
    let mut child = cmd.spawn().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(
        line.starts_with("listening on "),
        "first stdout line: {line:?}"
    );
    Daemon {
        child,
        home: home.to_path_buf(),
        proj: proj.to_path_buf(),
        addr: line
            .trim()
            .strip_prefix("listening on ")
            .unwrap()
            .to_string(),
    }
}

fn run_cli(home: &Path, cwd: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .current_dir(cwd)
        .output()
        .unwrap();
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

fn field<'a>(stdout: &'a str, prefix: &str) -> &'a str {
    stdout
        .lines()
        .find_map(|l| l.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("no '{prefix}' line in: {stdout}"))
}

fn tokens(home: &Path, proj: &Path) -> (String, String) {
    let b = run_cli(
        home,
        proj,
        &[
            "token",
            "create",
            "--role",
            "builder",
            "--machine",
            "m-a",
            "--project",
            "default",
        ],
    )
    .unwrap();
    let r = run_cli(
        home,
        proj,
        &[
            "token",
            "create",
            "--role",
            "reviewer",
            "--machine",
            "m-b",
            "--project",
            "default",
        ],
    )
    .unwrap();
    (
        field(&b, "token: ").to_string(),
        field(&r, "token: ").to_string(),
    )
}

/// One tool call; None means the transport died (the daemon aborted).
async fn call_maybe(
    client: &reqwest::Client,
    base: &str,
    tool: &str,
    token: &str,
    key: &str,
    body: serde_json::Value,
) -> Option<(u16, serde_json::Value)> {
    let resp = client
        .post(format!("{base}/v1/call/{tool}"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Idempotency-Key", key)
        .json(&body)
        .send()
        .await
        .ok()?;
    let status = resp.status().as_u16();
    let v: serde_json::Value = resp.json().await.ok()?;
    Some((status, v))
}

async fn call_ok(
    client: &reqwest::Client,
    base: &str,
    tool: &str,
    token: &str,
    key: &str,
    body: serde_json::Value,
) -> serde_json::Value {
    let (status, v) = call_maybe(client, base, tool, token, key, body)
        .await
        .unwrap_or_else(|| panic!("tool {tool} transport died"));
    assert_eq!(status, 200, "tool {tool} status {status}: {v}");
    assert_eq!(v.json_field("ok"), true, "tool {tool} failed: {v}");
    v.json_field("result").clone()
}

/// File one item over HTTP with a fixed idempotency key (UI cookie).
async fn file_item(
    client: &reqwest::Client,
    base: &str,
    home: &Path,
    key: &str,
) -> Option<(u16, serde_json::Value)> {
    let secret = std::fs::read_to_string(home.join(".hboard/ui-secret"))
        .unwrap()
        .trim()
        .to_string();
    let resp = client
        .post(format!("{base}/v1/records?project=default"))
        .header("Cookie", format!("hboard_ui={secret}"))
        .header("Idempotency-Key", key)
        .json(&serde_json::json!({
            "kind": "task", "title": "T", "criterion": "[test] x",
            "workflow": "coding-task", "cited": "", "source": "default#src"
        }))
        .send()
        .await
        .ok()?;
    let status = resp.status().as_u16();
    let v: serde_json::Value = resp.json().await.ok()?;
    Some((status, v))
}

fn summary_hash(summary: &str) -> String {
    let mut h = Sha256::new();
    h.update(summary.as_bytes());
    hex::encode(h.finalize())
}

/// Decide an approval through the UI-cookie endpoint.
async fn decide(
    client: &reqwest::Client,
    base: &str,
    home: &Path,
    approval_id: &str,
    summary: &str,
) -> Option<(u16, serde_json::Value)> {
    let secret = std::fs::read_to_string(home.join(".hboard/ui-secret"))
        .unwrap()
        .trim()
        .to_string();
    let resp = client
        .post(format!(
            "{base}/v1/approvals/{approval_id}/decide?project=default"
        ))
        .header("Cookie", format!("hboard_ui={secret}"))
        .json(&serde_json::json!({
            "decision": "approve", "note": "ok", "summary_hash": summary_hash(summary)
        }))
        .send()
        .await
        .ok()?;
    let status = resp.status().as_u16();
    let v: serde_json::Value = resp.json().await.ok()?;
    Some((status, v))
}

fn alive(d: &mut Daemon) -> bool {
    d.child.try_wait().unwrap().is_none()
}

/// Wait until the child exits (the failpoint aborted it); returns the status.
fn wait_abort(d: &mut Daemon, timeout_ms: u64) -> std::process::ExitStatus {
    let start = std::time::Instant::now();
    loop {
        if let Some(st) = d.child.try_wait().unwrap() {
            return st;
        }
        assert!(
            start.elapsed().as_millis() < u128::from(timeout_ms),
            "daemon did not abort within {timeout_ms} ms"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn assert_db_sound(db: &Path) {
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    let ic = store.integrity_check().unwrap();
    assert_eq!(ic, "ok", "integrity_check after crash: {ic}");
    let violations = hboard_core::testing::check_invariants(&store, "default");
    assert!(
        violations.is_empty(),
        "invariant violations: {violations:?}"
    );
}

fn events_with_key(db: &Path, key: &str) -> i64 {
    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
    let mut n = 0i64;
    let mut since = 0i64;
    loop {
        let batch = store.list_events_since("default", since).unwrap();
        if batch.is_empty() {
            break;
        }
        since = batch.last().unwrap().seq + 1;
        n += i64::try_from(
            batch
                .iter()
                .filter(|e| e.idempotency_key.as_deref() == Some(key))
                .count(),
        )
        .expect("count fits");
    }
    n
}

/// The scripted sequence. Returns the name of the call that aborted the
/// daemon ("tick" for the sweeper), plus the data needed to retry it.
#[expect(
    clippy::too_many_lines,
    reason = "the abort script is one sequence that must stay in order"
)]
async fn drive_until_abort(
    d: &mut Daemon,
    b_tok: &str,
    r_tok: &str,
    client: &reqwest::Client,
    fp: &str,
) -> (String, String, serde_json::Value, Option<String>) {
    let base = format!("http://{}", d.addr);
    let home = d.home.clone();
    // 1. file
    let fr = file_item(client, &base, &home, "file-1").await;
    if fr.is_none() || !alive(d) {
        let st = wait_abort(d, 5000);
        assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
        return ("file".into(), "file-1".into(), serde_json::json!({}), None);
    }
    let (st, fv) = fr.unwrap();
    assert!(
        st == 200 && fv.json_field("ok") == true,
        "file failed: {fv}"
    );
    let rec_id = fv
        .json_field("result")
        .json_field("record_id")
        .as_str()
        .unwrap()
        .to_string();
    // 2. join builder
    let jb = call_maybe(
        client,
        &base,
        "join",
        b_tok,
        "jb",
        serde_json::json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}),
    )
    .await;
    if jb.is_none() || !alive(d) {
        let st = wait_abort(d, 5000);
        assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
        return (
            "join".into(),
            "jb".into(),
            serde_json::json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}),
            None,
        );
    }
    let sid_b = jb
        .unwrap()
        .1
        .json_field("result")
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    // 3. claim
    let cr = call_maybe(
        client,
        &base,
        "claim_next",
        b_tok,
        "cb",
        serde_json::json!({"session_id": sid_b, "record_id": rec_id}),
    )
    .await;
    if cr.is_none() || !alive(d) {
        let st = wait_abort(d, 5000);
        assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
        return (
            "claim_next".into(),
            "cb".into(),
            serde_json::json!({"session_id": sid_b, "record_id": rec_id}),
            None,
        );
    }
    let step_id = cr
        .unwrap()
        .1
        .json_field("result")
        .json_field("step_id")
        .as_str()
        .unwrap()
        .to_string();
    if fp == "tick_mid" {
        // Leave the step leased with an instantly expired lease; the
        // sweeper aborts on its next pass.
        let st = wait_abort(d, 20000);
        assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
        return ("tick".into(), "sweep".into(), serde_json::json!({}), None);
    }
    if fp == "ask_mid" {
        let ask_body = serde_json::json!({
            "session_id": sid_b,
            "step_id": step_id,
            "question": "which file?"
        });
        let asked = call_maybe(client, &base, "ask", b_tok, "ask1", ask_body.clone()).await;
        if asked.is_none() || !alive(d) {
            let st = wait_abort(d, 5000);
            assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
            return ("ask".into(), "ask1".into(), ask_body, None);
        }
        panic!("ask_mid did not abort the daemon");
    }
    // 4. request_approval (holder of the leased step)
    let ra = call_maybe(
        client,
        &base,
        "request_approval",
        b_tok,
        "ra",
        serde_json::json!({"session_id": sid_b, "step_id": step_id, "summary": "spec rows"}),
    )
    .await;
    if ra.is_none() || !alive(d) {
        let st = wait_abort(d, 5000);
        assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
        return (
            "request_approval".into(),
            "ra".into(),
            serde_json::json!({"session_id": sid_b, "step_id": step_id, "summary": "spec rows"}),
            None,
        );
    }
    let (st, rav) = ra.unwrap();
    assert!(
        st == 200 && rav.json_field("ok") == true,
        "request_approval: {rav}"
    );
    let approval_id = rav
        .json_field("result")
        .json_field("approval_id")
        .as_str()
        .unwrap()
        .to_string();
    // 5. decide through the UI
    let dr = decide(client, &base, &home, &approval_id, "spec rows").await;
    if dr.is_none() || !alive(d) {
        let st = wait_abort(d, 5000);
        assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
        return (
            "decide".into(),
            "decide".into(),
            serde_json::json!({}),
            Some(approval_id),
        );
    }
    let (st, dv) = dr.unwrap();
    assert!(st == 200 && dv.json_field("ok") == true, "decide: {dv}");
    // After decide, the step moved on; re-claim for submit.
    let cr2 = call_maybe(
        client,
        &base,
        "claim_next",
        b_tok,
        "cb2",
        serde_json::json!({"session_id": sid_b, "record_id": rec_id}),
    )
    .await;
    if cr2.is_none() || !alive(d) {
        let st = wait_abort(d, 5000);
        assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
        return (
            "claim_next".into(),
            "cb2".into(),
            serde_json::json!({"session_id": sid_b, "record_id": rec_id}),
            None,
        );
    }
    let step2 = cr2
        .unwrap()
        .1
        .json_field("result")
        .json_field("step_id")
        .as_str()
        .unwrap()
        .to_string();
    // 6. submit
    let sr = call_maybe(
        client,
        &base,
        "submit",
        b_tok,
        "sb",
        serde_json::json!({"session_id": sid_b, "step_id": step2, "commit": "aaa111", "evidence": EV_OK}),
    )
    .await;
    if sr.is_none() || !alive(d) {
        let st = wait_abort(d, 5000);
        assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
        return (
            "submit".into(),
            "sb".into(),
            serde_json::json!({"session_id": sid_b, "step_id": step2, "commit": "aaa111", "evidence": EV_OK}),
            None,
        );
    }
    let (st, sv) = sr.unwrap();
    assert!(st == 200 && sv.json_field("ok") == true, "submit: {sv}");
    // 7. reviewer join + claim + verify
    let jr = call_maybe(
        client,
        &base,
        "join",
        r_tok,
        "jr",
        serde_json::json!({"harness":"codex","model":"gpt-5","team":"implementation","role":"reviewer"}),
    )
    .await;
    if jr.is_none() || !alive(d) {
        let st = wait_abort(d, 5000);
        assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
        return (
            "join".into(),
            "jr".into(),
            serde_json::json!({"harness":"codex","model":"gpt-5","team":"implementation","role":"reviewer"}),
            None,
        );
    }
    let sid_r = jr
        .unwrap()
        .1
        .json_field("result")
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string();
    let cr3 = call_maybe(
        client,
        &base,
        "claim_next",
        r_tok,
        "cr",
        serde_json::json!({"session_id": sid_r, "record_id": rec_id}),
    )
    .await;
    if cr3.is_none() || !alive(d) {
        let st = wait_abort(d, 5000);
        assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
        return (
            "claim_next".into(),
            "cr".into(),
            serde_json::json!({"session_id": sid_r, "record_id": rec_id}),
            None,
        );
    }
    let (st, cv) = cr3.unwrap();
    assert!(
        st == 200 && cv.json_field("ok") == true,
        "claim reviewer: {cv}"
    );
    let vr = call_maybe(
        client,
        &base,
        "verify",
        r_tok,
        "vr",
        serde_json::json!({"session_id": sid_r, "step_id": step2, "commit": "aaa111", "decision": "accept", "note": "lgtm"}),
    )
    .await;
    if vr.is_none() || !alive(d) {
        let st = wait_abort(d, 5000);
        assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
        return (
            "verify".into(),
            "vr".into(),
            serde_json::json!({"session_id": sid_r, "step_id": step2, "commit": "aaa111", "decision": "accept", "note": "lgtm"}),
            None,
        );
    }
    let (st, vv) = vr.unwrap();
    assert!(st == 200 && vv.json_field("ok") == true, "verify: {vv}");
    // 8. tick: the sweeper aborts on the next pass (lease_build_minutes: 0
    // makes every lease expire immediately).
    let st = wait_abort(d, 20000);
    assert!(st.code().is_none(), "expected abort by signal, got {st:?}");
    ("tick".into(), "sweep".into(), serde_json::json!({}), None)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[expect(
    clippy::too_many_lines,
    reason = "the crash matrix walks every failpoint in one test"
)]
async fn crash_matrix() {
    tokio::time::timeout(std::time::Duration::from_secs(600), async {
        for fp in FAILPOINTS {
            let tag = fp.replace('_', "-");
            let home = temp_dir(&format!("{tag}-home"));
            let proj = temp_dir(&format!("{tag}-proj"));
            // Only the tick failpoint needs a fast sweeper and an instantly
            // expiring lease; otherwise the sweeper would evict the lease
            // before the retry.
            let (sweep, lease_min) = if *fp == "tick_mid" { (1, 0) } else { (60, 120) };
            let db = write_home(&home, &proj, sweep, lease_min);
            let (b_tok, r_tok) = tokens(&home, &proj);
            let mut d = spawn(&home, &proj, Some(fp));
            let client = reqwest::Client::new();
            let (aborted, key, body, approval_id) =
                drive_until_abort(&mut d, &b_tok, &r_tok, &client, fp).await;
            assert!(!alive(&mut d), "{fp}: daemon still alive after {aborted}");
            drop(d);
            // Restart a clean daemon on the same database and prove soundness.
            let d2 = spawn(&home, &proj, None);
            assert_db_sound(&db);
            let base = format!("http://{}", d2.addr);
            // Retry the aborted call with the same idempotency key.
            match aborted.as_str() {
                "file" => {
                    let r = file_item(&client, &base, &home, &key).await.unwrap();
                    assert_eq!(r.0, 200, "file retry: {:?}", r.1);
                    assert_eq!(r.1.json_field("ok"), true);
                    assert_eq!(events_with_key(&db, &key), 1, "{fp}: one file event");
                    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
                    let recs = store
                        .list_records(&hboard_core::store::RecordFilter::default())
                        .unwrap();
                    assert_eq!(
                        recs.iter().filter(|r| r.project == "default").count(),
                        1,
                        "{fp}: exactly one record after retry"
                    );
                }
                "decide" => {
                    // Mid-transaction abort rolls back, so the retry succeeds
                    // fresh; an after-commit abort would give a typed conflict
                    // (the HTTP decide key is per request since B7). Either way
                    // the approval is decided exactly once.
                    let r = decide(&client, &base, &home, &approval_id.unwrap(), "spec rows")
                        .await
                        .unwrap();
                    let decided_ok = r.0 == 200 && r.1.json_field("ok") == true;
                    let conflict = r.0 == 409
                        && r.1.json_field("error").json_field("code") == "already_decided";
                    assert!(decided_ok || conflict, "{}: decide retry was {:?}", fp, r.1);
                    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
                    let aps = store.list_pending_approvals("default").unwrap();
                    assert!(aps.is_empty(), "{fp}: no pending approvals left");
                    let mut n = 0i64;
                    let mut since = 0i64;
                    loop {
                        let batch = store.list_events_since("default", since).unwrap();
                        if batch.is_empty() {
                            break;
                        }
                        since = batch.last().unwrap().seq + 1;
                        n += i64::try_from(
                            batch
                                .iter()
                                .filter(|e| e.kind == "approval_decided")
                                .count(),
                        )
                        .expect("count fits");
                    }
                    assert_eq!(n, 1, "{fp}: exactly one approval_decided event");
                }
                "tick" => {
                    // Wait until the sweeper has written its sweep event, with
                    // the same deterministic sweep key after the restart: still
                    // exactly one. F3: poll instead of a fixed sleep before the
                    // count assertion — a loaded box may not schedule the
                    // sweeper within any fixed delay.
                    let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
                    let mut n;
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                    loop {
                        let mut since = 0i64;
                        n = 0;
                        loop {
                            let batch = store.list_events_since("default", since).unwrap();
                            if batch.is_empty() {
                                break;
                            }
                            since = batch.last().unwrap().seq + 1;
                            n += i64::try_from(batch.iter().filter(|e| e.kind == "sweep").count())
                                .expect("count fits");
                        }
                        if n >= 1 || std::time::Instant::now() >= deadline {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    }
                    assert_db_sound(&db);
                    assert_eq!(n, 1, "{fp}: exactly one sweep event");
                }
                tool => {
                    // B8: every call authenticates the token and the session
                    // must belong to it — the reviewer's calls (jr/cr/vr)
                    // replay with the reviewer token.
                    let tok = if key == "jr" || key == "cr" || key == "vr" {
                        &r_tok
                    } else {
                        &b_tok
                    };
                    // Replay the exact aborted call with the same key: either
                    // an idempotent replay (ok) or a fresh success after the
                    // rollback — never a second effect.
                    let r = call_maybe(&client, &base, tool, tok, &key, body).await;
                    if let Some((st, v)) = r {
                        assert_eq!(st, 200, "{fp}: retry of {tool} status {st}: {v}");
                        assert_eq!(
                            v.json_field("ok"),
                            true,
                            "{fp}: retry of {tool} failed: {v}"
                        );
                    }
                    assert_eq!(
                        events_with_key(&db, &key),
                        1,
                        "{fp}: exactly one event with key {key}"
                    );
                }
            }
            assert_db_sound(&db);
            eprintln!("failpoint {fp} ok (aborted at {aborted})");
            drop(d2);
        }
    })
    .await
    .unwrap();
}

/// xorshift64* PRNG, seeded from `HBOARD_SEED` (default 42); the seed is printed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sigkill_at_random_times() {
    tokio::time::timeout(std::time::Duration::from_secs(600), async {
        let seed: u64 = std::env::var("HBOARD_SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(42);
        eprintln!("sigkill seed: {seed}");
        let mut rng = Rng(seed | 1);
        for run in 0..20 {
            let home = temp_dir(&format!("sk{run}-home"));
            let proj = temp_dir(&format!("sk{run}-proj"));
            let db = write_home(&home, &proj, 60, 120);
            let (b_tok, _r_tok) = tokens(&home, &proj);
            let mut d = spawn(&home, &proj, None);
            let client = reqwest::Client::new();
            let base = format!("http://{}", d.addr);
            let fr = file_item(&client, &base, &home, "file-1").await.unwrap();
            assert_eq!(fr.1.json_field("ok"), true, "file: {:?}", fr.1);
            let rec_id = fr.1.json_field("result").json_field("record_id").as_str().unwrap().to_string();
            let jb = call_ok(
                &client,
                &base,
                "join",
                &b_tok,
                "jb",
                serde_json::json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}),
            )
            .await;
            let sid = jb.json_field("session_id").as_str().unwrap().to_string();
            // SIGKILL at a random delay mid-sequence (after join, before claim).
            let delay_ms = rng.next() % 300;
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            let pid = d.child.id();
            let _ = Command::new("kill")
                .args(["-9", &pid.to_string()])
                .output()
                .unwrap();
            let st = d.child.wait().unwrap();
            assert!(st.code().is_none(), "expected SIGKILL, got {st:?}");
            drop(d);
            // Restart on the same database; integrity + invariants must hold.
            let d2 = spawn(&home, &proj, None);
            assert_db_sound(&db);
            let base2 = format!("http://{}", d2.addr);
            // Retry the claim with the same key: exactly one effect either way.
            let r = call_maybe(
                &client,
                &base2,
                "claim_next",
                &b_tok,
                "cb",
                serde_json::json!({"session_id": sid, "record_id": rec_id}),
            )
            .await;
            if let Some((st, v)) = r {
                assert!(st == 200, "claim retry status {st}: {v}");
            }
            assert_eq!(events_with_key(&db, "cb"), 1, "run {run}: one claim event");
            assert_db_sound(&db);
            let store = SqliteStore::open(db.to_str().unwrap()).unwrap();
            let leased = store.list_steps_by_state("default", "leased").unwrap();
            assert!(leased.len() <= 1, "run {run}: at most one leased step");
            drop(d2);
        }
    })
    .await
    .unwrap();
}
