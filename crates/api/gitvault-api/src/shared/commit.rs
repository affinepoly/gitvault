//! `git_commit_hash` (`app/api/serializer/git_data_dependency.rb:115`), the
//! commit body of repos/list-commits, repos/get-commit, branches and compare.

use serde::Serialize;
use serde_json::Value;

use crate::Backend;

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
    /// `user_hash_by_email` of the author and committer emails ([`link_users`]):
    /// the account, `null` when none, `{}` for a blank email.
    pub author: Value,
    pub committer: Value,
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
        author: Value::Null,
        committer: Value::Null,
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

/// `user_hash_by_email` (git_data_dependency.rb:199-209): `{}` for a blank
/// email, else the account the email belongs to, or `null`.
pub fn user_by_email<B: Backend + ?Sized>(b: &B, email: &str) -> Value {
    if email.trim().is_empty() {
        return Value::Object(serde_json::Map::new());
    }
    b.user_by_email(email).unwrap_or(Value::Null)
}

/// Fills a commit body's `author` and `committer` from its signatures' emails.
pub fn link_users<B: Backend + ?Sized, F>(b: &B, body: &mut CommitBody<F>) {
    body.author = user_by_email(b, &body.commit.author.email);
    body.committer = user_by_email(b, &body.commit.committer.email);
}
