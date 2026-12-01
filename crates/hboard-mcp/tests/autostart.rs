#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! S3: unit tests for the shim autostart decision. Pure functions only — no
//! test here contacts any address, loopback or not.

use hboard_mcp::shim::{autostart_allowed, is_loopback_host, url_host_port};

fn temp_home(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "hboard-mcp-autostart-{}-{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join(".hboard")).unwrap();
    d
}

#[test]
fn url_host_port_parses_hosts() {
    assert_eq!(
        url_host_port("http://127.0.0.1:7878"),
        ("127.0.0.1".to_string(), 7878)
    );
    assert_eq!(
        url_host_port("http://[::1]:7878/"),
        ("::1".to_string(), 7878)
    );
    assert_eq!(
        url_host_port("http://localhost"),
        ("localhost".to_string(), 80)
    );
    assert_eq!(
        url_host_port("https://100.64.0.5:7878/x"),
        ("100.64.0.5".to_string(), 7878)
    );
    assert_eq!(
        url_host_port("https://example.com"),
        ("example.com".to_string(), 443)
    );
}

#[test]
fn loopback_hosts_are_exactly_the_three() {
    assert!(is_loopback_host("127.0.0.1"));
    assert!(is_loopback_host("::1"));
    assert!(is_loopback_host("localhost"));
    // The rest of 127.0.0.0/8 is loopback at the IP layer, but the autostart
    // rule is exactly these three hosts (work order 2, S3).
    assert!(!is_loopback_host("127.0.0.2"));
    assert!(!is_loopback_host("100.64.0.5"));
    assert!(!is_loopback_host("example.com"));
    assert!(!is_loopback_host("8.8.8.8"));
}

#[test]
fn autostart_allowed_needs_loopback_url_and_daemon_yaml() {
    let home = temp_home("allowed");
    std::fs::write(home.join(".hboard/daemon.yaml"), "listen: 127.0.0.1:7878\n").unwrap();
    assert!(autostart_allowed("http://127.0.0.1:7878", &home));
    assert!(autostart_allowed("http://[::1]:7878", &home));
    assert!(autostart_allowed("http://localhost:7878", &home));
    // A remote (tailnet or not) host is never autostarted — and this test
    // does not contact it, it only checks the decision.
    assert!(!autostart_allowed("http://100.64.0.5:7878", &home));
    assert!(!autostart_allowed("http://example.com:7878", &home));
    // No daemon.yaml in this HOME: no autostart even on loopback.
    let bare = temp_home("bare");
    assert!(!autostart_allowed("http://127.0.0.1:7878", &bare));
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&bare);
}
