//! Request bodies and their schema checks, with the legacy messages.
//!
//! - `receive_with_openapi` (create-or-update environment, create
//!   protection rule): `OpenApi::Validation::SchemaValidator` wording
//!   (`lib/open_api/validation/*_error.rb`): per property in schema order,
//!   null, type and enum; then missing keys; then extra keys.
//! - `receive_with_schema` (branch policies, delete environment): the
//!   `json_schema` gem wording (`validator.rb`): extra keys, then per
//!   property enum and type, then missing keys.
//!
//! Both join their messages under `Invalid request.` (422). Malformed JSON
//! is 400 "Problems parsing JSON".

use serde_json::{Map, Value};

use gitvault_api::response::ApiError;
use gitvault_environments::{Reviewer, ReviewerKind};

/// A parsed `PUT .../environments/{name}` body, before reviewers are
/// resolved (`reviewers` as given: `None` when absent, `Some(vec![])` for
/// `null` or `[]`).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EnvironmentBody {
    pub wait_timer: Option<i64>,
    pub can_admins_bypass: Option<bool>,
    pub prevent_self_review: Option<bool>,
    /// Entries with a known type and an integer id; others resolve to
    /// nobody (`User.find_by(id: nil)`).
    pub reviewers: Option<Vec<Option<Reviewer>>>,
    pub deployment_branch_policy: Option<Option<(bool, bool)>>,
}

/// The schema checks.
pub struct Schema;

impl Schema {
    /// The body as JSON: blank is `None`; malformed is 400.
    ///
    /// # Parameters:
    /// - `raw`: the request body.
    ///
    /// # Returns
    /// The parsed value.
    ///
    /// # Errors
    /// 400 "Problems parsing JSON".
    pub fn parse(raw: &[u8]) -> Result<Option<Value>, ApiError> {
        if raw.iter().all(u8::is_ascii_whitespace) {
            return Ok(None);
        }
        serde_json::from_slice(raw).map(Some).map_err(|_| ApiError::new(400, "Problems parsing JSON"))
    }

    fn invalid(lines: &[String]) -> ApiError {
        ApiError::validation(format!("Invalid request.\n\n{}", lines.join("\n")))
    }

    /// Ruby `inspect` of parsed JSON.
    fn inspect(v: &Value) -> String {
        match v {
            Value::Null => "nil".into(),
            Value::Array(a) => format!("[{}]", a.iter().map(Self::inspect).collect::<Vec<_>>().join(", ")),
            Value::Object(m) if m.is_empty() => "{}".into(),
            Value::Object(m) => format!(
                "{{{}}}",
                m.iter().map(|(k, v)| format!("{} => {}", Value::String(k.clone()), Self::inspect(v))).collect::<Vec<_>>().join(", ")
            ),
            other => other.to_string(),
        }
    }

    /// Ruby `to_s`.
    fn to_s(v: &Value) -> String {
        match v {
            Value::Null => String::new(),
            Value::String(s) => s.clone(),
            other => Self::inspect(other),
        }
    }

    fn openapi_line(path: &str, message: String) -> String {
        if path.is_empty() {
            format!("Invalid input: {message}")
        } else {
            format!("Invalid property {path}: {message}")
        }
    }

    fn type_error(path: &str, v: &Value, ty: &str) -> String {
        Self::openapi_line(path, format!("`{}` is not of type `{ty}`.", Self::inspect(v)))
    }

    fn extra_keys(m: &Map<String, Value>, allowed: &[&str]) -> Option<String> {
        let mut extra: Vec<&String> = m.keys().filter(|k| !allowed.contains(&k.as_str())).collect();
        extra.sort();
        let quoted: Vec<String> = extra.iter().map(|k| Value::String((*k).clone()).to_string()).collect();
        match quoted.as_slice() {
            [] => None,
            [one] => Some(format!("{one} is not a permitted key.")),
            many => Some(format!("{} are not permitted keys.", many.join(", "))),
        }
    }

