//! Isolated acceptance checks for local rebuild and rollback scripts.
#![allow(
    clippy::unwrap_used,
    reason = "integration fixture setup and assertions"
)]
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Fixture(PathBuf);

fn executable(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/bash\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

impl Fixture {
    fn new() -> Self {
        let out = Command::new("mktemp")
            .args(["-d", "/tmp/hboard-rebuild-test.XXXXXX"])
            .output()
            .unwrap();
        assert!(out.status.success(), "mktemp failed: {}", text(&out));
        let this = Self(PathBuf::from(String::from_utf8(out.stdout).unwrap().trim()));
        for dir in [
            "scripts",
            "app/.exact",
            "app/dist",
            "app/.work",
            "app/scripts",
            "tools",
            "target/release",
            "home/.hboard",
            "prefix/bin",
        ] {
            fs::create_dir_all(this.0.join(dir)).unwrap();
        }
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for file in ["rebuild.sh", "rebuild.fish", "packaging-common.sh"] {
            fs::copy(
                repo.join("scripts").join(file),
                this.0.join("scripts").join(file),
            )
            .unwrap();
        }
        fs::write(this.0.join("app/exact.pin"), "pinned\n").unwrap();
        fs::write(this.0.join("app/dist/index.html"), "fixture").unwrap();
        fs::write(this.0.join("home/.hboard/sentinel"), "untouched").unwrap();
        this.tool("id", "echo \"${FAKE_UID:-501}\"");
        this.tool("launchctl", "exit 1");
        this.tool("systemctl", "exit 1");
        this.tool("bun", "echo \"${FAKE_BUN:-1.4.2}\"");
        this.tool(
            "git",
            r#"case "$*" in *rev-parse*) echo pinned;; status*) :;; *) printf 'app/exact.pin\0';; esac"#,
        );
        this.tool(
            "cargo",
            r#"echo cargo >> "$FIXTURE/log"
cp "$FIXTURE/tools/new" target/release/hboard
cp "$FIXTURE/tools/new-runner" target/release/hboard-runner"#,
        );
        executable(
            &this.0.join("app/scripts/build.sh"),
            r#"echo ui >> "$FIXTURE/log""#,
        );
        executable(&this.0.join("prefix/bin/hboard"), "echo old");
        executable(&this.0.join("prefix/bin/hboard-runner"), "echo old runner");
        this.tool(
            "new",
            r#"
case "$1" in
    up)
        printf '127.0.0.1:12345\n' > "$HOME/.hboard/daemon.addr"
        if [[ ${2:-} == --foreground ]]; then exec sleep 60; fi ;;
    status) printf '{"commit":"fixture","app":{"source":"%s"}}\n' "${FAKE_APP:-dist}" ;;
    backup)
        [[ $HOME == "$FIXTURE/home" ]]
        [[ $("$FIXTURE/prefix/bin/hboard" --version) == old ]]
        echo backup-before-swap >> "$FIXTURE/log"
        mkdir -p "$4"; touch "$4/manifest.json" ;;
    --version) echo 'hboard new fixture' ;;
    init|validate|file|stop|doctor|restart) ;;
    *) exit 1 ;;
