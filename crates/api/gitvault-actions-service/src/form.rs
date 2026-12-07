//! `application/x-www-form-urlencoded` bodies (the OAuth token request).

use std::collections::BTreeMap;

/// A decoded form body.
pub struct FormBody(BTreeMap<String, String>);

impl FormBody {
    /// The largest body read.
    const MAX: usize = 32 * 1024;

    /// Decodes a body; later duplicates win.
    ///
    /// # Parameters:
    /// - `body`: the raw body.
    ///
    /// # Returns
    /// The fields, or `None` when the body is too large or not UTF-8.
    pub fn parse(body: &[u8]) -> Option<Self> {
        if body.len() > Self::MAX {
            return None;
        }
        let s = std::str::from_utf8(body).ok()?;
        let mut out = BTreeMap::new();
        for pair in s.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            out.insert(Self::decode(k)?, Self::decode(v)?);
        }
        Some(Self(out))
    }

    /// A field.
    ///
    /// # Parameters:
    /// - `name`: the field name.
    ///
    /// # Returns
    /// The value.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    fn decode(s: &str) -> Option<String> {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'+' => out.push(b' '),
                b'%' if i + 2 < b.len() => {
                    let h = std::str::from_utf8(&b[i + 1..i + 3]).ok()?;
                    out.push(u8::from_str_radix(h, 16).ok()?);
                    i += 2;
                }
                b'%' => return None,
                c => out.push(c),
            }
            i += 1;
        }
        String::from_utf8(out).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::FormBody;

    #[test]
    fn decodes_fields() {
        let f = FormBody::parse(b"grant_type=client_credentials&client_assertion=a.b-c_d&x=%2F+y").unwrap();
        assert_eq!(f.get("grant_type"), Some("client_credentials"));
        assert_eq!(f.get("client_assertion"), Some("a.b-c_d"));
        assert_eq!(f.get("x"), Some("/ y"));
        assert!(FormBody::parse(b"x=%2").is_none());
    }
}
