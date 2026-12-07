//! Runner CLI and link boundary checks.
#![allow(clippy::unwrap_used, reason = "integration test setup must succeed")]

use std::process::Command;

#[test]
fn daemon_binary_does_not_link_runner() {
    let symbols = |binary: &str| {
        let output = Command::new("nm").arg(binary).output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(symbols(env!("CARGO_BIN_EXE_hboard-runner")).contains("6runner6config"));
    let daemon = symbols(env!("CARGO_BIN_EXE_hboard"));
    assert!(!daemon.contains("6runner6config"));
    assert!(!daemon.contains("6runner6doctor"));
    assert!(!daemon.contains("10RoleRunner"));
}

#[test]
fn doctor_without_sibling_runner_is_informational() {
    let home = std::env::temp_dir().join(format!("hboard-runner-doctor-{}", rand::random::<u64>()));
    std::fs::create_dir(&home).unwrap();
    let isolated = home.join("hboard");
    std::fs::copy(env!("CARGO_BIN_EXE_hboard"), &isolated).unwrap();
    let output = doctor(&isolated, &home);
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert!(rows
        .iter()
        .any(|row| row["level"] == "info" && row["subject"] == "runner not installed"));
    std::fs::remove_dir_all(home).unwrap();
}

fn doctor(binary: &std::path::Path, home: &std::path::Path) -> std::process::Output {
    let cwd = home.join("project");
    std::fs::create_dir(&cwd).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", port.local_addr().unwrap());
    drop(port);
    Command::new(binary)
        .args(["doctor", "--json"])
        .env("HOME", home)
        .env("HBOARD_URL", url)
        .current_dir(cwd)
        .output()
        .unwrap()
}

#[test]
fn doctor_before_first_up_reports_warnings_without_failure() {
    let home = std::env::temp_dir().join(format!("hboard-doctor-pre-up-{}", rand::random::<u64>()));
    let cwd = home.join("project");
    std::fs::create_dir_all(&cwd).unwrap();
    let binary = env!("CARGO_BIN_EXE_hboard");
    let invoke = |args: &[&str]| {
        Command::new(binary)
            .args(args)
            .env("HOME", &home)
            .env_remove("HBOARD_URL")
            .current_dir(&cwd)
            .output()
            .unwrap()
    };
    let init = invoke(&["init"]);
    assert!(init.status.success());
    let output = invoke(&["doctor", "--json"]);
    std::fs::remove_dir_all(home).unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert!(rows.iter().any(|row| row["level"] == "warn"
        && row["subject"]
            .as_str()
            .unwrap()
            .starts_with("ui-secret missing")));
}

#[test]
fn doctor_warns_when_sibling_report_is_unusable() {
    let home = std::env::temp_dir().join(format!("hboard-runner-report-{}", rand::random::<u64>()));
    std::fs::create_dir(&home).unwrap();
    let isolated = home.join("hboard");
    std::fs::copy(env!("CARGO_BIN_EXE_hboard"), &isolated).unwrap();
    std::fs::write(home.join("hboard-runner"), "not an executable").unwrap();
    let output = doctor(&isolated, &home);
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert!(rows
        .iter()
        .any(|row| row["level"] == "warn"
            && row["subject"].as_str().unwrap().starts_with("E-RUN-027")));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn doctor_forwards_sibling_runner_refusal_in_json() {
    let home =
        std::env::temp_dir().join(format!("hboard-runner-forward-{}", rand::random::<u64>()));
    let config = home.join(".hboard");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("runner.yaml"),
        "adapters: {fake: {url: 'http://user:CANARY@localhost'}}\nprojects: {}",
    )
    .unwrap();
    let output = doctor(std::path::Path::new(env!("CARGO_BIN_EXE_hboard")), &home);
    assert_eq!(output.status.code(), Some(2));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains("CANARY"));
    let rows: Vec<serde_json::Value> = serde_json::from_str(&stdout).unwrap();
    assert!(rows
        .iter()
        .any(|row| row["level"] == "fail" && row["subject"] == "E-RUN-020: runner fake billing"));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn runner_stop_command_and_canary_diagnostic() {
    let home = std::env::temp_dir().join(format!("hboard-runner-cli-{}", rand::random::<u64>()));
    let config_dir = home.join(".hboard");
    std::fs::create_dir_all(&config_dir).unwrap();
    let canary = "CANARY_NOT_FOR_OUTPUT";
    std::fs::write(
        config_dir.join("runner.yaml"),
        format!("adapters: {{a: {{url: 'http://user:{canary}@localhost'}}}}\nprojects: {{}}"),
    )
    .unwrap();
    let runner = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hboard"));
        command
            .arg("runner")
            .env("HOME", &home)
            .env("TEST_SECRET", canary);
        command
    };
    let rejected = runner().output().unwrap();
    assert!(!rejected.status.success());
    assert_eq!(
        String::from_utf8(rejected.stderr).unwrap().trim(),
        "E-RUN-003"
    );
    let empty: [u8; 0] = [];
    assert_eq!(rejected.stdout, empty);
    let stopped = runner().arg("stop").output().unwrap();
    assert!(stopped.status.success());
    assert_eq!(stopped.stderr, empty);
    let marker = config_dir.join("runner/runner.stop");
    assert_eq!(
        String::from_utf8(stopped.stdout).unwrap().trim(),
        format!("Stop requested; marker: {}", marker.display())
    );
    assert!(marker.is_file());
    let paused = runner().arg("run").output().unwrap();
    assert!(paused.status.success());
    assert_eq!(
        String::from_utf8(paused.stdout).unwrap().trim(),
        format!(
            "Stop marker present: remove {} or run hboard runner resume",
            marker.display()
        )
    );
    for message in ["Stop marker cleared", "No stop marker present"] {
        let resumed = runner().arg("resume").output().unwrap();
        assert!(resumed.status.success());
        assert!(String::from_utf8(resumed.stdout)
            .unwrap()
            .starts_with(message));
        assert!(!marker.exists());
    }
    std::fs::remove_dir_all(home).unwrap();
}
