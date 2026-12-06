//! Forks: the checks of `ForkRepositoryOrchestration#can_fork_repository?`
//! (packages/repositories/app/models/fork_repository_orchestration.rb:19),
//! the fork name (`Platform::Loaders::NewForkName`,
//! app/platform/loaders/new_fork_name.rb) and the messages of
//! `Repository::ForkerMethods.message_from_reason` (forker_methods.rb:96).
//!
//! The fork row and its network come from `gitvault_repos::service::fork`;
//! copying git objects is the [`ForkCloner`] port.

use std::future::Future;

use gitvault_core::error::StorageError;
use gitvault_repos::service::{self, CreateError};
use gitvault_repos::{Account, FieldError, RepoStore, Repository, StoreError, Visibility};

use crate::events::{AdminEvent, AdminEvents};

/// Why a fork was refused (`set_fork_error(reason:)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForkReason {
    SpammyUser,
    ForkOfInternal,
    /// No message in legacy: the endpoint ends in a 404.
    Disabled,
    Policy,
    DeletedOwner,
    Account,
    /// No message in legacy: the endpoint ends in a 404.
    Locked,
    Limited,
    TooManyRequests,
    /// Validation of the new repository failed.
    Invalid(Vec<FieldError>),
}

impl ForkReason {
    /// `message_from_reason` (forker_methods.rb:96-135). `None` where legacy
    /// has no branch.
    pub fn message(&self) -> Option<String> {
        Some(match self {
            Self::SpammyUser => "You cannot fork this repository at this time".into(),
            Self::ForkOfInternal => "Forks of internal repositories cannot be forked again.".into(),
            Self::Policy => "You cannot fork this repository to the selected destination due to a policy.".into(),
            Self::DeletedOwner => "The owner of this fork is deleted.".into(),
            Self::Account => "You can't fork this repository at this time.".into(),
            Self::Limited => "Owner over repository limit.".into(),
            Self::TooManyRequests => "Too many requests. Please try again later.".into(),
            // `build_message_from_hash` (forker_methods.rb:137).
            Self::Invalid(errs) => to_sentence(&errs.iter().map(FieldError::full_message).collect::<Vec<_>>()),
            Self::Disabled | Self::Locked => return None,
        })
    }
}

/// ActiveSupport `Array#to_sentence`.
pub fn to_sentence(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [init @ .., last] => format!("{}, and {last}", init.join(", ")),
    }
}

