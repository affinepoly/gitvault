//! `gitvault-api-pulls`: pull requests, reviews, review requests, merges.
//!
//! - Numbers and backing issues come from the issue store ([`IssueBacked`]),
//!   so issues and pull requests share one sequence and a pull request is
//!   an issue of kind `PullRequest` (as in legacy).
//! - [`Pulls`] is the crate's in-memory store with the backing issue kept
//!   in step (kind, title, body, state). Review comments use it too.
//! - Merges build commits with [`Merger`] and move refs through
//!   `UpdateRefService` with `Full`, so API-configured protection applies.
//!   The review requirement a merge reports comes from
//!   [`PullsBackend::review_policy`], read from the protection stores.
//! - The credential layer is `access` (`Perm::PullRequests`).
//! - Writes record their outbox events in the same call ([`Pulls`],
//!   [`IssueBacked`]; see `super::outbox`): `issue.event` opened / edited /
//!   closed / reopened with `pull_request: true`, `issue.changed` for
//!   merges, reviews, review requests and other pull request fields.

use std::sync::{Arc, OnceLock};

use gitvault_api::platform::SystemClock;
use gitvault_api::repos::body::{repository_hash, HashOptions};
use gitvault_api::repos::ReposBackend;
use gitvault_issues::ids::{IssueId, IssueNumber, PullRequestId, UserId};
use gitvault_issues::{IssueKind, IssueState, IssueStore, NewIssue, ASSIGNEE_LIMIT};
use gitvault_api_protection::ruleset::{Enforcement, RulesetSource};
use gitvault_pulls::model::{Merged, PullRequest};
use gitvault_pulls::ports::{
    BackingIssue, DuplicateKey, IssueBacking, MergeCommits, MergeOutcome, MergeSpec, PullStore,
};
use gitvault_pulls::review_requests::{ReviewRequest, ReviewRequestId};
use gitvault_pulls::reviews::{Review, ReviewDismissed, ReviewId, ReviewPolicy};
use gitvault_api_pulls::memory::GitMergeCommits;
use gitvault_api_pulls::{
    AssociationSubject, People, Person, PersonKind, PullCounts, PullMeta, PullQueries, PullsBackend, ReviewPolicyLookup,
};
use gitvault_core::auth::Principal;
use gitvault_core::ports::RepoInfo;
use gitvault_timeline::association::Associable;
use gitvault_timeline::event::{EventPayload, EventType, Reviewer as TimelineReviewer};
use gitvault_timeline::ports::CommentStore as _;
use gitvault_core::error::{GitError, StorageError};
use gitvault_core::outbox::{IssueAction, IssueChange};
use gitvault_core::ids::RepoId;
use gitvault_core::protection::select;
use gitvault_core::rulesets::ruleset_matches;
use gitvault_git::merge::GitMerger;
use gitvault_git::FlatLocator;
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::AccountLookup;
use serde_json::value::RawValue;
use serde_json::Value;

use super::issue_writes::{issue_changed, issue_event};
use super::outbox::Outbox;
use super::recorder::Recorder;
use super::{association, is_spammy, now_or_never, repo_row};
use crate::stores::AnyIssues;
use crate::identity::Identities;
use crate::state::Full;

fn storage<E: std::fmt::Debug>(e: E) -> StorageError {
    StorageError::Other(format!("issue store: {e:?}"))
}

/// ActiveModel `full_message`: the humanized attribute and the message,
/// or the message alone for `base`.
fn full_message(attribute: &str, message: &str) -> String {
    if attribute == "base" {
        return message.to_owned();
    }
    let human = attribute.strip_suffix("_id").unwrap_or(attribute).replace('_', " ");
    let mut cs = human.chars();
    let human = cs.next().map(|c| c.to_uppercase().chain(cs).collect::<String>()).unwrap_or_default();
    format!("{human} {message}")
}

/// The issue store as the pull requests' [`IssueBacking`]. The backing
/// issue's creation records no event (the pull request's insert does);
/// the close of a merge records `issue.event` closed.
pub struct IssueBacked {
    pub issues: Arc<AnyIssues>,
    pub outbox: Arc<Outbox>,
    pub recorder: Recorder,
}

impl IssueBacking for IssueBacked {
    async fn allocate_number(&self, repo: RepoId) -> Result<IssueNumber, StorageError> {
        self.issues.allocate_number(repo).await.map_err(storage)
    }

