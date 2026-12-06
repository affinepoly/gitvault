//! The small regular-expression subset the legacy router uses
//! (`lib/github/routers/api.rb`), with Ruby's backtracking semantics:
//! greedy quantifiers, leftmost match, groups numbered left to right.
//!
//! The workspace has no regex engine, and the router only needs literals,
//! `[^/]+`, `\d+`, `.*`, `[0-9a-f]{20,}`, `x?`, `(...)?`, a literal
//! alternation and `\z`, so each rule is spelled with these tokens next to
//! the Ruby source it ports.

/// One token. Capturing tokens record their span; the tokens inside an
/// [`Tok::Opt`] never capture (the group itself does).
#[derive(Clone, Debug)]
pub enum Tok {
    /// A literal string.
    Lit(&'static str),
    /// `([^/]+)`
    Seg,
    /// `(\d+)`
    Digits,
    /// `(.*)`
    Rest,
    /// `([0-9a-f]{20,})`
    Hex20,
    /// `c?` for a literal byte, not capturing.
    OptChar(u8),
    /// `(...)?`: a capturing optional group.
    Opt(Vec<Tok>),
    /// `(a|b)`: a capturing alternation of literals, tried in order.
    Alt(&'static [&'static str]),
    /// `\z` (and `$`: request paths never contain a newline).
    End,
}

pub use Tok::*;

impl Tok {
    fn captures(&self) -> bool {
        !matches!(self, Lit(_) | OptChar(_) | End)
    }
}

/// A pattern: anchored at the start (`^`) or searched.
pub struct Pattern {
    toks: Vec<Tok>,
    anchored: bool,
}

/// The groups of one match; `None` for a group that did not take part.
#[derive(Debug, Clone)]
pub struct Caps<'s> {
    s: &'s str,
    spans: Vec<Option<(usize, usize)>>,
    start: usize,
}

impl<'s> Caps<'s> {
    /// Group `i` (1-based, as `$1`).
    pub fn get(&self, i: usize) -> Option<&'s str> {
        self.spans.get(i - 1).copied().flatten().map(|(a, b)| &self.s[a..b])
    }
    /// Group `i`, or `""` when it did not take part (Ruby's `"#{nil}"`).
    pub fn str(&self, i: usize) -> &'s str {
        self.get(i).unwrap_or("")
    }
    /// Start of the whole match.
    pub fn start(&self) -> usize {
        self.start
    }
}

/// `%r{^...}`
pub fn anchored(toks: Vec<Tok>) -> Pattern {
    Pattern { toks, anchored: true }
}

/// `%r{...}` without `^`: the leftmost match anywhere in the path.
pub fn search(toks: Vec<Tok>) -> Pattern {
    Pattern { toks, anchored: false }
}

type Spans = Vec<Option<(usize, usize)>>;

impl Pattern {
    pub fn captures<'s>(&self, s: &'s str) -> Option<Caps<'s>> {
        let ngroups = self.toks.iter().filter(|t| t.captures()).count();
        let last = if self.anchored { 0 } else { s.len() };
        for start in (0..=last).filter(|&i| s.is_char_boundary(i)) {
            let mut spans = vec![None; ngroups];
            if seq(&self.toks, s.as_bytes(), start, Some(0), &mut spans, &mut |_, _| true) {
                return Some(Caps { s, spans, start });
            }
        }
        None
    }
}

