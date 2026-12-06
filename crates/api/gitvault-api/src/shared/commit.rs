//! `git_commit_hash` (`app/api/serializer/git_data_dependency.rb:115`), the
//! commit body of repos/list-commits, repos/get-commit, branches and compare.

use serde::Serialize;

#[derive(Serialize)]
pub struct ActorBody {
    pub name: String,
    pub email: String,
    pub date: String,
}

#[derive(Serialize)]
pub struct ShaUrl {
    pub sha: String,
    pub url: String,
}

/// `verification_hash`.
#[derive(Serialize)]
pub struct Verification {
    pub verified: bool,
    pub reason: &'static str,
    pub signature: Option<String>,
    pub payload: Option<String>,
    pub verified_at: Option<String>,
}

#[derive(Serialize)]
pub struct ParentBody {
    pub sha: String,
    pub url: String,
    pub html_url: String,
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
pub struct Stats {
    pub total: u64,
    pub additions: u64,
    pub deletions: u64,
}

/// `git_commit_hash`. `F` is the file entry of repos/get-commit; the other
/// endpoints leave `stats` and `files` out.
#[derive(Serialize)]
pub struct CommitBody<F = serde_json::Value> {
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<Stats>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<F>>,
}

/// The parts of a commit that `git_commit_hash` shows.
pub struct CommitParts<'a, P> {
    pub node_id: String,
    pub sha: &'a str,
    pub tree: &'a str,
    pub parents: P,
    pub author: ActorBody,
    pub committer: ActorBody,
    pub message: String,
    pub verification: Verification,
}

/// Builds the body. `api_repo` is `<api>/repos/<owner>/<name>` and
/// `html_repo` is `<web>/<owner>/<name>`, each already encoded as the caller's
/// endpoint encodes them.
pub fn commit_body<'a, F, P>(api_repo: &str, html_repo: &str, c: CommitParts<'a, P>) -> CommitBody<F>
where
    P: IntoIterator<Item = &'a str>,
{
    let sha = c.sha;
    CommitBody {
        sha: sha.to_owned(),
        node_id: c.node_id,
        commit: InnerCommit {
            author: c.author,
            committer: c.committer,
            message: c.message,
            tree: ShaUrl { sha: c.tree.to_owned(), url: format!("{api_repo}/git/trees/{}", c.tree) },
            url: format!("{api_repo}/git/commits/{sha}"),
            // Commit comments are not modelled.
            comment_count: 0,
            verification: c.verification,
        },
        url: format!("{api_repo}/commits/{sha}"),
        html_url: format!("{html_repo}/commit/{sha}"),
        comments_url: format!("{api_repo}/commits/{sha}/comments"),
        author: None,
        committer: None,
        parents: c
            .parents
            .into_iter()
            .map(|p| ParentBody {
                sha: p.to_owned(),
                url: format!("{api_repo}/commits/{p}"),
                html_url: format!("{html_repo}/commit/{p}"),
            })
            .collect(),
        stats: None,
        files: None,
    }
}