    /// The row is an issue until [`Pulls::insert`] knows the pull request id.
    async fn create_backing_issue(&self, issue: &BackingIssue) -> Result<IssueId, StorageError> {
        let mut new = NewIssue::new(issue.repo, issue.author, issue.title.clone());
        new.body = issue.body.clone();
        new.number = Some(issue.number);
        let created = self.issues.create_issue(new, ASSIGNEE_LIMIT).await.map_err(storage)?;
        if created.number != issue.number {
            // The number was taken: never back two rows with one number.
            self.issues.delete_issue(created.id).await.map_err(storage)?;
            return Err(StorageError::Conflict { table: "issues" });
        }
        Ok(created.id)
    }

    async fn close_for_merge(&self, issue: IssueId, actor: UserId) -> Result<(), StorageError> {
        let mut row = self.issues.issue_by_id(issue).await.map_err(storage)?.ok_or(StorageError::Other("no such issue".into()))?;
        let was_open = row.state == IssueState::Open;
        let old = row.clone();
        row.close(actor, None).map_err(storage)?;
        self.issues.save_issue(&row).await.map_err(storage)?;
        self.recorder.issue_saved(&old, &row);
        if was_open {
            issue_event(&self.outbox, &row, IssueAction::Closed, Some(actor.0), None);
        }
        Ok(())
    }
}

/// The crate's in-memory pull request store, with the backing issue kept
/// in step and the outbox events of each write.
pub struct Pulls {
    pub inner: crate::stores::AnyPulls,
    issues: Arc<AnyIssues>,
    outbox: Arc<Outbox>,
    recorder: Recorder,
}

impl Pulls {
    /// The pull request store over the shared issue store.
    ///
    /// # Parameters:
    /// - `issues`: the shared issue store backing each pull request.
    /// - `outbox`: the application outbox.
    /// - `recorder`: records merges, review requests, edits and the issues
    ///   a merge closes.
    pub fn new(issues: Arc<AnyIssues>, outbox: Arc<Outbox>, recorder: Recorder) -> Self {
        Self { inner: crate::stores::AnyPulls::default(), issues, outbox, recorder }
    }

    async fn by_id(&self, id: PullRequestId) -> Option<PullRequest> {
        self.inner.by_id(id).await.ok().flatten()
    }

    /// The backing issue of a pull request.
    async fn backing(&self, pull: &PullRequest) -> Result<Option<gitvault_issues::Issue>, StorageError> {
        self.issues.issue_by_id(pull.issue_id).await.map_err(storage)
    }

    /// `issue.changed` for the pull request with this id.
    async fn changed(&self, id: PullRequestId, change: IssueChange) -> Result<(), StorageError> {
        let Some(pull) = self.by_id(id).await else { return Ok(()) };
        if let Some(issue) = self.backing(&pull).await? {
            issue_changed(&self.outbox, &issue, change);
        }
        Ok(())
    }

    /// Mirrors the pull request onto its backing issue.
    async fn sync_issue(&self, pull: &PullRequest) -> Result<(), StorageError> {
        let Some(mut issue) = self.issues.issue_by_id(pull.issue_id).await.map_err(storage)? else {
            return Ok(());
        };
        issue.kind = IssueKind::PullRequest(pull.id);
        issue.title = pull.title.clone();
        issue.body = pull.body.clone();
        match (pull.issue_open, issue.state) {
            (true, IssueState::Closed) => {
                issue.reopen().map_err(storage)?;
            }
            (false, IssueState::Open) => {
                issue.close(pull.author, None).map_err(storage)?;
            }
            _ => {}
        }
        self.issues.save_issue(&issue).await.map_err(storage)
    }
}

