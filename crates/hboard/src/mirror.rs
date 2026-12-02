//! SQLite backup mirror (PL-14, PL-15).
//!
//! A set is a `VACUUM INTO` snapshot, an NDJSON tail in the `hboard export`
//! format, and a manifest. `dir` targets receive a copy. `command` targets
//! receive the set directory in `HBOARD_BACKUP_DIR` and an argument vector
//! with no shell. One target's failure is recorded and does not cancel the
//! others. The UI secret is never copied.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use hboard_core::config::daemon::{BackupConfig, BackupTarget};
use hboard_core::engine::clock::format_epoch;
use hboard_core::engine::machine::cron_next;
use hboard_sqlite::{inspect_database, restore, SqliteStore, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::export::export_project;

const LOCAL_TARGET: &str = "local";

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// One project database the mirror snapshots.
#[derive(Debug, Clone)]
pub struct ProjectDb {
    /// Project name in daemon.yaml.
    pub name: String,
    /// Path of that project's board database.
    pub db_path: String,
}

/// Inputs for one mirror pass. `now` is the daemon clock, in Unix seconds.
#[derive(Debug, Clone, Copy)]
pub struct MirrorRequest<'a> {
    /// Daemon data directory (`~/.hboard`).
    pub data_dir: &'a Path,
    /// Home directory used to expand `~/` in the token-store path.
    pub home: &'a Path,
    /// Projects to snapshot.
    pub projects: &'a [ProjectDb],
    /// Backup block from daemon.yaml.
    pub backup: &'a BackupConfig,
    /// Configured token-store path. Copied only when `include` opts in.
    pub token_store: &'a str,
    /// Injected Unix time.
    pub now: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct MirrorState {
    #[serde(default)]
    targets: BTreeMap<String, TargetRecord>,
    #[serde(default)]
    deliveries: Vec<Delivery>,
    #[serde(default)]
    next_snapshot: Option<i64>,
    #[serde(default)]
    last_tail: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct TargetRecord {
    #[serde(default)]
    success: Option<i64>,
    #[serde(default)]
    failure: Option<i64>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Delivery {
    id: String,
    project: String,
    target: String,
    created_at: i64,
    verified: bool,
    bytes: u64,
    dir: String,
    last_event_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SetManifest {
    project: String,
    schema_version: i64,
    binary_version: String,
    last_event_id: i64,
    files: BTreeMap<String, String>,
    row_counts: BTreeMap<String, i64>,
}

struct Stamp<'a> {
    key: &'a str,
    created_at: i64,
    verified: bool,
}

/// Snapshot every project and deliver the sets.
///
/// # Errors
///
/// Returns an error when a snapshot cannot be written. A target that fails
/// is recorded on the mirror state and does not fail this function.
pub fn run_mirror(req: &MirrorRequest<'_>) -> Result<(), String> {
    let mut state = load_state(req.data_dir)?;
    let mut snapshot_error = None;
    for project in req.projects {
        if let Err(error) = snapshot_project(req, project, &mut state) {
            snapshot_error = Some(error);
        }
    }
    apply_retention(req, &mut state);
    save_state(req.data_dir, &state)?;
    match snapshot_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Sweeper entry. The first pass with a schedule only records the next fire.
///
/// # Errors
///
/// Returns an error when the state file cannot be read or written, or when a
/// scheduled snapshot cannot be written.
pub fn on_sweep(req: &MirrorRequest<'_>) -> Result<(), String> {
    let Some(expr) = req.backup.schedule.as_deref() else {
        return Ok(());
    };
    let mut state = load_state(req.data_dir)?;
    if state.next_snapshot.is_none() {
        state.next_snapshot = cron_next(expr, req.now);
        save_state(req.data_dir, &state)?;
        return Ok(());
    }
    let due = state.next_snapshot.is_some_and(|next| req.now >= next);
    if due {
        run_mirror(req)?;
        let mut state = load_state(req.data_dir)?;
        state.next_snapshot = cron_next(expr, req.now);
        state.last_tail = Some(req.now);
        save_state(req.data_dir, &state)?;
        return Ok(());
    }
    if req.backup.tail_every_minutes > 0 {
        let interval = req.backup.tail_every_minutes.saturating_mul(60);
        let tail_due = state
            .last_tail
            .is_none_or(|last| req.now >= last.saturating_add(interval));
        if tail_due {
            refresh_tails(req, &mut state)?;
            state.last_tail = Some(req.now);
            save_state(req.data_dir, &state)?;
        }
    }
    Ok(())
}

/// Check the newest set in a temporary directory and mark it verified.
///
/// # Errors
///
/// Returns `backup_hash_mismatch` when a manifest hash does not match, and
/// an integrity or schema error when the restored copy fails those checks.
pub fn verify_mirror(data_dir: &Path) -> Result<(), String> {
    let mut state = load_state(data_dir)?;
    let index = newest_index(&state.deliveries).ok_or_else(|| "no backup set".to_string())?;
    let dir = state
        .deliveries
        .get(index)
        .map(|delivery| delivery.dir.clone())
        .ok_or_else(|| "no backup set".to_string())?;
    verify_set(Path::new(&dir))?;
    let id = state
        .deliveries
        .get(index)
        .map(|delivery| delivery.id.clone())
        .ok_or_else(|| "no backup set".to_string())?;
    for delivery in &mut state.deliveries {
        if delivery.id == id {
            delivery.verified = true;
        }
    }
    save_state(data_dir, &state)
}

/// Restore one project's newest set from a named target.
///
/// # Errors
///
/// Returns the same errors as [`hboard_sqlite::restore`], plus
/// `backup_hash_mismatch` when the set does not match its manifest.
pub fn restore_from_mirror(
    data_dir: &Path,
    project: &str,
    target: &str,
    db_path: &Path,
    force: bool,
) -> Result<(), String> {
    let state = load_state(data_dir)?;
    let delivery = state
        .deliveries
        .iter()
        .filter(|item| item.project == project && item.target == target)
        .max_by_key(|item| (item.created_at, item.id.as_str()))
        .ok_or_else(|| format!("no backup set for target {target}"))?;
    verify_hashes(Path::new(&delivery.dir))?;
    let snapshot = Path::new(&delivery.dir).join("snapshot.db");
    let temp = temp_dir("restore")?;
    let copy = temp.join("snapshot.db");
    copy_private(&snapshot, &copy)?;
    let result = restore(db_path, &copy, force);
    drop(temp);
    result
}

/// Owner-facing status. Prints a `dir` path and never prints command argv.
#[must_use]
pub fn status_text(data_dir: &Path, backup: &BackupConfig, now: i64) -> String {
    let state = load_state(data_dir).unwrap_or_default();
    let mut lines = Vec::new();
    if backup.targets.is_empty() {
        lines.push("no backup targets".to_string());
    }
    for target in &backup.targets {
        lines.push(target_status_line(target, &state, now));
    }
    match newest_delivery(&state.deliveries) {
        Some(delivery) => {
            let age = now.saturating_sub(delivery.created_at);
            lines.push(format!("newest set age {age}s bytes {}", delivery.bytes));
        }
        None => lines.push("newest set none".to_string()),
    }
    lines.join("\n")
}

/// Read-only backup block for `GET /v1/settings`.
///
/// Names and types only. Paths, command arguments, and error text stay out.
#[must_use]
pub fn backup_settings(data_dir: &Path, backup: &BackupConfig, now: i64) -> Value {
    let state = load_state(data_dir).unwrap_or_default();
    settings_value(backup, &state, now)
}

/// Warnings for `hboard doctor`. Empty when nothing is scheduled.
#[must_use]
pub fn mirror_warnings(data_dir: &Path, backup: &BackupConfig, now: i64) -> Vec<(String, String)> {
    let Some(schedule) = backup.schedule.as_deref() else {
        return Vec::new();
    };
    if backup.targets.is_empty() {
        return Vec::new();
    }
    let state = load_state(data_dir).unwrap_or_default();
    let verified = state
        .deliveries
        .iter()
        .filter(|delivery| delivery.verified)
        .max_by_key(|delivery| (delivery.created_at, delivery.id.as_str()));
    match verified {
        None => vec![(
            "no verified backup set".to_string(),
            "run hboard mirror verify after a snapshot".to_string(),
        )],
        Some(delivery) if mirror_is_stale(delivery.created_at, schedule, now) => vec![(
            "newest verified backup set is older than twice the snapshot schedule".to_string(),
            "run hboard mirror run and hboard mirror verify".to_string(),
        )],
        Some(_) => Vec::new(),
    }
}

/// Whether `created_at` is older than twice the schedule's interval.
#[must_use]
pub fn mirror_is_stale(created_at: i64, schedule: &str, now: i64) -> bool {
    let Some(interval) = schedule_interval(schedule, created_at) else {
        return false;
    };
    now.saturating_sub(created_at) > interval.saturating_mul(2)
}

fn schedule_interval(expr: &str, from: i64) -> Option<i64> {
    let next = cron_next(expr, from)?;
    let after = cron_next(expr, next)?;
    Some(after.saturating_sub(next))
}

fn target_status_line(target: &BackupTarget, state: &MirrorState, now: i64) -> String {
    let record = state.targets.get(&target.name);
    let success = record.and_then(|item| item.success);
    let failure = record.and_then(|item| item.failure);
    let newest = state
        .deliveries
        .iter()
        .filter(|delivery| delivery.target == target.name)
        .max_by_key(|delivery| (delivery.created_at, delivery.id.as_str()));
    let mut line = format!(
        "target {} type {} last_success {} last_failure {}",
        target.name,
        target.type_name,
        epoch_or_none(success),
        epoch_or_none(failure)
    );
    if target.type_name == "dir" {
        if let Some(path) = &target.path {
            let _ = write!(line, " path {path}");
        }
    }
    if let Some(delivery) = newest {
        let age = now.saturating_sub(delivery.created_at);
        let _ = write!(line, " newest_age {age}s newest_bytes {}", delivery.bytes);
    }
    if let Some(error) = record.and_then(|item| item.error.as_deref()) {
        let _ = write!(line, " last_error {error}");
    }
    line
}

fn epoch_or_none(value: Option<i64>) -> String {
    value.map_or_else(|| "none".to_string(), |epoch| epoch.to_string())
}

fn settings_value(backup: &BackupConfig, state: &MirrorState, now: i64) -> Value {
    let targets: Vec<Value> = backup
        .targets
        .iter()
        .map(|target| {
            let record = state.targets.get(&target.name);
            json!({
                "name": target.name,
                "type": target.type_name,
                "last_success": record.and_then(|item| item.success),
                "last_failure": record.and_then(|item| item.failure),
            })
        })
        .collect();
    let newest = newest_delivery(&state.deliveries);
    json!({
        "targets": targets,
        "newest_set_age_seconds": newest.map(|delivery| now.saturating_sub(delivery.created_at)),
        "newest_set_bytes": newest.map(|delivery| delivery.bytes),
    })
}

fn newest_delivery(deliveries: &[Delivery]) -> Option<&Delivery> {
    deliveries
        .iter()
        .max_by_key(|delivery| (delivery.created_at, delivery.id.as_str()))
}

fn newest_index(deliveries: &[Delivery]) -> Option<usize> {
    deliveries
        .iter()
        .enumerate()
        .max_by_key(|(_, delivery)| (delivery.created_at, delivery.id.as_str()))
        .map(|(index, _)| index)
}

fn snapshot_project(
    req: &MirrorRequest<'_>,
    project: &ProjectDb,
    state: &mut MirrorState,
) -> Result<(), String> {
    let store = SqliteStore::open(&project.db_path).map_err(|error| error.to_string())?;
    let set_id = fresh_set_id(req.data_dir, &project.name, req.now)?;
    let set_dir = req.data_dir.join("mirror").join("sets").join(&set_id);
    ensure_dir(set_dir.parent().unwrap_or(&set_dir))?;
    ensure_dir(&set_dir)?;
    let snapshot = set_dir.join("snapshot.db");
    store.backup(&snapshot).map_err(|error| error.to_string())?;
    let inspection = inspect_copy(&snapshot)?;
    export_project(
        &store,
        &project.name,
        &set_dir.join("tail"),
        Some(inspection.last_event_id),
        &format_epoch(req.now),
        SCHEMA_VERSION,
    )?;
    set_tree_modes(&set_dir.join("tail"))?;
    copy_optional(req, &set_dir)?;
    let manifest = SetManifest {
        project: project.name.clone(),
        schema_version: inspection.schema_version,
        binary_version: env!("CARGO_PKG_VERSION").to_string(),
        last_event_id: inspection.last_event_id,
        files: hash_tree(&set_dir, true)?,
        row_counts: inspection.counts,
    };
    write_manifest(&set_dir.join("manifest.json"), &manifest)?;
    let bytes = dir_bytes(&set_dir)?;
    state.deliveries.push(Delivery {
        id: set_id.clone(),
        project: project.name.clone(),
        target: LOCAL_TARGET.to_string(),
        created_at: req.now,
        verified: false,
        bytes,
        dir: set_dir.display().to_string(),
        last_event_id: inspection.last_event_id,
    });
    deliver_targets(
        req,
        &project.name,
        &set_id,
        &set_dir,
        inspection.last_event_id,
        bytes,
        state,
    );
    Ok(())
}

fn deliver_targets(
    req: &MirrorRequest<'_>,
    project: &str,
    set_id: &str,
    set_dir: &Path,
    last_event_id: i64,
    bytes: u64,
    state: &mut MirrorState,
) {
    for target in &req.backup.targets {
        let outcome = match target.type_name.as_str() {
            "dir" => deliver_dir(target, set_id, set_dir),
            "command" => deliver_command(target, set_dir).map(|()| set_dir.to_path_buf()),
            _ => Err(format!("unknown target type {}", target.type_name)),
        };
        match outcome {
            Ok(dir) => {
                let record = state.targets.entry(target.name.clone()).or_default();
                record.success = Some(req.now);
                record.error = None;
                state.deliveries.push(Delivery {
                    id: set_id.to_string(),
                    project: project.to_string(),
                    target: target.name.clone(),
                    created_at: req.now,
                    verified: false,
                    bytes,
                    dir: dir.display().to_string(),
                    last_event_id,
                });
            }
            Err(error) => {
                let record = state.targets.entry(target.name.clone()).or_default();
                record.failure = Some(req.now);
                record.error = Some(error);
            }
        }
    }
}

fn deliver_dir(target: &BackupTarget, set_id: &str, set_dir: &Path) -> Result<PathBuf, String> {
    let Some(path) = target.path.as_deref() else {
        return Err("dir target needs a path".to_string());
    };
    let dest = Path::new(path).join(set_id);
    copy_tree(set_dir, &dest)?;
    Ok(dest)
}

fn deliver_command(target: &BackupTarget, set_dir: &Path) -> Result<(), String> {
    let Some(program) = target.argv.first() else {
        return Err("command target needs argv".to_string());
    };
    if program.is_empty() {
        return Err("command target needs argv".to_string());
    }
    let mut command = std::process::Command::new(program);
    if let Some(args) = target.argv.get(1..) {
        command.args(args);
    }
    command.env_clear();
    command.env("HBOARD_BACKUP_DIR", set_dir);
    if let Some(path) = std::env::var_os("PATH") {
        command.env("PATH", path);
    }
    let status = command
        .status()
        .map_err(|error| format!("command failed to start: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("command exited {status}"))
    }
}

fn copy_optional(req: &MirrorRequest<'_>, set_dir: &Path) -> Result<(), String> {
    if req.backup.includes("devices") {
        let devices = req.data_dir.join("devices.db");
        if devices.exists() && !is_ui_secret(&devices) {
            copy_private(&devices, &set_dir.join("devices.db"))?;
        }
    }
    if req.backup.includes("tokens") || req.backup.includes("token_store") {
        let tokens = expand_home(req.token_store, req.home);
        if tokens.exists() && !is_ui_secret(&tokens) {
            copy_private(&tokens, &set_dir.join("tokens.db"))?;
        }
    }
    Ok(())
}

fn is_ui_secret(path: &Path) -> bool {
    path.file_name().and_then(|name| name.to_str()) == Some("ui-secret")
}

fn expand_home(path: &str, home: &Path) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        home.join(rest)
    } else if path == "~" {
        home.to_path_buf()
    } else {
        PathBuf::from(path)
    }
}

fn fresh_set_id(data_dir: &Path, project: &str, now: i64) -> Result<String, String> {
    let safe: String = project
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    for seq in 0..100_u32 {
        let id = format!("{safe}-{now:020}-{seq:02}");
        let dir = data_dir.join("mirror").join("sets").join(&id);
        if !dir.exists() {
            return Ok(id);
        }
    }
    Err(format!("could not allocate a set id for {project}"))
}

fn refresh_tails(req: &MirrorRequest<'_>, state: &mut MirrorState) -> Result<(), String> {
    let locals: Vec<Delivery> = state
        .deliveries
        .iter()
        .filter(|delivery| delivery.target == LOCAL_TARGET)
        .cloned()
        .collect();
    let mut newest_by_project: BTreeMap<String, Delivery> = BTreeMap::new();
    for delivery in locals {
        let replace = newest_by_project
            .get(&delivery.project)
            .is_none_or(|current| delivery.created_at >= current.created_at);
        if replace {
            newest_by_project.insert(delivery.project.clone(), delivery);
        }
    }
    for (project_name, delivery) in newest_by_project {
        let Some(project) = req.projects.iter().find(|item| item.name == project_name) else {
            continue;
        };
        rewrite_tail(req, project, &delivery)?;
        let set_dir = PathBuf::from(&delivery.dir);
        let bytes = dir_bytes(&set_dir)?;
        for stored in &mut state.deliveries {
            if stored.id == delivery.id && stored.dir == delivery.dir {
                stored.bytes = bytes;
            }
        }
        sync_dir_copies(&delivery.id, &set_dir, state)?;
    }
    Ok(())
}

fn rewrite_tail(
    req: &MirrorRequest<'_>,
    project: &ProjectDb,
    delivery: &Delivery,
) -> Result<(), String> {
    let store = SqliteStore::open(&project.db_path).map_err(|error| error.to_string())?;
    let set_dir = Path::new(&delivery.dir);
    let tail = set_dir.join("tail");
    if tail.exists() {
        std::fs::remove_dir_all(&tail).map_err(|error| error.to_string())?;
    }
    export_project(
        &store,
        &project.name,
        &tail,
        Some(delivery.last_event_id),
        &format_epoch(req.now),
        SCHEMA_VERSION,
    )?;
    set_tree_modes(&tail)?;
    let mut manifest = read_manifest(&set_dir.join("manifest.json"))?;
    manifest.files.retain(|path, _| !path.starts_with("tail/"));
    let tail_hashes = hash_tree(&tail, false)?;
    for (path, digest) in tail_hashes {
        manifest.files.insert(format!("tail/{path}"), digest);
    }
    write_manifest(&set_dir.join("manifest.json"), &manifest)
}

fn sync_dir_copies(set_id: &str, set_dir: &Path, state: &mut MirrorState) -> Result<(), String> {
    let copies: Vec<(String, PathBuf)> = state
        .deliveries
        .iter()
        .filter(|delivery| delivery.id == set_id && delivery.target != LOCAL_TARGET)
        .filter(|delivery| Path::new(&delivery.dir) != set_dir)
        .map(|delivery| (delivery.target.clone(), PathBuf::from(&delivery.dir)))
        .collect();
    for (target_name, dir) in copies {
        let tail = dir.join("tail");
        if tail.exists() {
            std::fs::remove_dir_all(&tail).map_err(|error| error.to_string())?;
        }
        copy_tree(&set_dir.join("tail"), &tail)?;
        let manifest = read_manifest(&set_dir.join("manifest.json"))?;
        write_manifest(&dir.join("manifest.json"), &manifest)?;
        let bytes = dir_bytes(&dir)?;
        if let Some(stored) = state
            .deliveries
            .iter_mut()
            .find(|delivery| delivery.id == set_id && delivery.target == target_name)
        {
            stored.bytes = bytes;
        }
    }
    Ok(())
}

fn verify_set(dir: &Path) -> Result<(), String> {
    verify_hashes(dir)?;
    let manifest = read_manifest(&dir.join("manifest.json"))?;
    let temp = temp_dir("verify")?;
    let snapshot = dir.join("snapshot.db");
    let copy = temp.join("snapshot.db");
    copy_private(&snapshot, &copy)?;
    let restored = temp.join("board.db");
    restore(&restored, &copy, true)?;
    let inspection = inspect_database(&restored)?;
    if inspection.integrity != "ok" {
        return Err(format!("backup integrity {}", inspection.integrity));
    }
    if inspection.schema_version > SCHEMA_VERSION {
        return Err(format!(
            "backup schema version {} is newer than this binary ({SCHEMA_VERSION})",
            inspection.schema_version
        ));
    }
    for (table, expected) in &manifest.row_counts {
        let got = inspection
            .counts
            .get(table)
            .copied()
            .ok_or_else(|| format!("backup count missing {table}"))?;
        if got != *expected {
            return Err(format!("backup count {table} {got} != {expected}"));
        }
    }
    drop(temp);
    Ok(())
}

fn verify_hashes(dir: &Path) -> Result<(), String> {
    let manifest = read_manifest(&dir.join("manifest.json"))?;
    for (rel, expected) in &manifest.files {
        if rel.starts_with('/') || rel.split('/').any(|part| part == "..") {
            return Err(format!("backup_hash_mismatch: unsafe path {rel}"));
        }
        let path = dir.join(rel);
        let digest = sha256_file(&path).map_err(|_error| format!("backup_hash_mismatch: {rel}"))?;
        if &digest != expected {
            return Err(format!("backup_hash_mismatch: {rel}"));
        }
    }
    Ok(())
}

fn inspect_copy(snapshot: &Path) -> Result<hboard_sqlite::DbInspection, String> {
    let temp = temp_dir("inspect")?;
    let copy = temp.join("snapshot.db");
    copy_private(snapshot, &copy)?;
    let inspection = inspect_database(&copy)?;
    drop(temp);
    Ok(inspection)
}

fn apply_retention(req: &MirrorRequest<'_>, state: &mut MirrorState) {
    let mut groups: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for delivery in &state.deliveries {
        groups
            .entry((delivery.target.clone(), delivery.project.clone()))
            .or_default()
            .push(delivery_key(delivery));
    }
    let mut drop_keys = BTreeSet::new();
    for keys in groups.values() {
        let owned: Vec<(String, i64, bool)> = keys
            .iter()
            .filter_map(|key| {
                state
                    .deliveries
                    .iter()
                    .find(|delivery| delivery_key(delivery) == *key)
                    .map(|delivery| (key.clone(), delivery.created_at, delivery.verified))
            })
            .collect();
        let view: Vec<Stamp<'_>> = owned
            .iter()
            .map(|(key, created, verified)| Stamp {
                key: key.as_str(),
                created_at: *created,
                verified: *verified,
            })
            .collect();
        let kept = kept_stamp_keys(&view, req.backup.keep.daily, req.backup.keep.weekly);
        for (key, _, _) in &owned {
            if !kept.contains(key.as_str()) {
                drop_keys.insert(key.clone());
            }
        }
    }
    let removed: Vec<Delivery> = state
        .deliveries
        .iter()
        .filter(|delivery| drop_keys.contains(&delivery_key(delivery)))
        .cloned()
        .collect();
    state
        .deliveries
        .retain(|delivery| !drop_keys.contains(&delivery_key(delivery)));
    for delivery in removed {
        if state.deliveries.iter().any(|kept| kept.dir == delivery.dir) {
            continue;
        }
        let dir = PathBuf::from(&delivery.dir);
        if safe_set_dir(req, &dir) {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

fn delivery_key(delivery: &Delivery) -> String {
    format!("{}\u{1f}{}", delivery.target, delivery.id)
}

fn kept_stamp_keys(stamps: &[Stamp<'_>], daily: u32, weekly: u32) -> BTreeSet<String> {
    let mut kept = BTreeSet::new();
    if let Some(newest) = stamps
        .iter()
        .max_by_key(|stamp| (stamp.created_at, stamp.key))
    {
        kept.insert(newest.key.to_string());
    }
    if let Some(newest) = stamps
        .iter()
        .filter(|stamp| stamp.verified)
        .max_by_key(|stamp| (stamp.created_at, stamp.key))
    {
        kept.insert(newest.key.to_string());
    }
    let mut ordered: Vec<&Stamp<'_>> = stamps.iter().collect();
    ordered.sort_by(|left, right| {
        right
            .created_at
            .cmp(&left.created_at)
            .then_with(|| right.key.cmp(left.key))
    });
    let mut days = BTreeSet::new();
    let mut day_count = 0_u32;
    for stamp in &ordered {
        let day = stamp.created_at.div_euclid(86_400);
        if days.insert(day) && day_count < daily {
            day_count = day_count.saturating_add(1);
            kept.insert(stamp.key.to_string());
        }
    }
    let mut weeks = BTreeSet::new();
    let mut week_count = 0_u32;
    for stamp in &ordered {
        let week = iso_week(stamp.created_at);
        if weeks.insert(week) && week_count < weekly {
            week_count = week_count.saturating_add(1);
            kept.insert(stamp.key.to_string());
        }
    }
    kept
}

fn safe_set_dir(req: &MirrorRequest<'_>, dir: &Path) -> bool {
    let sets = req.data_dir.join("mirror").join("sets");
    if dir.parent() == Some(sets.as_path()) {
        return true;
    }
    req.backup.targets.iter().any(|target| {
        target.type_name == "dir"
            && target
                .path
                .as_deref()
                .is_some_and(|path| dir.parent() == Some(Path::new(path)))
    })
}

fn state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("mirror").join("state.json")
}

fn load_state(data_dir: &Path) -> Result<MirrorState, String> {
    let path = state_path(data_dir);
    if !path.exists() {
        return Ok(MirrorState::default());
    }
    let text = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
    serde_json::from_str(&text).map_err(|error| error.to_string())
}

fn save_state(data_dir: &Path, state: &MirrorState) -> Result<(), String> {
    let path = state_path(data_dir);
    if let Some(parent) = path.parent() {
        ensure_dir(parent)?;
    }
    let text = serde_json::to_string_pretty(state).map_err(|error| error.to_string())?;
    std::fs::write(&path, text).map_err(|error| error.to_string())?;
    set_file_mode(&path)
}

fn write_manifest(path: &Path, manifest: &SetManifest) -> Result<(), String> {
    let text = serde_json::to_string_pretty(manifest).map_err(|error| error.to_string())?;
    std::fs::write(path, text).map_err(|error| error.to_string())?;
    set_file_mode(path)
}

fn read_manifest(path: &Path) -> Result<SetManifest, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    serde_json::from_str(&text).map_err(|error| error.to_string())
}

fn hash_tree(root: &Path, skip_manifest: bool) -> Result<BTreeMap<String, String>, String> {
    let mut files = Vec::new();
    walk_files(root, &mut files)?;
    let mut hashes = BTreeMap::new();
    for path in files {
        let Some(rel) = relative_path(root, &path) else {
            continue;
        };
        if skip_manifest && rel == "manifest.json" {
            continue;
        }
        hashes.insert(rel, sha256_file(&path)?);
    }
    Ok(hashes)
}

fn relative_path(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let mut out = String::new();
    for (index, component) in rel.components().enumerate() {
        let std::path::Component::Normal(part) = component else {
            return None;
        };
        if index > 0 {
            out.push('/');
        }
        out.push_str(&part.to_string_lossy());
    }
    Some(out)
}

fn walk_files(root: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if !root.exists() {
        return Ok(());
    }
    let entries = std::fs::read_dir(root).map_err(|error| error.to_string())?;
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|error| error.to_string())?;
        if file_type.is_dir() {
            walk_files(&path, out)?;
        } else if file_type.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn dir_bytes(root: &Path) -> Result<u64, String> {
    let mut files = Vec::new();
    walk_files(root, &mut files)?;
    let mut total = 0_u64;
    for path in files {
        let len = std::fs::metadata(&path)
            .map_err(|error| error.to_string())?
            .len();
        total = total.saturating_add(len);
    }
    Ok(total)
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("read {}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(hex::encode(hasher.finalize()))
}

fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    ensure_dir(dst)?;
    let entries = std::fs::read_dir(src).map_err(|error| error.to_string())?;
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let from = entry.path();
        let name = entry.file_name();
        let to = dst.join(name);
        let file_type = entry.file_type().map_err(|error| error.to_string())?;
        if file_type.is_dir() {
            copy_tree(&from, &to)?;
        } else if file_type.is_file() {
            copy_private(&from, &to)?;
        }
    }
    Ok(())
}

fn copy_private(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        ensure_dir(parent)?;
    }
    std::fs::copy(src, dst).map_err(|error| format!("copy {}: {error}", src.display()))?;
    set_file_mode(dst)
}

fn set_tree_modes(root: &Path) -> Result<(), String> {
    if !root.exists() {
        return Ok(());
    }
    set_dir_mode(root)?;
    let entries = std::fs::read_dir(root).map_err(|error| error.to_string())?;
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|error| error.to_string())?;
        if file_type.is_dir() {
            set_tree_modes(&path)?;
        } else if file_type.is_file() {
            set_file_mode(&path)?;
        }
    }
    Ok(())
}

fn ensure_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|error| format!("mkdir {}: {error}", path.display()))?;
    set_dir_mode(path)
}

