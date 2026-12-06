use std::io::{BufRead, BufReader, Write as _};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use super::{pair, Access, Target, AUTH, BUILD, CONTROL, LOST, PROTOCOL, T3};
use crate::runner::{
    durable, Adapter, Billing, Clock, Failure, Limits, OwnerRun, QueueKey, QueueSource, RoleRunner,
    StartSpec, Status,
};

const CANARY: &str = "pl84-pairing-canary-not-a-credential";
const CLIENT_CANARY: &str = "fixture-existing-client-canary";

struct Fake(Child);

struct Directory(std::path::PathBuf);

impl Drop for Directory {
    fn drop(&mut self) {
        let _redacted = std::fs::remove_dir_all(&self.0);
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn server(refuse: bool, fault: &str) -> (Fake, reqwest::Url) {
    let mut child = Fake(
        Command::new("python3")
            .args(["-u", "-c", include_str!("fake.py")])
            .env("HBOARD_TEST_T3_PAIRING", CANARY)
            .env("HBOARD_TEST_T3_REFUSE", if refuse { "yes" } else { "no" })
            .env("HBOARD_TEST_T3_FAULT", fault)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut port = String::new();
    BufReader::new(child.0.stdout.take().unwrap())
        .read_line(&mut port)
        .unwrap();
    let port: u16 = port.trim().parse().unwrap();
    (
        child,
        reqwest::Url::parse(&format!("http://127.0.0.1:{port}")).unwrap(),
    )
}

#[test]
fn pairing_negotiates_both_access_levels() {
    for access in [Access::Read, Access::Operate] {
        let (_server, origin) = server(false, "");
        assert_eq!(
            pair(&origin, CANARY, access, None).and_then(|mut connection| connection.initialize()),
            Ok(())
        );
    }
}

#[test]
fn initialize_accepts_event_stream_response() {
    let (_server, origin) = server(false, "sse");
    let mut connection = pair(&origin, CANARY, Access::Read, None).unwrap();
    assert_eq!(connection.initialize(), Ok(()));
}

#[test]
fn pairing_refusal_does_not_echo_code() {
    let (_server, origin) = server(false, "");
    assert!(matches!(
        pair(&origin, "wrong-canary", Access::Read, None),
        Err(AUTH)
    ));
}

#[test]
fn pairing_refuses_non_loopback_origin_before_transport() {
    let remote = reqwest::Url::parse("http://192.0.2.1:12345").unwrap();
    assert!(matches!(
        pair(&remote, CANARY, Access::Read, None),
        Err(AUTH)
    ));
}

#[test]
fn token_exchange_refusal_does_not_echo_verifier() {
    let (_server, origin) = server(true, "");
    assert!(matches!(
        pair(&origin, CANARY, Access::Operate, None),
        Err(AUTH)
    ));
}

fn initialize_with_build_fault(fault: &str) -> Result<(), &'static str> {
    let (_server, origin) = server(false, fault);
    pair(&origin, CANARY, Access::Read, None)
        .unwrap()
        .initialize()
}

#[test]
fn server_build_without_v_is_accepted() {
    assert_eq!(initialize_with_build_fault(""), Ok(()));
}

#[test]
fn server_build_with_one_v_is_accepted() {
    assert_eq!(initialize_with_build_fault("build-v"), Ok(()));
}

#[test]
fn server_build_with_two_vs_is_refused() {
    assert_eq!(initialize_with_build_fault("build-vv"), Err(BUILD));
}

#[test]
fn server_build_with_other_date_is_refused() {
    assert_eq!(initialize_with_build_fault("build-date"), Err(BUILD));
}

#[test]
fn server_build_with_other_number_is_refused() {
    assert_eq!(initialize_with_build_fault("build-number"), Err(BUILD));
}

#[test]
fn empty_server_build_is_refused() {
    assert_eq!(initialize_with_build_fault("build-empty"), Err(BUILD));
}

#[test]
fn refused_server_build_is_not_disclosed() {
    let error = initialize_with_build_fault("build").unwrap_err();
    assert_eq!(error, BUILD);
    assert!(!error.contains("pl112-server-build-canary"));
}

#[test]
fn unexpected_protocol_is_refused() {
    let (_server, origin) = server(false, "protocol");
    let mut connection = pair(&origin, CANARY, Access::Read, None).unwrap();
    assert_eq!(connection.initialize(), Err(PROTOCOL));
}

#[test]
fn mismatched_oauth_state_is_refused() {
    let (_server, origin) = server(false, "state");
    assert!(matches!(
        pair(&origin, CANARY, Access::Read, None),
        Err(AUTH)
    ));
}

#[test]
fn insufficient_scope_is_refused() {
    let (_server, origin) = server(false, "scope");
    assert!(matches!(
        pair(&origin, CANARY, Access::Operate, None),
        Err(AUTH)
    ));
}

#[test]
fn refused_mcp_bearer_is_not_replaced() {
    let (_server, origin) = server(false, "bearer");
    let mut connection = pair(&origin, CANARY, Access::Operate, None).unwrap();
    assert_eq!(connection.initialize(), Err(AUTH));
}

#[test]
fn supervised_interrupt_acknowledgement_is_distinct_from_missing_thread() {
    let (_server, origin) = server(false, "");
    let mut connection = pair(&origin, CANARY, Access::Operate, None).unwrap();
    connection.initialize().unwrap();
    assert_eq!(connection.request_interrupt("fake-thread"), Ok(()));
    assert_eq!(connection.request_interrupt("missing-thread"), Err(CONTROL));
}

#[test]
fn read_only_connection_refuses_interrupt() {
    let (_server, origin) = server(false, "");
    let mut connection = pair(&origin, CANARY, Access::Read, None).unwrap();
    connection.initialize().unwrap();
    assert_eq!(connection.request_interrupt("fake-thread"), Err(CONTROL));
}

#[test]
fn invalidated_mcp_session_is_not_reopened() {
    let (_server, origin) = server(false, "lost");
    let mut connection = pair(&origin, CANARY, Access::Operate, None).unwrap();
    connection.initialize().unwrap();
    assert_eq!(connection.request_interrupt("fake-thread"), Err(LOST));
    assert_eq!(connection.request_interrupt("fake-thread"), Err(LOST));
}

fn adapter(origin: &reqwest::Url) -> T3 {
    adapter_with_limit(origin, 600)
}

fn adapter_with_limit(origin: &reqwest::Url, seconds: u64) -> T3 {
    let mut connection = pair(origin, CANARY, Access::Operate, None).unwrap();
    connection.initialize().unwrap();
    let target: Target = serde_json::from_value(serde_json::json!({
        "project_id": "00000000-0000-0000-0000-000000000002",
        "provider": "cursor",
        "model": "fake-model",
        "max_seconds": seconds
    }))
    .unwrap();
    T3::new(
        "t3",
        Arc::new(Mutex::new(connection)),
        target,
        Billing::Local,
    )
}

fn spec() -> StartSpec<'static> {
    StartSpec {
        role: "builder",
        project: "fake-project",
        cwd: std::path::Path::new("/fake-worktree"),
        harness: "cursor",
        initial_text: "Join and claim through HBoard MCP.",
    }
}

#[test]
fn session_starts_and_interrupt_ack_does_not_confirm_stop() {
    let (_server, origin) = server(false, "");
    let mut adapter = adapter(&origin);
    let session = adapter.start(spec()).unwrap();
    assert!(matches!(adapter.status(&session), Ok(Status::Working)));
    assert_eq!(adapter.interrupt(&session), Ok(()));
    assert!(matches!(adapter.status(&session), Ok(Status::Working)));
    assert!(!adapter.capabilities().stop);
    assert_eq!(adapter.stop(&session), Err(Failure::T3("E-RUN-133")));
}

#[test]
fn pending_supervised_approval_does_not_complete_session() {
    let (_server, origin) = server(false, "approval");
    let mut adapter = adapter(&origin);
    let session = adapter.start(spec()).unwrap();
    assert!(matches!(
        adapter.status(&session),
        Ok(Status::WaitingForHuman)
    ));
}

#[test]
fn restart_loses_session_without_replay() {
    let (_server, origin) = server(false, "restart");
    let mut adapter = adapter(&origin);
    let session = adapter.start(spec()).unwrap();
    assert!(matches!(
        adapter.status(&session),
        Ok(Status::Failed(Failure::T3(LOST)))
    ));
    assert!(matches!(adapter.start(spec()), Err(Failure::T3(LOST))));
}

#[test]
fn mismatched_harness_is_refused_before_launch() {
    let (_server, origin) = server(false, "");
    let mut adapter = adapter(&origin);
    let mut wrong = spec();
    wrong.harness = "codex";
    assert!(matches!(
        adapter.start(wrong),
        Err(Failure::T3("E-RUN-131"))
    ));
    assert_eq!(
        adapter.start(spec()).unwrap().0,
        format!("mcp:launch:{:064x}", 1)
    );
}

#[test]
fn thread_ids_accept_only_mcp_uuid_or_lowercase_launch_hash() {
    use super::adapter::thread_id;
    let uuid = "00000000-0000-0000-0000-00000000000A";
    assert!(thread_id(&format!("mcp:{uuid}")));
    assert!(thread_id(&format!("mcp:launch:{}", "ab".repeat(32))));
    for bad in [
        uuid.to_owned(),
        format!("mcp:launch:{uuid}"),
        format!("mcp:launch:{}", "A".repeat(64)),
        format!("mcp:launch:{}", "g".repeat(64)),
        format!("mcp:launch:{}", "a".repeat(63)),
        format!("mcp:launch:{}", "a".repeat(65)),
        format!("mcp:{uuid}\n"),
    ] {
        assert!(!thread_id(&bad));
    }
}

#[test]
fn thread_statuses_map_to_runner_states() {
    for (state, expected) in [
        ("preparing", Ok(Status::Working)),
        ("starting", Ok(Status::Working)),
        ("running", Ok(Status::Working)),
        ("waiting", Ok(Status::WaitingForHuman)),
        ("idle", Ok(Status::Done)),
        ("completed", Ok(Status::Done)),
        ("error", Ok(Status::Failed(Failure::SessionFailed))),
        ("failed", Ok(Status::Failed(Failure::SessionFailed))),
        ("unknown", Err(Failure::T3("E-RUN-132"))),
    ] {
        let (_server, origin) = server(false, &format!("status-{state}"));
        let mut adapter = adapter(&origin);
        let first = adapter.start(spec()).unwrap();
        let actual = adapter.status(&first);
        assert_eq!(format!("{actual:?}"), format!("{expected:?}"), "{state}");
        if matches!(expected, Ok(Status::Done)) {
            assert_ne!(adapter.start(spec()).unwrap().0, first.0);
        }
    }
}

#[test]
fn duration_limit_ends_locally_without_confirming_stop() {
    let (_server, origin) = server(false, "");
    let mut adapter = adapter_with_limit(&origin, 1);
    let first = adapter.start(spec()).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(1));
    for _ in 0..2 {
        assert!(matches!(
            adapter.status(&first),
            Ok(Status::Failed(Failure::T3("E-RUN-137")))
        ));
    }
    assert_ne!(adapter.start(spec()).unwrap().0, first.0);
    assert_eq!(
        reqwest::blocking::get(origin.join("/fixture/threads").unwrap())
            .unwrap()
            .json::<serde_json::Value>()
            .unwrap(),
        serde_json::json!({"interrupts": 1, "launches": 2})
    );
}

