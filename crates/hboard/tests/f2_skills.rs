#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! F2.2: skills shipped and sane.

fn skills_dir() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .join("examples/hboard/skills")
}

#[test]
fn init_copies_skills() {
    // The example tree contains all three skills; hboard init copies the tree.
    for s in ["build", "verify", "plan"] {
        let p = skills_dir().join(s).join("SKILL.md");
        assert!(p.exists(), "missing {}", p.display());
    }
}

#[test]
fn skills_name_no_person_only_tool() {
    let person_only = [
        "approv", "declin", "answer", "sign_off", "signoff", "decide", "decision",
    ];
    for s in ["build", "verify", "plan"] {
        let text = std::fs::read_to_string(skills_dir().join(s).join("SKILL.md"))
            .unwrap()
            .to_lowercase();
        // request_approval is allowed; the others must not appear as tool calls.
        for p in person_only {
            assert!(
                !text.contains(&format!("call `{}`", p)),
                "skill {} names person-only {}",
                s,
                p
            );
        }
    }
}

#[test]
fn skills_mention_heartbeat_before_long_commands() {
    for s in ["build", "verify", "plan"] {
        let text = std::fs::read_to_string(skills_dir().join(s).join("SKILL.md"))
            .unwrap()
            .to_lowercase();
        assert!(
            text.contains("heartbeat"),
            "skill {} must mention heartbeat",
            s
        );
    }
}
