//! Branch, commit and comparison bodies. Field order follows the legacy
//! hashes: `short_branch_hash` / `short_branch_with_protection_hash`
//! (`app/api/serializer/repositories_dependency.rb:1583,1602`),
//! `branch_hash` / `branch_with_protection_hash` / `branch_protection_hash`
//! (`app/api/serializer/git_data_dependency.rb:394,413,426`),
//! `git_commit_hash` (`git_data_dependency.rb:115`) and
//! `gitvault_comparison_hash` / `condensed_diff_entry_hash`
//! (`repositories_dependency.rb:784,823`).

use serde::Serialize;

use gitvault_core::ports::RepoInfo;
use gitvault_core::protection::{BranchProtection, Enforcement};
use gitvault_git::compare::{CommitSummary, FileChange, FileStatus, Signature};

use super::common::{commit_node_id, repo_path, time, web_base};
use crate::ApiConfig;

/// URL bases for one repository.
pub(crate) struct Urls {
    api: String,
    web: String,
    /// `owner/name`, encoded.
    pub path: String,
    repo: gitvault_core::ids::RepoId,
}

impl Urls {
    pub fn new(cfg: &ApiConfig, repo: &RepoInfo) -> Self {
        Self { api: cfg.api_base.clone(), web: web_base(cfg), path: repo_path(repo), repo: repo.id }
    }
    /// `url("/repos/<owner>/<name><suffix>")`.
    pub fn api(&self, suffix: &str) -> String {
        format!("{}/repos/{}{}", self.api, self.path, suffix)
    }
    /// `html_url("/<owner>/<name><suffix>")`, also `repository.permalink + suffix`.
    pub fn html(&self, suffix: &str) -> String {
        format!("{}/{}{}", self.web, self.path, suffix)
    }
}

// ------------------------------------------------------------- commits

#[derive(Serialize)]
pub struct ActorBody {
    pub name: String,
    pub email: String,
    pub date: String,
}

fn actor(s: &Signature) -> ActorBody {
    ActorBody { name: s.name.clone(), email: s.email.clone(), date: time(s.time) }
}

#[derive(Serialize)]
pub struct ShaUrl {
    pub sha: String,
    pub url: String,
}

/// `verification_hash`. Signatures are not verified yet: a signed commit is
/// reported unverified (reason `unknown_key`), and its signature and payload
/// are not filled in.
#[derive(Serialize)]
pub struct Verification {
    pub verified: bool,
    pub reason: &'static str,
    pub signature: Option<String>,
    pub payload: Option<String>,
    pub verified_at: Option<String>,
}

#[derive(Serialize)]
pub struct InnerCommit {
    pub author: ActorBody,
    pub committer: ActorBody,
    pub message: String,
    pub tree: ShaUrl,
    pub url: String,
    pub comment_count: u64,
    pub verification: Verification,
}

#[derive(Serialize)]
pub struct ParentBody {
    pub sha: String,
    pub url: String,
    pub html_url: String,
}

/// `git_commit_hash`.
#[derive(Serialize)]
pub struct CommitBody {
    pub sha: String,
    pub node_id: String,
    pub commit: InnerCommit,
    pub url: String,
    pub html_url: String,
    pub comments_url: String,
    /// `user_hash_by_email`: users are not looked up yet, so `null`.
    pub author: Option<()>,
    pub committer: Option<()>,
    pub parents: Vec<ParentBody>,
}

pub(crate) fn commit(u: &Urls, c: &CommitSummary) -> CommitBody {
    let sha = c.oid.as_str();
    CommitBody {
        sha: sha.to_owned(),
        node_id: commit_node_id(u.repo, sha),
        commit: InnerCommit {
            author: actor(&c.author),
            committer: actor(&c.committer),
            message: c.message.clone(),
            tree: ShaUrl {
                sha: c.tree.as_str().to_owned(),
                url: u.api(&format!("/git/trees/{}", c.tree.as_str())),
            },
            url: u.api(&format!("/git/commits/{sha}")),
            // Commit comments are not modelled.
            comment_count: 0,
            verification: Verification {
                verified: false,
                reason: if c.signed { "unknown_key" } else { "unsigned" },
                signature: None,
                payload: None,
                verified_at: None,
            },
        },
        url: u.api(&format!("/commits/{sha}")),
        html_url: u.html(&format!("/commit/{sha}")),
        comments_url: u.api(&format!("/commits/{sha}/comments")),
        author: None,
        committer: None,
        parents: c
            .parents
            .iter()
            .map(|p| ParentBody {
                sha: p.as_str().to_owned(),
                url: u.api(&format!("/commits/{}", p.as_str())),
                html_url: u.html(&format!("/commit/{}", p.as_str())),
            })
            .collect(),
    }
}

// ------------------------------------------------------------- branches

#[derive(Serialize)]
pub struct CheckBody {
    pub context: String,
    /// `integration_id`: apps are not modelled, so `null`.
    pub app_id: Option<u64>,
}

#[derive(Serialize)]
pub struct StatusChecksSummary {
    pub enforcement_level: &'static str,
    pub contexts: Vec<String>,
    pub checks: Vec<CheckBody>,
}

