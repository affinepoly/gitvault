//! Request bodies: `receive` (app/api/app/input_dependency.rb:161-179), the
//! `json_schema` gem checks behind `receive_with_schema`
//! (`vendor/gems/.../json_schema-0.20.9/lib/json_schema/validator.rb`) and
//! the OpenAPI checks behind `receive_with_openapi`
//! (lib/open_api/validation/schema_validator.rb), for the schemas these
//! endpoints use.

use serde_json::{Map, Value};

use crate::error::Fail;

/// Ruby `inspect` of a parsed JSON value (Ruby 4: `{"a" => 1}`).
pub fn inspect(v: &Value) -> String {
    match v {
        Value::Null => "nil".into(),
        Value::Array(a) => format!("[{}]", a.iter().map(inspect).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => {
            if m.is_empty() {
                "{}".into()
            } else {
                format!("{{{}}}", m.iter().map(|(k, v)| format!("{} => {}", Value::String(k.clone()), inspect(v))).collect::<Vec<_>>().join(", "))
            }
        }
        other => other.to_string(),
    }
}

/// `receive_json`: blank is `None`; malformed JSON is 400.
pub fn parse(raw: &[u8]) -> Result<Option<Value>, Fail> {
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    serde_json::from_slice(raw).map(Some).map_err(|_| Fail::new(400, "Problems parsing JSON"))
}

/// `receive_with_schema(..., skip_validation: true)`: anything but an
/// object becomes `{}`.
pub fn lenient_object(raw: &[u8]) -> Result<Map<String, Value>, Fail> {
    Ok(match parse(raw)? {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    })
}

/// `receive(Hash, required: false)`: a body that is present must be an object.
pub fn optional_object(raw: &[u8]) -> Result<Map<String, Value>, Fail> {
    match parse(raw)? {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(m)) => Ok(m),
        Some(_) => Err(Fail::new(400, "Body should be a JSON object")),
    }
}

// ------------------------------------------------------------ json_schema

/// JSON types, named as the `json_schema` gem names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ty {
    Object,
    Null,
    Str,
    Int,
    Arr,
}

impl Ty {
    fn name(self) -> &'static str {
        match self {
            Ty::Object => "object",
            Ty::Null => "null",
            Ty::Str => "string",
            Ty::Int => "integer",
            Ty::Arr => "array",
        }
    }

    fn matches(self, v: &Value) -> bool {
        match self {
            Ty::Object => v.is_object(),
            Ty::Null => v.is_null(),
            Ty::Str => v.is_string(),
            Ty::Int => v.is_i64() || v.is_u64(),
            Ty::Arr => v.is_array(),
        }
    }
}

/// `ErrorFormatter.to_list`.
fn to_list(types: &[Ty]) -> String {
    let names: Vec<&str> = types.iter().map(|t| t.name()).collect();
    let joined = match names.as_slice() {
        [one] => (*one).to_owned(),
        [a, b] => format!("{a} or {b}"),
        [init @ .., last] => format!("{}, or {last}", init.join(", ")),
        [] => String::new(),
    };
    let article = if joined.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
    format!("{article} {joined}")
}

fn type_error(key: &str, v: &Value, types: &[Ty]) -> String {
    format!("For '{key}', {} is not {}.", inspect(v), to_list(types))
}

/// A link schema: the top-level type, typed properties (arrays carry an
/// item type), `required`, an `anyOf` of `required` sets and
/// `additionalProperties: false`.
pub struct LinkSchema {
    /// `links/<n>/schema`.
    pub fragment: &'static str,
    pub types: &'static [Ty],
    pub properties: &'static [(&'static str, Ty, Option<Ty>)],
    pub required: &'static [&'static str],
    pub any_of_required: &'static [&'static [&'static str]],
    pub closed: bool,
}

fn required_message(missing: &[&str]) -> String {
    let mut m: Vec<&str> = missing.to_vec();
    m.sort();
    format!("\"{}\" {} supplied.", m.join("\", \""), if m.len() == 1 { "wasn't" } else { "weren't" })
}

impl LinkSchema {
    /// The error messages, as `ValidationResult#error_messages` lists them
    /// (errors, then their sub-errors).
    pub fn errors(&self, data: &Value) -> Vec<String> {
        let mut errs = Vec::new();
        let mut subs = Vec::new();
        // validate_any_of
        if !self.any_of_required.is_empty() {
            let failures: Vec<String> = self
                .any_of_required
                .iter()
                .filter_map(|req| {
                    let obj = data.as_object()?;
                    let missing: Vec<&str> = req.iter().copied().filter(|k| !obj.contains_key(*k)).collect();
                    (!missing.is_empty()).then(|| required_message(&missing))
                })
                .collect();
            if failures.len() == self.any_of_required.len() {
                errs.push("No subschema in \"anyOf\" matched.".to_owned());
                subs.extend(failures);
            }
        }
        // validate_type
        if !self.types.iter().any(|t| t.matches(data)) {
            errs.push(type_error(self.fragment, data, self.types));
        }
        if let Some(obj) = data.as_object() {
            if self.closed {
                let mut extra: Vec<&String> = obj.keys().filter(|k| !self.properties.iter().any(|(p, _, _)| p == k)).collect();
                extra.sort();
                if !extra.is_empty() {
                    let quoted = extra.iter().map(|k| k.as_str()).collect::<Vec<_>>().join("\", \"");
                    errs.push(if extra.len() == 1 {
                        format!("\"{quoted}\" is not a permitted key.")
                    } else {
                        format!("\"{quoted}\" are not permitted keys.")
                    });
                }
            }
            for (name, ty, item) in self.properties {
                let Some(v) = obj.get(*name) else { continue };
                if !ty.matches(v) {
                    errs.push(type_error(&format!("properties/{name}"), v, &[*ty]));
                } else if let (Some(item), Some(a)) = (item, v.as_array()) {
                    for x in a.iter().filter(|x| !item.matches(x)) {
                        errs.push(type_error("items", x, &[*item]));
                    }
                }
            }
            let missing: Vec<&str> = self.required.iter().copied().filter(|k| !obj.contains_key(*k)).collect();
            if !missing.is_empty() {
                errs.push(required_message(&missing));
            }
        }
        errs.extend(subs);
        errs
    }

