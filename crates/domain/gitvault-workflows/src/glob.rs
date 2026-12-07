//! Branch, tag and path filter patterns with the GitHub Actions syntax:
//! `*` (any characters but `/`), `**` (any characters), `**/` (any
//! leading directories, or none), `?` (zero or one of the preceding
//! character), `+` (one or more of the preceding character), `[...]`
//! character sets with ranges, `\` escapes, and a leading `!` that negates
//! a pattern. Patterns of a list apply in order: the last one that
//! matches decides.
//!
//! Matching is a dynamic programme over (pattern atom, text position), so
//! its cost is bounded by the product of the two lengths, which are
//! capped.

use crate::error::WorkflowError;

/// Longest pattern accepted, in characters.
const MAX_PATTERN: usize = 1_024;
/// Longest text matched, in characters; longer text never matches.
const MAX_TEXT: usize = 4_096;

#[derive(Clone, Debug, PartialEq)]
enum Atom {
    Char(char),
    Set {
        ranges: Vec<(char, char)>,
        negated: bool,
    },
    Star,
    DoubleStar,
    /// `**/`: nothing, or anything ending with `/`.
    DoubleStarSlash,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Quant {
    One,
    ZeroOrOne,
    OneOrMore,
}

/// One compiled filter pattern.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    source: String,
    negated: bool,
    atoms: Vec<(Atom, Quant)>,
}

impl Pattern {
    /// Compiles a pattern.
    ///
    /// # Parameters:
    /// - `source`: the pattern as written (a leading `!` negates).
    ///
    /// # Returns
    /// The pattern.
    ///
    /// # Errors
    /// An empty or overlong pattern, an unclosed `[`, or a quantifier with
    /// nothing before it.
    pub fn new(source: &str) -> Result<Self, WorkflowError> {
        if source.chars().count() > MAX_PATTERN {
            return Err(WorkflowError::new(format!(
                "The filter pattern is longer than {MAX_PATTERN} characters"
            )));
        }
        let (negated, body) = match source.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, source),
        };
        if body.is_empty() {
            return Err(WorkflowError::new("A filter pattern must not be empty"));
        }
        let chars: Vec<char> = body.chars().collect();
        let mut atoms: Vec<(Atom, Quant)> = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            match c {
                '*' => {
                    if chars.get(i + 1) == Some(&'*') {
                        if chars.get(i + 2) == Some(&'/') {
                            atoms.push((Atom::DoubleStarSlash, Quant::One));
                            i += 3;
                        } else {
                            atoms.push((Atom::DoubleStar, Quant::One));
                            i += 2;
                        }
                    } else {
                        atoms.push((Atom::Star, Quant::One));
                        i += 1;
                    }
                }
                '?' | '+' => {
                    let q = if c == '?' {
                        Quant::ZeroOrOne
                    } else {
                        Quant::OneOrMore
                    };
                    match atoms.last_mut() {
                        Some((Atom::Char(_) | Atom::Set { .. }, quant @ Quant::One)) => *quant = q,
                        _ => {
                            return Err(WorkflowError::new(format!(
                                "Invalid filter pattern '{source}': '{c}' must follow a character"
                            )))
                        }
                    }
                    i += 1;
                }
                '[' => {
                    let (atom, next) = Self::set(&chars, i + 1).ok_or_else(|| {
                        WorkflowError::new(format!(
                            "Invalid filter pattern '{source}': unclosed '['"
                        ))
                    })?;
                    atoms.push((atom, Quant::One));
                    i = next;
                }
                '\\' if i + 1 < chars.len() => {
                    atoms.push((Atom::Char(chars[i + 1]), Quant::One));
                    i += 2;
                }
                _ => {
                    atoms.push((Atom::Char(c), Quant::One));
                    i += 1;
                }
            }
        }
        Ok(Self {
            source: source.to_string(),
            negated,
            atoms,
        })
    }

    fn set(chars: &[char], mut i: usize) -> Option<(Atom, usize)> {
        let mut negated = false;
        if chars.get(i) == Some(&'!') || chars.get(i) == Some(&'^') {
            negated = true;
            i += 1;
        }
        let mut ranges = Vec::new();
        let start = i;
        while i < chars.len() {
            let c = chars[i];
            if c == ']' && i > start {
                return Some((Atom::Set { ranges, negated }, i + 1));
            }
            if chars.get(i + 1) == Some(&'-') && chars.get(i + 2).is_some_and(|e| *e != ']') {
                ranges.push((c, chars[i + 2]));
                i += 3;
            } else {
                ranges.push((c, c));
                i += 1;
            }
        }
        None
    }

    /// The pattern as written.
    ///
    /// # Returns
    /// The source text.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Whether the pattern starts with `!`.
    ///
    /// # Returns
    /// Whether it negates.
    pub fn negated(&self) -> bool {
        self.negated
    }

    fn atom_matches(atom: &Atom, c: char) -> bool {
        match atom {
            Atom::Char(a) => *a == c,
            Atom::Set { ranges, negated } => {
                ranges.iter().any(|(lo, hi)| (*lo..=*hi).contains(&c)) != *negated
            }
            _ => false,
        }
    }

    /// Whether the text matches the pattern, ignoring the `!` prefix.
    ///
    /// # Parameters:
    /// - `text`: a branch or tag name, or a path.
    ///
    /// # Returns
    /// Whether it matches.
    pub fn matches(&self, text: &str) -> bool {
        let t: Vec<char> = text.chars().collect();
        if t.len() > MAX_TEXT {
            return false;
        }
        let n = t.len();
        let m = self.atoms.len();
        // next[j]: atoms i+1.. match t[j..]; cur[j]: atoms i.. match t[j..].
        let mut next = vec![false; n + 1];
        next[n] = true;
        for i in (0..m).rev() {
            let mut cur = vec![false; n + 1];
            let (atom, quant) = &self.atoms[i];
            let mut any_slash_tail = false;
            for j in (0..=n).rev() {
                let here = j < n;
                cur[j] = match (atom, quant) {
                    (Atom::Star, _) => next[j] || (here && t[j] != '/' && cur[j + 1]),
                    (Atom::DoubleStar, _) => next[j] || (here && cur[j + 1]),
                    (Atom::DoubleStarSlash, _) => {
                        // Some k > j with t[k-1] == '/' and next[k].
                        if here && t[j] == '/' && next[j + 1] {
                            any_slash_tail = true;
                        }
                        next[j] || any_slash_tail
                    }
                    (a, Quant::One) => here && Self::atom_matches(a, t[j]) && next[j + 1],
                    (a, Quant::ZeroOrOne) => {
                        next[j] || (here && Self::atom_matches(a, t[j]) && next[j + 1])
                    }
                    (a, Quant::OneOrMore) => {
                        here && Self::atom_matches(a, t[j]) && (next[j + 1] || cur[j + 1])
                    }
                };
            }
            next = cur;
        }
        next[0]
    }
}