#[test]
fn ambiguous_launch_does_not_publish_reference_or_retry() {
    let (_server, origin) = server(false, "bad-reference");
    let mut adapter = adapter(&origin);
    for _ in 0..2 {
        assert!(matches!(
            adapter.start(spec()),
            Err(Failure::T3("E-RUN-132"))
        ));
    }
}

#[test]
fn owner_cycle_reuses_durable_intent_and_redacts_credentials() {
    struct Offer;
    impl QueueSource for Offer {
        fn claimable(&mut self, _: &QueueKey, _: std::time::Duration) -> Result<u64, Failure> {
            Ok(1)
        }
    }
    struct ClockFixture;
    impl Clock for ClockFixture {
        fn unix_seconds(&self) -> u64 {
            128
        }
    }
    let (_server, origin) = server(false, "restart");
    let mut adapter = adapter(&origin);
    let dir = Directory(std::env::temp_dir().join(format!("pl84-{:016x}", rand::random::<u64>())));
    let mut owner = OwnerRun::acquire(dir.0.clone()).unwrap();
    let intents = dir.0.join("runner/intents");
    durable::directory(&dir.0.join("runner")).unwrap();
    durable::directory(&intents).unwrap();
    let mut role = RoleRunner::new(
        QueueKey {
            project: "fake-project".into(),
            role: "builder".into(),
            team: "build".into(),
            domains: Vec::new(),
            harness: "cursor".into(),
            model_family: "fake".into(),
        },
        spec().cwd.to_owned(),
        spec().initial_text.to_owned(),
        Limits::default(),
    );
    role.store = Some(durable::Store::for_role(&intents, "t3", "fake-project", "builder").unwrap());
    owner
        .cycle(
            &mut role,
            &mut adapter,
            &mut Offer,
            &ClockFixture,
            std::time::Duration::ZERO,
        )
        .unwrap();
    assert!(role.live.is_some());
    owner
        .cycle(
            &mut role,
            &mut adapter,
            &mut Offer,
            &ClockFixture,
            std::time::Duration::ZERO,
        )
        .unwrap();
    assert!(role.live.is_none());
    let intent = role.store.as_ref().unwrap().intent.as_ref().unwrap();
    assert!(matches!(
        intent.phase,
        durable::Phase::Ended {
            reason: Some(durable::EndReason::LostAfterRestart),
            ..
        }
    ));
    let log = std::fs::read_to_string(dir.0.join("runner/runner.log")).unwrap();
    assert!(log.contains(LOST));
    for path in std::fs::read_dir(intents).unwrap() {
        let state = std::fs::read_to_string(path.unwrap().path()).unwrap();
        assert!(!state.contains(CANARY));
        assert!(!state.contains("fake-oauth-bearer"));
    }
    assert!(!log.contains(CANARY));
    assert!(!log.contains("fake-oauth-bearer"));
    drop(adapter);
    assert_counts(&origin, 0, 1, 1);
}

