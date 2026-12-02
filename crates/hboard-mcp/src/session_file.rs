//! Maps a harness process to the `HBoard` session its shim joined.
//!
//! The file holds a session id and nothing else. It is mode 0600 under
//! `~/.hboard/run/by-ppid/<parent-pid>`. A token never goes in the file.

use std::path::{Path, PathBuf};

/// Directory name under the daemon home.
const DIR: &str = ".hboard/run/by-ppid";

/// True when `id` can be stored. Rejects empty, long, and non-token text.
#[must_use]
pub fn session_id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn path_for(home: &Path, ppid: u32) -> PathBuf {
    home.join(DIR).join(ppid.to_string())
}

/// Parent process id, when this platform has one.
#[must_use]
pub fn parent_pid() -> Option<u32> {
    #[cfg(unix)]
    {
        Some(std::os::unix::process::parent_id())
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Record `session_id` for this process's parent. A second distinct id for
/// the same parent clears the file so the hook allows the stop.
///
/// # Errors
///
/// Returns an I/O error when the directory or file cannot be written.
pub fn write_joined_session(home: &Path, session_id: &str) -> std::io::Result<()> {
    if !session_id_ok(session_id) {
        return Ok(());
    }
    let Some(ppid) = parent_pid() else {
        return Ok(());
    };
    let dir = home.join(DIR);
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let path = path_for(home, ppid);
    if let Some(existing) = read_file(&path) {
        if existing != session_id {
            return write_private(&path, "");
        }
    }
    write_private(&path, session_id)
}

/// Session id recorded for this process's parent. None when the file is
/// missing, empty, ambiguous, or not a session id.
#[must_use]
pub fn read_joined_session(home: &Path) -> Option<String> {
    let ppid = parent_pid()?;
    let id = read_file(&path_for(home, ppid))?;
    if session_id_ok(&id) {
        Some(id)
    } else {
        None
    }
}

fn read_file(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let id = text.trim();
    if id.is_empty() {
        None
    } else {
        Some(id.to_string())
    }
}

fn write_private(path: &Path, body: &str) -> std::io::Result<()> {
    std::fs::write(path, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}
