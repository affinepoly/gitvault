//! Response bodies in legacy key order.
//!
//! - `simple_user_hash`, `user_hash`, `user_email_hash`, `collaborator_hash`:
//!   `app/api/serializer/user_dependency.rb:17-52, 120-140, 151-260, 380-420`.
//! - `organization_hash`, `org_membership_hash`, `team_hash`:
//!   `app/api/serializer/organizations_dependency.rb:21-165, 205-240, 408-450`.
//! - `team_simple_hash`: `app/api/serializer/teams_dependency.rb:15-63`.

use serde_json::Value;

use gitvault_api::encode::legacy_encode;
use gitvault_api::repos::ReposConfig;
use gitvault_api::shared::node_id::{msgpack_uint, node_id};
use gitvault_api::shared::time::xmlschema;
use gitvault_authz::RepoRole;
use gitvault_orgs::{Organization, Team, TeamPrivacy};
use gitvault_users::{AccountType, User, UserEmail};

use crate::details::{Profile, TeamDetails};
use crate::json::Obj;

fn opt(s: &Option<String>) -> Value {
    s.as_ref().map_or(Value::Null, |s| Value::from(s.as_str()))
}

fn time(t: i64) -> Value {
    Value::from(xmlschema(t))
}

/// `user.created_at` and `user.updated_at`: the account row's, else the
/// bridge profile's (for stores that do not record them).
fn account_times(u: &User, d: &Profile) -> (i64, i64) {
    (u.created_at.map_or(d.created_at, |t| t.0), u.updated_at.map_or(d.updated_at, |t| t.0))
}

/// `user.user_type` (the STI `type` column).
fn user_type(t: AccountType) -> &'static str {
    match t {
        AccountType::User => "User",
        AccountType::Organization => "Organization",
        AccountType::Bot => "Bot",
        AccountType::ProgrammaticAccessBot => "ProgrammaticAccessBot",
        AccountType::Mannequin => "Mannequin",
    }
}

/// Global ids: users `U`, organizations `O`, bots `BOT`
/// (`app/platform/objects/user.rb:33`, `organization.rb:27`, `bot.rb:38`).
fn account_node_id(u: &User) -> String {
    match u.account_type {
        AccountType::Organization => node_id("O", u.id.0),
        AccountType::Bot | AccountType::ProgrammaticAccessBot => node_id("BOT", u.id.0),
        _ => node_id("U", u.id.0),
    }
}

/// Teams: template `[t, organization_id, id]` (`app/platform/objects/team.rb:12`).
pub fn team_node_id(org: u64, team: u64) -> String {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    let mut buf = vec![0x93, 0x00];
    msgpack_uint(&mut buf, org);
    msgpack_uint(&mut buf, team);
    format!("T_{}", URL_SAFE_NO_PAD.encode(&buf))
}

pub fn avatar_url(cfg: &ReposConfig, id: u64) -> String {
    format!("{}/u/{}?v=4", cfg.avatars_base, id)
}

/// `instance_admin?` (user_dependency.rb:649-654): people only.
fn site_admin(u: &User) -> bool {
    u.account_type.is_user() && (u.site_admin || u.employee)
}

/// `simple_user_hash`.
pub fn simple_user(cfg: &ReposConfig, u: &User) -> Obj {
    let base = format!("{}{}", cfg.api_base, legacy_encode(&format!("/users/{}", u.login)));
    let mut h = Obj::new();
    h.set("login", u.login.as_str())
        .set("id", u.id.0)
        .set("node_id", account_node_id(u))
        .set("avatar_url", avatar_url(cfg, u.id.0))
        .set("gravatar_id", "")
        .set("url", base.clone())
        .set("html_url", format!("{}/{}", cfg.web_base, u.login))
        .set("followers_url", format!("{base}/followers"))
        .set("following_url", format!("{base}/following{{/other_user}}"))
        .set("gists_url", format!("{base}/gists{{/gist_id}}"))
        .set("starred_url", format!("{base}/starred{{/owner}}{{/repo}}"))
        .set("subscriptions_url", format!("{base}/subscriptions"))
        .set("organizations_url", format!("{base}/orgs"))
        .set("repos_url", format!("{base}/repos"))
        .set("events_url", format!("{base}/events{{/privacy}}"))
        .set("received_events_url", format!("{base}/received_events"))
        .set("type", user_type(u.account_type))
        .set("user_view_type", "public")
        .set("site_admin", site_admin(u));
    h
}

