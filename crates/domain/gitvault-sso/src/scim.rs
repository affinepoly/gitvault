//! SCIM 2.0 protocol pieces.
//!
//! Legacy: `lib/scim.rb` (schemas, content type), `lib/scim/error_response.rb`,
//! `lib/scim/filter.rb`, `lib/scim/results_collection.rb`,
//! `lib/scim/operation.rb` (PATCH operations) and the pagination helpers in
//! `app/api/app/scim_helpers.rb`.

use crate::json::Json;
use crate::user_data::UserData;

pub const CONTENT_TYPE: &str = "application/scim+json";
pub const ERROR_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:Error";
pub const LIST_SCHEMA: &str = "urn:ietf:params:scim:api:messages:2.0:ListResponse";
pub const USER_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:User";
pub const GROUP_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:Group";

/// `Api::App::DEFAULT_PER_PAGE` / `MAX_PER_PAGE` (app.rb:28-29), which the
/// SCIM `count` parameter uses.
pub const DEFAULT_COUNT: u64 = 30;
pub const MAX_COUNT: u64 = 100;

// ------------------------------------------------------------------ errors

/// `SCIM::ErrorResponse::SCIM_TYPES` (RFC 7644 section 3.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScimType {
    InvalidFilter,
    TooMany,
    Uniqueness,
    Mutability,
    InvalidSyntax,
    InvalidPath,
    NoTarget,
    InvalidValue,
    InvalidVers,
    Sensitive,
}

impl ScimType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidFilter => "invalidFilter",
            Self::TooMany => "tooMany",
            Self::Uniqueness => "uniqueness",
            Self::Mutability => "mutability",
            Self::InvalidSyntax => "invalidSyntax",
            Self::InvalidPath => "invalidPath",
            Self::NoTarget => "noTarget",
            Self::InvalidValue => "invalidValue",
            Self::InvalidVers => "invalidVers",
            Self::Sensitive => "sensitive",
        }
    }
}

/// A SCIM error body (`scim_error_hash`, serializer/scim_dependency.rb:9-16).
/// A `scim_type` is only valid on a 4xx (error_response.rb:34-42); the
/// constructor drops it otherwise rather than raising.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScimError {
    pub status: u16,
    pub scim_type: Option<ScimType>,
    pub detail: Option<String>,
}

impl ScimError {
    pub fn new(status: u16, scim_type: Option<ScimType>, detail: Option<String>) -> Self {
        let scim_type = scim_type.filter(|_| (400..500).contains(&status));
        Self { status, scim_type, detail }
    }

    /// `deliver_resource_not_found!` (scim_helpers.rb:93-95).
    pub fn not_found(id: &str) -> Self {
        Self::new(404, None, Some(format!("Resource {id} not found.")))
    }

    /// `{"schemas":[...],"status":404,"scimType":null,"detail":"..."}`.
    pub fn to_json(&self) -> Json {
        let mut j = Json::object();
        j.set("schemas", Json::Array(vec![Json::str(ERROR_SCHEMA)]));
        j.set("status", Json::from(u64::from(self.status)));
        j.set("scimType", self.scim_type.map(ScimType::as_str).into());
        j.set("detail", self.detail.clone().into());
        j
    }
}

/// The 400 for an `emails`/`roles`/`groups` entry that is not an object
/// (organizations_scim.rb:82-86).
pub const INVALID_MULTI_VALUE_DETAIL: &str =
    "Either \"emails\", \"roles\", or \"groups\" field was supplied in the incorrect format.  Hash is expected with a \"value\" field.";

/// The 400 when no email can be derived (enterprise_users_scim.rb:143-148).
pub const MISSING_EMAIL_DETAIL: &str =
    "\"emails\" wasn't supplied. If no \"emails\" field is supplied, the \"userName\" field must be a valid email.";

/// `deliver_schema_validation_error!` (scim_helpers.rb:33-37): the detail
/// for a body that fails the request schema.
pub fn schema_error_detail(messages: &[String]) -> String {
    format!("Misconfigured IdP, missing or misconfigured attributes:\n{}", messages.join("\n"))
}

// ------------------------------------------------------------------ filter

/// `SCIM::Filter::InvalidFilterError#message`.
pub const INVALID_FILTER_MESSAGE: &str = "Only single 'eq' operators are supported.";

