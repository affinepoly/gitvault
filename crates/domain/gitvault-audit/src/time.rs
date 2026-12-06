//! Millisecond UTC timestamps and the ActiveSupport calendar helpers the
//! audit log uses (`beginning_of_day`, `end_of_month`, `- 3.months`, ...).
//!
//! Legacy stores `@timestamp` and `created_at` as 13 digit milliseconds
//! since the epoch (`Audit.time_to_milliseconds`, `lib/audit.rb:69`). All
//! arithmetic here is UTC, which is the API's `Time.zone` unless the user
//! has a time zone preference (see the crate docs, gaps).

/// Milliseconds since the Unix epoch, UTC.
pub type Millis = i64;

const MS_PER_SECOND: i64 = 1_000;
const MS_PER_MINUTE: i64 = 60 * MS_PER_SECOND;
const MS_PER_HOUR: i64 = 60 * MS_PER_MINUTE;
const MS_PER_DAY: i64 = 24 * MS_PER_HOUR;

/// A broken-down UTC time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub milli: u32,
}

/// Howard Hinnant's `days_from_civil`.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

impl Civil {
    pub fn from_millis(ms: Millis) -> Self {
        let days = ms.div_euclid(MS_PER_DAY);
        let rem = ms.rem_euclid(MS_PER_DAY);
        let (year, month, day) = civil_from_days(days);
        Civil {
            year,
            month,
            day,
            hour: (rem / MS_PER_HOUR) as u32,
            minute: (rem % MS_PER_HOUR / MS_PER_MINUTE) as u32,
            second: (rem % MS_PER_MINUTE / MS_PER_SECOND) as u32,
            milli: (rem % MS_PER_SECOND) as u32,
        }
    }

    pub fn to_millis(self) -> Millis {
        days_from_civil(self.year, self.month, self.day) * MS_PER_DAY
            + self.hour as i64 * MS_PER_HOUR
            + self.minute as i64 * MS_PER_MINUTE
            + self.second as i64 * MS_PER_SECOND
            + self.milli as i64
    }

    /// A valid calendar time, or `None`.
    pub fn new(year: i64, month: u32, day: u32, hour: u32, minute: u32, second: u32, milli: u32) -> Option<Self> {
        let ok = (1..=12).contains(&month)
            && day >= 1
            && day <= days_in_month(year, month)
            && hour < 24
            && minute < 60
            && second < 60
            && milli < 1000;
        ok.then_some(Civil { year, month, day, hour, minute, second, milli })
    }
}

pub fn beginning_of_minute(ms: Millis) -> Millis {
    ms - ms.rem_euclid(MS_PER_MINUTE)
}

pub fn beginning_of_hour(ms: Millis) -> Millis {
    ms - ms.rem_euclid(MS_PER_HOUR)
}

pub fn end_of_hour(ms: Millis) -> Millis {
    beginning_of_hour(ms) + MS_PER_HOUR - 1
}

pub fn beginning_of_day(ms: Millis) -> Millis {
    ms - ms.rem_euclid(MS_PER_DAY)
}

/// `end_of_day`: 23:59:59.999.
pub fn end_of_day(ms: Millis) -> Millis {
    beginning_of_day(ms) + MS_PER_DAY - 1
}

pub fn beginning_of_month(ms: Millis) -> Millis {
    let c = Civil::from_millis(ms);
    days_from_civil(c.year, c.month, 1) * MS_PER_DAY
}

pub fn end_of_month(ms: Millis) -> Millis {
    let c = Civil::from_millis(ms);
    days_from_civil(c.year, c.month, days_in_month(c.year, c.month)) * MS_PER_DAY + MS_PER_DAY - 1
}

pub fn beginning_of_year(ms: Millis) -> Millis {
    days_from_civil(Civil::from_millis(ms).year, 1, 1) * MS_PER_DAY
}

pub fn end_of_year(ms: Millis) -> Millis {
    days_from_civil(Civil::from_millis(ms).year, 12, 31) * MS_PER_DAY + MS_PER_DAY - 1
}

/// ActiveSupport `time + n.months` / `time - n.months`: the day is clamped
/// to the end of the target month, the time of day is kept.
pub fn add_months(ms: Millis, n: i64) -> Millis {
    let c = Civil::from_millis(ms);
    let total = c.year * 12 + (c.month as i64 - 1) + n;
    let year = total.div_euclid(12);
    let month = (total.rem_euclid(12) + 1) as u32;
    let day = c.day.min(days_in_month(year, month));
    Civil { year, month, day, ..c }.to_millis()
}

pub fn add_years(ms: Millis, n: i64) -> Millis {
    add_months(ms, n * 12)
}

pub const fn days(n: i64) -> Millis {
    n * MS_PER_DAY
}

pub const fn hours(n: i64) -> Millis {
    n * MS_PER_HOUR
}

pub const fn minutes(n: i64) -> Millis {
    n * MS_PER_MINUTE
}

pub const fn seconds(n: i64) -> Millis {
    n * MS_PER_SECOND
}

/// Ruby `time.iso8601(3)` for a UTC time: `2016-01-01T00:00:00.000Z`.
pub fn iso8601_ms(ms: Millis) -> String {
    let c = Civil::from_millis(ms);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        c.year, c.month, c.day, c.hour, c.minute, c.second, c.milli
    )
}

/// `%Y-%m` of the month containing `ms` (the legacy index slice name,
/// `audit_log-%Y-%m`, `lib/audit/elastic/adapter.rb:28`).
pub fn month_key(ms: Millis) -> (i64, u32) {
    let c = Civil::from_millis(ms);
    (c.year, c.month)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> Millis {
        Civil::new(y, mo, d, h, mi, s, 0).unwrap().to_millis()
    }

    #[test]
    fn round_trips_and_epoch() {
        assert_eq!(at(1970, 1, 1, 0, 0, 0), 0);
        let t = at(2020, 12, 2, 17, 24, 34) + 512;
        assert_eq!(t, 1_606_929_874_512);
        assert_eq!(Civil::from_millis(t), Civil::new(2020, 12, 2, 17, 24, 34, 512).unwrap());
        assert_eq!(iso8601_ms(t), "2020-12-02T17:24:34.512Z");
    }

    #[test]
    fn calendar_helpers() {
        let t = at(2024, 3, 31, 10, 30, 15);
        assert_eq!(add_months(t, -1), at(2024, 2, 29, 10, 30, 15));
        assert_eq!(add_months(t, -13), at(2023, 2, 28, 10, 30, 15));
        assert_eq!(add_months(t, 9), at(2024, 12, 31, 10, 30, 15));
        assert_eq!(beginning_of_day(t), at(2024, 3, 31, 0, 0, 0));
        assert_eq!(end_of_day(t), at(2024, 3, 31, 23, 59, 59) + 999);
        assert_eq!(beginning_of_month(t), at(2024, 3, 1, 0, 0, 0));
        assert_eq!(end_of_month(at(2024, 2, 3, 0, 0, 0)), at(2024, 2, 29, 23, 59, 59) + 999);
        assert_eq!(beginning_of_year(t), at(2024, 1, 1, 0, 0, 0));
        assert_eq!(end_of_year(t), at(2024, 12, 31, 23, 59, 59) + 999);
        assert_eq!(beginning_of_hour(t), at(2024, 3, 31, 10, 0, 0));
        assert_eq!(beginning_of_minute(t), at(2024, 3, 31, 10, 30, 0));
        assert!(Civil::new(2023, 2, 29, 0, 0, 0, 0).is_none());
    }
}
