//! In-memory adapters for tests.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;

use gitvault_core::error::StorageError;

use crate::block::Block;
use crate::interaction::{InteractionLimit, LimitTarget};
use crate::ports::{BlockStore, Directory, InteractionLimitStore, OrgRelation};
use crate::{Account, AccountId, Timestamp};

#[derive(Default)]
pub struct MemBlocks {
    rows: Mutex<BTreeMap<u64, Block>>,
    next: Mutex<u64>,
}

impl MemBlocks {
    pub fn all(&self) -> Vec<Block> {
        self.rows.lock().unwrap().values().cloned().collect()
    }
}

impl BlockStore for MemBlocks {
    async fn insert(&self, mut block: Block) -> Result<Block, StorageError> {
        let mut rows = self.rows.lock().unwrap();
        let now = block.created_at;
        if rows.values().any(|b| b.blocker == block.blocker && b.blocked == block.blocked && b.is_active(now)) {
            return Err(StorageError::Conflict { table: "ignored_users" });
        }
        // An expired row for the pair is replaced.
        rows.retain(|_, b| !(b.blocker == block.blocker && b.blocked == block.blocked));
        let mut next = self.next.lock().unwrap();
        *next += 1;
        block.id = *next;
        rows.insert(block.id, block.clone());
        Ok(block)
    }

    async fn remove(&self, blocker: AccountId, blocked: AccountId) -> Result<bool, StorageError> {
        let mut rows = self.rows.lock().unwrap();
        let before = rows.len();
        rows.retain(|_, b| !(b.blocker == blocker && b.blocked == blocked));
        Ok(rows.len() != before)
    }

    async fn get(&self, blocker: AccountId, blocked: AccountId, now: Timestamp) -> Result<Option<Block>, StorageError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .values()
            .find(|b| b.blocker == blocker && b.blocked == blocked && b.is_active(now))
            .cloned())
    }

    async fn blocked_by(&self, blocker: AccountId, now: Timestamp) -> Result<Vec<Block>, StorageError> {
        Ok(self.rows.lock().unwrap().values().filter(|b| b.blocker == blocker && b.is_active(now)).cloned().collect())
    }

    async fn blockers_of(&self, blocked: AccountId, now: Timestamp) -> Result<Vec<Block>, StorageError> {
        Ok(self.rows.lock().unwrap().values().filter(|b| b.blocked == blocked && b.is_active(now)).cloned().collect())
    }
}

#[derive(Default)]
pub struct MemLimits {
    limits: Mutex<HashMap<LimitTarget, InteractionLimit>>,
    bans: Mutex<HashMap<AccountId, Timestamp>>,
}

impl InteractionLimitStore for MemLimits {
    async fn get(&self, target: LimitTarget, now: Timestamp) -> Result<Option<InteractionLimit>, StorageError> {
        Ok(self.limits.lock().unwrap().get(&target).filter(|l| l.expires_at > now).copied())
    }

    async fn put(&self, limit: InteractionLimit) -> Result<(), StorageError> {
        self.limits.lock().unwrap().insert(limit.target, limit);
        Ok(())
    }

    async fn remove(&self, target: LimitTarget) -> Result<(), StorageError> {
        self.limits.lock().unwrap().remove(&target);
        Ok(())
    }

    async fn user_ban(&self, user: AccountId, now: Timestamp) -> Result<Option<Timestamp>, StorageError> {
        Ok(self.bans.lock().unwrap().get(&user).filter(|e| **e > now).copied())
    }

    async fn set_user_ban(&self, user: AccountId, expires_at: Option<Timestamp>) -> Result<(), StorageError> {
        let mut bans = self.bans.lock().unwrap();
        match expires_at {
            Some(e) => bans.insert(user, e),
            None => bans.remove(&user),
        };
        Ok(())
    }
}

#[derive(Default)]
pub struct MemDirectory {
    pub accounts: Mutex<HashMap<AccountId, Account>>,
    pub members: Mutex<HashSet<(AccountId, AccountId)>>,
    pub billing_managers: Mutex<HashSet<(AccountId, AccountId)>>,
}

impl MemDirectory {
    pub fn add(&self, a: Account) {
        self.accounts.lock().unwrap().insert(a.id, a);
    }

    pub fn add_member(&self, org: u64, user: u64) {
        self.members.lock().unwrap().insert((AccountId(org), AccountId(user)));
    }

    pub fn add_billing_manager(&self, org: u64, user: u64) {
        self.billing_managers.lock().unwrap().insert((AccountId(org), AccountId(user)));
    }
}

impl Directory for MemDirectory {
    async fn account(&self, id: AccountId) -> Result<Option<Account>, StorageError> {
        Ok(self.accounts.lock().unwrap().get(&id).cloned())
    }

    async fn account_by_login<'a>(&'a self, login: &'a str) -> Result<Option<Account>, StorageError> {
        Ok(self.accounts.lock().unwrap().values().find(|a| a.login.eq_ignore_ascii_case(login)).cloned())
    }

    async fn org_relation(&self, org: AccountId, user: AccountId) -> Result<OrgRelation, StorageError> {
        Ok(OrgRelation {
            member: self.members.lock().unwrap().contains(&(org, user)),
            billing_manager: self.billing_managers.lock().unwrap().contains(&(org, user)),
        })
    }
}
