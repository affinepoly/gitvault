//! Account facts the response bodies need and the domain crates do not model
//! yet: profile fields, counts, timestamps, plan, two-factor state, and team
//! attributes besides name/slug/privacy/parent.
//!
//! This is a bridge port. Its contents belong in `gitvault-users`
//! (`Profile`, repository counts, plan) and `gitvault-orgs` (team
//! description, notification setting, permission, timestamps, id
//! allocation); see the crate docs. Missing values are `None`, which the
//! serializers write as `null` (or omit where legacy omits).

use std::collections::BTreeMap;
use std::sync::Mutex;

/// `users.plan` as the serializer shows it (`user_dependency.rb:247-254`,
/// `organizations_dependency.rb:110-123`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub name: String,
    /// Kilobytes (`plan.space / 1.kilobyte`).
    pub space: u64,
    pub private_repos: u64,
    /// Organizations only, shown to signed-in viewers.
    pub filled_seats: Option<u64>,
    pub seats: Option<u64>,
}

/// Profile and counters of a user or organization account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    /// `display_name`.
    pub name: Option<String>,
    pub company: Option<String>,
    pub blog: Option<String>,
    pub location: Option<String>,
    /// `publicly_visible_email` for users, `profile.email` for organizations.
    pub email: Option<String>,
    pub hireable: Option<bool>,
    pub bio: Option<String>,
    pub twitter_username: Option<String>,
    /// Organizations: `description`.
    pub description: Option<String>,
    pub is_verified: bool,
    pub public_repos: u64,
    pub public_gists: u64,
    pub followers: u64,
    pub following: u64,
    /// Unix seconds. Used only when the account row has no timestamps
    /// (`User::created_at` / `updated_at`), which the core accounts record.
    pub created_at: i64,
    pub updated_at: i64,
    pub archived_at: Option<i64>,
    pub private_gists: u64,
    pub total_private_repos: u64,
    pub owned_private_repos: u64,
    pub disk_usage: u64,
    pub collaborators: u64,
    pub two_factor_authentication: bool,
    pub plan: Option<Plan>,
    /// Organizations: `billing_email`.
    pub billing_email: Option<String>,
    pub has_organization_projects: bool,
    pub has_repository_projects: bool,
}

/// `Team::NOTIFICATIONS_ENABLED`.
pub const NOTIFICATIONS_ENABLED: &str = "notifications_enabled";
/// `Team::NOTIFICATIONS_DISABLED`.
pub const NOTIFICATIONS_DISABLED: &str = "notifications_disabled";

/// Team attributes the orgs domain does not carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamDetails {
    pub description: Option<String>,
    pub notification_setting: String,
    /// `pull`, `push` or `admin`; legacy shows `pull` when blank.
    pub permission: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub members_count: u64,
    pub repos_count: u64,
}

impl TeamDetails {
    pub fn new(now: i64) -> Self {
        Self {
            description: None,
            notification_setting: NOTIFICATIONS_ENABLED.into(),
            permission: "pull".into(),
            created_at: now,
            updated_at: now,
            members_count: 0,
            repos_count: 0,
        }
    }
}

pub trait AccountDetails: Send + Sync {
    fn profile(&self, account: u64) -> Option<Profile>;
    fn team(&self, team: u64) -> Option<TeamDetails>;
    fn put_team(&self, team: u64, details: TeamDetails);
    /// A fresh `teams.id` (`OrgStore::create_team` takes the id from the caller).
    fn next_team_id(&self) -> u64;
    /// Unix seconds.
    fn now(&self) -> i64;
}

/// In-memory [`AccountDetails`].
#[derive(Default)]
pub struct MemDetails {
    profiles: Mutex<BTreeMap<u64, Profile>>,
    teams: Mutex<BTreeMap<u64, TeamDetails>>,
    next_team: Mutex<u64>,
    now: Mutex<i64>,
}

impl MemDetails {
    pub fn new(now: i64) -> Self {
        let d = Self::default();
        *d.now.lock().unwrap() = now;
        *d.next_team.lock().unwrap() = 1000;
        d
    }

    pub fn put_profile(&self, account: u64, p: Profile) {
        self.profiles.lock().unwrap().insert(account, p);
    }
}

impl AccountDetails for MemDetails {
    fn profile(&self, account: u64) -> Option<Profile> {
        self.profiles.lock().unwrap().get(&account).cloned()
    }
    fn team(&self, team: u64) -> Option<TeamDetails> {
        self.teams.lock().unwrap().get(&team).cloned()
    }
    fn put_team(&self, team: u64, details: TeamDetails) {
        self.teams.lock().unwrap().insert(team, details);
    }
    fn next_team_id(&self) -> u64 {
        let mut n = self.next_team.lock().unwrap();
        *n += 1;
        *n
    }
    fn now(&self) -> i64 {
        *self.now.lock().unwrap()
    }
}
