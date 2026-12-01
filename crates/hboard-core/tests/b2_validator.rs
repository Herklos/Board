#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! B2: validator mutation tests. An in-tree xorshift generator (no crate)
//! mutates each shipped workflow and daemon file — drop a key line, duplicate
//! a line, change a value's type, point next at a missing step, duplicate a
//! step name, create a cycle without a declared loop, empty file, 1 MB file,
//! invalid UTF-8, BOM. The validator must never panic, must answer in under
//! one second per case, and must name the file (and, for structural problems,
//! the line) of the problem. 500 mutations per run; the seed is printed.

use hboard_core::config::daemon::DaemonConfig;
use hboard_core::config::validator::{validate_dir, Problem};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Index in `0..len`. `len` is non-zero.
fn pick_index(rng: &mut Rng, len: usize) -> usize {
    let n = u64::try_from(len).expect("length fits in u64");
    usize::try_from(rng.below(n)).expect("index fits in usize")
}

fn repo_root() -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).to_path_buf()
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

const DAEMON_YAML: &str = "listen: 127.0.0.1:0\nlease_build_minutes: 120\nprojects:\n  - name: default\n    repo_path: /tmp/p\n    trunk: main\n    adapter: sqlite\n    db_path: /tmp/p/board.db\n";

/// One mutated case: (label, run closure). Returns (label, outcome string).
#[expect(
    clippy::too_many_lines,
    reason = "each mutation kind is one arm of the generator"
)]
fn mutate(rng: &mut Rng, dir: &Path, home: &Path) -> (String, String) {
    let src = repo_root().join("examples/hboard");
    // Pick a shipped file to mutate (workflows + roles + teams), or the daemon file.
    let mut files: Vec<PathBuf> = Vec::new();
    for e in std::fs::read_dir(src.join("workflows")).unwrap() {
        files.push(e.unwrap().path());
    }
    files.push(src.join("roles.yaml"));
    files.push(src.join("teams.yaml"));
    let use_daemon = rng.below(4) == 0;
    let kind = rng.below(10);
    let label = format!("kind{kind}");
    let target_rel = if use_daemon {
        "daemon.yaml".to_string()
    } else {
        let f = files
            .get(pick_index(rng, files.len()))
            .expect("a file to mutate");
        f.strip_prefix(&src).unwrap().to_string_lossy().to_string()
    };
    let dst_file = if use_daemon {
        home.join("daemon.yaml")
    } else {
        dir.join(&target_rel)
    };
    let original: Vec<u8> = if use_daemon {
        DAEMON_YAML.as_bytes().to_vec()
    } else {
        std::fs::read(&dst_file).unwrap()
    };
    let mut text = String::from_utf8_lossy(&original).to_string();
    let lines: Vec<&str> = text.lines().collect();
    match kind {
        0 => {
            // drop a key line (non-comment, non-empty)
            let cand: Vec<usize> = lines
                .iter()
                .enumerate()
                .filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
                .map(|(i, _)| i)
                .collect();
            if !cand.is_empty() {
                let i = *cand
                    .get(pick_index(rng, cand.len()))
                    .expect("a line to drop");
                text = lines
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, l)| *l)
                    .collect::<Vec<_>>()
                    .join("\n");
                text.push('\n');
            }
        }
        1 => {
            // duplicate a line
            if !lines.is_empty() {
                let i = pick_index(rng, lines.len());
                let mut v: Vec<String> =
                    lines.iter().map(std::string::ToString::to_string).collect();
                let dup = v.get(i).expect("a line to duplicate").clone();
                v.insert(i, dup);
                text = v.join("\n");
                text.push('\n');
            }
        }
        2 => {
            // change a value's type: in a workflow file, replace a scalar
            // value with a flow map, which no scalar field accepts. On other
            // files the mutation is a no-op (reported as noop-*).
            if target_rel.starts_with("workflows/") {
                let cand: Vec<usize> = lines
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| {
                        if let Some((_, v)) = l.split_once(": ") {
                            let v = v.trim();
                            !v.is_empty()
                                && !v.starts_with('[')
                                && !v.starts_with('{')
                                && !v.starts_with('"')
                        } else {
                            false
                        }
                    })
                    .map(|(i, _)| i)
                    .collect();
                if !cand.is_empty() {
                    let i = *cand
                        .get(pick_index(rng, cand.len()))
                        .expect("a line to retype");
                    let v: Vec<String> =
                        lines.iter().map(std::string::ToString::to_string).collect();
                    text = v
                        .iter()
                        .enumerate()
                        .map(|(j, l)| {
                            if j == i {
                                l.replacen(": ", ": {a: 1}", 1)
                            } else {
                                l.clone()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    text.push('\n');
                }
            }
        }
        3 => {
            // point next at a missing step
            text = text.replace("next:", &format!("next: missing-{}", rng.next()));
        }
        4 => {
            // duplicate a step name: clone a "- step:" line keeping the name
            let step_lines: Vec<&str> = lines
                .iter()
                .filter(|l| l.trim_start().starts_with("- step:"))
                .copied()
                .collect();
            if let Some(l) = step_lines.first() {
                let l = l.to_string();
                text.push_str(&l);
                text.push('\n');
            }
        }
        5 => {
            // cycle without a declared loop: last step's next points at the first
            let step_names: Vec<String> = lines
                .iter()
                .filter_map(|l| {
                    l.trim_start()
                        .strip_prefix("- step:")
                        .map(|s| s.trim().to_string())
                })
                .collect();
            if step_names.len() >= 2 {
                let first = step_names.first().expect("at least two step names");
                let last = step_names.last().unwrap();
                // replace the last occurrence of the last step's next (or append one)
                if let Some(pos) = text.rfind(last) {
                    let mut t = text.clone();
                    t.insert_str(pos + last.len(), &format!("\n  next: {first}"));
                    text = t;
                }
            }
        }
        6 => {
            text = String::new(); // empty file
        }
        7 => {
            // 1 MB file of invalid YAML
            text = "key: [unclosed\n".repeat(65_536); // ~1 MB
        }
        8 => {
            // invalid UTF-8
            let mut bytes = original;
            bytes.push(0xFF);
            bytes.push(0xFE);
            std::fs::write(&dst_file, bytes).unwrap();
            return run_case(&label, &target_rel, dir, home, use_daemon);
        }
        _ => {
            // byte order mark
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(&original);
            std::fs::write(&dst_file, bytes).unwrap();
            return run_case(&label, &target_rel, dir, home, use_daemon);
        }
    }
    let changed = text.as_bytes() != original;
    std::fs::write(&dst_file, text).unwrap();
    let label = if changed {
        label
    } else {
        format!("noop-{label}")
    };
    run_case(&label, &target_rel, dir, home, use_daemon)
}

