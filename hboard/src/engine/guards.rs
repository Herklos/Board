//! Fixed list of guards. No guard can be added by configuration.

/// The built-in guard names, as constants so renaming is one edit.
pub const SPEC_ROWS_APPROVED: &str = "spec_rows_approved";
pub const TESTS_PASS: &str = "tests_pass";
pub const HUMAN_APPROVE: &str = "human.approve";
pub const VERIFIER_ACCEPT: &str = "verifier.accept";
pub const WITHIN_LOOP_LIMIT: &str = "within_loop_limit";

/// All guard names.
pub const ALL_GUARDS: &[&str] = &[
    SPEC_ROWS_APPROVED,
    TESTS_PASS,
    HUMAN_APPROVE,
    VERIFIER_ACCEPT,
    WITHIN_LOOP_LIMIT,
];

/// Check a guard name is valid.
pub fn is_known(name: &str) -> bool {
    ALL_GUARDS.contains(&name)
}
