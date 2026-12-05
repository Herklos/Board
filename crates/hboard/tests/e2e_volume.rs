#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! Work order 7, E3: volume and speed (reality scenario E). Seeds one project
//! with 10 000 records, 100 000 events, 5 000 approvals and 300 holds in one
//! transaction, starts the REAL daemon on that database file, and measures
//! p50/p95 of the read routes over loopback HTTP. Budget: p95 <= 200 ms per
//! read route. Marked #[ignore] because seeding + measuring exceeds the gate's
//! 60 s budget; run it with `bash scripts/e2e.sh`.

use hboard::JsonField;
use hboard_core::store::{Approval, Event, Hold, Record, Step, Store};
use hboard_sqlite::SqliteStore;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Fixture guard: removes the temp dir on drop, also on panic (W6-1 pattern).
struct CleanDir(PathBuf);
impl Drop for CleanDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-e3-{}-{}-{}", tag, std::process::id(), n));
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

const N_RECORDS: usize = 10_000;
const N_EVENTS: usize = 100_000;
const N_APPROVALS: usize = 5_000;
const N_HOLDS: usize = 300;

fn seed(db_path: &Path, pending: usize) {
    let store = SqliteStore::open(db_path.to_str().unwrap()).unwrap();
    store
        .transact(&mut |tx| {
            for i in 0..N_RECORDS {
                let rec = Record {
                    id: format!("default#r{i}"),
                    project: "default".into(),
                    kind: "task".into(),
                    status: if i % 10 == 0 { "done" } else { "open" }.into(),
                    fields_json: format!(r#"{{"title":"Record {i}"}}"#),
                    links_json: "[]".into(),
                    team: None,
                    workflow: Some("coding-task".into()),
                    run_id: None,
                    frozen_digest: None,
                    hold_json: None,
                    version: 1,
                    created_at: "2026-06-01T00:00:00Z".into(),
                    updated_at: "2026-06-01T00:00:00Z".into(),
                    domains: Vec::new(),
                };
                tx.create_record(&rec)
                    .map_err(|e| json!(format!("{e:?}")))?;
            }
            for i in 0..N_EVENTS {
                let ev = Event {
                    seq: 0, // assigned by the store
                    at: "2026-06-01T00:00:00Z".into(),
                    project: "default".into(),
                    record_id: Some(format!("default#r{}", i % N_RECORDS)),
                    step_id: None,
                    session_id: None,
                    kind: "note".into(),
                    idempotency_key: Some(format!("k{i}")),
                    result_json: None,
                };
                tx.append_event(&ev).map_err(|e| json!(format!("{e:?}")))?;
            }
            for i in 0..N_APPROVALS {
                let step_id = format!("s{i}");
                tx.create_step(&Step {
                    id: step_id.clone(),
                    run_id: format!("run{i}"),
                    record_id: format!("default#r{i}"),
                    flow_index: 0,
                    name: "builder.implement".into(),
                    role: "builder".into(),
                    team: "implementation".into(),
                    state: if i < pending {
                        "awaiting_approval"
                    } else {
                        "accepted"
                    }
                    .into(),
                    attempt: 1,
                    max_attempts: 3,
                    lease_owner: None,
                    lease_expires_at: None,
                    last_activity_at: None,
                    next_run_at: None,
                    commit_sha: None,
                    payload_json: None,
                })
                .map_err(|e| json!(format!("{e:?}")))?;
                let a = Approval {
                    id: format!("a{i}"),
                    step_id,
                    summary: format!("Approval {i}"),
                    summary_hash: format!("h{i}"),
                    state: if i < pending { "pending" } else { "approved" }.into(),
                    decided_by: None,
                    decided_at: None,
                    note: None,
                    created_at: Some("2026-06-01T00:00:00Z".into()),
                };
                tx.create_approval(&a)
                    .map_err(|e| json!(format!("{e:?}")))?;
            }
            for i in 0..N_HOLDS {
                let h = Hold {
                    target: format!("default#r{i}"),
                    reason: format!("hold {i}"),
                    who: "owner".into(),
                    since: "2026-06-01T00:00:00Z".into(),
                };
                tx.set_hold(&h).map_err(|e| json!(format!("{e:?}")))?;
            }
            Ok(serde_json::Value::Null)
        })
        .unwrap();
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    // f64 has no TryFrom. The bench lengths stay inside the exact integer range.
    #[expect(clippy::as_conversions, reason = "percentile ranks use real division")]
    #[expect(
        clippy::cast_precision_loss,
        reason = "bench lengths fit the f64 mantissa"
    )]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the rank is clamped into the slice"
    )]
    #[expect(
        clippy::cast_sign_loss,
        reason = "ceil of a non-negative length times p"
    )]
    let idx = ((sorted.len() as f64) * p).ceil() as usize;
    sorted.get(idx.saturating_sub(1)).copied().unwrap_or(0.0)
}

