//! Request input: JSON bodies and the `protected-branch.json` schema checks
//! (`app/api/schemas/v3/schemas/protected-branch.json`), with `json_schema`
//! gem messages (`validator.rb`) joined under `Invalid request.` by
//! `deliver_schema_validation_error!`, and query strings.
//!
//! Nested `anyOf` failures report `No subschema in "anyOf" matched.` and the
//! leaf type errors; the gem also lists the `allOf` and `null` branch
//! errors, which are not reproduced word for word.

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

/// `receive`: a blank body is `None`; malformed JSON is 400.
pub fn parse(raw: &[u8]) -> Result<Option<Value>, Fail> {
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    serde_json::from_slice(raw).map(Some).map_err(|_| Fail::new(400, "Problems parsing JSON"))
}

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

/// Schemas `{"type": ["null", "object"], "additionalProperties": false}`
/// (`enable-admin-enforcement`, `enable-required-signatures`).
pub fn check_empty(raw: &[u8]) -> Result<(), Fail> {
    match parse(raw)? {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(m)) => match permitted_keys(m.keys().collect()) {
            None => Ok(()),
            Some(msg) => Err(Fail::invalid(&[msg])),
        },
        Some(other) => Err(Fail::invalid(&[format!("For 'properties', {} is not a null or object.", inspect(&other))])),
    }
}

/// The body of a `skip_validation: true` delete: JSON must parse.
pub fn check_parses(raw: &[u8]) -> Result<(), Fail> {
    parse(raw).map(|_| ())
}

#[derive(Clone, Copy)]
enum Ty {
    Bool,
    Str,
    Int,
    StrArray,
    Obj,
}

fn ty_ok(v: &Value, t: Ty) -> bool {
    match t {
        Ty::Bool => v.is_boolean(),
        Ty::Str => v.is_string(),
        Ty::Int => v.is_i64() || v.is_u64(),
        Ty::StrArray => v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
        Ty::Obj => v.is_object(),
    }
}

fn ty_name(t: Ty) -> &'static str {
    match t {
        Ty::Bool => "a boolean",
        Ty::Str => "a string",
        Ty::Int => "an integer",
        Ty::StrArray => "an array",
        Ty::Obj => "an object",
    }
}

fn type_error(path: &str, v: &Value, t: Ty) -> String {
    if let (Ty::StrArray, Some(a)) = (t, v.as_array()) {
        if let Some(bad) = a.iter().find(|x| !x.is_string()) {
            return format!("For '{path}', {} is not a string.", inspect(bad));
        }
    }
    format!("For '{path}', {} is not {}.", inspect(v), ty_name(t))
}

/// Type checks of an object's properties; missing ones are fine.
fn props(obj: &Body, base: &str, spec: &[(&str, Ty)], errs: &mut Vec<String>) {
    for (k, t) in spec {
        if let Some(v) = obj.get(*k) {
            if !ty_ok(v, *t) {
                errs.push(type_error(&format!("{base}/{k}"), v, *t));
            }
        }
    }
}

fn actors(obj: &Body, base: &str, errs: &mut Vec<String>) {
    props(obj, base, &[("users", Ty::StrArray), ("teams", Ty::StrArray), ("apps", Ty::StrArray)], errs);
}

/// `definitions/required_status_checks`: `strict`, `contexts`, `checks`.
pub fn check_status_checks(obj: &Body, base: &str, errs: &mut Vec<String>) {
    props(obj, base, &[("strict", Ty::Bool), ("contexts", Ty::StrArray)], errs);
    if let Some(v) = obj.get("checks") {
        match v.as_array() {
            None => errs.push(type_error(&format!("{base}/checks"), v, Ty::StrArray)),
            Some(items) => {
                for item in items {
                    let Some(m) = item.as_object() else {
                        errs.push(format!("For '{base}/checks/items', {} is not an object.", inspect(item)));
                        continue;
                    };
                    props(m, &format!("{base}/checks/items"), &[("context", Ty::Str)], errs);
                    if let Some(a) = m.get("app_id") {
                        if !a.is_null() && !ty_ok(a, Ty::Int) {
                            errs.push(format!("For '{base}/checks/items/app_id', {} is not a null or integer.", inspect(a)));
                        }
                    }
                }
            }
        }
    }
}

/// `definitions/required_pull_request_reviews`.
pub fn check_reviews(obj: &Body, base: &str, errs: &mut Vec<String>) {
    props(
        obj,
        base,
        &[
            ("dismiss_stale_reviews", Ty::Bool),
            ("require_code_owner_reviews", Ty::Bool),
            ("required_approving_review_count", Ty::Int),
            ("dismissal_restrictions", Ty::Obj),
            ("bypass_pull_request_allowances", Ty::Obj),
        ],
        errs,
    );
    if let Some(n) = obj.get("required_approving_review_count").and_then(Value::as_i64) {
        if n > 6 {
            errs.push(format!("{n} must be less than or equal to 6."));
        } else if n < 0 {
            errs.push(format!("{n} must be greater than or equal to 0."));
        }
    }
    for k in ["dismissal_restrictions", "bypass_pull_request_allowances"] {
        if let Some(Value::Object(m)) = obj.get(k) {
            actors(m, &format!("{base}/{k}"), errs);
        }
    }
}

