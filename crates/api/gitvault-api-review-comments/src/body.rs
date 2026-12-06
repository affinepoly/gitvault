//! Request bodies and their schema checks (`receive_with_schema`,
//! app/api/app/input_dependency.rb:207-231) for
//! `schemas/v3/schemas/pull-request-review-comment.json` (`create-legacy`,
//! `create-reply`), `comment.json` (`update-for-pull`, `delete-for-pull`)
//! and `reaction.json` (`create-for-pr-review-comment-legacy`, `delete`).
//!
//! Messages follow the `json_schema` gem (strict mode, every error), joined
//! under `Invalid request.` (error_dependency.rb:176). For `oneOf`,
//! `ApiSchema::ValidationResult` appends every branch's errors after the
//! `oneOf` message (lib/api_schema/resource.rb:135-145).
//!
//! The `For '<fragment>'` prefix of type errors names the `$ref`'d
//! definition (`#/definitions/<name>`); for a link schema itself it is
//! written `properties`, as `gitvault-api-webhooks` does.

use serde_json::Value;

use crate::serial::Fail;

/// Ruby `inspect` for a JSON value.
fn inspect(v: &Value) -> String {
    match v {
        Value::Null => "nil".into(),
        other => other.to_string(),
    }
}

/// Ruby `to_s` for a JSON value (enum messages interpolate the raw value).
fn to_s(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// `receive`: blank is `nil`; malformed JSON is 400 (input_dependency.rb:161-179).
pub fn parse(raw: &[u8]) -> Result<Value, Fail> {
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Null);
    }
    serde_json::from_slice(raw).map_err(|_| Fail::new(400, "Problems parsing JSON"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ty {
    Str,
    Int,
    Num,
    Any,
}

struct Prop {
    name: &'static str,
    ty: Ty,
    one_of: Option<&'static [&'static str]>,
}

const fn p(name: &'static str, ty: Ty) -> Prop {
    Prop { name, ty, one_of: None }
}

const SIDES: &[&str] = &["LEFT", "RIGHT"];
const SUBJECT_TYPES: &[&str] = &["line", "file"];
const CONTENTS: &[&str] = &["+1", "-1", "laugh", "confused", "heart", "hooray", "rocket", "eyes"];

struct Schema {
    props: &'static [Prop],
    required: &'static [&'static str],
    closed: bool,
}

fn type_ok(v: &Value, t: Ty) -> bool {
    match t {
        Ty::Str => v.is_string(),
        Ty::Int => v.is_i64() || v.is_u64(),
        Ty::Num => v.is_number(),
        Ty::Any => true,
    }
}

fn type_name(t: Ty) -> &'static str {
    match t {
        Ty::Str => "a string",
        Ty::Int => "an integer",
        Ty::Num => "a number",
        Ty::Any => "a value",
    }
}

fn quoted_list(items: &[&str]) -> String {
    format!("[{}]", items.iter().map(|s| format!("{s:?}")).collect::<Vec<_>>().join(", "))
}

/// `validate_data` for one object schema: type, `additionalProperties`,
/// `properties` (enum before type), `required`.
fn check(data: &Value, s: &Schema) -> Vec<String> {
    let Value::Object(m) = data else {
        return vec![format!("For 'properties', {} is not an object.", inspect(data))];
    };
    let mut errs = Vec::new();
    if s.closed {
        let mut extra: Vec<&String> = m.keys().filter(|k| !s.props.iter().any(|p| p.name == k.as_str())).collect();
        extra.sort();
        match extra.as_slice() {
            [] => {}
            [one] => errs.push(format!("{one:?} is not a permitted key.")),
            many => errs.push(format!(
                "{} are not permitted keys.",
                many.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>().join(", ")
            )),
        }
    }
    for prop in s.props {
        let Some(v) = m.get(prop.name) else { continue };
        if let Some(allowed) = prop.one_of {
            if !v.as_str().is_some_and(|x| allowed.contains(&x)) {
                errs.push(format!("{} is not a member of {}.", to_s(v), quoted_list(allowed)));
            }
        }
        if !type_ok(v, prop.ty) {
            errs.push(format!("For '#/definitions/{}', {} is not {}.", prop.name, inspect(v), type_name(prop.ty)));
        }
    }
    let mut missing: Vec<&str> = s.required.iter().copied().filter(|r| !m.contains_key(*r)).collect();
    missing.sort();
    match missing.as_slice() {
        [] => {}
        [one] => errs.push(format!("\"{one}\" wasn't supplied.")),
        many => errs.push(format!(
            "{} weren't supplied.",
            many.iter().map(|k| format!("\"{k}\"")).collect::<Vec<_>>().join(", ")
        )),
    }
    errs
}

fn result(errs: Vec<String>) -> Result<(), Fail> {
    if errs.is_empty() {
        Ok(())
    } else {
        Err(Fail::invalid(&errs))
    }
}