async fn sample_n(
    client: &reqwest::Client,
    cookie: &str,
    base: &str,
    path: &str,
    n: usize,
) -> Vec<f64> {
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let t = std::time::Instant::now();
        let r = client
            .get(format!("{base}{path}"))
            .header(reqwest::header::COOKIE, cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200, "GET {path}: {:?}", r.status());
        let body = r.bytes().await.unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let _: Value = serde_json::from_slice(&body).unwrap();
        out.push(ms);
    }
    out
}

#[tokio::test]
#[ignore = "E3 volume: seeding 100k events + measuring exceeds the 60 s gate budget; run with scripts/e2e.sh"]
#[expect(
    clippy::print_stdout,
    reason = "the volume table is the only record of the timings"
)]
#[expect(
    clippy::too_many_lines,
    reason = "the volume bench is one scripted sequence"
)]
async fn e3_volume_read_routes_p95_under_200ms() {
    tokio::time::timeout(std::time::Duration::from_secs(600), async {
        let home = temp_dir("vol-home");
        let _g_home = CleanDir(home.clone());
        let project = temp_dir("vol-proj");
        let _g_project = CleanDir(project.clone());
        copy_dir(&repo_root().join("examples/hboard"), &project.join(".hboard"));
        let db_path = project.join("board.db");
        let pending = std::env::var("HBOARD_E3_PENDING").map_or(N_APPROVALS, |s| s.parse().unwrap());
        assert!((1..=N_APPROVALS).contains(&pending));
        seed(&db_path, pending);
        let db_size = std::fs::metadata(&db_path).unwrap().len();
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        let daemon_yaml = format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            db_path.display()
        );
        std::fs::write(home.join(".hboard/daemon.yaml"), daemon_yaml).unwrap();
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .arg("daemon")
            .env("HOME", &home)
            .env("RUST_LOG", "off")
            .current_dir(&project)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = tokio::io::BufReader::new(stdout);
        let mut line = String::new();
        {
            use tokio::io::AsyncBufReadExt as _;
            tokio::time::timeout(std::time::Duration::from_secs(30), reader.read_line(&mut line))
                .await
                .unwrap()
                .unwrap();
        }
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt as _;
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {},
                }
            }
        });
        let base = format!("http://{}", line.trim().strip_prefix("listening on ").unwrap());
        let mut secret = String::new();
        for _ in 0..100 {
            if let Ok(s) = std::fs::read_to_string(home.join(".hboard/ui-secret")) {
                secret = s.trim().to_string();
                if !secret.is_empty() {
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let client = reqwest::Client::new();
        let r = client
            .post(format!("{base}/login"))
            .json(&json!({"secret": secret}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let cookie = r
            .headers()
            .get("set-cookie")
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();

        let n = 50;
        let routes = [
            "/v1/needs-you?project=default",
            "/v1/board?project=default&limit=100",
            "/v1/events?project=default&limit=100",
            "/v1/records/default%23r5?project=default",
            "/v1/status?project=default",
        ];
        println!("E3 route,p50_ms,p95_ms (n={n}, pending={pending}, db={db_size} bytes)");
        for path in routes {
            let mut ms = sample_n(&client, &cookie, &base, path, n).await;
            ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let p50 = percentile(&ms, 0.50);
            let p95 = percentile(&ms, 0.95);
            println!("E3 {path},{p50:.1},{p95:.1}");
            assert!(p95 <= 200.0, "E3 BUDGET MISS: {path} p95 {p95:.1} ms > 200 ms");
        }
        // Board pagination over ALL pages: every page must stay in budget.
        let mut after: Option<String> = None;
        let mut pages = 0usize;
        let mut worst = 0.0f64;
        loop {
            let mut req = client.get(format!("{}{}", base, "/v1/board?project=default&limit=500"));
            if let Some(a) = &after { req = req.query(&[("after", a)]); }
            let t = std::time::Instant::now();
            let r = req
                .header(reqwest::header::COOKIE, &cookie)
                .send()
                .await
                .unwrap();
                let ms = t.elapsed().as_secs_f64() * 1000.0;
            worst = worst.max(ms);
            assert_eq!(r.status(), 200);
            let v: Value = r.json().await.unwrap();
            pages += 1;
            after = v.json_field("next_after").as_str().map(std::string::ToString::to_string);
            if after.is_none() {
                break;
            }
        }
        println!("E3 board all pages: {pages} pages, worst {worst:.1} ms");
        assert!(worst <= 200.0, "board page p95/worst {worst:.1} ms > 200 ms");
        // WAL / db size after the run.
        let wal = std::fs::metadata(format!("{}-wal", db_path.display()))
            .map_or(0, |m| m.len());
        println!("E3 db {db_size} bytes, wal {wal} bytes");
        let _ = child.kill().await;
        let _ = child.wait().await;
    })
    .await
    .unwrap();
}