/// A parsed single-attribute equality filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EqFilter {
    pub name: String,
    pub value: String,
}

/// `EQ_FILTER_REGEX` (filter.rb:25-32):
/// `\A(?<name>\w+)\seq\s"(?<value>[^"]+)"\z`, case-insensitive (only `eq`
/// has letters that matter). Ruby `\w` and `\s` are ASCII here.
pub fn parse_eq_filter(filter: &str) -> Result<EqFilter, &'static str> {
    let name_len = filter.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
    if name_len == 0 {
        return Err(INVALID_FILTER_MESSAGE);
    }
    let (name, rest) = filter.split_at(name_len);
    let rest = rest.as_bytes();
    let space = |b: u8| matches!(b, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r');
    if rest.len() < 6 || !space(rest[0]) || !rest[1..3].eq_ignore_ascii_case(b"eq") || !space(rest[3]) || rest[4] != b'"'
    {
        return Err(INVALID_FILTER_MESSAGE);
    }
    let value = &filter[name_len + 5..];
    let Some(value) = value.strip_suffix('"') else { return Err(INVALID_FILTER_MESSAGE) };
    if value.is_empty() || value.contains('"') {
        return Err(INVALID_FILTER_MESSAGE);
    }
    Ok(EqFilter { name: name.to_owned(), value: value.to_owned() })
}

/// What an identity filter matches on (filter.rb:45-63).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityFilter {
    /// `id`: the GUID.
    Guid(String),
    ExternalId(String),
    UserName(String),
    /// Any other attribute: a stored SCIM attribute with this name and value
    /// (`by_scim_user_data`).
    Attribute { name: String, value: String },
}

impl IdentityFilter {
    pub fn from_eq(f: EqFilter) -> Self {
        match f.name.as_str() {
            "id" => Self::Guid(f.value),
            "externalId" => Self::ExternalId(f.value),
            "userName" => Self::UserName(f.value),
            _ => Self::Attribute { name: f.name, value: f.value },
        }
    }
}

/// What a group filter matches on (filter.rb:66-77). Other attributes match
/// nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupFilter {
    Guid(String),
    ExternalId(String),
    DisplayName(String),
    Unsupported,
}

impl GroupFilter {
    pub fn from_eq(f: EqFilter) -> Self {
        match f.name.as_str() {
            "id" => Self::Guid(f.value),
            "externalId" => Self::ExternalId(f.value),
            "displayName" => Self::DisplayName(f.value),
            _ => Self::Unsupported,
        }
    }
}

/// Column comparison under the legacy tables' case-insensitive collation
/// (`utf8mb3_general_ci`, which also ignores trailing spaces).
pub fn ci_eq(a: &str, b: &str) -> bool {
    a.trim_end_matches(' ').to_lowercase() == b.trim_end_matches(' ').to_lowercase()
}

// -------------------------------------------------------------- pagination

/// Ruby `Integer(str)`: optional surrounding whitespace, a sign, `0x`, `0b`,
/// `0o` or leading-`0` octal prefixes, and single underscores between digits.
pub fn ruby_integer(s: &str) -> Option<i64> {
    let t = s.trim_matches(|c: char| c.is_ascii_whitespace());
    let (neg, t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let lower = t.to_ascii_lowercase();
    let (radix, digits) = if let Some(d) = lower.strip_prefix("0x") {
        (16, d)
    } else if let Some(d) = lower.strip_prefix("0b") {
        (2, d)
    } else if let Some(d) = lower.strip_prefix("0o") {
        (8, d)
    } else if lower.len() > 1 && lower.starts_with('0') {
        (8, &lower[1..])
    } else {
        (10, lower.as_str())
    };
    if digits.is_empty() || digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    let clean: String = digits.chars().filter(|c| *c != '_').collect();
    let v = i64::from_str_radix(&clean, radix).ok()?;
    Some(if neg { -v } else { v })
}

/// `start_index` (scim_helpers.rb:112-116): 1-based, at least 1.
pub fn start_index(param: Option<&str>) -> u64 {
    match param.and_then(ruby_integer) {
        Some(v) => v.max(1) as u64,
        None => 1,
    }
}

/// `count` (scim_helpers.rb:122-129): at most [`MAX_COUNT`]; zero or less
/// is the default.
pub fn count(param: Option<&str>) -> u64 {
    match param.and_then(ruby_integer) {
        Some(v) => {
            let c = v.min(MAX_COUNT as i64);
            if c <= 0 {
                DEFAULT_COUNT
            } else {
                c as u64
            }
        }
        None => DEFAULT_COUNT,
    }
}

/// `paginated_results`: the page (offset `start_index - 1`, limit `count`)
/// and the total.
pub fn paginate<T: Clone>(all: &[T], start_index: u64, count: u64) -> Vec<T> {
    all.iter().skip((start_index - 1) as usize).take(count as usize).cloned().collect()
}

/// `scim_list_hash` (serializer/scim_dependency.rb:301-312).
pub fn list_json(total: usize, start_index: u64, resources: Vec<Json>) -> Json {
    let mut j = Json::object();
    j.set("schemas", Json::Array(vec![Json::str(LIST_SCHEMA)]));
    j.set("totalResults", Json::from(total as u64));
    j.set("itemsPerPage", Json::from(resources.len() as u64));
    j.set("startIndex", Json::from(start_index));
    j.set("Resources", Json::Array(resources));
    j
}

// -------------------------------------------------------------- operations

/// Why a PATCH could not be applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpError {
    /// `remove` without a path: 400 `noTarget` (operation.rb:66-67).
    NoTarget,
    /// `OperationError` / `InvalidOperationValue`: 400 `invalidSyntax` with
    /// the message (operation.rb:72-74).
    Invalid(String),
}

