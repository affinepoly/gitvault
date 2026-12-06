//! Route parity with legacy, in both directions, over the routes the full
//! application actually serves.
//!
//! - **Legacy routes**: the checked-in fixture
//!   `tools/legacy-routes/legacy_routes.tsv` (regenerate with
//!   `python3 tools/legacy-routes/extract.py /work/decoded > tools/legacy-routes/legacy_routes.tsv`).
//! - **Our routes**: axum cannot list a router's routes, so the `.route(...)`
//!   calls are read from the sources of every endpoint crate and of
//!   `gitvault-app`. A call whose path or verbs cannot be read fails the
//!   test. Only routes the assembled router really serves count: each one
//!   is probed against `gitvault_app::routes` plus the avatar routes
//!   (`gitvault_app::avatars::routes`) with a marker fallback (and a
//!   marker for 405), so routers a crate defines but the app does not mount
//!   are skipped.
//!
//! Checks:
//! 1. **Rust ⊆ legacy** (enforced): every served route matches a legacy
//!    route with the same verb. A splat must match for one, two and three
//!    segments (`s1`, `s1/s2`, `s1/s2/s3`), so a Rust catch-all cannot pass
//!    on the strength of one specific legacy suffix. [`EXTRAS`] lists the
//!    exceptions, each with its reason.
//! 2. **Legacy → Rust** (counted, may only shrink): each legacy route is
//!    probed with sample values; the unserved ones must be exactly
//!    `tools/legacy-routes/unserved.tsv`. A newly unserved route fails (a
//!    regression), and a listed route that is now served fails too, so the
//!    list shrinks as routes land. Regenerate it with
//!    `GITVAULT_PARITY_BLESS=1 cargo test -p gitvault-app --test route_parity`.
//!    [`DISPATCHER_GAPS`] are legacy routes a dispatcher receives but
//!    answers 404 for, which a probe cannot tell from served.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::http::{HeaderValue, Method, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use tower::ServiceExt;

use gitvault_api::rewrite::pattern::{anchored, Pattern, Tok};

/// Sources whose `.route(...)` calls are candidates, relative to the
/// workspace root. Every endpoint crate, mounted or not: the probe decides.
const SOURCES: &[&str] = &["crates/api/gitvault-api/src", "crates/api/gitvault-app/src", "crates/api/gitvault-lfs/src"];
/// Plus every `crates/api/gitvault-api-*/src`.
const ENDPOINT_CRATE_PREFIX: &str = "gitvault-api-";
/// Not mounted on purpose (see `gitvault_app::mount`); skipped so their
/// routes cannot be mistaken for served ones.
const NOT_MOUNTED: &[&str] = &["gitvault-api-security"];

/// Served routes legacy does not have: `(verb, axum path, reason)`.
const EXTRAS: &[(&str, &str, &str)] = &[
    (
        "GET",
        "/avatars/u/{id}",
        "avatar host in path form: legacy serves avatars from alambic, outside the API; avatar_url renders {avatars_base}/u/{id}",
    ),
    (
        "GET",
        "/avatars/{login}",
        "avatar host in path form: alambic's /avatars/{login} (app/api/enterprise/avatars.rb:51 proxies it)",
    ),
    (
        "PUT",
        "/repositories/{id}/branches/{*rest}",
        "dispatcher: only the protection suffixes answer PUT (repository_branches.rb:232-1051); others are 404",
    ),
    (
        "POST",
        "/repositories/{id}/branches/{*rest}",
        "dispatcher: only the protection suffixes answer POST (repository_branches.rb:232-1051); others are 404",
    ),
    (
        "PATCH",
        "/repositories/{id}/branches/{*rest}",
        "dispatcher: only the protection suffixes answer PATCH (repository_branches.rb:232-1051); others are 404",
    ),
    (
        "DELETE",
        "/repositories/{id}/branches/{*rest}",
        "dispatcher: only the protection suffixes answer DELETE (repository_branches.rb:232-1051); others are 404",
    ),
    (
        "POST",
        "/repositories/{id}/commits/{*rest}",
        "dispatcher: create-commit-comment, commits/*/comments (repository_commit_comments.rb:96); other paths are 404",
    ),
    (
        "POST",
        "/repositories/{id}/statuses/{*rest}",
        "shares the GET splat; create answers 404 for a sha with a slash, as legacy's :sha (statuses.rb:16)",
    ),
    (
        "POST",
        "/repositories/{id}/releases/{release_id}/assets",
        "repos/upload-release-asset, served by legacy's uploads host after the policy checks (policies.rb:34)",
    ),
    (
        "GET",
        "/login/oauth/authorize",
        "oauth#request_access on the web host (routes.rb:2452); no browser session here, so it never grants",
    ),
    (
        "POST",
        "/login/oauth/authorize",
        "oauth#authorize on the web host (routes.rb:2453); no browser session here, so it never grants",
    ),
    (
        "GET",
        "/login/oauth/access_token",
        "oauth/access_tokens#create on the web host (routes.rb:2454)",
    ),
    (
        "POST",
        "/login/oauth/access_token",
        "oauth/access_tokens#create on the web host (routes.rb:2454)",
    ),
    (
        "POST",
        "/login/device/code",
        "oauth#request_device_authorization on the web host (routes.rb:2456)",
    ),
];

