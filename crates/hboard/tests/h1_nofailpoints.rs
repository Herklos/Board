#![cfg(not(feature = "failpoints"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! H1 proof that a default build contains no failpoint code path: the string
//! HBOARD_FAILPOINT appears only inside the cfg(feature = "failpoints")
//! branch of the macro, so the compiled binary must not contain it.

#[test]
fn production_binary_has_no_failpoint_code_path() {
    let bin = env!("CARGO_BIN_EXE_hboard");
    let bytes = std::fs::read(bin).unwrap();
    assert!(
        !bytes
            .windows(b"HBOARD_FAILPOINT".len())
            .any(|w| w == b"HBOARD_FAILPOINT"),
        "{} contains HBOARD_FAILPOINT without the failpoints feature",
        bin
    );
}
