//! `gitvault-api-timeline`: issue comments, reactions, issue events and the
//! issue timeline, over the shared issue store.
//!
//! The crate's default [`TimelineBackend::permits`] refuses writes to every
//! credential, classic tokens included, because core has no issue action
//! to narrow by. Here the credential layer is `access` (`Perm::Issues`),
//! which runs before every route, so `permits` keeps the user layer only:
//! reads need repository read access, writes a signed-in reader (legacy
//! `create_issue_comment` and friends). Installations and app user tokens
//! are refused writes (their grants cannot be read).
//!
//! Comment and reaction writes record their outbox events in the same call
//! ([`OutboxComments`], [`OutboxReactions`]; see `super::outbox`):
//! `comment.created`, and `issue.changed` for comment edits, deletions and
//! issue reactions (the search index counts comments and reactions and
//! reads mentions from comment bodies).

use std::sync::Arc;

use gitvault_api::shared::request::allowed;
use gitvault_issues::IssueStore;

use crate::stores::{AnyComments, AnyEvents, AnyIssues, AnyReactions};
use gitvault_timeline::comment::{CommentEdit, IssueComment, Minimized, NewComment};
use gitvault_timeline::error::TimelineError;
use gitvault_timeline::ids::{CommentId, IssueId, Timestamp, UserId};
use gitvault_timeline::ports::{CommentStore, ReactionStore};
use gitvault_timeline::reaction::{Emotion, ReactStatus, Reaction, ReactionSubject};
use gitvault_api::shared::time::xmlschema;
use gitvault_api_timeline::{CommentDeletion, ExtraItem, IssueAccess, RepoSettings, TimelineBackend, UserKind, UserView};
use gitvault_issues::IssueKind;
use gitvault_timeline::record::CrossReferenceStore;
use serde_json::{json, Value};

use crate::mount::people::simple_user_json;
use gitvault_core::outbox::{IssueChange, OutboxPayload};
use gitvault_authz::RepoRole;
use gitvault_core::auth::{Action, CredentialKind, Principal};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::AccountLookup;

use gitvault_timeline::association::AssociationFacts;

use super::issue_writes::issue_changed;
use super::outbox::Outbox;
use super::recorder::Recorder;
use super::{association, is_spammy, now_or_never, repo_row, user_role};
use crate::state::Full;

/// The timeline stores (the issues are the shared issue store).
pub struct Stores {
    pub comments: OutboxComments,
    pub reactions: OutboxReactions,
    /// Shared with the recorder, which appends them.
    pub events: Arc<AnyEvents>,
}

impl Stores {
    /// The timeline stores over the shared issue store.
    ///
    /// # Parameters:
    /// - `issues`: the shared issue store.
    /// - `outbox`: the application outbox comment writes record into.
    /// - `recorder`: records cross references from comment bodies; its
    ///   event store is the one the timeline reads.
    /// - `comments`: the comment store (in memory or MySQL).
    /// - `reactions`: the reaction store (in memory or MySQL).
    pub fn new(
        issues: &Arc<AnyIssues>,
        outbox: &Arc<Outbox>,
        recorder: &Recorder,
        comments: AnyComments,
        reactions: AnyReactions,
    ) -> Self {
        let writer = Writer { issues: issues.clone(), outbox: outbox.clone(), recorder: recorder.clone() };
        Stores {
            comments: OutboxComments { inner: comments, writer: writer.clone() },
            reactions: OutboxReactions { inner: reactions, writer },
            events: recorder.events.clone(),
        }
    }
}

/// What the wrappers need to record an event for an issue.
#[derive(Clone)]
struct Writer {
    issues: Arc<AnyIssues>,
    outbox: Arc<Outbox>,
    recorder: Recorder,
}

impl Writer {
    fn issue(&self, id: IssueId) -> Option<gitvault_issues::Issue> {
        now_or_never(self.issues.issue_by_id(id)).and_then(Result::ok).flatten()
    }

    /// `issue.changed` for the issue.
    fn changed(&self, id: IssueId, change: IssueChange) {
        if let Some(issue) = self.issue(id) {
            issue_changed(&self.outbox, &issue, change);
        }
    }
}

/// The comment store, recording `comment.created` and `issue.changed`
/// (comments) with each write.
pub struct OutboxComments {
    pub inner: AnyComments,
    writer: Writer,
}