impl PullStore for Pulls {
    async fn open_duplicate_exists(&self, key: &DuplicateKey) -> Result<bool, StorageError> {
        self.inner.open_duplicate_exists(key).await
    }
    async fn insert(&self, pull: &PullRequest) -> Result<PullRequestId, StorageError> {
        let id = self.inner.insert(pull).await?;
        let mut stored = pull.clone();
        stored.id = id;
        self.sync_issue(&stored).await?;
        if let Some(issue) = self.backing(&stored).await? {
            issue_event(&self.outbox, &issue, IssueAction::Opened, Some(pull.author.0), None);
            if let Some(body) = &issue.body {
                self.recorder.mentions(&issue, body);
            }
        }
        Ok(id)
    }
    async fn get(&self, repo: RepoId, number: IssueNumber) -> Result<Option<PullRequest>, StorageError> {
        PullStore::get(&self.inner, repo, number).await
    }
    /// Records `merged` (with the merge commit) and closes the issues the
    /// pull request closes (`Recorder::close_referenced`).
    async fn mark_merged(&self, pull: PullRequestId, merged: &Merged) -> Result<(), StorageError> {
        self.inner.mark_merged(pull, merged).await?;
        if let Some(p) = self.by_id(pull).await {
            if let Some(issue) = self.backing(&p).await? {
                let sha = Some(merged.merge_commit_sha.as_str().to_owned());
                if !self.inner.records_merge_event() {
                    self.recorder.event(&issue, EventType::Merged, Some(merged.by), sha, EventPayload::None);
                }
                let base_repo = p.base.repo.unwrap_or(p.repo);
                let commits = Some((base_repo, merged.base_sha.clone(), p.head.sha.clone()));
                self.recorder.close_referenced(&issue, p.base.ref_short(), p.body.as_deref(), commits, merged.by).await;
            }
        }
        self.changed(pull, IssueChange::Merged).await
    }
    async fn reviews(&self, pull: PullRequestId) -> Result<Vec<Review>, StorageError> {
        self.inner.reviews(pull).await
    }
    /// Saves the review; a review saved out of pending gets its
    /// `submitted_at` (`PullRequestReview#set_submitted_at`, called by
    /// every submit path), so reviews a single inline comment creates as
    /// COMMENTED are dated too.
    async fn save_review(&self, review: &Review) -> Result<(), StorageError> {
        self.inner.save_review(review).await?;
        if review.state != gitvault_pulls::reviews::ReviewState::Pending
            && self.inner.review_submitted_at(review.id).await?.is_none()
        {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            self.inner.set_review_submitted_at(review.id, now).await?;
        }
        self.changed(review.pull, IssueChange::Reviews).await
    }
    async fn record_dismissal(&self, event: &ReviewDismissed) -> Result<(), StorageError> {
        self.inner.record_dismissal(event).await
    }
    async fn review_requests(&self, pull: PullRequestId) -> Result<Vec<ReviewRequest>, StorageError> {
        self.inner.review_requests(pull).await
    }
    /// Records `review_requested` for a new request and
    /// `review_request_removed` when a pending one is dismissed.
    async fn save_review_request(&self, request: &ReviewRequest) -> Result<(), StorageError> {
        let before = self.inner.review_requests(request.pull).await?.into_iter().find(|r| r.id == request.id);
        self.inner.save_review_request(request).await?;
        let event = match &before {
            None if !request.dismissed => Some(EventType::ReviewRequested),
            Some(b) if !b.dismissed && request.dismissed && request.is_pending() && !request.dismissed_via_assignment => {
                Some(EventType::ReviewRequestRemoved)
            }
            _ => None,
        };
        let reviewer = match request.reviewer {
            gitvault_pulls::review_requests::Reviewer::User(u) => Some(TimelineReviewer::User(u)),
            gitvault_pulls::review_requests::Reviewer::Team(t) => Some(TimelineReviewer::Team(t)),
            gitvault_pulls::review_requests::Reviewer::BusinessTeam(_) => None,
        };
        if let (Some(event), Some(reviewer), Some(p)) = (event, reviewer, self.by_id(request.pull).await) {
            if let Some(issue) = self.backing(&p).await? {
                self.recorder.event(&issue, event, None, None, EventPayload::ReviewRequest { reviewer });
            }
        }
        self.changed(request.pull, IssueChange::ReviewRequests).await
    }
}

