//! In-memory adapters and a backend wrapper for tests and the in-memory
//! application state, plus the git adapter for `MergeCommits`.

use std::collections::HashMap;
use std::sync::Mutex;

use gitvault_api::branches::BranchesBackend;
use gitvault_api::platform::clock::Clock;
use gitvault_api::{ApiConfig, Backend};
use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_git::merge::{GitMerger, Ident, MergeRequest, MergeResult, Method};
use gitvault_git::RepoLocator;
use gitvault_issues::ids::{IssueNumber, PullRequestId};
use gitvault_pulls::merge_method::{MergeMethod, RepoMergeSettings};
use gitvault_pulls::model::{Merged, PullRequest};
use gitvault_pulls::ports::{DuplicateKey, IssueBacking, MergeCommits, MergeOutcome, MergeSpec, PullStore, Signature};
use gitvault_pulls::review_requests::{ReviewRequest, ReviewRequestId};
use gitvault_pulls::reviews::{Review, ReviewDismissed, ReviewId};

use crate::{People, Person, PullMeta, PullQueries, PullsBackend, ReviewPolicyLookup};

#[derive(Default)]
struct State {
    pulls: Vec<PullRequest>,
    meta: HashMap<PullRequestId, PullMeta>,
    reviews: Vec<Review>,
    submitted: HashMap<ReviewId, u64>,
    dismissals: Vec<ReviewDismissed>,
    requests: Vec<ReviewRequest>,
    next_review: u64,
    next_request: u64,
}

/// In-memory `PullStore` + `PullQueries`. New pull requests get `created_at`
/// from the clock passed to [`MemPulls::new`] via [`PullQueries::set_meta`]
/// by the handlers.
#[derive(Default)]
pub struct MemPulls {
    state: Mutex<State>,
}

impl MemPulls {
    pub fn all(&self) -> Vec<PullRequest> {
        self.state.lock().unwrap().pulls.clone()
    }

    pub fn reviews_of(&self, pull: PullRequestId) -> Vec<Review> {
        self.state.lock().unwrap().reviews.iter().filter(|r| r.pull == pull).cloned().collect()
    }

    pub fn dismissals(&self) -> Vec<ReviewDismissed> {
        self.state.lock().unwrap().dismissals.clone()
    }
}

impl PullStore for MemPulls {
    async fn open_duplicate_exists(&self, key: &DuplicateKey) -> Result<bool, StorageError> {
        Ok(self.state.lock().unwrap().pulls.iter().any(|p| {
            p.repo == key.repo
                && p.is_open()
                && p.base.repo == key.base_repo
                && p.base.ref_name == key.base_ref
                && p.head.repo == key.head_repo
                && p.head.ref_name == key.head_ref
        }))
    }

    async fn insert(&self, pull: &PullRequest) -> Result<PullRequestId, StorageError> {
        let mut s = self.state.lock().unwrap();
        let id = PullRequestId(s.pulls.len() as u64 + 1);
        let mut p = pull.clone();
        p.id = id;
        s.pulls.push(p);
        Ok(id)
    }

    async fn get(&self, repo: RepoId, number: IssueNumber) -> Result<Option<PullRequest>, StorageError> {
        Ok(self.state.lock().unwrap().pulls.iter().find(|p| p.repo == repo && p.number == number).cloned())
    }

    async fn mark_merged(&self, pull: PullRequestId, merged: &Merged) -> Result<(), StorageError> {
        let mut s = self.state.lock().unwrap();
        let Some(p) = s.pulls.iter_mut().find(|p| p.id == pull) else {
            return Err(StorageError::Other("no such pull request".into()));
        };
        if p.merged.is_some() {
            return Err(StorageError::Conflict { table: "pull_requests" });
        }
        p.merged = Some(merged.clone());
        p.merge_commit_sha = Some(merged.merge_commit_sha.clone());
        p.issue_open = false;
        Ok(())
    }

    async fn reviews(&self, pull: PullRequestId) -> Result<Vec<Review>, StorageError> {
        Ok(self.reviews_of(pull))
    }

    async fn save_review(&self, review: &Review) -> Result<(), StorageError> {
        let mut s = self.state.lock().unwrap();
        s.reviews.retain(|r| r.id != review.id);
        s.reviews.push(review.clone());
        s.reviews.sort_by_key(|r| r.id);
        Ok(())
    }