/// An ordered list of patterns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PatternList {
    patterns: Vec<Pattern>,
}

impl PatternList {
    /// Compiles a list.
    ///
    /// # Parameters:
    /// - `sources`: the patterns, in order.
    ///
    /// # Returns
    /// The list.
    ///
    /// # Errors
    /// The first invalid pattern.
    pub fn new(sources: &[String]) -> Result<Self, WorkflowError> {
        Ok(Self {
            patterns: sources
                .iter()
                .map(|s| Pattern::new(s))
                .collect::<Result<_, _>>()?,
        })
    }

    /// Whether the text is selected: the last pattern that matches decides
    /// (a negated one deselects); no match means not selected.
    ///
    /// # Parameters:
    /// - `text`: the name or path.
    ///
    /// # Returns
    /// Whether it is selected.
    pub fn selects(&self, text: &str) -> bool {
        let mut selected = false;
        for p in &self.patterns {
            if p.matches(text) {
                selected = !p.negated();
            }
        }
        selected
    }

    /// The patterns.
    ///
    /// # Returns
    /// The compiled patterns.
    pub fn patterns(&self) -> &[Pattern] {
        &self.patterns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(p: &str, t: &str) -> bool {
        Pattern::new(p).unwrap().matches(t)
    }

    #[test]
    fn github_cheat_sheet() {
        assert!(m("feature/*", "feature/my-branch"));
        assert!(!m("feature/*", "feature/your/branch"));
        assert!(m("feature/**", "feature/your/branch"));
        assert!(m("main", "main"));
        assert!(!m("main", "mains"));
        assert!(m("v2*", "v2.0"));
        assert!(m("v[12].[0-9]+.[0-9]+", "v1.10.1"));
        assert!(m("v[12].[0-9]+.[0-9]+", "v2.0.0"));
        assert!(!m("v[12].[0-9]+.[0-9]+", "v3.0.0"));
        assert!(m("*.js", "app.js"));
        assert!(!m("*.js", "js/index.js"));
        assert!(m("**.js", "js/index.js"));
        assert!(m("**/docs/**", "a/docs/x.md"));
        assert!(m("**/migrate-*.sql", "migrate-10909.sql"));
        assert!(m("**/migrate-*.sql", "db/migrate-v1.0.sql"));
        assert!(m("*.jsx?", "page.js"));
        assert!(m("*.jsx?", "page.jsx"));
        assert!(!m("*.jsx?", "page.jsxx"));
        assert!(m("docs/*", "docs/README.md"));
        assert!(m("\\*", "*"));
        assert!(!m("\\*", "a"));
    }

    #[test]
    fn ordered_negation() {
        let l = PatternList::new(&["releases/**".into(), "!releases/**-alpha".into()]).unwrap();
        assert!(l.selects("releases/10"));
        assert!(!l.selects("releases/10-alpha"));
        assert!(!l.selects("main"));
    }

    #[test]
    fn invalid_patterns() {
        assert!(Pattern::new("").is_err());
        assert!(Pattern::new("!").is_err());
        assert!(Pattern::new("[abc").is_err());
        assert!(Pattern::new("+a").is_err());
        assert!(!m("a", &"a".repeat(5_000)));
    }
}
