//! In-memory adapters for tests. Thread-safe.

use std::collections::HashMap;
use std::sync::Mutex;

use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_issues::ids::{IssueId, IssueNumber, PullRequestId, UserId};

use crate::model::{Merged, PullRequest};
use crate::ports::{
    BackingIssue, DuplicateKey, IssueBacking, MergeCommits, MergeOutcome, MergeSpec, PullStore,
};
use crate::review_requests::ReviewRequest;
use crate::reviews::{Review, ReviewDismissed};

/// Stand-in for the issues store: a per-repository counter and issue rows.
#[derive(Default)]
pub struct MemIssueBacking {
    numbers: Mutex<HashMap<RepoId, u64>>,
    issues: Mutex<Vec<(IssueId, BackingIssue, bool)>>,
}

impl MemIssueBacking {
    /// Marks numbers up to `last` as used, as if issues existed.
    pub fn seed_numbers(&self, repo: RepoId, last: u64) {
        self.numbers.lock().unwrap().insert(repo, last);
    }

    pub fn issues(&self) -> Vec<(IssueId, BackingIssue, bool)> {
        self.issues.lock().unwrap().clone()
    }

    pub fn is_open(&self, id: IssueId) -> Option<bool> {
        self.issues
            .lock()
            .unwrap()
            .iter()
            .find(|(i, _, _)| *i == id)
            .map(|(_, _, open)| *open)
    }
}

impl IssueBacking for MemIssueBacking {
    async fn allocate_number(&self, repo: RepoId) -> Result<IssueNumber, StorageError> {
        let mut n = self.numbers.lock().unwrap();
        let next = n.entry(repo).or_insert(0);
        *next += 1;
        Ok(IssueNumber(*next))
    }

    async fn create_backing_issue(&self, issue: &BackingIssue) -> Result<IssueId, StorageError> {
        let mut issues = self.issues.lock().unwrap();
        if issues
            .iter()
            .any(|(_, i, _)| i.repo == issue.repo && i.number == issue.number)
        {
            return Err(StorageError::Conflict { table: "issues" });
        }
        let id = IssueId(issues.len() as u64 + 1);
        issues.push((id, issue.clone(), true));
        Ok(id)
    }

    async fn close_for_merge(&self, issue: IssueId, _actor: UserId) -> Result<(), StorageError> {
        let mut issues = self.issues.lock().unwrap();
        let Some(row) = issues.iter_mut().find(|(i, _, _)| *i == issue) else {
            return Err(StorageError::Other("no such issue".into()));
        };
        row.2 = false;
        Ok(())
    }
}

#[derive(Default)]
pub struct MemPullStore {
    pulls: Mutex<Vec<PullRequest>>,
    reviews: Mutex<Vec<Review>>,
    dismissals: Mutex<Vec<ReviewDismissed>>,
    requests: Mutex<Vec<ReviewRequest>>,
}

impl MemPullStore {
    pub fn all(&self) -> Vec<PullRequest> {
        self.pulls.lock().unwrap().clone()
    }

    /// Replaces a stored pull request (tests use this to set up state).
    pub fn put(&self, pull: PullRequest) {
        let mut pulls = self.pulls.lock().unwrap();
        pulls.retain(|p| p.id != pull.id);
        pulls.push(pull);
    }

    pub fn dismissals(&self) -> Vec<ReviewDismissed> {
        self.dismissals.lock().unwrap().clone()
    }
}

impl PullStore for MemPullStore {
    async fn open_duplicate_exists(&self, key: &DuplicateKey) -> Result<bool, StorageError> {
        Ok(self.pulls.lock().unwrap().iter().any(|p| {
            p.repo == key.repo
                && p.is_open()
                && p.base.repo == key.base_repo
                && p.base.ref_name == key.base_ref
                && p.head.repo == key.head_repo
                && p.head.ref_name == key.head_ref
        }))
    }

    async fn insert(&self, pull: &PullRequest) -> Result<PullRequestId, StorageError> {
        let mut pulls = self.pulls.lock().unwrap();
        let id = PullRequestId(pulls.len() as u64 + 1);
        let mut p = pull.clone();
        p.id = id;
        pulls.push(p);
        Ok(id)
    }

    async fn get(
        &self,
        repo: RepoId,
        number: IssueNumber,
    ) -> Result<Option<PullRequest>, StorageError> {
        Ok(self
            .pulls
            .lock()
            .unwrap()
            .iter()
            .find(|p| p.repo == repo && p.number == number)
            .cloned())
    }

    async fn mark_merged(&self, pull: PullRequestId, merged: &Merged) -> Result<(), StorageError> {
        let mut pulls = self.pulls.lock().unwrap();
        let Some(p) = pulls.iter_mut().find(|p| p.id == pull) else {
            return Err(StorageError::Other("no such pull request".into()));
        };
        if p.merged.is_some() {
            return Err(StorageError::Conflict {
                table: "pull_requests",
            });
        }
        p.merged = Some(merged.clone());
        p.issue_open = false;
        Ok(())
    }

    async fn reviews(&self, pull: PullRequestId) -> Result<Vec<Review>, StorageError> {
        Ok(self
            .reviews
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.pull == pull)
            .cloned()
            .collect())
    }

    async fn save_review(&self, review: &Review) -> Result<(), StorageError> {
        let mut reviews = self.reviews.lock().unwrap();
        reviews.retain(|r| r.id != review.id);
        reviews.push(review.clone());
        reviews.sort_by_key(|r| r.id);
        Ok(())
    }

    async fn record_dismissal(&self, event: &ReviewDismissed) -> Result<(), StorageError> {
        self.dismissals.lock().unwrap().push(event.clone());
        Ok(())
    }

    async fn review_requests(
        &self,
        pull: PullRequestId,
    ) -> Result<Vec<ReviewRequest>, StorageError> {
        Ok(self
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.pull == pull)
            .cloned()
            .collect())
    }

    async fn save_review_request(&self, request: &ReviewRequest) -> Result<(), StorageError> {
        let mut reqs = self.requests.lock().unwrap();
        reqs.retain(|r| r.id != request.id);
        reqs.push(request.clone());
        Ok(())
    }
}

/// Scripted merger: returns the queued outcome, or `Created(default)`.
pub struct MemMerger {
    pub default: gitvault_core::refs::Oid,
    next: Mutex<Vec<Result<MergeOutcome, GitError>>>,
    calls: Mutex<Vec<MergeSpec>>,
}

impl MemMerger {
    pub fn new(default: gitvault_core::refs::Oid) -> Self {
        Self {
            default,
            next: Mutex::new(Vec::new()),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn push(&self, outcome: Result<MergeOutcome, GitError>) {
        self.next.lock().unwrap().push(outcome);
    }

    pub fn calls(&self) -> Vec<MergeSpec> {
        self.calls.lock().unwrap().clone()
    }
}

impl MergeCommits for MemMerger {
    async fn create(&self, spec: &MergeSpec) -> Result<MergeOutcome, GitError> {
        self.calls.lock().unwrap().push(spec.clone());
        let mut next = self.next.lock().unwrap();
        if next.is_empty() {
            Ok(MergeOutcome::Created(self.default.clone()))
        } else {
            next.remove(0)
        }
    }
}
