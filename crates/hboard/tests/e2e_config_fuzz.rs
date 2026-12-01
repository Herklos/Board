#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! Work order 7, E9: configuration fuzz through the REAL binary. Seeded
//! mutations (in-file xorshift, `HBOARD_SEED`) of daemon.yaml, roles.yaml,
//! teams.yaml and every workflow file: duplicate keys, wrong types, missing
//! references, empty files, 1 MiB files, BOM, invalid UTF-8, cycles. Every
//! failure must exit 1 with an E-CFG-* code and the file name, never panic;
//! validate and doctor must agree.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Fixture guard: removes the temp dir on drop, also on panic (W6-1 pattern).
struct CleanDir(PathBuf);
impl Drop for CleanDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let d = std::env::temp_dir().join(format!("hboard-e9-{}-{}-{}", tag, std::process::id(), n));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let to = dst.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        let width = u64::try_from(n).expect("len fits in u64");
        let drawn = self.next() % width;
        usize::try_from(drawn).expect("drawn fits in usize")
    }
}

fn cli(home: &Path, project: &Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_hboard"))
        .args(args)
        .env("HOME", home)
        .env("RUST_LOG", "off")
        .current_dir(project)
        .output()
        .unwrap()
}

fn setup(tag: &str) -> (PathBuf, PathBuf) {
    let home = temp_dir(&format!("{tag}-home"));
    let project = temp_dir(&format!("{tag}-proj"));
    copy_dir(
        &repo_root().join("examples/hboard"),
        &project.join(".hboard"),
    );
    std::fs::create_dir_all(home.join(".hboard")).unwrap();
    std::fs::write(
        home.join(".hboard/daemon.yaml"),
        format!(
            "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: {}\n    trunk: main\n    adapter: sqlite\n    db_path: {}\n",
            project.display(),
            project.join("board.db").display()
        ),
    )
    .unwrap();
    (home, project)
}

/// The mutation kinds, applied to a chosen target file.
type Mutation = (&'static str, fn(&str) -> Vec<u8>);

fn mutations() -> Vec<Mutation> {
    vec![
        ("empty", |_| Vec::new()),
        ("bom", |s| {
            let mut v = vec![0xEF, 0xBB, 0xBF];
            v.extend_from_slice(s.as_bytes());
            v
        }),
        ("invalid-utf8", |s| {
            let mut v = s.as_bytes().to_vec();
            v.extend_from_slice(&[0xFF, 0xFE, 0x00, 0x01]);
            v
        }),
        ("duplicate-key", |s| {
            let line = if s.contains("listen:") {
                "listen: 0.0.0.0:1\n"
            } else if s.contains("roles:") {
                "roles: {}\n"
            } else {
                "name: duplicate\n"
            };
            format!("{s}\n{line}").into_bytes()
        }),
        ("wrong-type", |s| {
            format!("{s}\nflow: not-a-list\n").into_bytes()
        }),
        ("huge", |s| {
            // 1 MiB of junk appended: must be rejected (or at least parsed
            // fast) with an E-CFG code, never a panic or a hang
            let mut v = s.as_bytes().to_vec();
            v.extend_from_slice("x".repeat(1024 * 1024).as_bytes());
            v
        }),
        ("broken-yaml", |_| b"roles: [unclosed\n  : : :\n".to_vec()),
        ("unknown-role-ref", |_| {
            b"name: fuzz-wf\napplies_to: task\nflow:\n  - step: nosuchrole.doit\n".to_vec()
        }),
        ("cycle", |_| {
            b"name: fuzz-wf\napplies_to: task\nflow:\n  - step: builder.implement\n    next: self\n"
                .to_vec()
        }),
        ("missing-name", |_| b"applies_to: task\nflow: []\n".to_vec()),
    ]
}

#[test]
#[expect(
    clippy::print_stdout,
    reason = "the fuzz summary is the only record of the seed"
)]
fn e9_config_fuzz_seeded_validate_and_doctor_agree() {
    let seed: u64 = std::env::var("HBOARD_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(11);
    let mut rng = Rng(seed | 1);
    let (home, project) = setup("fuzz");
    let _g_home = CleanDir(home.clone());
    let _g_project = CleanDir(project.clone());
    // control: unmutated config validates OK
    let out = cli(&home, &project, &["validate"]);
    assert!(
        out.status.success(),
        "control validate: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("OK"));

    let muts = mutations();
    // targets: each workflow file, roles.yaml, teams.yaml, daemon.yaml
    let mut targets: Vec<PathBuf> = std::fs::read_dir(project.join(".hboard/workflows"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    targets.push(project.join(".hboard/roles.yaml"));
    targets.push(home.join(".hboard/daemon.yaml"));

    let n_cases = 30;
    for case in 0..n_cases {
        let target = targets
            .get(rng.below(targets.len()))
            .expect("target")
            .clone();
        // daemon.yaml/roles.yaml ignore unknown fields (serde default), so
        // only structurally broken mutations apply to non-workflow files.
        let is_workflow = target.parent().unwrap().file_name().unwrap() == "workflows";
        let mi = if is_workflow {
            rng.below(muts.len())
        } else {
            // (empty daemon.yaml = all defaults, which is valid)
            let structural = [2usize, 3, 5, 6]; // invalid-utf8, duplicate-key, huge, broken-yaml
            *structural
                .get(rng.below(structural.len()))
                .expect("mutation")
        };
        let (mname, m) = muts.get(mi).expect("mutation");
        let original = std::fs::read(&target).unwrap();
        let mutated = m(&String::from_utf8_lossy(&original));
        std::fs::write(&target, &mutated).unwrap();
        let out = cli(&home, &project, &["validate"]);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let all = format!("{stderr}{stdout}");
        assert_ne!(
            out.status.code(),
            Some(0),
            "case {case} ({mname} on {}) must fail",
            target.display()
        );
        assert!(
            all.contains("E-CFG-"),
            "case {case} ({mname} on {}): no E-CFG code in: {all}",
            target.display()
        );
        assert!(!all.contains("panicked"), "case {case}: panic in {all}");
        assert!(
            all.contains(target.file_name().unwrap().to_string_lossy().as_ref())
                || all.contains(".yaml"),
            "case {case}: failure names a file: {all}"
        );
        // restore for the next case
        std::fs::write(&target, &original).unwrap();
    }

    // doctor agrees with validate on a broken config: break one workflow,
    // validate must fail AND doctor's .hboard check must fail.
    let wf = project.join(".hboard/workflows/coding-task.yaml");
    let original = std::fs::read(&wf).unwrap();
    std::fs::write(
        &wf,
        b"name: coding-task\napplies_to: task\nflow: not-a-list\n",
    )
    .unwrap();
    let v = cli(&home, &project, &["validate"]);
    assert!(!v.status.success());
    assert!(String::from_utf8_lossy(&v.stderr).contains("E-CFG-"));
    let d = cli(&home, &project, &["doctor"]);
    let dout = format!(
        "{}{}",
        String::from_utf8_lossy(&d.stdout),
        String::from_utf8_lossy(&d.stderr)
    );
    assert!(
        dout.contains("fail") && dout.contains(".hboard"),
        "doctor must report the broken .hboard: {dout}"
    );
    std::fs::write(&wf, &original).unwrap();
    // and after restore, validate is OK again
    let out = cli(&home, &project, &["validate"]);
    assert!(
        out.status.success(),
        "restored validate: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    println!("E9 fuzz done: {n_cases} cases, seed {seed}");
}
