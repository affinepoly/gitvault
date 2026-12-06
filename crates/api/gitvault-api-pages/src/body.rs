//! Request bodies: `receive_with_openapi` (`app/api/app/input_dependency.rb:297`)
//! against the request schemas of the Pages operations
//! (`app/api/description/operations/repos/*pages*.yaml`), with the public
//! messages of `lib/open_api/validation/*_error.rb`.

use serde_json::{Map, Value};

use crate::serial::Fail;

/// Ruby `inspect` of a JSON value, as `InvalidTypeError` prints it.
pub fn ruby_inspect(v: &Value) -> String {
    match v {
        Value::Null => "nil".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("{s:?}"),
        Value::Array(a) => format!("[{}]", a.iter().map(ruby_inspect).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => {
            if o.is_empty() {
                return "{}".into();
            }
            let parts: Vec<String> = o.iter().map(|(k, v)| format!("{k:?} => {}", ruby_inspect(v))).collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Ruby `to_s` of a JSON value, as `InvalidEnumMemberError` prints it.
fn ruby_to_s(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => ruby_inspect(other),
    }
}

/// One schema error, `SchemaError#public_error`.
fn at(path: &str, msg: String) -> String {
    if path.is_empty() {
        format!("Invalid input: {msg}")
    } else {
        format!("Invalid property {path}: {msg}")
    }
}

fn type_error(v: &Value, ty: &str) -> String {
    format!("`{}` is not of type `{ty}`.", ruby_inspect(v))
}

fn enum_error(v: &Value, members: &[&str]) -> String {
    format!("`{}` is not a possible value. Must be one of the following: {}.", ruby_to_s(v), members.join(", "))
}

fn missing(keys: &[&str]) -> String {
    let s = if keys.len() == 1 { "" } else { "s" };
    format!("object is missing required key{s}: {}.", keys.join(", "))
}

fn type_matches(v: &Value, ty: &str) -> bool {
    match ty {
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "number" => v.is_number(),
        "integer" => v.as_i64().is_some() || v.as_u64().is_some(),
        "object" => v.is_object(),
        "array" => v.is_array(),
        _ => true,
    }
}

/// A typed scalar property, optionally an enum and nullable.
fn check_scalar(errs: &mut Vec<String>, path: &str, v: &Value, ty: &str, members: Option<&[&str]>, nullable: bool) {
    if v.is_null() {
        if !nullable {
            errs.push(at(path, "data cannot be null.".into()));
        }
        return;
    }
    if !type_matches(v, ty) {
        errs.push(at(path, type_error(v, ty)));
        return;
    }
    if let (Some(m), Value::String(s)) = (members, v) {
        if !m.contains(&s.as_str()) {
            errs.push(at(path, enum_error(v, m)));
        }
    }
}

/// The parsed body: `None` for an empty body (Rack reads `nil`).
pub fn parse(body: &[u8]) -> Result<Option<Value>, Fail> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    serde_json::from_slice(body).map(Some).map_err(|_| Fail::new(400, "Problems parsing JSON"))
}

fn object<'a>(errs: &mut Vec<String>, v: &'a Value) -> Option<&'a Map<String, Value>> {
    match v {
        Value::Object(m) => Some(m),
        other => {
            errs.push(at("", type_error(other, "object")));
            None
        }
    }
}

fn done(errs: Vec<String>, data: Option<Value>) -> Result<Map<String, Value>, Fail> {
    if !errs.is_empty() {
        return Err(Fail::invalid(&errs));
    }
    Ok(match data {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    })
}

const BUILD_TYPES: [&str; 2] = ["legacy", "workflow"];
const SUBDIRS: [&str; 2] = ["/", "/docs"];

/// `create-pages-site.yaml`: nullable object, `anyOf` required `source` or
/// `build_type`; `source` needs `branch`.
pub fn create_site(body: &[u8]) -> Result<Map<String, Value>, Fail> {
    let data = parse(body)?;
    let mut errs = Vec::new();
    if let Some(v) = &data {
        if !v.is_null() {
            if let Some(m) = object(&mut errs, v) {
                if !m.contains_key("source") && !m.contains_key("build_type") {
                    errs.push(at("", "data matches no possible input. See `documentation_url`.".into()));
                }
                if let Some(bt) = m.get("build_type") {
                    check_scalar(&mut errs, "/build_type", bt, "string", Some(&BUILD_TYPES), false);
                }
                if let Some(src) = m.get("source") {
                    match src {
                        Value::Object(s) => {
                            if let Some(b) = s.get("branch") {
                                check_scalar(&mut errs, "/source/branch", b, "string", None, false);
                            }
                            if let Some(p) = s.get("path") {
                                check_scalar(&mut errs, "/source/path", p, "string", Some(&SUBDIRS), false);
                            }
                            if !s.contains_key("branch") {
                                errs.push(at("/source", missing(&["branch"])));
                            }
                        }
                        Value::Null => errs.push(at("/source", "data cannot be null.".into())),
                        other => errs.push(at("/source", type_error(other, "object"))),
                    }
                }
            }
        }
    }
    done(errs, data)
}

const UPDATE_KEYS: [&str; 5] = ["build_type", "source", "cname", "public", "https_enforced"];
const LEGACY_SOURCES: [&str; 3] = ["gh-pages", "master", "master /docs"];

