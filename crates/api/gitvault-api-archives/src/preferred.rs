//! Preferred README and LICENSE files (`packages/git/app/models/preferred_file.rb`)
//! and the license file name scores of the vendored `licensee` gem
//! (`licensee-9.18.0/lib/licensee/project_files/license_file.rb`,
//! `FILENAME_REGEXES`).
//!
//! The search itself (`PreferredFile.find`, `preferred_file.rb:131-170`)
//! needs git and lives in the handlers; this module holds the pure rules.

/// `SUBDIRECTORIES_IN_SEARCH_ORDER` (`preferred_file.rb:65`).
pub const README_SEARCH_ORDER: [&str; 3] = [".gitvault", ".", "docs"];

/// Which preferred file is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Readme,
    /// A `ROOT_TYPES` member: searched in `.` only (`preferred_file.rb:138`).
    License,
}

impl Kind {
    pub fn subdirectories(self) -> &'static [&'static str] {
        match self {
            Kind::Readme => &README_SEARCH_ORDER,
            Kind::License => &["."],
        }
    }

    /// `type_regex_for(type)` (`preferred_file.rb:355`).
    pub fn matches(self, name: &str) -> bool {
        match self {
            Kind::Readme => readme_name(name),
            Kind::License => license_score(name) > 0.0,
        }
    }
}

/// `/\Areadme(\.[^.]+)?\z/i` (the `when *TYPES` branch, `preferred_file.rb:383`).
pub fn readme_name(name: &str) -> bool {
    let Some(rest) = strip_ci(name, "readme") else { return false };
    match rest.strip_prefix('.') {
        None => rest.is_empty(),
        Some(ext) => !ext.is_empty() && !ext.contains('.'),
    }
}

/// Case-insensitive ASCII prefix strip.
fn strip_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

/// `LICENSE_REGEX = /(un)?licen[sc]e/i`.
fn license_word(s: &str) -> Option<&str> {
    let s = strip_ci(s, "un").unwrap_or(s);
    let rest = strip_ci(s, "licen")?;
    let rest = strip_ci(rest, "s").or_else(|| strip_ci(rest, "c"))?;
    strip_ci(rest, "e")
}

/// `PREFERRED_EXT_REGEX = /\.(md|markdown|txt|html)\z/`: case-sensitive,
/// because the interpolated regexp keeps its own (absent) `i` flag.
fn preferred_ext(r: &str) -> bool {
    matches!(r, ".md" | ".markdown" | ".txt" | ".html")
}

/// `\.(?!<banned>)([^./]|\.\d)+\z` with the `i` flag.
fn ext_with(r: &str, banned: &[&str]) -> bool {
    let Some(after) = r.strip_prefix('.') else { return false };
    if banned.iter().any(|b| strip_ci(after, b).is_some()) {
        return false;
    }
    if after.is_empty() {
        return false;
    }
    let b = after.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'/' => return false,
            b'.' => {
                if i + 1 < b.len() && b[i + 1].is_ascii_digit() {
                    i += 2;
                } else {
                    return false;
                }
            }
            _ => i += 1,
        }
    }
    true
}

/// `LICENSE_EXT_REGEX`.
fn license_ext(r: &str) -> bool {
    ext_with(r, &["spdx", "header"])
}

/// `OTHER_EXT_REGEX`.
fn other_ext(r: &str) -> bool {
    ext_with(r, &["xml", "go", "gemspec"])
}

/// `ANY_EXT_REGEX`.
fn any_ext(r: &str) -> bool {
    ext_with(r, &[])
}

/// `[^.]*#{OTHER_EXT_REGEX}?\z`: everything up to the first `.`, then an
/// optional other extension.
fn tail_other(r: &str) -> bool {
    match r.find('.') {
        None => true,
        Some(i) => other_ext(&r[i..]),
    }
}

/// `[-_][^.]*#{OTHER_EXT_REGEX}?\z`.
fn dash_tail(r: &str) -> bool {
    match r.strip_prefix('-').or_else(|| r.strip_prefix('_')) {
        Some(rest) => tail_other(rest),
        None => false,
    }
}

/// `\A\w+[-_]#{word}[^.]*#{OTHER_EXT_REGEX}?\z`.
fn prefixed(s: &str, word: fn(&str) -> Option<&str>) -> bool {
    let b = s.as_bytes();
    for i in 1..b.len() {
        if !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_') {
            return false;
        }
        if (b[i] == b'-' || b[i] == b'_') && s.is_char_boundary(i + 1) {
            if let Some(rest) = word(&s[i + 1..]) {
                if tail_other(rest) {
                    return true;
                }
            }
        }
    }
    false
}

fn copying(s: &str) -> Option<&str> {
    strip_ci(s, "copying")
}

fn copyright(s: &str) -> Option<&str> {
    strip_ci(s, "copyright")
}

fn ofl(s: &str) -> Option<&str> {
    strip_ci(s, "ofl")
}

fn patents(s: &str) -> Option<&str> {
    strip_ci(s, "patents")
}

