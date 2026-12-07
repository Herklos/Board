#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! B3: the config error catalogue. Every validator error carries a stable
//! E-CFG-nnn code at the front of its message; `docs/CONFIG_ERRORS.md` lists
//! cause and fix per code. This file holds at least one bad config per code,
//! and `config_errors_reference_covers_every_code` checks the source codes and the doc
//! are the same set.

use hboard_core::config::daemon::DaemonConfig;
use hboard_core::config::validator::validate_dir;
use hboard_core::config::workflows::BoardConfig;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

const ROLES: &str = "roles:\n  builder:  { skill: build,  tools: [read] }\n  reviewer: { skill: verify, tools: [read], independent_of: builder }\n";
const TEAMS: &str = "teams:\n  implementation: { roles: [builder, reviewer], workflows: [w] }\n";
const WF: &str = "name: w\napplies_to: task\nflow:\n  - step: builder.implement\n  - gate: human.approve\n    then: { status: approved }\n";

fn dir_with(roles: &str, teams: &str, workflows: &[(&str, &str)]) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-b3-{}-{}", std::process::id(), n));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("workflows")).unwrap();
    std::fs::write(d.join("roles.yaml"), roles).unwrap();
    std::fs::write(d.join("teams.yaml"), teams).unwrap();
    for (name, text) in workflows {
        std::fs::write(d.join("workflows").join(name), text).unwrap();
    }
    d
}

/// Run `validate_dir` and return the joined "<file:line>: message" string.
fn run(dir: &Path) -> String {
    match validate_dir(dir) {
        Ok(ps) => ps
            .iter()
            .map(|p| format!("{}:{}: {}", p.file, p.line, p.message))
            .collect::<Vec<_>>()
            .join(" | "),
        Err(e) => format!("ERR {e}"),
    }
}

