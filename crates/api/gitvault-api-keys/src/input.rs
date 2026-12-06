//! Request input: JSON bodies, OpenAPI request validation
//! (`lib/open_api/validation`) and the `gpg-key` `delete` JSON schema.

use serde_json::{Map, Value};

/// Why a body was refused before reaching the handler logic.
#[derive(Debug, PartialEq, Eq)]
pub enum InputError {
    /// 400 "Problems parsing JSON" (input_dependency.rb:177-178).
    Parse,
    /// 422 "Invalid request.\n\n<errors>".
    Invalid(String),
}

/// `receive`: a blank body is `None`; malformed JSON is an error.
pub fn parse(raw: &[u8]) -> Result<Option<Value>, InputError> {
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    serde_json::from_slice(raw).map(Some).map_err(|_| InputError::Parse)
}

/// The data as a hash; anything else is `{}` (`receive_with_*` tail).
pub fn object(v: Option<Value>) -> Map<String, Value> {
    match v {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

/// Ruby `inspect` of a decoded JSON value (Ruby 3.4+ hash syntax).
pub fn inspect(v: &Value) -> String {
    match v {
        Value::Null => "nil".into(),
        Value::String(s) => Value::String(s.clone()).to_string(),
        Value::Array(a) => format!("[{}]", a.iter().map(inspect).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => {
            if m.is_empty() {
                return "{}".into();
            }
            let parts: Vec<String> = m.iter().map(|(k, v)| format!("{} => {}", Value::String(k.clone()), inspect(v))).collect();
            format!("{{{}}}", parts.join(", "))
        }
        other => other.to_string(),
    }
}

/// The attribute value ActiveRecord would store for a string column: the
/// string, or the value's text; `nil` stays `None`.
pub fn value_to_s(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// A pattern's source text and its matcher.
pub type Pattern = (&'static str, fn(&str) -> bool);

/// A property of an OpenAPI request schema.
pub struct Prop {
    pub name: &'static str,
    /// `pattern:`, checked against each line start like Ruby's `^`.
    pub pattern: Option<Pattern>,
}

/// `SchemaValidator#validate_data` for an object schema whose properties are
/// strings: properties first (in schema order), then `required`.
pub fn openapi(data: Option<&Value>, props: &[Prop], required: &[&str]) -> Result<(), InputError> {
    let mut errors = Vec::new();
    match data {
        None | Some(Value::Null) => errors.push("Invalid input: data cannot be null.".to_owned()),
        Some(Value::Object(m)) => {
            for p in props {
                let Some(v) = m.get(p.name) else { continue };
                match v {
                    Value::Null => errors.push(format!("Invalid property /{}: data cannot be null.", p.name)),
                    Value::String(s) => {
                        if let Some((text, check)) = p.pattern {
                            if !check(s) {
                                errors.push(format!("Invalid property /{}: {s} does not match `{text}`.", p.name));
                            }
                        }
                    }
                    other => errors.push(format!("Invalid property /{}: `{}` is not of type `string`.", p.name, inspect(other))),
                }
            }
            let missing: Vec<&str> = required.iter().copied().filter(|k| !m.contains_key(*k)).collect();
            if !missing.is_empty() {
                let s = if missing.len() == 1 { "" } else { "s" };
                errors.push(format!("Invalid input: object is missing required key{s}: {}.", missing.join(", ")));
            }
        }
        Some(other) => errors.push(format!("Invalid input: `{}` is not of type `object`.", inspect(other))),
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(InputError::Invalid(errors.join("\n")))
    }
}

/// `create-ssh-signing-key-for-authenticated-user.yaml` `key.pattern`.
pub const SIGNING_KEY_PATTERN: &str =
    "/^ssh-(rsa|dss|ed25519) |^ecdsa-sha2-nistp(256|384|521) |^(sk-ssh-ed25519|sk-ecdsa-sha2-nistp256)@openssh.com /";

/// The pattern above; `^` matches at the start of any line, `.` any char.
pub fn signing_key_pattern(s: &str) -> bool {
    const PREFIXES: [&str; 6] =
        ["ssh-rsa ", "ssh-dss ", "ssh-ed25519 ", "ecdsa-sha2-nistp256 ", "ecdsa-sha2-nistp384 ", "ecdsa-sha2-nistp521 "];
    s.split('\n').any(|line| {
        PREFIXES.iter().any(|p| line.starts_with(p)) || {
            ["sk-ssh-ed25519@openssh", "sk-ecdsa-sha2-nistp256@openssh"].iter().any(|p| {
                line.strip_prefix(p).is_some_and(|rest| {
                    let mut c = rest.chars();
                    c.next().is_some_and(|ch| ch != '\n') && c.as_str().starts_with("com ")
                })
            })
        }
    })
}

/// `gpg-key.json` `delete` (`{"type": ["null", "object"], "additionalProperties": false}`),
/// with `json_schema` gem messages.
pub fn gpg_delete_schema(data: Option<&Value>) -> Result<(), InputError> {
    match data {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(m)) if m.is_empty() => Ok(()),
        Some(Value::Object(m)) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let quoted: Vec<String> = keys.iter().map(|k| Value::String((*k).clone()).to_string()).collect();
            let msg = if quoted.len() == 1 {
                format!("{} is not a permitted key.", quoted[0])
            } else {
                format!("{} are not permitted keys.", quoted.join(", "))
            };
            Err(InputError::Invalid(msg))
        }
        Some(other) => Err(InputError::Invalid(format!("For 'properties', {} is not a null or object.", inspect(other)))),
    }
}

/// `int_id_param!`: Ruby `String#to_i` (leading digits, else 0).
pub fn int_id(s: &str) -> u64 {
    let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validation_messages() {
        let props = [Prop { name: "key", pattern: Some((SIGNING_KEY_PATTERN, signing_key_pattern)) }, Prop { name: "title", pattern: None }];
        assert_eq!(openapi(None, &props, &["key"]), Err(InputError::Invalid("Invalid input: data cannot be null.".into())));
        assert_eq!(
            openapi(Some(&json!({"title": 5})), &props, &["key"]),
            Err(InputError::Invalid(
                "Invalid property /title: `5` is not of type `string`.\nInvalid input: object is missing required key: key.".into()
            ))
        );
        assert_eq!(
            openapi(Some(&json!({"key": "nope"})), &props, &["key"]),
            Err(InputError::Invalid(format!("Invalid property /key: nope does not match `{SIGNING_KEY_PATTERN}`.")))
        );
        assert!(openapi(Some(&json!({"key": "x\nssh-ed25519 AAA"})), &props, &["key"]).is_ok());
        assert!(signing_key_pattern("sk-ssh-ed25519@openssh.com AAA"));
        assert_eq!(inspect(&json!([1, "a", null, {"k": true}])), r#"[1, "a", nil, {"k" => true}]"#);
        assert_eq!(int_id("12abc"), 12);
        assert_eq!(int_id("abc"), 0);
        assert_eq!(gpg_delete_schema(Some(&json!({"b": 1, "a": 2}))), Err(InputError::Invalid(r#""a", "b" are not permitted keys."#.into())));
    }
}