    async fn record_dismissal(&self, event: &ReviewDismissed) -> Result<(), StorageError> {
        self.state.lock().unwrap().dismissals.push(event.clone());
        Ok(())
    }

    async fn review_requests(&self, pull: PullRequestId) -> Result<Vec<ReviewRequest>, StorageError> {
        Ok(self.state.lock().unwrap().requests.iter().filter(|r| r.pull == pull).cloned().collect())
    }

    async fn save_review_request(&self, request: &ReviewRequest) -> Result<(), StorageError> {
        let mut s = self.state.lock().unwrap();
        s.requests.retain(|r| r.id != request.id);
        s.requests.push(request.clone());
        s.requests.sort_by_key(|r| r.id);
        Ok(())
    }
}

impl PullQueries for MemPulls {
    async fn list(&self, repo: RepoId) -> Result<Vec<PullRequest>, StorageError> {
        Ok(self.state.lock().unwrap().pulls.iter().filter(|p| p.repo == repo).cloned().collect())
    }

    async fn update(&self, pull: &PullRequest) -> Result<(), StorageError> {
        let mut s = self.state.lock().unwrap();
        match s.pulls.iter_mut().find(|p| p.id == pull.id) {
            Some(p) => {
                *p = pull.clone();
                Ok(())
            }
            None => Err(StorageError::Other("no such pull request".into())),
        }
    }

    async fn meta(&self, pull: PullRequestId) -> Result<PullMeta, StorageError> {
        Ok(self.state.lock().unwrap().meta.get(&pull).copied().unwrap_or_default())
    }

    async fn set_meta(&self, pull: PullRequestId, meta: PullMeta) -> Result<(), StorageError> {
        self.state.lock().unwrap().meta.insert(pull, meta);
        Ok(())
    }

    async fn delete_review(&self, review: ReviewId) -> Result<bool, StorageError> {
        let mut s = self.state.lock().unwrap();
        let before = s.reviews.len();
        s.reviews.retain(|r| r.id != review);
        Ok(s.reviews.len() != before)
    }

    async fn review_submitted_at(&self, review: ReviewId) -> Result<Option<u64>, StorageError> {
        Ok(self.state.lock().unwrap().submitted.get(&review).copied())
    }

    async fn set_review_submitted_at(&self, review: ReviewId, at: u64) -> Result<(), StorageError> {
        self.state.lock().unwrap().submitted.insert(review, at);
        Ok(())
    }

    async fn next_review_id(&self) -> Result<ReviewId, StorageError> {
        let mut s = self.state.lock().unwrap();
        s.next_review += 1;
        Ok(ReviewId(s.next_review))
    }

    async fn next_review_request_id(&self) -> Result<ReviewRequestId, StorageError> {
        let mut s = self.state.lock().unwrap();
        s.next_request += 1;
        Ok(ReviewRequestId(s.next_request))
    }
}

/// In-memory user directory.
#[derive(Default)]
pub struct MemPeople {
    people: Mutex<Vec<Person>>,
}

impl MemPeople {
    pub fn insert(&self, p: Person) {
        let mut v = self.people.lock().unwrap();
        v.retain(|x| x.id != p.id);
        v.push(p);
    }
}

impl People for MemPeople {
    fn get(&self, id: u64) -> Option<Person> {
        self.people.lock().unwrap().iter().find(|p| p.id == id).cloned()
    }

    fn by_login(&self, login: &str) -> Option<Person> {
        self.people.lock().unwrap().iter().find(|p| p.login.eq_ignore_ascii_case(login)).cloned()
    }
}

/// `MergeCommits` over `gitvault_git::merge::GitMerger` (objects only; refs
/// move through the write path).
pub struct GitMergeCommits<L>(pub GitMerger<L>);

fn ident(s: &Signature) -> Ident {
    Ident { name: s.name.clone(), email: s.email.clone(), time: s.time, tz: s.tz.clone() }
}