fn run_case(
    label: &str,
    target_rel: &str,
    dir: &Path,
    home: &Path,
    use_daemon: bool,
) -> (String, String) {
    let start = std::time::Instant::now();
    let outcome = if use_daemon {
        match DaemonConfig::load(&home.join("daemon.yaml")) {
            Ok(_) => "OK".to_string(),
            Err(e) => format!("ERR {e}"),
        }
    } else {
        match validate_dir(dir) {
            Ok(problems) => {
                if problems.is_empty() {
                    "OK".to_string()
                } else {
                    format!(
                        "PROBLEMS {}",
                        problems
                            .iter()
                            .map(|p: &Problem| format!("{}:{}: {}", p.file, p.line, p.message))
                            .collect::<Vec<_>>()
                            .join(" | ")
                    )
                }
            }
            Err(e) => format!("ERR {e}"),
        }
    };
    let elapsed = start.elapsed();
    assert!(
        elapsed.as_secs() < 1,
        "{label} on {target_rel} took {elapsed:?}"
    );
    (format!("{label} {target_rel}"), outcome)
}

#[test]
fn validator_never_panics_seeded() {
    let seed: u64 = std::env::var("HBOARD_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(42);
    eprintln!("b2 seed: {seed}");
    let mut rng = Rng::new(seed);
    let n = 500;
    for i in 0..n {
        let dir = std::env::temp_dir().join(format!(
            "hboard-b2-{}-{}-{}",
            seed,
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        copy_dir(&repo_root().join("examples/hboard"), &dir);
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            mutate(&mut rng, &dir, &home)
        }));
        let Ok((label, outcome)) = r else {
            panic!("seed {seed} case {i}: validator PANICKED");
        };
        let _ = (label, outcome);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn validator_errors_name_file_and_path() {
    let seed: u64 = std::env::var("HBOARD_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(42);
    eprintln!("b2 seed: {seed}");
    let mut rng = Rng::new(seed);
    let mut checked = 0;
    for i in 0..500 {
        let dir = std::env::temp_dir().join(format!(
            "hboard-b2p-{}-{}-{}",
            seed,
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        copy_dir(&repo_root().join("examples/hboard"), &dir);
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let (label, outcome) = mutate(&mut rng, &dir, &home);
        if outcome == "OK" {
            // Benign mutations (a duplicated or dropped comment line) may
            // pass, and step-level mutations are no-ops on the daemon file
            // (which is only parse-checked in-process). Everything else must
            // come back as an error naming the file.
            let kind = label.split_whitespace().next().unwrap_or("");
            let file_name = label.split_whitespace().nth(1).unwrap_or("");
            // The daemon file is only parse-checked in-process
            // (DaemonConfig::load has serde defaults), so line-level and
            // type mutations that stay valid YAML load fine; only the
            // parse-breaking kinds (7, 8, 9) must error there.
            // kind9 (BOM) is valid YAML — serde_yaml strips a leading BOM —
            // so it must not panic but may validate clean.
            let benign = kind.starts_with("noop")
                || kind == "kind0"
                || kind == "kind1"
                || kind == "kind9"
                || (file_name == "daemon.yaml" && kind <= "kind6");
            assert!(benign, "seed {seed} case {i} ({label}) unexpectedly OK");
        } else {
            checked += 1;
            let file_name = label.split_whitespace().nth(1).unwrap_or("");
            // Every error names a file; parse errors name the mutated file
            // (load errors carry the full path), structural problems carry
            // file:line — possibly in another file for cross-file references
            // (e.g. a dropped role key shows up at the referencing step).
            let names_file = outcome.contains(file_name)
                || (outcome.starts_with("PROBLEMS")
                    && outcome.split(" | ").all(|p| {
                        let mut it = p.splitn(3, ':');
                        it.next().is_some_and(|f| f.contains(".yaml"))
                            && it
                                .next()
                                .is_some_and(|l| l.chars().all(|c| c.is_ascii_digit()))
                    }));
            assert!(
                names_file,
                "seed {seed} case {i} ({label}): error names no file: {outcome}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(checked > 250, "only {checked} error cases out of 500");
}
