//! `validate_json_hash! :request` (`lfs.rb:220`) against
//! `app/api/schemas/lfs/v1-batch-request.json`, with the messages of the
//! vendored `json_schema` gem (0.20.9): each error is
//! `"<data pointer>: failed schema <schema pointer>: <message>"`
//! (`JsonSchema::ValidationError#to_s`), all errors are collected (not fail
//! fast), and the list is joined with `to_sentence`.

use serde_json::Value;

/// Ruby `inspect` of a parsed JSON value (Ruby 3.4+ hash syntax).
pub fn ruby_inspect(v: &Value) -> String {
    match v {
        Value::Null => "nil".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => Value::String(s.clone()).to_string(),
        Value::Array(a) => format!("[{}]", a.iter().map(ruby_inspect).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => {
            if m.is_empty() {
                return "{}".into();
            }
            let items: Vec<String> =
                m.iter().map(|(k, v)| format!("{} => {}", Value::String(k.clone()), ruby_inspect(v))).collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

/// Rails `Array#to_sentence`.
pub fn to_sentence(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [init @ .., last] => format!("{}, and {last}", init.join(", ")),
    }
}

/// `JsonSchema::ErrorFormatter.to_list` for one type.
fn a_type(t: &str) -> String {
    if t.starts_with(['a', 'e', 'i', 'o', 'u']) {
        format!("an {t}")
    } else {
        format!("a {t}")
    }
}

fn type_error(data_ptr: &str, schema_ptr: &str, key: &str, v: &Value, t: &str) -> String {
    format!("{data_ptr}: failed schema {schema_ptr}: For '{key}', {} is not {}.", ruby_inspect(v), a_type(t))
}

fn missing(data_ptr: &str, schema_ptr: &str, keys: &[&str]) -> String {
    let joined = keys.join("\", \"");
    let verb = if keys.len() == 1 { "wasn't" } else { "weren't" };
    format!("{data_ptr}: failed schema {schema_ptr}: \"{joined}\" {verb} supplied.")
}

/// The batch request schema's errors for a JSON object body, in the order
/// the validator finds them.
pub fn batch_request_errors(body: &serde_json::Map<String, Value>) -> Vec<String> {
    let mut errs = Vec::new();
    // properties (validate_properties), in schema order.
    if let Some(op) = body.get("operation") {
        if !op.is_string() {
            errs.push(type_error("#/operation", "#/properties/operation", "properties/operation", op, "string"));
        }
    }
    if let Some(objects) = body.get("objects") {
        match objects {
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    let dp = format!("#/objects/{i}");
                    let sp = "#/properties/objects/items";
                    let Value::Object(o) = item else {
                        errs.push(type_error(&dp, sp, "items", item, "object"));
                        continue;
                    };
                    // additionalProperties: false
                    let mut extra: Vec<&str> =
                        o.keys().map(String::as_str).filter(|k| *k != "oid" && *k != "size").collect();
                    if !extra.is_empty() {
                        extra.sort();
                        let msg = if extra.len() == 1 { "is not a permitted key." } else { "are not permitted keys." };
                        errs.push(format!("{dp}: failed schema {sp}: \"{}\" {msg}", extra.join("\", \"")));
                    }
                    if let Some(oid) = o.get("oid") {
                        if !oid.is_string() {
                            errs.push(type_error(&format!("{dp}/oid"), &format!("{sp}/properties/oid"), "properties/oid", oid, "string"));
                        }
                    }
                    if let Some(size) = o.get("size") {
                        if !size.is_number() {
                            errs.push(type_error(&format!("{dp}/size"), &format!("{sp}/properties/size"), "properties/size", size, "number"));
                        }
                    }
                    let absent: Vec<&str> = ["oid", "size"].into_iter().filter(|k| !o.contains_key(*k)).collect();
                    if !absent.is_empty() {
                        errs.push(missing(&dp, sp, &absent));
                    }
                }
            }
            other => errs.push(type_error("#/objects", "#/properties/objects", "properties/objects", other, "array")),
        }
    }
    // required
    let absent: Vec<&str> = ["objects", "operation"].into_iter().filter(|k| !body.contains_key(*k)).collect();
    if !absent.is_empty() {
        errs.push(missing("#", "#", &absent));
    }
    errs
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn errs(v: Value) -> Vec<String> {
        batch_request_errors(v.as_object().unwrap())
    }

    #[test]
    fn messages() {
        assert_eq!(errs(json!({})), vec!["#: failed schema #: \"objects\", \"operation\" weren't supplied."]);
        assert_eq!(
            errs(json!({"operation": 1, "objects": [1, {"oid": 2, "x": true}]})),
            vec![
                "#/operation: failed schema #/properties/operation: For 'properties/operation', 1 is not a string.",
                "#/objects/0: failed schema #/properties/objects/items: For 'items', 1 is not an object.",
                "#/objects/1: failed schema #/properties/objects/items: \"x\" is not a permitted key.",
                "#/objects/1/oid: failed schema #/properties/objects/items/properties/oid: For 'properties/oid', 2 is not a string.",
                "#/objects/1: failed schema #/properties/objects/items: \"size\" wasn't supplied.",
            ]
        );
        assert_eq!(
            errs(json!({"operation": "download", "objects": {"a": null}})),
            vec!["#/objects: failed schema #/properties/objects: For 'properties/objects', {\"a\" => nil} is not an array."]
        );
    }

    #[test]
    fn sentences() {
        let s = |v: &[&str]| to_sentence(&v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(s(&["a"]), "a");
        assert_eq!(s(&["a", "b"]), "a and b");
        assert_eq!(s(&["a", "b", "c"]), "a, b, and c");
    }
}
