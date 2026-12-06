//! Ports: the traits the service depends on. Adapters (git daemon, MySQL,
//! authorization service) implement these. Tests use the in-memory versions.

use std::future::Future;

use crate::auth::Principal;
use crate::error::{GitError, StorageError};
use crate::protection::BranchProtection;
use crate::rulesets::RepositoryRulesets;
use crate::ids::RepoId;
use crate::refs::{ObjectType, Oid, RefName, UpdateRef};

/// Outbox rows are typed, versioned envelopes (fundamental 08); see `crate::outbox`.
pub use crate::outbox::OutboxEnvelope;

/// The history rows written in the single transaction (fundamental 01, step 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushRecord {
    pub repo: RepoId,
    pub ref_name: RefName,
    pub before: Oid,
    pub after: Oid,
}

/// Git is the source of truth for refs (fundamental 01).
pub trait RefStore {
    /// Current value of a ref, or `None` if it does not exist.
    fn current<'a>(
        &'a self,
        repo: RepoId,
        name: &'a RefName,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a;

    /// Atomically moves the ref from `expected_old` to `new`. Fails with
    /// `GitError::RefMoved` if the ref is not at `expected_old`; writes nothing then.
    fn compare_and_swap<'a>(
        &'a self,
        cmd: &'a UpdateRef,
    ) -> impl Future<Output = Result<(), GitError>> + Send + 'a;
}

/// The one database transaction for a ref update (fundamental 01, step 3).
/// Implementations must be all-or-nothing.
pub trait Transactional {
    fn commit_ref_update<'a>(
        &'a self,
        record: &'a PushRecord,
        outbox: &'a [OutboxEnvelope],
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// Durable record that a git write succeeded but its database commit did not.
/// A reconciler repairs history from the ref reflog (fundamental 01, decision 6).
pub trait ReconcileQueue {
    fn enqueue<'a>(&'a self, cmd: &'a UpdateRef) -> impl Future<Output = ()> + Send + 'a;
}

/// A ref and the object it points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefEntry {
    pub name: RefName,
    pub oid: Oid,
    pub object_type: ObjectType,
}

/// Read side of the ref store.
pub trait RefReader {
    /// Refs whose full name starts with `prefix` (a plain string prefix, as the
    /// legacy API matches with `/^#{Regexp.escape(name)}/`), sorted by name.
    /// An empty prefix lists every ref.
    fn list_refs<'a>(
        &'a self,
        repo: RepoId,
        prefix: &'a str,
    ) -> impl Future<Output = Result<Vec<RefEntry>, GitError>> + Send + 'a;

    /// Type of an object, or `None` if the object does not exist.
    fn object_type<'a>(
        &'a self,
        repo: RepoId,
        oid: &'a Oid,
    ) -> impl Future<Output = Result<Option<ObjectType>, GitError>> + Send + 'a;

    /// Whether `ancestor` is reachable from `descendant` (a fast-forward from
    /// `ancestor` to `descendant`). Non-commit objects are never ancestors.
    fn is_ancestor<'a>(
        &'a self,
        repo: RepoId,
        ancestor: &'a Oid,
        descendant: &'a Oid,
    ) -> impl Future<Output = Result<bool, GitError>> + Send + 'a;

    /// Whether the commits reachable from `new`, minus those reachable from
    /// `exclude`, include a merge commit (legacy `rev_list(new, merges: true,
    /// limit: 1, exclude_oids: old)`).
    fn contains_merge_commit<'a>(
        &'a self,
        repo: RepoId,
        new: &'a Oid,
        exclude: Option<&'a Oid>,
    ) -> impl Future<Output = Result<bool, GitError>> + Send + 'a;

    /// Blobs `(path, oid)` in the tree of `commitish` whose path starts with
    /// one of `dirs` (legacy `read_tree_diff(null_oid, peeled, paths: dirs)`).
    /// `commitish` is peeled to a commit or tree; anything else, or a missing
    /// object, yields no files.
    fn files_under<'a>(
        &'a self,
        repo: RepoId,
        commitish: &'a Oid,
        dirs: &'a [&'a str],
    ) -> impl Future<Output = Result<Vec<(String, Oid)>, GitError>> + Send + 'a;

    /// The blob at `path` in the tree of `commitish`, or `None` (legacy
    /// `read_blob_oids(..., skip_bad: true)`).
    fn blob_at<'a>(
        &'a self,
        repo: RepoId,
        commitish: &'a Oid,
        path: &'a str,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a;
}

/// Classic branch protections of a repository. Empty when the repository does
/// not support protections or has them disabled.
pub trait ProtectionStore {
    fn protections(
        &self,
        repo: RepoId,
    ) -> impl Future<Output = Result<Vec<BranchProtection>, StorageError>> + Send + '_;
}

/// Repository rulesets that may apply to a repository's refs: its own branch
/// and tag rulesets plus the organization rulesets whose repository
/// conditions match it (legacy `RefRulesetRuleProvider#load_rulesets`).
pub trait RulesetStore {
    fn rulesets(
        &self,
        repo: RepoId,
    ) -> impl Future<Output = Result<RepositoryRulesets, StorageError>> + Send + '_;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookOutcome {
    Accepted,
    Rejected { output: String },
}

/// Custom pre-receive hooks (legacy `Repository#check_custom_hooks`). Each hook
/// reads `"<old> <new> <ref>"` on stdin.
pub trait PreReceiveHooks {
    fn run<'a>(
        &'a self,
        cmd: &'a UpdateRef,
        principal: &'a Principal,
    ) -> impl Future<Output = Result<HookOutcome, GitError>> + Send + 'a;
}

/// Repository metadata the API needs. In production this comes from the
/// `repositories` table (fundamental 02); its owner and name are display data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoInfo {
    pub id: RepoId,
    pub owner_login: String,
    pub name: String,
    /// Short name, such as `main`.
    pub default_branch: String,
    pub archived: bool,
    pub locked: bool,
    /// When enabled, `refs/gh/queue/*` is read-only through the API.
    pub merge_queue_enabled: bool,
}

pub trait RepoDirectory {
    fn get(&self, repo: RepoId) -> impl Future<Output = Option<RepoInfo>> + Send + '_;
}
