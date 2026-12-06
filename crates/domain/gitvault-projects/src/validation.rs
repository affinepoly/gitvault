//! Rails validator messages used by the projects models.

/// Ruby `blank?` for a string: empty or whitespace only.
pub fn blank(s: &str) -> bool {
    s.trim().is_empty()
}

/// `presence: true`.
pub const CANT_BE_BLANK: &str = "can't be blank";
/// `inclusion:`.
pub const NOT_INCLUDED: &str = "is not included in the list";
/// `numericality:` on a non-number.
pub const NOT_A_NUMBER: &str = "is not a number";
/// `format:`.
pub const INVALID: &str = "is invalid";

/// `GitVault::Validations::BytesizeValidator` (lib/github/validations/bytesize.rb:27-33):
/// a byte limit is reported in characters, assuming 4 bytes each.
pub fn bytesize_too_long(max_bytes: usize) -> String {
    format!("is too long (maximum is {} characters)", max_bytes / 4)
}

/// `length: { maximum: n }`.
pub fn too_long(max_chars: usize) -> String {
    format!("is too long (maximum is {max_chars} characters)")
}

pub fn greater_than(n: i64) -> String {
    format!("must be greater than {n}")
}

pub fn greater_than_or_equal_to(n: i64) -> String {
    format!("must be greater than or equal to {n}")
}

pub fn less_than_or_equal_to(n: i64) -> String {
    format!("must be less than or equal to {n}")
}

// `unicode: true` (lib/github/validations/unicode.rb) only rejects invalid
// UTF-8, which a Rust `String` cannot hold, so it has no counterpart here.

/// `[0-9a-f]{8}`: single-select option and iteration ids
/// (`option_entry.rb` and `iteration.rb` `ID_REGEX`).
pub fn is_short_hex_id(s: &str) -> bool {
    s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Calendar helpers (UTC days since 1970-01-01).
pub mod date {
    /// Days since the epoch for a civil date (Howard Hinnant's `days_from_civil`).
    pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (i64::from(m) + 9) % 12;
        let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// (year, month, day) for days since the epoch.
    pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        (yoe + era * 400 + i64::from(m <= 2), m, d)
    }

    fn days_in_month(y: i64, m: u32) -> u32 {
        match m {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
            _ => 28,
        }
    }

    /// A strict `YYYY-MM-DD` that names a real day; days since the epoch.
    pub fn parse_ymd(s: &str) -> Option<i64> {
        let b = s.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let num = |r: std::ops::Range<usize>| -> Option<i64> {
            let part = &s[r];
            part.bytes().all(|c| c.is_ascii_digit()).then(|| part.parse().ok())?
        };
        let (y, m, d) = (num(0..4)?, num(5..7)? as u32, num(8..10)? as u32);
        if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
            return None;
        }
        Some(days_from_civil(y, m, d))
    }

    /// ISO weekday, Monday = 1 (`Date#cwday`).
    pub fn cwday(days: i64) -> u32 {
        // 1970-01-01 was a Thursday (4).
        ((days + 3).rem_euclid(7) + 1) as u32
    }

    pub fn format_ymd(days: i64) -> String {
        let (y, m, d) = civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::date::*;
    use super::*;

    #[test]
    fn messages() {
        assert_eq!(bytesize_too_long(1024), "is too long (maximum is 256 characters)");
        assert_eq!(bytesize_too_long(255), "is too long (maximum is 63 characters)");
    }

    #[test]
    fn dates() {
        assert_eq!(parse_ymd("1970-01-01"), Some(0));
        assert_eq!(parse_ymd("2024-02-29").map(format_ymd).as_deref(), Some("2024-02-29"));
        assert_eq!(parse_ymd("2023-02-29"), None);
        assert_eq!(parse_ymd("2024-1-01"), None);
        assert_eq!(cwday(0), 4);
        assert_eq!(cwday(parse_ymd("2024-01-01").unwrap()), 1);
        assert!(is_short_hex_id("f75ad846"));
        assert!(!is_short_hex_id("F75AD846"));
    }
}