/// One bad config, expecting `code` in the validator output.
fn case(roles: &str, teams: &str, workflows: &[(&str, &str)], code: &str) {
    let d = dir_with(roles, teams, workflows);
    let out = run(&d);
    assert!(
        out.contains(code),
        "expected {code}, got: {out}\nroles:\n{roles}\nteams:\n{teams}\nworkflows: {:?}",
        workflows
            .iter()
            .map(|(n, _)| n.to_string())
            .collect::<Vec<_>>()
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[expect(
    clippy::too_many_lines,
    reason = "one case per error code; splitting the catalogue splits the list"
)]
#[test]
fn config_error_catalogue() {
    // E-CFG-001 / 002: load-level errors.
    let d = dir_with(ROLES, TEAMS, &[("w.yaml", "name: [unclosed\n")]);
    let out = run(&d);
    assert!(out.contains("E-CFG-002"), "parse error code: {out}");
    let _ = std::fs::remove_dir_all(&d);
    let d = dir_with(ROLES, TEAMS, &[("w.yaml", WF)]);
    std::fs::write(d.join("roles.yaml"), b"roles:\n  \xFF\xFE bad\n").unwrap();
    let out = run(&d);
    assert!(out.contains("E-CFG-001"), "utf8 error code: {out}");
    let _ = std::fs::remove_dir_all(&d);
    // Daemon file parse error.
    let d = std::env::temp_dir().join(format!("hboard-b3d-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("daemon.yaml"), "listen: [unclosed\n").unwrap();
    let e = DaemonConfig::load(&d.join("daemon.yaml")).unwrap_err();
    assert!(e.contains("E-CFG-002"), "daemon parse code: {e}");
    std::fs::write(d.join("daemon.yaml"), "listen_all_interface: true\n").unwrap();
    for result in [
        DaemonConfig::load(&d.join("daemon.yaml")),
        DaemonConfig::load_for_doctor(&d.join("daemon.yaml")),
    ] {
        let error = result.unwrap_err();
        assert!(error.contains("E-CFG-082"), "{error}");
        assert!(error.contains("daemon.yaml"), "{error}");
        assert!(error.contains("`listen_all_interface`"), "{error}");
        assert!(error.contains("listen_all_interfaces"), "{error}");
    }
    let _ = std::fs::remove_dir_all(&d);

    // E-CFG-010: no roles.
    case("roles: {}\n", TEAMS, &[("w.yaml", WF)], "E-CFG-010");
    // E-CFG-011: duplicate workflow name in two files.
    case(ROLES, TEAMS, &[("a.yaml", WF), ("b.yaml", WF)], "E-CFG-011");
    // E-CFG-012: bad trigger.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\ntrigger: hourly\nflow:\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-012",
    );
    // E-CFG-013: invalid cron in trigger.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\ntrigger: 'schedule: * * *'\nflow:\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-013",
    );
    // E-CFG-014: empty flow.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow: []\n")],
        "E-CFG-014",
    );
    // E-CFG-015: duplicate step name.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.implement\n  - step: builder.implement\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-015",
    );
    // E-CFG-016: unknown role in step.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: ghost.work\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-016",
    );
    // E-CFG-017: max_loops < 1.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n    max_loops: 0\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-017",
    );
    // E-CFG-018: bad on_exhausted.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n    on_reject: builder.a\n    on_exhausted: maybe\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-018",
    );
    // E-CFG-019: unknown guard.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n    requires: [no_such_guard]\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-019",
    );
    // E-CFG-020: human.approve required without an earlier gate.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n    requires: [human.approve]\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-020",
    );
    // E-CFG-021: verifier.accept without a verification stage.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n    requires: [verifier.accept]\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-021",
    );
    // E-CFG-022: on_reject target not in flow.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n    on_reject: builder.missing\n    on_exhausted: human\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-022",
    );
    // E-CFG-023: on_reject not the immediately preceding entry.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n  - step: builder.b\n  - step: builder.c\n    on_reject: builder.a\n    on_exhausted: human\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-023",
    );
    // E-CFG-024: on_reject without on_exhausted.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n    on_reject: builder.a\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-024",
    );
    // E-CFG-025: independent role step not after a step entry.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - gate: human.approve\n    then: { status: ok }\n  - step: reviewer.check\n")],
        "E-CFG-025",
    );
    // E-CFG-026: uses not supported.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n    uses: db\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-026",
    );
    // E-CFG-027: unknown gate.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n  - gate: robot.approve\n    then: { status: ok }\n")],
        "E-CFG-027",
    );
    // E-CFG-028: gate then.status empty.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n  - gate: human.approve\n    then: { status: \"\" }\n")],
        "E-CFG-028",
    );
    // E-CFG-029: file entry not after a step.
    case(
        ROLES,
        TEAMS,
        &[
            ("w.yaml", WF),
            ("w2.yaml", "name: w\napplies_to: task\nflow:\n  - file: { kind: task, into: w }\n  - step: builder.a\n  - gate: human.approve\n    then: { status: ok }\n"),
        ],
        "E-CFG-029",
    );
    // E-CFG-030: file into workflow with wrong applies_to (target is team-listed).
    case(
        ROLES,
        "teams:\n  implementation: { roles: [builder, reviewer], workflows: [w, sub] }\n",
        &[
            ("w.yaml", WF),
            ("sub.yaml", "name: sub\napplies_to: spec_row\nflow:\n  - step: builder.a\n  - gate: human.approve\n    then: { status: ok }\n"),
            ("w2.yaml", "name: w2\napplies_to: task\nflow:\n  - step: builder.a\n  - file: { kind: task, into: sub }\n  - gate: human.approve\n    then: { status: ok }\n"),
        ],
        "E-CFG-030",
    );
    // E-CFG-031: file into a workflow no team lists. (teams lists only w)
    case(
        ROLES,
        TEAMS,
        &[
            ("w.yaml", WF),
            ("sub.yaml", "name: sub\napplies_to: task\nflow:\n  - step: builder.a\n  - gate: human.approve\n    then: { status: ok }\n"),
            ("w2.yaml", "name: w2\napplies_to: task\nflow:\n  - step: builder.a\n  - file: { kind: task, into: sub }\n  - gate: human.approve\n    then: { status: ok }\n"),
        ],
        "E-CFG-031",
    );
    // E-CFG-032: file into unknown workflow.
    case(
        ROLES,
        TEAMS,
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n  - file: { kind: task, into: ghost }\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-032",
    );
    // E-CFG-033: land by unknown role.
    case(
        ROLES,
        TEAMS,
        &[(
            "w.yaml",
            "name: w\napplies_to: task\nflow:\n  - step: builder.a\n  - land: { by: ghost }\n",
        )],
        "E-CFG-033",
    );
    // E-CFG-034: flow ends on a plain step.
    case(
        ROLES,
        TEAMS,
        &[(
            "w.yaml",
            "name: w\napplies_to: task\nflow:\n  - step: builder.a\n",
        )],
        "E-CFG-034",
    );
    // E-CFG-035: team references unknown role.
    case(
        ROLES,
        "teams:\n  t: { roles: [ghost], workflows: [w] }\n",
        &[("w.yaml", WF)],
        "E-CFG-035",
    );
    // E-CFG-036: team references unknown workflow.
    case(
        ROLES,
        "teams:\n  t: { roles: [builder], workflows: [ghost] }\n",
        &[("w.yaml", WF)],
        "E-CFG-036",
    );
    // E-CFG-037: independent_of unknown role.
    case(
        "roles:\n  builder:  { skill: build,  tools: [read] }\n  reviewer: { skill: verify, tools: [read], independent_of: ghost }\n",
        TEAMS,
        &[("w.yaml", WF)],
        "E-CFG-037",
    );
    // E-CFG-038: independent_of itself.
    case(
        "roles:\n  builder: { skill: build, tools: [read], independent_of: builder }\n",
        "teams:\n  t: { roles: [builder], workflows: [w] }\n",
        &[("w.yaml", "name: w\napplies_to: task\nflow:\n  - step: builder.a\n  - gate: human.approve\n    then: { status: ok }\n")],
        "E-CFG-038",
    );
}

