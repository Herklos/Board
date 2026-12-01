#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! M6 acceptance tests (section 19): remote workers / tailnet source check.

use hboard::api::server::is_loopback_or_tailnet;

#[test]
fn tailnet_and_loopback_allowed() {
    assert!(is_loopback_or_tailnet("127.0.0.1"));
    assert!(is_loopback_or_tailnet("::1"));
    assert!(is_loopback_or_tailnet("100.64.0.1"));
    assert!(is_loopback_or_tailnet("100.127.255.254"));
    assert!(is_loopback_or_tailnet("fd7a:115c:a1e0::1"));
}

#[test]
fn outside_tailnet_refused() {
    assert!(!is_loopback_or_tailnet("8.8.8.8"));
    assert!(!is_loopback_or_tailnet("100.63.0.1"));
    assert!(!is_loopback_or_tailnet("100.128.0.1"));
    assert!(!is_loopback_or_tailnet("192.168.1.5"));
}
