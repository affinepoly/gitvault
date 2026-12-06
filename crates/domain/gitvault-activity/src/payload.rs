//! Event payloads (`lib/stratocaster/attributes/*.rb`, `#payload`).
//!
//! [`Payload::to_json`] renders the API form: the stored hash without its
//! `legacy` key (`Event#current_payload`, `event.rb:422-429`) and without
//! `repository` (`event_payload`, `app/api/serializer/events_dependency.rb:101-105`).
//! Those two keys only fed the legacy web dashboard, so they are not stored.
//!
//! Hashes owned by other domains (`issue_hash`, `pull_request_hash`,
//! `issue_comment_hash`, `user_hash`, ...) are [`Json`] text from lookups.

use crate::event::{PusherType, RefType};
use crate::json::{Json, Obj};
use crate::UserId;

/// `Pushes::CommitsHelper::COMMITS_SUMMARY_LIMIT`
/// (`packages/repositories/app/models/pushes/commits_helper.rb:9`).
pub const COMMITS_SUMMARY_LIMIT: usize = 20;
/// Commits loaded per push: the last 1000 of the rev-list (`commits_helper.rb:37`).
pub const COMMITS_LOADED: usize = 1000;

/// One entry of a push's `commits` (`attributes/push.rb:300-308`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushCommit {
    pub sha: String,
    pub author_email: String,
    pub author_name: String,
    pub message: String,
    pub distinct: bool,
    /// `#{api_url}/repos/#{name_with_owner}/commits/#{sha}`.
    pub url: String,
}

/// An issue or pull request action's extra keys (`Issues::ActionMetadata`,
/// `attributes/issues/action_metadata.rb:388-416`): `label`, `assignee`,
/// `requested_reviewer` or `requested_team`.
pub type Meta = Vec<(String, Json)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Payload {
    /// `attributes/push.rb:291-317`.
    Push {
        repository_id: u64,
        push_id: u64,
        size: u64,
        distinct_size: u64,
        /// The full ref, such as `refs/heads/main`.
        full_ref: String,
        head: String,
        before: String,
        commits: Vec<PushCommit>,
    },
    /// `attributes/create.rb:398-415`.
    Create {
        /// The short ref; `None` for a repository.
        short_ref: Option<String>,
        ref_type: RefType,
        master_branch: String,
        description: Option<String>,
        pusher_type: PusherType,
    },
    /// `attributes/delete.rb:350-352`.
    Delete { short_ref: Option<String>, ref_type: RefType, pusher_type: PusherType },
    /// `attributes/issues.rb:71-77`.
    Issues { action: String, issue: Json, meta: Meta },
    /// `attributes/issue_comment.rb:142-150`.
    IssueComment { issue: Json, comment: Json },
    /// `attributes/pull_request.rb:73-79`.
    PullRequest { action: String, number: u64, pull_request: Json, meta: Meta },
    /// `attributes/pull_request_review.rb:55-61`.
    PullRequestReview { review: Json, pull_request: Json },
    /// `attributes/watch.rb:232-246`.
    Watch { action: String },
    /// `attributes/fork.rb`: `forkee` is `repository_hash` merged with `public`.
    Fork { forkee: Json },
    /// `attributes/release.rb:48-57`: `release_hash` merged with the short
    /// description keys.
    Release { release: Json },
    /// `attributes/member.rb`.
    Member { member: Json, action: String },
    /// `attributes/public.rb`: only `repository`, which the API removes.
    Public,
    /// Types this crate does not build (commit comment, gollum, follow,
    /// sponsor, review comment), kept as their API JSON. `action` and
    /// `target` are what the filters read.
    Other { json: Json, action: Option<String>, target: Option<(UserId, String)> },
}

fn meta_into(mut o: Obj, meta: &Meta) -> Obj {
    for (k, v) in meta {
        o = o.raw(k, v.clone());
    }
    o
}

impl Payload {
    /// The API `payload` object.
    pub fn to_json(&self) -> Json {
        match self {
            Payload::Push { repository_id, push_id, size, distinct_size, full_ref, head, before, commits } => {
                let commits: Vec<Json> = commits
                    .iter()
                    .map(|c| {
                        Obj::new()
                            .set("sha", &c.sha)
                            .raw("author", Obj::new().set("email", &c.author_email).set("name", &c.author_name).build())
                            .set("message", &c.message)
                            .set("distinct", &c.distinct)
                            .set("url", &c.url)
                            .build()
                    })
                    .collect();
                Obj::new()
                    .set("repository_id", repository_id)
                    .set("push_id", push_id)
                    .set("size", size)
                    .set("distinct_size", distinct_size)
                    .set("ref", full_ref)
                    .set("head", head)
                    .set("before", before)
                    .set("commits", &commits)
                    .build()
            }
            Payload::Create { short_ref, ref_type, master_branch, description, pusher_type } => Obj::new()
                .set("ref", short_ref)
                .set("ref_type", ref_type.as_str())
                .set("master_branch", master_branch)
                .set("description", description)
                .set("pusher_type", pusher_type.as_str())
                .build(),
            Payload::Delete { short_ref, ref_type, pusher_type } => Obj::new()
                .set("ref", short_ref)
                .set("ref_type", ref_type.as_str())
                .set("pusher_type", pusher_type.as_str())
                .build(),
            Payload::Issues { action, issue, meta } => {
                meta_into(Obj::new().set("action", action).raw("issue", issue.clone()), meta).build()
            }
            Payload::IssueComment { issue, comment } => Obj::new()
                .set("action", "created")
                .raw("issue", issue.clone())
                .raw("comment", comment.clone())
                .build(),
            Payload::PullRequest { action, number, pull_request, meta } => meta_into(
                Obj::new().set("action", action).set("number", number).raw("pull_request", pull_request.clone()),
                meta,
            )
            .build(),
            Payload::PullRequestReview { review, pull_request } => Obj::new()
                .set("action", "created")
                .raw("review", review.clone())
                .raw("pull_request", pull_request.clone())
                .build(),
            Payload::Watch { action } => Obj::new().set("action", action).build(),
            Payload::Fork { forkee } => Obj::new().raw("forkee", forkee.clone()).build(),
            Payload::Release { release } => Obj::new().set("action", "published").raw("release", release.clone()).build(),
            Payload::Member { member, action } => Obj::new().raw("member", member.clone()).set("action", action).build(),
            Payload::Public => Obj::new().build(),
            Payload::Other { json, .. } => json.clone(),
        }
    }

