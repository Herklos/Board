#![cfg(unix)]

use std::fs;
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;

use sha2::{Digest as _, Sha256};

use super::*;

struct StartMilestones {
    port: Option<u16>,
    first_health_ns: Option<u64>,
    bind_stderr: &'static str,
}

impl StartMilestones {
    fn read(root: &Path) -> Self {
        fn marker(root: &Path, name: &str) -> Option<String> {
            let mut value = String::new();
            fs::File::open(root.join(name))
                .ok()?
                .take(32)
                .read_to_string(&mut value)
                .ok()?;
            Some(value)
        }

        Self {
            port: marker(root, "start-port").and_then(|value| value.parse().ok()),
            first_health_ns: marker(root, "start-health").and_then(|value| value.parse().ok()),
            bind_stderr: match marker(root, "start-bind-stderr").as_deref() {
                Some("AddrInUse\n") => "AddrInUse",
                Some("Other\n") => "Other",
                _ => "not observed",
            },
        }
    }

    fn format(&self, elapsed: Duration) -> String {
        let reservation = self.port.map_or_else(
            || "not observed".into(),
            |port| format!("succeeded (port {port})"),
        );
        let health = self.first_health_ns.map_or_else(
            || "not observed".into(),
            |timestamp| format!("{timestamp} ns since Unix epoch"),
        );
        format!(
            "OpenCode fixture start failed after {} ms: port reservation: {reservation}; \
             first health probe received: {health}; fake bind stderr: {}",
            elapsed.as_millis(),
            self.bind_stderr
        )
    }
}

#[test]
fn formats_start_milestones() {
    let milestones = StartMilestones {
        port: Some(49152),
        first_health_ns: Some(123),
        bind_stderr: "AddrInUse",
    };
    assert_eq!(
        milestones.format(Duration::from_millis(42)),
        "OpenCode fixture start failed after 42 ms: port reservation: succeeded (port 49152); \
         first health probe received: 123 ns since Unix epoch; fake bind stderr: AddrInUse"
    );
}

struct Fixture {
    root: PathBuf,
    token: String,
}

