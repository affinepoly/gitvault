//! Time parsing for `since`, `before`, `last_read_at` and `If-Modified-Since`
//! (legacy `parse_time!`, `app/api/app/input_dependency.rb:389-404`), and the
//! HTTP date for `Last-Modified`.
//!
//! Legacy uses Ruby `Time.parse`, which is lenient. This accepts the forms
//! clients send: ISO 8601 (`2024-01-02`, `2024-01-02T03:04:05Z`, with
//! optional fraction and `±HH:MM`/`±HHMM` offset, `T` or space) and the
//! RFC 1123 HTTP date (`Tue, 02 Jan 2024 03:04:05 GMT`).

use gitvault_api::shared::time::civil_from_days;

/// Why a value was refused; chooses the legacy default message.
#[derive(Debug, PartialEq, Eq)]
pub enum TimeError {
    Unparseable,
    OutOfRange,
}

/// Inverse of `civil_from_days` (Howard Hinnant's `days_from_civil`).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn num(s: &str) -> Option<i64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

fn valid_date(y: i64, m: i64, d: i64) -> bool {
    if !(1..=12).contains(&m) || d < 1 {
        return false;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let dim = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    d <= dim[(m - 1) as usize]
}

fn hms(t: &str) -> Option<i64> {
    let t = t.split('.').next()?;
    let parts: Vec<&str> = t.split(':').collect();
    let (h, mi, s) = match parts.as_slice() {
        [h, m] => (num(h)?, num(m)?, 0),
        [h, m, s] => (num(h)?, num(m)?, num(s)?),
        _ => return None,
    };
    (h < 24 && mi < 60 && s < 61).then_some(h * 3600 + mi * 60 + s)
}

fn iso(s: &str) -> Option<(i64, i64)> {
    let (date, rest) = match s.find(['T', 't', ' ']) {
        Some(i) => (&s[..i], Some(&s[i + 1..])),
        None => (s, None),
    };
    let dp: Vec<&str> = date.split('-').collect();
    let [y, m, d] = dp.as_slice() else { return None };
    let (y, m, d) = (num(y)?, num(m)?, num(d)?);
    if !valid_date(y, m, d) {
        return None;
    }
    let mut secs = 0;
    let mut offset = 0;
    if let Some(rest) = rest {
        let rest = rest.trim();
        let (time, zone) = if let Some(t) = rest.strip_suffix(['Z', 'z']) {
            (t, None)
        } else if let Some(i) = rest.rfind(['+', '-']) {
            (&rest[..i], Some(&rest[i..]))
        } else if let Some(t) = rest.strip_suffix(" UTC").or_else(|| rest.strip_suffix(" GMT")) {
            (t, None)
        } else {
            (rest, None)
        };
        secs = hms(time.trim())?;
        if let Some(z) = zone {
            let sign = if z.starts_with('-') { -1 } else { 1 };
            let z = z[1..].replace(':', "");
            if z.len() != 4 {
                return None;
            }
            let (h, mi) = (num(&z[..2])?, num(&z[2..])?);
            offset = sign * (h * 3600 + mi * 60);
        }
    }
    Some((y, days_from_civil(y, m as u32, d as u32) * 86_400 + secs - offset))
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];

fn http(s: &str) -> Option<(i64, i64)> {
    // `Tue, 02 Jan 2024 03:04:05 GMT`
    let s = s.split_once(", ").map_or(s, |(_, r)| r);
    let p: Vec<&str> = s.split_whitespace().collect();
    let [d, mon, y, t, zone] = p.as_slice() else { return None };
    if !zone.eq_ignore_ascii_case("GMT") && !zone.eq_ignore_ascii_case("UTC") {
        return None;
    }
    let m = MONTHS.iter().position(|x| x.eq_ignore_ascii_case(mon))? as i64 + 1;
    let (y, d) = (num(y)?, num(d)?);
    if !valid_date(y, m, d) {
        return None;
    }
    Some((y, days_from_civil(y, m as u32, d as u32) * 86_400 + hms(t)?))
}

/// Unix seconds. Years outside 1000-9999 are `OutOfRange`
/// (`DatetimeInSupportedRangeValidator`).
pub fn parse_time(s: &str) -> Result<i64, TimeError> {
    let s = s.trim();
    let (year, secs) = iso(s).or_else(|| http(s)).ok_or(TimeError::Unparseable)?;
    if !(1000..=9999).contains(&year) {
        return Err(TimeError::OutOfRange);
    }
    Ok(secs)
}

/// RFC 1123 date for `Last-Modified` (Rack `Time#httpdate`).
pub fn http_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let rem = secs.rem_euclid(86_400);
    format!(
        "{}, {d:02} {} {y:04} {:02}:{:02}:{:02} GMT",
        DAYS[days.rem_euclid(7) as usize],
        MONTHS[(m - 1) as usize],
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        assert_eq!(parse_time("2023-11-14T22:13:20Z"), Ok(1_700_000_000));
        assert_eq!(parse_time("2023-11-14T23:13:20+01:00"), Ok(1_700_000_000));
        assert_eq!(parse_time("2023-11-14T22:13:20.5Z"), Ok(1_700_000_000));
        assert_eq!(parse_time("1970-01-02"), Ok(86_400));
        assert_eq!(parse_time("Tue, 14 Nov 2023 22:13:20 GMT"), Ok(1_700_000_000));
        assert_eq!(parse_time("yesterday"), Err(TimeError::Unparseable));
        assert_eq!(parse_time("2023-02-30T00:00:00Z"), Err(TimeError::Unparseable));
        assert_eq!(parse_time("0999-01-01T00:00:00Z"), Err(TimeError::OutOfRange));
        assert_eq!(http_date(1_700_000_000), "Tue, 14 Nov 2023 22:13:20 GMT");
        assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
    }
}