#[cfg(unix)]
fn set_file_mode(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("mode {}: {error}", path.display()))
}

#[cfg(not(unix))]
fn set_file_mode(path: &Path) -> Result<(), String> {
    let _ = path;
    Ok(())
}

#[cfg(unix)]
fn set_dir_mode(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("mode {}: {error}", path.display()))
}

#[cfg(not(unix))]
fn set_dir_mode(path: &Path) -> Result<(), String> {
    let _ = path;
    Ok(())
}

struct TempDir(PathBuf);

impl TempDir {
    fn join(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

fn temp_dir(tag: &str) -> Result<TempDir, String> {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::SeqCst);
    let path =
        std::env::temp_dir().join(format!("hboard-mirror-{tag}-{}-{seq}", std::process::id()));
    ensure_dir(&path)?;
    Ok(TempDir(path))
}

/// ISO week `(year, week)` for a Unix timestamp. Monday starts the week.
fn iso_week(epoch: i64) -> (i64, i64) {
    let days = epoch.div_euclid(86_400);
    let weekday = (days + 3).rem_euclid(7) + 1;
    let thursday = days + (4 - weekday);
    let (iso_year, _, _) = civil_from_days(thursday);
    let jan4 = days_from_civil(iso_year, 1, 4);
    let jan4_weekday = (jan4 + 3).rem_euclid(7) + 1;
    let week1_monday = jan4 - (jan4_weekday - 1);
    let week = (days - week1_monday).div_euclid(7) + 1;
    (iso_year, week)
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 }.div_euclid(400);
    let yoe = year - era * 400;
    let month_prime = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * month_prime + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::{iso_week, kept_stamp_keys, mirror_is_stale, Stamp};

