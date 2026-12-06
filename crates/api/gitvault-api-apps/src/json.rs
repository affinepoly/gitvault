//! Ordered JSON bodies. `serde_json::Map` sorts keys (the workspace does not
//! enable `preserve_order`), so bodies are written by hand, in legacy key
//! order, and can embed JSON produced elsewhere ([`J::Raw`]).

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

pub enum J {
    V(Value),
    /// A JSON text, embedded as is.
    Raw(String),
    O(Obj),
    A(Vec<J>),
}

#[derive(Default)]
pub struct Obj(Vec<(&'static str, J)>);

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, k: &'static str, v: impl Into<J>) -> &mut Self {
        self.0.push((k, v.into()));
        self
    }
}

impl<T: Into<Value>> From<T> for J {
    fn from(v: T) -> Self {
        J::V(v.into())
    }
}

impl From<Obj> for J {
    fn from(o: Obj) -> Self {
        J::O(o)
    }
}

/// `None` is `null`.
pub fn raw(s: Option<String>) -> J {
    s.map_or(J::V(Value::Null), J::Raw)
}

impl J {
    pub fn write(&self, out: &mut String) {
        match self {
            J::V(v) => out.push_str(&v.to_string()),
            J::Raw(s) => out.push_str(s),
            J::O(o) => o.write(out),
            J::A(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
        }
    }

    pub fn into_response(self, status: StatusCode) -> Response {
        let mut s = String::new();
        self.write(&mut s);
        let mut res = (status, s).into_response();
        res.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
        res
    }
}

impl Obj {
    fn write(&self, out: &mut String) {
        out.push('{');
        for (i, (k, v)) in self.0.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&Value::from(*k).to_string());
            out.push(':');
            v.write(out);
        }
        out.push('}');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_and_raw() {
        let mut o = Obj::new();
        o.set("z", 1).set("a", "x\"").set("r", raw(Some("{\"b\":1,\"a\":2}".into()))).set("n", raw(None));
        let mut s = String::new();
        J::O(o).write(&mut s);
        assert_eq!(s, r#"{"z":1,"a":"x\"","r":{"b":1,"a":2},"n":null}"#);
    }
}