/// `anyOf: [<schema>, null]` for one property of the `protection` body.
fn nullable(obj: &Body, key: &str, check: impl Fn(&Value, &mut Vec<String>), errs: &mut Vec<String>) {
    let Some(v) = obj.get(key) else { return };
    if v.is_null() {
        return;
    }
    let mut sub = Vec::new();
    check(v, &mut sub);
    if !sub.is_empty() {
        errs.push("No subschema in \"anyOf\" matched.".into());
        errs.extend(sub);
    }
}

/// `protected-branch.json` `enable-legacy` (`#/definitions/protection`).
pub fn check_protection(raw: &[u8]) -> Result<Body, Fail> {
    let data = match parse(raw)? {
        Some(Value::Object(m)) => m,
        None => Body::new(),
        Some(other) => return Err(Fail::invalid(&[format!("For 'properties', {} is not an object.", inspect(&other))])),
    };
    let mut errs = Vec::new();
    let mut missing: Vec<&str> = ["required_status_checks", "restrictions", "enforce_admins", "required_pull_request_reviews"]
        .into_iter()
        .filter(|k| !data.contains_key(*k))
        .collect();
    missing.sort();
    if !missing.is_empty() {
        let verb = if missing.len() == 1 { "wasn't" } else { "weren't" };
        errs.push(format!("\"{}\" {verb} supplied.", missing.join("\", \"")));
    }
    nullable(
        &data,
        "required_status_checks",
        |v, e| match v.as_object() {
            None => e.push(type_error("properties/required_status_checks", v, Ty::Obj)),
            Some(m) => {
                check_status_checks(m, "properties/required_status_checks", e);
                let strict = m.contains_key("strict");
                if !(strict && (m.contains_key("contexts") ^ m.contains_key("checks"))) {
                    e.push("No subschema in \"oneOf\" matched.".into());
                }
            }
        },
        &mut errs,
    );
    nullable(
        &data,
        "required_pull_request_reviews",
        |v, e| match v.as_object() {
            None => e.push(type_error("properties/required_pull_request_reviews", v, Ty::Obj)),
            Some(m) => check_reviews(m, "properties/required_pull_request_reviews", e),
        },
        &mut errs,
    );
    for k in [
        "required_signatures",
        "enforce_admins",
        "required_linear_history",
        "allow_force_pushes",
        "allow_deletions",
        "required_conversation_resolution",
    ] {
        nullable(
            &data,
            k,
            |v, e| {
                if !v.is_boolean() {
                    e.push(type_error(&format!("properties/{k}"), v, Ty::Bool));
                }
            },
            &mut errs,
        );
    }
    nullable(
        &data,
        "restrictions",
        |v, e| match v.as_object() {
            None => e.push(type_error("properties/restrictions", v, Ty::Obj)),
            Some(m) => {
                actors(m, "properties/restrictions", e);
                let mut miss: Vec<&str> = ["teams", "users"].into_iter().filter(|k| !m.contains_key(*k)).collect();
                miss.sort();
                if !miss.is_empty() {
                    let verb = if miss.len() == 1 { "wasn't" } else { "weren't" };
                    e.push(format!("\"{}\" {verb} supplied.", miss.join("\", \"")));
                }
            }
        },
        &mut errs,
    );
    if errs.is_empty() {
        Ok(data)
    } else {
        Err(Fail::invalid(&errs))
    }
}

/// `update-required-status-checks-legacy`: `#/definitions/required_status_checks`.
pub fn check_status_checks_body(raw: &[u8]) -> Result<Body, Fail> {
    let data = object_or_empty(raw, "definitions/required_status_checks")?;
    let mut errs = Vec::new();
    check_status_checks(&data, "definitions/required_status_checks/properties", &mut errs);
    finish(data, errs)
}

/// `update-pull-request-review-enforcement-legacy`.
pub fn check_reviews_body(raw: &[u8]) -> Result<Body, Fail> {
    let data = object_or_empty(raw, "definitions/required_pull_request_reviews")?;
    let mut errs = Vec::new();
    check_reviews(&data, "definitions/required_pull_request_reviews/properties", &mut errs);
    finish(data, errs)
}

fn finish(data: Body, errs: Vec<String>) -> Result<Body, Fail> {
    if errs.is_empty() {
        Ok(data)
    } else {
        Err(Fail::invalid(&errs))
    }
}

fn object_or_empty(raw: &[u8], path: &str) -> Result<Body, Fail> {
    match parse(raw)? {
        Some(Value::Object(m)) => Ok(m),
        None => Ok(Body::new()),
        Some(other) => Err(Fail::invalid(&[format!("For '{path}', {} is not an object.", inspect(&other))])),
    }
}