/// Legacy routes that a dispatcher receives but answers 404 for (not
/// ported), so the probe sees them as served: `(verb, legacy pattern)`.
const DISPATCHER_GAPS: &[(&str, &str)] = &[
    ("GET", "/repositories/:repository_id/commits/*/branches-where-head"),
    ("GET", "/repositories/:repository_id/commits/*/pulls"),
];

/// Route paths built from a prefix the crate passes in: `(file suffix,
/// name, prefixes)`. `.route(&name("/x"), ..)`, `.route(name, ..)` and
/// `.route(&format!("{name}/x"), ..)` expand to one path per prefix, as
/// the crate's `routes()` mounts them.
const PREFIXES: &[(&str, &str, &[&str])] = &[
    (
        "gitvault-api-packages/src/lib.rs",
        "p",
        &["/user", "/user/{user_id}", "/organizations/{organization_id}"],
    ),
    (
        "gitvault-api-projects/src/lib.rs",
        "base",
        &["/user/{owner_id}/projectsV2", "/organizations/{owner_id}/projectsV2"],
    ),
];

const UNSERVED: &str = "tools/legacy-routes/unserved.tsv";
const MARKER: &str = "x-parity-unmatched";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).unwrap().to_path_buf()
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

// ----------------------------------------------------------------- legacy

struct Legacy {
    verb: String,
    raw: String,
    pattern: Pattern,
    sample: String,
    /// A Sinatra string pattern (not a regex route).
    plain: bool,
}

/// A Sinatra string pattern as tokens: `:name` one segment, `*` anything,
/// `(/*)?` an optional splat, `/?` an optional slash.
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

/// A path the tokens match: `1` for a segment, `s1/s2` for a splat, the
/// first alternative, optional parts included.
fn fill(toks: &[Tok]) -> String {
    let mut out = String::new();
    for t in toks {
        match t {
            Tok::Lit(l) => out.push_str(l),
            Tok::Seg | Tok::Digits => out.push('1'),
            Tok::Rest => out.push_str("s1/s2"),
            Tok::Hex20 => out.push_str("0123456789abcdef0123"),
            Tok::OptChar(_) | Tok::End => {}
            Tok::Opt(inner) => out.push_str(&fill(inner)),
            Tok::Alt(alts) => out.push_str(alts[0]),
        }
    }
    out
}

fn legacy_routes() -> Vec<Legacy> {
    let path = workspace_root().join("tools/legacy-routes/legacy_routes.tsv");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(f.len(), 4, "bad fixture row {l}");
            let toks = if f[1] == "regex" { regex(f[2]) } else { sinatra(f[2]) };
            let sample = fill(&toks);
            Legacy { verb: f[0].to_owned(), raw: f[2].to_owned(), pattern: anchored(toks), sample, plain: f[1] != "regex" }
        })
        .collect()
}

// ----------------------------------------------------------------- ours

/// One `.route(...)` call: verb, axum path and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Ours {
    verb: String,
    path: String,
    source: String,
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

fn source_dirs() -> Vec<PathBuf> {
    let root = workspace_root();
    let mut dirs: Vec<PathBuf> = SOURCES.iter().map(|d| root.join(d)).collect();
    for e in std::fs::read_dir(root.join("crates/api")).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with(ENDPOINT_CRATE_PREFIX) && !NOT_MOUNTED.contains(&name.as_str()) {
            dirs.push(p.join("src"));
        }
    }
    dirs.sort();
    dirs
}

