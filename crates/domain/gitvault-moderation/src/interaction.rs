//! Interaction limits (legacy `RepositoryInteractionAbility`,
//! packages/community_and_safety/app/models/repository_interaction_ability.rb,
//! `InteractionLimit`, interaction_limit.rb, and
//! `InteractionLimits::SetInteractionLimit`, interaction_limits/set_interaction_limit.rb),
//! the per-user interaction ban (`User::InteractionAbility`,
//! user/interaction_ability.rb) and the create-time validation
//! (`InteractionBanValidation`, packages/pull_requests/app/models/interaction_ban_validation.rb).
//!
//! A limit is set on a repository ("local") or on its owner, a user or an
//! organization ("overall"). For a repository the owner's limit wins
//! (`Platform::Loaders::RepositoryInteractionLimit#fetch`,
//! app/platform/loaders/repository_interaction_limit.rb:36-44). Only one
//! limit is active per target.

use crate::ports::InteractionLimitStore;
use crate::time::{add_days, add_months, distance_of_time_in_words};
use crate::{AccountId, RepoId, Settings, Timestamp};
use gitvault_core::error::StorageError;

/// `INTERACTION_LIMITS` (repository_interaction_ability.rb:15) and the
/// `restriction` enum (interaction_limit.rb).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Restriction {
    /// API name `existing_users`: accounts younger than 24 hours.
    SockpuppetDisallowed,
    ContributorsOnly,
    CollaboratorsOnly,
}

impl Restriction {
    /// `interaction_limits.restriction` values (interaction_limit.rb).
    pub fn db_value(self) -> u8 {
        match self {
            Self::SockpuppetDisallowed => 0,
            Self::ContributorsOnly => 1,
            Self::CollaboratorsOnly => 2,
        }
    }

    /// The internal symbol name.
    pub fn internal_name(self) -> &'static str {
        match self {
            Self::SockpuppetDisallowed => "sockpuppet_disallowed",
            Self::ContributorsOnly => "contributors_only",
            Self::CollaboratorsOnly => "collaborators_only",
        }
    }

    /// The REST name (`interaction_ability_hash`,
    /// serializer/interaction_limits_dependency.rb:24-26).
    pub fn api_name(self) -> &'static str {
        match self {
            Self::SockpuppetDisallowed => "existing_users",
            other => other.internal_name(),
        }
    }

    /// The REST enum (`interaction-limit.json` `definitions/limit`).
    pub const API_NAMES: [&'static str; 3] = ["existing_users", "contributors_only", "collaborators_only"];
}

/// A requested limit: one of the restrictions or `:no_limit`
/// (`VALID_LIMIT_INPUTS`, set_interaction_limit.rb:7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitInput {
    Limit(Restriction),
    NoLimit,
}

impl LimitInput {
    /// `limit_name` (app/api/interaction_limits.rb:507-515): `existing_users`
    /// maps to `sockpuppet_disallowed`; any other value is taken as an
    /// internal name. `None` is "You must specify a valid limit.".
    pub fn from_api(name: &str) -> Option<Self> {
        match name {
            "existing_users" | "sockpuppet_disallowed" => Some(Self::Limit(Restriction::SockpuppetDisallowed)),
            "contributors_only" => Some(Self::Limit(Restriction::ContributorsOnly)),
            "collaborators_only" => Some(Self::Limit(Restriction::CollaboratorsOnly)),
            "no_limit" => Some(Self::NoLimit),
            _ => None,
        }
    }
}

/// `DURATION_OPTIONS` (repository_interaction_ability.rb:17-53).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Expiry {
    OneDay,
    ThreeDays,
    OneWeek,
    OneMonth,
    SixMonths,
}

