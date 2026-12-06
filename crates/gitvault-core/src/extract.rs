//! Splits a `"ref/or/sha/then/path"` string into a ref (or commit SHA) and a
//! path. Ported from `GitVault::RefShaPathExtractor#call`
//! (`lib/github/ref_sha_path_extractor.rb`) with `include_custom_refs: false`,
//! which is how `GET /repositories/{id}/git/extract-ref/*` calls it.
//!
//! The extractor is pure: every repository question goes through [`RefLookup`].

/// Legacy `GitVault.maximum_ref_length` (`lib/github/config.rb:4768`).
pub const MAXIMUM_REF_LENGTH: usize = 255;

/// The repository questions the extractor asks.
pub trait RefLookup {
    /// Resolves `HEAD` or `HEAD@{...}` to a commit SHA (legacy
    /// `spokes_api.resolve_object`). `None` if it does not resolve.
    fn resolve_symref(&self, name: &str) -> Option<String>;
    /// Legacy `find_commit_sha`: resolves a name (SHA, short SHA, ref name,
    /// `name@{...}`) to a SHA, returning it only if it names a commit.
    fn commit_sha(&self, name: &str) -> Option<String>;
    /// Whether the fully qualified ref exists.
    fn ref_exists(&self, qualified: &str) -> bool;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractError {
    /// The input contains a NUL byte (legacy `InvalidPath`).
    InvalidPath,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    /// The ref (short name unless the input spelled it fully qualified) or SHA.
    /// `None` when nothing matched.
    pub ref_or_sha: Option<String>,
    /// The rest. The whole input when nothing matched; `None` when the input
    /// was exactly the ref.
    pub path: Option<String>,
    /// The fully qualified ref name or SHA that matched.
    pub qualified: Option<String>,
}

pub fn extract(path: &str, lookup: &impl RefLookup) -> Result<Extracted, ExtractError> {
    if path.contains('\0') {
        return Err(ExtractError::InvalidPath);
    }
    // Ruby `"".split("/").first` is nil; "" behaves the same for every lookup here.
    let first_chunk = path.split('/').next().unwrap_or("");
    let qualified = find_ref_or_sha(first_chunk, path, lookup);
    let ref_or_sha = strip_qualified(qualified.as_deref(), path);

    let result_path = match &ref_or_sha {
        None => Some(path.to_owned()),
        Some(r) if r == path => None,
        Some(r) => {
            let to_remove = if path.starts_with(r.as_str()) { r.as_str() } else { first_chunk };
            Some(expand_path(&remove_prefix(path, to_remove)))
        }
    };
    Ok(Extracted { ref_or_sha, path: result_path, qualified })
}

fn looks_like_an_oid(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_symref(s: &str) -> bool {
    s == "HEAD" || s.starts_with("HEAD@{")
}

fn find_ref_or_sha(maybe_sha: &str, path: &str, lookup: &impl RefLookup) -> Option<String> {
    if is_symref(maybe_sha) {
        if let Some(sha) = lookup.resolve_symref(maybe_sha) {
            return Some(sha);
        }
    }
    if looks_like_an_oid(maybe_sha) {
        let sha = lookup.commit_sha(maybe_sha).map(|s| s.to_ascii_lowercase());
        if let Some(s) = &sha {
            if s.starts_with(&maybe_sha.to_ascii_lowercase()) {
                return sha;
            }
        }
        find_ref(path, lookup).or(sha)
    } else {
        find_ref(path, lookup).or_else(|| lookup.commit_sha(maybe_sha).map(|s| s.to_ascii_lowercase()))
    }
}

fn find_ref(path: &str, lookup: &impl RefLookup) -> Option<String> {
    let limited = limit_path(path, MAXIMUM_REF_LENGTH);
    candidate_ref_names(&limited).into_iter().find(|c| lookup.ref_exists(c))
}

/// Legacy `limit_path`: cut to `limit` bytes, then back to the last `/` unless
/// the cut fell just before one.
fn limit_path(path: &str, limit: usize) -> String {
    let b = path.as_bytes();
    if b.len() <= limit {
        return path.to_owned();
    }
    let sliced = &b[..limit];
    if b[limit] == b'/' {
        return String::from_utf8_lossy(sliced).into_owned();
    }
    let cut = match sliced.iter().rposition(|&c| c == b'/') {
        Some(i) => &sliced[..i],
        None => sliced,
    };
    String::from_utf8_lossy(cut).into_owned()
}

/// Legacy `candidate_ref_names_from_path`: longest prefix first, heads before
/// tags at each length. An explicit `refs/heads/` or `refs/tags/` prefix
/// narrows the search to that namespace.
pub fn candidate_ref_names(path: &str) -> Vec<String> {
    let mut prefixes: Vec<&str> = vec!["refs/heads/", "refs/tags/"];
    let mut ref_path = path;
    for p in ["refs/heads/", "refs/tags/"] {
        if let Some(rest) = path.strip_prefix(p) {
            if !rest.is_empty() {
                prefixes = vec![p];
                ref_path = rest;
                break;
            }
        }
    }
    let mut combos: Vec<&str> =
        ref_path.char_indices().filter(|&(_, c)| c == '/').map(|(i, _)| &ref_path[..i]).collect();
    combos.push(ref_path);
    let mut out: Vec<String> = Vec::new();
    for c in combos.iter().rev() {
        for p in &prefixes {
            let name = format!("{p}{c}");
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// Legacy `strip_qualified_ref_if_not_fully_qualified_path` (custom refs off).
fn strip_qualified(q: Option<&str>, path: &str) -> Option<String> {
    let q = q?;
    if path.starts_with(q) {
        return Some(q.to_owned());
    }
    // Ruby: `sub(%r{\Arefs/heads/|refs/tags/}, "")`; the second alternative is
    // unanchored, so it replaces the first `refs/tags/` anywhere.
    if let Some(rest) = q.strip_prefix("refs/heads/") {
        return Some(rest.to_owned());
    }
    Some(q.replacen("refs/tags/", "", 1))
}

/// Ruby `path.sub(%r{#{Regexp.escape(to_remove)}(/|$)+}, "")`: removes the
/// first occurrence of `to_remove` that is followed by `/` (all of them) or
/// the end of the string.
fn remove_prefix(path: &str, to_remove: &str) -> String {
    let mut from = 0;
    while let Some(off) = path[from..].find(to_remove) {
        let start = from + off;
        let end = start + to_remove.len();
        let tail = &path[end..];
        if tail.is_empty() || tail.starts_with('/') {
            let rest = tail.trim_start_matches('/');
            return format!("{}{}", &path[..start], rest);
        }
        from = start + to_remove.len().max(1);
        if from > path.len() {
            break;
        }
        while !path.is_char_boundary(from) {
            from += 1;
        }
    }
    path.to_owned()
}

/// Ruby `File.expand_path("/#{p}")[1..-1]`: collapses `//` and `.`, resolves
/// `..` (never above the root), drops a trailing slash.
fn expand_path(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const SHA: &str = "951eb57e171dd651192468aeac6465d3f3fef062";
    const SHA2: &str = "1111111111111111111111111111111111111111";

    #[derive(Default)]
    struct Fake {
        refs: Vec<&'static str>,
        commits: HashMap<&'static str, &'static str>,
        head: Option<&'static str>,
    }

    impl RefLookup for Fake {
        fn resolve_symref(&self, name: &str) -> Option<String> {
            (name == "HEAD").then(|| self.head.map(str::to_owned)).flatten()
        }
        fn commit_sha(&self, name: &str) -> Option<String> {
            self.commits.get(name).map(|s| s.to_string())
        }
        fn ref_exists(&self, q: &str) -> bool {
            self.refs.contains(&q)
        }
    }

    fn run(f: &Fake, p: &str) -> (Option<String>, Option<String>) {
        let e = extract(p, f).unwrap();
        (e.ref_or_sha, e.path)
    }
    fn s(x: &str) -> Option<String> {
        Some(x.to_owned())
    }

    #[test]
    fn branch_with_path_and_alone() {
        let f = Fake { refs: vec!["refs/heads/somebranch"], ..Default::default() };
        assert_eq!(run(&f, "somebranch/lib/foo/bar.rb"), (s("somebranch"), s("lib/foo/bar.rb")));
        assert_eq!(run(&f, "somebranch"), (s("somebranch"), None));
        assert_eq!(run(&f, "somebranch/"), (s("somebranch"), s("")));
    }

    #[test]
    fn unknown_returns_whole_input_as_path() {
        let f = Fake::default();
        assert_eq!(run(&f, "blahblah"), (None, s("blahblah")));
        assert_eq!(run(&f, ""), (None, s("")));
    }

    #[test]
    fn longest_slashed_ref_wins_and_heads_beat_tags() {
        let f = Fake {
            refs: vec!["refs/heads/feature", "refs/heads/feature/x", "refs/tags/feature/x/y"],
            ..Default::default()
        };
        assert_eq!(run(&f, "feature/x/y/z.rb"), (s("feature/x/y"), s("z.rb")));
        let f = Fake { refs: vec!["refs/heads/v1", "refs/tags/v1"], ..Default::default() };
        let e = extract("v1/a", &f).unwrap();
        assert_eq!(e.qualified, s("refs/heads/v1"));
    }

    #[test]
    fn fully_qualified_input_is_kept_and_narrowed() {
        let f = Fake { refs: vec!["refs/heads/main", "refs/tags/main"], ..Default::default() };
        assert_eq!(run(&f, "refs/tags/main/a"), (s("refs/tags/main"), s("a")));
        assert_eq!(candidate_ref_names("refs/heads/a/b"), vec!["refs/heads/a/b", "refs/heads/a"]);
    }

    #[test]
    fn full_sha_shortcuts_before_refs() {
        let mut f = Fake { refs: vec![], ..Default::default() };
        f.commits.insert(SHA, SHA);
        assert_eq!(run(&f, &format!("{SHA}/lib/a.rb")), (s(SHA), s("lib/a.rb")));
    }

    #[test]
    fn oid_shaped_ref_name_beats_resolving_to_another_sha() {
        // The 40-hex chunk resolves to a different commit (e.g. it is a branch),
        // so the ref search runs first.
        let mut f = Fake { refs: vec![], ..Default::default() };
        f.commits.insert(SHA, SHA2);
        assert_eq!(run(&f, &format!("{SHA}/a")), (s(SHA2), s("a")));
        f.refs.push("refs/heads/951eb57e171dd651192468aeac6465d3f3fef062/a");
        assert_eq!(run(&f, &format!("{SHA}/a")), (s(&format!("{SHA}/a")), None));
    }

    #[test]
    fn refs_beat_short_sha_and_short_sha_expands() {
        let mut f = Fake { refs: vec![], ..Default::default() };
        f.commits.insert("951eb57", SHA);
        assert_eq!(run(&f, "951eb57/x/y"), (s(SHA), s("x/y")));
        f.refs.push("refs/heads/951eb57");
        assert_eq!(run(&f, "951eb57/x/y"), (s("951eb57"), s("x/y")));
    }

    #[test]
    fn head_resolves_to_sha_not_branch_named_head() {
        let f = Fake { refs: vec!["refs/heads/HEAD"], head: Some(SHA), ..Default::default() };
        assert_eq!(run(&f, "HEAD/a/b"), (s(SHA), s("a/b")));
        let f = Fake { refs: vec!["refs/heads/HEAD"], head: None, ..Default::default() };
        assert_eq!(run(&f, "HEAD/a/b"), (s("HEAD"), s("a/b")));
    }

    #[test]
    fn path_is_normalized() {
        let f = Fake { refs: vec!["refs/heads/main"], ..Default::default() };
        assert_eq!(run(&f, "main//a/./b/../c/"), (s("main"), s("a/c")));
        assert_eq!(run(&f, "main/../../etc"), (s("main"), s("etc")));
    }

    #[test]
    fn nul_is_invalid() {
        assert_eq!(extract("a\0b", &Fake::default()), Err(ExtractError::InvalidPath));
    }

    #[test]
    fn long_paths_are_limited_to_segment_boundary() {
        let long = format!("main/{}", "a".repeat(300));
        assert_eq!(limit_path(&long, MAXIMUM_REF_LENGTH), "main");
        let f = Fake { refs: vec!["refs/heads/main"], ..Default::default() };
        assert_eq!(run(&f, &long).0, s("main"));
    }
}
