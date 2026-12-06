//! A block (legacy `IgnoredUser`, packages/community_and_safety/app/models/ignored_user.rb).
//!
//! The blocker (`ignored_by`, column `user_id`) is a user or an organization;
//! the blocked account is `ignored`. Only organizations may set an expiry.

use crate::time::{add_days, round_to_minute};
use crate::{Account, AccountId, Timestamp};

/// `VALID_BLOCK_DURATIONS_IN_DAYS` (ignored_user.rb:62), without `nil`
/// (no duration is always valid).
pub const VALID_BLOCK_DURATIONS_IN_DAYS: [i64; 4] = [1, 3, 7, 30];

/// `MAX_NOTE_LENGTH` (ignored_user.rb:31).
pub const MAX_NOTE_LENGTH: usize = 250;

/// Reason labels, stored as a bitmask in `label_bits` (ignored_user.rb:64-70).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Label {
    Spam,
    Misconduct,
    Harassment,
    Entitlement,
}

impl Label {
    pub const ALL: [Label; 4] = [Label::Spam, Label::Misconduct, Label::Harassment, Label::Entitlement];

    pub fn bit(self) -> u8 {
        match self {
            Label::Spam => 1,
            Label::Misconduct => 2,
            Label::Harassment => 4,
            Label::Entitlement => 8,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Label::Spam => "spam",
            Label::Misconduct => "misconduct",
            Label::Harassment => "harassment",
            Label::Entitlement => "entitlement",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.name() == s)
    }

    /// `labels=` (ignored_user.rb:83-90): unknown names are ignored.
    pub fn bits_from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> u8 {
        names.into_iter().filter_map(Label::parse).fold(0, |b, l| b | l.bit())
    }

    /// `labels` (ignored_user.rb:78-80), in declaration order.
    pub fn from_bits(bits: u8) -> Vec<Label> {
        Self::ALL.into_iter().filter(|l| bits & l.bit() != 0).collect()
    }
}

/// A stored block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub id: u64,
    /// `ignored_by` (`user_id`).
    pub blocker: AccountId,
    /// `ignored` (`ignored_id`).
    pub blocked: AccountId,
    /// Who created it (an org admin for org blocks).
    pub actor: Option<AccountId>,
    pub created_at: Timestamp,
    pub expires_at: Option<Timestamp>,
    pub note: Option<String>,
    pub label_bits: u8,
}

impl Block {
    /// The default scope (ignored_user.rb:51): no expiry, or an expiry after
    /// now rounded to the minute.
    pub fn is_active(&self, now: Timestamp) -> bool {
        self.expires_at.is_none_or(|e| e > round_to_minute(now))
    }

    /// `duration` (ignored_user.rb:73-75): whole days between creation and
    /// expiry, rounded.
    pub fn duration_days(&self) -> Option<i64> {
        self.expires_at.map(|e| ((e.0 - self.created_at.0) as f64 / 86_400.0).round() as i64)
    }
}

/// Content a block is attached to (`blocked_from_content`), as the
/// validations see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockedContent {
    /// `blocked_from_content.user`.
    pub author: AccountId,
    /// `blocked_from_content.repository.owner`.
    pub repo_owner: AccountId,
}

/// What a caller asks for. REST blocks are `BlockRequest::default()`
/// (user_blocking.rb:53,125).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockRequest {
    /// Days; organizations only (`block(duration:)`, ignore_dependency.rb:149-184).
    pub duration_days: Option<i64>,
    pub note: Option<String>,
    pub labels: u8,
    pub blocked_from_content: Option<BlockedContent>,
}

/// Facts about the pair that the validations read.
#[derive(Clone, Debug)]
pub struct BlockFacts<'a> {
    pub blocker: &'a Account,
    pub blocked: &'a Account,
    /// `ignored_by.direct_or_team_member?(ignored)`, for organizations.
    pub blocked_is_org_member: bool,
    /// `ignored_by.billing_manager?(ignored)`, for organizations.
    pub blocked_is_billing_manager: bool,
    /// An active block already exists (`not_already_blocking`).
    pub already_blocking: bool,
}

/// One failed validation. `full_message` is the ActiveModel full message,
/// with `HUMANIZED_ATTRIBUTES` (`ignored` = "Blocked user", `ignored_by` =
/// "Blocking user", ignored_user.rb:57-60).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockViolation {
    /// ignored_user.rb:118-122.
    NotAUser,
    /// ignored_user.rb:124-128.
    OrganizationMember,
    /// ignored_user.rb:130-134.
    BillingManager,
    /// ignored_user.rb:138-146.
    AlreadyBlocked,
    /// ignored_user.rb:148-152.
    Yourself,
    /// ignored_user.rb:156-160.
    BlockerSpammy,
    /// ignored_user.rb:162-166.
    UnverifiedEmail,
    /// ignored_user.rb:168-172.
    TimeLimitedByUser,
    /// ignored_user.rb:174-178.
    NotificationByUser,
    /// ignored_user.rb:214-218.
    ContentNotByBlocked,
    /// ignored_user.rb:220-224; carries `ignored_by.name`.
    ContentNotInBlockerRepo { blocker_name: Option<String> },
    /// ignored_user.rb:230-232.
    InvalidDuration,
    /// `validates :note, length: { maximum: 250 }` (ignored_user.rb:32).
    NoteTooLong,
}

