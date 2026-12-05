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
    let marker = "runner_main6runner6config";
    assert!(
        symbols(env!("CARGO_BIN_EXE_hboard-runner")).contains(marker)
            || symbols(env!("CARGO_BIN_EXE_hboard-runner")).contains("hboard_runner6runner6config")
    );
    let daemon = symbols(env!("CARGO_BIN_EXE_hboard"));
    assert!(!daemon.contains("6runner6config"));
    assert!(!daemon.contains("10RoleRunner"));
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
        "Error: Custom { kind: Other, error: \"E-RUN-003\" }"
    );
    assert_eq!(rejected.stdout, [] as [u8; 0]);
    let stopped = runner().arg("stop").output().unwrap();
    assert!(stopped.status.success());
    assert_eq!(stopped.stderr, [] as [u8; 0]);
    assert_eq!(stopped.stdout, [] as [u8; 0]);
    assert!(config_dir.join("runner.stop").is_file());
    std::fs::remove_dir_all(home).unwrap();
}
