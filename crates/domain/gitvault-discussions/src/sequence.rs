//! The repository number sequence (legacy `Sequence`,
//! packages/substrate/app/models/sequence.rb:149-171), shared by issues,
//! pull requests and discussions (`Discussion#set_number!`,
//! discussion.rb:1807-1811).
//!
//! The sequence is owned by `gitvault-issues` (`IssueStore::allocate_number`).
//! [`IssueSequence`] adapts any `IssueStore`, so wiring the same store into
//! issues and discussions makes them share numbers. [`MemSequence`] is a
//! standalone counter for tests that do not need issues.

use std::collections::HashMap;
use std::future::{ready, Future};
use std::sync::{Arc, Mutex};

use gitvault_issues::IssueStore;

use crate::error::DiscussionError;
use crate::ids::{IssueNumber, RepoId};

pub trait NumberSequence: Send + Sync {
    /// Takes the next number of the repository's sequence. Not gap-free.
    fn allocate<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<IssueNumber, DiscussionError>> + Send + 'a;
}

/// The issue store's sequence.
pub struct IssueSequence<S>(pub Arc<S>);

impl<S: IssueStore> NumberSequence for IssueSequence<S> {
    #[allow(clippy::manual_async_fn)]
    fn allocate<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<IssueNumber, DiscussionError>> + Send + 'a {
        async move { Ok(self.0.allocate_number(repo).await?) }
    }
}

#[derive(Default)]
pub struct MemSequence(Mutex<HashMap<RepoId, u64>>);

impl NumberSequence for MemSequence {
    fn allocate<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<IssueNumber, DiscussionError>> + Send + 'a {
        let mut m = self.0.lock().expect("sequence lock");
        let n = m.entry(repo).or_insert(0);
        *n += 1;
        ready(Ok(IssueNumber(*n)))
    }
}