    /// The payload's `action` (`EventPayload#action`), for the labeled and
    /// member filters.
    pub fn action(&self) -> Option<&str> {
        match self {
            Payload::Issues { action, .. }
            | Payload::PullRequest { action, .. }
            | Payload::Watch { action }
            | Payload::Member { action, .. } => Some(action),
            Payload::IssueComment { .. } | Payload::PullRequestReview { .. } => Some("created"),
            Payload::Release { .. } => Some("published"),
            Payload::Other { action, .. } => action.as_deref(),
            _ => None,
        }
    }

    /// `pull_request_url.present?` (`event_payload.rb:157-159,351-357`): the
    /// payload's `pull_request`, else the issue's `pull_request`, has a `url`.
    pub fn is_pull_request_comment(&self) -> bool {
        let url_in = |j: &Json, path: &[&str]| {
            let mut v: serde_json::Value = serde_json::from_str(j.as_str()).unwrap_or_default();
            for k in path {
                v = v.get(k).cloned().unwrap_or_default();
            }
            v.as_str().is_some_and(|s| !s.trim().is_empty())
        };
        match self {
            Payload::IssueComment { issue, .. } => url_in(issue, &["pull_request", "url"]),
            Payload::PullRequest { pull_request, .. } | Payload::PullRequestReview { pull_request, .. } => {
                url_in(pull_request, &["url"])
            }
            _ => false,
        }
    }

    /// `payload["target"]["id"]` and the target type, for follow and
    /// sponsor events.
    pub fn target(&self) -> Option<(UserId, &str)> {
        match self {
            Payload::Other { target: Some((id, kind)), .. } => Some((*id, kind)),
            _ => None,
        }
    }
}

/// `Issues::ActionMetadata::DISPATCHABLE_ACTIONS`
/// (`attributes/issues/action_metadata.rb:367`). Other actions create an
/// event with `skip_dispatching`, which is never fanned out to any timeline
/// (`dispatcher.rb:21-22,36-41`, `process_event_job.rb` queues
/// `UpdateEventFeedsJob` only when `perform_fanout?`).
pub const DISPATCHABLE_ACTIONS: [&str; 4] = ["opened", "closed", "reopened", "labeled"];

pub fn dispatchable_action(action: &str) -> bool {
    DISPATCHABLE_ACTIONS.contains(&action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_payload_order() {
        let p = Payload::Push {
            repository_id: 7,
            push_id: 9,
            size: 1,
            distinct_size: 1,
            full_ref: "refs/heads/main".into(),
            head: "b".into(),
            before: "a".into(),
            commits: vec![PushCommit {
                sha: "b".into(),
                author_email: "m@x".into(),
                author_name: "Mona".into(),
                message: "msg".into(),
                distinct: true,
                url: "https://api/repos/o/r/commits/b".into(),
            }],
        };
        assert_eq!(
            p.to_json().as_str(),
            r#"{"repository_id":7,"push_id":9,"size":1,"distinct_size":1,"ref":"refs/heads/main","head":"b","before":"a","commits":[{"sha":"b","author":{"email":"m@x","name":"Mona"},"message":"msg","distinct":true,"url":"https://api/repos/o/r/commits/b"}]}"#
        );
    }

    #[test]
    fn create_delete_issue_shapes() {
        let c = Payload::Create {
            short_ref: Some("main".into()),
            ref_type: RefType::Branch,
            master_branch: "main".into(),
            description: None,
            pusher_type: PusherType::User,
        };
        assert_eq!(
            c.to_json().as_str(),
            r#"{"ref":"main","ref_type":"branch","master_branch":"main","description":null,"pusher_type":"user"}"#
        );
        let d = Payload::Delete { short_ref: Some("v1".into()), ref_type: RefType::Tag, pusher_type: PusherType::DeployKey };
        assert_eq!(d.to_json().as_str(), r#"{"ref":"v1","ref_type":"tag","pusher_type":"deploy_key"}"#);
        let i = Payload::Issues {
            action: "labeled".into(),
            issue: Json::parse(r#"{"number":1}"#).unwrap(),
            meta: vec![("label".into(), Json::parse(r#"{"name":"bug"}"#).unwrap())],
        };
        assert_eq!(i.to_json().as_str(), r#"{"action":"labeled","issue":{"number":1},"label":{"name":"bug"}}"#);
        assert_eq!(Payload::Public.to_json().as_str(), "{}");
        assert!(dispatchable_action("reopened"));
        assert!(!dispatchable_action("edited"));
    }
}
