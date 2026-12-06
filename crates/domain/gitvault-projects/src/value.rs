//! Field values of generic fields (`MemexProjectColumnValue`,
//! packages/planning/app/models/memex_project_column_value.rb).

use crate::error::ValidationError;
use crate::field::{DataType, Field, FieldId};
use crate::model::ItemId;
use crate::validation::{
    blank, bytesize_too_long, greater_than_or_equal_to, less_than_or_equal_to, CANT_BE_BLANK, NOT_A_NUMBER,
};

/// `TEXT_VALUE_BYTESIZE_LIMIT`, `NUMBER_VALUE_SIGNED_INT_LIMIT`,
/// `NUMBER_VALUE_PRECISION` (memex_project_column_value.rb:25-27).
pub const TEXT_VALUE_BYTESIZE_LIMIT: usize = 1024;
pub const NUMBER_VALUE_SIGNED_INT_LIMIT: i64 = 2_147_483_647;
pub const NUMBER_VALUE_PRECISION: i32 = 8;

/// A stored value.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    Text(String),
    Number(f64),
    /// `DateTime#iso8601`, such as `2024-01-02T00:00:00+00:00`.
    Date(String),
    /// An option id.
    SingleSelect(String),
    /// An iteration id.
    Iteration(String),
}

/// A stored value row.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredValue {
    pub item_id: ItemId,
    pub field_id: FieldId,
    pub value: FieldValue,
    pub creator_id: u64,
}

/// A value as it arrives in a request (after JSON decoding).
#[derive(Clone, Debug, PartialEq)]
pub enum InputValue {
    Null,
    Number(f64),
    String(String),
}

/// `ActiveSupport::NumberHelper.number_to_rounded(precision: 8)`.
pub fn round_number(v: f64) -> f64 {
    let scale = 10f64.powi(NUMBER_VALUE_PRECISION);
    (v * scale).round() / scale
}

/// The number as legacy renders it (`strip_insignificant_zeros`, then
/// `JSON.parse`): an integer when there is no fractional part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RenderedNumber {
    Int(i64),
    Float(f64),
}

pub fn render_number(v: f64) -> RenderedNumber {
    let r = round_number(v);
    if r.fract() == 0.0 && r.abs() < 9.0e15 {
        RenderedNumber::Int(r as i64)
    } else {
        RenderedNumber::Float(r)
    }
}

/// `format_value` for dates (`DateTime.parse(value).iso8601`), for the
/// inputs the projects client sends: `YYYY-MM-DD` and
/// `YYYY-MM-DDTHH:MM:SS[.fff](Z|±HH:MM)`. Anything else is kept unchanged
/// and then fails `valid_date_format`.
pub fn normalize_date(s: &str) -> String {
    let Some(days) = crate::validation::date::parse_ymd(s.get(..10).unwrap_or("")) else {
        return s.to_owned();
    };
    let ymd = crate::validation::date::format_ymd(days);
    let rest = &s[10..];
    if rest.is_empty() {
        return format!("{ymd}T00:00:00+00:00");
    }
    let Some(rest) = rest.strip_prefix('T') else { return s.to_owned() };
    if rest.len() < 8 {
        return s.to_owned();
    }
    let (time, mut zone) = rest.split_at(8);
    let tb = time.as_bytes();
    let digits = |r: std::ops::Range<usize>| time[r].bytes().all(|c| c.is_ascii_digit());
    if tb[2] != b':' || tb[5] != b':' || !digits(0..2) || !digits(3..5) || !digits(6..8) {
        return s.to_owned();
    }
    let (h, m, sec): (u32, u32, u32) = (time[..2].parse().unwrap(), time[3..5].parse().unwrap(), time[6..8].parse().unwrap());
    if h > 23 || m > 59 || sec > 59 {
        return s.to_owned();
    }
    if let Some(frac) = zone.strip_prefix('.') {
        let n = frac.bytes().take_while(u8::is_ascii_digit).count();
        zone = &frac[n..];
    }
    let zone = match zone {
        "Z" | "" => "+00:00".to_owned(),
        z if z.len() == 6
            && (z.starts_with('+') || z.starts_with('-'))
            && z.as_bytes()[3] == b':'
            && z[1..3].bytes().chain(z[4..6].bytes()).all(|c| c.is_ascii_digit()) =>
        {
            z.to_owned()
        }
        _ => return s.to_owned(),
    };
    format!("{ymd}T{time}{zone}")
}

