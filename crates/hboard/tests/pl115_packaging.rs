//! Port-free checks for the release's executable pair.

//! Port-free checks for the paired release binaries.
#![allow(clippy::unwrap_used, reason = "integration test assertions")]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

#[test]
fn packaging_scripts_name_both_binaries() {
    for entry in fs::read_dir(Path::new(ROOT).join("scripts")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().and_then(|name| name.to_str());
        if !matches!(
            name,
            Some("install" | "uninstall" | "rebuild" | "release" | "packaging-common")
        ) {
            continue;
        }
        let script = fs::read_to_string(&path).unwrap();
        if script
            .replace("bin/hboard-runner", "")
            .contains("bin/hboard")
        {
            assert!(script.contains("bin/hboard-runner"), "{}", path.display());
        }
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(cmd: &mut Command) -> String {
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn release_archive_seals_both_executables() {
    let temp = Scratch(PathBuf::from(
        run(Command::new("mktemp").args(["-d", "/tmp/pl115-archive-XXXXXX"])).trim(),
    ));
    let home = temp.0.join("home");
    let dist = temp.0.join("dist");
    fs::create_dir(&home).unwrap();
    let script = Path::new(ROOT).join("scripts/release.sh");
    let base = run(Command::new("bash").arg(&script).arg("--print-name"));
    let base = base.trim();
    let binaries = Path::new(env!("CARGO_BIN_EXE_hboard")).parent().unwrap();
    run(Command::new("bash")
        .arg(&script)
        .arg("--stage")
        .arg(binaries)
        .arg(&dist)
        .env("HOME", &home));

    let archive = dist.join(format!("{base}.tar.gz"));
    let extracted = temp.0.join("extract");
    fs::create_dir(&extracted).unwrap();
    run(Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(&extracted));
    let tree = extracted.join(base);
    let sums = fs::read_to_string(tree.join("SHA256SUMS")).unwrap();
    for name in ["hboard", "hboard-runner"] {
        let member = format!("bin/{name}");
        let file = tree.join(&member);
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(
            fs::read(file).unwrap(),
            fs::read(binaries.join(name)).unwrap()
        );
        assert!(sums
            .lines()
            .any(|line| line.ends_with(&format!("  {member}"))));
    }

    for name in ["LICENSE", "THIRD_PARTY_NOTICES.md"] {
        assert_eq!(
            fs::read(tree.join(name)).unwrap(),
            fs::read(Path::new(ROOT).join(name)).unwrap()
        );
        assert!(sums
            .lines()
            .any(|line| line.ends_with(&format!("  {name}"))));
    }

    let common = Path::new(ROOT).join("scripts/packaging-common.sh");
    let check = r#"source "$1"; sha256_check_file "$2" && sha256_check_file "$3""#;
    run(Command::new("bash")
        .args(["-c", check, "check"])
        .arg(&common)
        .arg(dist.join("SHA256SUMS"))
        .arg(tree.join("SHA256SUMS")));
    fs::write(tree.join("bin/hboard-runner"), b"modified").unwrap();
    let result = Command::new("bash")
        .args(["-c", check, "check"])
        .arg(common)
        .arg(dist.join("SHA256SUMS"))
        .arg(tree.join("SHA256SUMS"))
        .output()
        .unwrap();
    assert!(
        !result.status.success(),
        "modified runner passed verification"
    );
}