    /// `repos/create-or-update-environment`: a nullable object with
    /// `wait_timer` (integer), `can_admins_bypass` and
    /// `prevent_self_review` (booleans), `reviewers` (nullable array of
    /// `{type: User|Team, id: integer}`) and `deployment_branch_policy`
    /// (nullable object requiring both booleans); nothing else.
    ///
    /// # Parameters:
    /// - `raw`: the request body.
    ///
    /// # Returns
    /// The body.
    ///
    /// # Errors
    /// 400 for malformed JSON, 422 with every schema failure.
    pub fn environment(raw: &[u8]) -> Result<EnvironmentBody, ApiError> {
        let m = match Self::parse(raw)? {
            None | Some(Value::Null) => return Ok(EnvironmentBody::default()),
            Some(Value::Object(m)) => m,
            Some(other) => return Err(Self::invalid(&[Self::type_error("", &other, "object")])),
        };
        let mut errs = Vec::new();
        let boolean = |errs: &mut Vec<String>, key: &str| match m.get(key) {
            None => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(Value::Null) => {
                errs.push(Self::openapi_line(&format!("/{key}"), "data cannot be null.".into()));
                None
            }
            Some(v) => {
                errs.push(Self::type_error(&format!("/{key}"), v, "boolean"));
                None
            }
        };
        let wait_timer = match m.get("wait_timer") {
            None => None,
            Some(Value::Null) => {
                errs.push(Self::openapi_line("/wait_timer", "data cannot be null.".into()));
                None
            }
            Some(v) => match v.as_i64() {
                Some(n) => Some(n),
                None if v.is_u64() => Some(i64::MAX),
                None => {
                    errs.push(Self::type_error("/wait_timer", v, "integer"));
                    None
                }
            },
        };
        let can_admins_bypass = boolean(&mut errs, "can_admins_bypass");
        let prevent_self_review = boolean(&mut errs, "prevent_self_review");
        let reviewers = match m.get("reviewers") {
            None => None,
            Some(Value::Null) => Some(Vec::new()),
            Some(Value::Array(items)) => Some(Self::reviewers(items, &mut errs)),
            Some(v) => {
                errs.push(Self::type_error("/reviewers", v, "array"));
                None
            }
        };
        let deployment_branch_policy = match m.get("deployment_branch_policy") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::Object(p)) => {
                let flag = |errs: &mut Vec<String>, key: &str| match p.get(key) {
                    Some(Value::Bool(b)) => Some(*b),
                    Some(Value::Null) => {
                        errs.push(Self::openapi_line(&format!("/deployment_branch_policy/{key}"), "data cannot be null.".into()));
                        None
                    }
                    Some(v) => {
                        errs.push(Self::type_error(&format!("/deployment_branch_policy/{key}"), v, "boolean"));
                        None
                    }
                    None => None,
                };
                let protected = flag(&mut errs, "protected_branches");
                let custom = flag(&mut errs, "custom_branch_policies");
                let missing: Vec<&str> =
                    ["protected_branches", "custom_branch_policies"].into_iter().filter(|k| !p.contains_key(*k)).collect();
                if !missing.is_empty() {
                    errs.push(Self::openapi_line(
                        "/deployment_branch_policy",
                        format!(
                            "object is missing required key{}: {}.",
                            if missing.len() == 1 { "" } else { "s" },
                            missing.join(", ")
                        ),
                    ));
                }
                protected.zip(custom).map(Some)
            }
            Some(v) => {
                errs.push(Self::type_error("/deployment_branch_policy", v, "object"));
                None
            }
        };
        errs.extend(
            Self::extra_keys(
                &m,
                &["wait_timer", "can_admins_bypass", "prevent_self_review", "reviewers", "deployment_branch_policy"],
            )
            .map(|e| Self::openapi_line("", e)),
        );
        if !errs.is_empty() {
            return Err(Self::invalid(&errs));
        }
        Ok(EnvironmentBody { wait_timer, can_admins_bypass, prevent_self_review, reviewers, deployment_branch_policy })
    }

    fn reviewers(items: &[Value], errs: &mut Vec<String>) -> Vec<Option<Reviewer>> {
        let mut out = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let path = format!("/reviewers/{i}");
            let Value::Object(o) = item else {
                if item.is_null() {
                    errs.push(Self::openapi_line(&path, "data cannot be null.".into()));
                } else {
                    errs.push(Self::type_error(&path, item, "object"));
                }
                out.push(None);
                continue;
            };
            let kind = match o.get("type") {
                None => None,
                Some(Value::String(s)) => {
                    let k = ReviewerKind::parse(s);
                    if k.is_none() {
                        errs.push(Self::openapi_line(
                            &format!("{path}/type"),
                            format!("`{s}` is not a possible value. Must be one of the following: User, Team."),
                        ));
                    }
                    k
                }
                Some(Value::Null) => {
                    errs.push(Self::openapi_line(&format!("{path}/type"), "data cannot be null.".into()));
                    None
                }
                Some(v) => {
                    errs.push(Self::type_error(&format!("{path}/type"), v, "string"));
                    None
                }
            };
            let id = match o.get("id") {
                None => None,
                Some(Value::Null) => {
                    errs.push(Self::openapi_line(&format!("{path}/id"), "data cannot be null.".into()));
                    None
                }
                Some(v) => match v.as_u64() {
                    Some(n) => Some(n),
                    None if v.is_i64() => None,
                    None => {
                        errs.push(Self::type_error(&format!("{path}/id"), v, "integer"));
                        None
                    }
                },
            };
            out.push(kind.zip(id).map(|(kind, id)| Reviewer { kind, id }));
        }
        out
    }

    /// `repos/create-deployment-protection-rule`: an object with an
    /// integer `integration_id`.
    ///
    /// # Parameters:
    /// - `raw`: the request body.
    ///
    /// # Returns
    /// The `integration_id`, `None` when absent (no app has it).
    ///
    /// # Errors
    /// 400 for malformed JSON, 422 with every schema failure.
    pub fn protection_rule(raw: &[u8]) -> Result<Option<u64>, ApiError> {
        let m = match Self::parse(raw)? {
            None | Some(Value::Null) => return Err(Self::invalid(&[Self::openapi_line("", "data cannot be null.".into())])),
            Some(Value::Object(m)) => m,
            Some(other) => return Err(Self::invalid(&[Self::type_error("", &other, "object")])),
        };
        match m.get("integration_id") {
            None => Ok(None),
            Some(Value::Null) => Err(Self::invalid(&[Self::openapi_line("/integration_id", "data cannot be null.".into())])),
            Some(v) if v.is_u64() || v.is_i64() => Ok(v.as_u64()),
            Some(v) => Err(Self::invalid(&[Self::type_error("/integration_id", v, "integer")])),
        }
    }

    /// `deployment-branch-policy.json` `create-deployment-branch-policy`
    /// (`name` required, `type` one of `branch`, `tag`) and
    /// `edit-deployment-branch-policy` (`name` only); nothing else.
    ///
    /// # Parameters:
    /// - `raw`: the request body.
    /// - `with_type`: whether `type` is allowed (create).
    ///
    /// # Returns
    /// The name, and whether it is a tag pattern.
    ///
    /// # Errors
    /// 400 for malformed JSON, 422 with every schema failure.
    pub fn branch_policy(raw: &[u8], with_type: bool) -> Result<(String, bool), ApiError> {
        let m = match Self::parse(raw)? {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(m)) => m,
            Some(other) => return Err(Self::invalid(&[format!("For 'properties', {} is not an object.", Self::inspect(&other))])),
        };
        let allowed: &[&str] = if with_type { &["name", "type"] } else { &["name"] };
        let mut errs: Vec<String> = Self::extra_keys(&m, allowed).into_iter().collect();
        if let Some(v) = m.get("name") {
            if !v.is_string() {
                errs.push(format!("For 'properties/name', {} is not a string.", Self::inspect(v)));
            }
        }
        if with_type {
            if let Some(v) = m.get("type") {
                if !matches!(v.as_str(), Some("branch" | "tag")) {
                    errs.push(format!("{} is not a member of [\"branch\", \"tag\"].", Self::to_s(v)));
                }
                if !v.is_string() {
                    errs.push(format!("For 'properties/type', {} is not a string.", Self::inspect(v)));
                }
            }
        }
        if !m.contains_key("name") {
            errs.push("\"name\" wasn't supplied.".into());
        }
        if !errs.is_empty() {
            return Err(Self::invalid(&errs));
        }
        let name = m.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
        Ok((name, m.get("type").and_then(Value::as_str) == Some("tag")))
    }

    /// `environment.json` `delete-environment`: `null` or an empty object.
    ///
    /// # Parameters:
    /// - `raw`: the request body.
    ///
    /// # Returns
    /// Nothing.
    ///
    /// # Errors
    /// 400 for malformed JSON, 422 for anything else.
    pub fn empty(raw: &[u8]) -> Result<(), ApiError> {
        match Self::parse(raw)? {
            None | Some(Value::Null) => Ok(()),
            Some(Value::Object(m)) => match Self::extra_keys(&m, &[]) {
                None => Ok(()),
                Some(e) => Err(Self::invalid(&[e])),
            },
            Some(other) => Err(Self::invalid(&[format!("For 'properties', {} is not a null or object.", Self::inspect(&other))])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(r: Result<impl std::fmt::Debug, ApiError>) -> String {
        r.unwrap_err().message
    }

    #[test]
    fn environment_bodies() {
        assert_eq!(Schema::environment(b"").unwrap(), EnvironmentBody::default());
        let b = Schema::environment(
            br#"{"wait_timer":30,"reviewers":[{"type":"User","id":2},{"type":"Team"}],"deployment_branch_policy":null}"#,
        )
        .unwrap();
        assert_eq!(b.wait_timer, Some(30));
        assert_eq!(b.reviewers, Some(vec![Some(Reviewer { kind: ReviewerKind::User, id: 2 }), None]));
        assert_eq!(b.deployment_branch_policy, Some(None));
        assert_eq!(Schema::environment(b"{").unwrap_err().status.as_u16(), 400);
        assert_eq!(msg(Schema::environment(b"[]")), "Invalid request.\n\nInvalid input: `[]` is not of type `object`.");
        assert_eq!(
            msg(Schema::environment(br#"{"wait_timer":"5","x":1,"reviewers":[{"type":"Bot","id":1}]}"#)),
            "Invalid request.\n\nInvalid property /wait_timer: `\"5\"` is not of type `integer`.\n\
             Invalid property /reviewers/0/type: `Bot` is not a possible value. Must be one of the following: User, Team.\n\
             Invalid input: \"x\" is not a permitted key."
        );
        assert_eq!(
            msg(Schema::environment(br#"{"deployment_branch_policy":{"protected_branches":true}}"#)),
            "Invalid request.\n\nInvalid property /deployment_branch_policy: object is missing required key: custom_branch_policies."
        );
        assert_eq!(msg(Schema::environment(br#"{"can_admins_bypass":null}"#)), "Invalid request.\n\nInvalid property /can_admins_bypass: data cannot be null.");
    }

    #[test]
    fn branch_policy_bodies() {
        assert_eq!(Schema::branch_policy(br#"{"name":"v*","type":"tag"}"#, true).unwrap(), ("v*".into(), true));
        assert_eq!(msg(Schema::branch_policy(b"", true)), "Invalid request.\n\n\"name\" wasn't supplied.");
        assert_eq!(
            msg(Schema::branch_policy(br#"{"name":1,"type":"x","z":0}"#, true)),
            "Invalid request.\n\n\"z\" is not a permitted key.\nFor 'properties/name', 1 is not a string.\nx is not a member of [\"branch\", \"tag\"]."
        );
        assert_eq!(msg(Schema::branch_policy(br#"{"name":"a","type":"tag"}"#, false)), "Invalid request.\n\n\"type\" is not a permitted key.");
    }

    #[test]
    fn other_bodies() {
        assert_eq!(Schema::protection_rule(br#"{"integration_id":5}"#).unwrap(), Some(5));
        assert_eq!(msg(Schema::protection_rule(b"")), "Invalid request.\n\nInvalid input: data cannot be null.");
        assert!(Schema::empty(b"{}").is_ok());
        assert_eq!(msg(Schema::empty(br#"{"a":1}"#)), "Invalid request.\n\n\"a\" is not a permitted key.");
    }
}
