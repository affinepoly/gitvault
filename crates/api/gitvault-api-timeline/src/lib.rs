//! Issue comments, reactions, issue events and the issue timeline, ported
//! from `app/api/issue_comments.rb`, `app/api/reactions.rb`,
//! `app/api/issue_events.rb` and `app/api/issue_timeline.rb`. JSON shapes
//! follow `app/api/serializer/issues_dependency.rb`,
//! `reactions_dependency.rb` and `user_dependency.rb`.
//!
//! [`TimelineBackend`] supplies the domain ports (`gitvault-timeline`,
//! `gitvault-issues`) and the shared `gitvault_api::Backend` used for the
//! request steps (principal, repository lookup, access). Mount with
//! `.merge(gitvault_api_timeline::routes::<B>().with_state(backend))`.
//! [`memory::MemTimeline`] is the in-memory backend used by the tests.

mod comments;
mod events;
mod json;
pub mod memory;
mod reactions;
mod request;
mod timeline;

use std::future::Future;
use std::sync::Arc;

use axum::routing::{delete, get};
use axum::Router;

use gitvault_api::shared::request::allowed;
use gitvault_authz::RepoRole;
use gitvault_core::auth::{Action, Principal};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_issues::ids::TeamId;
use gitvault_issues::{Issue, IssueStore};
use gitvault_timeline::association::AssociationFacts;
use gitvault_timeline::error::TimelineError;
use gitvault_timeline::ids::{CommentId, Timestamp, UserId};
use gitvault_timeline::ports::{CommentStore, EventStore, ReactionStore};

/// Comment deletion. `gitvault_timeline::ports::CommentStore` has no delete
/// yet; this port stands in until it does (`Issues::Comments.delete`,
/// issue_comments.rb:453).
pub trait CommentDeletion {
    /// Removes the comment and its reactions and edit history.
    fn delete(&self, id: CommentId) -> impl Future<Output = Result<(), TimelineError>> + Send + '_;
}

/// The kind of account behind a user id (`user.user_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserKind {
    User,
    Bot,
    Organization,
}

/// What `simple_user_hash` needs about an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserView {
    pub id: u64,
    pub login: String,
    pub kind: UserKind,
}

/// Repository facts the endpoints read that `RepoInfo` does not carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepoSettings {
    /// `repo.public?`: anonymous writes are challenged (401) instead of 404.
    pub public: bool,
    /// `repo.has_issues?`
    pub has_issues: bool,
    /// `repo.has_pull_requests?`
    pub has_pull_requests: bool,
    /// The owner id (`repository.owner_id`), for `OWNER` association.
    pub owner_id: u64,
}

impl Default for RepoSettings {
    fn default() -> Self {
        Self { public: false, has_issues: true, has_pull_requests: true, owner_id: 0 }
    }
}

/// A rendered timeline item another domain owns.
///
/// # Note
/// Cross references (`cross-referenced`), and for pull requests their
/// commits (`committed`), reviews (`reviewed`) and review threads
/// (`line-commented`) (issues_dependency.rb:254-261).
#[derive(Clone, Debug, PartialEq)]
pub struct ExtraItem {
    /// Sort time (the placeholder's `sort_datetimes.first`).
    pub at: Timestamp,
    /// Tie-breaker after the time (`sort_priority`).
    pub priority: i64,
    /// Tie-breaker after the priority: a stable id within the item's kind.
    pub id: u64,
    /// The GraphQL item type, as `exclude` filters it: `CrossReferencedEvent`,
    /// `PullRequestCommit`, `PullRequestReview`, `PullRequestReviewThread`.
    pub type_name: &'static str,
    /// The body, `event` included.
    pub json: serde_json::Value,
}

/// What a caller may do with the issues (or pull requests) of a repository.
/// `gitvault_core::auth::Action` has no issue actions yet, so the default
/// [`TimelineBackend::permits`] maps these onto repository read access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueAccess {
    /// `:list_issue_comments`, `:show_issue`, `:list_issue_events_for_issue`, ...
    Read,
    /// `:create_issue_comment`, `:create_issue_related_reaction`,
    /// `:update_issue_comment`, `:delete_issue_comment`, `:delete_reaction`.
    Write,
}