/// Every `.route(...)` call of the sources. Panics on a call it cannot
/// read (a path that is not a literal or `let` binding, or no verb).
fn our_routes() -> Vec<Ours> {
    let mut out = Vec::new();
    let mut unreadable = Vec::new();
    for dir in source_dirs() {
        let mut files = Vec::new();
        rust_files(&dir, &mut files);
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
                let line = text[..at].lines().count() + 1;
                let source = format!("{}:{line}", f.strip_prefix(workspace_root()).unwrap().display());
                let args = call_args(&text[at + 7..]);
                // The collab group's credential layer: `any(dispatch)`
                // forwards into the crates' own routers, whose `.route`
                // calls are read from their sources.
                if f.ends_with("gitvault-app/src/mount/collab/mod.rs") && args.trim_end().ends_with("any(dispatch)") {
                    continue;
                }
                let first = args.trim_start();
                let prefix = PREFIXES.iter().find(|(file, _, _)| f.ends_with(file));
                let paths: Option<Vec<String>> = if let Some(p) = string_at(first) {
                    Some(vec![p.to_owned()])
                } else if let Some(fmt) = first.strip_prefix("&format!(") {
                    string_at(fmt).map(|p| {
                        let mut p = p.to_owned();
                        for (name, value) in &lets {
                            p = p.replace(&format!("{{{name}}}"), value);
                        }
                        let p = p.replace("{{", "\u{1}").replace("}}", "\u{2}");
                        let expanded: Vec<String> = match prefix {
                            Some((_, name, values)) if p.contains(&format!("{{{name}}}")) => {
                                values.iter().map(|v| p.replace(&format!("{{{name}}}"), v)).collect()
                            }
                            _ => vec![p],
                        };
                        expanded.into_iter().map(|p| p.replace('\u{1}', "{").replace('\u{2}', "}")).collect()
                    })
                } else if let Some((_, values, lit)) = prefix.and_then(|(_, name, values)| {
                    let call = first.strip_prefix('&')?.strip_prefix(name)?.strip_prefix('(')?;
                    Some((name, values, string_at(call)?))
                }) {
                    Some(values.iter().map(|v| format!("{v}{lit}")).collect())
                } else {
                    let name: String = first.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    match prefix {
                        Some((_, n, values)) if *n == name => Some(values.iter().map(|v| v.to_string()).collect()),
                        _ => lets.iter().find(|(n, _)| *n == name).map(|(_, v)| vec![v.clone()]),
                    }
                };
                let Some(paths) = paths else {
                    unreadable.push(format!("{source}: path of .route({})", first.lines().next().unwrap_or("")));
                    continue;
                };
                let rest = &args[args.find(',').map_or(args.len(), |i| i + 1)..];
                let called = |f: &str| {
                    let needle = format!("{f}(");
                    rest.match_indices(&needle).any(|(i, _)| {
                        i == 0 || !rest.as_bytes()[i - 1].is_ascii_alphanumeric() && rest.as_bytes()[i - 1] != b'_'
                    })
                };
                // `any(handler)` takes every verb.
                let all = called("any");
                let verbs: Vec<&str> =
                    ["get", "post", "put", "patch", "delete"].into_iter().filter(|v| all || called(v)).collect();
                if verbs.is_empty() {
                    unreadable.push(format!("{source}: verbs of .route(\"{}\", ...)", paths[0]));
                }
                for path in &paths {
                    for verb in &verbs {
                        out.push(Ours { verb: verb.to_ascii_uppercase(), path: path.clone(), source: source.clone() });
                    }
                }
            }
        }
    }
    assert!(unreadable.is_empty(), "route calls the parity test cannot read:\n{}", unreadable.join("\n"));
    out
}

