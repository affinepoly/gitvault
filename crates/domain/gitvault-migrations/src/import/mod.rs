//! Import rules as a pure library: preparing an archive into migratable
//! resources (`ImportPreparer`), translating source URLs (`UrlTranslator`),
//! detecting conflicts (`ConflictsDetector`), applying mappings
//! (`ImportMapper`) and rewriting user content (`UserContentRewriter`).
//! The import itself is the [`crate::ports::ImportExecutor`] port.
//!
//! Lookups on the target instance go through [`TargetLookup`], the part of
//! `ModelUrlService`/`ModelForUrl` these rules read.

pub mod conflicts;
pub mod mapper;
pub mod preparer;
pub mod resource;
pub mod rewriter;
pub mod template;

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::error::MigrationError;

/// What a URL resolves to on the target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// A user account (`User#user?`).
    User { ghost: bool },
    Bot,
    Mannequin { source_login: String },
    Organization,
    Repository,
    Team,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetModel {
    pub id: u64,
    pub kind: TargetKind,
    /// The account login (users, organizations, mannequins).
    pub login: Option<String>,
    /// `url_for_model(model)` on the target.
    pub url: String,
}

/// Target-side lookups.
pub trait TargetLookup {
    /// `model_for_url`.
    fn model_for_url(&self, url: &str) -> Option<TargetModel>;
    /// An account by id (`migratable_resource.model`).
    fn account(&self, id: u64) -> Option<TargetModel>;
    /// `organization.member?(user)`.
    fn is_member(&self, org_id: u64, user_id: u64) -> bool;
    /// `organization.mannequins.find_by(source_login:)`.
    fn mannequin(&self, org_id: u64, source_login: &str) -> Option<TargetModel>;
    /// `User.new(login:).login_reserved?`.
    fn login_reserved(&self, _login: &str) -> bool {
        false
    }
    /// `ModelUrlService#url_valid?`.
    fn url_valid(&self, url: &str) -> bool {
        url_shape_valid(url, |l| self.login_reserved(l))
    }
}

/// `User::LOGIN_REGEX`: `\A[a-zA-Z0-9]+(-[a-zA-Z0-9]+)*\z`.
pub fn valid_login(login: &str) -> bool {
    !login.is_empty() && login.split('-').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn path_parts(url: &str) -> (Vec<String>, Option<String>) {
    let after_scheme = url.split_once("://").map_or(url, |(_, r)| r);
    let (no_frag, frag) = match after_scheme.split_once('#') {
        Some((a, f)) => (a, Some(f.to_owned())),
        None => (after_scheme, None),
    };
    let no_query = no_frag.split('?').next().unwrap_or_default();
    let path = no_query.find('/').map_or("", |i| &no_query[i..]);
    let parts = path.split('/').skip(1).map(str::to_owned).collect::<Vec<_>>();
    let parts = if parts.last().is_some_and(|p| p.is_empty()) { parts[..parts.len() - 1].to_vec() } else { parts };
    (parts, frag)
}

/// `ModelForUrl#valid?` (`model_url_service.rb:215-237`) for the URL shapes
/// of migrated models: users (valid, unreserved login), repositories,
/// teams, apps, projects, issues/pulls/labels/milestones/discussions,
/// comment and event anchors, releases. Gists and pages are not checked.
pub fn url_shape_valid(url: &str, reserved: impl Fn(&str) -> bool) -> bool {
    let (parts, anchor) = path_parts(url);
    let n = parts.len();
    if n == 4 && parts[0] == "orgs" && parts[2] == "teams" {
        return true;
    }
    if n == 1 {
        return valid_login(&parts[0]) && !reserved(&parts[0]);
    }
    // Repositories, and `apps/<slug>`.
    if n == 2 {
        return true;
    }
    if parts.first().is_some_and(|p| p == "marketplace") {
        return true;
    }
    if let Some(a) = anchor {
        let digits = |p: &str| a.strip_prefix(p).is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
        if ["issuecomment-", "discussioncomment-", "r", "commitcomment-", "event-", "pullrequestreviewthread-"]
            .iter()
            .any(|p| digits(p))
        {
            return true;
        }
    }
    if n == 4 && ["issues", "pull", "discussions", "labels", "milestones", "projects"].contains(&parts[2].as_str()) {
        return true;
    }
    if n >= 5 && parts[2] == "releases" && (parts[3] == "tag" || parts[3] == "download") {
        return true;
    }
    if n >= 4 && parts[2] == "security" && parts[3] == "advisories" {
        return true;
    }
    false
}

/// A URL template table: `DefaultUrlTemplates`, or an archive's `urls.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlTemplates {
    pub single: HashMap<String, String>,
    /// Ordered `(subtype, template)` pairs (`issue_comment`, `issue_event`).
    pub sub: HashMap<String, Vec<(String, String)>>,
}

const DEFAULT_TYPES: [&str; 13] = [
    "user",
    "organization",
    "repository",
    "team",
    "milestone",
    "issue",
    "pull_request",
    "pull_request_review_comment",
    "commit_comment",
    "issue_comment",
    "issue_event",
    "release",
    "label",
];