impl BlockViolation {
    pub fn full_message(&self) -> String {
        match self {
            Self::NotAUser => "Blocked user is not a user".into(),
            Self::OrganizationMember => "Blocked user is an organization member".into(),
            Self::BillingManager => "Blocked user is a billing manager of this organization".into(),
            Self::AlreadyBlocked => "Blocked user has already been blocked".into(),
            Self::Yourself => "Blocked user cannot be the blocking user".into(),
            Self::BlockerSpammy => "Blocking user has been flagged as spam".into(),
            Self::UnverifiedEmail => "Blocking user cannot block without a verified email".into(),
            Self::TimeLimitedByUser => "Blocking user cannot create a time-limited block".into(),
            Self::NotificationByUser => "Blocking user cannot create a block with a notification".into(),
            Self::ContentNotByBlocked => "Blocked from content must be owned by blocked user".into(),
            Self::ContentNotInBlockerRepo { blocker_name } => {
                format!("Blocked from content must be content in a {} repository", blocker_name.as_deref().unwrap_or(""))
            }
            Self::InvalidDuration => "Expires at is invalid".into(),
            Self::NoteTooLong => format!("Note is too long (maximum is {MAX_NOTE_LENGTH} characters)"),
        }
    }
}

/// The validations in declaration order (ignored_user.rb:14-32).
pub fn validate(f: &BlockFacts<'_>, req: &BlockRequest) -> Vec<BlockViolation> {
    let mut v = Vec::new();
    let org = f.blocker.is_organization();
    if !f.blocked.is_user() {
        v.push(BlockViolation::NotAUser);
    }
    if org && f.blocked_is_org_member {
        v.push(BlockViolation::OrganizationMember);
    }
    if org && f.blocked_is_billing_manager {
        v.push(BlockViolation::BillingManager);
    }
    if f.already_blocking {
        v.push(BlockViolation::AlreadyBlocked);
    }
    if f.blocker.id == f.blocked.id {
        v.push(BlockViolation::Yourself);
    }
    if f.blocker.spammy {
        v.push(BlockViolation::BlockerSpammy);
    }
    if f.blocker.must_verify_email {
        v.push(BlockViolation::UnverifiedEmail);
    }
    if req.duration_days.is_some() && !org {
        v.push(BlockViolation::TimeLimitedByUser);
    }
    if let Some(c) = req.blocked_from_content {
        if !org {
            v.push(BlockViolation::NotificationByUser);
        }
        if c.author != f.blocked.id {
            v.push(BlockViolation::ContentNotByBlocked);
        }
        if c.repo_owner != f.blocker.id {
            v.push(BlockViolation::ContentNotInBlockerRepo { blocker_name: f.blocker.name.clone() });
        }
    }
    // `duration_during_create` is computed from the expiry just set, so it is
    // the requested number of days.
    if let Some(d) = req.duration_days {
        if !VALID_BLOCK_DURATIONS_IN_DAYS.contains(&d) {
            v.push(BlockViolation::InvalidDuration);
        }
    }
    if req.note.as_ref().is_some_and(|n| n.chars().count() > MAX_NOTE_LENGTH) {
        v.push(BlockViolation::NoteTooLong);
    }
    v
}

/// `CanBlockResult` (ignore_dependency.rb:197-207): blockable, and the full
/// messages joined with ", ".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanBlock {
    pub blockable: bool,
    pub reason: String,
}

impl CanBlock {
    pub fn from_violations(v: &[BlockViolation]) -> Self {
        Self {
            blockable: v.is_empty(),
            reason: v.iter().map(BlockViolation::full_message).collect::<Vec<_>>().join(", "),
        }
    }
}

/// The expiry a duration gives (`duration.days.from_now`).
pub fn expires_at(now: Timestamp, duration_days: Option<i64>) -> Option<Timestamp> {
    duration_days.map(|d| add_days(now, d))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AccountKind;

    fn facts<'a>(a: &'a Account, b: &'a Account) -> BlockFacts<'a> {
        BlockFacts { blocker: a, blocked: b, blocked_is_org_member: false, blocked_is_billing_manager: false, already_blocking: false }
    }

    #[test]
    fn messages_in_order() {
        let mut me = Account::new(1, "me", AccountKind::User);
        me.spammy = true;
        let v = validate(&facts(&me, &me.clone()), &BlockRequest { duration_days: Some(2), ..Default::default() });
        assert_eq!(
            CanBlock::from_violations(&v).reason,
            "Blocked user cannot be the blocking user, Blocking user has been flagged as spam, \
             Blocking user cannot create a time-limited block, Expires at is invalid"
        );
    }

    #[test]
    fn org_rules() {
        let org = Account::new(1, "o", AccountKind::Organization);
        let bot = Account::new(2, "b", AccountKind::Bot);
        let mut f = facts(&org, &bot);
        f.blocked_is_org_member = true;
        f.blocked_is_billing_manager = true;
        f.already_blocking = true;
        let v = validate(&f, &BlockRequest { duration_days: Some(7), ..Default::default() });
        assert_eq!(
            v,
            [BlockViolation::NotAUser, BlockViolation::OrganizationMember, BlockViolation::BillingManager, BlockViolation::AlreadyBlocked]
        );
    }

    #[test]
    fn labels_and_activity() {
        assert_eq!(Label::bits_from_names(["spam", "nope", "harassment"]), 5);
        assert_eq!(Label::from_bits(5), [Label::Spam, Label::Harassment]);
        let b = Block {
            id: 1,
            blocker: AccountId(1),
            blocked: AccountId(2),
            actor: None,
            created_at: Timestamp(0),
            expires_at: Some(Timestamp(3 * 86_400)),
            note: None,
            label_bits: 0,
        };
        assert_eq!(b.duration_days(), Some(3));
        assert!(b.is_active(Timestamp(3 * 86_400 - 31)));
        assert!(!b.is_active(Timestamp(3 * 86_400 - 30)));
    }
}
