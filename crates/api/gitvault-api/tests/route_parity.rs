//! Route parity with legacy: every route this crate registers exists in the
//! legacy API (`app/api/**/*.rb`) with the same verb.
//!
//! The legacy routes are the checked-in fixture
//! `tools/legacy-routes/legacy_routes.tsv` (regenerate with
//! `python3 tools/legacy-routes/extract.py /work/decoded > tools/legacy-routes/legacy_routes.tsv`).
//! Our routes are read from the `.route(...)` calls in the crate sources,
//! since axum does not list a router's routes. The check fills each of our
//! patterns with sample values and matches the path against the legacy
//! patterns (Sinatra `:param`, `*`, `(/*)?`, and the few `%r{}` routes).

use std::path::{Path, PathBuf};

use gitvault_api::rewrite::pattern::{anchored, Pattern, Tok};

/// Crate source directories whose routes `app::app` mounts, relative to the
/// workspace root.
const MOUNTED: &[&str] = &["crates/api/gitvault-api/src"];

/// Our routes that legacy does not have, each with the reason.
const EXTRAS: &[(&str, &str, &str)] = &[];

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).unwrap().to_path_buf()
}

pub struct Legacy {
    pub verb: String,
    pub pattern: Pattern,
    pub source: String,
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

/// A Sinatra string pattern as tokens: `:name` one segment, `*` anything,
/// `(/*)?` an optional splat.
fn sinatra(p: &str) -> Vec<Tok> {
    let mut toks = Vec::new();
    let mut lit = String::new();
    let b = p.as_bytes();
    let mut i = 0;
    let flush = |lit: &mut String, toks: &mut Vec<Tok>| {
        if !lit.is_empty() {
            toks.push(Tok::Lit(leak(lit)));
            lit.clear();
        }
    };
    while i < b.len() {
        if p[i..].starts_with("(/*)?") {
            flush(&mut lit, &mut toks);
            toks.push(Tok::Opt(vec![Tok::Lit("/"), Tok::Rest]));
            i += 5;
        } else if b[i] == b':' {
            flush(&mut lit, &mut toks);
            toks.push(Tok::Seg);
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
        } else if b[i] == b'*' {
            flush(&mut lit, &mut toks);
            toks.push(Tok::Rest);
            i += 1;
        } else if b[i] == b'?' && lit.ends_with('/') {
            // `/?`: an optional trailing slash.
            lit.pop();
            flush(&mut lit, &mut toks);
            toks.push(Tok::OptChar(b'/'));
            i += 1;
        } else {
            lit.push(b[i] as char);
            i += 1;
        }
    }
    flush(&mut lit, &mut toks);
    toks.push(Tok::End);
    toks
}

/// The `%r{}` routes, which use only `(\d+)`, `(.+)`, `(.*)`, `.*`,
/// `(?:/(.*))?` and a literal alternation.
fn regex(p: &str) -> Vec<Tok> {
    let mut toks = Vec::new();
    let mut rest = p;
    let mut lit = String::new();
    while !rest.is_empty() {
        let step: Option<(usize, Tok)> = if rest.starts_with(r"(\d+)") {
            Some((5, Tok::Digits))
        } else if rest.starts_with("(.+)") || rest.starts_with("(.*)") {
            Some((4, Tok::Rest))
        } else if rest.starts_with(".*") {
            Some((2, Tok::Rest))
        } else if rest.starts_with("(?:/(.*))?") {
            Some((10, Tok::Opt(vec![Tok::Lit("/"), Tok::Rest])))
        } else if rest.starts_with('(') && rest.contains('|') {
            let end = rest.find(')').unwrap();
            let alts: Vec<&'static str> = rest[1..end].split('|').map(leak).collect();
            Some((end + 1, Tok::Alt(Box::leak(alts.into_boxed_slice()))))
        } else {
            None
        };
        match step {
            Some((n, t)) => {
                if !lit.is_empty() {
                    toks.push(Tok::Lit(leak(&lit)));
                    lit.clear();
                }
                toks.push(t);
                rest = &rest[n..];
            }
            None => {
                let c = rest.chars().next().unwrap();
                assert!(!"()[]?+\\|".contains(c), "unsupported legacy regex {p}");
                lit.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    if !lit.is_empty() {
        toks.push(Tok::Lit(leak(&lit)));
    }
    toks.push(Tok::End);
    toks
}

pub fn legacy_routes() -> Vec<Legacy> {
    let path = workspace_root().join("tools/legacy-routes/legacy_routes.tsv");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(f.len(), 4, "bad fixture row {l}");
            let toks = if f[1] == "regex" { regex(f[2]) } else { sinatra(f[2]) };
            Legacy { verb: f[0].to_owned(), pattern: anchored(toks), source: f[3].to_owned() }
        })
        .collect()
}

/// One registered route: verb, axum path and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ours {
    pub verb: String,
    pub path: String,
    pub source: String,
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The text of a call's arguments, from just after `(` to its `)`.
fn call_args(s: &str) -> &str {
    let mut depth = 1;
    let mut in_str = false;
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' if in_str => i += 1,
            b'"' => in_str = !in_str,
            b'(' if !in_str => depth += 1,
            b')' if !in_str => {
                depth -= 1;
                if depth == 0 {
                    return &s[..i];
                }
            }
            _ => {}
        }
        i += 1;
    }
    s
}

