//! H11: embed the short git sha (and dirty flag). The shim has no database,
//! so its schema number is 0. Falls back to "unknown" outside a git checkout.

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
    println!("cargo:rustc-env=HB_GIT_SHA={sha}");
    println!(
        "cargo:rustc-env=HB_GIT_DIRTY={}",
        if dirty { "-dirty" } else { "" }
    );
}
