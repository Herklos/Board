#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use sha2::{Digest as _, Sha256};

use super::*;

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
        adapter.start(StartSpec {
            role: "executor",
            project: "fake",
            cwd: &self.root,
            harness: "opencode",
            initial_text: "Join and work the queue.",
        })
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
fn config_writer_preserves_order_and_writes_only_explicit_actions() {
    let fixture = Fixture::new(json!({}));
    let mut adapter = fixture.adapter();
    adapter.settings.rules = vec![("z".into(), Rule::Allow), ("a".into(), Rule::Deny)];
    let path = write_config(&adapter.settings).unwrap();
    let body = fs::read_to_string(path).unwrap();
    assert!(body.contains(concat!(
        r#""permission":{"*":"deny","#,
        r#""hboard_join":"allow","hboard_claim_next":"allow","hboard_heartbeat":"allow","hboard_request_approval":"allow","hboard_record_learning":"allow","hboard_report_papercut":"allow","hboard_read_item":"allow","hboard_list_items":"allow","hboard_add_fact":"allow","hboard_ask":"allow","hboard_peek_work":"allow","hboard_wait_for_work":"allow","z":"allow","a":"deny"}"#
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
            r#","hboard_answer_question":"allow","hboard_pass_up":"allow""#,
        ),
        ("executor", &["submit"], r#","hboard_submit":"allow""#),
        ("validator", &["verify"], r#","hboard_verify":"allow""#),
        ("sans classe", &["read_item", "claim_next"], ""),
        ("sans grant", &[], ""),
        (
            "avec domaines (listing role)",
            &["submit", "verify"],
            r#","hboard_submit":"allow","hboard_verify":"allow""#,
        ),
        (
            "catégorie test",
            &["verify", "list_items"],
            r#","hboard_verify":"allow""#,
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