impl Default for UrlTemplates {
    fn default() -> Self {
        let mut t = Self { single: HashMap::new(), sub: HashMap::new() };
        for ty in DEFAULT_TYPES {
            if let Some(s) = template::default_template(ty) {
                t.single.insert(ty.into(), s.into());
            }
            if let Some(subs) = template::default_subtemplates(ty) {
                t.sub.insert(ty.into(), subs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect());
            }
        }
        t
    }
}

impl UrlTemplates {
    /// Parses `urls.json`: values are templates or `{subtype: template}`.
    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let mut t = Self { single: HashMap::new(), sub: HashMap::new() };
        for (k, v) in obj {
            match v {
                Value::String(s) => {
                    t.single.insert(k.clone(), s.clone());
                }
                Value::Object(m) => {
                    let subs = m.iter().filter_map(|(a, b)| Some((a.clone(), b.as_str()?.to_owned()))).collect();
                    t.sub.insert(k.clone(), subs);
                }
                _ => {}
            }
        }
        Some(t)
    }

    pub fn get(&self, model_type: &str) -> Option<&str> {
        self.single.get(model_type).map(String::as_str)
    }
}

/// `UrlTranslator` (`url_translator.rb`).
#[derive(Clone, Debug)]
pub struct UrlTranslator {
    pub from: UrlTemplates,
    pub to: UrlTemplates,
    /// `GitVault.scheme`.
    pub scheme: String,
    /// `GitVault.host_name`.
    pub host: String,
}

impl UrlTranslator {
    pub fn new(from: Option<UrlTemplates>, scheme: &str, host: &str) -> Self {
        Self { from: from.unwrap_or_default(), to: UrlTemplates::default(), scheme: scheme.into(), host: host.into() }
    }

    pub fn default_params(&self) -> BTreeMap<String, String> {
        BTreeMap::from([("scheme".to_string(), self.scheme.clone()), ("host".to_string(), self.host.clone())])
    }

    pub fn extract(&self, template: &str, url: &str) -> Option<BTreeMap<String, String>> {
        template::extract(template, url)
    }

    pub fn expand(&self, template: &str, params: &BTreeMap<String, String>) -> String {
        template::expand(template, params)
    }

    /// `translate(model_type, source_url)`: `Ok(None)` when either table
    /// has no template for the type.
    pub fn translate(&self, model_type: &str, source_url: &str) -> Result<Option<String>, MigrationError> {
        let defaults = UrlTemplates::default();
        let params_target: Option<(BTreeMap<String, String>, String)> =
            if let Some(subs) = self.from.sub.get(model_type).or_else(|| defaults.sub.get(model_type)) {
                let Some(to) = self.to.sub.get(model_type) else { return Ok(None) };
                subs.iter().find_map(|(subtype, t)| {
                    let p = template::extract(t, source_url)?;
                    let target = to.iter().find(|(s, _)| s == subtype)?.1.clone();
                    Some((p, target))
                })
            } else {
                let Some(source) = self.from.get(model_type).or_else(|| defaults.get(model_type)) else { return Ok(None) };
                let Some(to) = self.to.get(model_type) else { return Ok(None) };
                template::extract(source, source_url).map(|p| (p, to.to_owned()))
            };
        match params_target {
            Some((mut params, target)) => {
                params.extend(self.default_params());
                Ok(Some(template::expand(&target, &params)))
            }
            None => {
                let (parts, _) = path_parts(source_url);
                let path = format!("/{}", parts.join("/"));
                Err(MigrationError::UnrecognizableUrl(format!("Couldn't recognize {path:?} as a {model_type}!")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logins() {
        assert!(valid_login("octo-cat9"));
        assert!(!valid_login("octo--cat") && !valid_login("-x") && !valid_login("x-") && !valid_login("a_b"));
    }

    #[test]
    fn url_shapes() {
        let ok = |u| url_shape_valid(u, |l| l == "settings");
        assert!(ok("https://gv.test/mona"));
        assert!(!ok("https://gv.test/mona-"));
        assert!(!ok("https://gv.test/settings"));
        assert!(ok("https://gv.test/acme/widgets"));
        assert!(ok("https://gv.test/orgs/acme/teams/core"));
        assert!(ok("https://gv.test/acme/widgets/issues/1"));
        assert!(ok("https://gv.test/acme/widgets/pull/1#issuecomment-5"));
        assert!(ok("https://gv.test/acme/widgets/releases/tag/v1"));
        assert!(!ok("https://gv.test/acme/widgets/nope"));
    }

    #[test]
    fn translates_between_tables() {
        let mut gitlab = UrlTemplates::default();
        gitlab.single.insert("pull_request".into(), "{scheme}://{+host}/{owner}/{repository}/merge_requests/{pull_request}".into());
        let t = UrlTranslator::new(Some(gitlab), "https", "gv.test");
        assert_eq!(
            t.translate("pull_request", "http://gl.test/a/b/merge_requests/4").unwrap().as_deref(),
            Some("https://gv.test/a/b/pull/4")
        );
        assert_eq!(
            t.translate("issue_comment", "http://gl.test/a/b/pull/4#issuecomment-7").unwrap().as_deref(),
            Some("https://gv.test/a/b/pull/4#issuecomment-7")
        );
        assert_eq!(t.translate("widget", "http://x/y").unwrap(), None);
        assert_eq!(
            t.translate("pull_request", "http://gl.test/a/b/pulls/4").unwrap_err().message(),
            "Couldn't recognize \"/a/b/pulls/4\" as a pull_request!"
        );
    }
}