    /// `receive_with_schema(resource, rel)`: parse, validate, and return the
    /// object (`{}` for null).
    pub fn receive(&self, raw: &[u8]) -> Result<Map<String, Value>, Fail> {
        let data = parse(raw)?.unwrap_or(Value::Null);
        let errs = self.errors(&data);
        if !errs.is_empty() {
            return Err(Fail::invalid_request(&errs));
        }
        Ok(data.as_object().cloned().unwrap_or_default())
    }
}

// ---------------------------------------------------------------- OpenAPI

/// OpenAPI property types used here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OaTy {
    Str,
    Bool,
}

impl OaTy {
    fn name(self) -> &'static str {
        match self {
            OaTy::Str => "string",
            OaTy::Bool => "boolean",
        }
    }

    fn matches(self, v: &Value) -> bool {
        match self {
            OaTy::Str => v.is_string(),
            OaTy::Bool => v.is_boolean(),
        }
    }
}

/// An object request body schema (`receive_with_openapi`).
pub struct OpenApiBody {
    pub properties: &'static [(&'static str, OaTy)],
    pub required: &'static [&'static str],
}

impl OpenApiBody {
    /// `SchemaValidator#validate_data` messages, as `public_error`.
    pub fn errors(&self, data: &Value) -> Vec<String> {
        let mut errs = Vec::new();
        let Some(obj) = data.as_object() else {
            errs.push(if data.is_null() {
                "Invalid input: data cannot be null.".to_owned()
            } else {
                format!("Invalid input: `{}` is not of type `object`.", inspect(data))
            });
            return errs;
        };
        for (name, ty) in self.properties {
            match obj.get(*name) {
                None => {}
                Some(Value::Null) => errs.push(format!("Invalid property /{name}: data cannot be null.")),
                Some(v) if !ty.matches(v) => {
                    errs.push(format!("Invalid property /{name}: `{}` is not of type `{}`.", inspect(v), ty.name()))
                }
                Some(_) => {}
            }
        }
        let missing: Vec<&str> = self.required.iter().copied().filter(|k| !obj.contains_key(*k)).collect();
        if !missing.is_empty() {
            errs.push(format!(
                "Invalid input: object is missing required key{}: {}.",
                if missing.len() == 1 { "" } else { "s" },
                missing.join(", ")
            ));
        }
        errs
    }

    pub fn receive(&self, raw: &[u8]) -> Result<Map<String, Value>, Fail> {
        let data = parse(raw)?.unwrap_or(Value::Null);
        let errs = self.errors(&data);
        if !errs.is_empty() {
            return Err(Fail::invalid_request(&errs));
        }
        Ok(data.as_object().cloned().unwrap_or_default())
    }
}

/// A scalar body value as Ruby would turn it into a string attribute
/// (`to_s`); `None` for null or missing.
pub fn string_attr(m: &Map<String, Value>, key: &str) -> Option<String> {
    match m.get(key)? {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TOPICS: LinkSchema = LinkSchema {
        fragment: "links/0/schema",
        types: &[Ty::Object],
        properties: &[("names", Ty::Arr, Some(Ty::Str))],
        required: &["names"],
        any_of_required: &[],
        closed: false,
    };

    #[test]
    fn json_schema_messages() {
        assert_eq!(TOPICS.errors(&Value::Null), vec!["For 'links/0/schema', nil is not an object."]);
        assert_eq!(TOPICS.errors(&json!({})), vec!["\"names\" wasn't supplied."]);
        assert_eq!(TOPICS.errors(&json!({"names": "x"})), vec!["For 'properties/names', \"x\" is not an array."]);
        assert_eq!(TOPICS.errors(&json!({"names": [1]})), vec!["For 'items', 1 is not a string."]);
        assert_eq!(inspect(&json!([1, "a", {"k": null}])), "[1, \"a\", {\"k\" => nil}]");
    }

    #[test]
    fn openapi_messages() {
        let s = OpenApiBody { properties: &[("a", OaTy::Str), ("b", OaTy::Bool)], required: &["a", "c"] };
        assert_eq!(
            s.errors(&json!({"a": 1, "b": null})),
            vec![
                "Invalid property /a: `1` is not of type `string`.",
                "Invalid property /b: data cannot be null.",
                "Invalid input: object is missing required key: c."
            ]
        );
        assert_eq!(s.errors(&Value::Null), vec!["Invalid input: data cannot be null."]);
    }
}
