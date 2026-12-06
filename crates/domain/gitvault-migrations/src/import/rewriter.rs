//! `UserContentRewriter#process` (`lib/github/migrator/user_content_rewriter.rb`):
//! rewrites links to migrated repositories, issues, pull requests and
//! comments, `@mentions` of migrated users and teams, and attachment URLs
//! in a body.

use crate::import::resource::{migratable_model_for, ResourceSet};

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The matches of `/(#{Regexp.escape(prefix)}\S+)\b/` in `content`.
fn scan_prefixed(content: &str, prefix: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = content[from..].find(prefix) {
        let start = from + i;
        let after = start + prefix.len();
        let run_end = content[after..].find(char::is_whitespace).map_or(content.len(), |n| after + n);
        // Backtrack to the last word boundary after at least one character.
        let mut end = None;
        let chars: Vec<(usize, char)> = content[after..run_end].char_indices().map(|(k, c)| (after + k, c)).collect();
        for (k, (pos, c)) in chars.iter().enumerate().rev() {
            let next = content[pos + c.len_utf8()..].chars().next();
            let boundary = is_word(*c) != next.is_some_and(is_word);
            if boundary {
                end = Some(pos + c.len_utf8());
                break;
            }
            let _ = k;
        }
        match end {
            Some(e) => {
                out.push(content[start..e].to_owned());
                from = e;
            }
            None => from = after.max(start + 1),
        }
        if from >= content.len() {
            break;
        }
    }
    out
}