impl PullQueries for Pulls {
    async fn list(&self, repo: RepoId) -> Result<Vec<PullRequest>, StorageError> {
        self.inner.list(repo).await
    }
    /// A merged pull request stays merged and closed whatever the snapshot
    /// says: a write from a read that started before the merge (a branch
    /// sync, a mergeability check) must not reopen it.
    async fn update(&self, pull: &PullRequest) -> Result<(), StorageError> {
        let before = self.by_id(pull.id).await;
        let kept = before.as_ref().filter(|b| b.merged.is_some()).map(|b| {
            let mut k = pull.clone();
            k.issue_open = false;
            k.merged = b.merged.clone();
            k.merge_commit_sha = b.merge_commit_sha.clone();
            k
        });
        let pull = kept.as_ref().unwrap_or(pull);
        let issue_before = match &before {
            Some(p) => self.backing(p).await?,
            None => None,
        };
        self.inner.update(pull).await?;
        self.sync_issue(pull).await?;
        let Some(issue) = self.backing(pull).await? else { return Ok(()) };
        if let Some(old) = &issue_before {
            self.recorder.issue_saved(old, &issue);
        }
        let old = issue_before.as_ref();
        let mut any = false;
        if old.is_some_and(|o| o.title != issue.title || o.body != issue.body) {
            issue_event(&self.outbox, &issue, IssueAction::Edited, None, old.and_then(|o| o.body.clone()));
            any = true;
        }
        match (old.map(|o| o.state), issue.state) {
            (Some(IssueState::Open), IssueState::Closed) => {
                issue_event(&self.outbox, &issue, IssueAction::Closed, issue.closed_by.map(|u| u.0), None);
                any = true;
            }
            (Some(IssueState::Closed), IssueState::Open) => {
                issue_event(&self.outbox, &issue, IssueAction::Reopened, None, None);
                any = true;
            }
            _ => {}
        }
        if !any && before.as_ref() != Some(pull) {
            issue_changed(&self.outbox, &issue, IssueChange::PullRequest);
        }
        Ok(())
    }
    async fn meta(&self, pull: PullRequestId) -> Result<PullMeta, StorageError> {
        self.inner.meta(pull).await
    }
    async fn set_meta(&self, pull: PullRequestId, meta: PullMeta) -> Result<(), StorageError> {
        let before = self.inner.meta(pull).await.ok();
        self.inner.set_meta(pull, meta).await?;
        if before != Some(meta) {
            self.changed(pull, IssueChange::PullRequest).await?;
        }
        Ok(())
    }
    async fn delete_review(&self, review: ReviewId) -> Result<bool, StorageError> {
        let pull = self.inner.review_pull(review).await?;
        let deleted = self.inner.delete_review(review).await?;
        if let (true, Some(p)) = (deleted, pull) {
            self.changed(p, IssueChange::Reviews).await?;
        }
        Ok(deleted)
    }
    async fn review_submitted_at(&self, review: ReviewId) -> Result<Option<u64>, StorageError> {
        self.inner.review_submitted_at(review).await
    }
    async fn set_review_submitted_at(&self, review: ReviewId, at: u64) -> Result<(), StorageError> {
        self.inner.set_review_submitted_at(review, at).await
    }
    async fn next_review_id(&self) -> Result<ReviewId, StorageError> {
        self.inner.next_review_id().await
    }
    async fn next_review_request_id(&self) -> Result<ReviewRequestId, StorageError> {
        self.inner.next_review_request_id().await
    }
}

/// Merge commits over `gitvault_git::merge::GitMerger`, with the git
/// adapter's locator (`Stores::new` sets it from `GitCli::locator`); until
/// it is set every merge fails (closed).
#[derive(Default)]
pub struct Merger(OnceLock<GitMergeCommits<FlatLocator>>);

impl Merger {
    /// The locator `Full`'s git adapter was built with.
    pub fn set_locator(&self, locator: FlatLocator) {
        let _ = self.0.set(GitMergeCommits(GitMerger::new(locator)));
    }
}

impl MergeCommits for Merger {
    async fn create(&self, spec: &MergeSpec) -> Result<MergeOutcome, GitError> {
        match self.0.get() {
            Some(m) => m.create(spec).await,
            None => Err(GitError::Other("merge commits are not configured".into())),
        }
    }
}

/// Accounts as the serializers and merge commits see them: the commit
/// identity is `git_author_name` / `git_author_email` ([`Identities`]).
pub struct Accounts(pub Identities);

impl Accounts {
    fn person(&self, a: gitvault_repos::model::Account) -> Person {
        let (name, email) = self.0.git_author(a.id).unwrap_or_else(|| (a.login.clone(), String::new()));
        Person {
            id: a.id,
            email,
            name,
            login: a.login,
            kind: match a.kind {
                AccountKind::Organization => PersonKind::Organization,
                _ => PersonKind::User,
            },
            site_admin: false,
        }
    }
}

impl People for Accounts {
    fn get(&self, id: u64) -> Option<Person> {
        self.0.core().accounts.by_id(id).map(|a| self.person(a))
    }
    fn by_login(&self, login: &str) -> Option<Person> {
        self.0.core().accounts.by_login(login).map(|a| self.person(a))
    }
}

