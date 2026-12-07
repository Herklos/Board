use std::path::Path;

pub(super) async fn run(path: &Path) -> Result<(), String> {
    if std::env::var_os("HBOARD_TOKEN").is_some() {
        return Err("E-MCP-001: HBOARD_TOKEN must not be set with --env-file".into());
    }
    let text = read_private(path)?;
    let assignments = hboard::first_run::parse_env_assignments(&text)
        .map_err(|_details| "E-MCP-005: invalid env file assignment")?;
    let (mut token, mut url, mut project) = (None, None, None);
    for (key, value) in assignments {
        match key.as_str() {
            "HBOARD_TOKEN" => token = Some(value),
            "HBOARD_URL" => url = Some(value),
            "HBOARD_PROJECT" => project = Some(value),
            _ => return Err("E-MCP-006: unsupported env file key".into()),
        }
    }
    let token = token
        .filter(|value| !value.is_empty())
        .ok_or("E-MCP-007: env file requires a nonempty HBOARD_TOKEN")?;
    let cfg = hboard::up::load_probe_config(&hboard::up::home_dir())?;
    let url = url
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| hboard::up::configured_url(&cfg));
    hboard_mcp::run_shim_with_credentials(&token, Some(&url), project.as_deref()).await;
    Ok(())
}

#[cfg(unix)]
fn read_private(path: &Path) -> Result<String, &'static str> {
    use hboard::first_run::private_mode_bits;
    use rustix::fs::{open, openat, statat, AtFlags, FileType, Mode, OFlags};
    use std::fs::File;
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;

    const FILE: &str = "E-MCP-003: env file must be a regular non-symlink file owned by the current user with mode 0600";
    const PARENT: &str =
        "E-MCP-004: env file parent must be a directory owned by the current user with mode 0700";

    if !path.is_absolute() {
        return Err("E-MCP-002: env file path must be absolute");
    }
    let name = path.file_name().ok_or(FILE)?;
    // Path::file_name normalizes trailing slashes and `/.`; neither denotes a file.
    if path
        .as_os_str()
        .as_encoded_bytes()
        .rsplit(|byte| *byte == b'/')
        .next()
        != Some(name.as_encoded_bytes())
    {
        return Err(FILE);
    }
    let parent = path.parent().ok_or(PARENT)?;
    let uid = rustix::process::geteuid().as_raw();
    let dir = open(
        parent,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(|_err| PARENT)?;
    let meta = dir.metadata().map_err(|_err| PARENT)?;
    if meta.uid() != uid || private_mode_bits(&meta) != 0o700 {
        return Err(PARENT);
    }
    // lstat relative to the checked directory; NOFOLLOW and descriptor checks
    // keep the same rules in force even if the entry changes before open.
    let stat = statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|_err| FILE)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile
        || stat.st_uid != uid
        || stat.st_mode & 0o7777 != 0o600
    {
        return Err(FILE);
    }
    let mut file = openat(
        &dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(|_err| FILE)?;
    let meta = file.metadata().map_err(|_err| FILE)?;
    if !meta.is_file() || meta.uid() != uid || private_mode_bits(&meta) != 0o600 {
        return Err(FILE);
    }
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|_err| "E-MCP-005: invalid env file assignment")?;
    Ok(text)
}

#[cfg(not(unix))]
fn read_private(_path: &Path) -> Result<String, &'static str> {
    Err("E-MCP-008: env file ownership and permissions cannot be verified on this platform")
}