/// A name list body: an array of strings, or `{"<key>": [...]}`
/// (`data.is_a?(Hash) ? data[key] : data`, `repository_branches.rb:468,744`).
/// The users and apps routes validate the bare array schema
/// (`definitions/users`, `definitions/apps`); both shapes are accepted here.
pub fn name_list(raw: &[u8], key: &str) -> Result<Vec<String>, Fail> {
    let v = parse(raw)?;
    let list = match &v {
        Some(Value::Object(m)) => m.get(key).cloned().unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => Value::Null,
    };
    match list {
        Value::Array(items) => {
            let mut out = Vec::new();
            for i in &items {
                match i.as_str() {
                    Some(s) => out.push(s.to_owned()),
                    None => {
                        return Err(Fail::invalid(&[format!("For 'definitions/{key}', {} is not a string.", inspect(i))]))
                    }
                }
            }
            Ok(out)
        }
        other => Err(Fail::invalid(&[format!("For 'definitions/{key}', {} is not an array.", inspect(&other))])),
    }
}

// ------------------------------------------------------------------ rulesets

/// OpenAPI request validation of the ruleset bodies (`receive_with_openapi`,
/// `operations/repos/create-repo-ruleset.yaml`; messages from
/// `lib/open_api/validation/*_error.rb`), top-level properties only: the
/// nested rule and condition shapes are checked by `ruleset::patch` with the
/// rule engine's messages. `create` requires `name` and `enforcement`.
pub fn check_ruleset_body(raw: &[u8], create: bool) -> Result<Body, Fail> {
    let v = parse(raw)?.unwrap_or(Value::Null);
    let Value::Object(m) = v else {
        return Err(Fail::new(422, format!("Invalid request.\n\nInvalid input: `{}` is not of type `object`.", inspect(&v))));
    };
    let mut errs = Vec::new();
    if create {
        let missing: Vec<&str> = ["name", "enforcement"].into_iter().filter(|k| !m.contains_key(*k)).collect();
        if !missing.is_empty() {
            let s = if missing.len() == 1 { "" } else { "s" };
            errs.push(format!("Invalid input: object is missing required key{s}: {}.", missing.join(", ")));
        }
    }
    let ty = |k: &str, ok: fn(&Value) -> bool, t: &str, errs: &mut Vec<String>| {
        if let Some(x) = m.get(k) {
            if !ok(x) {
                errs.push(format!("Invalid property /{k}: `{}` is not of type `{t}`.", inspect(x)));
                return false;
            }
        }
        true
    };
    let en = |k: &str, allowed: &[&str], errs: &mut Vec<String>| {
        if let Some(Value::String(s)) = m.get(k) {
            if !allowed.contains(&s.as_str()) {
                errs.push(format!(
                    "Invalid property /{k}: `{s}` is not a possible value. Must be one of the following: {}.",
                    allowed.join(", ")
                ));
            }
        }
    };
    ty("name", Value::is_string, "string", &mut errs);
    if ty("target", Value::is_string, "string", &mut errs) {
        en("target", &["branch", "tag", "push"], &mut errs);
    }
    if ty("enforcement", Value::is_string, "string", &mut errs) {
        en("enforcement", &["disabled", "active", "evaluate"], &mut errs);
    }
    ty("bypass_actors", Value::is_array, "array", &mut errs);
    ty("conditions", Value::is_object, "object", &mut errs);
    ty("rules", Value::is_array, "array", &mut errs);
    if errs.is_empty() {
        Ok(m)
    } else {
        Err(Fail::new(422, format!("Invalid request.\n\n{}", errs.join("\n"))))
    }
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

pub fn form_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match (char::from(b[i + 1]).to_digit(16), char::from(b[i + 2]).to_digit(16)) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `parse_bool`: `true`/`1` and `false`/`0`; anything else is `None`.
pub fn parse_bool(s: Option<&str>) -> Option<bool> {
    match s? {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// `int_id_param!`: a positive decimal id.
pub fn int_id(s: &str) -> Option<u64> {
    s.parse::<u64>().ok().filter(|n| *n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protection_requires_the_four_keys() {
        let e = check_protection(b"{\"enforce_admins\": true}").unwrap_err();
        assert_eq!(
            e.message,
            "Invalid request.\n\n\"required_pull_request_reviews\", \"required_status_checks\", \"restrictions\" weren't supplied."
        );
        let e = check_protection(b"{\"enforce_admins\": \"y\", \"restrictions\": null, \"required_status_checks\": null, \"required_pull_request_reviews\": null}").unwrap_err();
        assert_eq!(
            e.message,
            "Invalid request.\n\nNo subschema in \"anyOf\" matched.\nFor 'properties/enforce_admins', \"y\" is not a boolean."
        );
    }

    #[test]
    fn name_lists_take_both_shapes() {
        assert_eq!(name_list(b"[\"a\"]", "users").unwrap(), vec!["a"]);
        assert_eq!(name_list(b"{\"users\": [\"b\"]}", "users").unwrap(), vec!["b"]);
        assert!(name_list(b"{\"users\": 1}", "users").is_err());
    }
}