impl OpError {
    pub fn to_scim(&self) -> ScimError {
        match self {
            OpError::NoTarget => ScimError::new(400, Some(ScimType::NoTarget), None),
            OpError::Invalid(m) => ScimError::new(400, Some(ScimType::InvalidSyntax), Some(m.clone())),
        }
    }
}

const EMAIL_INVALID: &str = "Email values must be valid email addresses.";

/// `SCIM::Operation.process_json` (operation.rb:62-79): applies every
/// operation of a PatchOp body to a copy of `data`.
pub fn process_operations(data: &UserData, operations: &[Json]) -> Result<UserData, OpError> {
    let mut out = data.clone();
    for op in operations {
        let name = op.get("op").and_then(Json::as_str).map(str::to_lowercase);
        if name.as_deref() == Some("remove") && is_blank(op.get("path")) {
            return Err(OpError::NoTarget);
        }
        out = apply(&out, op)?;
    }
    Ok(out)
}

fn is_blank(v: Option<&Json>) -> bool {
    match v {
        None | Some(Json::Null) | Some(Json::Bool(false)) => true,
        Some(Json::String(s)) => s.trim().is_empty(),
        Some(Json::Array(a)) => a.is_empty(),
        Some(Json::Object(o)) => o.is_empty(),
        _ => false,
    }
}