/// Which `user_hash` keys apply (`response_key`, users.rb:419-427).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserView {
    Full,
    Private,
}

#[derive(Clone, Copy, Debug)]
pub struct UserOpts {
    pub view: UserView,
    pub plan: bool,
    /// `exclude_email: anonymous_request?`.
    pub exclude_email: bool,
    /// `check_email_claimed` (users.rb:31): adds `notification_email`.
    pub check_email_claimed: bool,
}

/// The account's repository counters (`repository_counts`) over a
/// [`user_hash`] or [`org_hash`]: only the fields the view shows are set.
pub fn apply_repo_counts(h: &mut Obj, c: &gitvault_repos::RepoCounts) {
    for (k, v) in [
        ("public_repos", c.public_repos),
        ("total_private_repos", c.total_private_repos),
        ("owned_private_repos", c.owned_private_repos),
    ] {
        if h.contains(k) {
            h.set(k, v);
        }
    }
}

/// `user_hash` on dotcom (`GitVault.enterprise?` false), without the
/// `user-identity` media type parameter.
pub fn user_hash(cfg: &ReposConfig, u: &User, p: Option<&Profile>, o: UserOpts) -> Obj {
    let mut h = simple_user(cfg, u);
    let d = p.cloned().unwrap_or_default();
    let email = if o.exclude_email { Value::Null } else { opt(&d.email) };
    h.set("name", opt(&d.name))
        .set("company", opt(&d.company))
        .set("blog", d.blog.clone().unwrap_or_default())
        .set("location", opt(&d.location))
        .set("email", email.clone())
        .set("hireable", d.hireable.map_or(Value::Null, Value::from))
        .set("bio", opt(&d.bio))
        .set("twitter_username", opt(&d.twitter_username));
    if o.check_email_claimed {
        h.set("notification_email", email);
    }
    h.set("public_repos", d.public_repos)
        .set("public_gists", d.public_gists)
        .set("followers", d.followers)
        .set("following", d.following)
        .set("created_at", time(account_times(u, &d).0))
        .set("updated_at", time(account_times(u, &d).1))
        .set("user_view_type", "public");
    if o.view == UserView::Private {
        h.set("private_gists", d.private_gists)
            .set("total_private_repos", d.total_private_repos)
            .set("owned_private_repos", d.owned_private_repos)
            .set("disk_usage", d.disk_usage)
            .set("collaborators", d.collaborators)
            .set("two_factor_authentication", d.two_factor_authentication)
            .set("user_view_type", "private");
    }
    if o.view == UserView::Private || o.plan {
        if let Some(plan) = &d.plan {
            let mut ph = Obj::new();
            ph.set("name", plan.name.as_str())
                .set("space", plan.space)
                .set("collaborators", 0)
                .set("private_repos", plan.private_repos);
            h.set("plan", ph);
        }
    }
    h
}

/// `user_email_hash` with email verification enabled and without
/// `check_email_claimed` (non-EMU users).
pub fn email_hash(e: &UserEmail) -> Obj {
    let mut h = Obj::new();
    h.set("email", e.email.as_str())
        .set("primary", e.is_primary())
        .set("verified", e.is_verified())
        .set(
            "visibility",
            if e.is_primary() {
                Value::from(if e.public { "public" } else { "private" })
            } else {
                Value::Null
            },
        );
    h
}

/// `Repository.permissions_hash(role)` (ability_dependency.rb:115-137).
pub fn permissions_hash(role: Option<RepoRole>) -> Obj {
    let at = |r: RepoRole| role.is_some_and(|x| x >= r);
    let mut h = Obj::new();
    h.set("admin", at(RepoRole::Admin))
        .set("maintain", at(RepoRole::Maintain))
        .set("push", at(RepoRole::Write))
        .set("triage", at(RepoRole::Triage))
        .set("pull", at(RepoRole::Read));
    h
}

/// Preset role names (`role_based_access_level`).
pub fn role_name(role: Option<RepoRole>) -> &'static str {
    match role {
        None => "",
        Some(RepoRole::Read) => "read",
        Some(RepoRole::Triage) => "triage",
        Some(RepoRole::TriagePlus) => "triage_plus",
        Some(RepoRole::Write) => "write",
        Some(RepoRole::Maintain) => "maintain",
        Some(RepoRole::Admin) => "admin",
    }
}

