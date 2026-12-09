//! Checks shared by offline validation and daemon startup. No files are created.

use hboard_core::config::daemon::{DaemonConfig, ProjectConfig};
use std::io;
use std::path::Path;

/// `from_daemon_dir` says the caller opens a relative `db_path` the way the daemon will, from the
/// same working directory. `hboard validate` can run anywhere, so it passes `false` and skips the
/// relative database paths rather than judge an unrelated file of the same name.
pub(super) fn check(
    cfg: &DaemonConfig,
    projects: &[ProjectConfig],
    from_daemon_dir: bool,
) -> Result<(), String> {
    hboard_core::config::validator::validate_daemon(cfg)?;
    hboard::api::server::check_listen(&cfg.listen, cfg.listen_all_interfaces)?;
    for project in projects {
        let error = |key: &str, path: &str, error: io::Error| {
            format!(
                "E-CFG-081: project {:?}, {key} {path:?}: {error}",
                project.name
            )
        };
        let repo = Path::new(&project.repo_path);
        check_directory(repo, false).map_err(|e| error("repo_path", &project.repo_path, e))?;
        let database = Path::new(&project.db_path);
        // Whether the path names a file does not depend on the directory it is opened from.
        if let Some(reason) = database_shape_problem(&project.db_path) {
            return Err(error("db_path", &project.db_path, io::Error::other(reason)));
        }
        if from_daemon_dir || database.is_absolute() {
            check_database(database).map_err(|e| error("db_path", &project.db_path, e))?;
        }
    }
    Ok(())
}

/// A `db_path` that cannot name a database file from any directory: empty, a NUL, a trailing
/// separator or a last component of `.` or `..`.
fn database_shape_problem(raw: &str) -> Option<&'static str> {
    let last = raw
        .rsplit(['/', std::path::MAIN_SEPARATOR])
        .next()
        .unwrap_or("");
    if raw.contains('\0') || matches!(last, "" | "." | "..") {
        Some("expected a database file path")
    } else {
        None
    }
}

fn check_directory(path: &Path, write: bool) -> io::Result<()> {
    if !path.metadata()?.is_dir() {
        return Err(io::Error::other("expected a directory"));
    }
    check_access(path, true, write)
}

fn check_database(path: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|_| path.file_name().is_some())
        .ok_or_else(|| io::Error::other("expected a database file path"))?;
    match path.metadata() {
        Ok(metadata) if metadata.is_file() => check_access(path, false, true)?,
        Ok(_) => return Err(io::Error::other("expected a regular database file")),
        Err(error) if missing(path, &error) => (),
        Err(error) => return Err(error),
    }
    // Startup creates missing database directories. Check the first directory
    // it must write to (including the working directory for a relative filename).
    for ancestor in parent.ancestors() {
        let directory = if ancestor.as_os_str().is_empty() {
            Path::new(".")
        } else {
            ancestor
        };
        match check_directory(directory, true) {
            Err(error) if missing(directory, &error) => (),
            result => return result,
        }
    }
    Err(io::Error::other(
        "database has no accessible parent directory",
    ))
}

fn missing(path: &Path, error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
        && path
            .symlink_metadata()
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
}

#[cfg(unix)]
fn check_access(path: &Path, directory: bool, write: bool) -> io::Result<()> {
    use rustix::fs::{accessat, Access, AtFlags, CWD};
    let mut access = Access::READ_OK;
    if directory {
        access |= Access::EXEC_OK;
    }
    if write {
        access |= Access::WRITE_OK;
    }
    accessat(CWD, path, access, AtFlags::EACCESS).map_err(Into::into)
}

#[cfg(not(unix))]
fn check_access(path: &Path, directory: bool, write: bool) -> io::Result<()> {
    if directory {
        std::fs::read_dir(path)?;
        if write && path.metadata()?.permissions().readonly() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "read-only directory",
            ));
        }
    } else {
        std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            .open(path)?;
    }
    Ok(())
}
