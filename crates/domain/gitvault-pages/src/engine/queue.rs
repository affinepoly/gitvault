//! The build queue: requested builds with leases.
//!
//! A push to a site's source branch and a build request put a
//! [`BuildRequest`] on the queue; the [`super::worker::BuildWorker`] claims
//! jobs under a lease and runs them. Jobs carry ids, not state (fundamental
//! 08, decision 5): the worker loads the site and its settings when it
//! runs.
//!
//! Per site:
//! - at most one job runs at a time: a site with a job under a live lease
//!   is skipped by `claim`, so two workers never build the same site at
//!   once;
//! - requests coalesce: a new request replaces the site's job that is still
//!   waiting, so a burst of pushes builds once, from the last push;
//! - job ids increase with every request and order activations
//!   ([`super::manifest::Activation::sequence`]): a build that finishes
//!   after a newer one (its lease ran out and the site was claimed again)
//!   cannot replace the newer site.

use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::outbox::UnixMillis;

/// A requested build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildRequest {
    /// The site (`pages.id`).
    pub page_id: u64,
    pub repo: RepoId,
    /// The branch pushed to, without `refs/heads/`; `None` builds the
    /// site's source branch as configured when the job runs.
    pub ref_name: Option<String>,
    /// The commit pushed; `None` builds the branch tip when the job runs.
    pub commit: Option<String>,
    /// The user the build is recorded for (`None` for deploy keys).
    pub pusher_id: Option<u64>,
    /// A key that makes enqueueing idempotent (the outbox event of a push):
    /// a request whose key was seen before is dropped.
    pub dedupe_key: Option<String>,
}

/// A claimed job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildJob {
    /// The job id, also the activation sequence.
    pub id: u64,
    pub request: BuildRequest,
    /// Failed attempts so far.
    pub attempts: u32,
}

/// What `enqueue` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enqueued {
    /// Queued under this id (a waiting job of the site was replaced).
    Queued(u64),
    /// The dedupe key was seen before; nothing queued.
    Duplicate,
}

/// Queue persistence.
pub trait BuildQueue: Send + Sync {
    /// Queues a build, due now, replacing the site's waiting job.
    ///
    /// # Parameters:
    /// - `request`: the build.
    /// - `now`: the current time.
    ///
    /// # Returns
    /// What happened.
    ///
    /// # Errors
    /// On storage failures.
    fn enqueue(&self, request: BuildRequest, now: UnixMillis) -> impl Future<Output = Result<Enqueued, StorageError>> + Send + '_;

    /// Claims due jobs of sites that have no job under a live lease, at
    /// most one per site.
    ///
    /// # Parameters:
    /// - `owner`: the worker id.
    /// - `now`: the current time.
    /// - `lease`: how long the claim lasts (longer than a build's timeout).
    /// - `limit`: at most this many jobs.
    ///
    /// # Returns
    /// The jobs, oldest first.
    ///
    /// # Errors
    /// On storage failures.
    fn claim<'a>(
        &'a self,
        owner: &'a str,
        now: UnixMillis,
        lease: Duration,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<BuildJob>, StorageError>> + Send + 'a;

    /// Removes a finished job.
    ///
    /// # Parameters:
    /// - `id`: the job.
    /// - `owner`: the worker that claimed it.
    ///
    /// # Returns
    /// `false` when the lease is no longer this owner's.
    ///
    /// # Errors
    /// On storage failures.
    fn complete<'a>(&'a self, id: u64, owner: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;

    /// Releases a job for another attempt later.
    ///
    /// # Parameters:
    /// - `id`: the job.
    /// - `owner`: the worker that claimed it.
    /// - `attempts`: failed attempts, this one included.
    /// - `due`: when it may run again.
    ///
    /// # Returns
    /// `false` when the lease is no longer this owner's.
    ///
    /// # Errors
    /// On storage failures.
    fn retry<'a>(&'a self, id: u64, owner: &'a str, attempts: u32, due: UnixMillis)
        -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
}

impl<T: BuildQueue> BuildQueue for std::sync::Arc<T> {
    fn enqueue(&self, request: BuildRequest, now: UnixMillis) -> impl Future<Output = Result<Enqueued, StorageError>> + Send + '_ {
        (**self).enqueue(request, now)
    }
    fn claim<'a>(
        &'a self,
        owner: &'a str,
        now: UnixMillis,
        lease: Duration,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<BuildJob>, StorageError>> + Send + 'a {
        (**self).claim(owner, now, lease, limit)
    }
    fn complete<'a>(&'a self, id: u64, owner: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        (**self).complete(id, owner)
    }
    fn retry<'a>(&'a self, id: u64, owner: &'a str, attempts: u32, due: UnixMillis)
        -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        (**self).retry(id, owner, attempts, due)
    }
}

#[derive(Clone, Debug)]
struct Row {
    job: BuildJob,
    due: UnixMillis,
    lease: Option<(String, UnixMillis)>,
}

#[derive(Default)]
struct MemState {
    next: u64,
    rows: BTreeMap<u64, Row>,
    seen: HashSet<String>,
}

/// [`BuildQueue`] in memory.
#[derive(Default)]
pub struct MemBuildQueue {
    state: Mutex<MemState>,
}

impl MemBuildQueue {
    /// Jobs not completed yet.
    ///
    /// # Returns
    /// Their number.
    pub fn len(&self) -> usize {
        self.state.lock().unwrap().rows.len()
    }

