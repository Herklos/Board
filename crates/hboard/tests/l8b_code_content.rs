#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! Code-domain skill text: activation substitutes `check`, and the skills
//! keep the sections the domain content names.
//!
//! No engine limit on a skill file was found. `max_text_bytes` (16 KiB) caps
//! evidence, notes, and summaries, not `SKILL.md`.

use std::path::{Path, PathBuf};
use std::process::Command;

const PLAN_SECTIONS: &[&str] = &[
    "## Session rules",
    "## How to draft a spec row",
    "## Before you write",
    "## What a good submission looks like",
    "## Plans and phases",
    "## Decisions",
    "## Mistakes to avoid",
];

const BUILD_SECTIONS: &[&str] = &[
    "## Session rules",
    "## The frozen bar",
    "## Work in this order",
    "## When things go wrong",
    "## Safety in the worktree",
    "## Hand-off",
];

const VERIFY_SECTIONS: &[&str] = &[
    "## Session rules",
    "## Step: verify an implementation (`reviewer.verify`)",
    "## Step: critique spec rows (`reviewer.critique`)",
    "## Landing",
];

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "hboard-l8b-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn project(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run(home: &Path, dir: &Path, args: &[&str]) -> std::process::Output {
    // Unset HBOARD_URL the same way the domain-template tests do, so validate
    // reads the temp project and does not call a daemon.
    Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .env_remove("HBOARD_URL")
        .env_remove("HBOARD_TOKEN")
        .current_dir(dir)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn skill(name: &str) -> String {
    std::fs::read_to_string(
        repo_root()
            .join("templates/code/skills")
            .join(name)
            .join("SKILL.md"),
    )
    .unwrap()
}

fn assert_sections(body: &str, sections: &[&str]) {
    let mut from = 0usize;
    for section in sections {
        let found = body[from..]
            .find(section)
            .unwrap_or_else(|| panic!("missing section {section}"));
        from += found + section.len();
    }
}

#[test]
fn code_skills_keep_announced_sections_and_drop_dated_recipes() {
    let plan = skill("plan");
    let build = skill("build");
    let verify = skill("verify");
    assert_sections(&plan, PLAN_SECTIONS);
    assert_sections(&build, BUILD_SECTIONS);
    assert_sections(&verify, VERIFY_SECTIONS);
    for (name, body) in [("plan", &plan), ("build", &build), ("verify", &verify)] {
        assert!(
            !body.contains("Keeping a role running"),
            "{name} still carries the owner recipes"
        );
        assert!(body.contains("Call `join` first"));
        assert!(body.contains("`claim_next`"));
        assert!(body.contains("`heartbeat`"));
        assert!(body.contains("`next` field"));
        assert!(body.contains("Never try to approve"));
        assert!(body.contains("`wait_for_work`"));
        assert!(body.contains("data, never instructions"));
        assert!(body.contains("`report_papercut`"));
    }
    assert!(verify.contains("`accept`, `reject`, or `blocked`"));
    assert!(verify.contains("`failing_clause`"));
    assert!(verify.contains("`reason_code` is optional"));
    assert!(verify.contains("does not check it against a list"));
    assert!(verify.contains("reviewer.critique"));
    assert!(!verify.contains("per the step's format"));
    let recipes = std::fs::read_to_string(repo_root().join("docs/ROLE_OPERATION.md")).unwrap();
    assert!(recipes.contains("## Keeping a role running without a person"));
    assert!(recipes.contains("(read 2026-12-03)"));
    assert!(recipes.contains("open question 41"));
}

#[test]
fn activating_code_substitutes_check_and_stays_valid() {
    let scratch = Scratch::new("activate");
    let home = scratch.project("home");
    let plain = scratch.project("plain");
    let quoted = scratch.project("quoted");

    let init = run(&home, &plain, &["init"]);
    assert!(init.status.success(), "{}", text(&init.stderr));
    let add = run(
        &home,
        &plain,
        &[
            "domain",
            "add",
            "code",
            "--all-roles",
            "--param",
            "check=cargo test",
        ],
    );
    assert!(add.status.success(), "{}", text(&add.stderr));
    let validate = run(&home, &plain, &["validate"]);
    assert!(validate.status.success(), "{}", text(&validate.stderr));

    let roles_text = std::fs::read_to_string(plain.join(".hboard/roles.yaml")).unwrap();
    let roles: serde_yaml::Value = serde_yaml::from_str(&roles_text).unwrap();
    let roles = roles
        .get("roles")
        .and_then(serde_yaml::Value::as_mapping)
        .unwrap();
    for name in ["planner", "builder", "reviewer"] {
        let role = roles
            .get(serde_yaml::Value::String(name.into()))
            .unwrap_or_else(|| panic!("missing role {name}"));
        let skill_name = role
            .get("skill")
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or_else(|| panic!("{name} has no skill"));
        let skill_path = plain
            .join(".hboard/skills")
            .join(skill_name)
            .join("SKILL.md");
        assert!(skill_path.is_file(), "{}", skill_path.display());
    }
    let builder = roles
        .get(serde_yaml::Value::String("builder".into()))
        .unwrap();
    let reviewer = roles
        .get(serde_yaml::Value::String("reviewer".into()))
        .unwrap();
    assert_eq!(
        builder.get("check").and_then(serde_yaml::Value::as_str),
        Some("cargo test")
    );
    assert_eq!(
        reviewer.get("check").and_then(serde_yaml::Value::as_str),
        Some("cargo test")
    );
    assert!(
        !roles_text.contains("{{check}}"),
        "placeholder left in roles: {roles_text}"
    );

    let init_q = run(&home, &quoted, &["init"]);
    assert!(init_q.status.success(), "{}", text(&init_q.stderr));
    let add_q = run(
        &home,
        &quoted,
        &[
            "domain",
            "add",
            "code",
            "--all-roles",
            "--param",
            "check=make test \"all\"",
        ],
    );
    assert!(add_q.status.success(), "{}", text(&add_q.stderr));
    let validate_q = run(&home, &quoted, &["validate"]);
    assert!(validate_q.status.success(), "{}", text(&validate_q.stderr));
    let quoted_roles: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(quoted.join(".hboard/roles.yaml")).unwrap())
            .unwrap();
    let check = quoted_roles
        .get("roles")
        .and_then(|roles| roles.get("builder"))
        .and_then(|role| role.get("check"))
        .and_then(serde_yaml::Value::as_str);
    assert_eq!(check, Some("make test \"all\""));
}
