//! A pull request's own timeline items, rendered as the issue timeline
//! shows them (issues_dependency.rb:254-261): its commits
//! (`commit_hash` + `event: "committed"`) and its submitted reviews
//! (`pull_request_review_hash` + `event: "reviewed"`). The timeline
//! endpoint (`gitvault-api-timeline`) merges them with comments and events.

use gitvault_core::auth::Principal;
use gitvault_core::ports::RepoInfo;
use gitvault_git::compare::CompareReader;
use gitvault_pulls::model::PullRequest;
use gitvault_pulls::ports::PullStore;
use gitvault_pulls::reviews::ReviewState;
use serde_json::{json, Value};

use crate::{serial, PullsBackend};

/// One rendered timeline item of a pull request.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineItem {
    /// When it sorts, unix seconds.
    pub at: i64,
    /// A stable id within its kind.
    pub id: u64,
    /// The body, `event` included.
    pub json: Value,
}

impl TimelineItem {
    /// The pull request's commits (`PullRequestCommit`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `repo`: the pull request's repository.
    /// - `pull`: the pull request.
    ///
    /// # Returns
    /// One `committed` item per commit, oldest first, at its committer date;
    /// ids are positions in the commit list. Empty when git cannot be read.
    pub async fn commits<B: PullsBackend>(
        b: &B,
        repo: &RepoInfo,
        pull: &PullRequest,
    ) -> Vec<TimelineItem> {
        let base_repo = crate::handlers::repo_of(&pull.base, pull);
        let c = b.compare();
        let Ok(oids) = c.rev_list(base_repo, &pull.base.sha, &pull.head.sha).await else {
            return Vec::new();
        };
        let Ok(summaries) = c.commit_summaries(base_repo, &oids).await else {
            return Vec::new();
        };
        let path = serial::repo_path(repo);
        let api_repo = format!("{}/repos/{path}", b.config().api_base);
        let html_repo = format!("{}/{path}", b.web_base());
        summaries
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let body = crate::handlers::commit_json(&api_repo, &html_repo, repo.id, s);
                let c = &body.commit;
                // `commit_hash(item.commit)`: the git data commit
                // (git_data_dependency.rb), not the REST commit wrapper.
                let parents: Vec<Value> = s
                    .parents
                    .iter()
                    .map(|p| {
                        json!({"sha": p.as_str(), "url": format!("{api_repo}/git/commits/{}", p.as_str()),
                               "html_url": format!("{html_repo}/commit/{}", p.as_str())})
                    })
                    .collect();
                let json = json!({
                    "sha": body.sha,
                    "node_id": body.node_id,
                    "url": c.url,
                    "html_url": body.html_url,
                    "author": c.author,
                    "committer": c.committer,
                    "tree": c.tree,
                    "message": c.message,
                    "parents": parents,
                    "verification": c.verification,
                    "event": "committed",
                });
                TimelineItem { at: s.committer.time, id: i as u64 + 1, json }
            })
            .collect()
    }

    /// The pull request's submitted reviews (`PullRequestReview`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `viewer`: who reads the timeline (author association).
    /// - `repo`: the pull request's repository.
    /// - `pull`: the pull request.
    ///
    /// # Note
    /// Pending reviews are their author's only and never on the timeline.
    ///
    /// # Returns
    /// One `reviewed` item per review at its `submitted_at`, with `state`
    /// lowercase (`PullRequestReview.state_name`) and `updated_at`.
    pub async fn reviews<B: PullsBackend>(
        b: &B,
        viewer: &Principal,
        repo: &RepoInfo,
        pull: &PullRequest,
    ) -> Vec<TimelineItem> {
        let Ok(reviews) = b.pulls().reviews(pull.id).await else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for r in reviews.iter().filter(|r| r.state != ReviewState::Pending) {
            let at = crate::PullQueries::review_submitted_at(b.pulls(), r.id)
                .await
                .ok()
                .flatten();
            let body = serial::review(b, viewer, repo, pull, r, at);
            let mut json = serde_json::to_value(&body).unwrap_or(Value::Null);
            if let Value::Object(m) = &mut json {
                let state = m
                    .get("state")
                    .and_then(Value::as_str)
                    .map(str::to_lowercase);
                if let Some(s) = state {
                    m.insert("state".into(), s.into());
                }
                if let Some(t) = at {
                    m.insert("updated_at".into(), serial::time(t).into());
                }
                m.insert("event".into(), "reviewed".into());
            }
            out.push(TimelineItem {
                at: at.unwrap_or(0) as i64,
                id: r.id.0,
                json,
            });
        }
        out
    }
}
