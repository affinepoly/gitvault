//! Rule and condition parameter schemas, ported from the legacy
//! `RuleEngine::ParameterSchema` classes
//! (`packages/branch_protections/app/models/rule_engine/parameter_schema/{object,field,array}.rb`)
//! with their validation messages, and the parameter schemas of the rules
//! and conditions this port accepts.
//!
//! Only fields visible without feature flags are modelled; internal fields
//! (`internal: true`) are left out because the API never shows them.

use serde_json::Value;

use crate::serial::{Json, Obj};

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Str { allowed: Option<&'static [&'static str]> },
    Bool,
    Int { range: Option<(i64, i64)> },
    StrArray { min: Option<usize>, allowed: Option<&'static [&'static str]> },
    ObjArray { fields: &'static [Field], min: Option<usize> },
    IntArray,
}

#[derive(Clone, Copy, Debug)]
pub enum Default {
    None,
    Bool(bool),
    Int(i64),
    Str(&'static str),
    StrArray(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub name: &'static str,
    pub kind: Kind,
    pub required: bool,
    /// The explicit default. A required scalar without one defaults to its
    /// type's zero (`Field#calculate_default_value`, `field.rb`).
    pub default: Default,
}

const fn f(name: &'static str, kind: Kind, required: bool, default: Default) -> Field {
    Field { name, kind, required, default }
}

impl Field {
    fn default_value(&self) -> Option<Value> {
        match self.default {
            Default::Bool(b) => Some(Value::Bool(b)),
            Default::Int(i) => Some(Value::from(i)),
            Default::Str(s) => Some(Value::from(s)),
            Default::StrArray(a) => Some(Value::from(a.to_vec())),
            Default::None if self.required => match self.kind {
                Kind::Bool => Some(Value::Bool(false)),
                Kind::Int { .. } => Some(Value::from(0)),
                Kind::Str { .. } => Some(Value::from("")),
                _ => None,
            },
            Default::None => None,
        }
    }
}

/// Ruby class name of a JSON value, lowercased (`field.rb` messages).
fn ruby_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "nil",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
        Value::Number(_) => "float",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "hash",
    }
}

/// Ruby `Class#to_s` for array element and object messages.
fn ruby_class(v: &Value) -> &'static str {
    match v {
        Value::Null => "NilClass",
        Value::Bool(true) => "TrueClass",
        Value::Bool(false) => "FalseClass",
        Value::Number(n) if n.is_i64() || n.is_u64() => "Integer",
        Value::Number(_) => "Float",
        Value::String(_) => "String",
        Value::Array(_) => "Array",
        Value::Object(_) => "Hash",
    }
}

/// Ruby `to_s` of a scalar, for messages.
fn ruby_s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn is_int(v: &Value) -> bool {
    matches!(v, Value::Number(n) if n.is_i64() || n.is_u64())
}

/// `Field#validate_parameters` (`field.rb`): messages for one scalar.
fn validate_scalar(field: &Field, v: &Value) -> Vec<String> {
    let mut errs = Vec::new();
    if field.required && (v.is_null() || v.as_str() == Some("")) {
        errs.push(format!("Expected {} to be present", field.name));
        return errs;
    }
    let (ok, type_name) = match field.kind {
        Kind::Str { .. } => (v.is_string(), "string"),
        Kind::Bool => (v.is_boolean(), "boolean"),
        Kind::Int { .. } => (is_int(v), "integer"),
        _ => unreachable!("scalar kinds only"),
    };
    if ok {
        if let Kind::Str { allowed: Some(allowed) } = field.kind {
            if !allowed.contains(&v.as_str().unwrap_or("")) {
                errs.push(format!("Expected value to be one of {}, got {}", allowed.join(", "), ruby_s(v)));
            }
        }
        if let Kind::Int { range: Some((lo, hi)) } = field.kind {
            let n = v.as_i64().unwrap_or(i64::MAX);
            if n < lo || n > hi {
                errs.push(format!("Expected {} to be between {lo} and {hi}", ruby_s(v)));
            }
        }
    } else if !v.is_null() {
        errs.push(format!("Expected {type_name}, got {}", ruby_type(v)));
    }
    errs
}

