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

use std::sync::{Arc, OnceLock};

use gitvault_api::platform::SystemClock;
use gitvault_api::repos::body::{repository_hash, HashOptions};
use gitvault_api::repos::ReposBackend;
use gitvault_issues::ids::{IssueId, IssueNumber, PullRequestId, UserId};
use gitvault_issues::{IssueKind, IssueState, IssueStore, MemIssueStore, NewIssue, ASSIGNEE_LIMIT};
use gitvault_api_protection::ruleset::{Enforcement, RulesetSource};
use gitvault_pulls::model::{Merged, PullRequest};
use gitvault_pulls::ports::{
    BackingIssue, DuplicateKey, IssueBacking, MergeCommits, MergeOutcome, MergeSpec, PullStore,
};
use gitvault_pulls::review_requests::{ReviewRequest, ReviewRequestId};
use gitvault_pulls::reviews::{Review, ReviewDismissed, ReviewId, ReviewPolicy};
use gitvault_api_pulls::memory::{GitMergeCommits, MemPulls};
use gitvault_api_pulls::{
    AssociationSubject, People, Person, PersonKind, PullCounts, PullMeta, PullQueries, PullsBackend, ReviewPolicyLookup,
};
use gitvault_core::auth::Principal;
use gitvault_core::ports::RepoInfo;
use gitvault_timeline::association::Associable;
use gitvault_timeline::ports::CommentStore as _;
use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::protection::select;
use gitvault_core::rulesets::ruleset_matches;
use gitvault_git::merge::GitMerger;
use gitvault_git::FlatLocator;
use gitvault_repos::model::AccountKind;
use gitvault_repos::store::AccountLookup;
use serde_json::value::RawValue;
use serde_json::Value;

use super::{association, is_spammy, now_or_never, repo_row};
use crate::identity::Identities;
use crate::state::Full;

fn storage<E: std::fmt::Debug>(e: E) -> StorageError {
    StorageError::Other(format!("issue store: {e:?}"))
}

/// The issue store as the pull requests' [`IssueBacking`].
pub struct IssueBacked(pub Arc<MemIssueStore>);

impl IssueBacking for IssueBacked {
    async fn allocate_number(&self, repo: RepoId) -> Result<IssueNumber, StorageError> {
        self.0.allocate_number(repo).await.map_err(storage)
    }

    /// The row is an issue until [`Pulls::insert`] knows the pull request id.
    async fn create_backing_issue(&self, issue: &BackingIssue) -> Result<IssueId, StorageError> {
        let mut new = NewIssue::new(issue.repo, issue.author, issue.title.clone());
        new.body = issue.body.clone();
        new.number = Some(issue.number);
        let created = self.0.create_issue(new, ASSIGNEE_LIMIT).await.map_err(storage)?;
        if created.number != issue.number {
            // The number was taken: never back two rows with one number.
            self.0.delete_issue(created.id).await.map_err(storage)?;
            return Err(StorageError::Conflict { table: "issues" });
        }
        Ok(created.id)
    }

    async fn close_for_merge(&self, issue: IssueId, actor: UserId) -> Result<(), StorageError> {
        let mut row = self.0.issue_by_id(issue).await.map_err(storage)?.ok_or(StorageError::Other("no such issue".into()))?;
        row.close(actor, None).map_err(storage)?;
        self.0.save_issue(&row).await.map_err(storage)
    }
}

/// The crate's in-memory pull request store, with the backing issue kept
/// in step.
pub struct Pulls {
    pub inner: MemPulls,
    issues: Arc<MemIssueStore>,
}

impl Pulls {
    pub fn new(issues: Arc<MemIssueStore>) -> Self {
        Self { inner: MemPulls::default(), issues }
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
        Ok(id)
    }
    async fn get(&self, repo: RepoId, number: IssueNumber) -> Result<Option<PullRequest>, StorageError> {
        PullStore::get(&self.inner, repo, number).await
    }
    async fn mark_merged(&self, pull: PullRequestId, merged: &Merged) -> Result<(), StorageError> {
        self.inner.mark_merged(pull, merged).await
    }
    async fn reviews(&self, pull: PullRequestId) -> Result<Vec<Review>, StorageError> {
        self.inner.reviews(pull).await
    }
    async fn save_review(&self, review: &Review) -> Result<(), StorageError> {
        self.inner.save_review(review).await
    }
    async fn record_dismissal(&self, event: &ReviewDismissed) -> Result<(), StorageError> {
        self.inner.record_dismissal(event).await
    }
    async fn review_requests(&self, pull: PullRequestId) -> Result<Vec<ReviewRequest>, StorageError> {
        self.inner.review_requests(pull).await
    }
    async fn save_review_request(&self, request: &ReviewRequest) -> Result<(), StorageError> {
        self.inner.save_review_request(request).await
    }
}

impl PullQueries for Pulls {
    async fn list(&self, repo: RepoId) -> Result<Vec<PullRequest>, StorageError> {
        self.inner.list(repo).await
    }
    async fn update(&self, pull: &PullRequest) -> Result<(), StorageError> {
        self.inner.update(pull).await?;
        self.sync_issue(pull).await
    }
    async fn meta(&self, pull: PullRequestId) -> Result<PullMeta, StorageError> {
        self.inner.meta(pull).await
    }
    async fn set_meta(&self, pull: PullRequestId, meta: PullMeta) -> Result<(), StorageError> {
        self.inner.set_meta(pull, meta).await
    }
    async fn delete_review(&self, review: ReviewId) -> Result<bool, StorageError> {
        self.inner.delete_review(review).await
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

    let records: Vec<_> = full.protection.protections.all().into_iter().filter(|r| r.repo == repo).collect();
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

    let rulesets = full.protection.rulesets.inner.all();
    if !rulesets.is_empty() {
        let Some(row) = repo_row(full, repo) else { return ReviewPolicyLookup::Unknown };
        let org = (row.owner_kind == AccountKind::Organization).then_some(row.owner_id);
        for rec in rulesets {
            let applies = match rec.source {
                RulesetSource::Repository(r) => r == repo,
                RulesetSource::Organization(o) => Some(o) == org && rec.applies_to_repo(repo, &row.name),
            };
            // Only active rulesets block a merge (`evaluate` reports).
            if !applies || rec.enforcement != Enforcement::Active {
                continue;
            }
            if !ruleset_matches(&rec.to_core(), &qualified, Some(&row.default_branch)) {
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