impl Expiry {
    pub const ALL: [Expiry; 5] = [Expiry::OneDay, Expiry::ThreeDays, Expiry::OneWeek, Expiry::OneMonth, Expiry::SixMonths];
    /// The REST enum (`interaction-limit.json` `definitions/expiry`).
    pub const API_NAMES: [&'static str; 5] = ["one_day", "three_days", "one_week", "one_month", "six_months"];

    pub fn name(self) -> &'static str {
        Self::API_NAMES[self as usize]
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.name() == s)
    }

    /// `limit_expiry` (interaction_limits.rb:517-523): blank is `:one_day`.
    pub fn from_api(s: Option<&str>) -> Option<Self> {
        match s {
            None | Some("") => Some(Self::OneDay),
            Some(s) => Self::parse(s),
        }
    }

    /// `DURATION_OPTIONS[duration][:duration].from_now`.
    pub fn expires_at(self, now: Timestamp) -> Timestamp {
        match self {
            Self::OneDay => add_days(now, 1),
            Self::ThreeDays => add_days(now, 3),
            Self::OneWeek => add_days(now, 7),
            Self::OneMonth => add_months(now, 1),
            Self::SixMonths => add_months(now, 6),
        }
    }

    /// `:text`.
    pub fn text(self) -> &'static str {
        match self {
            Self::OneDay => "24 hours",
            Self::ThreeDays => "3 days",
            Self::OneWeek => "1 week",
            Self::OneMonth => "1 month",
            Self::SixMonths => "6 months",
        }
    }

    /// `:key` (GraphQL enum value).
    pub fn key(self) -> &'static str {
        match self {
            Self::OneDay => "ONE_DAY",
            Self::ThreeDays => "THREE_DAYS",
            Self::OneWeek => "ONE_WEEK",
            Self::OneMonth => "ONE_MONTH",
            Self::SixMonths => "SIX_MONTHS",
        }
    }

    /// `DURATION_AUDIT_LOG_MAPPING` (repository_interaction_ability.rb:55-61).
    pub fn audit_index(self) -> u8 {
        self as u8
    }
}

/// Where a limit row hangs (`target: :repository`; `repository_id` NULL is
/// the owner-wide "overall" limit, interaction_limit.rb `overall?`/`local?`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LimitTarget {
    Repository(RepoId),
    Owner(AccountId),
}

/// An active (not expired) limit row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InteractionLimit {
    pub target: LimitTarget,
    pub restriction: Restriction,
    pub expires_at: Timestamp,
}

/// `origin` (interaction_limit.rb `origin`; schema `definitions/origin`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Repository,
    Organization,
    User,
}

impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Self::Repository => "repository",
            Self::Organization => "organization",
            Self::User => "user",
        }
    }
}

/// A repository as the limit rules see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepoRef {
    pub id: RepoId,
    pub owner: AccountId,
    pub owner_is_org: bool,
    pub private: bool,
}

/// The object a limit is read or set for (`RepositoryInteractionAbility.new(object)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    Repository(RepoRef),
    Organization(AccountId),
    User(AccountId),
}

impl Subject {
    /// The row a local set/disable touches.
    pub fn local_target(self) -> LimitTarget {
        match self {
            Subject::Repository(r) => LimitTarget::Repository(r.id),
            Subject::Organization(a) | Subject::User(a) => LimitTarget::Owner(a),
        }
    }

    /// Audit prefix (`event_prefix`, repository_interaction_ability.rb:709-714).
    pub fn event_prefix(self) -> &'static str {
        match self {
            Subject::User(_) => "user",
            Subject::Organization(_) => "org.config",
            Subject::Repository(_) => "repo.config",
        }
    }
}

/// The limit in force and where it comes from (`interaction_ability_hash`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveLimit {
    pub restriction: Restriction,
    pub origin: Origin,
    pub expires_at: Timestamp,
}

/// `async_overall_active_limit` with `async_active_limit_origin` and
/// `async_overall_active_limit_expiry`.
pub async fn overall_limit<S: InteractionLimitStore>(
    store: &S,
    subject: Subject,
    now: Timestamp,
) -> Result<Option<ActiveLimit>, StorageError> {
    match subject {
        Subject::Organization(a) => Ok(store
            .get(LimitTarget::Owner(a), now)
            .await?
            .map(|l| ActiveLimit { restriction: l.restriction, origin: Origin::Organization, expires_at: l.expires_at })),
        Subject::User(a) => Ok(store
            .get(LimitTarget::Owner(a), now)
            .await?
            .map(|l| ActiveLimit { restriction: l.restriction, origin: Origin::User, expires_at: l.expires_at })),
        Subject::Repository(r) => {
            if let Some(l) = store.get(LimitTarget::Owner(r.owner), now).await? {
                let origin = if r.owner_is_org { Origin::Organization } else { Origin::User };
                return Ok(Some(ActiveLimit { restriction: l.restriction, origin, expires_at: l.expires_at }));
            }
            Ok(store
                .get(LimitTarget::Repository(r.id), now)
                .await?
                .map(|l| ActiveLimit { restriction: l.restriction, origin: Origin::Repository, expires_at: l.expires_at }))
        }
    }
}

