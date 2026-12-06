//! Ports. Every method returns `impl Future + Send`.

use std::future::Future;

use gitvault_core::auth::Principal;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;

use crate::model::{Gist, GistComment, GistUser, HistoryEntry, ListFilter, NewGist, Page};

/// Storage failures that are not the caller's fault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    Unavailable,
    Other(String),
}

/// The `gists`, `starred_gists` and `gist_comments` tables.
pub trait GistStore: Send + Sync {
    fn insert(&self, gist: NewGist) -> impl Future<Output = Result<Gist, StoreError>> + Send;
    /// Active gists only (`find_gist`, `app/api/app/finders_dependency.rb:61`).
    fn by_repo_name(&self, repo_name: &str) -> impl Future<Output = Result<Option<Gist>, StoreError>> + Send;
    fn by_id(&self, id: u64) -> impl Future<Output = Result<Option<Gist>, StoreError>> + Send;
    fn update(&self, gist: &Gist) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// `Gist#remove`: the gist stops being active.
    fn remove(&self, id: u64) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// A page of matching gists, newest first, and the total count.
    fn list(&self, filter: ListFilter, page: Page) -> impl Future<Output = Result<(Vec<Gist>, u64), StoreError>> + Send;
    /// `forks.where(user_id: new_user).first` (`gist.rb:397`).
    fn fork_by(&self, parent_id: u64, user_id: u64) -> impl Future<Output = Result<Option<Gist>, StoreError>> + Send;

    fn star(&self, gist_id: u64, user_id: u64, now: i64) -> impl Future<Output = Result<(), StoreError>> + Send;
    fn unstar(&self, gist_id: u64, user_id: u64) -> impl Future<Output = Result<(), StoreError>> + Send;
    fn is_starred(&self, gist_id: u64, user_id: u64) -> impl Future<Output = Result<bool, StoreError>> + Send;

    fn add_comment(
        &self,
        gist_id: u64,
        user_id: u64,
        body: String,
        now: i64,
    ) -> impl Future<Output = Result<GistComment, StoreError>> + Send;
    fn comment(&self, gist_id: u64, id: u64) -> impl Future<Output = Result<Option<GistComment>, StoreError>> + Send;
    fn update_comment(&self, comment: &GistComment) -> impl Future<Output = Result<(), StoreError>> + Send;
    fn delete_comment(&self, gist_id: u64, id: u64) -> impl Future<Output = Result<(), StoreError>> + Send;
    /// Oldest first (`order(created_at: :asc)`).
    fn comments(&self, gist_id: u64, page: Page) -> impl Future<Output = Result<(Vec<GistComment>, u64), StoreError>> + Send;
    fn comment_count(&self, gist_id: u64) -> impl Future<Output = Result<u64, StoreError>> + Send;
}

/// Users as gists see them.
pub trait GistUsers: Send + Sync {
    fn user(&self, id: u64) -> impl Future<Output = Option<GistUser>> + Send;
    /// The user a commit author email belongs to (history `user`).
    fn by_email(&self, email: &str) -> impl Future<Output = Option<GistUser>> + Send;
    /// `User#blocked_by?(owner_id)`.
    fn blocked_by(&self, user_id: u64, owner_id: u64) -> impl Future<Output = bool> + Send;
}

/// Whether a narrowing credential may write gists: OAuth tokens need the
/// `gist` scope, fine-grained tokens and user-to-server tokens the
/// `gists: write` user permission (`config/access_control/roles.rb:2446`,
/// `:2487`). `Principal` carries no gist grant yet, so this is a port.
pub trait GistCredentials: Send + Sync {
    fn may_write_gists(&self, principal: &Principal) -> bool;
}

/// A file as stored, full content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredFile {
    pub name: String,
    pub oid: Oid,
    pub data: Vec<u8>,
}

/// One staged change (`commits.create { |stage| ... }`, `gist.rb:1206-1253`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Add { name: String, data: Vec<u8> },
    Remove { name: String },
    Move { from: String, to: String, data: Vec<u8> },
}

/// Who a commit is by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    pub email: String,
    pub time: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitStoreError {
    /// `stage.remove` of a path the tree does not have ("index does not
    /// contain <path> at stage 0", handled in `gists.rb` `handle_gitrpc_error`).
    MissingFile(String),
    /// `GitRPC::RequestTooLarge` / Spokes "may contain up to" (`gist.rb:1257`,
    /// `creator.rb`).
    TooLarge,
    RepoNotFound,
    Other(String),
}

/// A gist's git objects. Never moves a ref: see [`GistRefs`].
pub trait GistGit: Send + Sync {
    /// Creates the empty repository.
    fn init(&self, repo: RepoId) -> impl Future<Output = Result<(), GitStoreError>> + Send;
    /// Copies the objects reachable from `oid` in `from` into `repo`
    /// (fork creation). Writes no ref in `repo`.
    fn import(&self, repo: RepoId, from: RepoId, oid: &Oid) -> impl Future<Output = Result<(), GitStoreError>> + Send;
    /// Writes a commit whose tree is `parent`'s tree with `stages` applied.
    /// The commit message is empty, as legacy (`metadata = { message: "" }`).
    fn commit(
        &self,
        repo: RepoId,
        parent: Option<&Oid>,
        stages: &[Stage],
        author: &Author,
    ) -> impl Future<Output = Result<Oid, GitStoreError>> + Send;
    /// The files at a commit, in tree order.
    fn files(&self, repo: RepoId, commit: &Oid) -> impl Future<Output = Result<Vec<StoredFile>, GitStoreError>> + Send;
    /// A commit oid for `rev` (an oid or abbreviation, or a branch name), or
    /// `None` (`ref_to_sha` then `commits.find`).
    fn resolve(&self, repo: RepoId, rev: &str) -> impl Future<Output = Result<Option<Oid>, GitStoreError>> + Send;
    /// First-parent history from `from`, newest first.
    fn history(
        &self,
        repo: RepoId,
        from: &Oid,
        skip: usize,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<HistoryEntry>, GitStoreError>> + Send;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefWriteError {
    /// The branch moved since it was read (`Git::Ref::ComparisonMismatch`).
    Moved,
    /// The ref write path refused (authorization, hooks, name guards).
    Rejected(String),
    /// A storage failure; retryable or internal.
    Unavailable(String),
}

/// The gist's branch: read it, and move it with one compare-and-swap.
pub trait GistRefs: Send + Sync {
    fn head(&self, repo: RepoId, branch: &str) -> impl Future<Output = Result<Option<Oid>, RefWriteError>> + Send;
    /// Moves `refs/heads/<branch>` from `expected` (`None`: absent) to `new`.
    fn advance(
        &self,
        principal: &Principal,
        repo: RepoId,
        branch: &str,
        expected: Option<&Oid>,
        new: &Oid,
    ) -> impl Future<Output = Result<(), RefWriteError>> + Send;
}

/// Wall clock, Unix seconds.
pub trait Clock: Send + Sync {
    fn now(&self) -> i64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}
