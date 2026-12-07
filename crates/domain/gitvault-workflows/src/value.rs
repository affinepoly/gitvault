//! Data for expressions and contexts, with GitHub Actions conversions.

use std::collections::BTreeMap;

/// A JSON-like value: what contexts hold and what expressions produce.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number (expressions only know doubles).
    Number(f64),
    /// A string.
    String(String),
    /// An array.
    Array(Vec<Value>),
    /// An object; key lookup in expressions ignores case.
    Object(BTreeMap<String, Value>),
}

impl Value {
    /// Converts JSON to a value.
    ///
    /// # Parameters:
    /// - `json`: the JSON value.
    ///
    /// # Returns
    /// The value (numbers become doubles).
    pub fn from_json(json: &serde_json::Value) -> Self {
        match json {
            serde_json::Value::Null => Value::Null,
            serde_json::Value::Bool(b) => Value::Bool(*b),
            serde_json::Value::Number(n) => Value::Number(n.as_f64().unwrap_or(f64::NAN)),
            serde_json::Value::String(s) => Value::String(s.clone()),
            serde_json::Value::Array(a) => Value::Array(a.iter().map(Value::from_json).collect()),
            serde_json::Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, v)| (k.clone(), Value::from_json(v)))
                    .collect(),
            ),
        }
    }

    /// Converts the value to JSON.
    ///
    /// # Note
    /// Integral numbers are written as integers; NaN and infinities, which
    /// JSON cannot hold, become `null`.
    ///
    /// # Returns
    /// The JSON value.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Value::Null => serde_json::Value::Null,
            Value::Bool(b) => serde_json::Value::Bool(*b),
            Value::Number(n) => Self::number_json(*n),
            Value::String(s) => serde_json::Value::String(s.clone()),
            Value::Array(a) => serde_json::Value::Array(a.iter().map(Value::to_json).collect()),
            Value::Object(o) => {
                serde_json::Value::Object(o.iter().map(|(k, v)| (k.clone(), v.to_json())).collect())
            }
        }
    }

    fn number_json(n: f64) -> serde_json::Value {
        if n.is_finite() && n.fract() == 0.0 && n.abs() < 9.0e15 {
            serde_json::Value::from(n as i64)
        } else {
            serde_json::Number::from_f64(n)
                .map_or(serde_json::Value::Null, serde_json::Value::Number)
        }
    }

    /// The runner's `PipelineContextData` JSON for this value: strings,
    /// booleans and numbers as plain JSON, arrays as `{"t":1,"a":[...]}`,
    /// objects as `{"t":2,"d":[{"k":..,"v":..}]}`, null as JSON null.
    ///
    /// # Returns
    /// The JSON the runner's context data converter reads.
    pub fn to_context_data(&self) -> serde_json::Value {
        match self {
            Value::Null => serde_json::Value::Null,
            Value::Bool(b) => serde_json::Value::Bool(*b),
            Value::Number(n) => Self::number_json(*n),
            Value::String(s) => serde_json::Value::String(s.clone()),
            Value::Array(a) => {
                serde_json::json!({ "t": 1, "a": a.iter().map(Value::to_context_data).collect::<Vec<_>>() })
            }
            Value::Object(o) => {
                let d: Vec<serde_json::Value> = o
                    .iter()
                    .map(|(k, v)| serde_json::json!({ "k": k, "v": v.to_context_data() }))
                    .collect();
                serde_json::json!({ "t": 2, "d": d })
            }
        }
    }

    /// Whether the value counts as true in a condition: `null`, `false`,
    /// `0`, NaN and the empty string are false; everything else is true.
    ///
    /// # Returns
    /// The truth value.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Number(n) => *n != 0.0 && !n.is_nan(),
            Value::String(s) => !s.is_empty(),
            Value::Array(_) | Value::Object(_) => true,
        }
    }

    /// An empty object.
    ///
    /// # Returns
    /// `{}`.
    pub fn object() -> Self {
        Value::Object(BTreeMap::new())
    }

    /// Sets a key of an object (no effect on other kinds).
    ///
    /// # Parameters:
    /// - `key`: the key.
    /// - `value`: the value.
    pub fn insert(&mut self, key: impl Into<String>, value: Value) {
        if let Value::Object(o) = self {
            o.insert(key.into(), value);
        }
    }

    /// Builder form of [`Value::insert`].
    ///
    /// # Parameters:
    /// - `key`: the key.
    /// - `value`: the value.
    ///
    /// # Returns
    /// The object with the key set.
    pub fn with(mut self, key: impl Into<String>, value: Value) -> Self {
        self.insert(key, value);
        self
    }

    /// Looks a key up in an object, ignoring case as expressions do (an
    /// exact match wins).
    ///
    /// # Parameters:
    /// - `key`: the key.
    ///
    /// # Returns
    /// The value, or `None` when this is not an object or has no such key.
    pub fn get(&self, key: &str) -> Option<&Value> {
        let Value::Object(o) = self else { return None };
        o.get(key).or_else(|| {
            o.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v)
        })
    }

    /// The string, when this is a string.
    ///
    /// # Returns
    /// The string slice.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    /// The value converted to a string as expressions do: `null` is empty,
    /// booleans are `true`/`false`, integral numbers have no fraction,
    /// arrays and objects are `Array` and `Object`.
    ///
    /// # Returns
    /// The string.
    pub fn to_expr_string(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => Self::format_number(*n),
            Value::String(s) => s.clone(),
            Value::Array(_) => "Array".into(),
            Value::Object(_) => "Object".into(),
        }
    }

    /// Formats a number as expressions do.
    ///
    /// # Parameters:
    /// - `n`: the number.
    ///
    /// # Returns
    /// `NaN`, `Infinity`, `-Infinity`, an integer without fraction, or the
    /// shortest round-trip decimal.
    pub fn format_number(n: f64) -> String {
        if n.is_nan() {
            "NaN".into()
        } else if n.is_infinite() {
            if n > 0.0 {
                "Infinity".into()
            } else {
                "-Infinity".into()
            }
        } else if n.fract() == 0.0 && n.abs() < 1.0e15 {
            format!("{}", n as i64)
        } else {
            format!("{n}")
        }
    }

    /// The value converted to a number as expressions do: `null` is 0,
    /// booleans 1 or 0, strings parsed (empty is 0, hexadecimal with
    /// `0x`, anything else NaN), arrays and objects NaN.
    ///
    /// # Returns
    /// The number.
    pub fn to_number(&self) -> f64 {
        match self {
            Value::Null => 0.0,
            Value::Bool(b) => f64::from(u8::from(*b)),
            Value::Number(n) => *n,
            Value::String(s) => Self::parse_number(s.trim()).unwrap_or(f64::NAN),
            Value::Array(_) | Value::Object(_) => f64::NAN,
        }
    }

    /// Parses a number literal: decimal with optional sign, fraction and
    /// exponent, `0x` hexadecimal, `0o` octal, `Infinity`, `NaN`; the empty
    /// string is 0.
    ///
    /// # Parameters:
    /// - `s`: the text.
    ///
    /// # Returns
    /// The number, or `None` when the text is not one.
    pub fn parse_number(s: &str) -> Option<f64> {
        if s.is_empty() {
            return Some(0.0);
        }
        let (neg, body) = match s.as_bytes()[0] {
            b'-' => (true, &s[1..]),
            b'+' => (false, &s[1..]),
            _ => (false, s),
        };
        let v = if let Some(h) = body.strip_prefix("0x") {
            u64::from_str_radix(h, 16).ok()? as f64
        } else if let Some(o) = body.strip_prefix("0o") {
            u64::from_str_radix(o, 8).ok()? as f64
        } else if body == "Infinity" {
            f64::INFINITY
        } else if body == "NaN" {
            f64::NAN
        } else {
            let ok = !body.is_empty()
                && body
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'))
                && body.as_bytes()[0] != b'+'
                && body.as_bytes()[0] != b'-';
            if !ok {
                return None;
            }
            body.parse::<f64>().ok()?
        };
        Some(if neg { -v } else { v })
    }

    /// Compact JSON text of the value (for job names and `toJSON` on
    /// arrays and objects inside a matrix suffix).
    ///
    /// # Returns
    /// The JSON text.
    pub fn to_compact_json(&self) -> String {
        self.to_json().to_string()
    }

    /// Whether two values are equal as expressions compare them: values of
    /// different kinds are compared as numbers, strings ignore case,
    /// arrays and objects are never equal to each other.
    ///
    /// # Parameters:
    /// - `other`: the other value.
    ///
    /// # Returns
    /// Whether they are equal.
    pub fn loose_eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::String(a), Value::String(b)) => a.to_lowercase() == b.to_lowercase(),
            (Value::Array(_) | Value::Object(_), _) | (_, Value::Array(_) | Value::Object(_)) => {
                false
            }
            _ => self.to_number() == other.to_number(),
        }
    }

    /// Deep structural equality, with case-insensitive strings (used by
    /// matrix `include` and `exclude`).
    ///
    /// # Parameters:
    /// - `other`: the other value.
    ///
    /// # Returns
    /// Whether the values match.
    pub fn deep_eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.deep_eq(y))
            }
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(k, v)| other.get(k).is_some_and(|w| v.deep_eq(w)))
            }
            (Value::String(a), Value::String(b)) => a.to_lowercase() == b.to_lowercase(),
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Null, Value::Null) => true,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_data_shapes() {
        let v = Value::object()
            .with("a", Value::Array(vec![Value::Number(1.0), Value::Null]))
            .with("b", Value::Bool(true));
        assert_eq!(
            v.to_context_data(),
            serde_json::json!({"t":2,"d":[{"k":"a","v":{"t":1,"a":[1,null]}},{"k":"b","v":true}]})
        );
    }

    #[test]
    fn conversions() {
        assert_eq!(Value::format_number(3.0), "3");
        assert_eq!(Value::format_number(1.5), "1.5");
        assert_eq!(Value::String("0x10".into()).to_number(), 16.0);
        assert_eq!(Value::String(" 12 ".into()).to_number(), 12.0);
        assert!(Value::String("abc".into()).to_number().is_nan());
        assert_eq!(Value::String(String::new()).to_number(), 0.0);
        assert!(Value::String("a".into()).loose_eq(&Value::String("A".into())));
        assert!(Value::Bool(true).loose_eq(&Value::Number(1.0)));
        assert!(Value::Null.loose_eq(&Value::Number(0.0)));
        assert!(!Value::object().loose_eq(&Value::object()));
        assert!(Value::object().with("Os", Value::Null).get("os").is_some());
    }
}