fn string_at(s: &str) -> Option<&str> {
    let s = s.trim_start().strip_prefix('"')?;
    Some(&s[..s.find('"')?])
}

/// `let name = "literal";` bindings of a file.
fn bindings(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("let ") {
            if let Some((name, value)) = rest.split_once('=') {
                if let Some(v) = string_at(value) {
                    out.push((name.trim().to_owned(), v.to_owned()));
                }
            }
        }
    }
    out
}

pub fn our_routes(dirs: &[&str]) -> Vec<Ours> {
    let mut out = Vec::new();
    for dir in dirs {
        let mut files = Vec::new();
        rust_files(&workspace_root().join(dir), &mut files);
        files.sort();
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            // Routers built inside unit tests are not mounted.
            let text = text.split("#[cfg(test)]").next().unwrap();
            let lets = bindings(text);
            for (at, _) in text.match_indices(".route(") {
                let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
                if text[line_start..at].trim_start().starts_with("//") {
                    continue;
                }
                let args = call_args(&text[at + 7..]);
                let first = args.trim_start();
                let path = if let Some(p) = string_at(first) {
                    p.to_owned()
                } else if let Some(fmt) = first.strip_prefix("&format!(") {
                    let mut p = string_at(fmt).expect("format! literal").to_owned();
                    for (name, value) in &lets {
                        p = p.replace(&format!("{{{name}}}"), value);
                    }
                    p.replace("{{", "{").replace("}}", "}")
                } else {
                    let name: String = first.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    lets.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone()).expect("route path binding")
                };
                let line = text[..at].lines().count() + 1;
                let rest = &args[args.find(',').map_or(args.len(), |i| i + 1)..];
                for verb in ["get", "post", "put", "patch", "delete"] {
                    let needle = format!("{verb}(");
                    let found = rest.match_indices(&needle).any(|(i, _)| {
                        i == 0 || !rest.as_bytes()[i - 1].is_ascii_alphanumeric() && rest.as_bytes()[i - 1] != b'_'
                    });
                    if found {
                        out.push(Ours {
                            verb: verb.to_ascii_uppercase(),
                            path: path.clone(),
                            source: format!("{}:{line}", f.strip_prefix(workspace_root()).unwrap().display()),
                        });
                    }
                }
            }
        }
    }
    out
}

/// Our pattern with sample values: `{x}` is `1`, `{*x}` is `a/b`.
pub fn sample(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let end = rest[i..].find('}').unwrap() + i;
        out.push_str(if rest[i + 1..].starts_with('*') { "a/b" } else { "1" });
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

pub fn check(dirs: &[&str], extras: &[(&str, &str, &str)]) -> (usize, usize) {
    let legacy = legacy_routes();
    let ours = our_routes(dirs);
    assert!(!ours.is_empty(), "no routes found under {dirs:?}");
    let mut missing = Vec::new();
    for r in &ours {
        if extras.iter().any(|(v, p, _)| *v == r.verb && *p == r.path) {
            continue;
        }
        let s = sample(&r.path);
        if !legacy.iter().any(|l| l.verb == r.verb && l.pattern.captures(&s).is_some()) {
            missing.push(format!("{} {} ({})", r.verb, r.path, r.source));
        }
    }
    assert!(missing.is_empty(), "routes without a legacy counterpart:\n{}", missing.join("\n"));
    // Every allow-listed extra must still be registered.
    for (v, p, why) in extras {
        assert!(ours.iter().any(|r| r.verb == *v && r.path == *p), "stale extra {v} {p} ({why})");
    }
    (ours.len(), legacy.len())
}

#[test]
fn every_route_exists_in_legacy() {
    let (ours, legacy) = check(MOUNTED, EXTRAS);
    eprintln!("route parity: {ours} routes checked against {legacy} legacy routes, {} allow-listed", EXTRAS.len());
}

#[test]
fn the_matcher_follows_sinatra() {
    let legacy = legacy_routes();
    let has = |verb: &str, path: &str| legacy.iter().any(|l| l.verb == verb && l.pattern.captures(path).is_some());
    assert!(has("GET", "/repositories/1/git/refs/heads/main"));
    assert!(has("GET", "/repositories/1/contents"));
    assert!(has("GET", "/repositories/1/readme/docs"));
    assert!(has("PUT", "/repositories/1/contents/a/b"));
    assert!(!has("GET", "/repos/octo/hello"));
    assert!(!has("PATCH", "/repositories/1/git/ref/heads/main"));
}