/// Everything the timeline endpoints need.
pub trait TimelineBackend: Send + Sync + 'static {
    /// The shared API backend: authentication, authorization, repositories.
    type Api: gitvault_api::Backend;
    type Issues: IssueStore + Send + Sync;
    type Comments: CommentStore + CommentDeletion + Send + Sync;
    type Reactions: ReactionStore + Send + Sync;
    type Events: EventStore + Send + Sync;

    fn api(&self) -> &Self::Api;
    fn issues(&self) -> &Self::Issues;
    fn comments(&self) -> &Self::Comments;
    fn reactions(&self) -> &Self::Reactions;
    fn events(&self) -> &Self::Events;

    /// The current time.
    fn now(&self) -> Timestamp;

    fn repo_settings(&self, repo: RepoId) -> RepoSettings;

    /// The account behind a user id; `None` for a deleted account.
    fn user(&self, id: UserId) -> Option<UserView>;

    /// `User.ghost`, shown for deleted authors (`comment.safe_user`).
    fn ghost(&self) -> UserView {
        UserView { id: 10137, login: "ghost".into(), kind: UserKind::User }
    }

    /// The caller's explicit role on the repository.
    fn role(&self, _user: UserId, _repo: RepoId) -> Option<RepoRole> {
        None
    }

    /// The facts `author_association` is computed from for a comment by
    /// `author` (None: deleted) seen by `viewer`. The default knows the
    /// owner id, roles (admin, any role as a member) and bots; a backend
    /// with organization membership and contributions should override it.
    fn association_facts(&self, repo: &RepoInfo, author: Option<UserId>, viewer: Option<UserId>) -> AssociationFacts {
        let settings = self.repo_settings(repo.id);
        let user = author.and_then(|u| self.user(u));
        let role = author.and_then(|u| self.role(u, repo.id));
        let viewer_role = viewer.and_then(|v| self.role(v, repo.id));
        AssociationFacts {
            author_present: user.is_some(),
            author_is_bot: user.as_ref().is_some_and(|u| u.kind == UserKind::Bot),
            author_is_repo_owner: author.is_some_and(|u| u.0 == settings.owner_id),
            author_is_repo_admin: role == Some(RepoRole::Admin),
            author_is_repo_member: role.is_some(),
            viewer_present: viewer.is_some(),
            viewer_is_repo_owner: viewer.is_some_and(|v| v.0 == settings.owner_id),
            viewer_is_repo_member: viewer_role.is_some(),
            ..AssociationFacts::default()
        }
    }

    /// `hide_from_user?`: content by spammy users is hidden from everyone
    /// but its author.
    fn is_spammy(&self, _user: UserId) -> bool {
        false
    }

    /// `team_hash` for a requested team. Teams are not modelled here.
    fn team_json(&self, _team: TeamId) -> serde_json::Value {
        serde_json::Value::Null
    }

    /// `issue_hash` for the `issue` key of repository and single event
    /// responses (issue_events.rb:106, :140). Owned by the issues endpoints.
    fn issue_json(&self, _repo: &RepoInfo, _issue: &Issue) -> serde_json::Value {
        serde_json::Value::Null
    }

    /// The items of an issue's timeline other domains own.
    ///
    /// # Parameters:
    /// - `repo`: the issue's repository.
    /// - `issue`: the issue.
    /// - `viewer`: who reads the timeline; only what they may see.
    ///
    /// # Returns
    /// The items, any order (see [`ExtraItem`]). Default: none.
    fn extra_timeline_items<'a>(
        &'a self,
        _repo: &'a RepoInfo,
        _issue: &'a Issue,
        _viewer: &'a Principal,
    ) -> impl Future<Output = Vec<ExtraItem>> + Send + 'a {
        std::future::ready(Vec::new())
    }

    /// Avatar host, such as `https://avatars.gitvault.com`.
    fn avatars_base(&self) -> String {
        let api = &gitvault_api::Backend::config(self.api()).api_base;
        match api.split_once("://") {
            Some((scheme, rest)) => format!("{scheme}://avatars.{}", rest.strip_prefix("api.").unwrap_or(rest)),
            None => api.clone(),
        }
    }

    /// Whether `p` may read or write the issues (`pull_request = false`) or
    /// pull requests of `repo`.
    ///
    /// Default: reads need repository read access; writes need a signed-in
    /// caller who can read the repository. A caller carrying a credential
    /// grant (token, installation) is refused writes until the core
    /// `Action` set has issue permissions to narrow by (fails closed).
    fn permits(&self, p: &Principal, access: IssueAccess, repo: &RepoInfo, _pull_request: bool) -> bool {
        let readable = allowed(self.api(), p, Action::ReadRefs, repo.id);
        match access {
            IssueAccess::Read => readable,
            IssueAccess::Write => readable && p.actor_id().is_some() && p.grant().is_none(),
        }
    }
}