/// Facts the orchestration reads from other systems.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForkFacts {
    pub forker_spammy: bool,
    /// `parent_repository.forking_disabled?`.
    pub forking_disabled: bool,
    /// The enterprise and owner fork policies (`violating_enterprise_policy?`,
    /// `owner.fork_allowed?`, and for an organization `can_create_repository?`)
    /// all allow it.
    pub policy_allows: bool,
    pub owner_deleted: bool,
    /// `forker.can_fork?(parent, owner)`.
    pub forker_can_fork: bool,
    /// `RepositoryLimit#hard_limited?` for the owner.
    pub owner_hard_limited: bool,
    /// Active fork orchestrations on the network reached `CONCURRENCY_LIMIT`.
    pub concurrency_limited: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForkOutcome {
    Created(Repository),
    /// The owner already has a repository in the network (reason `:exists`):
    /// legacy answers with that repository.
    Exists(Repository),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForkError {
    Refused(ForkReason),
    Storage(StorageError),
}

fn store_err(e: StoreError) -> ForkError {
    ForkError::Storage(match e {
        StoreError::Unavailable(_) => StorageError::Unavailable,
        other => StorageError::Other(format!("{other:?}")),
    })
}

/// Copies the parent's git data into the fork (`clone_fork`,
/// network_dependency.rb:620). Legacy runs it in a job after answering 202.
pub trait ForkCloner: Send + Sync {
    fn enqueue_clone<'a>(&'a self, parent: &'a Repository, fork: &'a Repository, default_branch_only: bool) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// Ruby `String#succ` for ASCII strings.
pub fn ruby_succ(s: &str) -> String {
    let mut b: Vec<u8> = s.as_bytes().to_vec();
    let alnum: Vec<usize> = (0..b.len()).filter(|i| b[*i].is_ascii_alphanumeric()).collect();
    if alnum.is_empty() {
        // Increment the last byte.
        if let Some(last) = b.last_mut() {
            *last = last.wrapping_add(1);
        }
        return String::from_utf8_lossy(&b).into_owned();
    }
    for &i in alnum.iter().rev() {
        let (next, carry) = match b[i] {
            b'z' => (b'a', true),
            b'Z' => (b'A', true),
            b'9' => (b'0', true),
            c => (c + 1, false),
        };
        b[i] = next;
        if !carry {
            return String::from_utf8_lossy(&b).into_owned();
        }
    }
    let first = alnum[0];
    let ins = match b[first] {
        b'a' => b'a',
        b'A' => b'A',
        _ => b'1',
    };
    b.insert(first, ins);
    String::from_utf8_lossy(&b).into_owned()
}

/// `NewForkName.load(owner, name)`: the name, or with `-1` appended (unless
/// it already ends in `-<digits>`) and then `succ`ed until free.
pub fn new_fork_name(candidate: &str, taken: &[String]) -> String {
    let is_taken = |n: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(n));
    let mut name = candidate.to_owned();
    if is_taken(&name) {
        let has_suffix = name.rsplit_once('-').is_some_and(|(_, d)| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()));
        if !has_suffix {
            name.push_str("-1");
        }
        while is_taken(&name) {
            name = ruby_succ(&name);
        }
    }
    name
}

/// `find_fork_in_network_for_user` (network_dependency.rb:481): the parent
/// itself when the owner owns it, else the owner's repository in the network.
async fn existing_fork<S: RepoStore>(store: &S, parent: &Repository, owner: &Account) -> Result<Option<Repository>, StoreError> {
    if parent.owner_id == owner.id {
        return Ok(Some(parent.clone()));
    }
    Ok(store.list_by_owner(owner.id).await?.into_iter().find(|r| r.active && r.network_id == parent.network_id))
}

/// The fork request.
#[derive(Clone, Debug)]
pub struct ForkRequest<'a> {
    pub parent: &'a Repository,
    /// The account that will own the fork (an organization or the forker).
    pub owner: &'a Account,
    pub name: Option<&'a str>,
    pub default_branch_only: bool,
}

