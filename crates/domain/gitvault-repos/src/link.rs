//! User-supplied URLs that are later rendered as links (a repository's
//! homepage).
//!
//! Legacy stores these as given (`validates :homepage, length: { maximum:
//! 255 }`, repository.rb:926) and makes them safe when it renders them:
//! `EscapeHelper#safe_uri` (app/helpers/escape_helper.rb:18-29) prefixes a
//! scheme-less value with `https://` and links only `http` and `https`.
//! Clients of this API render the stored value themselves, so a value
//! whose scheme runs script is refused when it is written: `javascript:`,
//! `vbscript:` and `data:`. Every other value is kept, as legacy keeps it.

/// The message of the refusal: legacy's wording for its http(s)-only link
/// fields (`CheckRun#details_url_is_valid`, check_run.rb:1354-1364).
pub const UNSAFE_SCHEME_MESSAGE: &str = "must use the http or https scheme";

/// Schemes a browser runs or renders inline when the link is followed.
const UNSAFE_SCHEMES: [&str; 3] = ["javascript", "vbscript", "data"];

/// The scheme check for link fields (see the module docs).
pub struct LinkUrl;

impl LinkUrl {
    /// Whether a value would run script when rendered as a link.
    ///
    /// # Parameters:
    /// - `value`: the stored or requested field value.
    ///
    /// # Note
    /// The scheme is read as a browser reads an `href` (WHATWG URL
    /// parsing): leading C0 controls and spaces are skipped, tabs and
    /// newlines anywhere are dropped, and the scheme is case-insensitive,
    /// so ` JaVa\tScript:` is caught too.
    ///
    /// # Returns
    /// `true` for a `javascript:`, `vbscript:` or `data:` value.
    pub fn is_unsafe(value: &str) -> bool {
        Self::scheme(value).is_some_and(|s| UNSAFE_SCHEMES.contains(&s.as_str()))
    }

    /// The lowercased scheme of a value, read as a browser reads it.
    fn scheme(value: &str) -> Option<String> {
        let cleaned: String = value
            .trim_start_matches(|c: char| c <= ' ')
            .chars()
            .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
            .collect();
        let (scheme, _) = cleaned.split_once(':')?;
        let mut chars = scheme.chars();
        let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
        let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        (first_ok && rest_ok).then(|| scheme.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::LinkUrl;

    #[test]
    fn script_schemes_are_unsafe_however_written() {
        for v in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "  javascript:alert(1)",
            "\u{1}javascript:alert(1)",
            "java\tscript:alert(1)",
            "jav\nascript:alert(1)",
            "vbscript:msgbox(1)",
            "data:text/html,<script>alert(1)</script>",
            "DATA:text/html;base64,PHNjcmlwdD4=",
        ] {
            assert!(LinkUrl::is_unsafe(v), "{v:?}");
        }
    }

    #[test]
    fn other_values_are_kept() {
        for v in [
            "",
            "https://example.com",
            "http://example.com/a:b",
            "example.com",
            "example.com/javascript:x",
            "localhost:3000",
            "mailto:me@example.com",
            "ftp://example.com",
            "/javascript:x",
        ] {
            assert!(!LinkUrl::is_unsafe(v), "{v:?}");
        }
    }
}
