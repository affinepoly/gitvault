//! Repository response bodies, in legacy key order.
//!
//! `Api::Serializer::RepositoriesDependency` (app/api/serializer/repositories_dependency.rb):
//! `simple_repository_hash` (:85-110), `repository_url_fields` (:146-188),
//! `legacy_repository_hash` (:363-416), `repository_hash_common_fields` (:418-459),
//! `repository_with_custom_properties_hash` (:469-479), `full_repository_hash` (:567-604);
//! `simple_user_hash` (app/api/serializer/user_dependency.rb:17-52).

use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::Value;

use gitvault_authz::RepoRole;
use gitvault_repos::model::{Account, AccountKind, Repository};
use gitvault_repos::time::xmlschema;

use crate::encode::legacy_encode;

use super::ReposConfig;

/// A JSON value whose objects keep insertion order.
pub enum Node {
    V(Value),
    O(Obj),
    A(Vec<Node>),
}

#[derive(Default)]
pub struct Obj(Vec<(&'static str, Node)>);

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set(&mut self, k: &'static str, v: impl Into<Node>) -> &mut Self {
        let v = v.into();
        if let Some(slot) = self.0.iter_mut().find(|(key, _)| *key == k) {
            slot.1 = v;
        } else {
            self.0.push((k, v));
        }
        self
    }
}

impl From<Value> for Node {
    fn from(v: Value) -> Self {
        Node::V(v)
    }
}
impl From<Obj> for Node {
    fn from(o: Obj) -> Self {
        Node::O(o)
    }
}
impl From<&str> for Node {
    fn from(s: &str) -> Self {
        Node::V(Value::from(s))
    }
}
impl From<String> for Node {
    fn from(s: String) -> Self {
        Node::V(Value::from(s))
    }
}
impl From<bool> for Node {
    fn from(b: bool) -> Self {
        Node::V(Value::from(b))
    }
}
impl From<u64> for Node {
    fn from(n: u64) -> Self {
        Node::V(Value::from(n))
    }
}
impl From<Option<String>> for Node {
    fn from(s: Option<String>) -> Self {
        Node::V(s.map_or(Value::Null, Value::from))
    }
}

impl Serialize for Node {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Node::V(v) => v.serialize(s),
            Node::O(o) => o.serialize(s),
            Node::A(a) => {
                let mut seq = s.serialize_seq(Some(a.len()))?;
                for n in a {
                    seq.serialize_element(n)?;
                }
                seq.end()
            }
        }
    }
}

impl Serialize for Obj {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
}

pub use crate::shared::node_id::node_id;

/// The owner as the serializer sees it.
pub struct OwnerView<'a> {
    pub id: u64,
    pub login: &'a str,
    pub kind: AccountKind,
}

impl<'a> From<&'a Account> for OwnerView<'a> {
    fn from(a: &'a Account) -> Self {
        Self { id: a.id, login: &a.login, kind: a.kind }
    }
}

/// `simple_user_hash`.
pub fn user_hash(cfg: &ReposConfig, u: &OwnerView<'_>) -> Obj {
    let base = format!("{}{}", cfg.api_base, legacy_encode(&format!("/users/{}", u.login)));
    let mut h = Obj::new();
    h.set("login", u.login)
        .set(
            "id",
            u.id,
        )
        .set(
            "node_id",
            match u.kind {
                AccountKind::User => node_id("U", u.id),
                AccountKind::Organization => node_id("O", u.id),
            },
        )
        .set("avatar_url", format!("{}/u/{}?v=4", cfg.avatars_base, u.id))
        .set("gravatar_id", "")
        .set("url", base.clone())
        .set("html_url", format!("{}/{}", cfg.web_base, u.login))
        .set("followers_url", format!("{base}/followers"))
        .set("following_url", format!("{base}/following{{/other_user}}"))
        .set("gists_url", format!("{base}/gists{{/gist_id}}"))
        .set("starred_url", format!("{base}/starred{{/owner}}{{/repo}}"))
        .set("subscriptions_url", format!("{base}/subscriptions"))
        .set("organizations_url", format!("{base}/orgs"))
        .set("repos_url", format!("{base}/repos"))
        .set("events_url", format!("{base}/events{{/privacy}}"))
        .set("received_events_url", format!("{base}/received_events"))
        .set(
            "type",
            match u.kind {
                AccountKind::User => "User",
                AccountKind::Organization => "Organization",
            },
        )
        .set("user_view_type", "public")
        .set("site_admin", false);
    h
}