fn ends_with_anchor(url: &str) -> bool {
    let Some((_, anchor)) = url.rsplit_once('#') else { return false };
    ["commitcomment-", "issuecomment-", "event-", "r"].iter().any(|p| {
        anchor.strip_prefix(p).is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// The matches of `MENTION_REGEX` (`/@([\w\-]+)(?:\/([\w\-]+)+)?/`):
/// `(start, end, login, team)`.
fn mentions(content: &str) -> Vec<(usize, usize, String, Option<String>)> {
    let word = |c: char| is_word(c) || c == '-';
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(at) = content[i..].find('@') {
        let start = i + at;
        let a = start + 1;
        let login_end = content[a..].find(|c: char| !word(c)).map_or(content.len(), |n| a + n);
        if login_end == a {
            i = a;
            continue;
        }
        let mut end = login_end;
        let mut team = None;
        if content[login_end..].starts_with('/') {
            let t = login_end + 1;
            let team_end = content[t..].find(|c: char| !word(c)).map_or(content.len(), |n| t + n);
            if team_end > t {
                team = Some(content[t..team_end].to_owned());
                end = team_end;
            }
        }
        out.push((start, end, content[a..login_end].to_owned(), team));
        i = end;
    }
    out
}

/// `File.extname` and `File.basename(path, ext)` of a URL.
fn split_name(url: &str) -> (String, String) {
    let base = url.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    match base.rfind('.') {
        Some(i) if i > 0 => (base[..i].to_owned(), base[i..].to_owned()),
        _ => (base.to_owned(), String::new()),
    }
}

/// `gsub(/(https?:\/\/\S+)?\/\S+#{name}(#{ext})?/, target)`.
fn replace_attachment(content: &str, name: &str, ext: &str, target: &str) -> String {
    if name.is_empty() {
        return content.to_owned();
    }
    let mut out = String::new();
    let mut rest = content;
    loop {
        // The earliest token holding `/` + something + name.
        let mut found = None;
        let mut offset = 0;
        for token in rest.split_inclusive(char::is_whitespace) {
            let tok = token.trim_end_matches(char::is_whitespace);
            if let Some(k) = tok.rfind(name) {
                // Leftmost start: a scheme, or a `/` with something before the name.
                let http = ["http://", "https://"].iter().filter_map(|p| tok[..k].find(p)).min();
                let slash = tok[..k].find('/').filter(|&s| s + 1 < k);
                let start = match (http, slash) {
                    (Some(h), Some(s)) => Some(h.min(s)),
                    (h, s) => h.or(s),
                };
                if let Some(s) = start {
                    let mut end = k + name.len();
                    if !ext.is_empty() && tok[end..].starts_with(ext) {
                        end += ext.len();
                    }
                    found = Some((offset + s, offset + end));
                    break;
                }
            }
            offset += token.len();
        }
        match found {
            Some((s, e)) => {
                out.push_str(&rest[..s]);
                out.push_str(target);
                rest = &rest[e..];
            }
            None => {
                out.push_str(rest);
                return out;
            }
        }
    }
}

/// An attachment of the model being rewritten, with its resource URLs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentUrls {
    pub source_url: String,
    pub target_url: String,
}

/// `process(model)`: the rewritten body, or `None` for a nil body.
pub fn rewrite(body: Option<&str>, resources: &ResourceSet, attachments: &[AttachmentUrls]) -> Option<String> {
    let mut content = body?.to_owned();
    let lookup = |url: &str| resources.target_url_for(url);
    let repo_source_urls: Vec<String> = resources
        .resources
        .iter()
        .filter(|r| {
            r.model_type.as_deref() == Some("repository")
                && migratable_model_for("repository", false).is_some_and(|m| m.cache_url_lookups)
        })
        .map(|r| r.source_url.clone())
        .collect();

    for repo in &repo_source_urls {
        let mut replace: Vec<(String, String)> = Vec::new();
        for url in scan_prefixed(&content, repo) {
            let tail = &url[repo.len()..];
            let deep = ["/issues/", "/pull/", "/milestones/", "/files/"]
                .iter()
                .any(|p| tail.strip_prefix(p).is_some_and(|r| !r.is_empty()));
            if deep || ends_with_anchor(&url) {
                if let Some(t) = lookup(&url) {
                    replace.push((url.clone(), t));
                }
            } else if ["/compare/", "/tree/", "/blob/", "/commit/"].iter().any(|p| tail.starts_with(p)) {
                if let Some(t) = lookup(repo) {
                    replace.push((url.clone(), url.replacen(repo.as_str(), &t, 1)));
                }
            }
        }
        for (from, to) in replace {
            content = content.replacen(&from, &to, 1);
        }
    }

    // Mentions are resolved against the host of the first repository.
    if let Some(first) = repo_source_urls.first() {
        let base = match first.split_once("://") {
            Some((scheme, rest)) => format!("{scheme}://{}", rest.split(['/', ':']).next().unwrap_or_default()),
            None => String::new(),
        };
        let found = mentions(&content);
        let mut out = String::new();
        let mut last = 0;
        for (start, end, login, team) in found {
            let source = match &team {
                Some(t) => format!("{base}/orgs/{login}/teams/{t}"),
                None => format!("{base}/{login}"),
            };
            let original = match &team {
                Some(t) => format!("@{login}/{t}"),
                None => format!("@{login}"),
            };
            let replacement = match lookup(&source) {
                Some(target) => {
                    let path = target.split_once("://").map_or(target.as_str(), |(_, r)| r);
                    let parts: Vec<&str> = path.split('/').skip(1).collect();
                    if parts.first() == Some(&"orgs") && parts.get(2) == Some(&"teams") {
                        format!("@{}/{}", parts.get(1).unwrap_or(&""), parts.get(3).unwrap_or(&""))
                    } else {
                        format!("@{}", parts.first().unwrap_or(&""))
                    }
                }
                None => original,
            };
            out.push_str(&content[last..start]);
            out.push_str(&replacement);
            last = end;
        }
        out.push_str(&content[last..]);
        content = out;
    }

    for a in attachments {
        let (name, ext) = split_name(&a.source_url);
        content = replace_attachment(&content, &name, &ext, &a.target_url);
    }
    Some(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::resource::MigratableResource;

    fn res(mt: &str, src: &str, target: &str) -> MigratableResource {
        MigratableResource { target_url: Some(target.into()), ..MigratableResource::new("g", mt, src) }
    }

    fn set() -> ResourceSet {
        ResourceSet {
            resources: vec![
                res("repository", "https://src.test/old/app", "https://gv.test/acme/app"),
                res("issue", "https://src.test/old/app/issues/1", "https://gv.test/acme/app/issues/7"),
                res("issue_comment", "https://src.test/old/app/issues/1#issuecomment-5", "https://gv.test/acme/app/issues/7#issuecomment-99"),
                res("user", "https://src.test/mona", "https://gv.test/mona-gv"),
                res("team", "https://src.test/orgs/old/teams/core", "https://gv.test/orgs/acme/teams/core-gv"),
            ],
        }
    }

    #[test]
    fn rewrites_links() {
        let body = "See https://src.test/old/app/issues/1. And https://src.test/old/app/issues/1#issuecomment-5 \
                    and https://src.test/old/app/blob/main/README.md, https://src.test/old/app/issues/2";
        let out = rewrite(Some(body), &set(), &[]).unwrap();
        assert_eq!(
            out,
            "See https://gv.test/acme/app/issues/7. And https://gv.test/acme/app/issues/7#issuecomment-99 \
             and https://gv.test/acme/app/blob/main/README.md, https://src.test/old/app/issues/2"
        );
    }

    #[test]
    fn rewrites_mentions() {
        let out = rewrite(Some("cc @mona @old/core @nobody"), &set(), &[]).unwrap();
        assert_eq!(out, "cc @mona-gv @acme/core-gv @nobody");
    }

    #[test]
    fn rewrites_attachments() {
        let a = AttachmentUrls {
            source_url: "https://src.test/user-attachments/assets/abc123.png".into(),
            target_url: "https://gv.test/user-attachments/assets/new.png".into(),
        };
        let out = rewrite(Some("![img](https://src.test/user-attachments/assets/abc123.png) end"), &ResourceSet::default(), &[a])
            .unwrap();
        assert_eq!(out, "![img](https://gv.test/user-attachments/assets/new.png) end");
    }

    #[test]
    fn nil_body() {
        assert_eq!(rewrite(None, &set(), &[]), None);
    }

    #[test]
    fn scan_backtracks_to_word_boundary() {
        assert_eq!(scan_prefixed("x https://a/b/issues/1). y", "https://a/b"), vec!["https://a/b/issues/1".to_string()]);
    }
}
