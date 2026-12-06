//! The URI templates of the migrator's URL tables and a small RFC 6570
//! subset to extract and expand them (`Addressable::Template` as
//! `UrlTranslator` uses it, `lib/github/migrator/url_translator.rb`).
//!
//! Supported expressions: `{var}` (one path segment, percent-decoded on
//! extract), `{+var}` (reserved: may contain `/`), `{?var}` (optional
//! `?var=value`), `{#var}` (optional fragment) and `{/var*}` (zero or more
//! leading-slash segments). That covers `DefaultUrlTemplates`,
//! `GitLabUrlTemplates` and `BitBucketServerUrlTemplates`.

use std::collections::BTreeMap;

/// `DefaultUrlTemplates` (`default_url_templates.rb`): single templates.
pub fn default_template(model_type: &str) -> Option<&'static str> {
    Some(match model_type {
        "user" => "{scheme}://{+host}/{user}",
        "organization" => "{scheme}://{+host}/{organization}",
        "repository" => "{scheme}://{+host}/{owner}/{repository}",
        "team" => "{scheme}://{+host}/orgs/{owner}/teams/{team}",
        "milestone" => "{scheme}://{+host}/{owner}/{repository}/milestones/{milestone}",
        "issue" => "{scheme}://{+host}/{owner}/{repository}/issues/{issue}",
        "pull_request" => "{scheme}://{+host}/{owner}/{repository}/pull/{pull_request}",
        "pull_request_review_comment" => {
            "{scheme}://{+host}/{owner}/{repository}/pull/{pull_request}/files#r{pull_request_review_comment}"
        }
        "commit_comment" => {
            "{scheme}://{+host}/projects/{owner}/repos/{repository}/commits/{commit}{?commentId}#commitcomment-{commit_comment}"
        }
        "release" => "{scheme}://{+host}/{owner}/{repository}/releases/tag/{release}",
        "label" => "{scheme}://{+host}/{owner}/{repository}/labels/{label}",
        _ => return None,
    })
}

/// `DefaultUrlTemplates` with subtypes (`issue_comment`, `issue_event`).
pub fn default_subtemplates(model_type: &str) -> Option<&'static [(&'static str, &'static str)]> {
    match model_type {
        "issue_comment" => Some(&[
            ("issue", "{scheme}://{+host}/{owner}/{repository}/issues/{number}#issuecomment-{issue_comment}"),
            ("pull_request", "{scheme}://{+host}/{owner}/{repository}/pull/{number}#issuecomment-{issue_comment}"),
        ]),
        "issue_event" => Some(&[
            ("issue", "{scheme}://{+host}/{owner}/{repository}/issues/{number}#event-{event}"),
            ("pull_request", "{scheme}://{+host}/{owner}/{repository}/pull/{number}#event-{event}"),
        ]),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Lit(String),
    Simple(String),
    Reserved(String),
    Query(String),
    Fragment(String),
    PathExplode(String),
}

