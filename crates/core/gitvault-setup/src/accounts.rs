//! System accounts and initial admins.
//!
//! - Ghost: `User.create_ghost` (packages/users/app/models/user.rb:2877-2893),
//!   run by `db:ghost` (lib/tasks/setup.rake:48-51) and db/seeds.rb:15-17.
//!   Login `GitVault.ghost_user_login` = "ghost" (lib/github/config.rb:3483-3485),
//!   email "ghost@gitvault.com". Legacy finds it by login
//!   (`first_or_initialize`), so the id is whatever the store assigns; there
//!   is no fixed id.
//! - Staff actor: `User.create_staff_user` (user.rb:2896-2918), run by
//!   `db:staff_user` only if `guard_audit_log_staff_actor?` (setup.rake:53-56),
//!   which defaults to `!GitVault.enterprise?` (config.rb:4157-4160). Login
//!   "gitvault-staff" (config.rb:3490-3492), email "gitvault-staff@gitvault.com".
//! - Trusted OAuth-apps owner: `Organization.create_trusted_oauth_apps_owner`
//!   (packages/orgs/app/models/organization.rb:3183-3191), run by `db:create_org`
//!   (setup.rake:58-68). Login `first_party_apps_org_name`: "gitvault" on
//!   dotcom, "gitvault-enterprise" on enterprise
//!   (lib/github/config/first_party_apps.rb:17-24); the ghost is its admin.
//!   Legacy creates it only on enterprise and relies on the development seeds
//!   (db/seeds.rb:138-140) for dotcom; setup always ensures it because the
//!   built-in OAuth apps are owned by it (db/seeds.rb:162, 176).
//!
//! Not ported (no port for them): the random password legacy sets on system
//! accounts (they never sign in; no credential is stored here), the `plan`
//! ("free"), `disable_all_notifications` (user.rb:2889, 2915), and the org's
//! `billing_email` ("ghost-org@gitvault.com").
//!
//! System accounts are written through the store directly, bypassing login
//! validation, because "gitvault-staff" and "gitvault" contain the restricted
//! keyword "gitvault" (gitvault-users `login::RESTRICTED_KEYWORDS`). Initial
//! admins are validated like any signup.

use std::future::Future;

use gitvault_orgs::{OrgError, OrgId, OrgStore, Organization};
use gitvault_users::email::validate_new_email;
use gitvault_users::login::validate_login;
use gitvault_users::{
    AccountType, EmailId, EmailPolicy, EmailRole, LoginContext, LoginPolicy, NewUser, Timestamp, User, UserEmail,
    UserId, UserStore,
};

use crate::env::DeploymentMode;
use crate::outcome::{Outcome, SetupError, StepReport};

/// config.rb:3483-3485.
pub const GHOST_LOGIN: &str = "ghost";
/// user.rb:2881.
pub const GHOST_EMAIL: &str = "ghost@gitvault.com";
/// config.rb:3490-3492.
pub const STAFF_LOGIN: &str = "gitvault-staff";
/// user.rb:2908: "#{staff_user_login}@gitvault.com".
pub const STAFF_EMAIL: &str = "gitvault-staff@gitvault.com";

/// first_party_apps.rb:17-24.
pub fn trusted_oauth_apps_org_login(mode: DeploymentMode) -> &'static str {
    match mode {
        DeploymentMode::Dotcom => "gitvault",
        DeploymentMode::Enterprise => "gitvault-enterprise",
    }
}

/// `guard_audit_log_staff_actor?` default (config.rb:4157-4160).
pub fn staff_user_enabled_by_default(mode: DeploymentMode) -> bool {
    mode == DeploymentMode::Dotcom
}

/// `User#ghost?` (user.rb:2811-2813).
pub fn is_ghost(user: &User) -> bool {
    user.login == GHOST_LOGIN
}

/// `User#system_account?` (user.rb:2873-2875).
pub fn is_system_account(user: &User, mode: DeploymentMode) -> bool {
    is_ghost(user)
        || user.login == STAFF_LOGIN
        || (user.account_type.is_organization() && user.login == trusted_oauth_apps_org_login(mode))
}

/// An admin to create from configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitialAdmin {
    pub login: String,
    pub email: String,
}

/// Creates the account row of an organization and its `Organization`
/// record. Stores differ: the in-memory org store keeps orgs apart from
/// users, while the MySQL org adapter inserts the `users` row itself.
pub trait OrgAccountCreator: Send + Sync {
    fn create_org_account<'a>(
        &'a self,
        login: &'a str,
        owner: UserId,
    ) -> impl Future<Output = Result<u64, SetupError>> + Send + 'a;
}