/// The attribute path families (operation.rb:33-42).
#[derive(Debug)]
enum Path<'a> {
    Single(&'a str),
    Boolean(&'a str),
    Complex,
    ComplexSub(&'a str),
    EmailsByType(&'a str),
    Members,
    MemberValue(&'a str),
    Emails,
    Groups,
    Roles,
    Other,
}

fn classify(path: Option<&Json>) -> Path<'_> {
    let Some(p) = path.and_then(Json::as_str) else { return Path::Other };
    match p {
        "userName" | "externalId" | "displayName" => Path::Single(p),
        "active" => Path::Boolean(p),
        "name" => Path::Complex,
        "name.givenName" | "name.familyName" | "name.formatted" => Path::ComplexSub(p),
        "members" => Path::Members,
        "emails" => Path::Emails,
        "roles" => Path::Roles,
        "groups" | "http://schemas.microsoft.com/ws/2008/06/identity/claims/groups" => Path::Groups,
        _ => {
            if let Some(t) = p.strip_prefix("emails[type eq \"").and_then(|r| r.strip_suffix("\"].value")) {
                if !t.is_empty() && !t.contains('"') {
                    return Path::EmailsByType(t);
                }
            }
            if let Some(v) = p.strip_prefix("members[value eq \"").and_then(|r| r.strip_suffix("\"]")) {
                if !v.is_empty() && !v.contains('"') {
                    return Path::MemberValue(v);
                }
            }
            Path::Other
        }
    }
}

/// `expand_operation` (operation.rb:367-385): `add`/`replace` without a path
/// becomes one operation per key of the value.
fn expand(op: &Json) -> Result<Vec<Json>, OpError> {
    let mut op = op.clone();
    let name = op.get("op").and_then(Json::as_str).map(str::to_lowercase);
    op.set("op", name.clone().into());
    if matches!(name.as_deref(), Some("add" | "replace")) && is_blank(op.get("path")) {
        return match op.get("value") {
            Some(Json::Object(pairs)) => Ok(pairs
                .iter()
                .map(|(k, v)| {
                    let mut e = Json::object();
                    e.set("op", name.clone().into());
                    e.set("path", Json::str(k.clone()));
                    e.set("value", v.clone());
                    e
                })
                .collect()),
            // An array value without a path yields operations whose path is
            // each element itself, which matches no attribute.
            Some(Json::Array(_)) => Ok(Vec::new()),
            other => {
                let class = other.unwrap_or(&Json::Null).ruby_class();
                Err(OpError::Invalid(format!(
                    "Invalid type {class} for an operation value: {}. Value must be an array or a hash.",
                    op.ruby_inspect()
                )))
            }
        };
    }
    Ok(vec![op])
}

/// `SCIM::Operation.apply` (operation.rb:96-107).
pub fn apply(data: &UserData, op: &Json) -> Result<UserData, OpError> {
    let mut d = data.clone();
    for e in expand(op)? {
        match e.get("op").and_then(Json::as_str) {
            Some("add") => add(&mut d, &e)?,
            Some("remove") => remove(&mut d, &e)?,
            Some("replace") => replace(&mut d, &e)?,
            _ => {}
        }
    }
    Ok(d)
}

fn value(op: &Json) -> &Json {
    op.get("value").unwrap_or(&Json::Null)
}

fn valid_email(v: &Json) -> bool {
    v.as_str().is_some_and(gitvault_users::email::is_valid_email)
}

fn meta_except_value(v: &Json) -> Vec<(String, Json)> {
    v.as_object().map(|o| o.iter().filter(|(k, _)| k != "value").cloned().collect()).unwrap_or_default()
}

/// `process_member_operation_values` (operation.rb:325-335).
fn member_values(d: &mut UserData, op_type: &str, v: &Json) -> Result<(), OpError> {
    let Json::Array(items) = v else {
        return Err(OpError::Invalid(format!(
            "Invalid operation value for 'members': {}. It should be an array.",
            v.interpolate()
        )));
    };
    for item in items {
        let val = item.get("value").cloned().unwrap_or(Json::Null);
        d.append("members", val, vec![("operation".into(), Json::str(op_type))]);
    }
    Ok(())
}

/// `demote_primary_multi_value` (operation.rb:393-397).
fn demote_primary(d: &mut UserData, attribute: &str) {
    if let Some(a) = d.fetch_all_mut(attribute).find(|a| a.meta("primary").is_some_and(Json::truthy)) {
        a.metadata.retain(|(k, _)| k != "primary");
    }
}

fn add(d: &mut UserData, op: &Json) -> Result<(), OpError> {
    let v = value(op);
    match classify(op.get("path")) {
        Path::Single(p) | Path::ComplexSub(p) => d.replace(p, v.clone()),
        Path::Boolean(p) => d.replace(p, v.to_ruby_s()),
        Path::Complex => {
            for (sub, sv) in v.as_object().unwrap_or_default() {
                d.replace(&format!("name.{sub}"), sv.clone());
            }
        }
        Path::EmailsByType(t) => {
            if !valid_email(v) {
                return Err(OpError::Invalid(EMAIL_INVALID.into()));
            }
            d.append("emails", v.clone(), vec![("type".into(), Json::str(t))]);
        }
        Path::Members => member_values(d, "add", v)?,
        Path::Emails | Path::Groups => {
            let path = op.get("path").and_then(Json::as_str).unwrap_or_default().to_owned();
            if let Json::String(_) = v {
                return Err(OpError::Invalid(format!("Invalid operation value: {}", v.interpolate())));
            }
            let items: Vec<Json> = match v {
                Json::Array(a) => a.clone(),
                Json::Null => Vec::new(),
                other => vec![other.clone()],
            };
            for item in items {
                for val in match item {
                    Json::Array(a) => a,
                    other => vec![other],
                } {
                    if val.get("primary").is_some_and(Json::truthy) {
                        demote_primary(d, &path);
                    }
                    let inner = val.get("value").cloned().unwrap_or(Json::Null);
                    if path == "emails" && !valid_email(&inner) {
                        return Err(OpError::Invalid(EMAIL_INVALID.into()));
                    }
                    d.append(path.clone(), inner, meta_except_value(&val));
                }
            }
        }
        Path::MemberValue(_) | Path::Roles | Path::Other => {}
    }
    Ok(())
}

fn remove(d: &mut UserData, op: &Json) -> Result<(), OpError> {
    let v = op.get("value");
    match classify(op.get("path")) {
        Path::Single(p) | Path::Boolean(p) | Path::ComplexSub(p) => d.delete(p),
        Path::Complex => d.delete_if(|a| a.name.starts_with("name.")),
        Path::EmailsByType(t) => {
            let t = t.to_owned();
            match v.filter(|v| v.truthy()).cloned() {
                Some(val) => d.delete_if(|a| {
                    a.name == "emails" && a.value == val && a.meta("type").and_then(Json::as_str) == Some(&t)
                }),
                None => d.delete_if(|a| a.name == "emails" && a.meta("type").and_then(Json::as_str) == Some(&t)),
            }
        }
        Path::Members => member_values(d, "remove", v.unwrap_or(&Json::Null))?,
        Path::MemberValue(val) => d.append("members", val, vec![("operation".into(), Json::str("remove"))]),
        Path::Emails => d.delete_all("emails"),
        Path::Groups => {
            let key = op
                .get("meta")
                .and_then(|m| m.get("groups_path_key"))
                .and_then(Json::as_str)
                .unwrap_or("groups")
                .to_owned();
            let to_remove: Vec<Json> = v
                .and_then(|v| v.get(&key))
                .and_then(Json::as_array)
                .map(|a| a.iter().filter_map(|g| g.get("value").cloned()).collect())
                .unwrap_or_default();
            d.delete_if(|a| a.name == key && to_remove.contains(&a.value));
        }
        Path::Roles | Path::Other => {}
    }
    Ok(())
}

fn replace(d: &mut UserData, op: &Json) -> Result<(), OpError> {
    let v = value(op);
    match classify(op.get("path")) {
        Path::Single(p) | Path::ComplexSub(p) => d.replace(p, v.clone()),
        Path::Boolean(p) => d.replace(p, v.to_ruby_s()),
        Path::Complex => {
            d.delete_if(|a| a.name.starts_with("name."));
            for (sub, sv) in v.as_object().unwrap_or_default() {
                d.append(format!("name.{sub}"), sv.clone(), Vec::new());
            }
        }
        Path::EmailsByType(t) => {
            if !valid_email(v) {
                return Err(OpError::Invalid(EMAIL_INVALID.into()));
            }
            for a in d.fetch_all_mut("emails") {
                if a.meta("type").and_then(Json::as_str) == Some(t) {
                    a.value = v.clone();
                }
            }
        }
        Path::Members => {
            d.replace_all_members = true;
            member_values(d, "add", v)?;
        }
        Path::Emails | Path::Groups | Path::Roles => {
            let path = op.get("path").and_then(Json::as_str).unwrap_or_default().to_owned();
            d.delete_all(&path);
            let items = match v {
                Json::Array(a) => a.clone(),
                Json::Null => Vec::new(),
                other if other.truthy() => {
                    return Err(OpError::Invalid(format!("Invalid operation value: {}", other.interpolate())))
                }
                _ => Vec::new(),
            };
            for item in items {
                let item = match item {
                    Json::String(s) => Json::parse(&s)
                        .ok()
                        .filter(Json::is_object)
                        .ok_or_else(|| OpError::Invalid(format!("Invalid operation value: {s}")))?,
                    other => other,
                };
                let inner = item.get("value").cloned().unwrap_or(Json::Null);
                if path == "emails" && !valid_email(&inner) {
                    return Err(OpError::Invalid(EMAIL_INVALID.into()));
                }
                d.append(path.clone(), inner, meta_except_value(&item));
            }
        }
        Path::MemberValue(_) | Path::Other => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> UserData {
        UserData::load_scim_user(
            &Json::parse(
                r#"{"userName":"mona","name":{"givenName":"Mona"},"emails":[{"value":"a@b.io","primary":true,"type":"work"}]}"#,
            )
            .unwrap(),
        )
        .unwrap()
    }

    fn ops(s: &str) -> Vec<Json> {
        Json::parse(s).unwrap().as_array().unwrap().to_vec()
    }

    #[test]
    fn filters() {
        assert_eq!(
            parse_eq_filter(r#"userName EQ "hubot""#),
            Ok(EqFilter { name: "userName".into(), value: "hubot".into() })
        );
        assert!(parse_eq_filter(r#"userName eq "a" and emails eq "b""#).is_err());
        assert!(parse_eq_filter(r#"emails co "hubot""#).is_err());
        assert!(parse_eq_filter(r#"userName eq """#).is_err());
        assert_eq!(IdentityFilter::from_eq(parse_eq_filter(r#"id eq "x""#).unwrap()), IdentityFilter::Guid("x".into()));
        assert!(ci_eq("Mona ", "mona"));
    }

    #[test]
    fn pagination_params() {
        assert_eq!(start_index(None), 1);
        assert_eq!(start_index(Some("-3")), 1);
        assert_eq!(start_index(Some(" 0x10 ")), 16);
        assert_eq!(start_index(Some("abc")), 1);
        assert_eq!(count(Some("1000")), 100);
        assert_eq!(count(Some("0")), 30);
        assert_eq!(count(Some("010")), 8);
        assert_eq!(count(Some("1_0")), 10);
        assert_eq!(count(Some("1__0")), 30);
    }

    #[test]
    fn error_body() {
        let e = ScimError::new(500, Some(ScimType::Uniqueness), Some("x".into()));
        assert_eq!(
            serde_json::to_string(&e.to_json()).unwrap(),
            r#"{"schemas":["urn:ietf:params:scim:api:messages:2.0:Error"],"status":500,"scimType":null,"detail":"x"}"#
        );
    }

    #[test]
    fn patch_add_replace_remove() {
        let d = process_operations(
            &data(),
            &ops(
                r#"[{"op":"Replace","value":{"userName":"octo","active":false}},
                    {"op":"add","path":"emails","value":[{"value":"c@d.io","primary":true}]},
                    {"op":"remove","path":"name.givenName"}]"#,
            ),
        )
        .unwrap();
        assert_eq!(d.user_name(), Some("octo"));
        assert!(!d.active());
        assert_eq!(d.primary_email(), Some("c@d.io"));
        assert!(d.fetch("name.givenName").is_none());
        assert_eq!(d.emails(), ["a@b.io", "c@d.io"]);
    }

    #[test]
    fn patch_errors() {
        assert_eq!(process_operations(&data(), &ops(r#"[{"op":"remove"}]"#)), Err(OpError::NoTarget));
        assert_eq!(
            process_operations(&data(), &ops(r#"[{"op":"add","path":"emails","value":[{"value":"nope"}]}]"#)),
            Err(OpError::Invalid(EMAIL_INVALID.into()))
        );
        assert_eq!(
            process_operations(&data(), &ops(r#"[{"op":"replace","value":"x"}]"#)),
            Err(OpError::Invalid(
                r#"Invalid type String for an operation value: {"op" => "replace", "value" => "x"}. Value must be an array or a hash."#
                    .into()
            ))
        );
        assert_eq!(
            process_operations(&data(), &ops(r#"[{"op":"add","path":"members","value":"x"}]"#)),
            Err(OpError::Invalid("Invalid operation value for 'members': x. It should be an array.".into()))
        );
    }

    #[test]
    fn member_operations() {
        let g = UserData::load_scim_group(&Json::parse(r#"{"displayName":"Eng"}"#).unwrap());
        let g = process_operations(
            &g,
            &ops(r#"[{"op":"add","path":"members","value":[{"value":"g1"}]},{"op":"remove","path":"members[value eq \"g2\"]"}]"#),
        )
        .unwrap();
        let m: Vec<_> = g.fetch_all("members").map(|a| (a.value.to_ruby_s(), a.meta("operation").cloned())).collect();
        assert_eq!(m, [("g1".into(), Some(Json::str("add"))), ("g2".into(), Some(Json::str("remove")))]);
        let g = process_operations(&g, &ops(r#"[{"op":"replace","path":"members","value":[]}]"#)).unwrap();
        assert!(g.replace_all_members);
    }
}