#[test]
fn named_environment_credential_is_not_printed() {
    client_fixture("", None, "runner-ok", 1);
}

#[test]
fn configured_oauth_client_is_reused() {
    client_fixture("reuse", Some(CLIENT_CANARY), "runner-ok", 0);
}

#[test]
fn refused_oauth_client_does_not_register() {
    for fault in ["refuse-client", "refuse-client-token"] {
        client_fixture(fault, Some(CLIENT_CANARY), "E-RUN-138", 0);
    }
}

#[test]
fn empty_oauth_client_environment_does_not_register() {
    client_fixture("empty", Some(""), "E-RUN-134", 0);
}

fn client_fixture(fault: &str, id: Option<&str>, expected: &str, registrations: u64) {
    let (_server, origin) = server(false, fault);
    let output = cleanup_child(&origin, "", id);
    for output in [&output.stdout, &output.stderr] {
        let output = String::from_utf8_lossy(output);
        assert_eq!(output.matches(CLIENT_CANARY).count(), 0);
        assert!(!output.contains(CANARY));
        assert!(!output.contains("fake-oauth-bearer"));
    }
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("1 passed"));
    assert!(stdout.lines().any(|line| line == expected), "{stdout}");
    let count: u64 = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(2))
        .build()
        .unwrap()
        .get(origin.join("/fixture/registrations").unwrap())
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(count, registrations);
    if expected == "runner-ok" {
        assert_counts(&origin, 0, 1, 1);
    } else {
        assert_counts(&origin, 0, 0, 0);
    }
}

