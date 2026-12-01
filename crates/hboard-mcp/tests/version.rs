#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! H11: hboard-mcp --version prints the same shape with schema 0 (no database).

#[test]
fn mcp_version_output_matches_format() {
    for flag in ["--version", "-V"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_hboard-mcp"))
            .arg(flag)
            .output()
            .unwrap();
        assert!(out.status.success());
        let stdout = String::from_utf8_lossy(&out.stdout);
        let line = stdout.trim();
        assert!(line.starts_with("hboard-mcp "), "{}", line);
        let rest = line.strip_prefix("hboard-mcp ").unwrap();
        let (semver, tail) = rest.split_once(' ').unwrap();
        assert_eq!(semver, env!("CARGO_PKG_VERSION"));
        assert!(tail.starts_with('(') && tail.ends_with(')'), "{}", tail);
        let inner = tail.get(1..tail.len() - 1).expect("in range");
        let (sha, schema) = inner.split_once(", schema ").unwrap();
        let sha_clean = sha.strip_suffix("-dirty").unwrap_or(sha);
        assert!(
            sha_clean.len() >= 7 && sha_clean.chars().all(|c| c.is_ascii_hexdigit()),
            "{}",
            sha
        );
        assert_eq!(schema, "0");
    }
}