const CREATE_BRANCHES: [Schema; 5] = [
    // {body, positioning}
    Schema { props: &[p("body", Ty::Str), p("positioning", Ty::Any)], required: &["body", "positioning"], closed: false },
    // {body, commit_id, path, position}
    Schema {
        props: &[p("body", Ty::Str), p("commit_id", Ty::Str), p("path", Ty::Str), p("position", Ty::Int)],
        required: &["body", "commit_id", "path", "position"],
        closed: false,
    },
    // {body, in_reply_to}
    Schema { props: &[p("body", Ty::Str), p("in_reply_to", Ty::Num)], required: &["body", "in_reply_to"], closed: false },
    // {body, commit_id, path, start_line, start_side, line, side}
    Schema {
        props: &[
            p("body", Ty::Str),
            p("commit_id", Ty::Str),
            p("path", Ty::Str),
            p("start_line", Ty::Int),
            Prop { name: "start_side", ty: Ty::Str, one_of: Some(SIDES) },
            p("line", Ty::Int),
            Prop { name: "side", ty: Ty::Str, one_of: Some(SIDES) },
        ],
        required: &["body", "commit_id", "path", "line"],
        closed: true,
    },
    // {body, commit_id, path, subject_type, side}
    Schema {
        props: &[
            p("body", Ty::Str),
            p("commit_id", Ty::Str),
            p("path", Ty::Str),
            Prop { name: "subject_type", ty: Ty::Str, one_of: Some(SUBJECT_TYPES) },
            Prop { name: "side", ty: Ty::Str, one_of: Some(SIDES) },
        ],
        required: &["body", "commit_id", "path", "subject_type"],
        closed: true,
    },
];

/// `pull-request-review-comment.json` `create-legacy`: exactly one `oneOf`
/// branch must match. `positioning` is only checked for presence (its own
/// `oneOf` is not ported).
pub fn check_create(data: &Value) -> Result<(), Fail> {
    let branch_errors: Vec<Vec<String>> = CREATE_BRANCHES.iter().map(|s| check(data, s)).collect();
    let valid = branch_errors.iter().filter(|e| e.is_empty()).count();
    if valid == 1 {
        return Ok(());
    }
    let head = if valid == 0 {
        "No subschema in \"oneOf\" matched."
    } else {
        "More than one subschema in \"oneOf\" matched."
    };
    let mut errs = vec![head.to_owned()];
    errs.extend(branch_errors.into_iter().flatten());
    result(errs)
}

/// `create-reply`: `{body}` only.
pub fn check_reply(data: &Value) -> Result<(), Fail> {
    const PROPS: &[Prop] = &[p("body", Ty::Str)];
    result(check(data, &Schema { props: PROPS, required: &["body"], closed: true }))
}

/// `comment.json` `update-for-pull`: `{body}` only.
pub fn check_update(data: &Value) -> Result<(), Fail> {
    check_reply(data)
}

/// `reaction.json` `create-for-pr-review-comment-legacy`.
pub fn check_reaction(data: &Value) -> Result<(), Fail> {
    const PROPS: &[Prop] = &[Prop { name: "content", ty: Ty::Str, one_of: Some(CONTENTS) }];
    result(check(data, &Schema { props: PROPS, required: &["content"], closed: false }))
}

/// `reaction.json` `delete`: `null` or an empty object.
pub fn check_reaction_delete(data: &Value) -> Result<(), Fail> {
    match data {
        Value::Null => Ok(()),
        Value::Object(_) => result(check(data, &Schema { props: &[], required: &[], closed: true })),
        other => result(vec![format!("For 'properties', {} is not a null or object.", inspect(other))]),
    }
}

/// `int_id_param!`: a positive decimal id, else `None` (a 404).
pub fn int_id(s: &str) -> Option<u64> {
    s.parse::<u64>().ok().filter(|n| *n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn msg(r: Result<(), Fail>) -> String {
        r.unwrap_err().message
    }

    #[test]
    fn create_branches() {
        assert!(check_create(&json!({"body": "x", "commit_id": "a", "path": "p", "line": 2})).is_ok());
        assert!(check_create(&json!({"body": "x", "commit_id": "a", "path": "p", "position": 2})).is_ok());
        assert!(check_create(&json!({"body": "x", "in_reply_to": 4})).is_ok());
        assert!(check_create(&json!({"body": "x", "commit_id": "a", "path": "p", "subject_type": "file"})).is_ok());
        let m = msg(check_create(&json!({"body": "x"})));
        assert!(m.starts_with("Invalid request.\n\nNo subschema in \"oneOf\" matched.\n\"positioning\" wasn't supplied.\n"));
        assert!(m.contains("\"commit_id\", \"line\", \"path\" weren't supplied."));
        let m = msg(check_create(&json!({"body": "x", "commit_id": "a", "path": "p", "line": 2, "side": "UP"})));
        assert!(m.contains("UP is not a member of [\"LEFT\", \"RIGHT\"]."), "{m}");
        let m = msg(check_create(&json!({"body": "x", "commit_id": "a", "path": "p", "position": 1, "in_reply_to": 1})));
        assert!(m.starts_with("Invalid request.\n\nMore than one subschema in \"oneOf\" matched."), "{m}");
    }

    #[test]
    fn simple_schemas() {
        assert_eq!(msg(check_update(&json!({}))), "Invalid request.\n\n\"body\" wasn't supplied.");
        assert_eq!(
            msg(check_update(&json!({"body": 1, "x": 2}))),
            "Invalid request.\n\n\"x\" is not a permitted key.\nFor '#/definitions/body', 1 is not a string."
        );
        assert_eq!(
            msg(check_reaction(&json!({"content": "smile"}))),
            "Invalid request.\n\nsmile is not a member of [\"+1\", \"-1\", \"laugh\", \"confused\", \"heart\", \"hooray\", \"rocket\", \"eyes\"]."
        );
        assert!(check_reaction_delete(&Value::Null).is_ok());
        assert_eq!(msg(check_reaction_delete(&json!({"a": 1}))), "Invalid request.\n\n\"a\" is not a permitted key.");
    }
}