const URL_FIELDS: [(&str, &str); 36] = [
    ("forks_url", "/forks"),
    ("keys_url", "/keys{/key_id}"),
    ("collaborators_url", "/collaborators{/collaborator}"),
    ("teams_url", "/teams"),
    ("hooks_url", "/hooks"),
    ("issue_events_url", "/issues/events{/number}"),
    ("events_url", "/events"),
    ("assignees_url", "/assignees{/user}"),
    ("branches_url", "/branches{/branch}"),
    ("tags_url", "/tags"),
    ("blobs_url", "/git/blobs{/sha}"),
    ("git_tags_url", "/git/tags{/sha}"),
    ("git_refs_url", "/git/refs{/sha}"),
    ("trees_url", "/git/trees{/sha}"),
    ("statuses_url", "/statuses/{sha}"),
    ("languages_url", "/languages"),
    ("stargazers_url", "/stargazers"),
    ("contributors_url", "/contributors"),
    ("subscribers_url", "/subscribers"),
    ("subscription_url", "/subscription"),
    ("commits_url", "/commits{/sha}"),
    ("git_commits_url", "/git/commits{/sha}"),
    ("comments_url", "/comments{/number}"),
    ("issue_comment_url", "/issues/comments{/number}"),
    ("contents_url", "/contents/{+path}"),
    ("compare_url", "/compare/{base}...{head}"),
    ("merges_url", "/merges"),
    ("archive_url", "/{archive_format}{/ref}"),
    ("downloads_url", "/downloads"),
    ("issues_url", "/issues{/number}"),
    ("pulls_url", "/pulls{/number}"),
    ("milestones_url", "/milestones{/number}"),
    ("notifications_url", "/notifications{?since,all,participating}"),
    ("labels_url", "/labels{/name}"),
    ("releases_url", "/releases{/id}"),
    ("deployments_url", "/deployments"),
];

/// `Repository.permissions_hash(role)` (ability_dependency.rb:115-137).
pub fn permissions_hash(role: Option<RepoRole>) -> Obj {
    let at = |r: RepoRole| role.is_some_and(|x| x >= r);
    let mut h = Obj::new();
    h.set("admin", at(RepoRole::Admin))
        .set("maintain", at(RepoRole::Maintain))
        .set("push", at(RepoRole::Write))
        .set("triage", at(RepoRole::Triage))
        .set("pull", at(RepoRole::Read));
    h
}

/// Per-request options (`Api::SerializerOptions`).
#[derive(Default, Clone, Copy)]
pub struct HashOptions {
    /// `options[:current_user].present?` and the caller's role.
    pub permissions: Option<Option<RepoRole>>,
    pub show_merge_settings: bool,
}