/// `collaborator_hash`.
pub fn collaborator_hash(cfg: &ReposConfig, u: &User, role: Option<RepoRole>) -> Obj {
    let mut h = simple_user(cfg, u);
    h.set("permissions", permissions_hash(role)).set("role_name", role_name(role));
    h
}

/// Which `organization_hash` keys apply (organizations.rb:195-201).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OrgView {
    Simple,
    Full,
    Private,
    OwnerPrivate,
}

pub struct OrgOpts {
    pub view: OrgView,
    pub plan: bool,
    pub signed_in: bool,
    /// `default_repository_permission_name`.
    pub base_permission: Option<RepoRole>,
}

/// `default_repository_permission_name`: `none` when unset.
fn base_permission_name(r: Option<RepoRole>) -> &'static str {
    match r {
        None => "none",
        Some(RepoRole::Admin) => "admin",
        Some(RepoRole::Write | RepoRole::Maintain) => "write",
        Some(_) => "read",
    }
}

/// `organization_hash`. The private block omits the `members_can_*` and
/// other settings booleans, which no domain crate models yet.
pub fn org_hash(cfg: &ReposConfig, org: &User, p: Option<&Profile>, o: &OrgOpts) -> Obj {
    let path = format!("{}/orgs/{}", cfg.api_base, org.login);
    let d = p.cloned().unwrap_or_default();
    let mut h = Obj::new();
    h.set("login", org.login.as_str())
        .set("id", org.id.0)
        .set("node_id", account_node_id(org))
        .set("url", path.clone())
        .set("repos_url", format!("{path}/repos"))
        .set("events_url", format!("{path}/events"))
        .set("hooks_url", format!("{path}/hooks"))
        .set("issues_url", format!("{path}/issues"))
        .set("members_url", format!("{path}/members{{/member}}"))
        .set("public_members_url", format!("{path}/public_members{{/member}}"))
        .set("avatar_url", avatar_url(cfg, org.id.0))
        .set("description", opt(&d.description));
    let details = o.view >= OrgView::Full;
    if details {
        if let Some(name) = d.name.as_ref().filter(|n| !n.trim().is_empty()) {
            h.set("name", name.as_str());
        }
        if p.is_some() {
            h.set("company", opt(&d.company))
                .set("blog", opt(&d.blog))
                .set("location", opt(&d.location))
                .set("email", opt(&d.email))
                .set("twitter_username", opt(&d.twitter_username));
        }
        h.set("is_verified", d.is_verified)
            .set("has_organization_projects", d.has_organization_projects)
            .set("has_repository_projects", d.has_repository_projects)
            .set("public_repos", d.public_repos)
            .set("public_gists", d.public_gists)
            .set("followers", d.followers)
            .set("following", d.following)
            .set("html_url", format!("{}/{}", cfg.web_base, org.login))
            .set("created_at", time(account_times(org, &d).0))
            .set("updated_at", time(account_times(org, &d).1))
            .set("archived_at", d.archived_at.map_or(Value::Null, time))
            .set("type", "Organization");
    }
    if o.view >= OrgView::Private {
        h.set("total_private_repos", d.total_private_repos)
            .set("owned_private_repos", d.owned_private_repos)
            .set("private_gists", Value::Null)
            .set("disk_usage", Value::Null)
            .set("collaborators", Value::Null)
            .set("billing_email", Value::Null)
            .set("default_repository_permission", Value::Null)
            .set("two_factor_requirement_enabled", Value::Null);
    }
    if o.view >= OrgView::Private || o.plan {
        if let Some(plan) = &d.plan {
            let mut ph = Obj::new();
            ph.set("name", plan.name.as_str())
                .set("space", plan.space)
                .set("private_repos", plan.private_repos);
            if o.signed_in {
                ph.set("filled_seats", plan.filled_seats.unwrap_or(0))
                    .set("seats", plan.seats.unwrap_or(0));
            }
            h.set("plan", ph);
        }
    }
    if o.view == OrgView::OwnerPrivate {
        h.set("private_gists", d.private_gists)
            .set("disk_usage", d.disk_usage)
            .set("billing_email", opt(&d.billing_email))
            .set("default_repository_permission", base_permission_name(o.base_permission))
            .set("two_factor_requirement_enabled", Value::Null)
            .set("collaborators", d.collaborators);
    }
    h
}