/// [`OrgAccountCreator`] for stores where the users store assigns the id and
/// the org store only records the organization (the in-memory adapters).
pub struct UserRowThenOrg<'a, U, O> {
    pub users: &'a U,
    pub orgs: &'a O,
}

impl<U: UserStore + Sync, O: OrgStore + Sync> OrgAccountCreator for UserRowThenOrg<'_, U, O> {
    fn create_org_account<'a>(
        &'a self,
        login: &'a str,
        owner: UserId,
    ) -> impl Future<Output = Result<u64, SetupError>> + Send + 'a {
        async move {
            let row = self
                .users
                .create_user(&NewUser { login: login.into(), account_type: AccountType::Organization, enterprise_managed: false })
                .await?;
            let org = Organization::new(OrgId(row.id.0), login, gitvault_orgs::UserId(owner.0));
            self.orgs.create_org(&org).await?;
            Ok(row.id.0)
        }
    }
}

/// Adds `email` to the user unless they have it. Returns whether it was added.
async fn ensure_email<U: UserStore + Sync>(users: &U, user: UserId, email: &str) -> Result<bool, SetupError> {
    let mine = users.emails(user).await?;
    if mine.iter().any(|e| e.email.eq_ignore_ascii_case(email)) {
        return Ok(false);
    }
    if users.email_exists(email).await? {
        return Err(SetupError::Conflict(format!("email {email} belongs to another account")));
    }
    let mut e = UserEmail::new(EmailId(0), user, email);
    if !mine.iter().any(UserEmail::is_primary) {
        e.roles.insert(EmailRole::Primary);
    }
    users.add_email(&e).await?;
    Ok(true)
}

/// Finds or creates a plain user account by exact login, then its email.
pub(crate) async fn ensure_system_user<U: UserStore + Sync>(
    users: &U,
    step: &str,
    login: &str,
    email: &str,
) -> Result<(User, StepReport), SetupError> {
    let (user, created) = match users.find_by_login(login).await? {
        Some(u) if u.account_type != AccountType::User => {
            return Err(SetupError::Conflict(format!(
                "{step}: login {login} is taken by a {:?} account",
                u.account_type
            )))
        }
        Some(u) => (u, false),
        None => {
            let new = NewUser { login: login.into(), account_type: AccountType::User, enterprise_managed: false };
            (users.create_user(&new).await?, true)
        }
    };
    let email_added = ensure_email(users, user.id, email).await?;
    let outcome = match (created, email_added) {
        (true, _) => Outcome::Created,
        (false, true) => Outcome::Updated,
        (false, false) => Outcome::Unchanged,
    };
    let report = StepReport::new(step, outcome, format!("@{} (id {})", user.login, user.id.0));
    Ok((user, report))
}

pub async fn ensure_ghost<U: UserStore + Sync>(users: &U) -> Result<(User, StepReport), SetupError> {
    ensure_system_user(users, "ghost user", GHOST_LOGIN, GHOST_EMAIL).await
}

pub async fn ensure_staff_user<U: UserStore + Sync>(users: &U, enabled: bool) -> Result<StepReport, SetupError> {
    if !enabled {
        return Ok(StepReport::new(
            "staff user",
            Outcome::Skipped("guard_audit_log_staff_actor is off (enterprise default)"),
            "",
        ));
    }
    Ok(ensure_system_user(users, "staff user", STAFF_LOGIN, STAFF_EMAIL).await?.1)
}

/// Rules for validating configured admins.
#[derive(Clone, Debug)]
pub struct AdminPolicy {
    pub mode: DeploymentMode,
    pub login: LoginPolicy,
    pub email: EmailPolicy,
    pub now: Timestamp,
}

impl AdminPolicy {
    pub fn new(mode: DeploymentMode, now: Timestamp) -> Self {
        let (login, enterprise) = match mode {
            DeploymentMode::Dotcom => (LoginPolicy::DOTCOM, false),
            DeploymentMode::Enterprise => (LoginPolicy::ENTERPRISE, true),
        };
        Self { mode, login, email: EmailPolicy { enterprise, ..EmailPolicy::default() }, now }
    }
}

