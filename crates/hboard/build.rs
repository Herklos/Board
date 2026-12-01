//! H11: embed the short git sha (and dirty flag) and the schema version in
//! the binary. Falls back to "unknown"/"0" outside a git checkout. No
//! dependencies.

fn main() {
    let sha = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into());
    let dirty = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| !o.stdout.is_empty())
        .unwrap_or(false);
    // Schema version: parse the const out of hboard-sqlite's source so the
    // two never drift.
    let src = std::fs::read_to_string("../hboard-sqlite/src/lib.rs").unwrap_or_default();
    let schema = src
        .split("pub const SCHEMA_VERSION: i64 = ")
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .and_then(|n| n.trim().parse::<i64>().ok())
        .unwrap_or(0);
    println!("cargo:rustc-env=HB_GIT_SHA={sha}");
    println!(
        "cargo:rustc-env=HB_GIT_DIRTY={}",
        if dirty { "-dirty" } else { "" }
    );
    println!("cargo:rustc-env=HB_SCHEMA={schema}");
}