/// `org_membership_type` (organizations_dependency.rb:608-624), without
/// pending invitations.
pub fn membership_role(org: &Organization, user: u64) -> &'static str {
    use gitvault_orgs::RoleType;
    match org.role_type(gitvault_orgs::UserId(user)) {
        RoleType::Admin => "admin",
        RoleType::DirectMember => "member",
        RoleType::BillingManager => "billing_manager",
        RoleType::Suspended => "suspended",
        RoleType::OutsideCollaborator | RoleType::Unaffiliated => "unaffiliated",
    }
}

/// `org_membership_hash` (organizations_dependency.rb:408-446). `state` is
/// `active` for members (`membership_state_of`, organization.rb:3820);
/// pending invitations are not modelled.
pub fn org_membership_hash(cfg: &ReposConfig, org: &Organization, org_body: Obj, user: &User, user_body: Obj) -> Obj {
    let mut h = Obj::new();
    let member = org.member_role(gitvault_orgs::UserId(user.id.0)).is_some();
    h.set("url", format!("{}/orgs/{}/memberships/{}", cfg.api_base, org.login, user.login))
        .set("state", if member { "active" } else { "inactive" })
        .set("role", membership_role(org, user.id.0))
        .set("organization_url", format!("{}/orgs/{}", cfg.api_base, org.login))
        .set("user", user_body)
        .set("direct_membership", member)
        .set("enterprise_teams_providing_indirect_membership", Value::Array(vec![]))
        .set("organization", org_body);
    h
}

/// `team_simple_hash`.
pub fn team_simple(cfg: &ReposConfig, org_login: &str, t: &Team, d: Option<&TeamDetails>) -> Obj {
    let path = format!("{}/organizations/{}/team/{}", cfg.api_base, t.org.0, t.id.0);
    let mut h = Obj::new();
    h.set("name", t.name.as_str())
        .set("id", t.id.0)
        .set("node_id", team_node_id(t.org.0, t.id.0))
        .set("slug", t.slug.as_str())
        .set("description", d.map_or(Value::Null, |d| opt(&d.description)))
        .set("privacy", match t.privacy {
            TeamPrivacy::Secret => "secret",
            TeamPrivacy::Closed => "closed",
        })
        .set(
            "notification_setting",
            d.map_or(crate::details::NOTIFICATIONS_ENABLED, |d| d.notification_setting.as_str()),
        )
        .set("url", path.clone())
        .set("html_url", format!("{}/orgs/{}/teams/{}", cfg.web_base, org_login, t.slug))
        .set("members_url", format!("{path}/members{{/member}}"))
        .set("repositories_url", format!("{path}/repos"))
        .set("type", "organization")
        .set("organization_id", t.org.0)
        .set(
            "permission",
            d.map(|d| d.permission.as_str()).filter(|p| !p.is_empty()).unwrap_or("pull"),
        );
    h
}

/// `team_hash`. `full` carries the organization body for the `full: true`
/// variant; `parent` is the parent team, if any; `access_source` is the
/// `team_access_source` of the `repo:` option (repos/list-teams).
pub fn team_hash(
    cfg: &ReposConfig,
    org_login: &str,
    t: &Team,
    d: Option<&TeamDetails>,
    parent: Option<(&Team, Option<&TeamDetails>)>,
    full: Option<Obj>,
    access_source: Option<&str>,
) -> Obj {
    let mut h = team_simple(cfg, org_login, t, d);
    if let Some(source) = access_source {
        h.set("access_source", source);
    }
    if let Some(org) = full {
        let dd = d.cloned().unwrap_or_else(|| TeamDetails::new(0));
        h.set("created_at", time(dd.created_at))
            .set("updated_at", time(dd.updated_at))
            .set("members_count", dd.members_count)
            .set("repos_count", dd.repos_count)
            .set("organization", org);
    }
    h.set(
        "parent",
        parent.map_or(Value::Null, |(p, pd)| team_simple(cfg, org_login, p, pd).into()),
    );
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_node_id_packs_org_and_id() {
        // [0, 1, 2] -> 0x93 0x00 0x01 0x02
        assert_eq!(team_node_id(1, 2), "T_kwABAg");
    }
}
