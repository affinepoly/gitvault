//! Range qualifiers: `stars:>=10`, `created:2016-01-01..2016-02-01`,
//! `comments:*..5`.
//!
//! Port of `Search::Filters::RangeFilter`
//! (packages/search/app/models/search/filters/range_filter.rb:26-197) and
//! `Search::Filters::DateRangeFilter` (date_range_filter.rb:9-357), including
//! their error messages.

use crate::filter::{DateRound, Filter, RangeBounds, RangeValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeKind {
    Numeric,
    Date,
}

/// The captures of legacy `RANGE_EXPRESSION` (range_filter.rb:40-44):
/// `([<>]=?)\s*(\S+) | (\S+)\s*\.\.\.?\s*(\S+)`, searched anywhere.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RangeExpr {
    Cmp(String, String),
    FromTo(String, String),
}

fn is_ws(c: char) -> bool {
    crate::parser::is_ws(c)
}

pub(crate) fn match_range_expression(value: &str) -> Option<RangeExpr> {
    let s: Vec<char> = value.chars().collect();
    let n = s.len();
    let non_ws_end = |i: usize| {
        let mut j = i;
        while j < n && !is_ws(s[j]) {
            j += 1;
        }
        j
    };
    let skip_ws = |i: usize| {
        let mut j = i;
        while j < n && is_ws(s[j]) {
            j += 1;
        }
        j
    };
    let text = |a: usize, b: usize| s[a..b].iter().collect::<String>();
    for i in 0..n {
        // Alternative 1: comparator, optional `=`, whitespace, \S+.
        if s[i] == '<' || s[i] == '>' {
            let mut ops = vec![];
            if i + 1 < n && s[i + 1] == '=' {
                ops.push(i + 2);
            }
            ops.push(i + 1);
            for after_op in ops {
                let v = skip_ws(after_op);
                let e = non_ws_end(v);
                if e > v {
                    return Some(RangeExpr::Cmp(text(i, after_op), text(v, e)));
                }
            }
        }
        // Alternative 2: greedy \S+ then `..` or `...`.
        if !is_ws(s[i]) {
            let max = non_ws_end(i);
            for j in (i + 1..=max).rev() {
                if !(j + 1 < n && s[j] == '.' && s[j + 1] == '.') {
                    continue;
                }
                let mut tries = vec![];
                if j + 2 < n && s[j + 2] == '.' {
                    tries.push(j + 3);
                }
                tries.push(j + 2);
                for after in tries {
                    let v = skip_ws(after);
                    let e = non_ws_end(v);
                    if e > v {
                        return Some(RangeExpr::FromTo(text(i, j), text(v, e)));
                    }
                }
            }
        }
    }
    None
}

/// Ruby `Integer(str)` for the forms users type.
fn ruby_integer(s: &str) -> Option<i64> {
    let t = s.trim();
    let (neg, body) = match t.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (radix, digits) = if let Some(d) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        (16, d)
    } else if let Some(d) = body.strip_prefix("0b").or_else(|| body.strip_prefix("0B")) {
        (2, d)
    } else if let Some(d) = body.strip_prefix("0o").or_else(|| body.strip_prefix("0O")) {
        (8, d)
    } else {
        (10, body)
    };
    if digits.is_empty() || digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    let clean: String = digits.chars().filter(|&c| c != '_').collect();
    let v = i64::from_str_radix(&clean, radix).ok()?;
    Some(if neg { -v } else { v })
}

/// Ruby `Float(str)` for the forms users type.
fn ruby_float(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() || t.ends_with('.') || t.contains("__") || t.starts_with('_') || t.ends_with('_') {
        return None;
    }
    if !t.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-' | '_')) {
        return None;
    }
    let clean: String = t.chars().filter(|&c| c != '_').collect();
    clean.parse::<f64>().ok()
}

/// Legacy `try_numeric`: `Integer(str) rescue Float(str) rescue str`.
pub(crate) fn try_numeric(s: &str) -> Option<f64> {
    ruby_integer(s).map(|i| i as f64).or_else(|| ruby_float(s))
}