impl PullsBackend for Full {
    type Pulls = Pulls;
    type Issues = IssueBacked;
    type Merger = Merger;
    type Clock = SystemClock;
    type People = Accounts;

    fn pulls(&self) -> &Pulls {
        &self.collab.pulls
    }
    fn issues(&self) -> &IssueBacked {
        &self.collab.issue_backing
    }
    fn merger(&self) -> &Merger {
        &self.collab.merger
    }
    fn clock(&self) -> &SystemClock {
        &self.core.clock
    }
    fn people(&self) -> &Accounts {
        &self.collab.accounts
    }
    fn web_base(&self) -> String {
        self.core.config.web_base.clone()
    }
    fn avatars_base(&self) -> String {
        self.core.config.avatars_base.clone()
    }
    fn repo_json(&self, repo: RepoId) -> Option<Box<RawValue>> {
        let r = repo_row(self, repo)?;
        let h = repository_hash(<Full as ReposBackend>::repos_config(self), &r, HashOptions::default());
        serde_json::value::to_raw_value(&h).ok()
    }
    fn review_policy(&self, repo: RepoId, base_ref: &str) -> ReviewPolicyLookup {
        review_policy(self, repo, base_ref)
    }

    /// New threads on the review in the review comment store
    /// (`gitvault_review_comments::service::NewComment::add_to_review`). Validated
    /// one by one; on the first invalid comment the ones already added
    /// are removed and its messages returned.
    async fn add_review_comments<'a>(
        &'a self,
        viewer: &'a Principal,
        pull: &'a PullRequest,
        review: &'a Review,
        comments: &'a [Value],
    ) -> Result<usize, Vec<String>> {
        use gitvault_review_comments::ports::CommentStore as _;
        use gitvault_review_comments::service::{Actor, NewComment, Target};
        use gitvault_review_comments::ReviewCommentError;
        let store = &self.collab.review_comments;
        let user = viewer.actor_id().ok_or_else(|| vec!["Must be signed in".to_owned()])?;
        let can_push = gitvault_api::shared::request::allowed(self, viewer, gitvault_core::auth::Action::WriteRef, pull.repo);
        let locked = now_or_never(self.collab.issues.issue_by_id(pull.issue_id))
            .and_then(Result::ok)
            .flatten()
            .is_some_and(|i| i.locked);
        let mut added = Vec::new();
        for data in comments {
            let body = data.get("body").and_then(Value::as_str).unwrap_or_default().to_owned();
            let n = NewComment {
                actor: Actor { user: UserId(user), can_push, blocked: false },
                body,
                commit_id: None,
                target: Target::New(gitvault_api_review_comments::placement_request(data)),
                conversation_locked: locked,
                now: Full::now(self),
            };
            match n.add_to_review(store, self, pull, review).await {
                Ok((_, c)) => added.push(c.id),
                Err(e) => {
                    for id in added {
                        let _ = store.delete_comment(id).await;
                    }
                    return Err(match e {
                        ReviewCommentError::Invalid(list) => list.into_iter().map(|i| full_message(i.attribute, &i.message)).collect(),
                        ReviewCommentError::CommitNotInPull => vec!["commit_id is not part of the pull request".to_owned()],
                        other => vec![format!("{other:?}")],
                    });
                }
            }
        }
        Ok(added.len())
    }

    async fn submit_review_comments<'a>(&'a self, pull: &'a PullRequest, review: &'a Review) {
        let _ = gitvault_review_comments::model::Comment::submit_pending(&self.collab.review_comments, pull, review, Full::now(self)).await;
    }

    /// Issue comments (spammy authors' hidden except from themselves,
    /// `filter_spam_for(current_user)`), review comments (`pull.review_comments`,
    /// pending ones included) and the backing issue's `updated_at`.
    fn pull_counts(&self, pull: &PullRequest, viewer: &Principal) -> PullCounts {
        let issue = now_or_never(self.collab.issues.issue_by_id(pull.issue_id)).and_then(Result::ok).flatten();
        let viewer = viewer.actor_id();
        let comments = now_or_never(self.collab.timeline.comments.list_for_issue(pull.issue_id))
            .and_then(Result::ok)
            .unwrap_or_default()
            .iter()
            .filter(|c| !c.user_id.is_some_and(|u| is_spammy(self, u.0) && viewer != Some(u.0)))
            .count() as u64;
        let review_comments = now_or_never(gitvault_review_comments::ports::CommentStore::pull_comments(
            &self.collab.review_comments,
            pull.id,
        ))
        .and_then(Result::ok)
        .map_or(0, |v| v.len() as u64);
        PullCounts { comments, review_comments, issue_updated_at: issue.map(|i| i.updated_at.max(0) as u64) }
    }

    fn author_association(&self, repo: &RepoInfo, author: u64, on: AssociationSubject, viewer: &Principal) -> &'static str {
        let on = match on {
            AssociationSubject::PullRequest => Associable::PullRequest,
            AssociationSubject::Review => Associable::Comment,
        };
        association::badge(self, on, repo.id, Some(author), viewer.actor_id())
    }
}