/// Our pattern filled in: `{x}` is `1`, `{*x}` is `splat`.
fn sample(path: &str, splat: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let end = rest[i..].find('}').unwrap() + i;
        out.push_str(if rest[i + 1..].starts_with('*') { splat } else { "1" });
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

const SPLATS: &[&str] = &["s1", "s1/s2", "s1/s2/s3"];

/// A path with parameter names erased (`{}` and `{*}`): two crates that
/// name the same route's parameters differently register one route.
fn shape(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let end = rest[i..].find('}').unwrap() + i;
        out.push_str(if rest[i + 1..].starts_with('*') { "{*}" } else { "{}" });
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

// ----------------------------------------------------------------- probe

async fn unmatched() -> Response {
    let mut r = StatusCode::NOT_FOUND.into_response();
    r.headers_mut().insert(MARKER, HeaderValue::from_static("1"));
    r
}

struct Probe {
    router: axum::Router,
    _world: common::World,
}

impl Probe {
    fn new() -> Self {
        let world = common::world();
        // `gitvault_app::app` serves the avatar routes beside the API router.
        let router = gitvault_app::routes::routes(world.full.clone())
            .merge(gitvault_app::avatars::routes(world.full.clone()))
            .fallback(unmatched)
            .method_not_allowed_fallback(unmatched);
        Probe { router, _world: world }
    }

    /// Whether a route of the assembled router takes `verb path`.
    async fn serves(&self, verb: &str, path: &str) -> bool {
        let req = Request::builder()
            .method(Method::from_bytes(verb.as_bytes()).unwrap())
            .uri(path)
            .header("content-type", "application/json")
            .body(Body::empty())
            .unwrap();
        let res = self.router.clone().oneshot(req).await.unwrap();
        res.headers().get(MARKER).is_none()
    }
}

/// The served route axum picks for `path` (axum matches the path before
/// the verb): per segment a literal beats a parameter, which beats a splat.
fn best_match<'a>(served: &'a [Ours], path: &str) -> Option<&'a str> {
    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    // Rank per segment: 0 literal, 1 parameter, 2 splat.
    let rank = |route: &str| -> Option<Vec<u8>> {
        let rs: Vec<&str> = route.trim_start_matches('/').split('/').collect();
        let mut out = Vec::new();
        for (i, r) in rs.iter().enumerate() {
            if r.starts_with("{*") {
                return (segs.len() > i).then(|| {
                    out.push(2);
                    out
                });
            }
            let s = segs.get(i)?;
            if r.starts_with('{') {
                out.push(1);
            } else if r == s {
                out.push(0);
            } else {
                return None;
            }
        }
        (rs.len() == segs.len()).then_some(out)
    };
    served.iter().filter_map(|r| rank(&r.path).map(|k| (k, r.path.as_str()))).min().map(|(_, p)| p)
}

/// Whether a legacy literal segment is taken by a one-segment parameter of
/// our route (`/user/orgs` answered by `/user/{user_id}`, which legacy
/// routes elsewhere): shadowed, not served.
fn shadowed(legacy_raw: &str, matched: &str) -> bool {
    let theirs: Vec<&str> = legacy_raw.trim_start_matches('/').split('/').collect();
    let ours: Vec<&str> = matched.trim_start_matches('/').split('/').collect();
    theirs.iter().zip(&ours).any(|(t, o)| {
        let param = o.starts_with('{') && !o.starts_with("{*");
        let literal = !t.is_empty() && !t.contains([':', '*', '(', '?']);
        param && literal
    })
}

// ----------------------------------------------------------------- tests