/// `Repository#fork` (network_dependency.rb:532) with the orchestration
/// checks in order. Creates the row, then enqueues the git copy.
pub async fn fork<S: RepoStore, C: ForkCloner, E: AdminEvents>(
    store: &S,
    cloner: &C,
    events: &E,
    req: ForkRequest<'_>,
    facts: &ForkFacts,
    now: i64,
) -> Result<ForkOutcome, ForkError> {
    let parent = req.parent;
    let refuse = |r| Err(ForkError::Refused(r));
    if facts.forker_spammy {
        return refuse(ForkReason::SpammyUser);
    }
    // `internal_fork?`: an internal repository that is itself a fork.
    if parent.visibility == Visibility::Internal && parent.is_fork() {
        return refuse(ForkReason::ForkOfInternal);
    }
    if facts.forking_disabled {
        return refuse(ForkReason::Disabled);
    }
    if !facts.policy_allows {
        return refuse(ForkReason::Policy);
    }
    if facts.owner_deleted {
        return refuse(ForkReason::DeletedOwner);
    }
    if let Some(existing) = existing_fork(store, parent, req.owner).await.map_err(store_err)? {
        return Ok(ForkOutcome::Exists(existing));
    }
    if !facts.forker_can_fork {
        return refuse(ForkReason::Account);
    }
    if parent.locked {
        return refuse(ForkReason::Locked);
    }
    if facts.owner_hard_limited {
        return refuse(ForkReason::Limited);
    }
    if facts.concurrency_limited {
        return refuse(ForkReason::TooManyRequests);
    }
    let name = match req.name {
        Some(n) => n.to_owned(),
        None => {
            let taken: Vec<String> = store.list_by_owner(req.owner.id).await.map_err(store_err)?.into_iter().map(|r| r.name).collect();
            new_fork_name(&parent.name, &taken)
        }
    };
    let mut repo = match service::fork(store, parent, req.owner, Some(&name), now).await {
        Ok(r) => r,
        Err(CreateError::Invalid(errs)) => return refuse(ForkReason::Invalid(errs)),
        Err(CreateError::Rejected(m)) => return refuse(ForkReason::Invalid(vec![FieldError::new("base", m)])),
        Err(CreateError::Store(e)) => return Err(store_err(e)),
    };
    // `build_new_repository` (forker_methods.rb:12): forks start without issues.
    repo.has_issues = false;
    store.update(repo.clone()).await.map_err(store_err)?;
    cloner.enqueue_clone(parent, &repo, req.default_branch_only).await.map_err(ForkError::Storage)?;
    events.emit(AdminEvent::Forked { parent: parent.id, fork: repo.id });
    Ok(ForkOutcome::Created(repo))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{RecordingCloner, RecordingEvents};
    use gitvault_repos::{AccountKind, MemRepoStore, NetworkId};

    fn parent() -> Repository {
        let mut r = crate::invitation::tests::repo(AccountKind::User);
        r.visibility = Visibility::Public;
        r
    }

    fn facts() -> ForkFacts {
        ForkFacts { policy_allows: true, forker_can_fork: true, ..ForkFacts::default() }
    }

    #[test]
    fn names_and_succ() {
        assert_eq!(ruby_succ("az"), "ba");
        assert_eq!(ruby_succ("app-9"), "apq-0");
        assert_eq!(ruby_succ("zz"), "aaa");
        assert_eq!(new_fork_name("app", &[]), "app");
        assert_eq!(new_fork_name("app", &["APP".into()]), "app-1");
        assert_eq!(new_fork_name("app", &["app".into(), "app-1".into()]), "app-2");
        assert_eq!(new_fork_name("app-3", &["app-3".into()]), "app-4");
    }

    #[tokio::test]
    async fn fork_creates_row_in_network_then_reports_exists() {
        let store = MemRepoStore::new();
        let p = parent();
        store.put(p.clone());
        let (c, e) = (RecordingCloner::default(), RecordingEvents::default());
        let bob = Account::user(7, "bob");
        let req = ForkRequest { parent: &p, owner: &bob, name: None, default_branch_only: false };
        let ForkOutcome::Created(f) = fork(&store, &c, &e, req.clone(), &facts(), 5).await.unwrap() else { panic!() };
        assert_eq!((f.parent_id, f.network_id, f.owner_login.as_str(), f.has_issues), (Some(p.id), NetworkId(1), "bob", false));
        assert_eq!(c.clones(), vec![(p.id, f.id, false)]);
        assert_eq!(fork(&store, &c, &e, req, &facts(), 6).await.unwrap(), ForkOutcome::Exists(f));
    }

    #[tokio::test]
    async fn refusals_in_order() {
        let store = MemRepoStore::new();
        let p = parent();
        let (c, e) = (RecordingCloner::default(), RecordingEvents::default());
        let bob = Account::user(7, "bob");
        let req = ForkRequest { parent: &p, owner: &bob, name: None, default_branch_only: false };
        let f = ForkFacts { forking_disabled: true, forker_spammy: true, ..facts() };
        assert_eq!(fork(&store, &c, &e, req.clone(), &f, 0).await, Err(ForkError::Refused(ForkReason::SpammyUser)));
        let f = ForkFacts { forking_disabled: true, ..facts() };
        let err = fork(&store, &c, &e, req, &f, 0).await.unwrap_err();
        assert_eq!(err, ForkError::Refused(ForkReason::Disabled));
        assert_eq!(ForkReason::Disabled.message(), None);
        assert_eq!(to_sentence(&["a".into(), "b".into(), "c".into()]), "a, b, and c");
    }
}