impl CommentStore for OutboxComments {
    async fn insert<'a>(&'a self, c: &'a NewComment) -> Result<IssueComment, TimelineError> {
        let row = self.inner.insert(c).await?;
        if let Some(issue) = self.writer.issue(row.issue_id) {
            let payload = OutboxPayload::CommentCreated {
                comment_id: row.id.0,
                issue_id: issue.id.0,
                pull_request: issue.is_pull_request(),
                body: row.body.clone(),
            };
            self.writer.outbox.emit(issue.repo, Some(c.user_id.0), payload);
            self.writer.recorder.mentions(&issue, &row.body);
        }
        Ok(row)
    }
    async fn get(&self, id: CommentId) -> Result<IssueComment, TimelineError> {
        self.inner.get(id).await
    }
    async fn list_for_issue(&self, issue: IssueId) -> Result<Vec<IssueComment>, TimelineError> {
        self.inner.list_for_issue(issue).await
    }
    async fn update_body<'a>(
        &'a self,
        id: CommentId,
        body: &'a str,
        editor: Option<UserId>,
        now: Timestamp,
    ) -> Result<IssueComment, TimelineError> {
        let row = self.inner.update_body(id, body, editor, now).await?;
        self.writer.changed(row.issue_id, IssueChange::Comments);
        if let Some(issue) = self.writer.issue(row.issue_id) {
            self.writer.recorder.mentions(&issue, &row.body);
        }
        Ok(row)
    }
    async fn edits(&self, id: CommentId) -> Result<Vec<CommentEdit>, TimelineError> {
        self.inner.edits(id).await
    }
    async fn set_minimized(&self, id: CommentId, m: Minimized) -> Result<(), TimelineError> {
        self.inner.set_minimized(id, m).await?;
        if let Ok(row) = self.inner.get(id).await {
            self.writer.changed(row.issue_id, IssueChange::Comments);
        }
        Ok(())
    }
}

impl CommentDeletion for OutboxComments {
    async fn delete(&self, id: CommentId) -> Result<(), TimelineError> {
        let issue = self.inner.get(id).await.ok().map(|c| c.issue_id);
        self.inner.delete(id).await?;
        if let Some(issue) = issue {
            self.writer.changed(issue, IssueChange::Comments);
        }
        Ok(())
    }
}

/// The reaction store, recording `issue.changed` (reactions) for reactions
/// on an issue. Reactions on comments are not recorded (the index keeps
/// them only per comment).
pub struct OutboxReactions {
    pub inner: AnyReactions,
    writer: Writer,
}

impl OutboxReactions {
    fn changed(&self, subject: ReactionSubject) {
        if let ReactionSubject::Issue(id) = subject {
            self.writer.changed(id, IssueChange::Reactions);
        }
    }
}

impl ReactionStore for OutboxReactions {
    async fn react(&self, subject: ReactionSubject, user: UserId, emotion: Emotion, now: Timestamp) -> Result<(Reaction, ReactStatus), TimelineError> {
        let out = self.inner.react(subject, user, emotion, now).await?;
        self.changed(subject);
        Ok(out)
    }
    async fn unreact(&self, subject: ReactionSubject, user: UserId, emotion: Emotion) -> Result<ReactStatus, TimelineError> {
        let out = self.inner.unreact(subject, user, emotion).await?;
        self.changed(subject);
        Ok(out)
    }
    async fn list(&self, subject: ReactionSubject) -> Result<Vec<Reaction>, TimelineError> {
        self.inner.list(subject).await
    }
}

impl TimelineBackend for Full {
    type Api = Full;
    type Issues = AnyIssues;
    type Comments = OutboxComments;
    type Reactions = OutboxReactions;
    type Events = AnyEvents;