/// The review requirement of `base_ref` (a short branch name) from the
/// protection stores: the classic protection that governs the branch
/// (`gitvault_core::protection::select`) and every active ruleset whose
/// `pull_request` rule applies, most restrictive. A ruleset whose rule
/// parameters cannot be read, or a repository that cannot be read, is
/// `Unknown` (fails closed).
pub fn review_policy(full: &Full, repo: RepoId, base_ref: &str) -> ReviewPolicyLookup {
    let qualified = format!("refs/heads/{base_ref}");
    let mut policies = Vec::new();

    let Ok(records) = full.protection.protections.records_now(repo) else { return ReviewPolicyLookup::Unknown };
    let cores: Vec<_> = records.iter().map(|r| r.to_core()).collect();
    if let Some(p) = select(&cores, &qualified) {
        let rec = records.iter().find(|r| r.id == p.id).expect("selected from these records");
        if rec.pull_request_reviews_level.enabled() {
            policies.push(ReviewPolicy {
                required_approving_review_count: rec.required_approving_review_count as usize,
                require_code_owner_review: rec.require_code_owner_review,
                dismiss_stale_reviews_on_push: rec.dismiss_stale_reviews_on_push,
                require_last_push_approval: rec.require_last_push_approval,
                required_review_thread_resolution: rec.review_thread_resolution_level.enabled(),
            });
        }
    }

    let row = repo_row(full, repo);
    let org = row.as_ref().and_then(|r| (r.owner_kind == AccountKind::Organization).then_some(r.owner_id));
    let Ok(rulesets) = full.protection.rulesets.inner.candidates_now(repo, org) else {
        return ReviewPolicyLookup::Unknown;
    };
    if !rulesets.is_empty() {
        let Some(row) = row else { return ReviewPolicyLookup::Unknown };
        let roles = full.protection.roles.names_now();
        for rec in rulesets {
            let applies = match rec.source {
                RulesetSource::Repository(r) => r == repo,
                RulesetSource::Organization(o) => Some(o) == org && rec.applies_to_repo(repo, &row.name),
            };
            // Only active rulesets block a merge (`evaluate` reports).
            if !applies || rec.enforcement != Enforcement::Active {
                continue;
            }
            if !ruleset_matches(&rec.to_core(&roles), &qualified, Some(&row.default_branch)) {
                continue;
            }
            for rule in rec.rules.iter().filter(|r| r.rule_type == "pull_request") {
                match ruleset_policy(&rule.parameters.to_value()) {
                    Some(p) => policies.push(p),
                    None => return ReviewPolicyLookup::Unknown,
                }
            }
        }
    }

    if policies.is_empty() {
        ReviewPolicyLookup::NotRequired
    } else {
        ReviewPolicyLookup::Required(ReviewPolicy::most_restrictive(&policies))
    }
}

/// A ruleset `pull_request` rule's parameters, `None` when any is missing
/// or of the wrong type.
fn ruleset_policy(params: &Value) -> Option<ReviewPolicy> {
    let flag = |k: &str| params.get(k).and_then(Value::as_bool);
    Some(ReviewPolicy {
        required_approving_review_count: params.get("required_approving_review_count")?.as_u64()? as usize,
        require_code_owner_review: flag("require_code_owner_review")?,
        dismiss_stale_reviews_on_push: flag("dismiss_stale_reviews_on_push")?,
        require_last_push_approval: flag("require_last_push_approval")?,
        required_review_thread_resolution: flag("required_review_thread_resolution")?,
    })
}
