//! Validation of user-supplied revisions. This is a security boundary: a
//! revision that passes is still always placed after `--end-of-options`.

/// Accepts ref names (full or short) and full or abbreviated hex ids. Rejects
/// anything git could read as an option or as revision syntax:
/// - empty, or longer than 1024 bytes;
/// - a leading `-` or `/`, a trailing `/`, `.` or `.lock`;
/// - `..`, `@{`, `//`, or exactly `@`;
/// - control characters (ASCII and Unicode) and any whitespace;
/// - `~ ^ : ? * [ \`.
pub fn valid_rev(rev: &str) -> bool {
    !rev.is_empty()
        && rev.len() <= 1024
        && !rev.starts_with('-')
        && !rev.starts_with('/')
        && !rev.ends_with('/')
        && !rev.ends_with('.')
        && !rev.ends_with(".lock")
        && !rev.contains("..")
        && !rev.contains("@{")
        && !rev.contains("//")
        && rev != "@"
        && !rev
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\'))
}

#[cfg(test)]
mod tests {
    use super::valid_rev;

    fn rejects(rev: &str) {
        assert!(!valid_rev(rev), "{rev:?} must be rejected");
    }

    #[test]
    fn accepts_refs_and_shas() {
        for ok in [
            "main",
            "feature/x",
            "refs/heads/main",
            "refs/tags/v1.0",
            "v1.0",
            "release-2024.01",
            "user@host",
            "a.b",
            "abc123",
            "0123456789012345678901234567890123456789",
            "über",
        ] {
            assert!(valid_rev(ok), "{ok:?} must be accepted");
        }
        assert!(valid_rev(&"a".repeat(1024)));
    }

    #[test]
    fn rejects_empty() {
        rejects("");
    }
    #[test]
    fn rejects_too_long() {
        rejects(&"a".repeat(1025));
    }
    #[test]
    fn rejects_leading_dash() {
        rejects("-x");
        rejects("--upload-pack=x");
    }
    #[test]
    fn rejects_leading_slash() {
        rejects("/main");
    }
    #[test]
    fn rejects_trailing_slash() {
        rejects("a/");
    }
    #[test]
    fn rejects_trailing_dot() {
        rejects("main.");
    }
    #[test]
    fn rejects_trailing_lock() {
        rejects("main.lock");
    }
    #[test]
    fn rejects_double_dot() {
        rejects("a..b");
        rejects("a...b");
    }
    #[test]
    fn rejects_reflog_syntax() {
        rejects("a@{1}");
        rejects("@{-1}");
    }
    #[test]
    fn rejects_double_slash() {
        rejects("a//b");
    }
    #[test]
    fn rejects_bare_at() {
        rejects("@");
    }
    #[test]
    fn rejects_ascii_control() {
        rejects("x\n");
        rejects("a\0b");
        rejects("a\x7fb");
        rejects("a\tb");
    }
    #[test]
    fn rejects_unicode_control() {
        rejects("a\u{85}b");
        rejects("a\u{9b}b");
    }
    #[test]
    fn rejects_whitespace() {
        rejects("a b");
        rejects("a\u{a0}b");
        rejects("a\u{3000}b");
    }
    #[test]
    fn rejects_revision_syntax_characters() {
        for bad in ["HEAD~1", "a^", "a:b", "a?", "a*", "a[b", "a\\b"] {
            rejects(bad);
        }
    }
}
