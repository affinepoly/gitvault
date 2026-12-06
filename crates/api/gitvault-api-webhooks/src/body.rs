//! Request input: JSON bodies, the `hook.json` / `hook-config.json` schema
//! checks (`app/api/schemas/v3/schemas`), and query validation.
//!
//! Schema messages follow the `json_schema` gem used by
//! `Api::V3SchemaCollection` (`lib/api_schema/resource.rb:149`), joined under
//! `Invalid request.` by `deliver_schema_validation_error!`.

use serde_json::{Map, Value};

use crate::serial::Fail;

pub type Body = Map<String, Value>;

/// Ruby `inspect` for a JSON value (strings quoted, `nil` for null).
pub fn inspect(v: &Value) -> String {
    match v {
        Value::Null => "nil".into(),
        other => other.to_string(),
    }
}

/// `receive`: a blank body is `{}`; malformed JSON is 400.
pub fn parse(raw: &[u8]) -> Result<Option<Value>, Fail> {
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    serde_json::from_slice(raw).map(Some).map_err(|_| Fail::new(400, "Problems parsing JSON"))
}

/// `receive(Hash)` (`input_dependency.rb:161-179`): the body must be an object.
pub fn parse_hash(raw: &[u8]) -> Result<Body, Fail> {
    match parse(raw)? {
        Some(Value::Object(m)) => Ok(m),
        _ => Err(Fail::new(400, "Body should be a JSON object")),
    }
}

/// A body that may be missing, null or an object; anything else becomes `{}`
/// when `strict` is false (`receive_with_schema` with `skip_validation`).
pub fn parse_object(raw: &[u8], strict: bool) -> Result<Body, Fail> {
    match parse(raw)? {
        None | Some(Value::Null) => Ok(Body::new()),
        Some(Value::Object(m)) => Ok(m),
        Some(other) if strict => Err(Fail::invalid(&[format!("For 'properties', {} is not an object.", inspect(&other))])),
        Some(_) => Ok(Body::new()),
    }
}

/// `additionalProperties: false` (`json_schema` gem): sorted, quoted keys.
fn permitted_keys(mut extra: Vec<&String>) -> Option<String> {
    extra.sort();
    match extra.as_slice() {
        [] => None,
        [one] => Some(format!("{one:?} is not a permitted key.")),
        many => Some(format!(
            "{} are not permitted keys.",
            many.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>().join(", ")
        )),
    }
}

#[derive(Clone, Copy)]
pub enum Ty {
    Str,
    Obj,
    StrArray,
    Bool,
}

fn type_ok(v: &Value, t: Ty) -> bool {
    match t {
        Ty::Str => v.is_string(),
        Ty::Obj => v.is_object(),
        Ty::Bool => v.is_boolean(),
        Ty::StrArray => v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
    }
}

fn type_name(t: Ty) -> &'static str {
    match t {
        Ty::Str => "a string",
        Ty::Obj => "an object",
        Ty::Bool => "a boolean",
        Ty::StrArray => "an array",
    }
}