/// `MemexDateTimeFormat::DATE_FORMAT`.
pub fn valid_date_format(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 25 {
        return false;
    }
    let pattern = b"dddd-dd-ddTdd:dd:dd+dd:dd";
    b.iter().zip(pattern.iter()).all(|(c, p)| match p {
        b'd' => c.is_ascii_digit(),
        b'+' => *c == b'+' || *c == b'-',
        _ => c == p,
    })
}

/// Validates a requested value for a generic field and returns what to
/// store; `Ok(None)` clears the value (`build_updates!`, helpers.rb:114-178,
/// and the `MemexProjectColumnValue` validations). Errors are field-value
/// full messages (`"Value ..."`).
pub fn build_value(field: &Field, input: &InputValue) -> Result<Option<FieldValue>, Vec<ValidationError>> {
    let v = |m: String| ValidationError::new("Value", m);
    let mut errs = Vec::new();
    let value = match (field.data_type, input) {
        (_, InputValue::Null) => return Ok(None),
        (DataType::Text, input) => {
            let s = match input {
                InputValue::String(s) => s.clone(),
                InputValue::Number(n) => ruby_number_to_s(*n),
                InputValue::Null => unreachable!(),
            };
            if blank(&s) {
                errs.push(v(CANT_BE_BLANK.into()));
            }
            if s.len() > TEXT_VALUE_BYTESIZE_LIMIT {
                errs.push(v(bytesize_too_long(TEXT_VALUE_BYTESIZE_LIMIT)));
            }
            FieldValue::Text(s)
        }
        (DataType::Number, input) => {
            let n = match input {
                InputValue::Number(n) => Some(*n),
                InputValue::String(s) => s.trim().parse::<f64>().ok(),
                InputValue::Null => unreachable!(),
            };
            match n {
                None => {
                    if matches!(input, InputValue::String(s) if blank(s)) {
                        errs.push(v(CANT_BE_BLANK.into()));
                    }
                    errs.push(v(NOT_A_NUMBER.into()));
                    FieldValue::Number(0.0)
                }
                Some(n) => {
                    let lim = NUMBER_VALUE_SIGNED_INT_LIMIT as f64;
                    if n < -lim {
                        errs.push(v(greater_than_or_equal_to(-NUMBER_VALUE_SIGNED_INT_LIMIT)));
                    }
                    if n > lim {
                        errs.push(v(less_than_or_equal_to(NUMBER_VALUE_SIGNED_INT_LIMIT)));
                    }
                    if round_number(n) != n {
                        errs.push(v(format!("must not exceed precision of {NUMBER_VALUE_PRECISION}")));
                    }
                    FieldValue::Number(n)
                }
            }
        }
        (DataType::Date, input) => {
            let raw = input_string(input);
            if blank(&raw) {
                errs.push(v(CANT_BE_BLANK.into()));
            }
            let s = normalize_date(&raw);
            if !valid_date_format(&s) {
                errs.push(v("is not a date".into()));
            }
            FieldValue::Date(s)
        }
        (DataType::SingleSelect, input) => {
            let id = input_string(input);
            if blank(&id) {
                errs.push(v(CANT_BE_BLANK.into()));
            }
            if field.option(&id).is_none() {
                errs.push(v("is not a valid option for this column".into()));
            }
            FieldValue::SingleSelect(id)
        }
        (DataType::Iteration, input) => {
            let id = input_string(input);
            if blank(&id) {
                errs.push(v(CANT_BE_BLANK.into()));
            }
            if field.iteration(&id).is_none() {
                errs.push(v("is not a valid option for this column".into()));
            }
            FieldValue::Iteration(id)
        }
        (dt, _) => {
            return Err(vec![ValidationError::base(format!(
                "'{}' fields are currently unsupported",
                dt.as_str()
            ))])
        }
    };
    if errs.is_empty() {
        Ok(Some(value))
    } else {
        Err(errs)
    }
}

