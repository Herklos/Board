//! H5: in-tree JSON-lines logger (no tracing crate). Levels from `HBOARD_LOG`
//! (default info). One JSON object per line with ts/level/msg plus structured
//! fields; request and response bodies, tokens and secrets are never logged —
//! callers pass only ids and codes. Output goes to stderr, or is appended to
//! `HBOARD_LOG_FILE` (created with mode 0600).

use serde_json::{json, Value};
use std::io::Write;
use std::sync::{Mutex, OnceLock};

/// Log severity, ordered from most severe (`Error`) to least (`Debug`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    /// A failure the operator should see.
    Error,
    /// A recoverable problem.
    Warn,
    /// A normal operational event.
    Info,
    /// Extra detail for debugging.
    Debug,
}

impl Level {
    /// Returns the lowercase name written into each log line.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Debug => "debug",
        }
    }
    fn parse(s: &str) -> Level {
        match s.to_ascii_lowercase().as_str() {
            "error" => Level::Error,
            "warn" => Level::Warn,
            "debug" => Level::Debug,
            _ => Level::Info,
        }
    }
}

struct Sink {
    level: Level,
    file: Option<std::fs::File>,
}

static SINK: OnceLock<Mutex<Sink>> = OnceLock::new();

fn sink() -> &'static Mutex<Sink> {
    SINK.get_or_init(|| {
        Mutex::new(Sink {
            level: Level::Info,
            file: None,
        })
    })
}

/// Create the log file with mode 0600 if missing, open for append.
#[cfg(unix)]
fn open_log_file(path: &str) -> Option<std::fs::File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let p = std::path::Path::new(path);
    if !p.exists() {
        let f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(p)
            .ok()?;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
        return Some(f);
    }
    // Existing file: tighten the mode if it is looser than 0600.
    let md = std::fs::metadata(p).ok()?;
    if md.permissions().mode() & 0o077 != 0 {
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::OpenOptions::new().append(true).open(p).ok()
}

#[cfg(not(unix))]
fn open_log_file(path: &str) -> Option<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
}

/// Initialize from the environment: `HBOARD_LOG` (level), `HBOARD_LOG_FILE` (path).
pub fn init() {
    let level = std::env::var("HBOARD_LOG").map_or(Level::Info, |s| Level::parse(&s));
    let file = std::env::var("HBOARD_LOG_FILE")
        .ok()
        .and_then(|p| open_log_file(&p));
    let mut s = sink()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    s.level = level;
    s.file = file;
}

/// Test-only: redirect the sink to a file and set the level.
#[doc(hidden)]
pub fn set_sink_for_test(path: &str, level: Level) {
    let file = open_log_file(path);
    let mut s = sink()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    s.level = level;
    s.file = file;
}

fn now_string() -> String {
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().cast_signed());
    hboard_core::engine::clock::format_epoch(epoch)
}

/// Emit one JSON line. `fields` is merged into the top-level object.
pub fn emit(level: Level, msg: &str, fields: Value) {
    // A poisoned log lock must never take the daemon down.
    let Ok(mut s) = sink().lock() else {
        return;
    };
    if level > s.level {
        return;
    }
    let mut rec = json!({ "ts": now_string(), "level": level.as_str(), "msg": msg });
    if let (Some(obj), Value::Object(extra)) = (rec.as_object_mut(), fields) {
        for (k, v) in extra {
            obj.insert(k, v);
        }
    }
    let line = rec.to_string();
    match &mut s.file {
        Some(f) => {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
        None => {
            let _ = writeln!(std::io::stderr(), "{line}");
        }
    }
}

/// Writes one JSON log line at `$lvl` (`Error`, `Warn`, `Info`, or `Debug`).
/// `$msg` is the message and `$fields` is a JSON object merged into the line.
#[macro_export]
macro_rules! hlog {
    ($lvl:ident, $msg:expr, $fields:expr) => {
        $crate::log::emit($crate::log::Level::$lvl, $msg, $fields)
    };
}
