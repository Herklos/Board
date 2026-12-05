#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! Work order 7, E1: reality scenarios A (solo day) and H (owner's thumbs)
//! end to end through REAL processes: the actual hboard binary as daemon on a
//! temp HOME and port 0, real SQLite file, real HTTP over TCP, the binary's
//! own CLI for setup (token create, file, export, backup, restore). After
//! every phase the event count, needs-you and board counts are checked.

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
    let d = std::env::temp_dir().join(format!("hboard-e1-{}-{}-{}", tag, std::process::id(), n));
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

const EV_OK: &str = r#"{"check":"cargo test","exit_code":0}"#;

struct Fx {
    child: tokio::process::Child,
    _clean: Vec<CleanDir>,
    home: PathBuf,
    project: PathBuf,
    base: String,
    secret: String,
}

impl Fx {
    async fn start(tag: &str) -> Fx {
        Self::start_with_approval_gate(tag, false).await
    }

    async fn start_with_approval_gate(tag: &str, gate: bool) -> Fx {
        let home = temp_dir(&format!("{tag}-home"));
        let home_guard = CleanDir(home.clone());
        let project = temp_dir(&format!("{tag}-proj"));
        let project_guard = CleanDir(project.clone());
        copy_dir(
            &repo_root().join("examples/hboard"),
            &project.join(".hboard"),
        );
        if gate {
            std::fs::write(
                project.join(".hboard/workflows/approval-task.yaml"),
                "name: approval-task\napplies_to: task\nflow:\n  - step: builder.implement\n  - step: reviewer.verify\n  - gate: human.approve\n    then: {status: done}\n",
            )
            .unwrap();
        }
        let db_path = project.join("board.db");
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
        // Wait for the UI secret file (the daemon creates it before binding).
        let mut secret = String::new();
        for _ in 0..100 {
            if let Ok(s) = std::fs::read_to_string(home.join(".hboard/ui-secret")) {
                secret = s.trim().to_string();
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(!secret.is_empty(), "ui-secret not created");
        Fx {
            _clean: vec![home_guard, project_guard],
            home,
            project,
            base: format!("http://{addr}"),
            secret,
            child,
        }
    }

    fn cli(&self, args: &[&str]) -> std::process::Output {
        std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
            .args(args)
            .env("HOME", &self.home)
            .env("RUST_LOG", "off")
            .current_dir(&self.project)
            .output()
            .unwrap()
    }

    fn cli_ok(&self, args: &[&str]) -> String {
        let out = self.cli(args);
        assert!(
            out.status.success(),
            "hboard {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn token(&self, role: &str, machine: &str) -> String {
        let out = self.cli_ok(&[
            "token",
            "create",
            "--role",
            role,
            "--machine",
            machine,
            "--project",
            "default",
        ]);
        out.lines()
            .find_map(|l| l.strip_prefix("token: "))
            .unwrap()
            .to_string()
    }

    fn file(&self, title: &str, kind: &str, workflow: &str) -> String {
        let out = self.cli_ok(&[
            "file",
            "--url",
            &self.base,
            "--project",
            "default",
            "--kind",
            kind,
            "--title",
            title,
            "--criterion",
            "[test] x",
            "--workflow",
            workflow,
        ]);
        out.lines()
            .find_map(|l| l.strip_prefix("record: "))
            .unwrap()
            .to_string()
    }

    /// Log in over the UI and return a client plus the session cookie value.
    async fn ui(&self) -> (reqwest::Client, String) {
        let client = reqwest::Client::new();
        let r = client
            .post(format!("{}/login", self.base))
            .json(&json!({"secret": self.secret}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200, "login failed: {:?}", r.status());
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

    async fn get(&self, client: &reqwest::Client, cookie: &str, path: &str) -> Value {
        let r = client
            .get(format!("{}{}", self.base, path))
            .header(reqwest::header::COOKIE, cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200, "GET {path}: {:?}", r.status());
        r.json().await.unwrap()
    }

    async fn call(
        &self,
        client: &reqwest::Client,
        tool: &str,
        token: &str,
        key: &str,
        body: Value,
    ) -> Value {
        let resp = client
            .post(format!("{}/v1/call/{}", self.base, tool))
            .header("Authorization", format!("Bearer {token}"))
            .header("Idempotency-Key", key)
            .json(&body)
            .send()
            .await
            .unwrap();
        let v: Value = resp.json().await.unwrap();
        assert_eq!(v.json_field("ok"), true, "tool {tool} failed: {v}");
        v.json_field("result").clone()
    }

    async fn events_count(&self, client: &reqwest::Client, cookie: &str) -> usize {
        let v = self
            .get(client, cookie, "/v1/events?project=default&limit=100000")
            .await;
        v.json_field("events")
            .as_array()
            .map_or(0, std::vec::Vec::len)
    }

    async fn stop(mut self) {
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
}

#[tokio::test]
async fn classified_roles_complete_one_task_through_approval() {
    let fx = Fx::start_with_approval_gate("role-classes", true).await;
    let client = reqwest::Client::new();
    let builder = fx.token("builder", "laptop-a");
    let reviewer = fx.token("reviewer", "laptop-b");
    let b = fx.call(&client, "join", &builder, "j1", json!({
        "harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"
    })).await;
    let r = fx
        .call(
            &client,
            "join",
            &reviewer,
            "j2",
            json!({
                "harness":"codex","model":"gpt-5","team":"implementation","role":"reviewer"
            }),
        )
        .await;
    let b = b.json_field("session_id");
    let r = r.json_field("session_id");
    let record = fx.file("Role class smoke test", "task", "approval-task");
    let (ui, cookie) = fx.ui().await;
    let claim = fx
        .call(
            &client,
            "claim_next",
            &builder,
            "c1",
            json!({
                "session_id": b, "record_id": record
            }),
        )
        .await;
    let step = claim.json_field("step_id");
    fx.call(
        &client,
        "submit",
        &builder,
        "s1",
        json!({
            "session_id": b, "step_id": step, "commit": "aaa111", "evidence": EV_OK
        }),
    )
    .await;
    let claim = fx
        .call(
            &client,
            "claim_next",
            &reviewer,
            "c2",
            json!({
                "session_id": r, "record_id": record
            }),
        )
        .await;
    assert_eq!(claim.json_field("step_id"), step);
    fx.call(
        &client,
        "verify",
        &reviewer,
        "v1",
        json!({
            "session_id": r, "step_id": step, "decision": "accept", "note": "looks good"
        }),
    )
    .await;
    let pending = fx.get(&ui, &cookie, "/v1/needs-you?project=default").await;
    let approvals = pending.json_field("approvals").as_array().unwrap();
    assert_eq!(approvals.len(), 1);
    let approval = approvals.first().unwrap();
    let id = approval.json_field("id").as_str().unwrap();
    let response = ui
        .post(format!(
            "{}/v1/approvals/{id}/decide?project=default",
            fx.base
        ))
        .header(reqwest::header::COOKIE, &cookie)
        .json(&json!({"decision":"approve", "summary_hash": approval.json_field("summary_hash")}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let item = fx
        .get(
            &ui,
            &cookie,
            &format!("/v1/records/{}?project=default", record.replace('#', "%23")),
        )
        .await;
    assert_eq!(item.json_field("record").json_field("status"), "done");
}

#[tokio::test]
async fn native_form_pages_keep_same_origin_and_reject_null_origin() {
    let mut fx = Fx::start("native-forms").await;
    let client = reqwest::Client::new();
    let cookie = format!("hboard_ui={}", fx.secret);
    let mint = client
        .post(format!("{}/v1/owner/pair-codes", fx.base))
        .header("Cookie", &cookie)
        .header("Origin", &fx.base)
        .json(&json!({"label": "native form"}))
        .send()
        .await
        .unwrap();
    assert_eq!(mint.status(), 200);
    let pair: Value = mint.json().await.unwrap();
    let code = pair.json_field("code").as_str().unwrap();
    let mut policies = Vec::new();
    let quiet = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let pair_link = quiet
        .get(format!("{}/pair?code={code}", fx.base))
        .send()
        .await
        .unwrap();
    assert_eq!(pair_link.status(), 303);
    let pair_loc = pair_link
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .unwrap();
    assert!(!pair_loc.contains(code) && !pair_loc.contains("code="));
    let pair_cookie = pair_link
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let pair_page = quiet
        .get(format!("{}{pair_loc}", fx.base))
        .header("Cookie", &pair_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(pair_page.status(), 200, "/pair");
    policies.push(("/pair", referrer_policy(&pair_page)));
    for (path, label) in [("/login", "/login")] {
        let response = client
            .get(format!("{}{path}", fx.base))
            .header("Cookie", &cookie)
            .send()
            .await
            .unwrap_or_else(|_| panic!("GET {label} failed"));
        assert_eq!(response.status(), 200, "{label}");
        policies.push((label, referrer_policy(&response)));
    }
    let refusal = client
        .post(format!("{}/pair", fx.base))
        .header("Origin", "null")
        .form(&[("code", code)])
        .send()
        .await
        .unwrap();
    assert_eq!(refusal.status(), 403);
    policies.push(("403", referrer_policy(&refusal)));
    let error: Value = refusal.json().await.unwrap();
    assert_eq!(
        error.json_field("error").json_field("code"),
        "foreign_origin"
    );
    fx.child.kill().await.unwrap();
    assert!(
        policies
            .iter()
            .all(|(_, policy)| matches!(policy.as_deref(), Some("origin" | "same-origin"))),
        "daemon response referrer policies: {policies:?}"
    );
}

fn referrer_policy(response: &reqwest::Response) -> Option<String> {
    response
        .headers()
        .get("referrer-policy")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

/// Scenario A + H: a solo day on one real daemon — file records across
/// workflows with the CLI, drive a coding-task through one reject and one
/// accept, request an approval and decide it from the UI twice (double tap),
/// replay a call with the same Idempotency-Key, exhaust a reject loop to place
/// a hold and release it, then export and backup. Counts checked per phase.
#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "scenario A and scenario H share one real daemon"
)]
async fn e1_solo_day_scenario_a_and_h_real_process() {
    tokio::time::timeout(std::time::Duration::from_secs(120), async {
        let fx = Fx::start("solo").await;
        let client = reqwest::Client::new();
        let b_tok = fx.token("builder", "laptop-a");
        let r_tok = fx.token("reviewer", "laptop-b");
        // File 6 records over 2 workflows with the binary's own CLI.
        let mut recs = Vec::new();
        for i in 0..3 {
            recs.push(fx.file(&format!("Task {i}"), "task", "coding-task"));
        }
        for i in 0..3 {
            recs.push(fx.file(&format!("Spec {i}"), "spec_row", "spec-change"));
        }
        let (ui, cookie) = fx.ui().await;
        let board = fx.get(&ui, &cookie, "/v1/board?project=default").await;
        assert_eq!(board.json_field("records").as_array().unwrap().len(), 6, "board: {board}");
        let e0 = fx.events_count(&ui, &cookie).await;

        // --- coding-task on recs[0]: builder implements, reviewer rejects
        // once, builder resubmits, reviewer accepts ---
        let b = fx.call(&client, "join", &b_tok, "j1", json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"})).await;
        let b = b.json_field("session_id").as_str().unwrap().to_string();
        let r = fx.call(&client, "join", &r_tok, "j2", json!({"harness":"codex","model":"gpt-5","team":"implementation","role":"reviewer"})).await;
        let r = r.json_field("session_id").as_str().unwrap().to_string();
        // H/C: replayed join with the same Idempotency-Key replays the result
        // and writes NO new event.
        let e_after_first_join = fx.events_count(&ui, &cookie).await;
        let b2 = fx.call(&client, "join", &b_tok, "j1", json!({"harness":"claude-code","model":"claude-sonnet-4","team":"implementation","role":"builder"})).await;
        assert_eq!(b2.json_field("session_id").as_str().unwrap(), b, "idempotent replay");
        assert_eq!(
            fx.events_count(&ui, &cookie).await,
            e_after_first_join,
            "replayed key wrote an event"
        );

        let claim = fx.call(&client, "claim_next", &b_tok, "c1", json!({"session_id": b, "record_id": recs.first().expect("in range")})).await;
        let step_id = claim.json_field("step_id").as_str().unwrap().to_string();
        let s = fx.call(&client, "submit", &b_tok, "s1", json!({"session_id": b, "step_id": step_id, "commit": "aaa111", "evidence": EV_OK})).await;
        assert_eq!(s.json_field("state"), "verifying");
        let claim = fx.call(&client, "claim_next", &r_tok, "c2", json!({"session_id": r, "record_id": recs.first().expect("in range")})).await;
        assert_eq!(*claim.json_field("step_id"), step_id);
        let v = fx.call(&client, "verify", &r_tok, "v1", json!({"session_id": r, "step_id": step_id, "decision": "reject", "note": "fix it", "failing_clause": "[test] x"})).await;
        assert_eq!(v.json_field("state"), "queued");
        // loop back: builder resubmits, reviewer accepts
        fx.call(&client, "claim_next", &b_tok, "c3", json!({"session_id": b, "record_id": recs.first().expect("in range")})).await;
        fx.call(&client, "submit", &b_tok, "s2", json!({"session_id": b, "step_id": step_id, "commit": "bbb222", "evidence": EV_OK})).await;
        fx.call(&client, "claim_next", &r_tok, "c4", json!({"session_id": r, "record_id": recs.first().expect("in range")})).await;
        let v = fx.call(&client, "verify", &r_tok, "v2", json!({"session_id": r, "step_id": step_id, "decision": "accept", "note": "looks good"})).await;
        assert_eq!(v.json_field("state"), "accepted");
        let rec = fx.get(&ui, &cookie, &format!("/v1/records/{}?project=default", recs.first().expect("in range").replace('#', "%23"))).await;
        assert_eq!(rec.json_field("record").json_field("status"), "done", "record: {rec}");
        let e1 = fx.events_count(&ui, &cookie).await;
        assert!(e1 > e0, "events grew: {e0} -> {e1}");

        // --- approval flow on recs[1] (a coding-task): builder requests
        // approval, the owner approves from the UI, a double-tap decide gets a
        // typed conflict ---
        let claim = fx.call(&client, "claim_next", &b_tok, "c5", json!({"session_id": b, "record_id": recs.get(1).expect("in range")})).await;
        let step2 = claim.json_field("step_id").as_str().unwrap().to_string();
        fx.call(&client, "request_approval", &b_tok, "a1", json!({"session_id": b, "step_id": step2, "summary": "Ready for a human look"})).await;
        let ny = fx.get(&ui, &cookie, "/v1/needs-you?project=default").await;
        let apprs = ny.json_field("approvals").as_array().unwrap();
        assert_eq!(apprs.len(), 1, "needs-you approvals: {ny}");
        let appr = &apprs.first().expect("in range");
        let appr_id = appr.json_field("id").as_str().unwrap().to_string();
        let hash = appr.json_field("summary_hash").as_str().unwrap().to_string();
        // H: decision on an approval whose summary changed is refused.
    let resp = ui.post(format!("{}/v1/approvals/{}/decide?project=default", fx.base, appr_id))
        .header(reqwest::header::COOKIE, &cookie)
            .json(&json!({"decision": "approve", "summary_hash": "wrong-hash"}))
            .send().await.unwrap();
        assert_eq!(resp.status(), 409);
        let v: Value = resp.json().await.unwrap();
        assert_eq!(v.json_field("error").json_field("code"), "summary_changed", "{v}");
        // The real approve.
    let resp = ui.post(format!("{}/v1/approvals/{}/decide?project=default", fx.base, appr_id))
        .header(reqwest::header::COOKIE, &cookie)
            .json(&json!({"decision": "approve", "summary_hash": hash}))
            .send().await.unwrap();
        assert_eq!(resp.status(), 200, "approve: {:?}", resp.status());
        // H: double tap — the same decision again is a typed conflict.
    let resp = ui.post(format!("{}/v1/approvals/{}/decide?project=default", fx.base, appr_id))
        .header(reqwest::header::COOKIE, &cookie)
            .json(&json!({"decision": "approve", "summary_hash": hash}))
            .send().await.unwrap();
        assert_eq!(resp.status(), 409);
        let v: Value = resp.json().await.unwrap();
        assert_eq!(v.json_field("error").json_field("code"), "already_decided", "{v}");
        let ny = fx.get(&ui, &cookie, "/v1/needs-you?project=default").await;
        assert_eq!(ny.json_field("approvals").as_array().unwrap().len(), 0, "decided: {ny}");

        // --- hold via loop exhaustion on recs[2], then release from the UI ---
        for loop_i in 0..3 {
            let claim = fx.call(&client, "claim_next", &b_tok, &format!("h-b-{loop_i}"), json!({"session_id": b, "record_id": recs.get(2).expect("in range")})).await;
            let Some(st) = claim.json_field("step_id").as_str() else { break };
            let st = st.to_string();
            fx.call(&client, "submit", &b_tok, &format!("h-s-{loop_i}"), json!({"session_id": b, "step_id": st, "commit": format!("c{loop_i}"), "evidence": EV_OK})).await;
            let claim = fx.call(&client, "claim_next", &r_tok, &format!("h-r-{loop_i}"), json!({"session_id": r, "record_id": recs.get(2).expect("in range")})).await;
            let Some(st2) = claim.json_field("step_id").as_str() else { break };
            let st2 = st2.to_string();
            fx.call(&client, "verify", &r_tok, &format!("h-v-{loop_i}"), json!({"session_id": r, "step_id": st2, "decision": "reject", "note": "still not right", "failing_clause": "[test] x"})).await;
        }
        let ny = fx.get(&ui, &cookie, "/v1/needs-you?project=default").await;
        let holds = ny.json_field("holds").as_array().unwrap();
        assert_eq!(holds.len(), 1, "one hold after loop exhaustion: {ny}");
        assert_eq!(holds.first().expect("in range").json_field("target"), recs.get(2).expect("in range"));
        // release it (target carries '#': URL-encode)
    let resp = ui.post(format!("{}/v1/holds/{}/release?project=default", fx.base, recs.get(2).expect("in range").replace('#', "%23")))
        .header(reqwest::header::COOKIE, &cookie)
            .json(&json!({}))
            .send().await.unwrap();
        assert_eq!(resp.status(), 200, "release: {:?}", resp.status());
        let ny = fx.get(&ui, &cookie, "/v1/needs-you?project=default").await;
        assert_eq!(ny.json_field("holds").as_array().unwrap().len(), 0, "released: {ny}");

        // --- export and backup through the CLI ---
        let outdir = fx.project.join("export");
        fx.cli_ok(&["export", "--project", "default", "--out", outdir.to_str().unwrap()]);
        let events_nd = std::fs::read_to_string(outdir.join("events.ndjson")).unwrap();
        let exported: usize = events_nd.lines().filter(|l| !l.trim().is_empty()).count();
        let e2 = fx.events_count(&ui, &cookie).await;
        assert_eq!(exported, e2, "export has one line per event: {exported} vs {e2}");
        let bak = fx.project.join("board.bak");
        fx.cli_ok(&["backup", "--project", "default", "--out", bak.to_str().unwrap()]);
        assert!(bak.exists() && std::fs::metadata(&bak).unwrap().len() > 0, "backup file");
        // restore onto the RUNNING database must be refused (H7)
        let out = fx.cli(&["restore", "--project", "default", "--from", bak.to_str().unwrap()]);
        assert!(!out.status.success(), "restore onto running db must fail");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.is_empty(), "refusal prints a message");

        // --- final counts: status ok, events monotonic, board 6 records ---
        let st = fx.get(&ui, &cookie, "/v1/status?project=default").await;
        assert_eq!(st.json_field("ok"), true, "status: {st}");
        let board = fx.get(&ui, &cookie, "/v1/board?project=default").await;
        assert_eq!(board.json_field("records").as_array().unwrap().len(), 6);
        assert!(fx.events_count(&ui, &cookie).await >= e2, "event seq monotonic");
        fx.stop().await;
    })
    .await
    .unwrap();
}