/// Ruby `String#inspect` for the characters that matter in messages.
pub(crate) fn inspect(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn numeric_invalid(value: &str) -> String {
    format!("\"{value}\" is not a numeric value - please provide an integer value")
}

fn date_invalid(value: &str) -> String {
    format!(
        "{} is not a recognized date/time format. Please provide an ISO 8601 date/time value, such as YYYY-MM-DD.",
        inspect(value)
    )
}

/// `[year, mon, mday, hour, min, sec]` plus whether a zone was given.
struct DateParts {
    parts: Vec<i64>,
    zone: bool,
}

impl DateParts {
    fn len(&self) -> usize {
        self.parts.len() + usize::from(self.zone)
    }
}

fn digits(s: &[char], a: usize, b: usize) -> Option<i64> {
    if b > s.len() || a >= b || !s[a..b].iter().all(char::is_ascii_digit) {
        return None;
    }
    s[a..b].iter().collect::<String>().parse().ok()
}

/// Legacy `parse_date_time` (date_range_filter.rb:105-145). The fixed-length
/// forms follow `DateTime._strptime`. Other lengths go through
/// `DateTime.parse` in legacy; here only RFC 3339 timestamps are accepted.
fn parse_date_time(value: &str) -> Result<DateParts, String> {
    if !value.chars().any(|c| c.is_ascii_digit()) {
        return Err(date_invalid(value));
    }
    let s: Vec<char> = value.chars().collect();
    let lit = |i: usize, c: char| s.get(i) == Some(&c);
    let bad = || date_invalid(value);
    let fixed: Option<Vec<i64>> = match s.len() {
        4 => Some(vec![digits(&s, 0, 4).ok_or_else(bad)?]),
        7 if lit(4, '-') => Some(vec![digits(&s, 0, 4).ok_or_else(bad)?, digits(&s, 5, 7).ok_or_else(bad)?]),
        10 if lit(4, '-') && lit(7, '-') => Some(vec![
            digits(&s, 0, 4).ok_or_else(bad)?,
            digits(&s, 5, 7).ok_or_else(bad)?,
            digits(&s, 8, 10).ok_or_else(bad)?,
        ]),
        13 | 16 | 19 if lit(4, '-') && lit(7, '-') && lit(10, 'T') => {
            let mut v = vec![
                digits(&s, 0, 4).ok_or_else(bad)?,
                digits(&s, 5, 7).ok_or_else(bad)?,
                digits(&s, 8, 10).ok_or_else(bad)?,
                digits(&s, 11, 13).ok_or_else(bad)?,
            ];
            if s.len() >= 16 {
                if !lit(13, ':') {
                    return Err(bad());
                }
                v.push(digits(&s, 14, 16).ok_or_else(bad)?);
            }
            if s.len() == 19 {
                if !lit(16, ':') {
                    return Err(bad());
                }
                v.push(digits(&s, 17, 19).ok_or_else(bad)?);
            }
            Some(v)
        }
        7 | 10 | 13 | 16 | 19 => return Err(bad()),
        _ => None,
    };
    if let Some(parts) = fixed {
        // `_strptime` field ranges: %m 1-12, %d 1-31, %H 0-24, %M 0-59, %S 0-60.
        let limits = [(i64::MIN, i64::MAX), (1, 12), (1, 31), (0, 24), (0, 59), (0, 60)];
        for (p, (lo, hi)) in parts.iter().zip(limits) {
            if *p < lo || *p > hi {
                return Err(bad());
            }
        }
        return Ok(DateParts { parts, zone: false });
    }
    // RFC 3339: YYYY-MM-DDTHH:MM:SS[.frac](Z|±HH:MM)
    if s.len() >= 20 && lit(4, '-') && lit(7, '-') && (lit(10, 'T') || lit(10, 't') || lit(10, ' ')) && lit(13, ':') && lit(16, ':') {
        let parts = vec![
            digits(&s, 0, 4).ok_or_else(bad)?,
            digits(&s, 5, 7).ok_or_else(bad)?,
            digits(&s, 8, 10).ok_or_else(bad)?,
            digits(&s, 11, 13).ok_or_else(bad)?,
            digits(&s, 14, 16).ok_or_else(bad)?,
            digits(&s, 17, 19).ok_or_else(bad)?,
        ];
        let mut i = 19;
        if lit(i, '.') {
            i += 1;
            let st = i;
            while i < s.len() && s[i].is_ascii_digit() {
                i += 1;
            }
            if i == st {
                return Err(bad());
            }
        }
        let zone_ok = if lit(i, 'Z') || lit(i, 'z') {
            i + 1 == s.len()
        } else if lit(i, '+') || lit(i, '-') {
            i + 6 == s.len() && digits(&s, i + 1, i + 3).is_some() && lit(i + 3, ':') && digits(&s, i + 4, i + 6).is_some()
        } else {
            false
        };
        if !zone_ok {
            return Err(bad());
        }
        return Ok(DateParts { parts, zone: true });
    }
    Err(bad())
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// Legacy `DateRangeFilter#validate_value` (date_range_filter.rb:91-101).
fn validate_date(value: &str) -> Result<DateParts, String> {
    let d = parse_date_time(value)?;
    let p = &d.parts;
    // `DateTime.new(*ary)` rejects impossible dates.
    if p.len() >= 3 && p[2] > days_in_month(p[0], p[1]) {
        return Err(date_invalid(value));
    }
    if p.len() >= 4 && p[3] == 24 && p[4..].iter().any(|&x| x != 0) {
        return Err(date_invalid(value));
    }
    let year = p[0];
    if !(1970..=2970).contains(&year) {
        return Err(format!(
            "The year {year} in {} is outside the accepted range 1970 to 2970.",
            inspect(value)
        ));
    }
    Ok(d)
}

fn date_value(v: &str) -> RangeValue {
    let round = match v.chars().count() {
        4 => Some(DateRound::Year),
        7 => Some(DateRound::Month),
        10 => Some(DateRound::Day),
        13 => Some(DateRound::Hour),
        _ => None,
    };
    RangeValue::Date { value: v.to_string(), round }
}

/// Bounds as strings, before conversion (legacy `hash`).
#[derive(Default)]
struct RawBounds {
    gt: Option<String>,
    gte: Option<String>,
    lt: Option<String>,
    lte: Option<String>,
}

impl RawBounds {
    fn from_expr(expr: &RangeExpr) -> Self {
        let mut h = RawBounds::default();
        match expr {
            RangeExpr::Cmp(op, v) => match op.as_str() {
                ">" => h.gt = Some(v.clone()),
                ">=" => h.gte = Some(v.clone()),
                "<" => h.lt = Some(v.clone()),
                _ => h.lte = Some(v.clone()),
            },
            RangeExpr::FromTo(from, to) => {
                if from != "*" {
                    h.gte = Some(from.clone());
                }
                if to != "*" {
                    h.lte = Some(to.clone());
                }
            }
        }
        h
    }

    fn lower(&self) -> Option<&String> {
        self.gte.as_ref().or(self.gt.as_ref())
    }

    fn upper(&self) -> Option<&String> {
        self.lte.as_ref().or(self.lt.as_ref())
    }

    fn convert(self, f: impl Fn(&str) -> RangeValue) -> RangeBounds {
        RangeBounds {
            gt: self.gt.as_deref().map(&f),
            gte: self.gte.as_deref().map(&f),
            lt: self.lt.as_deref().map(&f),
            lte: self.lte.as_deref().map(&f),
        }
    }
}

fn range_or_none(field: &str, bounds: RangeBounds) -> Option<Filter> {
    (!bounds.is_empty()).then(|| Filter::Range { field: field.to_string(), bounds })
}

fn numeric_range(field: &str, expr: &RangeExpr) -> Result<Option<Filter>, String> {
    let h = RawBounds::from_expr(expr);
    let lower = h.lower().map(|v| try_numeric(v).ok_or_else(|| numeric_invalid(v))).transpose()?;
    let upper = h.upper().map(|v| try_numeric(v).ok_or_else(|| numeric_invalid(v))).transpose()?;
    if let (Some(l), Some(u)) = (lower, upper) {
        if l > u {
            return Err(format!(
                "the lower bound of the range ({} .. {}) is greater than the upper bound",
                h.lower().map_or("", |s| s),
                h.upper().map_or("", |s| s)
            ));
        }
    }
    Ok(range_or_none(field, h.convert(|v| RangeValue::Number(try_numeric(v).unwrap_or(0.0)))))
}

fn date_range(field: &str, expr: &RangeExpr) -> Result<Option<Filter>, String> {
    let mut h = RawBounds::from_expr(expr);
    if let Some(l) = h.lower() {
        validate_date(l)?;
    }
    if let Some(u) = h.upper() {
        validate_date(u)?;
    }
    if let (Some(l), Some(u)) = (h.lower(), h.upper()) {
        if l > u {
            // Backwards ranges are swapped (date_range_filter.rb:39-44).
            if let RangeExpr::FromTo(from, to) = expr {
                if h.gte.is_some() {
                    h.gte = Some(to.clone());
                } else {
                    h.gt = Some(to.clone());
                }
                if h.lte.is_some() {
                    h.lte = Some(from.clone());
                } else {
                    h.lt = Some(from.clone());
                }
            }
        }
    }
    Ok(range_or_none(field, h.convert(date_value)))
}

/// Legacy `range_filter_for`: one qualifier value to a filter. `Ok(None)`
/// means no constraint (`*..*`).
pub fn range_filter_for(field: &str, value: &str, kind: RangeKind) -> Result<Option<Filter>, String> {
    let value = crate::parser::rstrip(value);
    match (match_range_expression(value), kind) {
        (Some(expr), RangeKind::Numeric) => numeric_range(field, &expr),
        (Some(expr), RangeKind::Date) => date_range(field, &expr),
        (None, RangeKind::Numeric) => {
            let n = try_numeric(value).ok_or_else(|| numeric_invalid(value))?;
            Ok(Some(Filter::term(field, serde_json::json!(n))))
        }
        (None, RangeKind::Date) => {
            let parts = parse_date_time(value)?;
            if parts.len() < 5 {
                date_range(field, &RangeExpr::FromTo(value.to_string(), value.to_string()))
            } else {
                validate_date(value)?;
                Ok(Some(Filter::term(field, value)))
            }
        }
    }
}
