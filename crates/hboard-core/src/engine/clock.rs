//! Injectable clock: only the daemon's clock decides lease expiry.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Clock trait.
pub trait Clock: Send + Sync {
    /// Current time as RFC3339-ish string (UTC, seconds precision).
    fn now_string(&self) -> String;
    /// Current time as epoch seconds.
    fn now_epoch(&self) -> i64;
    /// now + seconds, as string.
    fn plus_seconds(&self, seconds: i64) -> String;
}

pub fn format_epoch(epoch: i64) -> String {
    // Format as ISO 8601 UTC without external crates.
    let days = epoch.div_euclid(86400);
    let secs = epoch.rem_euclid(86400);
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    // Civil-from-days algorithm (Howard Hinnant).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", yr, mo, d, h, m, s)
}

/// Parse a timestamp produced by [`format_epoch`] back to epoch seconds.
/// Returns 0 when unparseable.
pub fn parse_epoch(s: &str) -> i64 {
    let s = s.strip_suffix('Z').unwrap_or(s);
    let parts: Vec<&str> = s.split(['-', 'T', ':']).collect();
    if parts.len() < 6 {
        return 0;
    }
    let n = |i: usize| parts[i].parse::<i64>().unwrap_or(0);
    let (y, mo, d, h, mi, sec) = (n(0), n(1), n(2), n(3), n(4), n(5));
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return 0;
    }
    let y_adj = if mo <= 2 { y - 1 } else { y };
    let era = y_adj.div_euclid(400);
    let yoe = y_adj - era * 400;
    let mp = if mo > 2 { mo - 3 } else { mo + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719_468;
    days * 86_400 + h * 3600 + mi * 60 + sec
}

/// Real system clock.
pub struct RealClock;

impl Clock for RealClock {
    fn now_string(&self) -> String {
        format_epoch(self.now_epoch())
    }
    fn now_epoch(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
    fn plus_seconds(&self, seconds: i64) -> String {
        format_epoch(self.now_epoch() + seconds)
    }
}

/// Fake clock for tests.
pub struct FakeClock {
    epoch: Mutex<i64>,
}

impl FakeClock {
    pub fn new(start_epoch: i64) -> Self {
        FakeClock {
            epoch: Mutex::new(start_epoch),
        }
    }
    pub fn advance(&self, seconds: i64) {
        let mut e = match self.epoch.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        *e += seconds;
    }
    pub fn set(&self, epoch: i64) {
        let mut e = match self.epoch.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        *e = epoch;
    }
}

impl Clock for FakeClock {
    fn now_string(&self) -> String {
        format_epoch(self.now_epoch())
    }
    fn now_epoch(&self) -> i64 {
        self.epoch.lock().map(|g| *g).unwrap_or(0)
    }
    fn plus_seconds(&self, seconds: i64) -> String {
        format_epoch(self.now_epoch() + seconds)
    }
}

/// Shared clock handle.
pub type SharedClock = Arc<dyn Clock>;

/// Convenience: real clock as shared.
pub fn real_clock() -> SharedClock {
    Arc::new(RealClock)
}

/// Duration helper.
pub fn duration_secs(d: Duration) -> i64 {
    d.as_secs() as i64
}