/// `local_active_limit`: the row on the subject itself.
pub async fn local_limit<S: InteractionLimitStore>(
    store: &S,
    subject: Subject,
    now: Timestamp,
) -> Result<Option<InteractionLimit>, StorageError> {
    store.get(subject.local_target(), now).await
}

/// `has_active_limits?` (repository_interaction_ability.rb:380-392): false
/// for a private repository.
pub async fn has_active_limits<S: InteractionLimitStore>(
    store: &S,
    subject: Subject,
    now: Timestamp,
) -> Result<bool, StorageError> {
    if let Subject::Repository(r) = subject {
        if r.private {
            return Ok(false);
        }
    }
    Ok(overall_limit(store, subject, now).await?.is_some())
}

/// The owner as a subject, for the "owner already has a limit" checks.
pub fn owner_subject(r: RepoRef) -> Subject {
    if r.owner_is_org {
        Subject::Organization(r.owner)
    } else {
        Subject::User(r.owner)
    }
}

/// `SetInteractionLimit` failures (set_interaction_limit.rb:48-101).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetLimitError {
    NotAuthorized,
    InvalidLimit,
    InvalidDuration,
    PrivateRepository,
    OverallLimitActive { origin: Origin },
    /// `set_ability` returned false.
    Failed,
    Storage(StorageError),
}

impl SetLimitError {
    pub fn message(&self) -> String {
        match self {
            Self::NotAuthorized => "You are not authorized to set interaction limits.".into(),
            Self::InvalidLimit => "You must specify a valid limit.".into(),
            Self::InvalidDuration => "You must specify a valid duration.".into(),
            Self::PrivateRepository => "Interaction limits cannot be set for private repositories.".into(),
            Self::OverallLimitActive { origin } => format!(
                "Cannot set an interaction limit for this repository because there is an active limit at the {} level.",
                origin.name()
            ),
            Self::Failed | Self::Storage(_) => "An error occurred when trying to set an interaction limit.".into(),
        }
    }
}

impl From<StorageError> for SetLimitError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

/// An audit event (`instrument_update`, repository_interaction_ability.rb:762-795):
/// `<prefix>.<enable|disable>_<limit>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LimitAudit {
    pub action: String,
    pub duration: Option<Expiry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetOutcome {
    pub audits: Vec<LimitAudit>,
    /// Enqueue `DisableRepositoryInteractionLimitsJob` for the owner
    /// (repository_interaction_ability.rb:604-608): an owner limit was newly
    /// enabled. Reads already prefer the owner limit, so this only cleans up.
    pub disable_repository_limits: bool,
}

/// `SetInteractionLimit#call` then `set_ability`
/// (set_interaction_limit.rb:47-101, repository_interaction_ability.rb:572-617).
/// `limit`/`duration` are `None` when the input did not parse.
/// `actor_authorized` is `object.can_set_interaction_limits?(actor)` (or a
/// staff actor).
pub async fn set_interaction_limit<S: InteractionLimitStore>(
    store: &S,
    subject: Subject,
    limit: Option<LimitInput>,
    duration: Option<Expiry>,
    actor_authorized: bool,
    now: Timestamp,
) -> Result<SetOutcome, SetLimitError> {
    if !actor_authorized {
        return Err(SetLimitError::NotAuthorized);
    }
    let limit = limit.ok_or(SetLimitError::InvalidLimit)?;
    let duration = duration.ok_or(SetLimitError::InvalidDuration)?;
    if let Subject::Repository(r) = subject {
        if r.private {
            return Err(SetLimitError::PrivateRepository);
        }
        if let Some(a) = overall_limit(store, subject, now).await? {
            if a.origin != Origin::Repository {
                return Err(SetLimitError::OverallLimitActive { origin: a.origin });
            }
        }
        // `set_ability`: no repository limit while the owner has one.
        if has_active_limits(store, owner_subject(r), now).await? {
            return Err(SetLimitError::Failed);
        }
    }

    let mut out = SetOutcome::default();
    let current = local_limit(store, subject, now).await?.map(|l| l.restriction);
    let wanted = match limit {
        LimitInput::Limit(r) => Some(r),
        LimitInput::NoLimit => None,
    };
    if wanted.is_none() && current.is_none() {
        return Ok(out);
    }
    let already_enabled = wanted == current;
    if !already_enabled {
        if let Some(c) = current {
            store.remove(subject.local_target()).await?;
            out.audits.push(LimitAudit { action: format!("{}.disable_{}", subject.event_prefix(), c.internal_name()), duration: None });
        }
    }
    let Some(restriction) = wanted else {
        return Ok(out);
    };
    store
        .put(InteractionLimit { target: subject.local_target(), restriction, expires_at: duration.expires_at(now) })
        .await?;
    if !matches!(subject, Subject::Repository(_)) && !already_enabled {
        out.disable_repository_limits = true;
    }
    out.audits.push(LimitAudit {
        action: format!("{}.enable_{}", subject.event_prefix(), restriction.internal_name()),
        duration: Some(duration),
    });
    Ok(out)
}