fn error_codes(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices("E-").filter_map(|(start, _)| {
        let suffix = &text[start + 2..];
        let prefix_len = suffix.bytes().take_while(u8::is_ascii_uppercase).count();
        let digits = suffix.get(prefix_len..)?.strip_prefix('-')?;
        let digit_len = digits.bytes().take_while(u8::is_ascii_digit).count();
        (prefix_len > 0 && digit_len > 0).then(|| &text[start..start + 3 + prefix_len + digit_len])
    })
}

fn collect_source_codes(dir: &Path, codes: &mut std::collections::BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() && !matches!(entry.file_name().to_str(), Some("tests" | "docs")) {
            collect_source_codes(&path, codes);
        } else if kind.is_file()
            && entry.file_name() != "tests.rs"
            && path.extension().is_some_and(|ext| ext == "rs")
        {
            let source = std::fs::read_to_string(path).unwrap();
            codes.extend(error_codes(&source).map(str::to_owned));
        }
    }
}

#[test]
fn config_errors_reference_covers_every_code() {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let mut codes = std::collections::BTreeSet::new();
    for member in std::fs::read_dir(root.join("crates")).unwrap() {
        let src = member.unwrap().path().join("src");
        if src.is_dir() {
            collect_source_codes(&src, &mut codes);
        }
    }
    assert!(!codes.is_empty(), "no Rust source error codes found");
    let doc = std::fs::read_to_string(root.join("docs/CONFIG_ERRORS.md")).unwrap();
    let documented = error_codes(&doc).collect::<std::collections::BTreeSet<_>>();
    let missing: Vec<_> = codes
        .iter()
        .filter(|code| !documented.contains(code.as_str()))
        .collect();
    let cfg_count = codes
        .iter()
        .filter(|code| code.starts_with("E-CFG-"))
        .count();
    let doc_only_cfg: Vec<_> = documented
        .iter()
        .copied()
        .filter(|code| code.starts_with("E-CFG-") && !codes.contains(*code))
        .collect();
    assert!(
        missing.is_empty() && doc_only_cfg.is_empty() && cfg_count >= 30,
        "missing from docs/CONFIG_ERRORS.md: {missing:?}; \
         documented E-CFG codes missing from Rust sources: {doc_only_cfg:?}; \
         found {cfg_count} E-CFG codes in Rust sources (expected at least 30)"
    );
}

// S4: daemon.yaml's public_url is validated by validate_daemon (E-CFG-042).
#[test]
fn public_url_shape_is_validated() {
    use hboard_core::config::daemon::DaemonConfig;
    let good = [
        "http://127.0.0.1:7878",
        "https://host.tailnet.ts.net",
        "https://host.tailnet.ts.net:8443",
        "http://[fd7a:115c:a1e0::1]:7878",
    ];
    for u in good {
        let cfg = DaemonConfig {
            public_url: Some(u.to_string()),
            ..DaemonConfig::default()
        };
        assert!(
            hboard_core::config::validator::validate_daemon(&cfg).is_ok(),
            "{u} must be accepted"
        );
    }
    let bad = [
        "ftp://host",
        "host.tailnet.ts.net",
        "https://",
        "https://host/path",
        "https://host?x=1",
        "https://host#frag",
        "https://user@host",
        "https://host:notaport",
        "https://[::1",
    ];
    for u in bad {
        let cfg = DaemonConfig {
            public_url: Some(u.to_string()),
            ..DaemonConfig::default()
        };
        let e = hboard_core::config::validator::validate_daemon(&cfg).unwrap_err();
        assert!(e.contains("E-CFG-042"), "{u} -> {e}");
    }
}