    /// Whether nothing is queued.
    ///
    /// # Returns
    /// `true` when empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn live(row: &Row, now: UnixMillis) -> bool {
        row.lease.as_ref().is_some_and(|(_, until)| *until > now)
    }

    fn push(&self, request: BuildRequest, now: UnixMillis) -> Enqueued {
        let mut s = self.state.lock().unwrap();
        if let Some(key) = &request.dedupe_key {
            if !s.seen.insert(key.clone()) {
                return Enqueued::Duplicate;
            }
        }
        let page = request.page_id;
        s.rows.retain(|_, r| r.job.request.page_id != page || r.lease.is_some());
        s.next += 1;
        let id = s.next;
        s.rows.insert(id, Row { job: BuildJob { id, request, attempts: 0 }, due: now, lease: None });
        Enqueued::Queued(id)
    }

    fn take(&self, owner: &str, now: UnixMillis, lease: Duration, limit: usize) -> Vec<BuildJob> {
        let mut s = self.state.lock().unwrap();
        let busy: HashSet<u64> = s.rows.values().filter(|r| Self::live(r, now)).map(|r| r.job.request.page_id).collect();
        let mut taken_pages = HashSet::new();
        let mut out = Vec::new();
        let until = UnixMillis(now.0.saturating_add(lease.as_millis() as u64));
        for row in s.rows.values_mut() {
            if out.len() >= limit {
                break;
            }
            let page = row.job.request.page_id;
            if row.due > now || busy.contains(&page) || !taken_pages.insert(page) {
                continue;
            }
            row.lease = Some((owner.to_owned(), until));
            out.push(row.job.clone());
        }
        out
    }

    fn owned<'r>(rows: &'r mut BTreeMap<u64, Row>, id: u64, owner: &str) -> Option<&'r mut Row> {
        rows.get_mut(&id).filter(|r| r.lease.as_ref().is_some_and(|(o, _)| o == owner))
    }

    fn finish(&self, id: u64, owner: &str) -> bool {
        let mut s = self.state.lock().unwrap();
        if Self::owned(&mut s.rows, id, owner).is_none() {
            return false;
        }
        s.rows.remove(&id);
        true
    }

    fn release(&self, id: u64, owner: &str, attempts: u32, due: UnixMillis) -> bool {
        let mut s = self.state.lock().unwrap();
        let Some(row) = Self::owned(&mut s.rows, id, owner) else { return false };
        row.lease = None;
        row.due = due;
        row.job.attempts = attempts;
        true
    }
}

impl BuildQueue for MemBuildQueue {
    fn enqueue(&self, request: BuildRequest, now: UnixMillis) -> impl Future<Output = Result<Enqueued, StorageError>> + Send + '_ {
        std::future::ready(Ok(self.push(request, now)))
    }
    fn claim<'a>(
        &'a self,
        owner: &'a str,
        now: UnixMillis,
        lease: Duration,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<BuildJob>, StorageError>> + Send + 'a {
        std::future::ready(Ok(self.take(owner, now, lease, limit)))
    }
    fn complete<'a>(&'a self, id: u64, owner: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        std::future::ready(Ok(self.finish(id, owner)))
    }
    fn retry<'a>(&'a self, id: u64, owner: &'a str, attempts: u32, due: UnixMillis)
        -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        std::future::ready(Ok(self.release(id, owner, attempts, due)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(page: u64, commit: &str, key: Option<&str>) -> BuildRequest {
        BuildRequest {
            page_id: page,
            repo: RepoId::new(page).unwrap(),
            ref_name: Some("main".into()),
            commit: Some(commit.into()),
            pusher_id: None,
            dedupe_key: key.map(str::to_owned),
        }
    }

    #[tokio::test]
    async fn coalesces_dedupes_and_serializes_per_site() {
        let q = MemBuildQueue::default();
        let t = UnixMillis(1000);
        let lease = Duration::from_secs(60);
        assert_eq!(q.enqueue(req(1, "a", Some("e1")), t).await.unwrap(), Enqueued::Queued(1));
        assert_eq!(q.enqueue(req(1, "a", Some("e1")), t).await.unwrap(), Enqueued::Duplicate);
        assert_eq!(q.enqueue(req(1, "b", Some("e2")), t).await.unwrap(), Enqueued::Queued(2));
        assert_eq!(q.enqueue(req(2, "c", None), t).await.unwrap(), Enqueued::Queued(3));
        assert_eq!(q.len(), 2, "the waiting job of site 1 was replaced");

        let jobs = q.claim("w1", t, lease, 10).await.unwrap();
        assert_eq!(jobs.iter().map(|j| j.id).collect::<Vec<_>>(), vec![2, 3]);
        assert_eq!(jobs[0].request.commit.as_deref(), Some("b"));
        // A push while site 1 builds waits for the running job.
        assert_eq!(q.enqueue(req(1, "d", None), t).await.unwrap(), Enqueued::Queued(4));
        assert!(q.claim("w2", t, lease, 10).await.unwrap().is_empty());
        assert!(!q.complete(2, "w2").await.unwrap());
        assert!(q.complete(2, "w1").await.unwrap());
        let jobs = q.claim("w2", t, lease, 10).await.unwrap();
        assert_eq!(jobs.iter().map(|j| j.id).collect::<Vec<_>>(), vec![4]);

        // An expired lease makes the job claimable again.
        let later = UnixMillis(t.0 + 61_000);
        let jobs = q.claim("w3", later, lease, 10).await.unwrap();
        assert_eq!(jobs.iter().map(|j| j.id).collect::<Vec<_>>(), vec![3, 4]);
        assert!(!q.complete(4, "w2").await.unwrap());
        assert!(q.retry(4, "w3", 1, UnixMillis(later.0 + 5000)).await.unwrap());
        assert!(q.claim("w3", later, lease, 10).await.unwrap().is_empty());
        let jobs = q.claim("w3", UnixMillis(later.0 + 5000), lease, 10).await.unwrap();
        assert_eq!(jobs[0].attempts, 1);
    }
}
