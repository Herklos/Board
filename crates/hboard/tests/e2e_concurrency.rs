#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! Work order 7, E2: concurrency and crash. Real daemon process, real HTTP
//! concurrency, real kill -9 + restart on the same database. Seeded with an
//! in-file xorshift (no new crate); `HBOARD_SEED` overrides the seed, the seed is
//! printed on failure.

use hboard::JsonField;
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
    let d = std::env::temp_dir().join(format!("hboard-e2-{}-{}-{}", tag, std::process::id(), n));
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

/// Tiny xorshift64* PRNG, seeded; no new crate (work order 7 rule).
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
    fn below(&mut self, n: usize) -> usize {
        let width = u64::try_from(n).expect("len fits in u64");
        let drawn = self.next() % width;
        usize::try_from(drawn).expect("drawn fits in usize")
    }
    fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
    }
}

struct Fx {
    _clean: Vec<CleanDir>,
    home: PathBuf,
    project: PathBuf,
    base: String,
    secret: String,
    child: tokio::process::Child,
}

/// Spawn the daemon on an existing home/project and read its address and UI
/// secret. Shared by `Fx::spawn` and `Fx::restart`.
async fn spawn_child(home: &Path, project: &Path) -> (tokio::process::Child, String, String) {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("daemon")
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(project)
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
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            reader.read_line(&mut line),
        )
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
                Ok(_) => {}
            }
        }
    });
    assert!(line.starts_with("listening on "), "first line: {line:?}");
    let addr = line.trim().strip_prefix("listening on ").unwrap();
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
    (child, format!("http://{addr}"), secret)
}

impl Fx {
    /// Start the daemon on the existing temp HOME (first call creates it).
    async fn start(tag: &str) -> Fx {
        let home = temp_dir(&format!("{tag}-home"));
        let project = temp_dir(&format!("{tag}-proj"));
        Fx::start_in(&home, &project).await
    }

    async fn start_in(home: &Path, project: &Path) -> Fx {
        copy_dir(
            &repo_root().join("examples/hboard"),
            &project.join(".hboard"),
        );
        let db_path = project.join("board.db");
        std::fs::create_dir_all(home.join(".hboard")).unwrap();
        let daemon_yaml = format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            db_path.display()
        );
        std::fs::write(home.join(".hboard/daemon.yaml"), daemon_yaml).unwrap();
        Fx::spawn(home, project).await
    }

    async fn spawn(home: &Path, project: &Path) -> Fx {
        let (child, base, secret) = spawn_child(home, project).await;
        Fx {
            _clean: vec![
                CleanDir(home.to_path_buf()),
                CleanDir(project.to_path_buf()),
            ],
            home: home.to_path_buf(),
            project: project.to_path_buf(),
            base,
            secret,
            child,
        }
    }

    /// W8-4: SIGKILL the daemon and start a new one on the SAME home and
    /// database, keeping this fixture's cleanup guards. (Rebuilding an `Fx`
    /// with `start_in` and dropping the old one would delete the temp dirs
    /// under the running daemon.)
    async fn restart(&mut self) {
        self.kill9().await;
        let home = self.home.clone();
        let project = self.project.clone();
        let (child, base, secret) = spawn_child(&home, &project).await;
        self.child = child;
        self.base = base;
        self.secret = secret;
    }

    fn cli_ok(&self, args: &[&str]) -> String {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .args(args)
            .env("HOME", &self.home)
            .env("RUST_LOG", "off")
            .current_dir(&self.project)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "hboard {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn token(&self, role: &str, machine: &str) -> String {
        self.cli_ok(&[
            "token",
            "create",
            "--role",
            role,
            "--machine",
            machine,
            "--project",
            "default",
        ])
        .lines()
        .find_map(|l| l.strip_prefix("token: "))
        .unwrap()
        .to_string()
    }

    fn file(&self, title: &str) -> String {
        self.cli_ok(&[
            "file",
            "--url",
            &self.base,
            "--project",
            "default",
            "--kind",
            "task",
            "--title",
            title,
            "--criterion",
            "[test] x",
            "--workflow",
            "coding-task",
        ])
        .lines()
        .find_map(|l| l.strip_prefix("record: "))
        .unwrap()
        .to_string()
    }

    async fn ui(&self) -> (reqwest::Client, String) {
        let client = reqwest::Client::new();
        let r = client
            .post(format!("{}/login", self.base))
            .json(&json!({"secret": self.secret}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200, "login");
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
        (client, cookie)
    }

    async fn call(
        &self,
        client: &reqwest::Client,
        tool: &str,
        token: &str,
        key: &str,
        body: Value,
    ) -> (u16, Value) {
        let resp = client
            .post(format!("{}/v1/call/{}", self.base, tool))
            .header("Authorization", format!("Bearer {token}"))
            .header("Idempotency-Key", key)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = resp.status().as_u16();
        let v: Value = resp.json().await.unwrap();
        (status, v)
    }

    async fn get(&self, client: &reqwest::Client, cookie: &str, path: &str) -> Value {
        let r = client
            .get(format!("{}{}", self.base, path))
            .header(reqwest::header::COOKIE, cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200, "GET {path}");
        r.json().await.unwrap()
    }

    async fn kill9(&mut self) {
        let pid = self.child.id().unwrap();
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status();
        let _ = self.child.wait().await;
        // A SIGKILLed daemon leaves the db lock file behind: that is the
        // stale-lock case; the next start must recover from it.
    }
}