/// `Array#validate_parameters` (`array.rb`).
fn validate_array(field: &Field, v: &Value) -> Vec<String> {
    let Some(items) = v.as_array() else {
        return vec![format!("Expected array, got {}", ruby_class(v))];
    };
    let mut errs = Vec::new();
    let min = match field.kind {
        Kind::StrArray { min, .. } | Kind::ObjArray { min, .. } => min,
        _ => None,
    };
    if let Some(min) = min {
        if items.len() < min {
            errs.push(format!("Expected at least {min} elements, got {}", items.len()));
        }
    }
    for (i, item) in items.iter().enumerate() {
        match field.kind {
            Kind::StrArray { allowed, .. } => {
                let Some(s) = item.as_str() else {
                    errs.push(format!("Expected array of string, found element of type {} at index {i}", ruby_class(item)));
                    continue;
                };
                if let Some(allowed) = allowed {
                    if !allowed.contains(&s) {
                        errs.push(format!("Invalid option `{s}` at index {i}. Allowed options are {}", allowed.join(", ")));
                    }
                }
            }
            Kind::IntArray => {
                if !is_int(item) {
                    errs.push(format!("Expected array of integer, found element of type {} at index {i}", ruby_class(item)));
                }
            }
            Kind::ObjArray { fields, .. } => {
                if !item.is_object() {
                    errs.push(format!("Expected array of object, found element of type {} at index {i}", ruby_class(item)));
                    continue;
                }
                let sub = validate_object(fields, item);
                if !sub.is_empty() {
                    errs.push(format!("Invalid array contents. Errors at index {i}: {}", sub.join(", ")));
                }
            }
            _ => {}
        }
    }
    errs
}

/// `Object#validate_parameters` (`object.rb:48-100`): one message per
/// failing field, then one per unknown key.
pub fn validate_object(fields: &[Field], params: &Value) -> Vec<String> {
    let Some(map) = params.as_object() else {
        return vec![format!("Expected object, got {}", ruby_class(params))];
    };
    let mut errs = Vec::new();
    for field in fields {
        match map.get(field.name) {
            Some(v) => {
                let is_array = matches!(field.kind, Kind::StrArray { .. } | Kind::ObjArray { .. } | Kind::IntArray);
                let sub = if is_array { validate_array(field, v) } else { validate_scalar(field, v) };
                if !sub.is_empty() {
                    if is_array {
                        errs.push(format!("Invalid parameter {}: {}", field.name, sub.join(", ")));
                    } else {
                        errs.push(sub.join(", "));
                    }
                }
            }
            None if field.required => errs.push(format!("Missing required parameter `{}`", field.name)),
            None => {}
        }
    }
    for key in map.keys() {
        if !fields.iter().any(|f| f.name == key) {
            errs.push(format!("Unexpected parameter `{key}`"));
        }
    }
    errs
}

/// `apply_defaults_for_source` (`object.rb:104-131`): keeps the given keys in
/// order, then appends defaults for missing fields in schema order (also
/// inside object arrays). Ruby hashes keep insertion order, so this is the
/// stored and shown order.
pub fn with_defaults(fields: &[Field], params: &Value) -> Json {
    let Some(map) = params.as_object() else { return Json::from_value(params) };
    let mut out = Obj::default();
    for (k, v) in map {
        let field = fields.iter().find(|f| f.name == k);
        let v = match (field.map(|f| f.kind), v) {
            (Some(Kind::ObjArray { fields: sub, .. }), Value::Array(items)) => {
                Json::A(items.iter().map(|i| with_defaults(sub, i)).collect())
            }
            _ => Json::from_value(v),
        };
        out.set(k, v);
    }
    for field in fields {
        if !map.contains_key(field.name) {
            if let Some(d) = field.default_value() {
                out.set(field.name, Json::from_value(&d));
            }
        }
    }
    Json::O(out)
}