impl Fixture {
    fn new(mut case: Value) -> Self {
        let token = format!("canary-{}", hex::encode(rand::random::<[u8; 32]>()));
        case.as_object_mut().unwrap().insert(
            "digest".into(),
            json!(hex::encode(Sha256::digest(token.as_bytes()))),
        );
        let root = std::env::temp_dir().join(format!(
            "hboard-pl88-{}",
            hex::encode(rand::random::<[u8; 16]>())
        ));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("case.json"), case.to_string()).unwrap();
        let binary = root.join("opencode");
        fs::write(&binary, include_str!("fake.py")).unwrap();
        fs::set_permissions(binary, fs::Permissions::from_mode(0o700)).unwrap();
        Self { root, token }
    }

    fn adapter(&self) -> OpenCode {
        OpenCode::new(Settings {
            domains: None,
            state_path: self.root.join("state.json"),
            id: "fake-instance".into(),
            cwd: self.root.clone(),
            binary: self.root.join("opencode"),
            hboard_binary: self.root.join("hboard"),
            hboard_url: "http://127.0.0.1:1".into(),
            hboard_token: self.token.clone(),
            journal: self.root.join("runner.log"),
            billing: Billing::Local,
            rules: Vec::new(),
        })
        .unwrap()
    }

    fn start(&self, adapter: &mut OpenCode) -> Result<SessionRef, Failure> {
        // A reused fixture must not report markers from a previous start.
        for marker in ["start-port", "start-health", "start-bind-stderr"] {
            let _ = fs::remove_file(self.root.join(marker));
        }
        let started = Instant::now();
        let result = adapter.start(StartSpec {
            role: "executor",
            project: "fake",
            cwd: &self.root,
            harness: "opencode",
            initial_text: "Join and work the queue.",
        });
        if result.is_err() {
            eprintln!(
                "{}",
                StartMilestones::read(&self.root).format(started.elapsed())
            );
        }
        result
    }

    fn requests(&self, route: &str) -> usize {
        fs::read_to_string(self.root.join("requests"))
            .unwrap()
            .lines()
            .filter(|line| *line == route)
            .count()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn terminal(adapter: &mut OpenCode, session: &SessionRef) -> Status {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = adapter.status(session).unwrap();
        if !matches!(status, Status::Working) {
            return status;
        }
        assert!(Instant::now() < deadline, "session did not settle");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn active_turn_deadline_aborts() {
    let fixture = Fixture::new(json!({"events": "silent", "slow_observation": true}));
    let mut adapter = fixture.adapter();
    adapter.max_seconds = 1;
    let session = fixture.start(&mut adapter).unwrap();
    let before = Instant::now();
    assert!(matches!(
        adapter.status(&session),
        Ok(Status::Failed(Failure::OpenCode("E-RUN-139")))
    ));
    assert!(before.elapsed() < Duration::from_secs(4));
    assert_eq!(fixture.requests("/session/ses_fake/abort"), 1);
}

#[test]
fn daily_tokens_abort_and_block_restart() {
    let fixture = Fixture::new(json!({"events": "silent", "tokens": true}));
    let mut adapter = fixture.adapter();
    adapter.daily_tokens = Some(10);
    let session = fixture.start(&mut adapter).unwrap();
    for _ in 0..2 {
        assert!(matches!(adapter.status(&session), Ok(Status::Working)));
    }
    fs::write(fixture.root.join("second-step"), "").unwrap();
    assert!(matches!(
        adapter.status(&session),
        Ok(Status::Failed(Failure::OpenCode("E-RUN-140")))
    ));
    assert_eq!(fixture.requests("/session/ses_fake/abort"), 1);
    drop(adapter);
    let mut restarted = fixture.adapter();
    restarted.daily_tokens = Some(10);
    assert!(matches!(
        fixture.start(&mut restarted),
        Err(Failure::OpenCode("E-RUN-140"))
    ));
    assert_eq!(fixture.requests("/session/ses_fake/prompt_async"), 1);
    assert!(fs::read_to_string(fixture.root.join("runner.log"))
        .unwrap()
        .contains("cost=0.25"));
}

#[test]
fn usage_rolls_over_without_recounting_existing_messages() {
    let fixture = Fixture::new(json!({}));
    let path = fixture.root.join("usage.json");
    let history =
        json!([{"info": {"id": "msg_fake", "role": "assistant", "tokens": {"output": 10}}}]);
    let mut usage = usage::Usage::load(&path).unwrap();
    usage.record(&path, 86_399, "ses_fake", &history).unwrap();
    let mut usage = usage::Usage::load(&path).unwrap();
    assert_eq!(usage.check(86_399, Some(10)), Err(usage::LIMIT));
    usage.record(&path, 86_400, "ses_fake", &history).unwrap();
    assert_eq!(usage.check(86_400, Some(1)), Ok(()));
    let history =
        json!([{"info": {"id": "msg_fake", "role": "assistant", "tokens": {"output": 11}}}]);
    usage.record(&path, 86_400, "ses_fake", &history).unwrap();
    let usage = usage::Usage::load(&path).unwrap();
    assert_eq!(usage.check(86_400, Some(1)), Err(usage::LIMIT));
    assert_eq!(usage.check(86_400, Some(2)), Ok(()));
}

thread_local! {
    static NOW: std::cell::Cell<Instant> = std::cell::Cell::new(Instant::now());
}

fn lifecycle() -> Lifecycle {
    Lifecycle {
        now: || NOW.with(std::cell::Cell::get),
        ..Lifecycle::default()
    }
}

fn advance(seconds: u64) {
    NOW.with(|now| now.set(now.get() + Duration::from_secs(seconds)));
}

#[test]
fn on_demand_warmup_and_idle_stop_release_capacity() {
    use super::super::{Clock, Event, Limits, QueueKey, QueueSource, RoleRunner};

    #[derive(Default)]
    struct Offer {
        count: u64,
        seen: u64,
    }

    impl QueueSource for Offer {
        fn claimable(&mut self, _: &QueueKey, _: Duration) -> Result<u64, Failure> {
            let seen = std::mem::replace(&mut self.seen, self.count);
            Ok(if seen == self.count { 0 } else { self.count })
        }

        fn reoffer(&mut self, _: &QueueKey, _: Duration) -> Result<u64, Failure> {
            self.seen = self.count;
            Ok(self.count)
        }
    }

    struct Time;
    impl Clock for Time {
        fn unix_seconds(&self) -> u64 {
            1
        }
    }

    let policy = lifecycle();
    let first = Fixture::new(json!({}));
    let second = Fixture::new(json!({}));
    let waiting = Fixture::new(json!({}));
    let mut a = first.adapter().with_lifecycle(policy.clone());
    let mut b = second.adapter().with_lifecycle(policy.clone());
    let mut c = DrivenAdapter::OpenCode(Box::new(waiting.adapter().with_lifecycle(policy)));
    let mut role = RoleRunner::new(
        QueueKey {
            project: "fake".into(),
            role: "executor".into(),
            team: "fake".into(),
            domains: vec![],
            harness: "opencode".into(),
            model_family: "local".into(),
        },
        waiting.root.clone(),
        "Join and work the queue.".into(),
        Limits {
            daily_starts: 1,
            daily_tokens: None,
            cooldown_seconds: 10,
            consecutive_failures: 1,
        },
    );
    let mut queue = Offer::default();
    let mut cycle = |offer| {
        queue.count = offer;
        c.tick(&mut role, &mut queue, &Time, || Ok(false), Duration::ZERO)
            .unwrap()
    };
    a.maintain();
    assert!(cycle(0).is_none());
    assert!(!waiting.root.join("requests").exists());
    let session = first.start(&mut a).unwrap();
    second.start(&mut b).unwrap();
    assert!(cycle(1).is_none());
    assert!(cycle(1).is_none());
    assert!(!waiting.root.join("requests").exists());
    let journal = fs::read_to_string(waiting.root.join("runner.log")).unwrap();
    assert_eq!(journal.lines().count(), 1);
    assert!(journal.contains("E-RUN-090"));
    let requests = fs::read_to_string(first.root.join("requests")).unwrap();
    assert!(requests.contains("/config\n/mcp\n/event\n"));
    assert!(matches!(terminal(&mut a, &session), Status::Done));
    a.maintain();
    advance(29);
    a.maintain();
    assert!(!first.root.join("runner.log").exists());
    advance(1);
    a.maintain();
    let journal = fs::read_to_string(first.root.join("runner.log")).unwrap();
    assert_eq!(journal.matches("rss_kib=").count(), 1);
    advance(29);
    a.maintain();
    assert!(a.server.is_some());
    advance(1);
    a.maintain();
    assert!(a.server.is_none());
    assert_eq!(first.requests(&routes::abort("ses_fake")), 1);
    let journal = fs::read_to_string(first.root.join("runner.log")).unwrap();
    assert_eq!(journal.matches("rss_kib=").count(), 2);
    assert!(matches!(cycle(1), Some(Event::Started)));
    assert_eq!(first.start(&mut a).unwrap_err(), CAPACITY);
    drop(b);
    assert_eq!(first.start(&mut a).unwrap().0, session.0);
    assert_eq!(first.requests(routes::CONFIG), 2);
    for fixture in [&first, &second, &waiting] {
        for file in fs::read_dir(&fixture.root).unwrap() {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains(&fixture.token));
        }
    }
}

#[test]
fn human_wait_keeps_server_past_idle_deadline() {
    let fixture = Fixture::new(json!({"events": "question.asked"}));
    let mut adapter = fixture.adapter().with_lifecycle(lifecycle());
    let session = fixture.start(&mut adapter).unwrap();
    assert!(matches!(
        terminal(&mut adapter, &session),
        Status::WaitingForHuman
    ));
    advance(600);
    adapter.maintain();
    assert!(adapter.server.is_some());
    let journal = fs::read_to_string(fixture.root.join("runner.log")).unwrap();
    assert_eq!(journal.matches("rss_kib=").count(), 1);
    assert_eq!(fixture.requests(&routes::abort("ses_fake")), 0);
}

#[test]
fn healthy_server_creates_session_and_requires_prompt_204() {
    let fixture = Fixture::new(json!({}));
    let mut adapter = fixture.adapter();
    assert_eq!(fixture.start(&mut adapter).unwrap().0, "ses_fake");
    assert!(fixture.requests(routes::HEALTH) >= 1);
    assert_eq!(fixture.requests(routes::MCP), 1);
    assert_eq!(fixture.requests(routes::SESSIONS), 2);
    assert_eq!(fixture.requests(&routes::prompt("ses_fake")), 1);
}

#[test]
fn non_204_prompt_is_refused() {
    let fixture = Fixture::new(json!({"prompt_status": 200}));
    assert!(matches!(
        fixture.start(&mut fixture.adapter()),
        Err(Failure::OpenCode(code)) if code.starts_with("E-RUN-033")
    ));
}

#[test]
fn disconnected_mcp_prevents_session_creation() {
    let fixture = Fixture::new(json!({"mcp": "failed"}));
    assert!(matches!(
        fixture.start(&mut fixture.adapter()),
        Err(Failure::OpenCode(code)) if code.starts_with("E-RUN-032")
    ));
    assert_eq!(fixture.requests(routes::SESSIONS), 0);
}

#[test]
fn version_is_exact_and_refusal_points_to_probe() {
    let fixture = Fixture::new(json!({"version": "1.19.7"}));
    assert!(matches!(
        fixture.start(&mut fixture.adapter()),
        Err(Failure::OpenCode(code)) if code.starts_with("E-RUN-031") && code.contains("PL-87")
    ));
    assert_eq!(fixture.requests(routes::MCP), 0);
}

#[test]
fn event_idle_finishes_and_next_eligible_batch_reprompts_same_session() {
    let fixture = Fixture::new(json!({}));
    let mut adapter = fixture.adapter();
    let session = fixture.start(&mut adapter).unwrap();
    assert!(matches!(terminal(&mut adapter, &session), Status::Done));
    let next = fixture.start(&mut adapter).unwrap();
    assert_eq!(session.0, next.0);
    assert!(matches!(terminal(&mut adapter, &next), Status::Done));
    assert_eq!(fixture.requests(routes::SESSIONS), 2);
    assert_eq!(fixture.requests(&routes::prompt("ses_fake")), 2);
}

#[test]
fn eof_reconnects_then_reconciles_session_messages() {
    let fixture = Fixture::new(json!({"events": "eof"}));
    let mut adapter = fixture.adapter();
    let session = fixture.start(&mut adapter).unwrap();
    assert!(matches!(adapter.status(&session).unwrap(), Status::Working));
    assert!(matches!(terminal(&mut adapter, &session), Status::Done));
    assert_eq!(fixture.requests(routes::EVENT), 2);
    assert_eq!(fixture.requests(&routes::messages("ses_fake")), 1);
}

#[test]
fn status_relaunches_a_server_that_died_mid_turn() {
    let fixture = Fixture::new(json!({"events": "silent"}));
    let mut adapter = fixture.adapter();
    let session = fixture.start(&mut adapter).unwrap();
    let child = adapter
        .server
        .as_mut()
        .and_then(|server| server.child.as_mut())
        .unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    adapter.status(&session).unwrap();
    let relaunched = adapter
        .server
        .as_mut()
        .and_then(|server| server.child.as_mut())
        .unwrap();
    assert!(relaunched.try_wait().unwrap().is_none());
}

#[test]
fn eof_while_busy_does_not_finish_the_session() {
    let fixture = Fixture::new(json!({"events": "eof", "busy": true}));
    let mut adapter = fixture.adapter();
    let session = fixture.start(&mut adapter).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(matches!(adapter.status(&session).unwrap(), Status::Working));
        if fixture.requests(routes::STATUS) != 0 {
            break;
        }
        assert!(Instant::now() < deadline, "session was not reconciled");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fixture.requests(routes::EVENT), 2);
}