/// `branch_protection_hash` (deprecated summary).
#[derive(Serialize)]
pub struct ProtectionSummary {
    pub enabled: bool,
    pub required_status_checks: StatusChecksSummary,
}

pub(crate) fn protection_summary(p: Option<&BranchProtection>) -> ProtectionSummary {
    let Some(p) = p else {
        return ProtectionSummary {
            enabled: false,
            required_status_checks: StatusChecksSummary {
                enforcement_level: "off",
                contexts: Vec::new(),
                checks: Vec::new(),
            },
        };
    };
    let (level, contexts) = match &p.required_status_checks {
        None => ("off", Vec::new()),
        Some((Enforcement::NonAdmins, c)) => ("non_admins", c.clone()),
        Some((Enforcement::Everyone, c)) => ("everyone", c.clone()),
    };
    ProtectionSummary {
        enabled: true,
        required_status_checks: StatusChecksSummary {
            enforcement_level: level,
            checks: contexts.iter().map(|c| CheckBody { context: c.clone(), app_id: None }).collect(),
            contexts,
        },
    }
}

/// `protected_branch_base_path`, as a URL. The branch name is interpolated
/// as is, like the legacy string.
pub(crate) fn protection_url(u: &Urls, name: &str) -> String {
    u.api(&format!("/branches/{name}/protection"))
}

#[derive(Serialize)]
pub struct ShortCommit {
    pub sha: String,
    pub url: String,
}

/// `short_branch_hash`, optionally merged with the protection fields.
#[derive(Serialize)]
pub struct ShortBranch {
    pub name: String,
    pub commit: ShortCommit,
    pub protected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protection: Option<ProtectionSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protection_url: Option<String>,
}

pub(crate) fn short_branch(
    u: &Urls,
    name: &str,
    sha: &str,
    protection: Option<&BranchProtection>,
    with_protection: bool,
) -> ShortBranch {
    ShortBranch {
        name: name.to_owned(),
        commit: ShortCommit { sha: sha.to_owned(), url: u.api(&format!("/commits/{sha}")) },
        protected: protection.is_some(),
        protection: with_protection.then(|| protection_summary(protection)),
        protection_url: with_protection.then(|| protection_url(u, name)),
    }
}

#[derive(Serialize)]
pub struct BranchLinks {
    #[serde(rename = "self")]
    pub self_: String,
    pub html: String,
}

/// `branch_with_protection_hash`.
#[derive(Serialize)]
pub struct Branch {
    pub name: String,
    pub commit: CommitBody,
    pub _links: BranchLinks,
    pub protected: bool,
    pub protection: ProtectionSummary,
    pub protection_url: String,
}

pub(crate) fn branch(u: &Urls, name: &str, c: &CommitSummary, protection: Option<&BranchProtection>) -> Branch {
    Branch {
        name: name.to_owned(),
        commit: commit(u, c),
        _links: BranchLinks { self_: u.api(&format!("/branches/{name}")), html: u.html(&format!("/tree/{name}")) },
        protected: protection.is_some(),
        protection: protection_summary(protection),
        protection_url: protection_url(u, name),
    }
}

// ------------------------------------------------------------- compare

/// `condensed_diff_entry_hash`. The blob, raw and contents URLs use the head
/// commit (or the merge base for removed files) and the path, as in
/// `diff_url` / `diff_contents_url`.
#[derive(Serialize)]
pub struct FileBody {
    pub sha: Option<String>,
    pub filename: String,
    pub status: &'static str,
    pub additions: u64,
    pub deletions: u64,
    pub changes: u64,
    pub blob_url: String,
    pub raw_url: String,
    pub contents_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_filename: Option<String>,
}

pub(crate) fn file(u: &Urls, head: &str, base: &str, f: &FileChange) -> FileBody {
    let sha = if f.status == FileStatus::Removed { base } else { head };
    let path = crate::encode::legacy_encode(&f.path);
    FileBody {
        sha: f.blob.as_ref().map(|o| o.as_str().to_owned()),
        filename: f.path.clone(),
        status: f.status.label(),
        additions: f.additions,
        deletions: f.deletions,
        changes: f.additions + f.deletions,
        blob_url: u.html(&format!("/blob/{sha}/{path}")),
        raw_url: u.html(&format!("/raw/{sha}/{path}")),
        contents_url: u.api(&format!("/contents/{path}?ref={sha}")),
        patch: f.patch.clone(),
        previous_filename: f.old_path.clone(),
    }
}

/// `gitvault_comparison_hash`.
#[derive(Serialize)]
pub struct Comparison {
    pub url: String,
    pub html_url: String,
    pub permalink_url: String,
    pub diff_url: String,
    pub patch_url: String,
    pub base_commit: CommitBody,
    pub merge_base_commit: CommitBody,
    pub status: &'static str,
    pub ahead_by: u64,
    pub behind_by: u64,
    pub total_commits: u64,
    pub commits: Vec<CommitBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<FileBody>>,
}

/// `Comparison#status`.
pub(crate) fn status(ahead: u64, behind: u64) -> &'static str {
    match (ahead > 0, behind > 0) {
        (true, true) => "diverged",
        (true, false) => "ahead",
        (false, true) => "behind",
        (false, false) => "identical",
    }
}