// ------------------------------------------------------------- rule schemas

const MERGE_METHODS: &[&str] = &["merge", "squash", "rebase"];

/// `pull_request_rule.rb:85-235` (fields visible without feature flags).
pub const PULL_REQUEST: &[Field] = &[
    f("required_approving_review_count", Kind::Int { range: Some((0, 10)) }, true, Default::None),
    f("dismiss_stale_reviews_on_push", Kind::Bool, true, Default::None),
    f("require_code_owner_review", Kind::Bool, true, Default::None),
    f("require_last_push_approval", Kind::Bool, true, Default::None),
    f("required_review_thread_resolution", Kind::Bool, true, Default::None),
    f(
        "allowed_merge_methods",
        Kind::StrArray { min: Some(1), allowed: Some(MERGE_METHODS) },
        false,
        Default::StrArray(MERGE_METHODS),
    ),
];

const STATUS_CHECK: &[Field] = &[
    f("context", Kind::Str { allowed: None }, true, Default::None),
    f("integration_id", Kind::Int { range: None }, false, Default::None),
];

/// `required_status_checks_rule.rb:93-110`.
pub const REQUIRED_STATUS_CHECKS: &[Field] = &[
    f("strict_required_status_checks_policy", Kind::Bool, true, Default::None),
    f("do_not_enforce_on_create", Kind::Bool, false, Default::Bool(false)),
    f("required_status_checks", Kind::ObjArray { fields: STATUS_CHECK, min: Some(1) }, true, Default::None),
];

/// `required_deployments_rule.rb:33-37`.
pub const REQUIRED_DEPLOYMENTS: &[Field] =
    &[f("required_deployment_environments", Kind::StrArray { min: None, allowed: None }, true, Default::None)];

/// `merge_queue_rule.rb:66-160` with `MergeQueues::Configuration::Defaults`.
pub const MERGE_QUEUE: &[Field] = &[
    f("merge_method", Kind::Str { allowed: Some(&["MERGE", "SQUASH", "REBASE"]) }, true, Default::Str("MERGE")),
    f("max_entries_to_build", Kind::Int { range: Some((0, 100)) }, true, Default::Int(5)),
    f("min_entries_to_merge", Kind::Int { range: Some((0, 100)) }, true, Default::Int(1)),
    f("max_entries_to_merge", Kind::Int { range: Some((0, 100)) }, true, Default::Int(5)),
    f("min_entries_to_merge_wait_minutes", Kind::Int { range: Some((0, 360)) }, true, Default::Int(5)),
    f("grouping_strategy", Kind::Str { allowed: Some(&["ALLGREEN", "HEADGREEN"]) }, true, Default::Str("ALLGREEN")),
    f("check_response_timeout_minutes", Kind::Int { range: Some((1, 360)) }, true, Default::Int(60)),
];

/// `update_rule.rb:22-28`.
pub const UPDATE: &[Field] = &[f("update_allows_fetch_and_merge", Kind::Bool, true, Default::None)];

const OPERATORS: &[&str] = &["starts_with", "ends_with", "contains", "regex"];

/// `metadata_pattern_rule.rb:52-64`.
pub const METADATA_PATTERN: &[Field] = &[
    f("name", Kind::Str { allowed: None }, false, Default::Str("")),
    f("negate", Kind::Bool, false, Default::Bool(false)),
    f("operator", Kind::Str { allowed: Some(OPERATORS) }, true, Default::None),
    f("pattern", Kind::Str { allowed: None }, true, Default::None),
];