/// Checks property types. With `closed`, other keys are refused
/// (`additionalProperties: false`).
pub fn check(body: &Body, props: &[(&str, Ty)], closed: bool) -> Result<(), Fail> {
    let mut errs = Vec::new();
    if closed {
        errs.extend(permitted_keys(body.keys().filter(|k| !props.iter().any(|(p, _)| p == k)).collect()));
    }
    for (name, t) in props {
        if let Some(v) = body.get(*name) {
            if let (Ty::StrArray, Some(a)) = (t, v.as_array()) {
                if let Some(bad) = a.iter().find(|x| !x.is_string()) {
                    errs.push(format!("For 'properties/{name}', {} is not a string.", inspect(bad)));
                }
            } else if !type_ok(v, *t) {
                errs.push(format!("For 'properties/{name}', {} is not {}.", inspect(v), type_name(*t)));
            }
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(Fail::invalid(&errs))
    }
}

/// `hook.json` `create-legacy` (POST /repositories/{id}/hooks).
pub const CREATE: &[(&str, Ty)] = &[("name", Ty::Str), ("config", Ty::Obj), ("events", Ty::StrArray), ("active", Ty::Bool)];
/// `hook.json` `update` (PATCH/POST /repositories/{id}/hooks/{hook_id}).
pub const UPDATE: &[(&str, Ty)] = &[
    ("config", Ty::Obj),
    ("events", Ty::StrArray),
    ("add_events", Ty::StrArray),
    ("remove_events", Ty::StrArray),
    ("active", Ty::Bool),
];
/// `hook-config.json` `update`.
pub const CONFIG: &[(&str, Ty)] =
    &[("url", Ty::Str), ("content_type", Ty::Str), ("secret", Ty::Str), ("insecure_ssl", Ty::Str)];

/// `hook-config.json` `update`: the types, and `url` must be a URI
/// (`format: uri`, `lib/open_api/validation/schema_validator.rb:120`).
pub fn check_config(body: &Body) -> Result<(), Fail> {
    check(body, CONFIG, true)?;
    if let Some(Value::String(u)) = body.get("url") {
        if !looks_like_uri(u) {
            return Err(Fail::invalid(&[format!("For 'properties/url', {u:?} is not a valid uri.")]));
        }
    }
    Ok(())
}

/// RFC 3986 absolute URI: a scheme, then no whitespace.
fn looks_like_uri(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once(':') else { return false };
    scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        && !rest.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// `Array(x)`: nil is empty, an array is itself, anything else one element.
pub fn ruby_array(v: Option<&Value>) -> Vec<String> {
    match v {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a.iter().map(value_to_s).collect(),
        Some(other) => vec![value_to_s(other)],
    }
}

/// `to_s`.
pub fn value_to_s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// `HookConfigAttribute#massage_config_value` then `to_s`
/// (`hook_config_attribute.rb:77-90,107`): booleans are `"1"` / `"0"`.
pub fn config_value(v: &Value) -> String {
    match v {
        Value::Bool(true) => "1".into(),
        Value::Bool(false) => "0".into(),
        other => value_to_s(other),
    }
}

/// `disallow_package_v2` (`app/api/app/package_v2_api_check.rb:5`).
pub fn disallow_package_v2(events: &[String]) -> Result<(), Fail> {
    if events.iter().any(|e| e == "package_v2") {
        return Err(Fail::new(
            422,
            "As of June 2021, the `package_v2` event can no longer be subscribed to. Please use the `package` event instead.",
        ));
    }
    Ok(())
}

// ------------------------------------------------------------------ queries

/// Decoded query pairs, last value wins (Rack).
pub fn query_pairs(raw: Option<&str>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for pair in raw.unwrap_or("").split('&').filter(|s| !s.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let (k, v) = (form_decode(k), form_decode(v));
        match out.iter_mut().find(|(ek, _)| *ek == k) {
            Some(e) => e.1 = v,
            None => out.push((k, v)),
        }
    }
    out
}

fn form_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match (char::from(b[i + 1]).to_digit(16), char::from(b[i + 2]).to_digit(16)) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 2;
                    }
                    _ => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn all(s: &str, f: impl Fn(char) -> bool) -> bool {
    !s.is_empty() && s.chars().all(f)
}

/// `hook.json` `deliveries` query schema (`ensure_data_satisfies_schema!`,
/// `repository_hooks.rb:274`).
pub fn check_deliveries_query(q: &[(String, String)]) -> Result<(), Fail> {
    const KEYS: [&str; 10] =
        ["since", "until", "per_page", "status", "status_code", "events", "is_redelivery", "guid", "repo_id", "cursor"];
    let mut errs = Vec::new();
    let extra: Vec<&String> = q.iter().map(|(k, _)| k).filter(|k| !KEYS.contains(&k.as_str())).collect();
    errs.extend(permitted_keys(extra));
    let digits = |s: &str| all(s, |c| c.is_ascii_digit());
    for (k, v) in q {
        let bad_pattern = |pat: &str| format!("For 'properties/{k}', {v:?} does not match /{pat}/.");
        match k.as_str() {
            "per_page" if !digits(v) => errs.push(bad_pattern("^\\d+$")),
            "repo_id" if !digits(v) => errs.push(bad_pattern("^\\d+$")),
            "status" if v != "failure" && v != "success" => {
                errs.push(format!("For 'properties/status', {v:?} is not a member of [\"failure\", \"success\"]."))
            }
            "is_redelivery" if v != "true" && v != "false" => {
                errs.push(format!("For 'properties/is_redelivery', {v:?} is not a member of [\"true\", \"false\"]."))
            }
            "status_code"
                if !(v.len() == 3
                    && matches!(v.as_bytes()[0], b'1'..=b'5')
                    && v.bytes().skip(1).all(|c| c.is_ascii_digit())) =>
            {
                errs.push(bad_pattern("^[1-5][0-9]{2}$"))
            }
            "cursor" if !all(v, |c| c.is_ascii_alphanumeric() || c == '_') => errs.push(bad_pattern("^[A-Za-z0-9_]+$")),
            "guid" if !is_guid(v) => errs.push(bad_pattern(
                "^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$",
            )),
            _ => {}
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(Fail::invalid(&errs))
    }
}

fn is_guid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.len() == 5
        && parts.iter().zip([8, 4, 4, 4, 12]).all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// `hook.json` `delivery` query schema: only `include_payload`, `true` or `false`.
pub fn check_delivery_query(q: &[(String, String)]) -> Result<(), Fail> {
    let mut errs = Vec::new();
    let extra: Vec<&String> = q.iter().map(|(k, _)| k).filter(|k| *k != "include_payload").collect();
    errs.extend(permitted_keys(extra));
    if let Some((_, v)) = q.iter().find(|(k, _)| k == "include_payload") {
        if v != "true" && v != "false" {
            errs.push(format!("For 'properties/include_payload', {v:?} is not a member of [\"true\", \"false\"]."));
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(Fail::invalid(&errs))
    }
}

/// `int_id_param!`: a positive decimal id, else `None` (a 404).
pub fn int_id(s: &str) -> Option<u64> {
    s.parse::<u64>().ok().filter(|n| *n > 0)
}