#[tokio::test]
async fn routes_match_legacy_in_both_directions() {
    let legacy = legacy_routes();
    let probe = Probe::new();

    // Served routes: the scraped calls the router takes.
    let mut served = Vec::new();
    let mut seen = BTreeSet::new();
    for r in our_routes() {
        if !seen.insert((r.verb.clone(), shape(&r.path))) {
            continue;
        }
        if probe.serves(&r.verb, &sample(&r.path, "s1/s2")).await {
            served.push(r);
        }
    }
    // Floor: the full assembly serves 472 (Rust ⊆ legacy); a drop means
    // the probe or a mount broke.
    assert!(served.len() >= 450, "only {} served routes found", served.len());

    // 1. Rust ⊆ legacy.
    let mut missing = Vec::new();
    for r in &served {
        if EXTRAS.iter().any(|(v, p, _)| *v == r.verb && shape(p) == shape(&r.path)) {
            continue;
        }
        let samples: Vec<String> = if r.path.contains("{*") {
            SPLATS.iter().map(|s| sample(&r.path, s)).collect()
        } else {
            vec![sample(&r.path, "")]
        };
        let ok = samples
            .iter()
            .all(|s| legacy.iter().any(|l| l.verb == r.verb && l.pattern.captures(s).is_some()));
        if !ok {
            missing.push(format!("{} {} ({})", r.verb, r.path, r.source));
        }
    }
    assert!(missing.is_empty(), "served routes without a legacy counterpart:\n{}", missing.join("\n"));
    for (v, p, why) in EXTRAS {
        assert!(served.iter().any(|r| r.verb == *v && shape(&r.path) == shape(p)), "stale extra {v} {p} ({why})");
    }

    // 2. Legacy → Rust.
    let mut unserved = BTreeSet::new();
    for l in &legacy {
        let gap = DISPATCHER_GAPS.iter().any(|(v, p)| *v == l.verb && *p == l.raw);
        let shadow = l.plain && best_match(&served, &l.sample).is_some_and(|m| shadowed(&l.raw, m));
        if gap || shadow || !probe.serves(&l.verb, &l.sample).await {
            unserved.insert(format!("{}\t{}", l.verb, l.raw));
        }
    }
    let total = legacy.iter().map(|l| format!("{}\t{}", l.verb, l.raw)).collect::<BTreeSet<_>>().len();
    eprintln!(
        "route parity: {} served routes, all in legacy ({} allow-listed); legacy {} distinct routes, {} served, {} not",
        served.len(),
        EXTRAS.len(),
        total,
        total - unserved.len(),
        unserved.len()
    );

    let path = workspace_root().join(UNSERVED);
    if std::env::var_os("GITVAULT_PARITY_BLESS").is_some() {
        let mut text = String::from(
            "# Legacy routes the assembled app does not serve. May only shrink; see\n\
             # crates/api/gitvault-app/tests/route_parity.rs. VERB<TAB>PATTERN\n",
        );
        for u in &unserved {
            text.push_str(u);
            text.push('\n');
        }
        std::fs::write(&path, text).unwrap();
        return;
    }
    let listed: BTreeSet<String> = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (bless with GITVAULT_PARITY_BLESS=1)", path.display()))
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(str::to_owned)
        .collect();
    let regressed: Vec<&String> = unserved.difference(&listed).collect();
    let landed: Vec<&String> = listed.difference(&unserved).collect();
    assert!(
        regressed.is_empty(),
        "legacy routes no longer served (or new in the fixture):\n{}",
        regressed.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n")
    );
    assert!(
        landed.is_empty(),
        "now served, remove from {UNSERVED} (or bless):\n{}",
        landed.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n")
    );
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
    // Samples of legacy patterns match their own pattern.
    for l in &legacy {
        assert!(l.pattern.captures(&l.sample).is_some(), "{} {} -> {}", l.verb, l.raw, l.sample);
    }
}

#[test]
fn splat_samples_are_strict() {
    // A catch-all must not pass on one legacy suffix route.
    assert_eq!(sample("/repositories/{id}/branches/{*rest}", "s1"), "/repositories/1/branches/s1");
    let legacy = legacy_routes();
    let all = |verb: &str, path: &str| {
        SPLATS
            .iter()
            .all(|s| legacy.iter().any(|l| l.verb == verb && l.pattern.captures(&sample(path, s)).is_some()))
    };
    assert!(all("GET", "/repositories/{id}/contents/{*path}"));
    assert!(!all("DELETE", "/repositories/{id}/branches/{*rest}"));
}

#[test]
fn shadowing_needs_a_parameter_over_a_literal() {
    let ours = |p: &str| Ours { verb: "GET".into(), path: p.into(), source: String::new() };
    let served = vec![ours("/user/{user_id}"), ours("/user/emails"), ours("/repositories/{id}/commits/{*rest}")];
    assert_eq!(best_match(&served, "/user/orgs"), Some("/user/{user_id}"));
    assert_eq!(best_match(&served, "/user/emails"), Some("/user/emails"));
    assert_eq!(best_match(&served, "/repositories/1/commits/a/pulls"), Some("/repositories/{id}/commits/{*rest}"));
    assert_eq!(best_match(&served, "/nope"), None);
    assert!(shadowed("/user/orgs", "/user/{user_id}"));
    assert!(!shadowed("/user/:user_id", "/user/{user_id}"));
    assert!(!shadowed("/user/orgs", "/user/orgs"));
    assert!(!shadowed("/repositories/:repository_id/commits/*/pulls", "/repositories/{id}/commits/{*rest}"));
}