fn input_string(input: &InputValue) -> String {
    match input {
        InputValue::String(s) => s.clone(),
        InputValue::Number(n) => ruby_number_to_s(*n),
        InputValue::Null => String::new(),
    }
}

/// Ruby `to_s` of a JSON number: integers without a decimal point, floats
/// with at least one decimal.
pub fn ruby_number_to_s(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e16 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::{system_fields, FieldSettings, Iteration, IterationConfig};

    fn field(dt: DataType) -> Field {
        let mut f = system_fields().remove(0).0;
        f.data_type = dt;
        f.name = "F".into();
        f.user_defined = true;
        f
    }

    fn errs(f: &Field, i: InputValue) -> Vec<String> {
        build_value(f, &i).unwrap_err().iter().map(ValidationError::full_message).collect()
    }

    #[test]
    fn text() {
        let f = field(DataType::Text);
        assert_eq!(build_value(&f, &InputValue::Number(5.0)).unwrap(), Some(FieldValue::Text("5".into())));
        assert_eq!(errs(&f, InputValue::String("".into())), ["Value can't be blank"]);
        assert_eq!(errs(&f, InputValue::String("x".repeat(1025))), ["Value is too long (maximum is 256 characters)"]);
        assert_eq!(build_value(&f, &InputValue::Null).unwrap(), None);
    }

    #[test]
    fn number() {
        let f = field(DataType::Number);
        assert_eq!(build_value(&f, &InputValue::Number(1.5)).unwrap(), Some(FieldValue::Number(1.5)));
        assert_eq!(errs(&f, InputValue::Number(3e9)), ["Value must be less than or equal to 2147483647"]);
        assert_eq!(errs(&f, InputValue::Number(0.123456789)), ["Value must not exceed precision of 8"]);
        assert_eq!(render_number(2.0), RenderedNumber::Int(2));
        assert_eq!(render_number(2.25), RenderedNumber::Float(2.25));
    }

    #[test]
    fn date() {
        let f = field(DataType::Date);
        assert_eq!(
            build_value(&f, &InputValue::String("2024-01-02".into())).unwrap(),
            Some(FieldValue::Date("2024-01-02T00:00:00+00:00".into()))
        );
        assert_eq!(normalize_date("2024-01-02T10:11:12Z"), "2024-01-02T10:11:12+00:00");
        assert_eq!(normalize_date("2024-01-02T10:11:12.5-05:00"), "2024-01-02T10:11:12-05:00");
        assert_eq!(errs(&f, InputValue::String("tomorrow".into())), ["Value is not a date"]);
        assert_eq!(errs(&f, InputValue::String("2024-02-30".into())), ["Value is not a date"]);
    }

    #[test]
    fn select_and_iteration() {
        let mut f = system_fields().remove(2).0;
        assert!(build_value(&f, &InputValue::String("f75ad846".into())).is_ok());
        assert_eq!(errs(&f, InputValue::String("nope".into())), ["Value is not a valid option for this column"]);
        f.data_type = DataType::Iteration;
        f.settings = FieldSettings {
            options: vec![],
            iteration: Some(IterationConfig {
                start_day: Some(1),
                duration: Some(7),
                iterations: vec![],
                completed_iterations: vec![Iteration {
                    id: "aaaaaaaa".into(),
                    title: "Old".into(),
                    start_date: "2020-01-01".into(),
                    duration: 7,
                }],
            }),
        };
        assert!(build_value(&f, &InputValue::String("aaaaaaaa".into())).is_ok());
    }
}
