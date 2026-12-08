//! N5 landing proof. Before a `landed` result is recorded, the daemon runs
//! read-only git plumbing on the project repository itself. The arguments are
//! passed as an argv list (never through a shell), every call has a 10 second
//! limit, and every SHA is checked against `^[0-9a-f]{40,64}$` before use.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::machine::ToolError;

/// Time limit for one git call.
pub const GIT_TIMEOUT: Duration = Duration::from_secs(10);

/// The repository and trunk branch a landing is checked against.
#[derive(Debug, Clone)]
pub struct LandingRepo {
    /// Git working tree of the project (`repo_path` in the daemon config).
    pub path: PathBuf,
    /// Trunk branch name (`trunk` in the daemon config).
    pub trunk: String,
}

/// True when `s` is 40 to 64 lowercase hexadecimal digits.
#[must_use]
pub fn is_full_sha(s: &str) -> bool {
    (40..=64).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

enum GitError {
    Spawn,
    Timeout,
    Status(Option<i32>),
}

fn git(repo: &Path, args: &[&str]) -> Result<String, GitError> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo)
        .arg("--no-replace-objects")
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_NAMESPACE")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_err| GitError::Spawn)?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = String::new();
                if let Some(mut stdout) = child.stdout.take() {
                    use std::io::Read;
                    stdout
                        .read_to_string(&mut out)
                        .map_err(|_err| GitError::Spawn)?;
                }
                return if status.success() {
                    Ok(out)
                } else {
                    Err(GitError::Status(status.code()))
                };
            }
            Ok(None) => {
                if started.elapsed() >= GIT_TIMEOUT {
                    // The child is ours; a failed kill still leaves it to be reaped below.
                    let _killed = child.kill();
                    let _reaped = child.wait();
                    return Err(GitError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return Err(GitError::Spawn),
        }
    }
}

fn refuse(code: &str, rule: &str, next: &str) -> ToolError {
    ToolError {
        code: code.to_string(),
        rule: rule.to_string(),
        next: next.to_string(),
        key: None,
    }
}

fn git_timeout() -> ToolError {
    refuse(
        "git_timeout",
        "git did not answer within 10 seconds.",
        "Retry the landing.",
    )
}

/// Check that `trunk_sha` is reachable from the trunk branch and that its tree
/// is exactly `tree_sha`. Both SHAs must already pass [`is_full_sha`].
///
/// # Errors
///
/// Returns a refusal with code `unreachable_sha`, `tree_mismatch`, `git_timeout`
/// or `git_failed`.
pub fn verify_landed_tree(
    repo: &LandingRepo,
    trunk_sha: &str,
    tree_sha: &str,
) -> Result<(), ToolError> {
    let format = match git(&repo.path, &["rev-parse", "--show-object-format"]) {
        Ok(format) => format,
        Err(GitError::Timeout) => return Err(git_timeout()),
        Err(_) => {
            return Err(refuse(
                "git_failed",
                "git could not read the repository's object format.",
                "Check the repository and retry.",
            ))
        }
    };
    let full_length = match format.trim() {
        "sha1" => 40,
        "sha256" => 64,
        _ => {
            return Err(refuse(
                "git_failed",
                "Unknown Git object format.",
                "Check the repository.",
            ))
        }
    };
    if trunk_sha.len() != full_length || tree_sha.len() != full_length {
        return Err(refuse(
            "bad_sha",
            "The proof must use full object IDs for this repository.",
            "Pass the full commit and tree IDs.",
        ));
    }
    let trunk_ref = format!("refs/heads/{}", repo.trunk);
    match git(
        &repo.path,
        &["merge-base", "--is-ancestor", trunk_sha, &trunk_ref],
    ) {
        Ok(_) => {}
        // Exit 1: not an ancestor. Exit 128: the commit or the branch does not exist.
        Err(GitError::Status(Some(1 | 128))) => {
            return Err(refuse(
                "unreachable_sha",
                "The trunk_sha is not reachable from the trunk branch.",
                "Land a commit that is on the trunk branch.",
            ));
        }
        Err(GitError::Timeout) => {
            return Err(git_timeout());
        }
        Err(_) => {
            return Err(refuse(
                "git_failed",
                "git could not check the reachability of trunk_sha.",
                "Check the repository and retry.",
            ));
        }
    }
    match git(&repo.path, &["cat-file", "-t", trunk_sha]) {
        Ok(kind) if kind.trim() == "commit" => {}
        Ok(_) => {
            return Err(refuse(
                "bad_sha",
                "trunk_sha does not name a commit.",
                "Pass the landed commit ID.",
            ))
        }
        Err(GitError::Timeout) => return Err(git_timeout()),
        Err(_) => {
            return Err(refuse(
                "git_failed",
                "git could not read the landed object type.",
                "Check the repository and retry.",
            ))
        }
    }
    let tree_arg = format!("{trunk_sha}^{{tree}}");
    match git(&repo.path, &["rev-parse", "--verify", "--quiet", &tree_arg]) {
        Ok(out) if out.trim() == tree_sha => Ok(()),
        Ok(_) => Err(refuse(
            "tree_mismatch",
            "The tree of trunk_sha is not the tree_sha the landing reported.",
            "Report the tree of the commit that actually landed.",
        )),
        Err(GitError::Timeout) => Err(git_timeout()),
        Err(_) => Err(refuse(
            "git_failed",
            "git could not read the tree of trunk_sha.",
            "Check the repository and retry.",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::is_full_sha;

    #[test]
    fn sha_shape_is_forty_to_sixty_four_lowercase_hex() {
        assert!(is_full_sha(&"a".repeat(40)));
        assert!(is_full_sha(&"0f".repeat(32)));
        assert!(!is_full_sha(&"a".repeat(39)));
        assert!(!is_full_sha(&"a".repeat(65)));
        assert!(!is_full_sha(&"A".repeat(40)));
        assert!(!is_full_sha("HEAD"));
        assert!(!is_full_sha(&format!("{}g", "a".repeat(39))));
    }
}