fn assert_counts(origin: &reqwest::Url, valid: u64, revokes: u64, probes: u64) {
    let counts: serde_json::Value = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(2))
        .build()
        .unwrap()
        .get(origin.join("/fixture/counts").unwrap())
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(
        counts,
        serde_json::json!({"valid": valid, "revokes": revokes, "probes": probes})
    );
}

#[test]
fn normal_stop_revokes_and_is_idempotent() {
    let (_server, origin) = server(false, "");
    let mut connection = pair(&origin, CANARY, Access::Read, None).unwrap();
    connection.initialize().unwrap();
    assert_counts(&origin, 1, 0, 0);
    connection.revoke();
    connection.revoke();
    drop(connection);
    assert_counts(&origin, 0, 1, 1);
}

fn cleanup_child(
    origin: &reqwest::Url,
    signal: &str,
    client_id: Option<&str>,
) -> std::process::Output {
    let home =
        Directory(std::env::temp_dir().join(format!("t3-cleanup-{:016x}", rand::random::<u64>())));
    let mut child = Command::new(std::env::current_exe().unwrap());
    if let Some(client_id) = client_id {
        child.env("HBOARD_TEST_T3_CLIENT_ID", client_id);
    } else {
        child.env_remove("HBOARD_TEST_T3_CLIENT_ID");
    }
    let output = child
        .args([
            "--exact",
            "runner::t3::tests::cleanup_in_child",
            "--ignored",
            "--nocapture",
        ])
        .env("HBOARD_TEST_T3_ORIGIN", origin.as_str())
        .env("HBOARD_TEST_T3_PAIRING", CANARY)
        .env("HBOARD_TEST_T3_QUEUE", "fixture-queue")
        .env("HBOARD_TEST_T3_SIGNAL", signal)
        .env("HOME", &home.0)
        .output()
        .unwrap();
    assert_no_credentials_on_disk(&home.0);
    output
}

