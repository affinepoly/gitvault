//! `xs:dateTime` values as SAML uses them (UTC instants).

/// Conversions between `xs:dateTime` text and Unix seconds.
pub struct SamlTime;

impl SamlTime {
    /// Parses an `xs:dateTime` with a time zone (`Z` or `±hh:mm`);
    /// fractional seconds are dropped.
    ///
    /// # Parameters:
    /// - `s`: the text, such as `2026-12-07T10:00:00.123Z`.
    ///
    /// # Returns
    /// Unix seconds, or `None` when it is not a zoned `xs:dateTime`.
    pub fn parse(s: &str) -> Option<i64> {
        let s = s.trim();
        let b = s.as_bytes();
        if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
            return None;
        }
        let num = |r: std::ops::Range<usize>| -> Option<i64> {
            let t = s.get(r)?;
            if !t.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            t.parse().ok()
        };
        let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
        let (hour, minute, second) = (num(11..13)?, num(14..16)?, num(17..19)?);
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
            return None;
        }
        let mut rest = &s[19..];
        if let Some(frac) = rest.strip_prefix('.') {
            let digits = frac.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 {
                return None;
            }
            rest = &frac[digits..];
        }
        let offset = match rest {
            "Z" => 0,
            _ => {
                let rb = rest.as_bytes();
                if rb.len() != 6 || rb[3] != b':' || !matches!(rb[0], b'+' | b'-') {
                    return None;
                }
                let h: i64 = rest[1..3].parse().ok()?;
                let m: i64 = rest[4..6].parse().ok()?;
                let total = h * 3600 + m * 60;
                if rb[0] == b'+' {
                    total
                } else {
                    -total
                }
            }
        };
        Some(Self::days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset)
    }

    /// Formats Unix seconds as `YYYY-MM-DDThh:mm:ssZ`.
    ///
    /// # Parameters:
    /// - `t`: Unix seconds.
    ///
    /// # Returns
    /// The text.
    pub fn format(t: i64) -> String {
        let days = t.div_euclid(86_400);
        let secs = t.rem_euclid(86_400);
        let (y, m, d) = Self::civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
    }

    /// Days since 1970-01-01 (H. Hinnant's algorithm).
    fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    fn civil_from_days(z: i64) -> (i64, i64, i64) {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        (if m <= 2 { y + 1 } else { y }, m, d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_zones() {
        assert_eq!(SamlTime::parse("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(SamlTime::parse("2026-12-07T10:00:00.5Z"), Some(1_796_637_600));
        assert_eq!(SamlTime::format(1_796_637_600), "2026-12-07T10:00:00Z");
        assert_eq!(SamlTime::parse("2026-12-07T11:00:00+01:00"), Some(1_796_637_600));
        assert_eq!(SamlTime::parse("2026-12-07T10:00:00"), None, "a time zone is required");
        assert_eq!(SamlTime::parse("2026-13-07T10:00:00Z"), None);
        assert_eq!(SamlTime::parse("2026-12-07T10:00:00.Z"), None);
        for t in [0, 951_782_400, 1_709_164_800, 4_102_444_800] {
            assert_eq!(SamlTime::parse(&SamlTime::format(t)), Some(t));
        }
    }
}
