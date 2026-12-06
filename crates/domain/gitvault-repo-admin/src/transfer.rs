//! Repository transfers: the `RepositoryTransfer` validations
//! (packages/repositories/app/models/repository_transfer.rb:25-53) and the
//! choice between a transfer request and an immediate transfer
//! (`Platform::Mutations::TransferRepository`,
//! app/platform/mutations/transfer_repository.rb). Moving the repository is
//! the [`TransferExecutor`] port.

use std::future::Future;

use gitvault_core::error::StorageError;
use gitvault_repos::{Account, FieldError, RepoStore, Repository, StoreError, Visibility};

use crate::fork::to_sentence;

/// `Repository::NAME_MAX_LENGTH`.
pub const NAME_MAX_LENGTH: usize = 100;

/// Facts from the authorization, abuse and policy systems.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TransferFacts {
    /// `repository.can_transfer_ownership?` and no repository ruleset blocks it.
    pub can_transfer_ownership: bool,
    /// `RulesEngine::RepositoryActionEvaluator.can_transfer_repository?`.
    pub policies_allow: bool,
    /// `resources.administration.writable_by?(requester)`.
    pub requester_can_admin: bool,
    pub requester_blocked_by_target: bool,
    /// The target is hidden from the requester or suspended
    /// (`target_owner_exists`).
    pub target_hidden: bool,
    /// `repository.owner.spammy?`.
    pub owner_spammy: bool,
    pub locked_on_migration: bool,
    /// For an organization target: `can_create_repository?(requester, visibility:)`.
    pub can_create_in_target: bool,
    /// For an internal repository: the target organization is in the same enterprise.
    pub target_in_same_enterprise: bool,
    /// The target's `owner/new_name` exists and the requester can read it.
    pub target_name_readable: bool,
    /// `RetiredNamespace` holds `target/name`.
    pub retired_namespace: bool,
    /// `target.requires_transfer_requests_from?(requester, visibility)`.
    pub requires_request: bool,
}

/// What the caller asked for.
#[derive(Clone, Debug)]
pub struct TransferRequest<'a> {
    pub repo: &'a Repository,
    pub requester: &'a Account,
    pub target: &'a Account,
    /// `new_name` as given; blank means the current name.
    pub new_name: Option<&'a str>,
    pub team_ids: Vec<u64>,
}

impl TransferRequest<'_> {
    /// `set_initial_new_name` (repository_transfer.rb:241).
    pub fn effective_name(&self) -> String {
        match self.new_name {
            Some(n) if !n.trim().is_empty() => n.to_owned(),
            _ => self.repo.name.clone(),
        }
    }
}

/// `target.has_forked?(repository)`: the target owns a repository in the network.
pub async fn target_has_fork<S: RepoStore>(store: &S, repo: &Repository, target: &Account) -> Result<bool, StoreError> {
    Ok(store.list_by_owner(target.id).await?.iter().any(|r| r.active && r.network_id == repo.network_id))
}

/// The validations in declaration order. `has_fork` is
/// [`target_has_fork`]; `root_nwo` is the network root's `owner/name`.
pub fn validate(req: &TransferRequest<'_>, facts: &TransferFacts, has_fork: bool, root_nwo: &str) -> Vec<FieldError> {
    let mut errs = Vec::new();
    let repo = req.repo;
    let target = req.target;
    let new_name = req.effective_name();
    if new_name.chars().count() > NAME_MAX_LENGTH {
        errs.push(FieldError::new("new_name", format!("is too long (maximum is {NAME_MAX_LENGTH} characters)")));
    }
    // repository_can_be_transferred (:249)
    if !facts.can_transfer_ownership {
        errs.push(FieldError::new("repository", "can't be transferred"));
    }
    if !facts.policies_allow {
        errs.push(FieldError::new("base", "Repository policies are preventing this repository from being transferred."));
    }
    // internal_repository_must_stay_in_enterprise (:261)
    if repo.visibility == Visibility::Internal && (!target.is_org() || !facts.target_in_same_enterprise) {
        errs.push(FieldError::new("base", "Internal repositories can only be transferred to an organization in the enterprise"));
    }
    // requester_can_admin_repository (:268)
    if !facts.requester_can_admin {
        errs.push(FieldError::new("base", format!("{} can't administer this repository", req.requester.login)));
    }
    // requester_is_not_blocked_by_target (:275)
    if facts.requester_blocked_by_target {
        errs.push(FieldError::new("base", "You can't perform that action at this time"));
    }
    // target_owner_exists (:364)
    if facts.target_hidden {
        errs.push(FieldError::new("base", format!("Cannot find new owner '{}'", target.login)));
    }
    // original_and_target_owners_are_different (:282)
    if repo.owner_id == target.id {
        errs.push(FieldError::new("base", "Repositories cannot be transferred to the original owner"));
    }
    // target_repo_does_not_exist (:401), only while valid so far
    if errs.is_empty() && facts.target_name_readable {
        errs.push(FieldError::new("base", format!("{}/{} already exists", target.login, new_name)));
    }
    // target_has_no_conflicting_fork (:306), users only
    if errs.is_empty() && !target.is_org() && has_fork {
        errs.push(FieldError::new("base", format!("{} already has a repository in the {root_nwo} network", target.login)));
    }
    // repo_owner_is_not_spammy (:348)
    if facts.owner_spammy {
        errs.push(FieldError::new("base", "Repository transfers not available for this account"));
    }
    // repo_not_locked_on_migration (:357)
    if facts.locked_on_migration {
        errs.push(FieldError::new("repository", "is locked for migration"));
    }
    // permission_on_new_org_repo (:371)
    if target.is_org() && !facts.can_create_in_target {
        errs.push(FieldError::new(
            "base",
            format!("You don\u{2019}t have the permission to create {} repositories on {}", repo.visibility.as_str(), target.login),
        ));
    }
    // from_org_to_self (:289)
    let from_org_to_stranger = repo.owner_kind == gitvault_repos::AccountKind::Organization && !target.is_org() && target.id != req.requester.id;
    if repo.visibility != Visibility::Internal && from_org_to_stranger {
        errs.push(FieldError::new("base", "You can only transfer a repository from an organization to yourself at this time"));
    }
    // ensure_not_retired_namespace (:476)
    if facts.retired_namespace {
        errs.push(FieldError::new("repository", format!("name {}/{} has been retired and cannot be reused", target.login, repo.name)));
    }
    errs
}

