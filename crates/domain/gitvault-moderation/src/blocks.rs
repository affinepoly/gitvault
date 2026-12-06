//! Block queries and commands (`User::IgnoreDependency`,
//! packages/community_and_safety/app/models/user/ignore_dependency.rb, and
//! `Repository::IgnoreDependency`, repository/ignore_dependency.rb).
//!
//! These are the calls other domains make: [`is_blocking`],
//! [`is_blocked_by`] and [`owner_blocking`]. [`crate::rules`] builds the
//! per-feature decisions on top of them.

use std::collections::HashMap;

use gitvault_core::error::StorageError;

use crate::block::{expires_at, validate, Block, BlockFacts, BlockRequest, BlockViolation, CanBlock};
use crate::ports::{BlockStore, Directory};
use crate::{Account, AccountId, Timestamp};

/// `blocking?(*users)` (ignore_dependency.rb:226-230): does `blocker` block
/// any of `users`? Self is ignored.
pub async fn is_blocking<S: BlockStore>(
    store: &S,
    blocker: AccountId,
    users: &[AccountId],
    now: Timestamp,
) -> Result<bool, StorageError> {
    for u in users.iter().filter(|u| **u != blocker) {
        if store.get(blocker, *u, now).await?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `blocked_by?(*users)` (ignore_dependency.rb:276-280): is `user` blocked by
/// any of `blockers`? Self is ignored.
pub async fn is_blocked_by<S: BlockStore>(
    store: &S,
    user: AccountId,
    blockers: &[AccountId],
    now: Timestamp,
) -> Result<bool, StorageError> {
    for b in blockers.iter().filter(|b| **b != user) {
        if store.get(*b, user, now).await?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `Repository#owner_blocking?(user)` (repository/ignore_dependency.rb:15-23):
/// false for anonymous and for the owner.
pub async fn owner_blocking<S: BlockStore>(
    store: &S,
    owner: AccountId,
    user: Option<AccountId>,
    now: Timestamp,
) -> Result<bool, StorageError> {
    match user {
        None => Ok(false),
        Some(u) if u == owner => Ok(false),
        Some(u) => is_blocked_by(store, u, &[owner], now).await,
    }
}

/// `blocking_or_blocked_by?(users)` (ignore_dependency.rb:247-262): for each
/// other user, whether a block exists in either direction.
pub async fn blocking_or_blocked_by<S: BlockStore>(
    store: &S,
    me: AccountId,
    others: &[AccountId],
    now: Timestamp,
) -> Result<HashMap<AccountId, bool>, StorageError> {
    let mut out = HashMap::new();
    for o in others.iter().filter(|o| **o != me) {
        let either = store.get(me, *o, now).await?.is_some() || store.get(*o, me, now).await?.is_some();
        out.insert(*o, either);
    }
    Ok(out)
}

/// `ignored_or_ignored_by_ids` (ignore_dependency.rb:291-293).
pub async fn ignored_or_ignored_by_ids<S: BlockStore>(store: &S, me: AccountId, now: Timestamp) -> Result<Vec<AccountId>, StorageError> {
    let mut ids: Vec<AccountId> = store.blocked_by(me, now).await?.into_iter().map(|b| b.blocked).collect();
    for b in store.blockers_of(me, now).await? {
        if !ids.contains(&b.blocker) {
            ids.push(b.blocker);
        }
    }
    Ok(ids)
}

async fn facts<S: BlockStore, D: Directory>(
    store: &S,
    dir: &D,
    blocker: &Account,
    blocked: &Account,
    now: Timestamp,
) -> Result<(bool, bool, bool), StorageError> {
    let rel = if blocker.is_organization() { dir.org_relation(blocker.id, blocked.id).await? } else { Default::default() };
    let already = store.get(blocker.id, blocked.id, now).await?.is_some();
    Ok((rel.member, rel.billing_manager, already))
}

/// `can_block(user)` (ignore_dependency.rb:197-207).
pub async fn can_block<S: BlockStore, D: Directory>(
    store: &S,
    dir: &D,
    blocker: &Account,
    blocked: &Account,
    req: &BlockRequest,
    now: Timestamp,
) -> Result<CanBlock, StorageError> {
    let (member, billing, already) = facts(store, dir, blocker, blocked, now).await?;
    let f = BlockFacts {
        blocker,
        blocked,
        blocked_is_org_member: member,
        blocked_is_billing_manager: billing,
        already_blocking: already,
    };
    Ok(CanBlock::from_violations(&validate(&f, req)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockError {
    Invalid(Vec<BlockViolation>),
    Storage(StorageError),
}

impl From<StorageError> for BlockError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl BlockError {
    /// The 422 message (`can_block.reason`).
    pub fn reason(&self) -> Option<String> {
        match self {
            Self::Invalid(v) => Some(CanBlock::from_violations(v).reason),
            Self::Storage(_) => None,
        }
    }
}

/// `block(user, actor:, duration:, ...)` (ignore_dependency.rb:149-184):
/// validates and inserts. A concurrent insert of the same pair is the
/// "already blocked" violation. Side effects legacy runs after commit
/// (`IgnoreUserJob`, close/minimize content, emails, feed cache, audit) are
/// the caller's.
pub async fn block<S: BlockStore, D: Directory>(
    store: &S,
    dir: &D,
    blocker: &Account,
    blocked: &Account,
    actor: AccountId,
    req: &BlockRequest,
    now: Timestamp,
) -> Result<Block, BlockError> {
    let (member, billing, already) = facts(store, dir, blocker, blocked, now).await?;
    let f = BlockFacts {
        blocker,
        blocked,
        blocked_is_org_member: member,
        blocked_is_billing_manager: billing,
        already_blocking: already,
    };
    let v = validate(&f, req);
    if !v.is_empty() {
        return Err(BlockError::Invalid(v));
    }
    let row = Block {
        id: 0,
        blocker: blocker.id,
        blocked: blocked.id,
        actor: Some(actor),
        created_at: now,
        expires_at: expires_at(now, req.duration_days),
        note: req.note.clone(),
        label_bits: req.labels,
    };
    match store.insert(row).await {
        Ok(b) => Ok(b),
        Err(StorageError::Conflict { .. }) => Err(BlockError::Invalid(vec![BlockViolation::AlreadyBlocked])),
        Err(e) => Err(e.into()),
    }
}

/// `unblock(user)` (ignore_dependency.rb:214-218). `false` if there was no block.
pub async fn unblock<S: BlockStore>(store: &S, blocker: AccountId, blocked: AccountId) -> Result<bool, StorageError> {
    store.remove(blocker, blocked).await
}

/// `ignored.not_spammy` (user_blocking.rb:16,86): the accounts `blocker`
/// blocks, oldest block first, spammy accounts left out.
pub async fn blocked_accounts<S: BlockStore, D: Directory>(
    store: &S,
    dir: &D,
    blocker: AccountId,
    now: Timestamp,
) -> Result<Vec<Account>, StorageError> {
    let mut out = Vec::new();
    for b in store.blocked_by(blocker, now).await? {
        if let Some(a) = dir.account(b.blocked).await? {
            if !a.spammy {
                out.push(a);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{MemBlocks, MemDirectory};
    use crate::AccountKind;

    #[tokio::test]
    async fn block_query_unblock() {
        let store = MemBlocks::default();
        let dir = MemDirectory::default();
        let org = Account::new(1, "org", AccountKind::Organization);
        let alice = Account::new(2, "alice", AccountKind::User);
        let mallory = Account::new(3, "mallory", AccountKind::User);
        dir.add(org.clone());
        dir.add(alice.clone());
        dir.add(mallory.clone());
        dir.add_member(1, 2);
        let now = Timestamp(1_000_000);

        let e = block(&store, &dir, &org, &alice, alice.id, &BlockRequest::default(), now).await.unwrap_err();
        assert_eq!(e.reason().unwrap(), "Blocked user is an organization member");

        let req = BlockRequest { duration_days: Some(1), ..Default::default() };
        block(&store, &dir, &org, &mallory, alice.id, &req, now).await.unwrap();
        assert!(owner_blocking(&store, org.id, Some(mallory.id), now).await.unwrap());
        assert!(!owner_blocking(&store, org.id, Some(org.id), now).await.unwrap());
        assert!(is_blocking(&store, org.id, &[alice.id, mallory.id], now).await.unwrap());
        let e = block(&store, &dir, &org, &mallory, alice.id, &req, now).await.unwrap_err();
        assert_eq!(e.reason().unwrap(), "Blocked user has already been blocked");
        // Expired a day later.
        assert!(!is_blocked_by(&store, mallory.id, &[org.id], Timestamp(now.0 + 86_400)).await.unwrap());

        assert_eq!(blocked_accounts(&store, &dir, org.id, now).await.unwrap(), std::slice::from_ref(&mallory));
        assert!(unblock(&store, org.id, mallory.id).await.unwrap());
        assert!(!unblock(&store, org.id, mallory.id).await.unwrap());

        block(&store, &dir, &alice, &mallory, alice.id, &BlockRequest::default(), now).await.unwrap();
        let m = blocking_or_blocked_by(&store, mallory.id, &[alice.id, org.id], now).await.unwrap();
        assert_eq!((m[&alice.id], m[&org.id]), (true, false));
    }
}