#[test]
fn permission_request_is_rejected_and_journaled() {
    let fixture = Fixture::new(json!({"events": "permission.asked"}));
    let mut adapter = fixture.adapter();
    let session = fixture.start(&mut adapter).unwrap();
    assert!(matches!(terminal(&mut adapter, &session), Status::Done));
    assert_eq!(fixture.requests(&routes::reply("per_fake")), 1);
    assert_eq!(
        fs::read_to_string(fixture.root.join("runner.log")).unwrap(),
        "opencode permission denied\n"
    );
}

#[test]
fn interrupt_posts_abort() {
    let fixture = Fixture::new(json!({"events": "silent"}));
    let mut adapter = fixture.adapter();
    let session = fixture.start(&mut adapter).unwrap();
    assert!(matches!(adapter.status(&session).unwrap(), Status::Working));
    adapter.interrupt(&session).unwrap();
    assert!(matches!(terminal(&mut adapter, &session), Status::Done));
    assert_eq!(fixture.requests(&routes::abort("ses_fake")), 1);
}

#[test]
fn session_error_does_not_report_success() {
    let fixture = Fixture::new(json!({"events": "session.error"}));
    let mut adapter = fixture.adapter();
    let session = fixture.start(&mut adapter).unwrap();
    assert!(matches!(
        terminal(&mut adapter, &session),
        Status::Failed(Failure::SessionFailed)
    ));
}