// S5: device_idle_days must be >= 1 (E-CFG-044); the default (90) is fine.
#[test]
fn device_idle_days_is_validated() {
    use hboard_core::config::daemon::DaemonConfig;
    hboard_core::config::validator::validate_daemon(&DaemonConfig::default()).unwrap();
    for bad in [0, -1, -90] {
        let cfg = DaemonConfig {
            device_idle_days: bad,
            ..DaemonConfig::default()
        };
        let e = hboard_core::config::validator::validate_daemon(&cfg).unwrap_err();
        assert!(e.contains("E-CFG-044"), "{bad} -> {e}");
    }
}

#[test]
fn role_metadata_is_optional_and_validates_unicode_length_and_type() {
    let dir = dir_with(ROLES, TEAMS, &[("w.yaml", WF)]);
    assert_eq!(run(&dir), "");
    let write = |metadata: &str| {
        let roles = ROLES.replace("skill: build,", &format!("skill: build, {metadata},"));
        std::fs::write(dir.join("roles.yaml"), roles).unwrap();
    };
    write(&format!("title: Label, description: '{}'", "é".repeat(400)));
    assert_eq!(run(&dir), "");
    for metadata in [
        format!("description: '{}'", "é".repeat(401)),
        "title: 42".into(),
        "description: [text]".into(),
    ] {
        write(&metadata);
        assert!(run(&dir).starts_with("ERR E-CFG-045:"));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shared_roles_only_narrow_and_inherit_display_text() {
    let dir = dir_with(
        "roles:\n  local:\n    use: builder\n    tools: [read]\n",
        "teams: {}\n",
        &[],
    );
    let library = dir.join("library");
    std::fs::create_dir(&library).unwrap();
    let roles = library.join("roles.yaml");
    let base = "roles:\n  builder:\n    skill: build\n    tools: [read, write]\n";
    std::fs::write(&roles, format!("{base}    description: Shared builder\n")).unwrap();
    let board = BoardConfig::load_with_library(&dir, Some(&library)).unwrap();
    let Some(role) = board.roles.roles.get("local") else {
        panic!("resolved local role missing")
    };
    assert_eq!(role.description.as_deref(), Some("Shared builder"));
    assert_eq!(role.tools, ["read"]);
    assert!(BoardConfig::load(&dir).unwrap_err().contains("E-CFG-048"));

    for (local, code) in [
        ("use: builder\n    tools: [shell]", "E-CFG-046"),
        ("use: other", "E-CFG-047"),
        ("use: builder\n    tols: [read]", "E-CFG-079"),
    ] {
        std::fs::write(
            dir.join("roles.yaml"),
            format!("roles:\n  local:\n    {local}\n"),
        )
        .unwrap();
        assert!(BoardConfig::load_with_library(&dir, Some(&library))
            .unwrap_err()
            .contains(code));
    }
    std::fs::write(
        dir.join("roles.yaml"),
        "roles:\n  local:\n    use: builder\n  other:\n    skill: build\n    tols: [read]\n",
    )
    .unwrap();
    let error = BoardConfig::load_with_library(&dir, Some(&library)).unwrap_err();
    assert!(
        error.contains("E-CFG-079") && error.contains("roles.other") && error.contains("tols"),
        "{error}"
    );
    std::fs::write(
        dir.join("roles.yaml"),
        "roles:\n  local:\n    use: builder\n",
    )
    .unwrap();
    std::fs::write(&roles, base).unwrap();
    assert!(BoardConfig::load_with_library(&dir, Some(&library))
        .unwrap_err()
        .contains("E-CFG-049"));

    std::fs::write(dir.join("roles.yaml"), base).unwrap();
    let board = BoardConfig::load(&dir).unwrap();
    assert!(board
        .roles
        .roles
        .get("builder")
        .is_some_and(|role| role.tools == ["read", "write"]));
    std::fs::remove_dir_all(dir).unwrap();
}

fn loop_roles(extra: &str) -> String {
    format!("roles:\n  builder:\n    skill: build\n    tools: [read]\n    loop:\n{extra}")
}

/// Out-of-range loop settings name the file and the code. Omitted loop loads.
#[test]
fn work_loop_settings_are_checked() {
    case(
        &loop_roles("      max_tasks_per_session: 0\n"),
        TEAMS,
        &[("w.yaml", WF)],
        "E-CFG-056",
    );
    case(
        &loop_roles("      max_tasks_per_session: 1001\n"),
        TEAMS,
        &[("w.yaml", WF)],
        "E-CFG-056",
    );
    case(
        &loop_roles("      max_continues_without_progress: 0\n"),
        TEAMS,
        &[("w.yaml", WF)],
        "E-CFG-057",
    );
    case(
        &loop_roles("      max_continues_without_progress: 101\n"),
        TEAMS,
        &[("w.yaml", WF)],
        "E-CFG-057",
    );
    case(
        &loop_roles("      idle_wait_minutes: 10081\n"),
        TEAMS,
        &[("w.yaml", WF)],
        "E-CFG-058",
    );
    case(
        &loop_roles("      wait_seconds: 0\n"),
        TEAMS,
        &[("w.yaml", WF)],
        "E-CFG-059",
    );
    case(
        &loop_roles("      wait_seconds: 301\n"),
        TEAMS,
        &[("w.yaml", WF)],
        "E-CFG-059",
    );
    case(
        &loop_roles("      extra: 1\n"),
        TEAMS,
        &[("w.yaml", WF)],
        "E-CFG-060",
    );
    case(
        "roles:\n  builder:\n    skill: build\n    tools: [read]\n    loop: 4\n",
        TEAMS,
        &[("w.yaml", WF)],
        "E-CFG-060",
    );

    let roles = loop_roles("      max_tasks_per_session: 0\n");
    let dir = dir_with(&roles, TEAMS, &[("w.yaml", WF)]);
    let out = run(&dir);
    assert!(
        out.contains("roles.yaml"),
        "loop error must name the file: {out}"
    );
    let _ = std::fs::remove_dir_all(&dir);

    let plain = dir_with(ROLES, TEAMS, &[("w.yaml", WF)]);
    let board = BoardConfig::load(&plain).unwrap();
    let builder = board.roles.roles.get("builder").expect("builder role");
    let reviewer = board.roles.roles.get("reviewer").expect("reviewer role");
    assert!(builder.work_loop.is_none());
    assert_eq!(builder.effective_loop().idle_wait_minutes, 0);
    assert_eq!(builder.effective_loop().max_tasks_per_session, 20);
    assert_eq!(builder.effective_loop().max_continues_without_progress, 3);
    assert_eq!(builder.effective_loop().wait_seconds, 120);
    assert_eq!(reviewer.effective_loop().idle_wait_minutes, 30);
    let _ = std::fs::remove_dir_all(&plain);
}

#[test]
fn unknown_config_fields_name_their_location() {
    let dir = dir_with(ROLES, TEAMS, &[("w.yaml", WF)]);
    for (file, yaml, original, expected) in [
        ("roles.yaml", ROLES.replace("tools", "tols"), ROLES, vec!["roles.", "tols", "did you mean `tools`"]),
        ("teams.yaml", TEAMS.replace("workflows", "bogus_key"), TEAMS, vec!["teams.implementation", "bogus_key"]),
        ("workflows/w.yaml", WF.replace("status", "stats"), WF, vec!["flow[1]", "then", "stats"]),
        ("domains.yaml", "default_domain: code\ndomains:\n  code: {title: Code, summary: Code, icon: code, bogus_key: true}\n".into(), "default_domain: code\ndomains:\n  code: {title: Code, summary: Code, icon: code}\n", vec!["domains.code", "bogus_key"]),
    ] {
        std::fs::write(dir.join(file), yaml).unwrap();
        let error = BoardConfig::load(&dir).unwrap_err();
        assert!(error.starts_with("E-CFG-079:") && error.contains(file), "{error}");
        for part in expected {
            assert!(error.contains(part), "missing {part}: {error}");
        }
        std::fs::write(dir.join(file), original).unwrap();
    }
    BoardConfig::load(&dir).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn diagnostics_name_actual_workflow_file_and_workflow() {
    let dir = dir_with(
        ROLES,
        TEAMS,
        &[("custom-file.yaml", "name: w\napplies_to: task\nflow: []\n")],
    );
    let out = run(&dir);
    assert!(
        out.contains("workflows/custom-file.yaml") && out.contains("workflow \"w\""),
        "{out}"
    );
    std::fs::write(dir.join("domains.yaml"), "default_domain: code\ndomains:\n  code: {title: Code, summary: Code, icon: code, workflows: [missing-flow]}\n").unwrap();
    let error = BoardConfig::load(&dir).unwrap_err();
    assert!(
        error.contains("E-CFG-070")
            && error.contains("domains.yaml")
            && error.contains("missing-flow"),
        "{error}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