esac"#,
        );
        this.tool("new-runner", "echo 'hboard-runner new fixture'");
        this
    }

    fn tool(&self, name: &str, body: &str) {
        executable(&self.0.join("tools").join(name), body);
    }

    fn run(&self, shell: &str, args: &[&str], vars: &[(&str, &str)]) -> Output {
        let script = if shell == "fish" {
            "scripts/rebuild.fish"
        } else {
            "scripts/rebuild.sh"
        };
        Command::new(shell)
            .current_dir(&self.0)
            .arg(script)
            .arg("--prefix")
            .arg(self.0.join("prefix"))
            .args(args)
            .env("FIXTURE", &self.0)
            .env("HOME", self.0.join("home"))
            .env("BUN", self.0.join("tools/bun"))
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.0.join("tools").display()),
            )
            .envs(vars.iter().copied())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    fn installed(&self) -> PathBuf {
        self.0.join("prefix/bin/hboard")
    }

    fn log(&self) -> String {
        fs::read_to_string(self.0.join("log")).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(out: Output) -> String {
    assert!(out.status.success(), "{}", text(&out));
    let Output { stdout, stderr, .. } = out;
    let mut result = String::from_utf8(stdout).unwrap();
    result.push_str(&String::from_utf8_lossy(&stderr));
    result
}

#[test]
fn rebuild_refuses_root() {
    let f = Fixture::new();
    let out = f.run("bash", &[], &[("FAKE_UID", "0")]);
    assert!(!out.status.success());
    assert!(text(&out).contains("root"));
    assert!(!f.0.join("log").exists());
}

#[test]
fn rebuild_stops_without_the_pinned_bun_and_prints_the_fix() {
    let f = Fixture::new();
    let out = f.run("bash", &[], &[("FAKE_BUN", "0.0.0")]);
    assert!(!out.status.success());
    assert!(text(&out).contains("Bun 1.4.2 required. Set BUN"));
    assert!(!f.0.join("log").exists());
}

#[test]
fn rebuild_skips_ui_when_inputs_are_unchanged() {
    let f = Fixture::new();
    ok(f.run("bash", &["--sandbox"], &[]));
    assert!(ok(f.run("bash", &["--sandbox"], &[])).contains("UI up to date"));
    assert_eq!(f.log().lines().filter(|line| *line == "ui").count(), 1);
}

#[test]
fn rebuild_backs_up_before_the_swap() {
    let f = Fixture::new();
    ok(f.run("bash", &[], &[]));
    assert!(f.log().contains("backup-before-swap"));
}

#[test]
fn rebuild_swaps_by_rename_and_keeps_prev() {
    let f = Fixture::new();
    let old = fs::metadata(f.installed()).unwrap().ino();
    let original = fs::read(f.installed()).unwrap();
    ok(f.run("bash", &[], &[]));
    assert_ne!(fs::metadata(f.installed()).unwrap().ino(), old);
    assert_eq!(
        fs::read(f.installed().with_extension("prev")).unwrap(),
        original
    );
}

#[test]
fn rebuild_checks_the_binary_embeds_the_real_ui() {
    let f = Fixture::new();
    let out = f.run("bash", &[], &[("FAKE_APP", "placeholder")]);
    assert!(!out.status.success());
    assert!(text(&out).contains("placeholder"));
    assert!(!f.log().contains("backup-before-swap"));
}

#[test]
fn rebuild_dry_run_changes_nothing() {
    let f = Fixture::new();
    let original = fs::read(f.installed()).unwrap();
    assert!(ok(f.run("bash", &["--dry-run"], &[])).contains("Would back up"));
    assert_eq!(fs::read(f.installed()).unwrap(), original);
    assert!(!f.0.join("log").exists());
    assert!(!f.0.join("home/.hboard/backups").exists());
}

#[test]
fn rebuild_sandbox_never_touches_the_real_home() {
    let f = Fixture::new();
    let original = fs::read(f.installed()).unwrap();
    let demo = ok(f.run("bash", &["--sandbox"], &[]));
    assert!(demo.contains("Demo URL:"));
    assert_eq!(fs::read(f.installed()).unwrap(), original);
    let home = f.0.join("home/.hboard");
    assert_eq!(
        fs::read_to_string(home.join("sentinel")).unwrap(),
        "untouched"
    );
    assert_eq!(fs::read_dir(home).unwrap().count(), 1);
}

#[test]
fn rebuild_rollback_restores_prev() {
    let f = Fixture::new();
    fs::copy(f.0.join("tools/new"), f.installed().with_extension("prev")).unwrap();
    let runner = f.installed().with_file_name("hboard-runner");
    fs::copy(f.0.join("tools/new-runner"), runner.with_extension("prev")).unwrap();
    ok(f.run("bash", &["--rollback"], &[]));
    assert_eq!(
        fs::read(f.installed()).unwrap(),
        fs::read(f.0.join("tools/new")).unwrap()
    );
    assert!(!f.installed().with_extension("prev").exists());
    assert_eq!(
        fs::read(&runner).unwrap(),
        fs::read(f.0.join("tools/new-runner")).unwrap()
    );
    assert!(!runner.with_extension("prev").exists());
    assert!(!f.0.join("log").exists());
}

#[test]
fn rebuild_keeps_only_five_backup_sets() {
    let f = Fixture::new();
    let root = f.0.join("home/.hboard/backups");
    for day in 1..=6 {
        let set = root.join(format!("200001{day:02}T000000Z"));
        fs::create_dir_all(&set).unwrap();
        fs::write(set.join("manifest.json"), "{}").unwrap();
    }
    fs::create_dir(root.join("manual")).unwrap();
    ok(f.run("bash", &[], &[]));
    assert_eq!(fs::read_dir(&root).unwrap().count(), 6);
    assert!(!root.join("20000102T000000Z").exists());
    assert!(root.join("20000103T000000Z").exists());
    assert!(root.join("manual").exists());
}

#[test]
fn rebuild_fish_twin_runs_the_same_script() {
    let f = Fixture::new();
    let Ok(fish) = Command::new("which").arg("fish").output() else {
        return;
    };
    if !fish.status.success() {
        return;
    }
    let fish = String::from_utf8(fish.stdout).unwrap();
    let fish = fish.trim();
    let bash = ok(f.run("bash", &["--dry-run"], &[]));
    let twin = Command::new(fish)
        .current_dir(&f.0)
        .args(["scripts/rebuild.fish", "--prefix"])
        .arg(f.0.join("prefix"))
        .arg("--dry-run")
        .env("HOME", f.0.join("home"))
        .env("BUN", f.0.join("tools/bun"))
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", f.0.join("tools").display()),
        )
        .output()
        .unwrap();
    assert_eq!(ok(twin), bash);
}