fn parse(template: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        if open > 0 {
            parts.push(Part::Lit(rest[..open].to_owned()));
        }
        let close = rest[open..].find('}').map(|c| open + c).unwrap_or(rest.len());
        let expr = &rest[open + 1..close.min(rest.len())];
        parts.push(match expr.chars().next() {
            Some('+') => Part::Reserved(expr[1..].to_owned()),
            Some('?') => Part::Query(expr[1..].to_owned()),
            Some('#') => Part::Fragment(expr[1..].to_owned()),
            Some('/') => Part::PathExplode(expr[1..].trim_end_matches('*').to_owned()),
            _ => Part::Simple(expr.to_owned()),
        });
        rest = if close < rest.len() { &rest[close + 1..] } else { "" };
    }
    if !rest.is_empty() {
        parts.push(Part::Lit(rest.to_owned()));
    }
    parts
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encode(s: &str, reserved: bool) -> String {
    let mut out = String::new();
    for &b in s.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~');
        let res = reserved && b":/?#[]@!$&'()*+,;=".contains(&b);
        if unreserved || res {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn matches(parts: &[Part], s: &str, vars: &mut BTreeMap<String, String>) -> bool {
    let Some((first, rest)) = parts.split_first() else { return s.is_empty() };
    match first {
        Part::Lit(l) => s.strip_prefix(l.as_str()).is_some_and(|t| matches(rest, t, vars)),
        Part::Simple(v) | Part::Reserved(v) => {
            let reserved = matches!(first, Part::Reserved(_));
            // Shortest non-empty value first, so the next literal anchors it.
            for end in 1..=s.len() {
                if !s.is_char_boundary(end) {
                    continue;
                }
                let val = &s[..end];
                let bad = if reserved { val.contains(['?', '#']) } else { val.contains(['/', '?', '#']) };
                if bad {
                    break;
                }
                let mut trial = vars.clone();
                trial.insert(v.clone(), decode(val));
                if matches(rest, &s[end..], &mut trial) {
                    *vars = trial;
                    return true;
                }
            }
            false
        }
        Part::Query(v) => {
            if let Some(t) = s.strip_prefix(&format!("?{v}=")) {
                let end = t.find('#').unwrap_or(t.len());
                let mut trial = vars.clone();
                trial.insert(v.clone(), decode(&t[..end]));
                if matches(rest, &t[end..], &mut trial) {
                    *vars = trial;
                    return true;
                }
            }
            matches(rest, s, vars)
        }
        Part::Fragment(v) => {
            if let Some(t) = s.strip_prefix('#') {
                let mut trial = vars.clone();
                trial.insert(v.clone(), decode(t));
                if matches(rest, "", &mut trial) {
                    *vars = trial;
                    return true;
                }
            }
            matches(rest, s, vars)
        }
        Part::PathExplode(v) => {
            // Try every prefix made of whole `/segment`s, longest last.
            let mut ends = vec![0];
            let mut i = 0;
            while s[i..].starts_with('/') {
                let next = s[i + 1..].find(['/', '?', '#']).map_or(s.len(), |n| i + 1 + n);
                if next == i + 1 {
                    break;
                }
                ends.push(next);
                i = next;
                if i >= s.len() {
                    break;
                }
            }
            for end in ends {
                let mut trial = vars.clone();
                if end > 0 {
                    trial.insert(v.clone(), decode(&s[1..end]));
                }
                if matches(rest, &s[end..], &mut trial) {
                    *vars = trial;
                    return true;
                }
            }
            false
        }
    }
}

/// `Addressable::Template#extract`: the variables, or `None` when the URL
/// does not match.
pub fn extract(template: &str, url: &str) -> Option<BTreeMap<String, String>> {
    let mut vars = BTreeMap::new();
    matches(&parse(template), url, &mut vars).then_some(vars)
}

/// `Addressable::Template#expand`.
pub fn expand(template: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for p in parse(template) {
        match p {
            Part::Lit(l) => out.push_str(&l),
            Part::Simple(v) => out.push_str(&vars.get(&v).map(|x| encode(x, false)).unwrap_or_default()),
            Part::Reserved(v) => out.push_str(&vars.get(&v).map(|x| encode(x, true)).unwrap_or_default()),
            Part::Query(v) => {
                if let Some(x) = vars.get(&v) {
                    out.push_str(&format!("?{v}={}", encode(x, false)));
                }
            }
            Part::Fragment(v) => {
                if let Some(x) = vars.get(&v) {
                    out.push('#');
                    out.push_str(&encode(x, true));
                }
            }
            Part::PathExplode(v) => {
                if let Some(x) = vars.get(&v) {
                    for seg in x.split('/') {
                        out.push('/');
                        out.push_str(&encode(seg, false));
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn extracts_default_templates() {
        let t = default_template("repository").unwrap();
        let v = extract(t, "https://gv.test/acme/widgets").unwrap();
        assert_eq!(v, vars(&[("scheme", "https"), ("host", "gv.test"), ("owner", "acme"), ("repository", "widgets")]));
        assert_eq!(extract(t, "https://gv.test/acme"), None);
        let team = extract(default_template("team").unwrap(), "https://gv.test/orgs/acme/teams/core%20team").unwrap();
        assert_eq!(team["team"], "core team");
        let c = default_subtemplates("issue_comment").unwrap();
        assert_eq!(extract(c[0].1, "https://gv.test/a/b/pull/3#issuecomment-9"), None);
        assert_eq!(extract(c[1].1, "https://gv.test/a/b/pull/3#issuecomment-9").unwrap()["issue_comment"], "9");
    }

    #[test]
    fn optional_parts() {
        let t = "{scheme}://{+host}{/segments*}/{user}";
        assert_eq!(extract(t, "https://gl.test/a/b/bob").unwrap()["segments"], "a/b");
        assert!(!extract(t, "https://gl.test/bob").unwrap().contains_key("segments"));
        let cc = default_template("commit_comment").unwrap();
        let v = extract(cc, "https://h/projects/P/repos/r/commits/abc?commentId=5#commitcomment-5").unwrap();
        assert_eq!(v["commentId"], "5");
        let v = extract(cc, "https://h/projects/P/repos/r/commits/abc#commitcomment-5").unwrap();
        assert_eq!(v["commit"], "abc");
    }

    #[test]
    fn expands() {
        let t = default_template("team").unwrap();
        let v = vars(&[("scheme", "https"), ("host", "gv.test"), ("owner", "acme"), ("team", "core team")]);
        assert_eq!(expand(t, &v), "https://gv.test/orgs/acme/teams/core%20team");
    }
}