/// `update-information-about-pages-site.yaml`.
pub fn update_site(body: &[u8]) -> Result<Map<String, Value>, Fail> {
    let data = parse(body)?;
    let mut errs = Vec::new();
    match &data {
        None | Some(Value::Null) => errs.push(at("", "data cannot be null.".into())),
        Some(v) => {
            if let Some(m) = object(&mut errs, v) {
                if !UPDATE_KEYS.iter().any(|k| m.contains_key(*k)) {
                    errs.push(at("", "data matches no possible input. See `documentation_url`.".into()));
                }
                if let Some(c) = m.get("cname") {
                    check_scalar(&mut errs, "/cname", c, "string", None, true);
                }
                if let Some(h) = m.get("https_enforced") {
                    check_scalar(&mut errs, "/https_enforced", h, "boolean", None, false);
                }
                if let Some(p) = m.get("public") {
                    check_scalar(&mut errs, "/public", p, "boolean", None, false);
                }
                if let Some(bt) = m.get("build_type") {
                    check_scalar(&mut errs, "/build_type", bt, "string", Some(&BUILD_TYPES), false);
                }
                if let Some(src) = m.get("source") {
                    // anyOf: [string enum, object{branch, path} required both]
                    match src {
                        Value::String(_) => {
                            let mut e = Vec::new();
                            check_scalar(&mut e, "/source", src, "string", Some(&LEGACY_SOURCES), false);
                            if !e.is_empty() {
                                errs.push(at("/source", enum_error(src, &LEGACY_SOURCES)));
                            }
                        }
                        Value::Object(s) => {
                            let mut sub = Vec::new();
                            if let Some(b) = s.get("branch") {
                                if !b.is_string() {
                                    sub.push(type_error(b, "string"));
                                }
                            }
                            if let Some(p) = s.get("path") {
                                if !p.is_string() {
                                    sub.push(type_error(p, "string"));
                                } else if !SUBDIRS.contains(&p.as_str().unwrap_or("")) {
                                    sub.push(enum_error(p, &SUBDIRS));
                                }
                            }
                            let miss: Vec<&str> = ["branch", "path"].into_iter().filter(|k| !s.contains_key(*k)).collect();
                            if !miss.is_empty() {
                                sub.push(missing(&miss));
                            }
                            if !sub.is_empty() {
                                // `matching_type_errors.first.errors.map(&:public_message).join('\n')`
                                // joins with a literal backslash-n.
                                errs.push(at("/source", sub.join("\\n")));
                            }
                        }
                        Value::Null => errs.push(at("/source", "data cannot be null.".into())),
                        _ => errs.push(at("/source", "data type must be one of: string, object.".into())),
                    }
                }
            }
        }
    }
    done(errs, data)
}

/// `create-pages-deployment.yaml`: requires `pages_build_version` and `oidc_token`.
pub fn create_deployment(body: &[u8]) -> Result<Map<String, Value>, Fail> {
    let data = parse(body)?;
    let mut errs = Vec::new();
    match &data {
        None | Some(Value::Null) => errs.push(at("", "data cannot be null.".into())),
        Some(v) => {
            if let Some(m) = object(&mut errs, v) {
                for (k, ty) in [
                    ("artifact_id", "number"),
                    ("artifact_url", "string"),
                    ("environment", "string"),
                    ("pages_build_version", "string"),
                    ("oidc_token", "string"),
                    ("preview", "boolean"),
                ] {
                    if let Some(x) = m.get(k) {
                        check_scalar(&mut errs, &format!("/{k}"), x, ty, None, false);
                    }
                }
                let miss: Vec<&str> =
                    ["pages_build_version", "oidc_token"].into_iter().filter(|k| !m.contains_key(*k)).collect();
                if !miss.is_empty() {
                    errs.push(at("", missing(&miss)));
                }
            }
        }
    }
    done(errs, data)
}

/// Operations without a request body (`delete-pages-site`,
/// `request-pages-build`): any parsable body is accepted.
pub fn no_schema(body: &[u8]) -> Result<(), Fail> {
    parse(body).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(r: Result<Map<String, Value>, Fail>) -> String {
        r.unwrap_err().message
    }

    #[test]
    fn create_messages() {
        assert!(create_site(b"").is_ok());
        assert_eq!(
            msg(create_site(br#"{}"#)),
            "Invalid request.\n\nInvalid input: data matches no possible input. See `documentation_url`."
        );
        assert_eq!(
            msg(create_site(br#"{"build_type":"x"}"#)),
            "Invalid request.\n\nInvalid property /build_type: `x` is not a possible value. Must be one of the following: legacy, workflow."
        );
        assert_eq!(
            msg(create_site(br#"{"source":{"path":"/docs"}}"#)),
            "Invalid request.\n\nInvalid property /source: object is missing required key: branch."
        );
        assert_eq!(msg(create_site(b"{")), "Problems parsing JSON");
    }

    #[test]
    fn update_messages() {
        assert_eq!(msg(update_site(b"")), "Invalid request.\n\nInvalid input: data cannot be null.");
        assert_eq!(
            msg(update_site(br#"{"source":"main"}"#)),
            "Invalid request.\n\nInvalid property /source: `main` is not a possible value. Must be one of the following: gh-pages, master, master /docs."
        );
        assert_eq!(
            msg(update_site(br#"{"source":5}"#)),
            "Invalid request.\n\nInvalid property /source: data type must be one of: string, object."
        );
        assert_eq!(
            msg(update_site(br#"{"https_enforced":"yes"}"#)),
            "Invalid request.\n\nInvalid property /https_enforced: `\"yes\"` is not of type `boolean`."
        );
        assert!(update_site(br#"{"cname":null}"#).is_ok());
    }

    #[test]
    fn deployment_messages() {
        assert_eq!(
            msg(create_deployment(br#"{}"#)),
            "Invalid request.\n\nInvalid input: object is missing required keys: pages_build_version, oidc_token."
        );
    }
}
