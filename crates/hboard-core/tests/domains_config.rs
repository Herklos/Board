#![allow(clippy::unwrap_used, reason = "integration test assertions")]
//! Domain catalog loading and validation.

use hboard_core::config::BoardConfig;
use std::path::PathBuf;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("hboard-domain-config-{}-{id}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn assert_error(&self, yaml: &str, code: &str, key: &str) {
        std::fs::write(self.0.join("domains.yaml"), yaml).unwrap();
        let err = BoardConfig::load(&self.0).err().unwrap();
        assert!(
            err.contains(code) && err.contains("domains.yaml") && err.contains(key),
            "{err}"
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ignored = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn absent_catalog_has_default_domain() {
    let dir = Fixture::new();
    let config = BoardConfig::load(&dir.0).unwrap();
    assert_eq!(config.domains.default_domain, "default");
    assert_eq!(config.domains.domains.len(), 1);
    assert!(config.domains.domains.contains_key("default"));
}

#[test]
fn domain_errors_name_the_setting_and_use_stable_codes() {
    let dir = Fixture::new();
    let valid = "default_domain: code\ndomains:\n  code:\n    title: Code\n    summary: Build\n    icon: code\n";
    for (yaml, code, key) in [
        (
            valid.replacen("default_domain: code\n", "", 1),
            "068",
            "default_domain",
        ),
        (
            valid.replace("default_domain: code", "default_domain: missing"),
            "068",
            "default_domain",
        ),
        (valid.replace("code", "Bad!"), "069", "Bad!"),
        (
            format!("{valid}    workflows: [missing]\n"),
            "070",
            "workflows",
        ),
        (
            format!("{valid}    skills: {{executor: ../outside}}\n"),
            "071",
            "skills.executor",
        ),
        (
            format!("{valid}    grants: {{tools: [missing]}}\n"),
            "072",
            "grants.tools",
        ),
        (
            format!("{valid}    grants: {{reads: [missing]}}\n"),
            "072",
            "grants.reads",
        ),
        (valid.replace("icon: code", "icon: missing"), "073", "icon"),
        (
            format!("{valid}    ready: {}\n", "a".repeat(401)),
            "074",
            "ready",
        ),
        (format!("{valid}    done: \"bad\\u0001\"\n"), "074", "done"),
        (
            format!("{valid}    credentials: ['alias with spaces']\n"),
            "075",
            "credentials",
        ),
        (
            format!("{valid}    credentials: ['alias=label']\n"),
            "075",
            "credentials",
        ),
        (
            format!("{valid}    credentials: [{}]\n", "A".repeat(65)),
            "075",
            "credentials",
        ),
        (
            format!("{valid}  code: {{title: Two, summary: Build, icon: code}}\n"),
            "076",
            "code",
        ),
        (
            format!("{valid}    unexpected: true\n"),
            "002",
            "unexpected",
        ),
        (
            format!("{valid}    skills: {{builder: build}}\n"),
            "002",
            "builder",
        ),
    ] {
        dir.assert_error(&yaml, &format!("E-CFG-{code}"), key);
    }
}

#[test]
fn domain_skills_do_not_require_the_future_roles() {
    let dir = Fixture::new();
    for skill in ["plan", "build", "verify"] {
        std::fs::create_dir_all(dir.0.join("skills").join(skill)).unwrap();
    }
    std::fs::write(
        dir.0.join("domains.yaml"),
        "
default_domain: code
domains:
  code:
    title: Code
    summary: Build
    icon: code
    skills: { manager: plan, executor: build, validator: verify }
    grants: { tools: [read] }
",
    )
    .unwrap();
    let config = BoardConfig::load(&dir.0).unwrap();
    assert!(config.roles.roles.is_empty());
    assert_eq!(config.domains.domains.len(), 1);
}

#[test]
fn shipped_catalog_loads_all_five_domains() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/hboard");
    let config = BoardConfig::load(&path).unwrap();
    assert_eq!(config.domains.default_domain, "code");
    let names: Vec<_> = config.domains.domains.keys().map(String::as_str).collect();
    assert_eq!(names, ["code", "growth", "ops", "product", "security"]);
}

#[test]
fn absent_and_empty_grants_are_distinct_and_land_is_known() {
    let dir = Fixture::new();
    let base = "default_domain: code\ndomains:\n  code: {title: Code, summary: Build, icon: code";
    for (suffix, expected) in [
        ("", None),
        (", grants: {}", Some(Vec::new())),
        (", grants: {tools: [land]}", Some(vec!["land".into()])),
    ] {
        std::fs::write(dir.0.join("domains.yaml"), format!("{base}{suffix}}}\n")).unwrap();
        let config = BoardConfig::load(&dir.0).unwrap();
        assert_eq!(
            config
                .domains
                .domains
                .get("code")
                .and_then(|domain| domain.grants.as_ref())
                .map(|grants| grants.tools.clone()),
            expected
        );
    }
}