/// Ensures one site admin (`users.gh_role = 'staff'`, the role
/// `db:setup_global_business` treats as an admin, setup.rake:88-94). An
/// existing plain user with that login is promoted. The login and email are
/// validated as on signup (user.rb:250-262, user_email.rb:63-83).
pub async fn ensure_admin<U: UserStore + Sync>(
    users: &U,
    policy: &AdminPolicy,
    admin: &InitialAdmin,
) -> Result<StepReport, SetupError> {
    let step = format!("admin @{}", admin.login);
    let existing = users.find_by_login(&admin.login).await?;
    if let Some(u) = &existing {
        if u.account_type != AccountType::User || is_system_account(u, policy.mode) {
            return Err(SetupError::Conflict(format!("{step}: login belongs to a system or non-user account")));
        }
    } else {
        let ctx = LoginContext { account_type: AccountType::User, enterprise_managed: false, actor_is_employee: false };
        let reserved = users.reserved_login(&admin.login).await?;
        let errors = validate_login(&admin.login, &ctx, &policy.login, reserved.as_ref(), policy.now);
        if !errors.is_empty() {
            return Err(SetupError::Invalid(format!("{step}: {errors:?}")));
        }
    }
    let owns_email = match &existing {
        Some(u) => users.emails(u.id).await?.iter().any(|e| e.email.eq_ignore_ascii_case(admin.email.trim())),
        None => false,
    };
    let duplicate = !owns_email && users.email_exists(admin.email.trim()).await?;
    let (address, errors) = validate_new_email(&admin.email, duplicate, &policy.email);
    if !errors.is_empty() && !owns_email {
        return Err(SetupError::Invalid(format!("{step}: email: {errors:?}")));
    }

    let (mut user, created) = match existing {
        Some(u) => (u, false),
        None => {
            let new = NewUser { login: admin.login.clone(), account_type: AccountType::User, enterprise_managed: false };
            (users.create_user(&new).await?, true)
        }
    };
    let email_added = ensure_email(users, user.id, &address).await?;
    let mut promoted = false;
    if !user.site_admin {
        user.site_admin = true;
        users.update_user(&user).await?;
        let stored = users.get(user.id).await?.ok_or_else(|| SetupError::Invalid(format!("{step}: vanished")))?;
        if !stored.site_admin {
            return Err(SetupError::Unsupported(format!(
                "{step}: the user store does not persist site_admin (users.gh_role)"
            )));
        }
        promoted = true;
    }
    let outcome = if created {
        Outcome::Created
    } else if email_added || promoted {
        Outcome::Updated
    } else {
        Outcome::Unchanged
    };
    Ok(StepReport::new(step, outcome, format!("id {}, site admin", user.id.0)))
}

/// Ensures the trusted OAuth-apps owner organization, with the ghost as owner.
pub async fn ensure_trusted_org<U, O, C>(
    users: &U,
    orgs: &O,
    creator: &C,
    mode: DeploymentMode,
    ghost: UserId,
) -> Result<(u64, StepReport), SetupError>
where
    U: UserStore + Sync,
    O: OrgStore + Sync,
    C: OrgAccountCreator,
{
    ensure_org(users, orgs, creator, "trusted oauth apps owner", trusted_oauth_apps_org_login(mode), ghost).await
}

/// Finds the organization by login or creates it with `owner` as its owner.
/// An existing organization is not edited.
pub async fn ensure_org<U, O, C>(
    users: &U,
    orgs: &O,
    creator: &C,
    step: &str,
    login: &str,
    owner: UserId,
) -> Result<(u64, StepReport), SetupError>
where
    U: UserStore + Sync,
    O: OrgStore + Sync,
    C: OrgAccountCreator,
{
    let (id, outcome) = match users.find_by_login(login).await? {
        Some(u) if !u.account_type.is_organization() => {
            return Err(SetupError::Conflict(format!("{step}: login {login} is taken by a {:?} account", u.account_type)))
        }
        Some(u) => match orgs.get_org(OrgId(u.id.0)).await {
            Ok(_) => (u.id.0, Outcome::Unchanged),
            // The account row exists without its organization (an interrupted
            // earlier run on a store that keeps the two apart): finish it.
            Err(OrgError::OrgNotFound(_)) => {
                let org = Organization::new(OrgId(u.id.0), login, gitvault_orgs::UserId(owner.0));
                orgs.create_org(&org).await?;
                (u.id.0, Outcome::Updated)
            }
            Err(e) => return Err(e.into()),
        },
        None => (creator.create_org_account(login, owner).await?, Outcome::Created),
    };
    Ok((id, StepReport::new(step, outcome, format!("@{login} (id {id}), owner id {}", owner.0))))
}