/// Matches `toks` at `pos`, then the continuation `k`. `group` is the index
/// of the next capturing group, or `None` inside an optional group.
fn seq(
    toks: &[Tok],
    s: &[u8],
    pos: usize,
    group: Option<usize>,
    spans: &mut Spans,
    k: &mut dyn FnMut(usize, &mut Spans) -> bool,
) -> bool {
    let Some((tok, rest)) = toks.split_first() else {
        return k(pos, spans);
    };
    let slot = group.filter(|_| tok.captures());
    let next_group = group.map(|g| if tok.captures() { g + 1 } else { g });
    let record = |spans: &mut Spans, a: usize, b: usize| {
        if let Some(g) = slot {
            spans[g] = Some((a, b));
        }
    };
    // Greedy repetition of a byte class with a minimum count.
    let mut repeat = |min: usize, class: &dyn Fn(u8) -> bool, spans: &mut Spans| -> bool {
        let mut end = pos;
        while end < s.len() && class(s[end]) {
            end += 1;
        }
        loop {
            if end < pos + min {
                return false;
            }
            let saved = spans.clone();
            record(spans, pos, end);
            if seq(rest, s, end, next_group, spans, k) {
                return true;
            }
            *spans = saved;
            if end == pos {
                return false;
            }
            end -= 1;
        }
    };
    match tok {
        Lit(l) => s[pos..].starts_with(l.as_bytes()) && seq(rest, s, pos + l.len(), next_group, spans, k),
        Seg => repeat(1, &|b| b != b'/', spans),
        Digits => repeat(1, &|b| b.is_ascii_digit(), spans),
        Rest => repeat(0, &|_| true, spans),
        Hex20 => repeat(20, &|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'), spans),
        OptChar(c) => {
            (s.get(pos) == Some(c) && seq(rest, s, pos + 1, next_group, spans, k))
                || seq(rest, s, pos, next_group, spans, k)
        }
        Opt(inner) => {
            let saved = spans.clone();
            let taken = seq(inner, s, pos, None, spans, &mut |end, spans: &mut Spans| {
                let saved = spans.clone();
                record(spans, pos, end);
                if seq(rest, s, end, next_group, spans, k) {
                    return true;
                }
                *spans = saved;
                false
            });
            if taken {
                return true;
            }
            *spans = saved;
            seq(rest, s, pos, next_group, spans, k)
        }
        Alt(options) => options.iter().any(|o| {
            if !s[pos..].starts_with(o.as_bytes()) {
                return false;
            }
            let saved = spans.clone();
            record(spans, pos, pos + o.len());
            if seq(rest, s, pos + o.len(), next_group, spans, k) {
                return true;
            }
            *spans = saved;
            false
        }),
        End => pos == s.len() && seq(rest, s, pos, next_group, spans, k),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greedy_segments_backtrack_like_ruby() {
        // %r{^/orgs/([^/]+)(/[^/]+)?/teams/([^/]+)(.*)}
        let p = anchored(vec![Lit("/orgs/"), Seg, Opt(vec![Lit("/"), Seg]), Lit("/teams/"), Seg, Rest]);
        let c = p.captures("/orgs/acme/teams/core/members").unwrap();
        assert_eq!((c.str(1), c.get(2), c.str(3), c.str(4)), ("acme", None, "core", "/members"));
        let c = p.captures("/orgs/acme/teams/teams/core").unwrap();
        assert_eq!((c.str(1), c.get(2), c.str(3), c.str(4)), ("acme", Some("/teams"), "core", ""));
        assert!(p.captures("/orgs/acme").is_none());
    }

    #[test]
    fn rest_then_literal_suffix() {
        // %r{^/internal/repositories/([^/]+)/([^/]+)(.*)/git/pushes\z}
        let p = anchored(vec![Lit("/internal/repositories/"), Seg, Lit("/"), Seg, Rest, Lit("/git/pushes"), End]);
        let c = p.captures("/internal/repositories/o/r/wiki/git/pushes").unwrap();
        assert_eq!((c.str(1), c.str(2), c.str(3)), ("o", "r", "/wiki"));
        assert!(p.captures("/internal/repositories/123/git/pushes").is_none());
    }

    #[test]
    fn unanchored_search_takes_the_leftmost_start() {
        let p = search(vec![Lit("/repositories/"), Digits, Lit("/commits/"), Rest, Lit("/"), Alt(&["statuses", "status"]), End]);
        let c = p.captures("/x/repositories/1/commits/a/b/status").unwrap();
        assert_eq!((c.start(), c.str(1), c.str(2), c.str(3)), (2, "1", "a/b", "status"));
        assert!(p.captures("/repositories/1/commits/a/statusx").is_none());
    }

    #[test]
    fn optional_group_with_empty_inner_rest() {
        // ^(.*)/x(/(.*))?$
        let p = anchored(vec![Rest, Lit("/x"), Opt(vec![Lit("/"), Rest]), End]);
        let c = p.captures("/a/x/").unwrap();
        assert_eq!((c.str(1), c.get(2)), ("/a", Some("/")));
        assert_eq!(p.captures("/a/x").unwrap().get(2), None);
        let c = p.captures("/a/x/b/x").unwrap();
        assert_eq!((c.str(1), c.get(2)), ("/a/x/b", None));
    }
}