// ---------------------------------------------------------------------------
// Who a limit applies to.

/// What the exemption rules need about the actor and the repository.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InteractorFacts {
    /// `user.user?` (bots, mannequins and organizations are exempt).
    pub is_user: bool,
    pub created_at: Timestamp,
    /// `repository.pushable_by?(user)`.
    pub can_push: bool,
    /// `repository.contributor?(user)`.
    pub is_contributor: bool,
    /// `repository.member?(user)` (a collaborator).
    pub is_collaborator: bool,
    /// The repository is owned by an organization and the user is a member
    /// (`async_member_of_org?`).
    pub is_owner_org_member: bool,
}

/// `TIME_LIMIT_HOURS` (repository_interaction_ability.rb:8).
pub const TIME_LIMIT_HOURS: i64 = 24;

/// `async_user_recently_created?` (repository_interaction_ability.rb:686-689):
/// whole hours since creation below 24.
pub fn recently_created(created_at: Timestamp, now: Timestamp) -> bool {
    (now.0 - created_at.0) / 3600 < TIME_LIMIT_HOURS
}

/// `async_user_exempt?` (repository_interaction_ability.rb:226-246): each
/// level is exempt if exempt from the stricter level below it.
pub fn user_exempt(limit: Restriction, f: &InteractorFacts, now: Timestamp) -> bool {
    if !f.is_user {
        return true;
    }
    let collaborators = || f.can_push || f.is_collaborator || f.is_owner_org_member;
    let contributors = || f.is_contributor || collaborators();
    match limit {
        Restriction::SockpuppetDisallowed => !recently_created(f.created_at, now) || contributors(),
        Restriction::ContributorsOnly => contributors(),
        Restriction::CollaboratorsOnly => collaborators(),
    }
}

/// `RepositoryInteractionAbility.async_interaction_allowed?`
/// (repository_interaction_ability.rb:164-184): no limit, or exempt. Unlike
/// `restricted_by_limit?` this does not skip private repositories.
pub fn repository_interaction_allowed(active: Option<Restriction>, f: &InteractorFacts, now: Timestamp) -> bool {
    match active {
        None => true,
        Some(l) => user_exempt(l, f, now),
    }
}

/// `restricted_by_limit?` (repository_interaction_ability.rb:193-209).
pub fn restricted_by_limit(
    limit: Restriction,
    active: Option<Restriction>,
    repo_private: bool,
    f: &InteractorFacts,
    now: Timestamp,
) -> bool {
    !repo_private && active == Some(limit) && !user_exempt(limit, f, now)
}

/// `User::InteractionAbility.async_interaction_allowed?`
/// (user/interaction_ability.rb:22-44) for a repository: push access
/// passes; otherwise the repository limit, then the user's own ban
/// (`async_interactions_allowed?`, which only applies when interaction
/// limits are enabled). Anonymous callers are never allowed.
pub fn interaction_allowed(
    settings: Settings,
    active: Option<Restriction>,
    user_banned: bool,
    f: &InteractorFacts,
    now: Timestamp,
) -> bool {
    if f.can_push {
        return true;
    }
    repository_interaction_allowed(active, f, now) && !(settings.interaction_limits_enabled && user_banned)
}

/// Inputs to the create/edit validation of issues, pull requests, comments,
/// reviews and reactions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BanCheck {
    pub repo_private: bool,
    pub facts: InteractorFacts,
    /// The overall limit on the repository.
    pub active: Option<Restriction>,
    /// The actor's own interaction ban expiry, if banned
    /// (`User::InteractionAbility.ban_expiry`).
    pub user_ban_expires_at: Option<Timestamp>,
}