    #[test]
    fn iso_week_of_2024_01_01_is_week_1() {
        assert_eq!(iso_week(1_704_067_200), (2024, 1), "2024-01-01 is week 1");
        assert_eq!(iso_week(1_704_672_000), (2024, 2), "2024-01-08 is week 2");
    }

    #[test]
    fn retention_keeps_newest_verified_and_the_budget() {
        let keys = ["jan1", "jan2", "jan3", "jan8"];
        let created = [
            1_704_067_200_i64,
            1_704_153_600,
            1_704_240_000,
            1_704_672_000,
        ];
        let verified = [true, false, false, false];
        let stamps: Vec<Stamp<'_>> = keys
            .iter()
            .zip(created.iter().zip(verified.iter()))
            .map(|(key, (created_at, verified))| Stamp {
                key,
                created_at: *created_at,
                verified: *verified,
            })
            .collect();
        let kept = kept_stamp_keys(&stamps, 1, 1);
        assert!(kept.contains("jan8"), "newest day and week stay");
        assert!(kept.contains("jan1"), "newest verified stays");
        assert!(!kept.contains("jan2"), "jan2 is outside the budget");
        assert!(!kept.contains("jan3"), "jan3 is outside the budget");
        let wider = kept_stamp_keys(&stamps, 2, 1);
        assert!(wider.contains("jan3"), "second daily bucket is jan3");
        assert!(!wider.contains("jan2"), "jan2 is the extra day");
    }

    #[test]
    fn daily_schedule_is_stale_after_two_intervals() {
        assert!(
            !mirror_is_stale(1_704_067_200, "0 3 * * *", 1_704_067_200 + 86_400),
            "one day is inside two intervals"
        );
        assert!(
            mirror_is_stale(1_704_067_200, "0 3 * * *", 1_704_067_200 + 86_400 * 2 + 1),
            "just past two days is stale"
        );
    }
}
