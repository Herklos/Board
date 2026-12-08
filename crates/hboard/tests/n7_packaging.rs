#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]

//! N7: user-level packaging. These tests do not run the full UI release.
//! They call the script hooks and install into a temporary HOME.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicU64 = AtomicU64::new(0);

const STUB_DOWN: &str = "#!/bin/sh\ncase \"$1\" in\n  doctor) exit 0 ;;\n  *) exit 1 ;;\nesac\n";
const STUB_UP: &str =
    "#!/bin/sh\ncase \"$1\" in\n  status) exit 0 ;;\n  doctor) exit 0 ;;\n  *) exit 0 ;;\nesac\n";

struct Layout {
    root: PathBuf,
    #[cfg(target_os = "macos")]
    token: String,
}

impl Layout {
    fn new(label: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let token = format!("hboard-n7-{label}-{n}-{}", std::process::id());
        let root = std::env::temp_dir().join(&token);
        fs::create_dir_all(&root).unwrap();
        Self {
            root,
            #[cfg(target_os = "macos")]
            token,
        }
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn project(&self) -> PathBuf {
        self.root.join("project")
    }

    fn prefix(&self) -> PathBuf {
        self.root.join("prefix")
    }
}

impl Drop for Layout {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct ChildGuard {
    child: Option<std::process::Child>,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        let pid = child.id();
        let _ = Command::new("kill").arg(pid.to_string()).status();
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => return,
                Ok(None) if start.elapsed() > Duration::from_secs(8) => {
                    let _ = Command::new("kill")
                        .args(["-KILL", &pid.to_string()])
                        .status();
                    let _ = child.wait();
                    return;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }
}

#[cfg(target_os = "macos")]
struct LaunchdGuard {
    label: String,
    marker: String,
    armed: bool,
    loaded_by_us: bool,
    pids: Vec<u32>,
}

#[cfg(target_os = "macos")]
impl LaunchdGuard {
    fn arm(marker: &str) -> Self {
        let uid = uid();
        let label = format!("gui/{uid}/dev.hboard.daemon");
        let output = Command::new("launchctl")
            .args(["print", &label])
            .output()
            .unwrap();
        assert!(
            !output.status.success(),
            "dev.hboard.daemon is already loaded; not touching it"
        );
        Self {
            label,
            marker: marker.to_string(),
            armed: true,
            loaded_by_us: false,
            pids: Vec::new(),
        }
    }

    fn note(&mut self) {
        let output = Command::new("launchctl")
            .args(["print", &self.label])
            .output()
            .unwrap();
        if blob(&output).contains(&self.marker) {
            self.loaded_by_us = true;
        }
    }