/// `validate_can_interact` (interaction_ban_validation.rb:31-64): `:base`
/// messages to add. Several can apply. Callers wrap them as
/// `{resource, code: "custom", message}` in a 422 (`Api::Serializer.validation_errors`).
pub fn validate_can_interact(settings: Settings, c: &BanCheck, now: Timestamp) -> Vec<String> {
    let mut errs = Vec::new();
    if !settings.interaction_limits_enabled || c.facts.can_push {
        return errs;
    }
    if !c.repo_private {
        if let Some(l) = c.active {
            if !user_exempt(l, &c.facts, now) {
                errs.push(
                    match l {
                        Restriction::SockpuppetDisallowed => {
                            "could not be created. Interactions on this repository have been restricted from new users."
                        }
                        Restriction::ContributorsOnly => {
                            "could not be created. Interactions on this repository have been restricted to prior contributors only."
                        }
                        Restriction::CollaboratorsOnly => {
                            "could not be created. Interactions on this repository have been restricted to collaborators only."
                        }
                    }
                    .to_owned(),
                );
            }
        }
    }
    let Some(expiry) = c.user_ban_expires_at else {
        return errs;
    };
    if c.facts.is_owner_org_member {
        return errs;
    }
    errs.push(format!(
        "ability has been suspended for {}. If you believe this is in error, please contact GitVault support",
        distance_of_time_in_words(now, expiry)
    ));
    errs
}

/// The kinds `restricted_message` knows (repository_interaction_ability.rb:65-77).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestrictedKind {
    ExistingUsers,
    Contributors,
    Collaborators,
    Blocked,
}

/// `RepositoryInteractionAbility.restricted_message(type, action)`.
pub fn restricted_message(kind: RestrictedKind, action: &str) -> String {
    match kind {
        RestrictedKind::ExistingUsers => {
            format!("An owner of this repository has limited the ability to {action} from new users.")
        }
        RestrictedKind::Contributors => format!(
            "An owner of this repository has limited the ability to {action} to users that have contributed to this repository in the past."
        ),
        RestrictedKind::Collaborators => format!(
            "An owner of this repository has limited the ability to {action} to users that are collaborators on this repository."
        ),
        RestrictedKind::Blocked => format!(
            "Your ability to {action} in this repository is currently blocked. If you feel this is in error, please contact the repository's owner."
        ),
    }
}

/// `async_interaction_ban_copy` (repository_interaction_ability.rb:83-136)
/// after the pull request pre-checks: the first matching limit, then the
/// owner block, then the user's own ban. The non-tooltip form links "contact
/// GitVault support" to the contact page; here it is plain text.
pub fn interaction_ban_copy(c: &BanCheck, owner_blocking: bool, action: &str, tooltip: bool, now: Timestamp) -> String {
    let (active, repo_private, f, user_ban_expires_at) = (c.active, c.repo_private, &c.facts, c.user_ban_expires_at);
    for (limit, kind) in [
        (Restriction::SockpuppetDisallowed, RestrictedKind::ExistingUsers),
        (Restriction::ContributorsOnly, RestrictedKind::Contributors),
        (Restriction::CollaboratorsOnly, RestrictedKind::Collaborators),
    ] {
        if restricted_by_limit(limit, active, repo_private, f, now) {
            return restricted_message(kind, action);
        }
    }
    if owner_blocking {
        return restricted_message(RestrictedKind::Blocked, action);
    }
    let mut s = format!("Your ability to {action} has been suspended");
    if let Some(e) = user_ban_expires_at {
        s.push_str(&format!(" for {}", distance_of_time_in_words(now, e)));
    }
    s.push('.');
    if !tooltip {
        s.push_str(" If you feel this is in error, please contact GitVault support.");
    }
    s
}