#[test]
fn explicit_human_question_is_not_a_permission_request() {
    let fixture = Fixture::new(json!({"events": "question.asked"}));
    let mut adapter = fixture.adapter();
    let session = fixture.start(&mut adapter).unwrap();
    assert!(matches!(
        terminal(&mut adapter, &session),
        Status::WaitingForHuman
    ));
    assert!(matches!(
        adapter.status(&session).unwrap(),
        Status::WaitingForHuman
    ));
    assert_eq!(fixture.requests(&routes::reply("per_fake")), 0);
}

#[test]
fn stop_aborts_and_reaps_the_server() {
    let fixture = Fixture::new(json!({"events": "silent"}));
    let mut adapter = fixture.adapter();
    let session = fixture.start(&mut adapter).unwrap();
    adapter.stop(&session).unwrap();
    assert_eq!(fixture.requests(&routes::abort("ses_fake")), 1);
    assert!(matches!(adapter.status(&session).unwrap(), Status::Done));
    assert!(adapter.server.is_none());
}

#[test]
fn server_denies_unauthenticated_requests() {
    let fixture = Fixture::new(json!({}));
    let mut adapter = fixture.adapter();
    fixture.start(&mut adapter).unwrap();
    let server = adapter.server.as_ref().unwrap();
    let status = adapter.runtime.block_on(async {
        server
            .client
            .get(format!("{}{}", server.base, routes::HEALTH))
            .send()
            .await
            .unwrap()
            .status()
    });
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[test]
fn restart_adopts_listed_session_without_creating_or_prompting_again() {
    let fixture = Fixture::new(json!({"events": "silent", "unfinished": true}));
    let previous = {
        let mut adapter = fixture.adapter();
        // Dropping the adapter kills and reaps the fake server without a graceful stop.
        fixture.start(&mut adapter).unwrap()
    };
    let mut restarted = fixture.adapter();
    let current = fixture.start(&mut restarted).unwrap();
    assert_eq!(previous.0, current.0);
    assert!(matches!(
        terminal(&mut restarted, &current),
        Status::WaitingForHuman
    ));
    assert_eq!(fixture.requests(routes::MCP), 2);
    assert_eq!(fixture.requests(routes::SESSIONS), 3);
    assert_eq!(fixture.requests(&routes::prompt("ses_fake")), 1);
}

#[test]
fn render_is_pure_even_when_it_refuses_a_credential_in_the_document() {
    let fixture = Fixture::new(json!({}));
    let mut adapter = fixture.adapter();
    let empty = fixture.root.join("empty");
    fs::create_dir(&empty).unwrap();
    adapter.settings.cwd = empty.clone();
    adapter.settings.domains = Some("code,product".into());
    let body = render_config(&adapter.settings).unwrap();
    assert!(body.contains("{env:HBOARD_DOMAINS}"));
    assert!(!body.contains("code,product"));
    assert!(!body.contains(&fixture.token));
    assert_eq!(fs::read_dir(&empty).unwrap().count(), 0);
    adapter.settings.hboard_binary = PathBuf::from(&fixture.token);
    assert_eq!(
        render_config(&adapter.settings).unwrap_err().queue_code(),
        CONFIG.queue_code()
    );
    assert_eq!(fs::read_dir(empty).unwrap().count(), 0);
}

#[test]
fn config_writer_preserves_order_and_writes_only_explicit_actions() {
    let fixture = Fixture::new(json!({}));
    let mut adapter = fixture.adapter();
    adapter.settings.rules = vec![("z".into(), Rule::Allow), ("a".into(), Rule::Deny)];
    let path = write_config(&adapter.settings).unwrap();
    let body = fs::read_to_string(path).unwrap();
    assert!(body.contains(concat!(
        r#""permission":{"*":"deny","#,
        r#""hboard_join":"allow","hboard_claim_next":"allow","hboard_heartbeat":"allow","hboard_request_approval":"allow","hboard_record_learning":"allow","hboard_report_papercut":"allow","hboard_read_item":"allow","hboard_list_items":"allow","hboard_add_fact":"allow","hboard_ask":"allow","hboard_submit":"allow","hboard_peek_work":"allow","hboard_wait_for_work":"allow","z":"allow","a":"deny"}"#
    )));
    assert!(!body.contains(&fixture.token));
}

#[test]
fn permission_config_goldens() {
    let fixture = Fixture::new(json!({}));
    let mut adapter = fixture.adapter();
    adapter.settings.hboard_binary = "/hboard".into();
    for (shape, grants, extra) in [
        (
            "manager",
            &["answer_question", "pass_up"][..],
            r#","hboard_answer_question":"allow","hboard_pass_up":"allow","hboard_submit":"allow""#,
        ),
        ("executor", &["submit"], r#","hboard_submit":"allow""#),
        (
            "validator",
            &["verify"],
            r#","hboard_submit":"allow","hboard_verify":"allow""#,
        ),
        (
            "sans classe",
            &["read_item", "claim_next"],
            r#","hboard_submit":"allow""#,
        ),
        ("sans grant", &[], r#","hboard_submit":"allow""#),
        (
            "avec domaines (listing role)",
            &["submit", "verify"],
            r#","hboard_submit":"allow","hboard_verify":"allow""#,
        ),
        (
            "catégorie test",
            &["verify", "list_items"],
            r#","hboard_submit":"allow","hboard_verify":"allow""#,
        ),
    ] {
        let names = grants
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>();
        adapter.settings.rules = render_permissions(&names);
        let body = fs::read_to_string(write_config(&adapter.settings).unwrap()).unwrap();
        let expected = concat!(
            r#"{"permission":{"*":"deny","hboard_join":"allow","hboard_claim_next":"allow","hboard_heartbeat":"allow","hboard_request_approval":"allow","hboard_record_learning":"allow","hboard_report_papercut":"allow","hboard_read_item":"allow","hboard_list_items":"allow","hboard_add_fact":"allow","hboard_ask":"allow""#,
            "{}",
            r#","hboard_peek_work":"allow","hboard_wait_for_work":"allow"},"mcp":{"hboard":{"command":["/hboard","mcp"],"enabled":true,"environment":{"HBOARD_TOKEN":"{env:HBOARD_TOKEN}","HBOARD_URL":"{env:HBOARD_URL}"},"type":"local"}}}"#,
            "\n"
        ).replace("{}", extra);
        assert_eq!(body, expected, "{shape}");
        assert!(!body.contains(&fixture.token));
    }
}

#[test]
fn permission_order_and_grant_removal() {
    fn names(grants: &[String]) -> Vec<String> {
        render_permissions(grants)
            .into_iter()
            .filter_map(|(name, rule)| matches!(rule, Rule::Allow).then_some(name))
            .collect()
    }

    let mut grants = hboard_mcp::tools::tool_names()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let all = names(&grants);
    grants.reverse();
    assert_eq!(all, names(&grants));
    for index in 0..grants.len() {
        let mut reduced = grants.clone();
        reduced.remove(index);
        assert!(names(&reduced).iter().all(|allow| all.contains(allow)));
    }
}

#[test]
fn canary_stays_out_of_prompt_diagnostics_and_every_fixture_file() {
    let fixture = Fixture::new(json!({"events": "permission.asked"}));
    let mut adapter = fixture.adapter();
    let session = fixture.start(&mut adapter).unwrap();
    assert!(matches!(terminal(&mut adapter, &session), Status::Done));
    let attempt = adapter.start(StartSpec {
        role: "executor",
        project: "fake",
        cwd: &fixture.root,
        harness: "opencode",
        initial_text: &fixture.token,
    });
    assert!(attempt.is_err());
    assert!(!format!("{attempt:?} {session:?} {adapter:?}").contains(&fixture.token));
    assert_eq!(fixture.requests(&routes::prompt("ses_fake")), 1);
    drop(adapter);
    for entry in fs::read_dir(&fixture.root).unwrap() {
        let entry = entry.unwrap();
        let bytes = fs::read(entry.path()).unwrap();
        assert!(
            !bytes
                .windows(fixture.token.len())
                .any(|window| window == fixture.token.as_bytes()),
            "canary in {}",
            entry.file_name().to_string_lossy()
        );
    }
}