/// Issue comment bodies for other crates (`issue_comment_hash`).
pub struct CommentJson;

impl CommentJson {
    /// `issue_comment_hash(comment)` as an anonymous reader sees it, as
    /// activity events carry it (`attributes/issue_comment.rb`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `repo`: the issue's repository.
    /// - `issue`: the issue the comment is on.
    /// - `comment`: the comment.
    ///
    /// # Note
    /// Visibility is the caller's to check.
    ///
    /// # Returns
    /// The body as JSON text in legacy field order, or `None` when the
    /// reaction counts cannot be read.
    pub async fn rest<B: TimelineBackend>(
        b: &B,
        repo: &RepoInfo,
        issue: &Issue,
        comment: &gitvault_timeline::comment::IssueComment,
    ) -> Option<String> {
        use gitvault_timeline::reaction::ReactionSubject;
        let counts =
            gitvault_timeline::service::reaction_counts(b.reactions(), ReactionSubject::IssueComment(comment.id), true)
                .await
                .ok()?;
        let facts = json::CommentFacts { counts, viewer: None };
        serde_json::to_string(&json::comment_hash(b, repo, issue, comment, &facts, json::CommentShape::Rest)).ok()
    }
}

/// The routes, without state. Legacy operation ids in comments.
pub fn routes<B: TimelineBackend>() -> Router<Arc<B>> {
    Router::new()
        // issues/list-comments-for-repo
        .route("/repositories/{id}/issues/comments", get(comments::list_for_repo::<B>))
        // issues/get-comment, issues/update-comment (PATCH, POST), issues/delete-comment
        .route(
            "/repositories/{id}/issues/comments/{comment_id}",
            get(comments::get_one::<B>)
                .patch(comments::update::<B>)
                .post(comments::update::<B>)
                .delete(comments::delete::<B>),
        )
        // issues/list-comments, issues/create-comment
        .route(
            "/repositories/{id}/issues/{issue_number}/comments",
            get(comments::list_for_issue::<B>).post(comments::create::<B>),
        )
        // reactions/list-for-issue-comment, reactions/create-for-issue-comment
        .route(
            "/repositories/{id}/issues/comments/{comment_id}/reactions",
            get(reactions::list_for_comment::<B>).post(reactions::create_for_comment::<B>),
        )
        // reactions/delete-for-issue-comment
        .route(
            "/repositories/{id}/issues/comments/{comment_id}/reactions/{reaction_id}",
            delete(reactions::delete_for_comment::<B>),
        )
        // reactions/list-for-issue, reactions/create-for-issue
        .route(
            "/repositories/{id}/issues/{issue_number}/reactions",
            get(reactions::list_for_issue::<B>).post(reactions::create_for_issue::<B>),
        )
        // reactions/delete-for-issue
        .route(
            "/repositories/{id}/issues/{issue_number}/reactions/{reaction_id}",
            delete(reactions::delete_for_issue::<B>),
        )
        // issues/list-events-for-repo
        .route("/repositories/{id}/issues/events", get(events::list_for_repo::<B>))
        // issues/get-event
        .route("/repositories/{id}/issues/events/{event_id}", get(events::get_one::<B>))
        // issues/list-events
        .route("/repositories/{id}/issues/{issue_number}/events", get(events::list_for_issue::<B>))
        // issues/list-events-for-timeline
        .route("/repositories/{id}/issues/{issue_number}/timeline", get(timeline::list::<B>))
}