/// `User::InteractionAbility::TTL` (user/interaction_ability.rb:9): a staff
/// ban lasts one day.
pub const USER_BAN_TTL_DAYS: i64 = 1;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::MemLimits;

    const NOW: Timestamp = Timestamp(1_700_000_000);

    fn user() -> InteractorFacts {
        InteractorFacts { is_user: true, created_at: Timestamp(0), ..Default::default() }
    }

    #[test]
    fn exemption_chain() {
        let mut f = user();
        assert!(user_exempt(Restriction::SockpuppetDisallowed, &f, NOW));
        assert!(!user_exempt(Restriction::ContributorsOnly, &f, NOW));
        f.created_at = Timestamp(NOW.0 - 23 * 3600);
        assert!(!user_exempt(Restriction::SockpuppetDisallowed, &f, NOW));
        f.is_contributor = true;
        assert!(user_exempt(Restriction::SockpuppetDisallowed, &f, NOW));
        assert!(!user_exempt(Restriction::CollaboratorsOnly, &f, NOW));
        f.is_owner_org_member = true;
        assert!(user_exempt(Restriction::CollaboratorsOnly, &f, NOW));
        let bot = InteractorFacts::default();
        assert!(user_exempt(Restriction::CollaboratorsOnly, &bot, NOW));
    }

    #[test]
    fn validation_messages() {
        let s = Settings::default();
        let c = BanCheck {
            repo_private: false,
            facts: user(),
            active: Some(Restriction::CollaboratorsOnly),
            user_ban_expires_at: Some(add_days(NOW, 1)),
        };
        assert_eq!(
            validate_can_interact(s, &c, NOW),
            [
                "could not be created. Interactions on this repository have been restricted to collaborators only.",
                "ability has been suspended for 1 day. If you believe this is in error, please contact GitVault support",
            ]
        );
        let pusher = BanCheck { facts: InteractorFacts { can_push: true, ..user() }, ..c };
        assert!(validate_can_interact(s, &pusher, NOW).is_empty());
        let off = Settings { interaction_limits_enabled: false, ..s };
        assert!(validate_can_interact(off, &c, NOW).is_empty());
    }

    #[test]
    fn ban_copy() {
        let f = user();
        assert_eq!(
            interaction_ban_copy(&BanCheck { repo_private: false, facts: f, active: Some(Restriction::ContributorsOnly), user_ban_expires_at: None }, false, "comment", true, NOW),
            "An owner of this repository has limited the ability to comment to users that have contributed to this repository in the past."
        );
        assert_eq!(
            interaction_ban_copy(&BanCheck { repo_private: false, facts: f, active: None, user_ban_expires_at: Some(add_days(NOW, 1)) }, false, "comment", false, NOW),
            "Your ability to comment has been suspended for 1 day. If you feel this is in error, please contact GitVault support."
        );
    }

    #[tokio::test]
    async fn set_and_resolve() {
        let store = MemLimits::default();
        let repo = RepoRef { id: RepoId(9), owner: AccountId(1), owner_is_org: true, private: false };
        let rs = Subject::Repository(repo);
        let out = set_interaction_limit(&store, rs, Some(LimitInput::Limit(Restriction::ContributorsOnly)), Some(Expiry::OneWeek), true, NOW)
            .await
            .unwrap();
        assert_eq!(out.audits[0].action, "repo.config.enable_contributors_only");
        let a = overall_limit(&store, rs, NOW).await.unwrap().unwrap();
        assert_eq!((a.origin, a.expires_at), (Origin::Repository, add_days(NOW, 7)));

        let org = Subject::Organization(AccountId(1));
        let out = set_interaction_limit(&store, org, Some(LimitInput::Limit(Restriction::SockpuppetDisallowed)), Some(Expiry::OneDay), true, NOW)
            .await
            .unwrap();
        assert!(out.disable_repository_limits);
        let a = overall_limit(&store, rs, NOW).await.unwrap().unwrap();
        assert_eq!((a.origin, a.restriction), (Origin::Organization, Restriction::SockpuppetDisallowed));
        let e = set_interaction_limit(&store, rs, Some(LimitInput::NoLimit), Some(Expiry::OneDay), true, NOW).await.unwrap_err();
        assert_eq!(
            e.message(),
            "Cannot set an interaction limit for this repository because there is an active limit at the organization level."
        );
        // expired
        assert!(overall_limit(&store, org, add_days(NOW, 2)).await.unwrap().is_none());
        let out = set_interaction_limit(&store, org, Some(LimitInput::NoLimit), Some(Expiry::OneDay), true, NOW).await.unwrap();
        assert_eq!(out.audits[0].action, "org.config.disable_sockpuppet_disallowed");
        assert_eq!(
            set_interaction_limit(&store, org, None, Some(Expiry::OneDay), true, NOW).await.unwrap_err().message(),
            "You must specify a valid limit."
        );
    }
}
