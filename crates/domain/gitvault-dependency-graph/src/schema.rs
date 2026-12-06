//! The request-body validation legacy runs before forwarding a snapshot:
//! `receive_with_openapi` (`app/api/app/input_dependency.rb:297`) against the
//! `snapshot` schema (`app/api/description/components/schemas/snapshot.yaml`,
//! `manifest.yaml`, `dependency.yaml`, `metadata.yaml`).
//!
//! [`Schema`] holds only the keywords those schemas use, and [`validate`]
//! follows `OpenApi::Validation::SchemaValidator#validate_data`
//! (`lib/open_api/validation/schema_validator.rb:52-96`) check for check, so
//! the errors come out in the legacy order with the legacy wording
//! (`lib/open_api/validation/*_error.rb`).

use crate::json::{inspect_str, Json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Object,
    String,
    Integer,
    Number,
    Boolean,
    Array,
}

impl Type {
    fn name(self) -> &'static str {
        match self {
            Type::Object => "object",
            Type::String => "string",
            Type::Integer => "integer",
            Type::Number => "number",
            Type::Boolean => "boolean",
            Type::Array => "array",
        }
    }

    /// `Schema::TYPE_MAP` (`lib/open_api/description/schema.rb:7`).
    fn matches(self, data: &Json) -> bool {
        match (self, data) {
            (Type::Object, Json::Object(_)) | (Type::String, Json::String(_)) | (Type::Boolean, Json::Bool(_)) => true,
            (Type::Array, Json::Array(_)) | (Type::Number, Json::Number(_)) => true,
            (Type::Integer, d) => d.is_integer(),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub enum Additional {
    /// Not set, or `true`: extra keys are allowed.
    #[default]
    Allowed,
    /// `additionalProperties: false`.
    Forbidden,
    /// `additionalProperties: <schema>`.
    Schema(Box<Schema>),
}

#[derive(Clone, Debug, Default)]
pub struct Schema {
    pub ty: Option<Type>,
    pub nullable: bool,
    pub properties: Vec<(&'static str, Schema)>,
    pub required: Vec<&'static str>,
    pub additional: Additional,
    pub max_properties: Option<usize>,
    pub any_of: Option<Vec<Schema>>,
    pub items: Option<Box<Schema>>,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    /// Only `^literal` patterns occur; Ruby's `^` matches at any line start.
    pub pattern: Option<&'static str>,
    /// Only `date-time` occurs.
    pub date_time: bool,
    pub enumeration: Option<Vec<&'static str>>,
}

impl Schema {
    pub fn of(ty: Type) -> Self {
        Self { ty: Some(ty), ..Self::default() }
    }
}

/// One validation error. `public_error` is what the API shows.
#[derive(Clone, Debug, PartialEq)]
pub struct SchemaError {
    pub data_path: Vec<String>,
    pub kind: ErrorKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ErrorKind {
    Nullable,
    Type { expected: &'static str, data: String },
    /// One list of errors per `anyOf` option, and the option types.
    AnyOf { results: Vec<Vec<SchemaError>>, types: Vec<&'static str> },
    MissingKeys(Vec<String>),
    TooManyProperties { given: usize, max: usize },
    AdditionalProperties(Vec<String>),
    MaxLength { max: usize, len: usize },
    MinLength { min: usize, len: usize },
    Pattern { data: String, pattern: &'static str },
    Format { data: String, format: &'static str },
    Enum { data: String, values: Vec<&'static str> },
}

fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 {
        one
    } else {
        many
    }
}

impl SchemaError {
    /// `SchemaError#public_error` (`error.rb:81`).
    pub fn public_error(&self) -> String {
        if self.data_path.is_empty() {
            format!("Invalid input: {}", self.public_message())
        } else {
            format!("Invalid property /{}: {}", self.data_path.join("/"), self.public_message())
        }
    }

    pub fn public_message(&self) -> String {
        match &self.kind {
            ErrorKind::Nullable => "data cannot be null.".into(),
            ErrorKind::Type { expected, data } => format!("`{data}` is not of type `{expected}`."),
            ErrorKind::AnyOf { results, types } => {
                let is_type_only = |r: &Vec<SchemaError>| r.len() == 1 && matches!(r[0].kind, ErrorKind::Type { .. });
                if results.iter().all(is_type_only) {
                    format!("data type must be one of: {}.", types.join(", "))
                } else {
                    let matching: Vec<_> = results.iter().filter(|r| !is_type_only(r)).collect();
                    if matching.len() == 1 {
                        // Legacy joins with a single-quoted '\n': a literal backslash-n.
                        matching[0].iter().map(SchemaError::public_message).collect::<Vec<_>>().join("\\n")
                    } else {
                        "data matches no possible input. See `documentation_url`.".into()
                    }
                }
            }
            ErrorKind::MissingKeys(keys) => {
                format!("object is missing required key{}: {}.", plural(keys.len(), "", "s"), keys.join(", "))
            }
            ErrorKind::TooManyProperties { given, max } => {
                format!("Object has too many properties. Provided: `{given}` Max: `{max}`")
            }
            ErrorKind::AdditionalProperties(keys) => {
                let quoted: Vec<String> = keys.iter().map(|k| inspect_str(k)).collect();
                if quoted.len() == 1 {
                    format!("{} is not a permitted key.", quoted[0])
                } else {
                    format!("{} are not permitted keys.", quoted.join(", "))
                }
            }
            ErrorKind::MaxLength { max, len } => format!(
                "Only {max} character{} allowed; {len} {} supplied.",
                plural(*max, " is", "s are"),
                plural(*len, "was", "were")
            ),
            ErrorKind::MinLength { min, len } => format!(
                "At least {min} character{} allowed; {len} {} supplied.",
                plural(*min, " is", "s are"),
                plural(*len, "was", "were")
            ),
            ErrorKind::Pattern { data, pattern } => {
                format!("{data} does not match `/{}/`.", pattern.replace('/', "\\/"))
            }
            ErrorKind::Format { data, format } => format!("{data} is not a valid {format}"),
            ErrorKind::Enum { data, values } => {
                format!("`{data}` is not a possible value. Must be one of the following: {}.", values.join(", "))
            }
        }
    }
}

/// `SchemaValidator#validate`.
pub fn validate(schema: &Schema, data: &Json) -> Vec<SchemaError> {
    let mut errors = Vec::new();
    validate_data(schema, data, &mut errors, &[]);
    errors
}

fn err(path: &[String], kind: ErrorKind) -> SchemaError {
    SchemaError { data_path: path.to_vec(), kind }
}

fn child(path: &[String], key: impl Into<String>) -> Vec<String> {
    let mut p = path.to_vec();
    p.push(key.into());
    p
}

fn validate_data(schema: &Schema, data: &Json, errors: &mut Vec<SchemaError>, path: &[String]) {
    if matches!(data, Json::Null) {
        if !schema.nullable {
            errors.push(err(path, ErrorKind::Nullable));
        }
        return;
    }

    if let Some(ty) = schema.ty {
        if !ty.matches(data) {
            errors.push(err(path, ErrorKind::Type { expected: ty.name(), data: data.inspect() }));
        }
    }

    if let Some(options) = &schema.any_of {
        let results: Vec<Vec<SchemaError>> = options.iter().map(|s| {
            let mut e = Vec::new();
            validate_data(s, data, &mut e, path);
            e
        }).collect();
        if results.iter().all(|r| !r.is_empty()) {
            let types = options.iter().map(|s| s.ty.map_or("", Type::name)).collect();
            errors.push(err(path, ErrorKind::AnyOf { results, types }));
        }
    }

    match data {
        Json::Object(obj) => {
            for (key, sub) in &schema.properties {
                if let Some((_, v)) = obj.iter().find(|(k, _)| k == key) {
                    validate_data(sub, v, errors, &child(path, *key));
                }
            }
            let missing: Vec<String> = schema
                .required
                .iter()
                .filter(|k| !obj.iter().any(|(ok, _)| ok == *k))
                .map(|k| k.to_string())
                .collect();
            if !missing.is_empty() {
                errors.push(err(path, ErrorKind::MissingKeys(missing)));
            }
            if let Some(max) = schema.max_properties {
                if obj.len() > max {
                    errors.push(err(path, ErrorKind::TooManyProperties { given: obj.len(), max }));
                }
            }
            let extra = obj.iter().filter(|(k, _)| !schema.properties.iter().any(|(pk, _)| pk == k));
            match &schema.additional {
                Additional::Allowed => {}
                Additional::Schema(sub) => {
                    for (k, v) in extra {
                        validate_data(sub, v, errors, &child(path, k.clone()));
                    }
                }
                Additional::Forbidden => {
                    let mut keys: Vec<String> = extra.map(|(k, _)| k.clone()).collect();
                    if !keys.is_empty() {
                        keys.sort();
                        errors.push(err(path, ErrorKind::AdditionalProperties(keys)));
                    }
                }
            }
        }
        Json::Array(items) => {
            if let Some(sub) = &schema.items {
                for (i, v) in items.iter().enumerate() {
                    validate_data(sub, v, errors, &child(path, i.to_string()));
                }
            }
        }
        Json::String(s) => {
            let len = s.chars().count();
            if let Some(max) = schema.max_length {
                if len > max {
                    errors.push(err(path, ErrorKind::MaxLength { max, len }));
                }
            }
            if let Some(min) = schema.min_length {
                if len < min {
                    errors.push(err(path, ErrorKind::MinLength { min, len }));
                }
            }
            if let Some(p) = schema.pattern {
                if !line_start_match(s, p.trim_start_matches('^')) {
                    errors.push(err(path, ErrorKind::Pattern { data: s.clone(), pattern: p }));
                }
            }
            if schema.date_time && !is_xmlschema_time(s) {
                errors.push(err(path, ErrorKind::Format { data: data.inspect(), format: "date-time" }));
            }
            if let Some(values) = &schema.enumeration {
                if !values.contains(&s.as_str()) {
                    errors.push(err(path, ErrorKind::Enum { data: s.clone(), values: values.clone() }));
                }
            }
        }
        _ => {}
    }
}

/// Ruby `s =~ /^prefix/`: `^` matches at the start of any line.
fn line_start_match(s: &str, prefix: &str) -> bool {
    std::iter::once(s).chain(s.match_indices('\n').map(|(i, _)| &s[i + 1..])).any(|line| line.starts_with(prefix))
}

/// Ruby `Time.iso8601` (`Time.xmlschema`): `YYYY-MM-DDTHH:MM:SS(.frac)?(Z|±HH(:?MM)?)?`,
/// surrounding whitespace allowed, then a range check on the fields.
pub fn is_xmlschema_time(s: &str) -> bool {
    parse_xmlschema(s).is_some()
}

/// Parse a Ruby `Time.iso8601` string into Unix seconds (UTC).
pub fn parse_xmlschema(s: &str) -> Option<i64> {
    let s = s.trim_matches(|c: char| c.is_ascii_whitespace());
    let b = s.as_bytes();
    let mut i = 0;
    let neg = b.first() == Some(&b'-');
    if neg {
        i += 1;
    }
    let ys = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == ys {
        return None;
    }
    let year: i64 = s[ys..i].parse().ok()?;
    let year = if neg { -year } else { year };
    let two = |i: usize| -> Option<u32> {
        let d = b.get(i..i + 2)?;
        if d.iter().all(u8::is_ascii_digit) {
            Some(u32::from(d[0] - b'0') * 10 + u32::from(d[1] - b'0'))
        } else {
            None
        }
    };
    let expect = |i: usize, c: u8| b.get(i) == Some(&c);
    if !expect(i, b'-') {
        return None;
    }
    let month = two(i + 1)?;
    if !expect(i + 3, b'-') {
        return None;
    }
    let day = two(i + 4)?;
    if !(b.get(i + 6) == Some(&b'T') || b.get(i + 6) == Some(&b't')) {
        return None;
    }
    let hour = two(i + 7)?;
    if !expect(i + 9, b':') {
        return None;
    }
    let min = two(i + 10)?;
    if !expect(i + 12, b':') {
        return None;
    }
    let sec = two(i + 13)?;
    i += 15;
    if expect(i, b'.') {
        let fs = i + 1;
        i = fs;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == fs {
            return None;
        }
    }
    let mut offset: i64 = 0;
    match b.get(i) {
        None => {}
        Some(b'Z' | b'z') => i += 1,
        Some(&c @ (b'+' | b'-')) => {
            let oh = two(i + 1)?;
            i += 3;
            let mut om = 0;
            if expect(i, b':') {
                om = two(i + 1)?;
                i += 3;
            } else if let Some(m) = two(i) {
                om = m;
                i += 2;
            }
            if oh > 23 || om > 59 {
                return None;
            }
            offset = i64::from(oh * 3600 + om * 60) * if c == b'-' { -1 } else { 1 };
        }
        _ => return None,
    }
    if i != b.len() {
        return None;
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || min > 59 || sec > 60 {
        return None;
    }
    if hour == 24 && (min, sec) != (0, 0) {
        return None;
    }
    let days = crate::time::days_from_civil(year, month, day);
    Some(days * 86_400 + i64::from(hour * 3600 + min * 60 + sec) - offset)
}

/// `metadata.yaml`: up to 8 keys with scalar (or null) values.
fn metadata() -> Schema {
    Schema {
        ty: Some(Type::Object),
        max_properties: Some(8),
        additional: Additional::Schema(Box::new(Schema {
            nullable: true,
            any_of: Some(vec![Schema::of(Type::String), Schema::of(Type::Number), Schema::of(Type::Boolean)]),
            ..Schema::default()
        })),
        ..Schema::default()
    }
}

/// `dependency.yaml`.
fn dependency() -> Schema {
    Schema {
        ty: Some(Type::Object),
        properties: vec![
            ("package_url", Schema { pattern: Some("^pkg"), ..Schema::of(Type::String) }),
            ("metadata", metadata()),
            ("relationship", Schema { enumeration: Some(vec!["direct", "indirect"]), ..Schema::of(Type::String) }),
            ("scope", Schema { enumeration: Some(vec!["runtime", "development"]), ..Schema::of(Type::String) }),
            ("dependencies", Schema { items: Some(Box::new(Schema::of(Type::String))), ..Schema::of(Type::Array) }),
        ],
        additional: Additional::Forbidden,
        ..Schema::default()
    }
}

/// `manifest.yaml`.
fn manifest() -> Schema {
    Schema {
        ty: Some(Type::Object),
        properties: vec![
            ("name", Schema::of(Type::String)),
            (
                "file",
                Schema {
                    properties: vec![("source_location", Schema::of(Type::String))],
                    additional: Additional::Forbidden,
                    ..Schema::of(Type::Object)
                },
            ),
            ("metadata", metadata()),
            ("resolved", Schema { additional: Additional::Schema(Box::new(dependency())), ..Schema::of(Type::Object) }),
        ],
        required: vec!["name"],
        additional: Additional::Forbidden,
        ..Schema::default()
    }
}

/// `snapshot.yaml`, the request body of `dependency-graph/create-repository-snapshot`.
pub fn snapshot_schema() -> Schema {
    Schema {
        ty: Some(Type::Object),
        properties: vec![
            ("version", Schema::of(Type::Integer)),
            (
                "job",
                Schema {
                    properties: vec![
                        ("id", Schema::of(Type::String)),
                        ("correlator", Schema::of(Type::String)),
                        ("html_url", Schema::of(Type::String)),
                    ],
                    required: vec!["id", "correlator"],
                    additional: Additional::Forbidden,
                    ..Schema::of(Type::Object)
                },
            ),
            ("sha", Schema { min_length: Some(40), max_length: Some(64), ..Schema::of(Type::String) }),
            ("ref", Schema { pattern: Some("^refs/"), ..Schema::of(Type::String) }),
            (
                "detector",
                Schema {
                    properties: vec![
                        ("name", Schema::of(Type::String)),
                        ("version", Schema::of(Type::String)),
                        ("url", Schema::of(Type::String)),
                    ],
                    required: vec!["name", "version", "url"],
                    additional: Additional::Forbidden,
                    ..Schema::of(Type::Object)
                },
            ),
            ("metadata", metadata()),
            ("manifests", Schema { additional: Additional::Schema(Box::new(manifest())), ..Schema::of(Type::Object) }),
            ("scanned", Schema { date_time: true, ..Schema::of(Type::String) }),
        ],
        required: vec!["detector", "version", "ref", "sha", "job", "scanned"],
        additional: Additional::Forbidden,
        ..Schema::default()
    }
}

/// `deliver_openapi_validation_error!` (`input_dependency.rb:286`): the 422
/// message for a list of errors.
pub fn invalid_request_message(errors: &[SchemaError]) -> String {
    let lines: Vec<String> = errors.iter().map(SchemaError::public_error).collect();
    format!("Invalid request.\n\n{}", lines.join("\n"))
}