/// E2a: 10 sessions x 20 records claimed concurrently — every step is leased
/// exactly once (all returned step ids distinct, count == records), no lost
/// update. Seeded order shuffle; the seed is printed on failure.
#[tokio::test]
async fn e2_concurrent_claims_no_double_lease_seeded() {
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        let seed: u64 = std::env::var("HBOARD_SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(7);
        let mut fx = Fx::start("conc").await;
        let client = reqwest::Client::new();
        let n_records = 20;
        let n_sessions = 10;
        // One agent per machine (the per-agent session cap is 8): 10 tokens.
        let tokens: Vec<String> = (0..n_sessions)
            .map(|i| fx.token("builder", &format!("fleet-{i}")))
            .collect();
        for i in 0..n_records {
            fx.file(&format!("R{i}"));
        }
        // Join n_sessions sessions.
        let mut sessions = Vec::new();
        for (i, tok) in tokens.iter().enumerate() {
            let (_, v) = fx
                .call(&client, "join", tok, &format!("j{i}"), json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}))
                .await;
            assert_eq!(v.json_field("ok"), true, "join: {v}");
            sessions.push(v.json_field("result").json_field("session_id").as_str().unwrap().to_string());
        }
        // Shuffle the (session, key) claim order with the seeded PRNG.
        let mut rng = Rng(seed | 1);
        let mut claims: Vec<(String, String, String)> = (0..n_records)
            .map(|i| {
                let session = sessions.get(i % n_sessions).expect("session");
                let token = tokens.get(i % n_sessions).expect("token");
                (session.clone(), token.clone(), format!("c{i}"))
            })
            .collect();
        rng.shuffle(&mut claims);
        // Fire all claim_next calls concurrently.
        let mut handles = Vec::new();
        for (sid, tok, key) in claims {
            let client = client.clone();
            let base = fx.base.clone();
            handles.push(tokio::spawn(async move {
                let resp = client
                    .post(format!("{base}/v1/call/claim_next"))
                    .header("Authorization", format!("Bearer {tok}"))
                    .header("Idempotency-Key", key)
                    .json(&json!({"session_id": sid}))
                    .send()
                    .await
                    .unwrap();
                let v: Value = resp.json().await.unwrap();
                (v.json_field("ok").as_bool().unwrap_or(false), v.json_field("result").json_field("step_id").as_str().map(std::string::ToString::to_string))
            }));
        }
        let mut step_ids: Vec<String> = Vec::new();
        for h in handles {
            let (ok, sid) = h.await.unwrap();
            assert!(ok, "a claim failed");
            step_ids.push(sid.expect("claim ok but no step_id"));
        }
        // No double lease: every claimed step id is distinct and the total is
        // exactly the number of records (each record has one builder step).
        let mut sorted = step_ids.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            n_records,
            "double lease or lost update, seed {seed}: {} claims, {} distinct",
            step_ids.len(),
            sorted.len()
        );
        // The board shows all 20 records; events are monotonic (count >= 20).
        let (ui, cookie) = fx.ui().await;
        let board = fx.get(&ui, &cookie, "/v1/board?project=default").await;
        assert_eq!(board.json_field("records").as_array().unwrap().len(), n_records);
        let ev = fx.get(&ui, &cookie, "/v1/events?project=default&limit=100000").await;
        let n_ev = ev.json_field("events").as_array().unwrap().len();
        let seqs: Vec<i64> = ev.json_field("events")
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e.json_field("seq").as_i64().unwrap())
            .collect();
        let mut sorted_seqs = seqs.clone();
        sorted_seqs.sort_unstable();
        assert_eq!(sorted_seqs, seqs, "event seq not monotonic, seed {seed}");
        assert!(n_ev >= n_records, "events: {n_ev}");
        let () = fx.kill9().await;
    })
    .await
    .unwrap();
}

