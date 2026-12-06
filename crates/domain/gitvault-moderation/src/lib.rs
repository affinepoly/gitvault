//! Safety controls, ported from legacy `packages/community_and_safety`.
//!
//! - [`block`]: a block (`IgnoredUser`), its validations and their exact
//!   messages, labels and durations (`ignored_user.rb`).
//! - [`blocks`]: the block queries other domains call (`blocking?`,
//!   `blocked_by?`, `owner_blocking?`) and block/unblock
//!   (`user/ignore_dependency.rb`, `repository/ignore_dependency.rb`).
//! - [`rules`]: what a blocked user may not do, one function per legacy
//!   enforcement site, each with its citation and message.
//! - [`interaction`]: interaction limits (repository, organization, user),
//!   their expiry options, the "may this actor interact here" decision and
//!   the legacy messages (`repository_interaction_ability.rb`,
//!   `interaction_limits/set_interaction_limit.rb`,
//!   `user/interaction_ability.rb`, `interaction_ban_validation.rb`).
//! - [`spam`]: how spammy accounts are hidden (`filter_spam_for`,
//!   `not_spammy`, `read_spammy_state`, `avoid?`).
//! - [`report`]: abuse report reasons and minimize classifiers as data.
//! - [`ports`], [`memory`]: storage and directory ports, in-memory adapters.
//! - [`time`]: calendar arithmetic for expiries and Rails
//!   `distance_of_time_in_words`.

pub mod block;
pub mod blocks;
pub mod interaction;
pub mod memory;
pub mod ports;
pub mod report;
pub mod rules;
pub mod spam;
pub mod time;

/// A user or organization id (`users.id`; organizations are users in legacy).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AccountId(pub u64);

/// `repositories.id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoId(pub u64);

/// Seconds since the Unix epoch, UTC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Timestamp(pub i64);

/// Legacy `users.type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccountKind {
    User,
    Organization,
    Bot,
    Mannequin,
}

/// What the moderation rules need to know about an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: AccountId,
    pub login: String,
    /// Profile name; used in one block message (`ignored_user.rb:226`).
    pub name: Option<String>,
    pub kind: AccountKind,
    pub spammy: bool,
    pub suspended: bool,
    pub site_admin: bool,
    pub enterprise_managed: bool,
    /// `must_verify_email?`.
    pub must_verify_email: bool,
    pub created_at: Timestamp,
}

impl Account {
    pub fn new(id: u64, login: impl Into<String>, kind: AccountKind) -> Self {
        Self {
            id: AccountId(id),
            login: login.into(),
            name: None,
            kind,
            spammy: false,
            suspended: false,
            site_admin: false,
            enterprise_managed: false,
            must_verify_email: false,
            created_at: Timestamp(0),
        }
    }

    /// Legacy `user?`: `type == "User"` (bots and mannequins are not).
    pub fn is_user(&self) -> bool {
        self.kind == AccountKind::User
    }

    pub fn is_organization(&self) -> bool {
        self.kind == AccountKind::Organization
    }

    /// `bad_actor?` (ignore_dependency.rb:138-147): spammy, or suspended
    /// unless enterprise managed.
    pub fn is_bad_actor(&self) -> bool {
        if self.spammy {
            return true;
        }
        if self.enterprise_managed {
            return false;
        }
        self.suspended
    }
}

/// Deployment switches the rules read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// `GitVault.interaction_limits_enabled?` (`!enterprise?`, config.rb:6493).
    pub interaction_limits_enabled: bool,
    /// `GitVault.spamminess_check_enabled?` (`!single_or_multi_tenant_enterprise?`,
    /// config.rb:4607).
    pub spamminess_check_enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { interaction_limits_enabled: true, spamminess_check_enabled: true }
    }
}
