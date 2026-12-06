//! Ordered JSON text. `serde_json::Value` sorts keys in this workspace, and
//! payload key order must match the legacy hashes, so objects are written as
//! ordered pairs. Nested hashes owned by other domains (issue, pull request,
//! user) arrive as JSON text ([`Json`]).

use std::fmt;

/// Validated JSON text.
#[derive(Clone, PartialEq, Eq)]
pub struct Json(String);

impl Json {
    /// `None` if `text` is not valid JSON.
    pub fn parse(text: impl Into<String>) -> Option<Self> {
        let text = text.into();
        serde_json::from_str::<serde_json::Value>(&text).ok()?;
        Some(Self(text))
    }

    pub fn null() -> Self {
        Self("null".into())
    }

    /// A scalar, list or [`Obj`] as JSON.
    pub fn value<T: Serializable + ?Sized>(v: &T) -> Self {
        Self(v.to_json())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Appends keys to an object (Ruby `hash.merge`): keys already present
    /// keep their place and take the new value. Anything but an object is
    /// returned unchanged.
    pub fn merge(&self, extra: &Obj) -> Json {
        let Ok(serde_json::Value::Object(_)) = serde_json::from_str::<serde_json::Value>(&self.0) else {
            return self.clone();
        };
        // Split the top-level members by re-reading them in order.
        let members = top_level_members(&self.0);
        let mut out = Obj::new();
        for (k, v) in members {
            match extra.get(&k) {
                Some(new) => out = out.raw_owned(k, new.clone()),
                None => out = out.raw_owned(k, v),
            }
        }
        for (k, v) in &extra.0 {
            if !out.0.iter().any(|(ok, _)| ok == k) {
                out = out.raw_owned(k.clone(), v.clone());
            }
        }
        out.build()
    }
}

impl fmt::Debug for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Scalars and lists that serialize to JSON text.
pub trait Serializable {
    fn to_json(&self) -> String;
}

macro_rules! via_serde {
    ($($t:ty),*) => {$(
        impl Serializable for $t {
            fn to_json(&self) -> String {
                serde_json::to_string(self).expect("scalar serializes")
            }
        }
    )*};
}
via_serde!(str, String, bool, u64, i64, u32, usize);

impl<T: Serializable> Serializable for Option<T> {
    fn to_json(&self) -> String {
        match self {
            Some(v) => v.to_json(),
            None => "null".into(),
        }
    }
}

impl Serializable for Json {
    fn to_json(&self) -> String {
        self.0.clone()
    }
}

impl Serializable for Obj {
    fn to_json(&self) -> String {
        self.clone().build().0
    }
}

impl<T: Serializable> Serializable for [T] {
    fn to_json(&self) -> String {
        let items: Vec<String> = self.iter().map(Serializable::to_json).collect();
        format!("[{}]", items.join(","))
    }
}

impl<T: Serializable> Serializable for Vec<T> {
    fn to_json(&self) -> String {
        self.as_slice().to_json()
    }
}

/// An object whose keys keep insertion order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Obj(Vec<(String, Json)>);

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set<T: Serializable + ?Sized>(self, k: &str, v: &T) -> Self {
        self.raw_owned(k.to_owned(), Json(v.to_json()))
    }

    pub fn raw(self, k: &str, v: Json) -> Self {
        self.raw_owned(k.to_owned(), v)
    }

    fn raw_owned(mut self, k: String, v: Json) -> Self {
        self.0.push((k, v));
        self
    }

    pub fn get(&self, k: &str) -> Option<&Json> {
        self.0.iter().find(|(key, _)| key == k).map(|(_, v)| v)
    }

    pub fn build(self) -> Json {
        let parts: Vec<String> = self
            .0
            .iter()
            .map(|(k, v)| format!("{}:{}", serde_json::to_string(k).expect("key serializes"), v.0))
            .collect();
        Json(format!("{{{}}}", parts.join(",")))
    }
}

/// The top-level `(key, value text)` pairs of a JSON object, in order.
fn top_level_members(text: &str) -> Vec<(String, Json)> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = text.find('{').map_or(bytes.len(), |p| p + 1);
    loop {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'}' {
            break;
        }
        let key_end = scan_value(bytes, i);
        let Ok(key) = serde_json::from_str::<String>(&text[i..key_end]) else { break };
        i = key_end;
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b':') {
            i += 1;
        }
        let end = scan_value(bytes, i);
        out.push((key, Json(text[i..end].trim().to_owned())));
        i = end;
    }
    out
}

/// End index of the JSON value starting at `start`.
fn scan_value(b: &[u8], start: usize) -> usize {
    let mut i = start;
    let mut depth = 0usize;
    let mut in_str = false;
    while i < b.len() {
        let c = b[i];
        if in_str {
            if c == b'\\' {
                i += 1;
            } else if c == b'"' {
                in_str = false;
                if depth == 0 {
                    return i + 1;
                }
            }
        } else {
            match c {
                b'"' => in_str = true,
                b'{' | b'[' => depth += 1,
                b'}' | b']' => {
                    if depth == 0 {
                        return i;
                    }
                    depth -= 1;
                    if depth == 0 {
                        return i + 1;
                    }
                }
                b',' if depth == 0 => return i,
                _ => {}
            }
        }
        i += 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order() {
        let o = Obj::new().set("z", &1u64).set("a", &None::<String>).set("s", "x\"y");
        assert_eq!(o.build().as_str(), r#"{"z":1,"a":null,"s":"x\"y"}"#);
    }

    #[test]
    fn merge_replaces_in_place_and_appends() {
        let j = Json::parse(r#"{"id":1, "name":"a,b", "nested":{"x":[1,{"y":"}"}]},"public":false}"#).unwrap();
        let m = j.merge(&Obj::new().set("public", &true).set("extra", "e"));
        assert_eq!(
            m.as_str(),
            r#"{"id":1,"name":"a,b","nested":{"x":[1,{"y":"}"}]},"public":true,"extra":"e"}"#
        );
        assert_eq!(Json::parse("[1]").unwrap().merge(&Obj::new().set("a", &1u64)).as_str(), "[1]");
        assert!(Json::parse("{").is_none());
    }
}