    fn api(&self) -> &Full {
        self
    }
    fn issues(&self) -> &AnyIssues {
        &self.collab.issues
    }
    fn comments(&self) -> &OutboxComments {
        &self.collab.timeline.comments
    }
    fn reactions(&self) -> &OutboxReactions {
        &self.collab.timeline.reactions
    }
    fn events(&self) -> &AnyEvents {
        &self.collab.timeline.events
    }
    fn now(&self) -> Timestamp {
        let micros = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_micros() as i64);
        Timestamp(micros)
    }

    fn repo_settings(&self, repo: RepoId) -> RepoSettings {
        match repo_row(self, repo) {
            Some(r) => RepoSettings {
                public: allowed(self, &Principal::Anonymous, Action::ReadRefs, repo),
                has_issues: r.has_issues,
                has_pull_requests: true,
                owner_id: r.owner_id,
            },
            None => RepoSettings::default(),
        }
    }

    fn user(&self, id: UserId) -> Option<UserView> {
        let a = self.core.accounts.by_id(id.0)?;
        let kind = match a.kind {
            AccountKind::Organization => UserKind::Organization,
            _ => UserKind::User,
        };
        Some(UserView { id: a.id, login: a.login, kind })
    }

    fn role(&self, user: UserId, repo: RepoId) -> Option<RepoRole> {
        user_role(self, user.0, repo)
    }

    fn is_spammy(&self, user: UserId) -> bool {
        is_spammy(self, user.0)
    }

    fn association_facts(&self, repo: &RepoInfo, author: Option<UserId>, viewer: Option<UserId>) -> AssociationFacts {
        association::facts(self, repo.id, author.map(|u| u.0), viewer.map(|u| u.0))
    }

    fn avatars_base(&self) -> String {
        self.core.config.avatars_base.clone()
    }

    /// `issue_hash` for repository events (no `repository`).
    fn issue_json(&self, _repo: &RepoInfo, issue: &gitvault_issues::Issue) -> Value {
        now_or_never(gitvault_api_issues::issue_search_json(self, &Principal::Anonymous, issue))
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Value::Null)
    }

    /// Cross references to the issue whose source the viewer can read, and
    /// for a pull request its commits, submitted reviews and review threads.
    async fn extra_timeline_items<'a>(
        &'a self,
        repo: &'a RepoInfo,
        issue: &'a gitvault_issues::Issue,
        viewer: &'a Principal,
    ) -> Vec<ExtraItem> {
        let mut out = Vec::new();
        let xrefs = self.collab.recorder.xrefs.list_for_target(issue.id).await.unwrap_or_default();
        for x in xrefs {
            if !allowed(self, viewer, Action::ReadRefs, x.source_repo) {
                continue;
            }
            let Some(source) = now_or_never(self.collab.issues.issue_by_id(x.source)).and_then(Result::ok).flatten() else {
                continue;
            };
            let Some(source_json) = gitvault_api_issues::IssueJson::with_repository(self, viewer, &source).await else {
                continue;
            };
            let actor = x.actor.map_or(Value::Null, |u| simple_user_json(self, u.0));
            let json = json!({
                "actor": actor,
                "created_at": xmlschema(x.created_at.0 / 1_000_000),
                "updated_at": xmlschema(x.updated_at.0 / 1_000_000),
                "source": {"type": "issue", "issue": source_json},
                "event": "cross-referenced",
            });
            out.push(ExtraItem { at: x.created_at, priority: 2, id: x.id.0, type_name: "CrossReferencedEvent", json });
        }
        let IssueKind::PullRequest(pid) = issue.kind else { return out };
        let Some(pull) = self.collab.pulls.inner.all().into_iter().find(|p| p.id == pid) else { return out };
        let secs = |t: i64| Timestamp(t.saturating_mul(1_000_000));
        for c in gitvault_api_pulls::timeline::TimelineItem::commits(self, repo, &pull).await {
            out.push(ExtraItem { at: secs(c.at), priority: 3, id: c.id, type_name: "PullRequestCommit", json: c.json });
        }
        for r in gitvault_api_pulls::timeline::TimelineItem::reviews(self, viewer, repo, &pull).await {
            out.push(ExtraItem { at: secs(r.at), priority: 4, id: r.id, type_name: "PullRequestReview", json: r.json });
        }
        for (at, id, json) in gitvault_api_review_comments::ThreadTimeline::for_pull(self, repo, viewer, &pull).await {
            out.push(ExtraItem { at: secs(at), priority: 5, id, type_name: "PullRequestReviewThread", json });
        }
        out
    }

    fn permits(&self, p: &Principal, access: IssueAccess, repo: &RepoInfo, _pull_request: bool) -> bool {
        let readable = allowed(self, p, Action::ReadRefs, repo.id);
        match access {
            IssueAccess::Read => readable,
            IssueAccess::Write => {
                readable
                    && matches!(p, Principal::Actor { .. })
                    && !p.grant().is_some_and(|g| g.kind() == CredentialKind::App)
            }
        }
    }
}