impl<L: RepoLocator> MergeCommits for GitMergeCommits<L> {
    async fn create(&self, spec: &MergeSpec) -> Result<MergeOutcome, GitError> {
        let req = MergeRequest {
            repo: spec.repo,
            method: match spec.method {
                MergeMethod::Merge => Method::Merge,
                MergeMethod::Squash => Method::Squash,
                MergeMethod::Rebase => Method::Rebase,
            },
            base: spec.base.clone(),
            head: spec.head.clone(),
            message: spec.message.clone(),
            author: ident(&spec.author),
            committer: ident(&spec.committer),
        };
        Ok(match self.0.create(&req).await? {
            MergeResult::Created(oid) => MergeOutcome::Created(oid),
            MergeResult::Conflict { paths } => MergeOutcome::Conflict { paths },
        })
    }
}

/// Settings [`WithPulls`] answers the optional backend hooks with.
#[derive(Default)]
pub struct PullSettings {
    pub merge: HashMap<RepoId, RepoMergeSettings>,
    /// By `(repo, base branch short name)`. A branch not listed is
    /// [`ReviewPolicyLookup::Unknown`] (fails closed).
    pub review_policies: HashMap<(RepoId, String), ReviewPolicyLookup>,
}

/// A `BranchesBackend` plus the pull request adapters.
pub struct WithPulls<B, P, I, M, C, U> {
    pub base: B,
    pub pulls: P,
    pub issues: I,
    pub merger: M,
    pub clock: C,
    pub people: U,
    pub settings: PullSettings,
}

impl<B: Backend, P, I, M, C, U> Backend for WithPulls<B, P, I, M, C, U>
where
    P: Send + Sync + 'static,
    I: Send + Sync + 'static,
    M: Send + Sync + 'static,
    C: Send + Sync + 'static,
    U: Send + Sync + 'static,
{
    type Refs = B::Refs;
    type Tx = B::Tx;
    type Reconcile = B::Reconcile;
    type Authz = B::Authz;
    type Authn = B::Authn;
    type Dir = B::Dir;
    type Protections = B::Protections;
    type Hooks = B::Hooks;
    type Rulesets = B::Rulesets;

    fn refs(&self) -> &Self::Refs {
        self.base.refs()
    }
    fn tx(&self) -> &Self::Tx {
        self.base.tx()
    }
    fn reconcile(&self) -> &Self::Reconcile {
        self.base.reconcile()
    }
    fn authz(&self) -> &Self::Authz {
        self.base.authz()
    }
    fn authn(&self) -> &Self::Authn {
        self.base.authn()
    }
    fn directory(&self) -> &Self::Dir {
        self.base.directory()
    }
    fn protections(&self) -> &Self::Protections {
        self.base.protections()
    }
    fn hooks(&self) -> &Self::Hooks {
        self.base.hooks()
    }
    fn rulesets(&self) -> &Self::Rulesets {
        self.base.rulesets()
    }
    fn config(&self) -> &ApiConfig {
        self.base.config()
    }
}

impl<B: BranchesBackend, P, I, M, C, U> BranchesBackend for WithPulls<B, P, I, M, C, U>
where
    P: Send + Sync + 'static,
    I: Send + Sync + 'static,
    M: Send + Sync + 'static,
    C: Send + Sync + 'static,
    U: Send + Sync + 'static,
{
    type Compare = B::Compare;
    fn compare(&self) -> &Self::Compare {
        self.base.compare()
    }
}

impl<B, P, I, M, C, U> PullsBackend for WithPulls<B, P, I, M, C, U>
where
    B: BranchesBackend,
    P: PullStore + PullQueries + 'static,
    I: IssueBacking + 'static,
    M: MergeCommits + 'static,
    C: Clock + 'static,
    U: People + 'static,
{
    type Pulls = P;
    type Issues = I;
    type Merger = M;
    type Clock = C;
    type People = U;

    fn pulls(&self) -> &P {
        &self.pulls
    }
    fn issues(&self) -> &I {
        &self.issues
    }
    fn merger(&self) -> &M {
        &self.merger
    }
    fn clock(&self) -> &C {
        &self.clock
    }
    fn people(&self) -> &U {
        &self.people
    }
    fn merge_settings(&self, repo: RepoId) -> RepoMergeSettings {
        self.settings.merge.get(&repo).cloned().unwrap_or_default()
    }
    fn review_policy(&self, repo: RepoId, base_ref: &str) -> ReviewPolicyLookup {
        self.settings.review_policies.get(&(repo, base_ref.to_owned())).cloned().unwrap_or(ReviewPolicyLookup::Unknown)
    }
}