/// `Licensee::ProjectFiles::LicenseFile.name_score`: the score of the first
/// `FILENAME_REGEXES` entry that matches, 0.0 for the catch-all.
pub fn license_score(name: &str) -> f64 {
    let l = license_word(name);
    let c = copying(name);
    let cr = copyright(name);
    let o = ofl(name);
    let p = patents(name);
    let rules: [(bool, f64); 19] = [
        (l == Some(""), 1.00),
        (l.is_some_and(preferred_ext), 0.95),
        (c == Some(""), 0.90),
        (c.is_some_and(preferred_ext), 0.85),
        (l.is_some_and(license_ext), 0.80),
        (c.is_some_and(any_ext), 0.75),
        (l.is_some_and(dash_tail), 0.70),
        (c.is_some_and(dash_tail), 0.65),
        (prefixed(name, license_word), 0.60),
        (prefixed(name, copying), 0.55),
        (o.is_some_and(preferred_ext), 0.50),
        (o.is_some_and(other_ext), 0.45),
        (o == Some(""), 0.40),
        (cr == Some(""), 0.35),
        (cr.is_some_and(preferred_ext), 0.30),
        (cr.is_some_and(other_ext), 0.25),
        (cr.is_some_and(dash_tail), 0.20),
        (p == Some(""), 0.15),
        (p.is_some_and(other_ext), 0.10),
    ];
    rules.iter().find(|(m, _)| *m).map(|(_, s)| *s).unwrap_or(0.0)
}

/// Markup extensions `github-markup` renders, standing in for
/// `TreeEntry#formatted?` (`can_render?`, `tree_entry.rb:320`).
const MARKUP_EXTENSIONS: &[&str] = &[
    "md", "mkdn", "mdwn", "mdown", "markdown", "litcoffee", "textile", "rdoc", "org", "creole", "mediawiki", "wiki",
    "rst", "rest", "asciidoc", "adoc", "asc", "pod", "pod6",
];

/// `TreeEntry#formatted?`, by extension.
pub fn formatted(name: &str) -> bool {
    match name.rsplit_once('.') {
        Some((_, ext)) => MARKUP_EXTENSIONS.iter().any(|m| m.eq_ignore_ascii_case(ext)),
        None => false,
    }
}

/// Git's binary heuristic: a NUL byte in the first 8000 bytes. Stands in for
/// Linguist's `binary?`.
pub fn binary(data: &[u8]) -> bool {
    data.iter().take(8000).any(|&b| b == 0)
}

/// `case_insensitive_regex_for(name)` (`preferred_file.rb:395`): exact, but
/// for case.
pub fn same_dir_name(entry: &str, want: &str) -> bool {
    entry.eq_ignore_ascii_case(want)
}

/// One candidate from a directory listing.
#[derive(Clone, Debug)]
pub struct Candidate<T> {
    pub name: String,
    pub formatted: bool,
    pub item: T,
}

/// `search_blob_entries`' order (`preferred_file.rb:294-302`): licenses by
/// descending score; anything else formatted first, then by downcased name.
pub fn sort_candidates<T>(kind: Kind, list: &mut [Candidate<T>]) {
    match kind {
        Kind::License => list.sort_by(|a, b| {
            license_score(&b.name).partial_cmp(&license_score(&a.name)).unwrap_or(std::cmp::Ordering::Equal)
        }),
        Kind::Readme => list.sort_by(|a, b| {
            (!a.formatted, a.name.to_lowercase()).cmp(&(!b.formatted, b.name.to_lowercase()))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readme_names() {
        for ok in ["README", "readme.md", "ReadMe.rst", "README.txt"] {
            assert!(readme_name(ok), "{ok}");
        }
        for no in ["README.md.bak", "readme.", "readmes", "xREADME", "README-old.md"] {
            assert!(!readme_name(no), "{no}");
        }
    }

    #[test]
    fn license_scores_follow_licensee() {
        let cases = [
            ("LICENSE", 1.00),
            ("unlicense", 1.00),
            ("LICENCE", 1.00),
            ("LICENSE.md", 0.95),
            ("LICENSE.MD", 0.80),
            ("COPYING", 0.90),
            ("COPYING.txt", 0.85),
            ("LICENSE.textile", 0.80),
            ("LICENSE.spdx", 0.0),
            ("COPYING.textile", 0.75),
            ("LICENSE-MIT", 0.70),
            ("LICENSE_MIT.go", 0.0),
            ("COPYING-GPL", 0.65),
            ("MIT-LICENSE", 0.60),
            ("MIT-LICENSE.xml", 0.0),
            ("GPL_COPYING", 0.55),
            ("OFL.md", 0.50),
            ("OFL.textile", 0.45),
            ("OFL", 0.40),
            ("COPYRIGHT", 0.35),
            ("COPYRIGHT.txt", 0.30),
            ("COPYRIGHT.rst", 0.25),
            ("COPYRIGHT-2020", 0.20),
            ("PATENTS", 0.15),
            ("PATENTS.rst", 0.10),
            ("README", 0.0),
            ("LICENSE.1.0", 0.80),
        ];
        for (name, score) in cases {
            assert_eq!(license_score(name), score, "{name}");
        }
    }

    #[test]
    fn readme_order() {
        let mut v: Vec<Candidate<()>> = ["README.txt", "readme", "README.md"]
            .iter()
            .map(|n| Candidate { name: (*n).into(), formatted: formatted(n), item: () })
            .collect();
        sort_candidates(Kind::Readme, &mut v);
        let names: Vec<_> = v.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["README.md", "readme", "README.txt"]);
    }
}
