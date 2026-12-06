//! Model URLs: `ModelUrlService#uncached_internal_url_for_model`
//! (`lib/github/migrator/model_url_service.rb:87-157`) and
//! `UrlHelper.escape_path` (`app/helpers/url_helper.rb:70-85`), plus the
//! time formats the serializers use.

/// `UrlHelper.escape_path`: every byte outside `[a-zA-Z0-9-_!.*'()]` as
/// `%XX` (upper-case). Slashes are escaped too.
pub fn escape_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'!' | b'.' | b'*' | b'\'' | b'(' | b')') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Ruby `File.join(a, b)`: one `/` between the parts.
pub fn join(a: &str, b: &str) -> String {
    match (a.ends_with('/'), b.starts_with('/')) {
        (true, true) => format!("{a}{}", &b[1..]),
        (false, false) => format!("{a}/{b}"),
        _ => format!("{a}{b}"),
    }
}

/// The URL rules, relative to `GitVault.url` (such as `https://gitvault.com`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelUrls {
    pub base: String,
}

impl ModelUrls {
    pub fn new(base: impl Into<String>) -> Self {
        Self { base: base.into().trim_end_matches('/').to_owned() }
    }

    /// `User` and `Organization`: `GitVault.url/<login>`; the ghost has none.
    pub fn user(&self, login: &str, ghost: bool) -> Option<String> {
        (!ghost).then(|| join(&self.base, login))
    }

    /// `Mannequin`: `GitVault.url/<source_login>`.
    pub fn mannequin(&self, source_login: &str) -> String {
        join(&self.base, source_login)
    }

    /// `Repository`: the owner URL joined with the name.
    pub fn repository(&self, owner_login: &str, name: &str) -> String {
        join(&join(&self.base, owner_login), name)
    }

    /// `Team`: the organization URL with `/orgs` inserted, `/teams/<slug>`.
    pub fn team(&self, org_login: &str, slug: &str) -> String {
        format!("{}/orgs/{}/teams/{}", self.base, org_login, escape_path(slug))
    }

    pub fn protected_branch(repo_url: &str, name: &str) -> String {
        join(&join(&join(repo_url, "settings"), "branches"), &escape_path(name))
    }

    pub fn label(repo_url: &str, name: &str) -> String {
        join(&join(repo_url, "labels"), &escape_path(name))
    }

    pub fn milestone(repo_url: &str, number: u64) -> String {
        join(&join(repo_url, "milestones"), &number.to_string())
    }

    pub fn issue(repo_url: &str, number: u64) -> String {
        join(&join(repo_url, "issues"), &number.to_string())
    }

    pub fn pull_request(repo_url: &str, number: u64) -> String {
        join(&join(repo_url, "pull"), &number.to_string())
    }

    /// `IssueComment`: the issue (or pull request) URL with an anchor.
    pub fn issue_comment(issue_url: &str, id: u64) -> String {
        format!("{issue_url}#issuecomment-{id}")
    }

    pub fn review(pull_url: &str, id: u64) -> String {
        format!("{pull_url}/files#pullrequestreview-{id}")
    }

    pub fn release(repo_url: &str, tag_name: &str) -> String {
        join(&join(&join(repo_url, "releases"), "tag"), tag_name)
    }
}

/// `time(t)` in `BaseSerializer`: `t.utc.xmlschema`, such as
/// `2024-01-02T03:04:05Z`.
pub fn xmlschema(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// A raw `Time` through `as_json` (reaction `created_at` in the issue,
/// comment and review serializers): milliseconds, `2024-01-02T03:04:05.000Z`.
pub fn json_time(secs: i64) -> String {
    let s = xmlschema(secs);
    format!("{}.000Z", &s[..s.len() - 1])
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_like_url_helper() {
        assert_eq!(escape_path("release/v1 x"), "release%2Fv1%20x");
        assert_eq!(escape_path("a-b_c.d!(e)*'"), "a-b_c.d!(e)*'");
        assert_eq!(escape_path("é"), "%C3%A9");
    }

    #[test]
    fn model_urls() {
        let u = ModelUrls::new("https://gv.test/");
        let repo = u.repository("acme", "widgets");
        assert_eq!(repo, "https://gv.test/acme/widgets");
        assert_eq!(u.user("ghost", true), None);
        assert_eq!(u.team("acme", "core team"), "https://gv.test/orgs/acme/teams/core%20team");
        assert_eq!(ModelUrls::protected_branch(&repo, "release/*"), format!("{repo}/settings/branches/release%2F*"));
        let pr = ModelUrls::pull_request(&repo, 3);
        assert_eq!(ModelUrls::issue_comment(&pr, 9), format!("{repo}/pull/3#issuecomment-9"));
        assert_eq!(ModelUrls::review(&pr, 4), format!("{repo}/pull/3/files#pullrequestreview-4"));
        assert_eq!(ModelUrls::release(&repo, "v1.0"), format!("{repo}/releases/tag/v1.0"));
    }

    #[test]
    fn times() {
        assert_eq!(xmlschema(0), "1970-01-01T00:00:00Z");
        assert_eq!(xmlschema(1_709_164_800 + 3661), "2024-02-29T01:01:01Z");
        assert_eq!(json_time(0), "1970-01-01T00:00:00.000Z");
    }
}