    fn finish(&mut self) {
        if !self.armed {
            return;
        }
        self.armed = false;
        let printed = Command::new("launchctl")
            .args(["print", &self.label])
            .output();
        let ours = self.loaded_by_us
            || printed
                .as_ref()
                .is_ok_and(|output| blob(output).contains(&self.marker));
        if ours {
            let _ = Command::new("launchctl")
                .args(["bootout", &self.label])
                .status();
        }
        for pid in &self.pids {
            let _ = Command::new("kill")
                .arg(pid.to_string())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for LaunchdGuard {
    fn drop(&mut self) {
        self.finish();
    }
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn blob(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[cfg(target_os = "macos")]
fn uid() -> String {
    let output = Command::new("id").arg("-u").output().unwrap();
    assert!(output.status.success(), "id -u failed");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn chmod_exec(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}

fn seal(dir: &Path) {
    let output = Command::new("bash")
        .arg("-c")
        .arg("source \"$1\" && write_tree_sums \"$2\"")
        .arg("seal")
        .arg(repo().join("scripts/packaging-common.sh"))
        .arg(dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "seal: {}", blob(&output));
}

fn write_stub(dir: &Path, body: &str) {
    fs::create_dir_all(dir).unwrap();
    let dir = dir.join("bin");
    fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("hboard");
    let body = body.replacen(
        "#!/bin/sh\n",
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo hboard 0.0.0; exit 0; fi\n",
        1,
    );
    fs::write(&bin, body).unwrap();
    let runner = dir.join("hboard-runner");
    fs::write(&runner, "#!/bin/sh\necho hboard-runner 0.0.0\n").unwrap();
    chmod_exec(&runner);
    chmod_exec(&bin);
}

fn sealed_release(root: &Path, body: &str) -> PathBuf {
    let dir = root.join("release");
    write_stub(&dir, body);
    seal(&dir);
    dir
}

fn protect(root: &Path) -> PathBuf {
    let bin = root.join("stubbin");
    fs::create_dir_all(&bin).unwrap();
    let log = root.join("launchctl.log");
    let script = bin.join("launchctl");
    fs::write(
        &script,
        format!("#!/bin/sh\necho \"$*\" >> \"{}\"\nexit 1\n", log.display()),
    )
    .unwrap();
    chmod_exec(&script);
    bin
}

fn path_with(front: &Path) -> String {
    match std::env::var("PATH") {
        Ok(path) => format!("{}:{path}", front.display()),
        Err(_) => front.display().to_string(),
    }
}

fn prepare(layout: &Layout) -> (PathBuf, PathBuf, PathBuf) {
    let home = layout.home();
    let project = layout.project();
    let prefix = layout.prefix();
    fs::create_dir_all(home.join(".hboard")).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::write(home.join(".hboard/daemon.yaml"), "listen: 127.0.0.1:9\n").unwrap();
    fs::write(home.join(".hboard/tokens.db"), b"token-canary").unwrap();
    (home, project, prefix)
}

fn install(
    home: &Path,
    prefix: &Path,
    project: &Path,
    release: &Path,
    flags: &[&str],
    path_front: Option<&Path>,
    script: &Path,
) -> Output {
    let mut cmd = Command::new("bash");
    cmd.arg(script)
        .arg("--prefix")
        .arg(prefix)
        .arg("--project-dir")
        .arg(project)
        .args(flags)
        .arg(release)
        .env("HOME", home)
        .env("SHELL", "/bin/bash")
        .env_remove("HBOARD_URL");
    if let Some(front) = path_front {
        cmd.env("PATH", path_with(front));
    }
    cmd.output().unwrap()
}

fn unit_path(home: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/LaunchAgents/dev.hboard.daemon.plist")
    } else {
        home.join(".config/systemd/user/hboard.service")
    }
}

fn corrupt_sums(path: &Path) {
    let text = fs::read_to_string(path).unwrap();
    let mut chars: Vec<char> = text.chars().collect();
    let first = chars.first().copied().unwrap();
    let repl = if first == '0' { '1' } else { '0' };
    *chars.first_mut().unwrap() = repl;
    fs::write(path, chars.into_iter().collect::<String>()).unwrap();
}

fn real_home_snapshot() -> Vec<(&'static str, Option<String>)> {
    let home = PathBuf::from(std::env::var("HOME").unwrap()).join(".hboard");
    ["daemon.addr", "daemon.yaml"]
        .into_iter()
        .map(|name| {
            let path = home.join(name);
            let digest = fs::read(&path).ok().map(|bytes| {
                let mut hasher = Sha256::new();
                hasher.update(&bytes);
                let modified = fs::metadata(&path).and_then(|meta| meta.modified()).ok();
                format!(
                    "{}:{modified:?}:{}",
                    bytes.len(),
                    hex::encode(hasher.finalize())
                )
            });
            (name, digest)
        })
        .collect()
}

fn assert_real_home_unchanged(before: &[(&str, Option<String>)]) {
    let after = real_home_snapshot();
    for (name, digest) in before {
        let now = after
            .iter()
            .find(|(item, _)| item == name)
            .map(|(_, value)| value);
        assert_eq!(now, Some(digest), "{name} in the real daemon home changed");
    }
}

fn alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[cfg(target_os = "macos")]
fn init_git_repo(project: &Path) {
    let init = Command::new("git")
        .args(["init", "-b", "main"])
        .current_dir(project)
        .output()
        .unwrap();
    assert!(init.status.success(), "git init failed: {}", blob(&init));
    let commit = Command::new("git")
        .args([
            "-c",
            "user.email=n7@example.invalid",
            "-c",
            "user.name=n7",
            "commit",
            "--allow-empty",
            "-m",
            "init",
        ])
        .current_dir(project)
        .output()
        .unwrap();
    assert!(
        commit.status.success(),
        "git commit failed: {}",
        blob(&commit)
    );
}

fn port0_yaml(project: &Path, db: &Path) -> String {
    format!(
        "listen: 127.0.0.1:0\nprojects:\n  - name: default\n    repo_path: \"{}\"\n    trunk: main\n    adapter: sqlite\n    db_path: \"{}\"\n",
        project.display(),
        db.display()
    )
}

fn wait_addr(home: &Path, pid: Option<u32>) -> String {
    let path = home.join(".hboard/daemon.addr");
    for _ in 0..30 {
        if let Ok(text) = fs::read_to_string(&path) {
            let addr = text.trim().to_string();
            if !addr.is_empty() {
                return addr;
            }
        }
        if let Some(pid) = pid {
            assert!(alive(pid), "daemon exited before daemon.addr was written");
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let err = fs::read_to_string(home.join(".hboard/daemon.stderr.log")).unwrap_or_default();
    let out = fs::read_to_string(home.join(".hboard/daemon.stdout.log")).unwrap_or_default();
    panic!("daemon.addr was not written\n{out}{err}");
}

#[cfg(target_os = "macos")]
fn status_value(bin: &Path, home: &Path, url: &str) -> serde_json::Value {
    let output = Command::new(bin)
        .args(["status", "--json", "--url", url])
        .env("HOME", home)
        .env_remove("HBOARD_URL")
        .output()
        .unwrap();
    assert!(output.status.success(), "status: {}", blob(&output));
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn inner_checksum_mismatch_refuses() {
    let layout = Layout::new("inner");
    let (home, project, prefix) = prepare(&layout);
    let release = sealed_release(&layout.root, STUB_DOWN);
    corrupt_sums(&release.join("SHA256SUMS"));
    let output = install(
        &home,
        &prefix,
        &project,
        &release,
        &["--no-enable"],
        Some(&protect(&layout.root)),
        &repo().join("scripts/install.sh"),
    );
    assert!(!output.status.success(), "checksum mismatch must fail");
    assert!(
        blob(&output).contains("checksum mismatch"),
        "{}",
        blob(&output)
    );
    assert!(!prefix.exists(), "prefix was created after a bad checksum");
}

#[test]
fn outer_checksum_mismatch_refuses_before_extract() {
    let layout = Layout::new("outer");
    let (home, project, prefix) = prepare(&layout);
    let release = sealed_release(&layout.root, STUB_DOWN);
    assert!(
        release.join("SHA256SUMS").is_file(),
        "inner sums missing before the archive is built"
    );
    let packed = layout.root.join("packed");
    fs::create_dir_all(&packed).unwrap();
    let archive = packed.join("hboard-0.1.0-test.tar.gz");
    let status = Command::new("tar")
        .env("COPYFILE_DISABLE", "1")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&layout.root)
        .arg("release")
        .status()
        .unwrap();
    assert!(status.success(), "tar failed");
    let sum = Command::new("bash")
        .arg("-c")
        .arg("source \"$1\" && write_one_sum \"$2\" \"$3\"")
        .arg("sum")
        .arg(repo().join("scripts/packaging-common.sh"))
        .arg(&archive)
        .arg(packed.join("SHA256SUMS"))
        .status()
        .unwrap();
    assert!(sum.success(), "outer sum failed");
    corrupt_sums(&packed.join("SHA256SUMS"));
    let tmpdir = layout.root.join("tmpdir");
    fs::create_dir_all(&tmpdir).unwrap();
    let output = Command::new("bash")
        .arg(repo().join("scripts/install.sh"))
        .args(["--prefix"])
        .arg(&prefix)
        .arg("--project-dir")
        .arg(&project)
        .arg("--no-enable")
        .arg(&archive)
        .env("HOME", &home)
        .env("SHELL", "/bin/bash")
        .env("TMPDIR", &tmpdir)
        .env("PATH", path_with(&protect(&layout.root)))
        .env_remove("HBOARD_URL")
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", blob(&output));
    assert!(
        blob(&output).contains("checksum mismatch"),
        "{}",
        blob(&output)
    );
    assert!(!prefix.exists(), "prefix was created after a bad outer sum");
    let entries = fs::read_dir(&tmpdir).unwrap().count();
    assert_eq!(entries, 0, "archive was extracted before the outer sum");
}

#[test]
fn install_is_idempotent() {
    let layout = Layout::new("idem");
    let (home, project, prefix) = prepare(&layout);
    let release = sealed_release(&layout.root, STUB_DOWN);
    let script = repo().join("scripts/install.sh");
    let front = protect(&layout.root);
    let yaml = fs::read(home.join(".hboard/daemon.yaml")).unwrap();
    let tokens = fs::read(home.join(".hboard/tokens.db")).unwrap();
    let first = install(
        &home,
        &prefix,
        &project,
        &release,
        &["--no-enable"],
        Some(&front),
        &script,
    );
    assert!(first.status.success(), "{}", blob(&first));
    assert!(blob(&first).contains("--shell bash"), "{}", blob(&first));
    let unit = unit_path(&home);
    let mut text = fs::read_to_string(&unit).unwrap();
    text.push_str("\nn7-unit-marker\n");
    fs::write(&unit, text).unwrap();
    let second = install(
        &home,
        &prefix,
        &project,
        &release,
        &["--no-enable"],
        Some(&front),
        &script,
    );
    assert!(second.status.success(), "{}", blob(&second));
    let kept = fs::read_to_string(&unit).unwrap();
    assert!(
        kept.contains("n7-unit-marker"),
        "second run rewrote the unit"
    );
    assert_eq!(fs::read(home.join(".hboard/daemon.yaml")).unwrap(), yaml);
    assert_eq!(fs::read(home.join(".hboard/tokens.db")).unwrap(), tokens);
    assert!(prefix.join("bin/hboard").is_file(), "binary was not copied");
}

#[test]
fn force_backs_up_the_unit_and_leaves_daemon_yaml() {
    let layout = Layout::new("force");
    let (home, project, prefix) = prepare(&layout);
    let release = sealed_release(&layout.root, STUB_DOWN);
    let script = repo().join("scripts/install.sh");
    let front = protect(&layout.root);
    let yaml = fs::read(home.join(".hboard/daemon.yaml")).unwrap();
    let first = install(
        &home,
        &prefix,
        &project,
        &release,
        &["--no-enable"],
        Some(&front),
        &script,
    );
    assert!(first.status.success(), "{}", blob(&first));
    let unit = unit_path(&home);
    let mut text = fs::read_to_string(&unit).unwrap();
    text.push_str("\nn7-unit-marker\n");
    fs::write(&unit, &text).unwrap();
    let forced = install(
        &home,
        &prefix,
        &project,
        &release,
        &["--force", "--no-enable"],
        Some(&front),
        &script,
    );
    assert!(forced.status.success(), "{}", blob(&forced));
    let bak = PathBuf::from(format!("{}.bak", unit.display()));
    let saved = fs::read_to_string(&bak).unwrap();
    assert!(
        saved.contains("n7-unit-marker"),
        "backup lost the previous unit"
    );
    assert!(
        !fs::read_to_string(&unit)
            .unwrap()
            .contains("n7-unit-marker"),
        "force did not replace the unit"
    );
    assert_eq!(fs::read(home.join(".hboard/daemon.yaml")).unwrap(), yaml);
    assert_eq!(
        fs::read(home.join(".hboard/tokens.db")).unwrap(),
        b"token-canary"
    );
}

#[test]
fn placeholder_status_is_rejected() {
    let output = status_hook(r#"{"app":{"source":"placeholder"}}"#);
    assert!(!output.status.success(), "placeholder must fail");
    assert!(blob(&output).contains("placeholder"), "{}", blob(&output));
}

#[test]
fn dist_status_is_accepted() {
    let output = status_hook(r#"{"app":{"source":"dist"}}"#);
    assert!(output.status.success(), "{}", blob(&output));
}

fn status_hook(json: &str) -> Output {
    let mut child = Command::new("bash")
        .arg(repo().join("scripts/release.sh"))
        .arg("--check-status")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(json.as_bytes()).unwrap();
    }
    child.wait_with_output().unwrap()
}

#[test]
fn daemon_home_project_dir_is_refused() {
    let layout = Layout::new("home");
    let (home, project, prefix) = prepare(&layout);
    let release = sealed_release(&layout.root, STUB_DOWN);
    let script = repo().join("scripts/install.sh");
    let front = protect(&layout.root);
    let as_home = install(
        &home,
        &prefix,
        &home,
        &release,
        &["--no-enable"],
        Some(&front),
        &script,
    );
    assert!(!as_home.status.success(), "{}", blob(&as_home));
    assert!(blob(&as_home).contains("daemon home"), "{}", blob(&as_home));
    assert!(!prefix.exists(), "prefix created for a daemon-home project");
    let marked = layout.root.join("marked");
    fs::create_dir_all(marked.join(".hboard")).unwrap();
    fs::write(marked.join(".hboard/daemon.yaml"), "listen: 127.0.0.1:9\n").unwrap();
    let other = layout.root.join("prefix-marked");
    let marked_out = install(
        &home,
        &other,
        &marked,
        &release,
        &["--no-enable"],
        Some(&front),
        &script,
    );
    assert!(!marked_out.status.success(), "{}", blob(&marked_out));
    assert!(
        blob(&marked_out).contains("daemon home"),
        "{}",
        blob(&marked_out)
    );
    assert!(!other.exists(), "prefix created for a marked project");
    let _ = project;
}

#[test]
fn odd_prefix_is_refused() {
    let layout = Layout::new("odd");
    let (home, project, _) = prepare(&layout);
    let release = sealed_release(&layout.root, STUB_DOWN);
    let front = protect(&layout.root);
    for bad in ["a&b", "a|b", "a<b"] {
        let prefix = layout.root.join(bad);
        let output = install(
            &home,
            &prefix,
            &project,
            &release,
            &["--no-enable"],
            Some(&front),
            &repo().join("scripts/install.sh"),
        );
        assert!(!output.status.success(), "{bad}: {}", blob(&output));
        assert!(
            blob(&output).contains("cannot quote safely"),
            "{bad}: {}",
            blob(&output)
        );
        assert!(!prefix.exists(), "{bad} prefix was created");
    }
}

#[test]
fn root_is_refused() {
    let layout = Layout::new("root");
    let bin = layout.root.join("stubbin");
    fs::create_dir_all(&bin).unwrap();
    let id_stub = bin.join("id");
    fs::write(
        &id_stub,
        "#!/bin/sh\nif [ \"$1\" = \"-u\" ]; then echo 0; exit 0; fi\nexec /usr/bin/id \"$@\"\n",
    )
    .unwrap();
    chmod_exec(&id_stub);
    let prefix = layout.root.join("prefix");
    let output = Command::new("bash")
        .arg(repo().join("scripts/install.sh"))
        .arg("--prefix")
        .arg(&prefix)
        .arg("--project-dir")
        .arg(layout.root.join("project"))
        .arg("--no-enable")
        .arg(layout.root.join("missing"))
        .env("HOME", layout.home())
        .env("PATH", path_with(&bin))
        .env_remove("HBOARD_URL")
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", blob(&output));
    assert!(blob(&output).contains("user-level"), "{}", blob(&output));
    assert!(!prefix.exists(), "root install created a prefix");
}

#[test]
fn rendered_unit_mentions_the_project_and_lints() {
    let layout = Layout::new("plist");
    let (home, _, prefix) = prepare(&layout);
    let project = layout.root.join("my project");
    fs::create_dir_all(&project).unwrap();
    let release = sealed_release(&layout.root, STUB_DOWN);
    let output = install(
        &home,
        &prefix,
        &project,
        &release,
        &["--no-enable"],
        Some(&protect(&layout.root)),
        &repo().join("scripts/install.sh"),
    );
    assert!(output.status.success(), "{}", blob(&output));
    let unit = fs::read_to_string(unit_path(&home)).unwrap();
    let project_abs = project.canonicalize().unwrap();
    assert!(
        unit.contains(&project_abs.display().to_string()),
        "unit lost the project dir: {unit}"
    );
    assert!(unit.contains("up"), "{unit}");
    assert!(!unit.to_ascii_lowercase().contains("token"), "{unit}");
    assert!(!unit.to_ascii_lowercase().contains("secret"), "{unit}");
    assert!(!unit.to_ascii_lowercase().contains("password"), "{unit}");
    if cfg!(target_os = "macos") {
        let status = Command::new("plutil")
            .args(["-lint"])
            .arg(unit_path(&home))
            .status()
            .unwrap();
        assert!(status.success(), "plutil -lint failed");
    }
}

#[test]
fn unit_templates_carry_no_secret() {
    let service = fs::read_to_string(repo().join("packaging/hboard.service")).unwrap();
    let plist = fs::read_to_string(repo().join("packaging/dev.hboard.daemon.plist")).unwrap();
    assert!(service.contains("Restart=on-failure"), "{service}");
    assert!(service.contains("NoNewPrivileges=yes"), "{service}");
    assert!(service.contains("up --foreground"), "{service}");
    assert!(plist.contains("RunAtLoad"), "{plist}");
    assert!(plist.contains("KeepAlive"), "{plist}");
    assert!(plist.contains("dev.hboard.daemon"), "{plist}");
    for text in [&service, &plist] {
        let lower = text.to_ascii_lowercase();
        assert!(!lower.contains("token"), "{text}");
        assert!(!lower.contains("secret"), "{text}");
        assert!(!lower.contains("password"), "{text}");
    }
}

#[test]
fn systemd_unit_lints_when_systemd_analyze_exists() {
    let found = Command::new("systemd-analyze").arg("--version").output();
    if found.is_err() {
        return;
    }
    let output = found.unwrap();
    if !output.status.success() {
        return;
    }
    let layout = Layout::new("systemd");
    let (home, project, prefix) = prepare(&layout);
    let release = sealed_release(&layout.root, STUB_DOWN);
    let installed = install(
        &home,
        &prefix,
        &project,
        &release,
        &["--no-enable"],
        Some(&protect(&layout.root)),
        &repo().join("scripts/install.sh"),
    );
    assert!(installed.status.success(), "{}", blob(&installed));
    let verified = Command::new("systemd-analyze")
        .arg("verify")
        .arg(unit_path(&home))
        .output()
        .unwrap();
    assert!(verified.status.success(), "{}", blob(&verified));
}

#[test]
fn artifact_name_uses_the_package_version_and_host() {
    let output = Command::new("bash")
        .arg(repo().join("scripts/release.sh"))
        .arg("--print-name")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", blob(&output));
    let name = String::from_utf8(output.stdout).unwrap();
    let name = name.trim();
    let os = Command::new("uname").arg("-s").output().unwrap();
    let arch = Command::new("uname").arg("-m").output().unwrap();
    let expected = format!(
        "hboard-{}-{}-{}",
        env!("CARGO_PKG_VERSION"),
        String::from_utf8(os.stdout)
            .unwrap()
            .trim()
            .to_ascii_lowercase(),
        String::from_utf8(arch.stdout).unwrap().trim()
    );
    assert_eq!(name, expected, "artifact name");
}

#[test]
fn fish_install_prints_shell_fish() {
    if Command::new("fish").arg("--version").output().is_err() {
        return;
    }
    let layout = Layout::new("fish");
    let (home, project, prefix) = prepare(&layout);
    let release = sealed_release(&layout.root, STUB_DOWN);
    let output = Command::new("fish")
        .arg(repo().join("scripts/install.fish"))
        .arg("--prefix")
        .arg(&prefix)
        .arg("--project-dir")
        .arg(&project)
        .arg("--no-enable")
        .arg(&release)
        .env("HOME", &home)
        .env("SHELL", "/bin/bash")
        .env("PATH", path_with(&protect(&layout.root)))
        .env_remove("HBOARD_URL")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", blob(&output));
    assert!(blob(&output).contains("--shell fish"), "{}", blob(&output));
}

#[test]
fn archive_layout_installs_from_its_own_script() {
    let layout = Layout::new("layout");
    let (home, project, prefix) = prepare(&layout);
    let release = layout.root.join("release");
    fs::create_dir_all(release.join("packaging")).unwrap();
    let root = repo();
    fs::copy(root.join("scripts/install.sh"), release.join("install.sh")).unwrap();
    fs::copy(
        root.join("scripts/packaging-common.sh"),
        release.join("packaging-common.sh"),
    )
    .unwrap();
    fs::copy(
        root.join("packaging/hboard.service"),
        release.join("packaging/hboard.service"),
    )
    .unwrap();
    fs::copy(
        root.join("packaging/dev.hboard.daemon.plist"),
        release.join("packaging/dev.hboard.daemon.plist"),
    )
    .unwrap();
    chmod_exec(&release.join("install.sh"));
    write_stub(&release, STUB_DOWN);
    seal(&release);
    let output = install(
        &home,
        &prefix,
        &project,
        &release,
        &["--no-enable"],
        Some(&protect(&layout.root)),
        &release.join("install.sh"),
    );
    assert!(output.status.success(), "{}", blob(&output));
    assert!(prefix.join("bin/hboard").is_file(), "binary missing");
    assert!(prefix.join("bin/hboard-runner").is_file(), "runner missing");
    let unit = fs::read_to_string(unit_path(&home)).unwrap();
    assert!(
        unit.contains(&project.canonicalize().unwrap().display().to_string()),
        "{unit}"
    );
}

#[test]
fn uninstall_keeps_daemon_yaml_and_removes_the_binary() {
    let layout = Layout::new("uninstall");
    let (home, project, prefix) = prepare(&layout);
    fs::write(home.join(".hboard/runner.yaml"), b"runner-canary").unwrap();
    let release = sealed_release(&layout.root, STUB_DOWN);
    let front = protect(&layout.root);
    let script = repo().join("scripts/install.sh");
    let installed = install(
        &home,
        &prefix,
        &project,
        &release,
        &["--no-enable"],
        Some(&front),
        &script,
    );
    assert!(installed.status.success(), "{}", blob(&installed));
    let yaml = fs::read(home.join(".hboard/daemon.yaml")).unwrap();
    let output = Command::new("bash")
        .arg(repo().join("scripts/uninstall.sh"))
        .arg("--prefix")
        .arg(&prefix)
        .env("HOME", &home)
        .env("PATH", path_with(&front))
        .env_remove("HBOARD_URL")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", blob(&output));
    assert!(!prefix.join("bin/hboard").exists(), "binary was kept");
    assert!(
        !prefix.join("bin/hboard-runner").exists(),
        "runner was kept"
    );
    assert_eq!(
        fs::read(home.join(".hboard/runner.yaml")).unwrap(),
        b"runner-canary"
    );
    assert_eq!(fs::read(home.join(".hboard/daemon.yaml")).unwrap(), yaml);
    assert!(
        home.join(".hboard/tokens.db").is_file(),
        "token store removed"
    );
}

#[test]
fn uninstall_keeps_the_binary_when_status_succeeds() {
    let layout = Layout::new("uninstall-up");
    let (home, project, prefix) = prepare(&layout);
    let release = sealed_release(&layout.root, STUB_UP);
    let front = protect(&layout.root);
    let installed = install(
        &home,
        &prefix,
        &project,
        &release,
        &["--no-enable"],
        Some(&front),
        &repo().join("scripts/install.sh"),
    );
    assert!(installed.status.success(), "{}", blob(&installed));
    fs::write(home.join(".hboard/daemon.addr"), "http://127.0.0.1:9\n").unwrap();
    let output = Command::new("bash")
        .arg(repo().join("scripts/uninstall.sh"))
        .arg("--prefix")
        .arg(&prefix)
        .env("HOME", &home)
        .env("PATH", path_with(&front))
        .env_remove("HBOARD_URL")
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", blob(&output));
    assert!(blob(&output).contains("hboard stop"), "{}", blob(&output));
    assert!(
        prefix.join("bin/hboard").is_file(),
        "binary removed while status succeeded"
    );
    let log = layout.root.join("launchctl.log");
    if log.exists() {
        let text = fs::read_to_string(&log).unwrap();
        assert!(
            !text.contains("bootout"),
            "uninstall booted out a service it did not load: {text}"
        );
    }
}

#[test]
fn prove_binary_matches_embedded_source() {
    let before = real_home_snapshot();
    let output = Command::new("bash")
        .arg(repo().join("scripts/release.sh"))
        .arg("--prove-binary")
        .arg(env!("CARGO_BIN_EXE_hboard"))
        .env_remove("HBOARD_URL")
        .output()
        .unwrap();
    if hboard::app::EMBEDDED_SOURCE == "dist" {
        assert!(output.status.success(), "{}", blob(&output));
    } else {
        assert!(!output.status.success(), "{}", blob(&output));
        assert!(blob(&output).contains("placeholder"), "{}", blob(&output));
    }
    assert_real_home_unchanged(&before);
}

#[test]
fn a_running_daemon_is_left_running() {
    let before = real_home_snapshot();
    let layout = Layout::new("running");
    let home = layout.home();
    let project = layout.project();
    let prefix = layout.prefix();
    fs::create_dir_all(home.join(".hboard/default")).unwrap();
    fs::create_dir_all(&project).unwrap();
    let db = home.join(".hboard/default/board.db");
    fs::write(home.join(".hboard/daemon.yaml"), port0_yaml(&project, &db)).unwrap();
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_hboard"));
    let child = Command::new(&bin)
        .args(["up", "--foreground"])
        .current_dir(&project)
        .env("HOME", &home)
        .env_remove("HBOARD_URL")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    let _guard = ChildGuard { child: Some(child) };
    let _addr = wait_addr(&home, Some(pid));
    let secret = fs::read(home.join(".hboard/ui-secret")).unwrap();
    let secret_text = String::from_utf8_lossy(&secret).into_owned();
    assert!(secret_text.len() >= 8, "ui secret was empty");
    let release = layout.root.join("release");
    fs::create_dir_all(&release).unwrap();
    fs::create_dir_all(release.join("bin")).unwrap();
    fs::copy(&bin, release.join("bin/hboard")).unwrap();
    fs::copy(
        env!("CARGO_BIN_EXE_hboard-runner"),
        release.join("bin/hboard-runner"),
    )
    .unwrap();
    chmod_exec(&release.join("bin/hboard"));
    chmod_exec(&release.join("bin/hboard-runner"));
    seal(&release);
    let front = protect(&layout.root);
    let output = install(
        &home,
        &prefix,
        &project,
        &release,
        &[],
        Some(&front),
        &repo().join("scripts/install.sh"),
    );
    let body = blob(&output);
    assert!(output.status.success(), "{body}");
    assert!(body.contains("left running"), "{body}");
    assert!(body.contains("restart"), "{body}");
    assert!(body.contains("stop"), "{body}");
    assert!(
        !body.contains(&secret_text),
        "installer printed the ui secret"
    );
    let log = layout.root.join("launchctl.log");
    assert!(
        !log.exists() || fs::read(&log).unwrap().is_empty(),
        "launchctl was called while a daemon was already running"
    );
    assert!(alive(pid), "the running daemon was killed");
    assert_real_home_unchanged(&before);
}

#[cfg(target_os = "macos")]
fn wait_new_pid(home: &Path, installed: &Path, old_pid: u64) -> u64 {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(35) {
        if let Ok(text) = fs::read_to_string(home.join(".hboard/daemon.addr")) {
            let next = text.trim();
            if !next.is_empty() {
                let output = Command::new(installed)
                    .args(["status", "--json", "--url", next])
                    .env("HOME", home)
                    .env_remove("HBOARD_URL")
                    .output()
                    .unwrap();
                if output.status.success() {
                    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output.stdout) {
                        if let Some(pid) = value.get("pid").and_then(serde_json::Value::as_u64) {
                            if pid != old_pid {
                                let again = value
                                    .get("listen")
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or("");
                                assert_ne!(
                                    again, "127.0.0.1:7878",
                                    "restart bound the default port"
                                );
                                return pid;
                            }
                        }
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let err = fs::read_to_string(home.join(".hboard/daemon.stderr.log")).unwrap_or_default();
    panic!("launchd did not start a new pid within 35s\n{err}");
}

#[cfg(target_os = "macos")]
#[test]
fn launchd_restarts_the_daemon_it_started() {
    let before = real_home_snapshot();
    let layout = Layout::new("launchd");
    let mut guard = LaunchdGuard::arm(&layout.token);
    let home = layout.home();
    let project = layout.project();
    let prefix = layout.prefix();
    fs::create_dir_all(home.join(".hboard/default")).unwrap();
    fs::create_dir_all(&project).unwrap();
    init_git_repo(&project);
    let db = home.join(".hboard/default/board.db");
    fs::write(home.join(".hboard/daemon.yaml"), port0_yaml(&project, &db)).unwrap();
    let release = layout.root.join("release");
    fs::create_dir_all(&release).unwrap();
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_hboard"));
    fs::create_dir_all(release.join("bin")).unwrap();
    fs::copy(&bin, release.join("bin/hboard")).unwrap();
    fs::copy(
        env!("CARGO_BIN_EXE_hboard-runner"),
        release.join("bin/hboard-runner"),
    )
    .unwrap();
    chmod_exec(&release.join("bin/hboard"));
    chmod_exec(&release.join("bin/hboard-runner"));
    seal(&release);
    let output = install(
        &home,
        &prefix,
        &project,
        &release,
        &[],
        None,
        &repo().join("scripts/install.sh"),
    );
    assert!(output.status.success(), "{}", blob(&output));
    guard.note();
    assert!(
        guard.loaded_by_us,
        "launchd did not load the temp-home plist: {}",
        blob(&output)
    );
    let addr = wait_addr(&home, None);
    let installed = prefix.join("bin/hboard");
    let version = Command::new(prefix.join("bin/hboard-runner"))
        .arg("--version")
        .env("HOME", &home)
        .output()
        .unwrap();
    assert!(version.status.success(), "{}", blob(&version));
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim(),
        format!("hboard-runner {}", hboard::VERSION_STRING)
    );
    let first = status_value(&installed, &home, &addr);
    let old_pid = first
        .get("pid")
        .and_then(serde_json::Value::as_u64)
        .unwrap();
    let old_u32 = u32::try_from(old_pid).unwrap();
    guard.pids.push(old_u32);
    let listen = first
        .get("listen")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    assert_ne!(listen, "127.0.0.1:7878", "daemon bound the default port");
    let yaml = fs::read_to_string(home.join(".hboard/daemon.yaml")).unwrap();
    assert!(yaml.contains("listen: 127.0.0.1:0"), "{yaml}");
    let _ = Command::new("kill")
        .arg(old_u32.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let new_pid = wait_new_pid(&home, &installed, old_pid);
    guard.pids.push(u32::try_from(new_pid).unwrap());
    assert!(alive(u32::try_from(new_pid).unwrap()), "new pid is dead");
    assert_launchd_cli_restart(&home, &project, &installed, new_pid, &mut guard);
    assert_installed_doctor(&home, &project, &installed);
    guard.finish();
    assert_real_home_unchanged(&before);
}

#[cfg(target_os = "macos")]
fn assert_launchd_cli_restart(
    home: &Path,
    project: &Path,
    installed: &Path,
    new_pid: u64,
    guard: &mut LaunchdGuard,
) {
    let restart = Command::new(installed)
        .arg("restart")
        .current_dir(project)
        .env("HOME", home)
        .env_remove("HBOARD_URL")
        .output()
        .unwrap();
    assert!(restart.status.success(), "{}", blob(&restart));
    let restarted_pid = wait_new_pid(home, installed, new_pid);
    guard.pids.push(u32::try_from(restarted_pid).unwrap());
    let job = Command::new("launchctl")
        .args(["print", &format!("gui/{}/dev.hboard.daemon", uid())])
        .output()
        .unwrap();
    let expected_pid = format!("pid = {restarted_pid}");
    assert!(
        blob(&job).lines().any(|line| line.trim() == expected_pid),
        "{}",
        blob(&job)
    );
}

#[cfg(target_os = "macos")]
fn assert_installed_doctor(home: &Path, project: &Path, installed: &Path) {
    let doctor = Command::new(installed)
        .arg("doctor")
        .current_dir(project)
        .env("HOME", home)
        .env_remove("HBOARD_URL")
        .output()
        .unwrap();
    let output = blob(&doctor);
    if std::path::Path::new(&repo().join("app/dist/index.html")).is_file() {
        assert!(doctor.status.success(), "doctor was not clean:\n{output}");
    } else {
        let warnings: Vec<_> = output
            .lines()
            .filter(|line| line.starts_with("warn ") || line.starts_with("fail "))
            .collect();
        assert_eq!(warnings.len(), 1, "{output}");
        assert!(
            warnings
                .first()
                .is_some_and(|line| line.starts_with("warn embedded app bundle: placeholder")),
            "{output}"
        );
        assert_eq!(doctor.status.code(), Some(1), "{output}");
    }
}
