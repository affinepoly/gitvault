//! Output escaping shared by the block and inline renderers (cmark's
//! `houdini` escapers) and the GFM `tagfilter` extension.

/// `houdini_escape_html0`: `&`, `<`, `>`, `"`.
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// `houdini_escape_href`: percent-encodes bytes outside the safe set and
/// entity-escapes `&` and `'`.
pub fn escape_href(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        match b {
            b'&' => out.push_str("&amp;"),
            b'\'' => out.push_str("&#x27;"),
            b'a'..=b'z'
            | b'A'..=b'Z'
            | b'0'..=b'9'
            | b'!'
            | b'#'
            | b'$'
            | b'%'
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b'-'
            | b'.'
            | b'/'
            | b':'
            | b';'
            | b'='
            | b'?'
            | b'@'
            | b'['
            | b']'
            | b'_'
            | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

const FILTERED: &[&str] = &["title", "textarea", "style", "xmp", "iframe", "noembed", "noframes", "script", "plaintext"];

/// The `tagfilter` extension: `<` of the filtered tags becomes `&lt;`.
pub fn tagfilter(html: &str) -> String {
    let b = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut last = 0;
    for (i, &c) in b.iter().enumerate() {
        if c != b'<' {
            continue;
        }
        let mut j = i + 1;
        if j < b.len() && b[j] == b'/' {
            j += 1;
        }
        let filtered = FILTERED.iter().any(|t| {
            let end = j + t.len();
            end <= b.len()
                && b[j..end].eq_ignore_ascii_case(t.as_bytes())
                && (end == b.len() || matches!(b[end], b' ' | b'\t' | b'\n' | b'\r' | b'>') || b[end..].starts_with(b"/>"))
        });
        if filtered {
            out.push_str(&html[last..i]);
            out.push_str("&lt;");
            last = i + 1;
        }
    }
    out.push_str(&html[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes() {
        assert_eq!(escape_href("/a b?x=1&y='z'"), "/a%20b?x=1&amp;y=&#x27;z&#x27;");
        assert_eq!(escape_href("é"), "%C3%A9");
        assert_eq!(tagfilter("<script>x</script><scripts><b>"), "&lt;script>x&lt;/script><scripts><b>");
    }
}