fn assert_no_credentials_on_disk(path: &std::path::Path) {
    for entry in std::fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            assert_no_credentials_on_disk(&entry.path());
        } else {
            let contents = std::fs::read(entry.path()).unwrap();
            let contents = String::from_utf8_lossy(&contents);
            assert_eq!(contents.matches(CLIENT_CANARY).count(), 0);
            assert!(!contents.contains(CANARY));
            assert!(!contents.contains("fake-oauth-bearer"));
        }
    }
}

#[test]
fn owner_stop_revokes() {
    let (_server, origin) = server(false, "");
    let output = cleanup_child(&origin, "", None);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("runner-ok"));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).trim(),
        super::REVOKED
    );
    assert_counts(&origin, 0, 1, 1);
}

#[test]
fn initialization_failures_revoke() {
    for (fault, code) in [
        ("build", BUILD),
        ("protocol", PROTOCOL),
        ("init-transport", AUTH),
    ] {
        let (_server, origin) = server(false, fault);
        let output = cleanup_child(&origin, "", None);
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains(code));
        assert_counts(&origin, 0, 1, 1);
    }
}

#[test]
fn pairing_failure_does_not_revoke() {
    let (_server, origin) = server(true, "");
    assert!(matches!(
        pair(&origin, CANARY, Access::Read, None),
        Err(AUTH)
    ));
    assert_counts(&origin, 0, 0, 0);
}

