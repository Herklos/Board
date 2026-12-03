#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! WO-29 / PL-77. The field-test script parses, its dry run writes nothing,
//! and a recorded run writes only the file the owner chose and never
//! overwrites an earlier one. The script is run with a cleared environment and
//! a throwaway HOME, so no credential or daemon is involved.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "wo29-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn listing(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn run_script(home: &Path, args: &[&str], stdin: &str) -> std::process::Output {
    let mut child = Command::new("bash")
        .arg(repo_root().join("scripts/field-loop.sh"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn field_loop_scripts_parse() {
    let sh = Command::new("bash")
        .arg("-n")
        .arg(repo_root().join("scripts/field-loop.sh"))
        .output()
        .unwrap();
    assert!(sh.status.success(), "bash -n failed: {sh:?}");
    let fish_twin = repo_root().join("scripts/field-loop.fish");
    assert!(fish_twin.is_file(), "fish twin is missing");
    match Command::new("fish").arg("-n").arg(&fish_twin).output() {
        Ok(out) => assert!(out.status.success(), "fish -n failed: {out:?}"),
        Err(err) => eprintln!("fish is not installed here, fish -n not run: {err}"),
    }
}

#[test]
fn dry_run_prints_the_checklist_and_writes_nothing() {
    let home = temp_dir("dry-home");
    let docs = repo_root().join("docs");
    let docs_before = listing(&docs);
    let home_before = listing(&home);
    let out = run_script(&home, &["--dry-run"], "");
    assert!(out.status.success(), "dry run failed: {out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("DRY RUN"));
    for n in 1..=5 {
        assert!(text.contains(&format!("Q{n}.")), "missing Q{n}");
    }
    assert_eq!(
        listing(&docs),
        docs_before,
        "dry run created a file in docs"
    );
    assert_eq!(listing(&home), home_before, "dry run wrote under HOME");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn recorded_run_writes_only_the_chosen_file_and_never_overwrites() {
    let home = temp_dir("rec-home");
    let work = temp_dir("rec-out");
    let out_file = work.join("answers.md");
    let answers = "maybe\nyes\nsession started with claude --bg printed the hook line\n\
                   no\nno token reached the desktop session\n\
                   partial\nwoke once at 61 min, not at 90\n\
                   skip\n\
                   skip\n";
    let docs = repo_root().join("docs");
    let docs_before = listing(&docs);
    let run = run_script(&home, &["--out", out_file.to_str().unwrap()], answers);
    assert!(run.status.success(), "recorded run failed: {run:?}");
    assert!(String::from_utf8_lossy(&run.stdout).contains("type yes, no, partial or skip"));
    assert_eq!(listing(&work), BTreeSet::from(["answers.md".to_string()]));
    assert_eq!(listing(&docs), docs_before, "a run wrote into docs");
    assert_eq!(listing(&home), BTreeSet::new(), "a run wrote under HOME");
    let text = std::fs::read_to_string(&out_file).unwrap();
    assert!(text.contains("### Q1."));
    assert!(text.contains("- observed: yes"));
    assert!(text.contains("- observed: no"));
    assert!(text.contains("- observed: partial"));
    assert!(text.contains("- observed: skip"));
    assert!(text.contains("woke once at 61 min"));
    assert!(text.contains("- evidence: not observed"));

    let again = run_script(&home, &["--out", out_file.to_str().unwrap()], answers);
    assert!(!again.status.success(), "second run overwrote a record");
    assert_eq!(std::fs::read_to_string(&out_file).unwrap(), text);

    let _ = std::fs::remove_dir_all(&work);
    let _ = std::fs::remove_dir_all(&home);
}
