//! Request bodies and query parameters. The start schemas are
//! `app/api/schemas/v3/schemas/migration.json` (user: `additionalProperties:
//! false`) and the OpenAPI operation `migrations/start-for-org` (adds
//! `org_metadata_only`, extra keys allowed). Validation messages follow the
//! JSON schema validator's wording used elsewhere in this workspace.

use serde_json::Value;

use gitvault_migrations::ExportOptions;

use crate::json::Fail;

/// `receive`: no body is `None`; malformed JSON is 400.
pub fn parse(raw: &[u8]) -> Result<Option<Value>, Fail> {
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    serde_json::from_slice(raw).map(Some).map_err(|_| Fail::new(400, "Problems parsing JSON"))
}

fn inspect(v: &Value) -> String {
    v.to_string()
}

const USER_KEYS: [&str; 8] = [
    "lock_repositories",
    "exclude_metadata",
    "exclude_git_data",
    "exclude_attachments",
    "exclude_releases",
    "exclude_owner_projects",
    "exclude",
    "repositories",
];

const FLAGS: [&str; 7] = [
    "lock_repositories",
    "exclude_metadata",
    "exclude_git_data",
    "exclude_attachments",
    "exclude_releases",
    "exclude_owner_projects",
    "org_metadata_only",
];

/// A validated start request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartBody {
    pub repositories: Vec<String>,
    pub options: ExportOptions,
    pub exclude: Vec<String>,
}

/// Validates a start body. `org` selects the organization operation.
pub fn start(body: Option<Value>, org: bool) -> Result<StartBody, Fail> {
    let body = body.unwrap_or_else(|| Value::Object(Default::default()));
    let Value::Object(map) = &body else {
        return Err(Fail::invalid(&[format!("{} is not an object.", inspect(&body))]));
    };
    let mut errs = Vec::new();
    if !org {
        let extra: Vec<&String> = map.keys().filter(|k| !USER_KEYS.contains(&k.as_str())).collect();
        match extra.as_slice() {
            [] => {}
            [one] => errs.push(format!("{one:?} is not a permitted key.")),
            many => errs.push(format!(
                "{} are not permitted keys.",
                many.iter().map(|k| format!("{k:?}")).collect::<Vec<_>>().join(", ")
            )),
        }
    }
    let mut flag = |name: &str| -> bool {
        if name == "org_metadata_only" && !org {
            return false;
        }
        match map.get(name) {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(other) => {
                errs.push(format!("For 'properties/{name}', {} is not a boolean.", inspect(other)));
                false
            }
        }
    };
    let options = ExportOptions {
        lock_repositories: flag(FLAGS[0]),
        exclude_metadata: flag(FLAGS[1]),
        exclude_git_data: flag(FLAGS[2]),
        exclude_attachments: flag(FLAGS[3]),
        exclude_releases: flag(FLAGS[4]),
        exclude_owner_projects: flag(FLAGS[5]),
        org_metadata_only: flag(FLAGS[6]),
    };
    let mut repositories = Vec::new();
    match map.get("repositories") {
        None => errs.push("\"repositories\" wasn't supplied.".into()),
        Some(Value::Array(items)) => {
            for item in items {
                match item.as_str() {
                    Some(s) => repositories.push(s.to_owned()),
                    None => errs.push(format!("For 'items', {} is not a string.", inspect(item))),
                }
            }
        }
        Some(other) => errs.push(format!("For 'properties/repositories', {} is not an array.", inspect(other))),
    }
    let mut exclude = Vec::new();
    match map.get("exclude") {
        None => {}
        Some(Value::Array(items)) => {
            for item in items {
                match item.as_str() {
                    Some("repositories") => exclude.push("repositories".to_owned()),
                    _ => errs.push(format!("For 'items', {} is not a member of [\"repositories\"].", inspect(item))),
                }
            }
        }
        Some(other) => errs.push(format!("For 'properties/exclude', {} is not an array.", inspect(other))),
    }
    if !errs.is_empty() {
        return Err(Fail::invalid(&errs));
    }
    Ok(StartBody { repositories, options, exclude })
}

/// The user delete-archive and unlock schemas: `null` or `{}`
/// (`additionalProperties: false`).
pub fn empty_object(body: Option<Value>) -> Result<(), Fail> {
    match body {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(m)) if m.is_empty() => Ok(()),
        Some(Value::Object(m)) => {
            let keys: Vec<String> = m.keys().map(|k| format!("{k:?}")).collect();
            Err(Fail::invalid(&[if keys.len() == 1 {
                format!("{} is not a permitted key.", keys[0])
            } else {
                format!("{} are not permitted keys.", keys.join(", "))
            }]))
        }
        Some(other) => Err(Fail::invalid(&[format!("{} is not a null or object.", inspect(&other))])),
    }
}

/// Decoded query pairs.
pub fn query_pairs(raw: Option<&str>) -> Vec<(String, String)> {
    fn decode(s: &str) -> String {
        let s = s.replace('+', " ");
        let b = s.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    raw.unwrap_or_default()
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (decode(k), decode(v)),
            None => (decode(p), String::new()),
        })
        .collect()
}

/// `params.fetch(:exclude, [])` through `coerce_array`: `exclude[]=a`,
/// or a comma-separated `exclude=a,b`.
pub fn query_exclude(pairs: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (k, v) in pairs {
        if k == "exclude[]" {
            out.push(v.clone());
        } else if k == "exclude" {
            out.extend(v.split(',').map(str::to_owned));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn start_bodies() {
        let b = start(Some(json!({"repositories": ["a/b"], "lock_repositories": true, "exclude": ["repositories"]})), false).unwrap();
        assert_eq!(b.repositories, ["a/b"]);
        assert!(b.options.lock_repositories);
        assert_eq!(b.exclude, ["repositories"]);

        let e = start(Some(json!({"lock_repositories": "yes"})), false).unwrap_err();
        assert_eq!(
            e.message,
            "Invalid request.\n\nFor 'properties/lock_repositories', \"yes\" is not a boolean.\n\"repositories\" wasn't supplied."
        );
        let e = start(Some(json!({"repositories": [], "org_metadata_only": true})), false).unwrap_err();
        assert_eq!(e.message, "Invalid request.\n\n\"org_metadata_only\" is not a permitted key.");
        let b = start(Some(json!({"repositories": [], "org_metadata_only": true, "use_octoshift": true})), true).unwrap();
        assert!(b.options.org_metadata_only);
    }

    #[test]
    fn excludes() {
        let q = query_pairs(Some("exclude[]=repositories&page=2"));
        assert_eq!(query_exclude(&q), ["repositories"]);
        assert_eq!(query_exclude(&query_pairs(Some("exclude=repositories,x"))), ["repositories", "x"]);
    }

    #[test]
    fn empty_objects() {
        assert!(empty_object(None).is_ok());
        assert!(empty_object(Some(json!({}))).is_ok());
        assert_eq!(empty_object(Some(json!({"a": 1}))).unwrap_err().message, "Invalid request.\n\n\"a\" is not a permitted key.");
    }
}