/// E2 redone (W8-4): 50 agents x 100 seeds on one daemon, SIGKILL at random
/// moments — the seeded PRNG picks a kill phase per seed (none, before
/// filing, after filing, mid-claim, after the claims) and the daemon restarts
/// on the same database each time. Invariants: within a seed every claimed
/// step id is distinct; across the whole run every claim event carries a
/// distinct step id (no step ever leased twice, even across kill -9); event
/// seq stays monotonic; needs-you and board answer after every restart.
/// Behind `#[ignore]` (> 60 s); run via `scripts/e2e.sh`. Seeds: `HBOARD_SEED`
/// (default 7) + 0..`HBOARD_E2_SEEDS` (default 100); each seed is printed on
/// failure.
#[tokio::test]
#[ignore = "W8-4: 50 agents x 100 seeds with random kill -9; run via scripts/e2e.sh"]
#[expect(
    clippy::too_many_lines,
    reason = "one seed loop with five kill phases plus the final consistency check"
)]
async fn e2_50_agents_100_seeds_random_kill9() {
    tokio::time::timeout(std::time::Duration::from_mins(25), async {
        use std::collections::HashSet;

        let base_seed: u64 = std::env::var("HBOARD_SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(7);
        let n_seeds: usize = std::env::var("HBOARD_E2_SEEDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(100);
        let n_agents = 50_usize;
        let n_records = 50_usize; // one per agent per seed
        let mut fx = Fx::start("e2big").await;
        let client = reqwest::Client::new();
        // 50 agents: one token and one session each, created once. Sessions
        // live in the project database, so they survive kill -9 + restart.
        let tokens: Vec<String> = (0..n_agents)
            .map(|i| fx.token("builder", &format!("fleet-{i}")))
            .collect();
        let mut sessions = Vec::new();
        for (i, tok) in tokens.iter().enumerate() {
            let (_, v) = fx
                .call(
                    &client,
                    "join",
                    tok,
                    &format!("j{i}"),
                    json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"}),
                )
                .await;
            assert_eq!(v.json_field("ok"), true, "join agent {i}: {v}");
            sessions.push(
                v.json_field("result")
                    .json_field("session_id")
                    .as_str()
                    .unwrap()
                    .to_string(),
            );
        }
        for s in 0..n_seeds {
            let seed = base_seed.wrapping_add(u64::try_from(s).expect("seed index fits in u64"));
            let mut rng = Rng(seed | 1);
            // 0: no kill this seed, 1: before filing, 2: after filing,
            // 3: mid-claim, 4: after the claims.
            let kill_phase = rng.below(5);
            if kill_phase == 1 {
                fx.restart().await;
            }
            // File one record per agent through the UI route (JSON POST).
            let (ui, cookie) = fx.ui().await;
            let mut file_handles = Vec::new();
            for i in 0..n_records {
                let ui = ui.clone();
                let cookie = cookie.clone();
                let base = fx.base.clone();
                file_handles.push(tokio::spawn(async move {
                    let r = ui
                        .post(format!("{base}/v1/records?project=default"))
                        .header(reqwest::header::COOKIE, &cookie)
                        .json(&json!({"kind":"task","title":format!("seed {seed} rec {i}"),"criterion":"[test] x","workflow":"coding-task","cited":"","source":"e2"}))
                        .send()
                        .await
                        .unwrap();
                    r.json::<Value>().await.unwrap()
                }));
            }
            for h in file_handles {
                let v = h.await.unwrap();
                assert_eq!(v.json_field("ok"), true, "file seed {seed}: {v}");
            }
            if kill_phase == 2 {
                fx.restart().await;
            }
            // 50 concurrent claim_next calls, seeded order.
            let mut claims: Vec<(String, String, String)> = (0..n_agents)
                .map(|i| {
                    (
                        sessions.get(i).expect("session").clone(),
                        tokens.get(i).expect("token").clone(),
                        format!("c{seed}-{i}"),
                    )
                })
                .collect();
            rng.shuffle(&mut claims);
            let mut handles = Vec::new();
            for (sid, tok, key) in claims {
                let client = client.clone();
                let base = fx.base.clone();
                handles.push(tokio::spawn(async move {
                    let resp = client
                        .post(format!("{base}/v1/call/claim_next"))
                        .header("Authorization", format!("Bearer {tok}"))
                        .header("Idempotency-Key", key)
                        .json(&json!({"session_id": sid}))
                        .send()
                        .await;
                    match resp {
                        Ok(r) => {
                            let v: Value = r.json().await.unwrap();
                            (
                                v.json_field("ok").as_bool().unwrap_or(false),
                                v.json_field("result")
                                    .json_field("step_id")
                                    .as_str()
                                    .map(std::string::ToString::to_string),
                            )
                        }
                        // The daemon was SIGKILLed mid-flight: the request may
                        // or may not have been processed; the claim events are
                        // the source of truth in the final check below.
                        Err(_) => (false, None),
                    }
                }));
            }
            if kill_phase == 3 {
                let delay_ms = u64::try_from(rng.below(40)).expect("40 fits in u64");
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                fx.restart().await;
            }
            let mut step_ids: Vec<String> = Vec::new();
            for h in handles {
                let (ok, sid) = h.await.unwrap();
                if let Some(sid) = sid {
                    assert!(ok, "claim answered with a step id but ok=false, seed {seed}");
                    step_ids.push(sid);
                }
            }
            let mut sorted = step_ids.clone();
            sorted.sort();
            sorted.dedup();
            assert_eq!(
                sorted.len(),
                step_ids.len(),
                "double lease within seed {seed}: {} claims, {} distinct",
                step_ids.len(),
                sorted.len()
            );
            if kill_phase == 4 {
                fx.restart().await;
            }
            // Consistency check every 10 seeds and at the end.
            if s % 10 == 9 || s + 1 == n_seeds {
                let (ui, cookie) = fx.ui().await;
                let _ny = fx.get(&ui, &cookie, "/v1/needs-you?project=default").await;
                let _board = fx.get(&ui, &cookie, "/v1/board?project=default").await;
                let ev = fx
                    .get(&ui, &cookie, "/v1/events?project=default&limit=100000")
                    .await;
                let evs = ev.json_field("events").as_array().unwrap();
                let seqs: Vec<i64> = evs
                    .iter()
                    .map(|e| e.json_field("seq").as_i64().unwrap())
                    .collect();
                let mut sorted_seqs = seqs.clone();
                sorted_seqs.sort_unstable();
                assert_eq!(sorted_seqs, seqs, "event seq not monotonic, seed {seed}");
                let filed = evs
                    .iter()
                    .filter(|e| e.json_field("kind") == "file")
                    .count();
                assert_eq!(
                    filed,
                    n_records * (s + 1),
                    "filed event count, seed {seed}"
                );
                // No step was ever leased twice, across all seeds and kills:
                // the claim events carry one distinct step id each.
                let n_claim_events = evs
                    .iter()
                    .filter(|e| e.json_field("kind") == "claim")
                    .count();
                let claim_steps: HashSet<&str> = evs
                    .iter()
                    .filter(|e| e.json_field("kind") == "claim")
                    .filter_map(|e| e.json_field("step_id").as_str())
                    .collect();
                assert_eq!(
                    claim_steps.len(),
                    n_claim_events,
                    "a step was claimed twice across the run, seed {seed}"
                );
            }
        }
        let () = fx.kill9().await;
    })
    .await
    .unwrap();
}

/// E2b: SIGKILL the daemon with an approval pending, restart on the same
/// database, decide it — and decide again: the second decide is a typed
/// `already_decided` conflict, exactly one decide event exists.
#[tokio::test]
async fn e2_kill9_restart_nothing_decided_twice() {
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        let mut fx = Fx::start("kill9").await;
        let client = reqwest::Client::new();
        let b_tok = fx.token("builder", "laptop-a");
        let rec = fx.file("Kill9 task");
        let (_, v) = fx.call(&client, "join", &b_tok, "j1", json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"})).await;
        let sid = v.json_field("result").json_field("session_id").as_str().unwrap().to_string();
        let (_, v) = fx.call(&client, "claim_next", &b_tok, "c1", json!({"session_id": sid, "record_id": rec})).await;
        let step = v.json_field("result").json_field("step_id").as_str().unwrap().to_string();
        let (status, v) = fx.call(&client, "request_approval", &b_tok, "a1", json!({"session_id": sid, "step_id": step, "summary": "pending before kill"})).await;
        assert_eq!(status, 200, "request_approval: {v}");
        let appr_id = {
            let (ui, cookie) = fx.ui().await;
            let ny = fx.get(&ui, &cookie, "/v1/needs-you?project=default").await;
            ny.json_field("approvals").get(0).expect("in range").json_field("id").as_str().unwrap().to_string()
        };
        // SIGKILL the daemon with the approval pending.
        // Restart on the SAME home and database (real files, not unlinked
        // inodes: restart() keeps the cleanup guards).
        fx.restart().await;
        let (ui, cookie) = fx.ui().await;
        let ny = fx.get(&ui, &cookie, "/v1/needs-you?project=default").await;
        let apprs = ny.json_field("approvals").as_array().unwrap();
        assert_eq!(apprs.len(), 1, "approval survives kill -9: {ny}");
        assert_eq!(*apprs.first().expect("in range").json_field("id"), appr_id);
        let hash = apprs.first().expect("in range").json_field("summary_hash").as_str().unwrap().to_string();
        let before = fx.get(&ui, &cookie, "/v1/events?project=default&limit=100000").await;
        let n_before = before.json_field("events").as_array().unwrap().len();
        // Decide approve, then decide again (double tap after a restart).
        let r = ui.post(format!("{}/v1/approvals/{}/decide?project=default", fx.base, appr_id))
            .header(reqwest::header::COOKIE, &cookie)
            .json(&json!({"decision": "approve", "summary_hash": hash}))
            .send().await.unwrap();
        assert_eq!(r.status(), 200, "first decide after restart");
        let r = ui.post(format!("{}/v1/approvals/{}/decide?project=default", fx.base, appr_id))
            .header(reqwest::header::COOKIE, &cookie)
            .json(&json!({"decision": "approve", "summary_hash": hash}))
            .send().await.unwrap();
        assert_eq!(r.status(), 409, "second decide must conflict");
        let v: Value = r.json().await.unwrap();
        assert_eq!(v.json_field("error").json_field("code"), "already_decided", "{v}");
        let after = fx.get(&ui, &cookie, "/v1/events?project=default&limit=100000").await;
        let evs = after.json_field("events").as_array().unwrap();
        let decides = evs
            .iter()
            .filter(|e| e.json_field("kind") == "decide" || e.json_field("kind") == "approval_decided")
            .count();
        assert_eq!(decides, 1, "exactly one decide event, got {decides}");
        assert!(evs.len() > n_before, "decide wrote its event");
        let () = fx.kill9().await;
    })
    .await
    .unwrap();
}
