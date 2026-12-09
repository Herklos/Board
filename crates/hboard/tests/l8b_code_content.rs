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

use hboard::JsonField;
use hboard_core::config::workflows::BoardConfig;
use hboard_core::engine::clock::FakeClock;
use hboard_core::engine::machine::{Engine, EngineConfig, EngineError};
use hboard_core::store::{Agent, Store as _};
use hboard_sqlite::SqliteStore;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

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

fn assert_activated_skill(project: &Path, skill_name: &str) {
    let skill_path = project
        .join(".hboard/skills")
        .join(skill_name)
        .join("SKILL.md");
    let template = repo_root()
        .join("templates/code/skills")
        .join(skill_name)
        .join("SKILL.md");
    assert_eq!(
        std::fs::read(&skill_path).unwrap(),
        std::fs::read(&template).unwrap(),
        "{}",
        skill_path.display()
    );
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
        assert_activated_skill(&plain, skill_name);
    }
    let plan_skill = std::fs::read_to_string(plain.join(".hboard/skills/plan/SKILL.md")).unwrap();
    assert!(plan_skill.contains("refused with `no_commit`"));
    assert!(
        plan_skill.contains("the step stays `leased` to you, and the reviewer is not offered it")
    );
    assert!(plan_skill.contains("send `draft` as that stand-in"));
    assert!(!plan_skill.contains("only then offers it to the reviewer"));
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

fn tool_code(error: EngineError) -> String {
    match error {
        EngineError::Tool(tool) => tool.code,
        EngineError::Store(store) => panic!("expected a tool refusal, got {store:?}"),
    }
}

fn code_engine(project: &Path) -> (Engine, Arc<SqliteStore>) {
    let board = BoardConfig::load(&project.join(".hboard")).unwrap();
    let store = Arc::new(SqliteStore::in_memory().unwrap());
    let clock = Arc::new(FakeClock::new(1_700_000_000));
    let engine = Engine::new(
        Arc::<SqliteStore>::clone(&store),
        clock,
        EngineConfig {
            board,
            project: "default".into(),
            ..EngineConfig::default()
        },
    );
    let domain = engine.config.board.domains.default_domain.clone();
    for (id, role, token) in [
        ("p-lap", "planner", "p-tok"),
        ("r-lap", "reviewer", "r-tok"),
    ] {
        store
            .create_agent(&Agent {
                id: id.into(),
                role: role.into(),
                machine: "laptop".into(),
                token_hash: token_hash(token),
                last_seen_at: None,
                project: String::new(),
                created_at: None,
                revoked_at: None,
                memberships: None,
            })
            .unwrap();
        store
            .set_agent_domains(id, std::slice::from_ref(&domain))
            .unwrap();
    }
    (engine, store)
}

fn session(engine: &Engine, token: &str, model: &str, role: &str, key: &str) -> String {
    engine
        .join(token, "harness", model, None, "product", role, key)
        .unwrap()
        .json_field("session_id")
        .as_str()
        .unwrap()
        .to_string()
}

fn token_hash(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    hex::encode(hasher.finalize())
}

/// One spec-change pass on the activated code domain: an empty commit never
/// reaches the reviewer, and critique is `verify` on the planner's step.
#[test]
fn spec_change_critique_is_verify_on_the_planner_step() {
    let scratch = Scratch::new("critique");
    let home = scratch.project("home");
    let project = scratch.project("project");
    let init = run(&home, &project, &["init"]);
    assert!(init.status.success(), "{}", text(&init.stderr));
    let add = run(
        &home,
        &project,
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
    let (engine, store) = code_engine(&project);

    let filed = engine
        .file_record(
            "spec_row",
            "spec-change",
            "Ping",
            "GET /ping returns 200 when the server is up",
            &[],
            "default#src",
            "file-spec",
        )
        .unwrap();
    let record_id = filed.json_field("record_id").as_str().unwrap().to_string();
    let step_id = filed.json_field("step_id").as_str().unwrap().to_string();
    let steps = store.list_steps_for_record(&record_id).unwrap();
    assert_eq!(steps.len(), 1, "critique is not its own step");
    assert_eq!(
        steps.first().expect("the planner step").name,
        "planner.draft_spec"
    );

    let planner = session(&engine, "p-tok", "claude-sonnet", "planner", "join-planner");
    engine
        .claim_next(&planner, Some(&record_id), "claim-planner")
        .unwrap();
    let empty = engine
        .submit(&planner, &step_id, "  ", "draft", "submit-empty")
        .unwrap_err();
    assert_eq!(tool_code(empty), "no_commit");
    assert_eq!(store.get_step(&step_id).unwrap().state, "leased");

    let submitted = engine
        .submit(&planner, &step_id, "draft", "draft rows", "submit-draft")
        .unwrap();
    assert_eq!(submitted.json_field("state"), "verifying");

    let reviewer = session(&engine, "r-tok", "gpt-5", "reviewer", "join-reviewer");
    let claim = engine
        .claim_next(&reviewer, Some(&record_id), "claim-reviewer")
        .unwrap();
    assert_eq!(claim.json_field("step_id").as_str(), Some(step_id.as_str()));
    assert_eq!(claim.json_field("state"), "verifying");

    let missing_clause = engine
        .verify(
            &reviewer,
            &step_id,
            "reject",
            Some("vague"),
            None,
            None,
            "verify-reject",
        )
        .unwrap_err();
    assert_eq!(tool_code(missing_clause), "no_failing_clause");

    let accepted = engine
        .verify(
            &reviewer,
            &step_id,
            "accept",
            Some("rows are testable"),
            None,
            None,
            "verify-accept",
        )
        .unwrap();
    assert_eq!(accepted.json_field("state"), "accepted");
    let gate = store
        .list_steps_for_record(&record_id)
        .unwrap()
        .into_iter()
        .find(|step| step.state == "awaiting_approval")
        .expect("human.approve follows the critique");
    assert!(gate.name.starts_with("gate:"));
}
