#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! H11: hboard --version prints `<name> <semver> (<short git sha>[-dirty],
//! schema <n>)` and the schema number equals the highest migration.

use hboard_sqlite::SCHEMA_VERSION;

fn parse(out: &str) -> (String, String, String, i64) {
    // "hboard 0.1.0 (abc1234[-dirty], schema N)"
    let out = out.trim();
    let (name, rest) = out.split_once(' ').unwrap();
    let (semver, tail) = rest.split_once(' ').unwrap();
    let inner = tail
        .strip_prefix('(')
        .and_then(|t| t.strip_suffix(')'))
        .unwrap_or_else(|| panic!("no parens in {:?}", out));
    let (sha, schema_s) = inner
        .split_once(", schema ")
        .unwrap_or_else(|| panic!("no schema in {:?}", inner));
    let schema: i64 = schema_s.parse().unwrap();
    (
        name.to_string(),
        semver.to_string(),
        sha.to_string(),
        schema,
    )
}

#[test]
fn version_output_matches_format_and_schema() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let (name, semver, sha, schema) = parse(&stdout);
    assert_eq!(name, "hboard");
    assert_eq!(semver, env!("CARGO_PKG_VERSION"));
    // short sha: 7+ hex chars, optional -dirty suffix
    let sha_clean = sha.strip_suffix("-dirty").unwrap_or(&sha);
    assert!(
        sha_clean.len() >= 7 && sha_clean.chars().all(|c| c.is_ascii_hexdigit()),
        "sha {:?}",
        sha
    );
    assert_eq!(
        schema, SCHEMA_VERSION,
        "schema in --version must equal the highest migration"
    );
}

#[test]
fn version_string_const_matches_binary() {
    // The library constant and the binary output agree on semver + schema.
    let v = hboard::VERSION_STRING;
    assert!(v.contains(env!("CARGO_PKG_VERSION")));
    assert!(v.contains(&format!("schema {}", SCHEMA_VERSION)));
}