#[test]
fn revoke_failures_warn_without_canaries() {
    for fault in ["ignore-revoke", "revoke-error"] {
        let (_server, origin) = server(false, fault);
        let output = cleanup_child(&origin, "", None);
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("runner-ok"));
        assert_eq!(
            String::from_utf8_lossy(&output.stderr).trim(),
            super::REVOKE
        );
        for bytes in [&output.stdout, &output.stderr] {
            let text = String::from_utf8_lossy(bytes);
            assert!(!text.contains(CANARY));
            assert!(!text.contains("fake-oauth-bearer"));
        }
        assert_counts(&origin, 1, 1, 1);
    }
}

#[test]
fn local_deadline_revokes_while_connection_is_live() {
    use std::time::{Duration, Instant};
    let (_server, origin) = server(false, "deadline");
    let mut connection = pair(&origin, CANARY, Access::Read, None).unwrap();
    connection.initialize().unwrap();
    std::thread::sleep(
        connection
            .deadline
            .saturating_duration_since(Instant::now())
            + Duration::from_secs(2),
    );
    assert_counts(&origin, 0, 1, 1);
    assert_eq!(connection.initialize(), Err(AUTH));
    drop(connection);
    assert_counts(&origin, 0, 1, 1);
}

#[cfg(unix)]
#[test]
fn shutdown_signals_revoke() {
    for signal in ["TERM", "INT"] {
        let (_server, origin) = server(false, "");
        let output = cleanup_child(&origin, signal, None);
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("runner-ok"));
        assert_counts(&origin, 0, 1, 1);
    }
}

#[test]
#[ignore = "spawned by cleanup tests with a fake loopback server"]
fn cleanup_in_child() {
    let origin = reqwest::Url::parse(&std::env::var("HBOARD_TEST_T3_ORIGIN").unwrap()).unwrap();
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    let root = home.join(".hboard");
    let client = if std::env::var_os("HBOARD_TEST_T3_CLIENT_ID").is_some() {
        "oauth_client_id_env: HBOARD_TEST_T3_CLIENT_ID, "
    } else {
        ""
    };
    let plan = crate::runner::config::Plan {
        queue: Some(
            serde_yaml::from_str(&format!("url: '{origin}'\ntoken_env: HBOARD_TEST_T3_QUEUE"))
                .unwrap(),
        ),
        adapters: serde_yaml::from_str(&format!(
            "t3: {{url: '{origin}', billing: local, secret_env: HBOARD_TEST_T3_PAIRING, \
             {client}t3_target: {{project_id: fixture, provider: fixture, model: fixture}}}}"
        ))
        .unwrap(),
        roles: vec![(
            "t3".into(),
            RoleRunner::new(
                QueueKey {
                    project: "fixture".into(),
                    role: "builder".into(),
                    team: "fixture".into(),
                    domains: Vec::new(),
                    harness: "cursor".into(),
                    model_family: "fixture".into(),
                },
                home,
                "fixture".into(),
                Limits::default(),
            ),
        )],
    };
    let signal = std::env::var("HBOARD_TEST_T3_SIGNAL").unwrap();
    if signal.is_empty() {
        crate::runner::request_stop(&root).unwrap();
    }
    #[cfg(unix)]
    let trigger = (!signal.is_empty())
        .then(|| std::thread::spawn(move || signal_when_ready(&origin, &signal)));
    match crate::runner::drive::run(root, plan) {
        Ok(()) => writeln!(std::io::stdout().lock(), "runner-ok").unwrap(),
        Err(error) => writeln!(std::io::stdout().lock(), "{error}").unwrap(),
    }
    #[cfg(unix)]
    if let Some(trigger) = trigger {
        trigger.join().unwrap();
    }
}

#[cfg(unix)]
fn signal_when_ready(origin: &reqwest::Url, signal: &str) {
    use std::time::{Duration, Instant};

    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(1))
        .build()
        .unwrap();
    let ready = origin.join("/fixture/ready").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let initialized = loop {
        if client
            .get(ready.clone())
            .send()
            .is_ok_and(|response| response.status().is_success())
        {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(Command::new("kill")
        .args([format!("-{signal}"), std::process::id().to_string()])
        .status()
        .unwrap()
        .success());
    assert!(initialized);
}
