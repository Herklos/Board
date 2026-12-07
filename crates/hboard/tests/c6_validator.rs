#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! C6: validator rules for what the engine now relies on. One test per rule,
//! each asserting the message and that the problem names file and line.

use hboard_core::config::validator::{validate, Problem};
use hboard_core::config::workflows::{
    BoardConfig, FamilyEntry, FileEntry, FileSpec, FlowEntry, GateEntry, GateThen, LandEntry,
    LandSpec, ResourcesFile, Role, RolesFile, StepEntry, Team, TeamsFile, WorkflowFile,
};

fn role(independent_of: Option<&str>) -> Role {
    Role {
        class: None,
        title: None,
        description: None,
        skill: "s".into(),
        tools: vec![],
        reads: vec![],
        writes: vec![],
        worktree: false,
        independent_of: independent_of.map(std::string::ToString::to_string),
        harness: None,
        machine: None,
        check: None,
        worktree_glob: None,
        work_loop: None,
    }
}

fn base_roles() -> RolesFile {
    let mut roles = RolesFile::default();
    roles.roles.insert("builder".into(), role(None));
    roles.roles.insert("reviewer".into(), role(Some("builder")));
    roles.roles.insert("planner".into(), role(None));
    roles.families.push(FamilyEntry {
        contains: "claude".into(),
        family: "anthropic".into(),
    });
    roles
}

fn step_e(
    s: &str,
    req: &[&str],
    on_rej: Option<&str>,
    max_loops: i64,
    exh: Option<&str>,
) -> FlowEntry {
    FlowEntry::Step(StepEntry {
        step: s.into(),
        requires: req.iter().map(std::string::ToString::to_string).collect(),
        on_reject: on_rej.map(std::string::ToString::to_string),
        max_loops,
        on_exhausted: exh.map(std::string::ToString::to_string),
        timeout: None,
        uses: None,
    })
}

fn wf(flow: Vec<FlowEntry>) -> WorkflowFile {
    WorkflowFile {
        name: "w".into(),
        applies_to: "task".into(),
        trigger: "created".into(),
        flow,
    }
}

fn cfg_with(workflows: Vec<WorkflowFile>, teams: TeamsFile) -> BoardConfig {
    BoardConfig {
        roles: base_roles(),
        teams,
        workflows,
        workflow_files: Vec::new(),
        resources: ResourcesFile::default(),
        domains: hboard_core::config::domains::DomainsFile::default(),
    }
}

fn assert_one(problems: &[Problem], needle: &str) {
    let found: Vec<&Problem> = problems
        .iter()
        .filter(|p| p.message.contains(needle))
        .collect();
    assert_eq!(
        found.len(),
        1,
        "expected exactly one problem containing '{needle}', got {problems:?}"
    );
    assert!(
        !found.first().expect("in range").file.is_empty(),
        "problem must name the file"
    );
    assert!(
        found.first().expect("in range").line >= 1,
        "problem must name the line"
    );
}

#[test]
fn on_exhausted_must_be_human_or_fail() {
    let cfg = cfg_with(
        vec![wf(vec![
            step_e("builder.a", &[], None, 3, None),
            step_e("reviewer.v", &[], Some("builder.a"), 3, Some("maybe")),
        ])],
        TeamsFile::default(),
    );
    assert_one(&validate(&cfg), "on_exhausted must be 'human' or 'fail'");
}

#[test]
fn max_loops_must_be_at_least_one() {
    let cfg = cfg_with(
        vec![wf(vec![step_e("builder.a", &[], None, 0, None)])],
        TeamsFile::default(),
    );
    assert_one(&validate(&cfg), "max_loops must be at least 1");
}

#[test]
fn on_reject_must_name_the_previous_step_entry() {
    // builder.b exists in the flow but is not immediately before reviewer.v.
    let cfg = cfg_with(
        vec![wf(vec![
            step_e("builder.a", &[], None, 3, None),
            step_e("reviewer.v", &[], Some("builder.b"), 3, Some("human")),
            step_e("builder.b", &[], None, 3, None),
        ])],
        TeamsFile::default(),
    );
    assert_one(&validate(&cfg), "immediately before this entry");
}

#[test]
fn independent_of_role_must_follow_a_step_entry() {
    let cfg = cfg_with(
        vec![wf(vec![step_e("reviewer.v", &[], None, 3, None)])],
        TeamsFile::default(),
    );
    assert_one(&validate(&cfg), "does not follow a step entry");
}

#[test]
fn independent_of_must_name_an_existing_role() {
    let mut roles = base_roles();
    roles.roles.insert("lonely".into(), role(Some("ghost")));
    let mut cfg = cfg_with(vec![], TeamsFile::default());
    cfg.roles = roles;
    assert_one(&validate(&cfg), "independent_of unknown role");
}

#[test]
fn human_approve_in_requires_needs_an_earlier_gate() {
    let cfg = cfg_with(
        vec![wf(vec![step_e(
            "builder.a",
            &["human.approve"],
            None,
            3,
            None,
        )])],
        TeamsFile::default(),
    );
    assert_one(&validate(&cfg), "no earlier human.approve gate");
}

#[test]
fn verifier_accept_in_requires_needs_an_earlier_verification_stage() {
    let cfg = cfg_with(
        vec![wf(vec![
            step_e("builder.a", &[], None, 3, None),
            step_e("builder.b", &["verifier.accept"], None, 3, None),
        ])],
        TeamsFile::default(),
    );
    assert_one(&validate(&cfg), "no verification stage precedes");
}

