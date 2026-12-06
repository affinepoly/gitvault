//! [`GistRefs`] over `gitvault-core`'s `UpdateRefService`: gist commits take
//! the one ref write path (authorize, rules, name guards, hooks, CAS,
//! history + outbox). Gists have no protections or rulesets; the stores
//! passed in are expected to be empty for gist repositories.

use gitvault_core::auth::{Action, Authorizer, Decision, Principal};
use gitvault_core::error::{ErrorKind, GitError, ServiceError};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{
    PreReceiveHooks, ProtectionStore, ReconcileQueue, RefReader, RefStore, RulesetStore, Transactional,
};
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_core::service::UpdateRefService;

use crate::ports::{GistRefs, RefWriteError};

/// The zero oid for a ref that does not exist yet.
fn zero_like(new: &Oid) -> Oid {
    Oid::new(&"0".repeat(new.as_str().len())).expect("zero oid is valid")
}

/// The pieces `UpdateRefService` borrows, owned here.
pub struct CoreGistRefs<R, T, Q, A, P, H, S> {
    pub refs: R,
    pub tx: T,
    pub reconcile: Q,
    pub authz: A,
    pub protections: P,
    pub hooks: H,
    pub rulesets: S,
}

impl<R, T, Q, A, P, H, S> GistRefs for CoreGistRefs<R, T, Q, A, P, H, S>
where
    R: RefStore + RefReader + Send + Sync,
    T: Transactional + Send + Sync,
    Q: ReconcileQueue + Send + Sync,
    A: Authorizer,
    P: ProtectionStore + Send + Sync,
    H: PreReceiveHooks + Send + Sync,
    S: RulesetStore + Send + Sync,
{
    async fn head(&self, repo: RepoId, branch: &str) -> Result<Option<Oid>, RefWriteError> {
        let name = RefName::new(&format!("refs/heads/{branch}")).map_err(|e| RefWriteError::Rejected(e.to_string()))?;
        self.refs.current(repo, &name).await.map_err(git_error)
    }

    async fn advance(
        &self,
        principal: &Principal,
        repo: RepoId,
        branch: &str,
        expected: Option<&Oid>,
        new: &Oid,
    ) -> Result<(), RefWriteError> {
        let name = RefName::new(&format!("refs/heads/{branch}")).map_err(|e| RefWriteError::Rejected(e.to_string()))?;
        let old = expected.cloned().unwrap_or_else(|| zero_like(new));
        let cmd = UpdateRef::new(repo, name, old, new.clone()).map_err(|e| RefWriteError::Rejected(e.to_string()))?;
        let service = UpdateRefService {
            refs: &self.refs,
            tx: &self.tx,
            reconcile: &self.reconcile,
            authz: &self.authz,
            protections: &self.protections,
            hooks: &self.hooks,
            rulesets: &self.rulesets,
            status_checks: &gitvault_core::memory::FailClosedStatusChecks,
        };
        match service.update_ref(principal, cmd).await {
            Ok(_) => Ok(()),
            Err(e) => Err(service_error(&e)),
        }
    }
}

fn git_error(e: GitError) -> RefWriteError {
    match e {
        GitError::RefMoved { .. } => RefWriteError::Moved,
        other => RefWriteError::Unavailable(format!("{other:?}")),
    }
}

fn service_error(e: &ServiceError) -> RefWriteError {
    match e.kind() {
        ErrorKind::Conflict => RefWriteError::Moved,
        ErrorKind::Client | ErrorKind::NotFound => RefWriteError::Rejected(format!("{e:?}")),
        ErrorKind::Retryable | ErrorKind::Internal => RefWriteError::Unavailable(format!("{e:?}")),
    }
}

/// Who owns the gist stored under a repository id. Synchronous because the
/// core `Authorizer` is.
pub trait GistOwnerIndex: Send + Sync {
    /// `Some(owner)` for a gist repository, `None` for an unknown id.
    fn owner(&self, repo: RepoId) -> Option<Option<u64>>;
}

/// The `Authorizer` for gist repositories: `WriteRef` and `ReadRefs` for the
/// gist's owner (`:gist_editor` has already been checked by the domain;
/// this keeps the ref write path's own authorization step meaningful).
/// Installations and every other action are denied.
pub struct GistRefAuthorizer<I>(pub I);

impl<I: GistOwnerIndex> Authorizer for GistRefAuthorizer<I> {
    fn decide(&self, principal: &Principal, action: Action, repo: RepoId) -> Decision {
        let user = match principal {
            Principal::Actor { id, .. } => *id,
            _ => return Decision::Deny,
        };
        if !matches!(action, Action::WriteRef | Action::ReadRefs) {
            return Decision::Deny;
        }
        match self.0.owner(repo) {
            Some(Some(owner)) if owner == user => Decision::Allow,
            _ => Decision::Deny,
        }
    }
}
