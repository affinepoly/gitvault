//! Calendar arithmetic (ActiveSupport `n.days.from_now`, `n.months.from_now`)
//! and Rails `distance_of_time_in_words`.

use crate::Timestamp;

const DAY: i64 = 86_400;

/// Days since 1970-01-01 to (year, month, day). Howard Hinnant's algorithm.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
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

/// (year, month, day) to days since 1970-01-01.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(y) => 29,
        _ => 28,
    }
}

/// `n.days.from_now` (UTC; no DST in UTC).
pub fn add_days(t: Timestamp, n: i64) -> Timestamp {
    Timestamp(t.0 + n * DAY)
}

/// `n.months.from_now`: same day and time `n` months later, the day clamped
/// to the month's length (`Time#advance`).
pub fn add_months(t: Timestamp, n: i64) -> Timestamp {
    let days = t.0.div_euclid(DAY);
    let secs = t.0.rem_euclid(DAY);
    let (y, m, d) = civil_from_days(days);
    let total = y * 12 + (m as i64 - 1) + n;
    let (ny, nm) = (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32);
    let nd = d.min(days_in_month(ny, nm));
    Timestamp(days_from_civil(ny, nm, nd) * DAY + secs)
}

/// The `IgnoredUser` default scope's clock: now rounded to the nearest minute
/// (`Time.at((Time.now.to_f / 60).round * 60)`, ignored_user.rb:51).
pub fn round_to_minute(t: Timestamp) -> Timestamp {
    let m = t.0.div_euclid(60);
    let r = t.0.rem_euclid(60);
    Timestamp(if r >= 30 { (m + 1) * 60 } else { m * 60 })
}

/// Ruby `Float#round`: half away from zero.
fn round(x: f64) -> i64 {
    x.round() as i64
}

fn plural(n: i64, one: &str, other: &str) -> String {
    if n == 1 {
        one.to_owned()
    } else {
        other.replace("%{count}", &n.to_string())
    }
}

const MINUTES_IN_YEAR: i64 = 525_600;
const MINUTES_IN_QUARTER_YEAR: i64 = 131_400;
const MINUTES_IN_THREE_QUARTERS_YEAR: i64 = 394_200;

/// `distance_of_time_in_words(from, to)` without `include_seconds`
/// (actionview `date_helper.rb`), English locale.
pub fn distance_of_time_in_words(from: Timestamp, to: Timestamp) -> String {
    let (from, to) = if from <= to { (from, to) } else { (to, from) };
    let minutes = round((to.0 - from.0) as f64 / 60.0);
    match minutes {
        0 => "less than a minute".into(),
        1 => "1 minute".into(),
        2..=44 => format!("{minutes} minutes"),
        45..=89 => "about 1 hour".into(),
        90..=1439 => plural(round(minutes as f64 / 60.0), "about 1 hour", "about %{count} hours"),
        1440..=2519 => "1 day".into(),
        2520..=43_199 => plural(round(minutes as f64 / 1440.0), "1 day", "%{count} days"),
        43_200..=86_399 => plural(round(minutes as f64 / 43_200.0), "about 1 month", "about %{count} months"),
        86_400..=525_599 => plural(round(minutes as f64 / 43_200.0), "1 month", "%{count} months"),
        _ => {
            let (fy, fm, _) = civil_from_days(from.0.div_euclid(DAY));
            let (ty, tm, _) = civil_from_days(to.0.div_euclid(DAY));
            let from_year = if fm >= 3 { fy + 1 } else { fy };
            let to_year = if tm < 3 { ty - 1 } else { ty };
            let leap_years = if from_year > to_year { 0 } else { (from_year..=to_year).filter(|y| is_leap(*y)).count() as i64 };
            let with_offset = minutes - leap_years * 1440;
            let remainder = with_offset.rem_euclid(MINUTES_IN_YEAR);
            let years = with_offset.div_euclid(MINUTES_IN_YEAR);
            if remainder < MINUTES_IN_QUARTER_YEAR {
                plural(years, "about 1 year", "about %{count} years")
            } else if remainder < MINUTES_IN_THREE_QUARTERS_YEAR {
                plural(years, "over 1 year", "over %{count} years")
            } else {
                plural(years + 1, "almost 1 year", "almost %{count} years")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_clamp_and_keep_time() {
        // 2024-01-31T10:00:00Z + 1 month = 2024-02-29T10:00:00Z
        let jan31 = Timestamp(days_from_civil(2024, 1, 31) * DAY + 36_000);
        assert_eq!(add_months(jan31, 1), Timestamp(days_from_civil(2024, 2, 29) * DAY + 36_000));
        assert_eq!(add_months(jan31, 6), Timestamp(days_from_civil(2024, 7, 31) * DAY + 36_000));
        assert_eq!(civil_from_days(days_from_civil(1999, 12, 31)), (1999, 12, 31));
    }

    #[test]
    fn rounding_to_minute() {
        assert_eq!(round_to_minute(Timestamp(89)), Timestamp(60));
        assert_eq!(round_to_minute(Timestamp(90)), Timestamp(120));
    }

    #[test]
    fn distances() {
        let d = |s: i64| distance_of_time_in_words(Timestamp(0), Timestamp(s));
        assert_eq!(d(20), "less than a minute");
        assert_eq!(d(60), "1 minute");
        assert_eq!(d(600), "10 minutes");
        assert_eq!(d(3600), "about 1 hour");
        assert_eq!(d(23 * 3600), "about 23 hours");
        assert_eq!(d(DAY), "1 day");
        assert_eq!(d(3 * DAY), "3 days");
        assert_eq!(d(30 * DAY), "about 1 month");
        assert_eq!(d(180 * DAY), "6 months");
        assert_eq!(d(400 * DAY), "about 1 year");
    }
}