/// Rule types the API accepts, with their parameter schema and the targets
/// they support (`supported_target_types`). Types not listed are refused.
pub fn rule_schema(rule_type: &str) -> Option<(&'static [Field], &'static [&'static str])> {
    const BRANCH_TAG: &[&str] = &["branch", "tag"];
    const BRANCH: &[&str] = &["branch"];
    const TAG: &[&str] = &["tag"];
    Some(match rule_type {
        "creation" | "deletion" | "non_fast_forward" | "required_linear_history" | "required_signatures" => {
            (&[], BRANCH_TAG)
        }
        "update" => (UPDATE, BRANCH_TAG),
        "pull_request" => (PULL_REQUEST, BRANCH),
        "required_status_checks" => (REQUIRED_STATUS_CHECKS, BRANCH_TAG),
        "required_deployments" => (REQUIRED_DEPLOYMENTS, BRANCH_TAG),
        "merge_queue" => (MERGE_QUEUE, BRANCH),
        "branch_name_pattern" => (METADATA_PATTERN, BRANCH),
        "tag_name_pattern" => (METADATA_PATTERN, TAG),
        "commit_message_pattern" | "commit_author_email_pattern" | "committer_email_pattern" => {
            (METADATA_PATTERN, BRANCH_TAG)
        }
        _ => return None,
    })
}

// -------------------------------------------------------- condition schemas

const REF_NAME: &[Field] = &[
    f("include", Kind::StrArray { min: None, allowed: None }, true, Default::None),
    f("exclude", Kind::StrArray { min: None, allowed: None }, true, Default::None),
];

const REPOSITORY_NAME: &[Field] = &[
    f("include", Kind::StrArray { min: None, allowed: None }, true, Default::None),
    f("exclude", Kind::StrArray { min: None, allowed: None }, true, Default::None),
    f("protected", Kind::Bool, false, Default::Bool(false)),
];

const REPOSITORY_ID: &[Field] = &[f("repository_ids", Kind::IntArray, true, Default::None)];

/// Condition targets by source (`repository-ruleset-conditions.yaml`,
/// `org-ruleset-conditions.yaml`; `ref_name_target.rb:73`,
/// `repository_name_target.rb:74`). `repository_property` is not ported.
pub fn condition_schema(target: &str, org: bool) -> Option<&'static [Field]> {
    match (target, org) {
        ("ref_name", _) => Some(REF_NAME),
        ("repository_name", true) => Some(REPOSITORY_NAME),
        ("repository_id", true) => Some(REPOSITORY_ID),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn messages_follow_legacy() {
        let given = json!({"required_approving_review_count": 11, "bogus": 1});
        let e = validate_object(PULL_REQUEST, &with_defaults(PULL_REQUEST, &given).to_value());
        assert_eq!(e, vec!["Expected 11 to be between 0 and 10", "Unexpected parameter `bogus`"]);
        let e = validate_object(REQUIRED_STATUS_CHECKS, &json!({"strict_required_status_checks_policy": "x", "required_status_checks": []}));
        assert_eq!(
            e,
            vec!["Expected boolean, got string", "Invalid parameter required_status_checks: Expected at least 1 elements, got 0"]
        );
        let given = json!({"required_status_checks": [{"integration_id": 1.5}]});
        let e = validate_object(REQUIRED_STATUS_CHECKS, &with_defaults(REQUIRED_STATUS_CHECKS, &given).to_value());
        assert_eq!(
            e,
            vec![
                "Invalid parameter required_status_checks: Invalid array contents. Errors at index 0: Expected context to be present, Expected integer, got float",
            ]
        );
        let e = validate_object(REF_NAME, &json!({"include": "x"}));
        assert_eq!(e, vec!["Invalid parameter include: Expected array, got String", "Missing required parameter `exclude`"]);
    }

    #[test]
    fn defaults_are_appended_in_schema_order() {
        let j = with_defaults(PULL_REQUEST, &json!({"require_last_push_approval": true}));
        let keys: Vec<String> = match j {
            Json::O(o) => o.0.into_iter().map(|(k, _)| k).collect(),
            _ => panic!(),
        };
        assert_eq!(
            keys,
            vec![
                "require_last_push_approval",
                "required_approving_review_count",
                "dismiss_stale_reviews_on_push",
                "require_code_owner_review",
                "required_review_thread_resolution",
                "allowed_merge_methods"
            ]
        );
    }
}