/// The 422 message: `full_messages.to_sentence` (transfer_repository.rb `Errors::Unprocessable`).
pub fn error_sentence(errs: &[FieldError]) -> String {
    to_sentence(&errs.iter().map(FieldError::full_message).collect::<Vec<_>>())
}

/// Performs the move. Legacy runs it asynchronously after answering 202.
pub trait TransferExecutor: Send + Sync {
    /// Whether [`TransferExecutor::start_request`] can deliver a request
    /// the target accepts. Without it, a transfer that needs one is refused
    /// with [`TransferError::RequestUnsupported`].
    fn supports_requests(&self) -> bool {
        true
    }
    /// `RepositoryTransfer.start`: a request the target must accept (mail).
    fn start_request<'a>(&'a self, repo: &'a Repository, target: &'a Account, requester: &'a Account) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
    /// `RepositoryTransfer.transfer_immediately` (`async_transfer_ownership_to`).
    fn transfer_now<'a>(
        &'a self,
        repo: &'a Repository,
        target: &'a Account,
        requester: &'a Account,
        team_ids: &'a [u64],
        new_name: &'a str,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferOutcome {
    Requested,
    Transferring,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferError {
    Invalid(Vec<FieldError>),
    /// The transfer needs a request the target accepts, and the executor
    /// cannot deliver one.
    RequestUnsupported,
    Storage(StorageError),
}

/// Validates, then starts a request or the transfer.
pub async fn transfer<S: RepoStore, X: TransferExecutor>(
    store: &S,
    exec: &X,
    req: TransferRequest<'_>,
    facts: &TransferFacts,
) -> Result<TransferOutcome, TransferError> {
    let to_storage = |e: StoreError| {
        TransferError::Storage(match e {
            StoreError::Unavailable(_) => StorageError::Unavailable,
            other => StorageError::Other(format!("{other:?}")),
        })
    };
    let has_fork = target_has_fork(store, req.repo, req.target).await.map_err(to_storage)?;
    let root = gitvault_repos::service::root(store, req.repo).await.map_err(to_storage)?;
    let errs = validate(&req, facts, has_fork, &root.name_with_owner());
    if !errs.is_empty() {
        return Err(TransferError::Invalid(errs));
    }
    if facts.requires_request {
        if !exec.supports_requests() {
            return Err(TransferError::RequestUnsupported);
        }
        exec.start_request(req.repo, req.target, req.requester).await.map_err(TransferError::Storage)?;
        Ok(TransferOutcome::Requested)
    } else {
        let name = req.effective_name();
        exec.transfer_now(req.repo, req.target, req.requester, &req.team_ids, &name).await.map_err(TransferError::Storage)?;
        Ok(TransferOutcome::Transferring)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_repos::AccountKind;

    fn ok_facts() -> TransferFacts {
        TransferFacts { can_transfer_ownership: true, policies_allow: true, requester_can_admin: true, can_create_in_target: true, ..Default::default() }
    }

    #[test]
    fn messages() {
        let repo = crate::invitation::tests::repo(AccountKind::Organization);
        let me = Account::user(7, "bob");
        let stranger = Account::user(8, "eve");
        let req = TransferRequest { repo: &repo, requester: &me, target: &stranger, new_name: None, team_ids: vec![] };
        assert_eq!(
            error_sentence(&validate(&req, &ok_facts(), false, "acme/app")),
            "You can only transfer a repository from an organization to yourself at this time"
        );
        let f = TransferFacts { requester_can_admin: false, ..ok_facts() };
        let req = TransferRequest { target: &me, ..req };
        assert_eq!(error_sentence(&validate(&req, &f, false, "acme/app")), "bob can't administer this repository");
        assert_eq!(error_sentence(&validate(&req, &ok_facts(), true, "acme/app")), "bob already has a repository in the acme/app network");
        let owner = Account::org(100, "acme");
        let req = TransferRequest { target: &owner, ..req };
        assert_eq!(error_sentence(&validate(&req, &ok_facts(), false, "acme/app")), "Repositories cannot be transferred to the original owner");
    }
}