/// `legacy_repository_hash` + `repository_hash_common_fields`.
pub fn repository_hash(cfg: &ReposConfig, repo: &Repository, opts: HashOptions) -> Obj {
    let nwo = repo.name_with_owner();
    let path = format!("/repos/{}", legacy_encode(&nwo));
    let url = format!("{}{}", cfg.api_base, path);
    let host = cfg.web_base.split("://").nth(1).unwrap_or(&cfg.web_base).to_owned();
    let owner = OwnerView { id: repo.owner_id, login: &repo.owner_login, kind: repo.owner_kind };

    let mut h = Obj::new();
    // repository_identifier_hash
    h.set("id", repo.id.get())
        .set("node_id", node_id("R", repo.id.get()))
        .set("name", repo.name.as_str())
        .set("full_name", nwo.as_str())
        .set("private", repo.visibility.is_private());
    // simple_repository_hash `h`
    h.set("owner", user_hash(cfg, &owner))
        .set("html_url", format!("{}/{}", cfg.web_base, nwo))
        .set("description", repo.description.clone())
        .set("fork", repo.is_fork())
        .set("url", url.clone());
    for (k, suffix) in URL_FIELDS {
        h.set(k, format!("{url}{suffix}"));
    }
    h.set("created_at", xmlschema(repo.created_at))
        .set("updated_at", xmlschema(repo.updated_at))
        .set("pushed_at", repo.pushed_at.map(xmlschema))
        // No git:// daemon is served: git_url is the smart HTTP URL, which
        // works for anonymous clones of public repositories as git:// did.
        .set("git_url", format!("{}/{nwo}.git", cfg.web_base))
        .set("ssh_url", match &cfg.ssh_base {
            Some(base) => format!("{base}{nwo}.git"),
            None => format!("git@{host}:{nwo}.git"),
        })
        .set("clone_url", format!("{}/{nwo}.git", cfg.web_base))
        .set("svn_url", format!("{}/{nwo}", cfg.web_base))
        .set("homepage", repo.homepage.clone())
        .set("size", 0u64)
        .set("stargazers_count", 0u64)
        .set("watchers_count", 0u64)
        .set("language", Value::Null)
        .set("has_issues", repo.has_issues)
        .set("has_projects", repo.has_projects)
        .set("has_downloads", false)
        .set("has_wiki", repo.has_wiki)
        .set("has_pages", false)
        .set("has_discussions", false)
        .set("forks_count", 0u64)
        .set("mirror_url", Value::Null)
        .set("archived", repo.archived)
        .set("disabled", false)
        .set("open_issues_count", 0u64)
        .set("license", Value::Null)
        .set("allow_forking", true)
        .set("is_template", repo.is_template)
        .set("web_commit_signoff_required", false)
        .set("has_pull_requests", true)
        .set("pull_request_creation_policy", "all")
        .set("topics", Node::A(Vec::new()))
        .set("visibility", repo.visibility.as_str())
        .set("forks", 0u64)
        .set("open_issues", 0u64)
        .set("watchers", 0u64)
        .set("default_branch", repo.default_branch.as_str());
    if let Some(role) = opts.permissions {
        h.set("permissions", permissions_hash(role));
    }
    if opts.show_merge_settings {
        // Merge settings are not modelled yet: these are the legacy defaults
        // (create_repository_orchestration.rb:71-83, pull_request_dependency.rb:558-572).
        h.set("allow_squash_merge", true)
            .set("allow_merge_commit", true)
            .set("allow_rebase_merge", true)
            .set("allow_auto_merge", false)
            .set("delete_branch_on_merge", false)
            .set("allow_update_branch", false)
            .set("use_squash_pr_title_as_default", false)
            .set("squash_merge_commit_message", "COMMIT_MESSAGES")
            .set("squash_merge_commit_title", "COMMIT_OR_PR_TITLE")
            .set("merge_commit_message", "PR_TITLE")
            .set("merge_commit_title", "MERGE_MESSAGE");
    }
    h
}

/// The configuration-entry settings over a [`repository_hash`]:
/// `has_discussions` (`discussions_on?`), and the merge settings when
/// they are shown (`show_merge_settings`).
pub fn apply_settings(h: &mut Obj, s: &gitvault_repos::RepoSettings, show_merge_settings: bool) {
    h.set("has_discussions", s.has_discussions);
    if show_merge_settings {
        h.set("allow_squash_merge", s.allow_squash_merge)
            .set("allow_merge_commit", s.allow_merge_commit)
            .set("allow_rebase_merge", s.allow_rebase_merge)
            .set("allow_auto_merge", s.allow_auto_merge)
            .set("delete_branch_on_merge", s.delete_branch_on_merge)
            .set("allow_update_branch", s.allow_update_branch)
            .set("use_squash_pr_title_as_default", s.use_squash_pr_title_as_default)
            .set("squash_merge_commit_message", s.squash_merge_commit_message)
            .set("squash_merge_commit_title", s.squash_merge_commit_title)
            .set("merge_commit_message", s.merge_commit_message)
            .set("merge_commit_title", s.merge_commit_title);
    }
}

/// `repository_with_custom_properties_hash` (org repository list).
pub fn repository_with_custom_properties_hash(cfg: &ReposConfig, repo: &Repository, opts: HashOptions) -> Obj {
    let mut h = repository_hash(cfg, repo, opts);
    if repo.owner_kind == AccountKind::Organization {
        h.set("custom_properties", Obj::new());
    }
    h
}

/// `full_repository_hash`. `parent` and `source` are the fork parent and
/// network root (only when the repository is a fork).
pub fn full_repository_hash(
    cfg: &ReposConfig,
    repo: &Repository,
    parent: Option<&Repository>,
    source: Option<&Repository>,
    opts: HashOptions,
) -> Obj {
    let mut h = repository_hash(cfg, repo, opts);
    // content_options drops the caller-specific options for nested repos.
    let nested = HashOptions::default();
    if repo.owner_kind == AccountKind::Organization {
        h.set("custom_properties", Obj::new());
        let org = OwnerView { id: repo.owner_id, login: &repo.owner_login, kind: repo.owner_kind };
        h.set("organization", user_hash(cfg, &org));
    }
    if let Some(p) = parent {
        h.set("parent", repository_hash(cfg, p, nested));
    }
    if let Some(s) = source {
        if s.id != repo.id {
            h.set("source", repository_hash(cfg, s, nested));
        }
    }
    h.set("network_count", 0u64).set("subscribers_count", 0u64);
    h
}
