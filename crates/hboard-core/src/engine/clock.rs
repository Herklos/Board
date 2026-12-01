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

/// Format epoch seconds as `YYYY-MM-DDTHH:MM:SSZ`.
#[must_use]
pub fn format_epoch(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let secs = epoch.rem_euclid(86_400);
    let hour = secs / 3600;
    let minute = (secs % 3600) / 60;
    let second = secs % 60;
    // Civil-from-days algorithm (Howard Hinnant).
    let days_z = days + 719_468;
    let era = days_z.div_euclid(146_097);
    let day_of_era = days_z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let full_year = if month <= 2 { year + 1 } else { year };
    format!("{full_year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Parse a timestamp produced by [`format_epoch`] back to epoch seconds.
/// Returns 0 when unparseable.
#[must_use]
pub fn parse_epoch(s: &str) -> i64 {
    let raw = s.strip_suffix('Z').unwrap_or(s);
    let parts: Vec<&str> = raw.split(['-', 'T', ':']).collect();
    if parts.len() < 6 {
        return 0;
    }
    let number = |i: usize| {
        parts
            .get(i)
            .and_then(|part| part.parse::<i64>().ok())
            .unwrap_or(0)
    };
    let year = number(0);
    let month = number(1);
    let day = number(2);
    let hour = number(3);
    let minute = number(4);
    let second = number(5);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return 0;
    }
    let year_adj = if month <= 2 { year - 1 } else { year };
    let era = year_adj.div_euclid(400);
    let year_of_era = year_adj - era * 400;
    let month_prime = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    days * 86_400 + hour * 3600 + minute * 60 + second
}

/// Real system clock.
#[derive(Debug)]
pub struct RealClock;

impl Clock for RealClock {
    fn now_string(&self) -> String {
        format_epoch(self.now_epoch())
    }
    fn now_epoch(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs().cast_signed())
    }
    fn plus_seconds(&self, seconds: i64) -> String {
        format_epoch(self.now_epoch() + seconds)
    }
}

/// Fake clock for tests.
#[derive(Debug)]
pub struct FakeClock {
    epoch: Mutex<i64>,
}

impl FakeClock {
    /// Build a clock frozen at `start_epoch`.
    #[must_use]
    pub fn new(start_epoch: i64) -> Self {
        FakeClock {
            epoch: Mutex::new(start_epoch),
        }
    }

    /// Add `seconds` to the clock. A poisoned mutex leaves the clock unchanged.
    pub fn advance(&self, seconds: i64) {
        let Ok(mut guard) = self.epoch.lock() else {
            return;
        };
        *guard += seconds;
    }

    /// Set the clock to an absolute epoch. A poisoned mutex leaves it unchanged.
    pub fn set(&self, epoch: i64) {
        let Ok(mut guard) = self.epoch.lock() else {
            return;
        };
        *guard = epoch;
    }
}

impl Clock for FakeClock {
    fn now_string(&self) -> String {
        format_epoch(self.now_epoch())
    }
    fn now_epoch(&self) -> i64 {
        self.epoch.lock().map_or(0, |guard| *guard)
    }
    fn plus_seconds(&self, seconds: i64) -> String {
        format_epoch(self.now_epoch() + seconds)
    }
}

/// Shared clock handle.
pub type SharedClock = Arc<dyn Clock>;

/// Convenience: real clock as shared.
#[must_use]
pub fn real_clock() -> SharedClock {
    Arc::new(RealClock)
}

/// Whole seconds in `d`, as `i64`. Values above `i64::MAX` keep the bit pattern and become negative.
#[must_use]
pub fn duration_secs(d: Duration) -> i64 {
    d.as_secs().cast_signed()
}
