//! Storage and directory ports. Expiry filtering is the store's job: reads
//! take `now` and return only active rows.

use std::future::Future;

use gitvault_core::error::StorageError;

use crate::block::Block;
use crate::interaction::{InteractionLimit, LimitTarget};
use crate::{Account, AccountId, Timestamp};

/// `ignored_users` (owned by the users cluster in legacy).
pub trait BlockStore: Send + Sync {
    /// Inserts a block and assigns its id. `Conflict { table: "ignored_users" }`
    /// if an active block for the pair exists.
    fn insert(&self, block: Block) -> impl Future<Output = Result<Block, StorageError>> + Send + '_;

    /// Deletes the pair's block (`find_by(ignored:)` then `destroy`,
    /// ignore_dependency.rb:214-218). `false` when there was none.
    fn remove(&self, blocker: AccountId, blocked: AccountId) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;

    /// The pair's active block.
    fn get(
        &self,
        blocker: AccountId,
        blocked: AccountId,
        now: Timestamp,
    ) -> impl Future<Output = Result<Option<Block>, StorageError>> + Send + '_;

    /// Active blocks set by `blocker`, oldest first (`ignored_users.id` order).
    fn blocked_by(&self, blocker: AccountId, now: Timestamp) -> impl Future<Output = Result<Vec<Block>, StorageError>> + Send + '_;

    /// Active blocks against `blocked` (`IgnoredUser.blocking(user)`).
    fn blockers_of(&self, blocked: AccountId, now: Timestamp) -> impl Future<Output = Result<Vec<Block>, StorageError>> + Send + '_;
}

/// `interaction_limits` (collab cluster in legacy).
pub trait InteractionLimitStore: Send + Sync {
    /// The target's limit, if not expired (`not_expired`: `expires_at > now`).
    fn get(
        &self,
        target: LimitTarget,
        now: Timestamp,
    ) -> impl Future<Output = Result<Option<InteractionLimit>, StorageError>> + Send + '_;

    /// Replaces the target's limit (`enable_repo_interaction_limit`).
    fn put(&self, limit: InteractionLimit) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// `disable_repo_interaction_limit`.
    fn remove(&self, target: LimitTarget) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// The user's own staff-set interaction ban expiry (`target: :user`,
    /// `restriction: :user_disallowed`), if not expired.
    fn user_ban(&self, user: AccountId, now: Timestamp) -> impl Future<Output = Result<Option<Timestamp>, StorageError>> + Send + '_;

    /// `disallow_user_interactions(expires_at:)` / `allow_user_interactions`.
    fn set_user_ban(
        &self,
        user: AccountId,
        expires_at: Option<Timestamp>,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + '_;
}

/// Accounts and organization relations, owned by the users and orgs domains.
pub trait Directory: Send + Sync {
    fn account(&self, id: AccountId) -> impl Future<Output = Result<Option<Account>, StorageError>> + Send + '_;

    /// `User.find_by_login` (case-insensitive; includes organizations).
    fn account_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<Account>, StorageError>> + Send + 'a;

    /// The user's relation to an organization.
    fn org_relation(&self, org: AccountId, user: AccountId) -> impl Future<Output = Result<OrgRelation, StorageError>> + Send + '_;
}

/// What the block rules need about a user and an organization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OrgRelation {
    /// `direct_or_team_member?`.
    pub member: bool,
    /// `billing_manager?`.
    pub billing_manager: bool,
}