#[test]
fn file_entry_must_follow_a_step_entry() {
    let cfg = cfg_with(
        vec![wf(vec![
            FlowEntry::Gate(GateEntry {
                gate: "human.approve".into(),
                then: None,
                uses: None,
            }),
            FlowEntry::File(FileEntry {
                file: FileSpec {
                    kind: "task".into(),
                    into: "w".into(),
                    uses: None,
                },
            }),
        ])],
        TeamsFile::default(),
    );
    assert_one(&validate(&cfg), "file entry must follow a step entry");
}

#[test]
fn file_into_must_name_a_workflow_of_the_same_kind_in_a_team() {
    // Unknown workflow.
    let mut teams = TeamsFile::default();
    teams.teams.insert(
        "t".into(),
        Team {
            roles: vec!["builder".into()],
            workflows: vec!["w".into()],
        },
    );
    let cfg = cfg_with(
        vec![wf(vec![
            step_e("builder.a", &[], None, 3, None),
            FlowEntry::File(FileEntry {
                file: FileSpec {
                    kind: "task".into(),
                    into: "ghost-wf".into(),
                    uses: None,
                },
            }),
        ])],
        teams.clone(),
    );
    assert_one(&validate(&cfg), "file into unknown workflow");

    // Kind mismatch: target applies to spec_row, entry files a task.
    let cfg2 = cfg_with(
        vec![
            wf(vec![
                step_e("builder.a", &[], None, 3, None),
                FlowEntry::File(FileEntry {
                    file: FileSpec {
                        kind: "task".into(),
                        into: "other".into(),
                        uses: None,
                    },
                }),
            ]),
            WorkflowFile {
                name: "other".into(),
                applies_to: "spec_row".into(),
                trigger: "created".into(),
                flow: vec![step_e("planner.p", &[], None, 3, None)],
            },
        ],
        teams.clone(),
    );
    assert_one(&validate(&cfg2), "applies to 'spec_row', not 'task'");

    // Workflow exists and kind matches but no team lists it.
    let mut cfg3 = cfg_with(
        vec![
            wf(vec![
                step_e("builder.a", &[], None, 3, None),
                FlowEntry::File(FileEntry {
                    file: FileSpec {
                        kind: "task".into(),
                        into: "other".into(),
                        uses: None,
                    },
                }),
            ]),
            WorkflowFile {
                name: "other".into(),
                applies_to: "task".into(),
                trigger: "created".into(),
                flow: vec![step_e("planner.p", &[], None, 3, None)],
            },
        ],
        TeamsFile::default(),
    );
    cfg3.teams = TeamsFile::default();
    assert_one(&validate(&cfg3), "belongs to no team");
}

#[test]
fn land_by_must_name_an_existing_role() {
    let cfg = cfg_with(
        vec![wf(vec![
            step_e("builder.a", &[], None, 3, None),
            FlowEntry::Land(LandEntry {
                land: LandSpec {
                    by: "ghost".into(),
                    uses: None,
                },
            }),
        ])],
        TeamsFile::default(),
    );
    assert_one(&validate(&cfg), "land by unknown role");
}

#[test]
fn gate_then_status_must_not_be_empty() {
    let cfg = cfg_with(
        vec![wf(vec![
            step_e("builder.a", &[], None, 3, None),
            FlowEntry::Gate(GateEntry {
                gate: "human.approve".into(),
                then: Some(GateThen {
                    status: String::new(),
                }),
                uses: None,
            }),
        ])],
        TeamsFile::default(),
    );
    assert_one(&validate(&cfg), "then.status must not be empty");
}

#[test]
fn trigger_must_be_created_or_a_valid_schedule_cron() {
    let mut bad = wf(vec![step_e("builder.a", &[], None, 3, None)]);
    bad.trigger = "hourly".into();
    let cfg = cfg_with(vec![bad], TeamsFile::default());
    assert_one(&validate(&cfg), "must be 'created' or 'schedule: <cron>'");

    let mut bad2 = wf(vec![step_e("builder.a", &[], None, 3, None)]);
    bad2.trigger = "schedule: not a cron".into();
    let cfg2 = cfg_with(vec![bad2], TeamsFile::default());
    assert_one(&validate(&cfg2), "cron expression is invalid");

    let mut good = wf(vec![step_e("builder.a", &[], None, 3, None)]);
    good.trigger = "schedule: 0 9 * * MON".into();
    let cfg3 = cfg_with(vec![good], TeamsFile::default());
    assert!(
        validate(&cfg3)
            .iter()
            .all(|p| !p.message.contains("trigger")),
        "valid cron must pass: {:?}",
        validate(&cfg3)
    );
}

#[test]
fn teams_must_reference_existing_roles_and_workflows() {
    let mut teams = TeamsFile::default();
    teams.teams.insert(
        "t".into(),
        Team {
            roles: vec!["ghost-role".into()],
            workflows: vec!["ghost-wf".into()],
        },
    );
    let cfg = cfg_with(
        vec![wf(vec![step_e("builder.a", &[], None, 3, None)])],
        teams,
    );
    let problems = validate(&cfg);
    assert_one(&problems, "references unknown role 'ghost-role'");
    assert_one(&problems, "references unknown workflow 'ghost-wf'");
}

#[test]
fn repo_hboard_and_examples_still_validate() {
    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    for dir in [root.join(".hboard"), root.join("examples/hboard")] {
        let cfg = BoardConfig::load(&dir).unwrap();
        let problems = validate(&cfg);
        assert!(
            problems.is_empty(),
            "{} must validate: {:?}",
            dir.display(),
            problems
        );
    }
}
