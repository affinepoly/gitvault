//! Account scopes: what a credential must carry to pass a legacy access
//! check whose subject is an account (a user or an organization) rather than
//! a repository.
//!
//! Legacy evaluates such a check (`control_access :verb`) as a list of
//! roles (`config/access_control/*_access.rb`), each with an optional
//! `scope:` (`config/access_control/roles.rb`) and a block. The scope is
//! checked only for credentials that carry scopes (`Egress::Scope#allowed_by?`
//! passes when `user.scopes` is nil: sessions, fine-grained tokens, apps);
//! granular actors are then decided by the block, which reads
//! `subject.resources.<permission>.readable_by?/writable_by?`, and the
//! permission sets of `config/access_control/programmatic_access.yaml` say
//! which permission each endpoint needs from a fine-grained token or an app.
//!
//! An [`AccountScope`] is that pair for one verb: the classic scopes (any
//! one of `scopes`, each satisfied by itself or an ancestor scope, and
//! every one of `also`) and the granular permission on the subject account.
//! The user layer (is the user the account, an organization owner, a
//! member?) stays with the endpoint; this is only the credential layer, and
//! it fails closed: a verb without a granular permission refuses fine-grained
//! tokens and apps.
//!
//! The constants are named after the legacy verbs.

/// A fine-grained or app permission level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AccountLevel {
    Read,
    Write,
    Admin,
}

/// What a credential needs to pass one account-level access check. See the
/// module docs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccountScope {
    /// The legacy verb (`control_access :verb`), for messages and tests.
    pub verb: &'static str,
    /// Classic tokens need one of these (or an ancestor of one). Empty:
    /// any classic token passes (a role without `scope:`).
    pub scopes: &'static [&'static str],
    /// Classic tokens need every one of these as well (roles whose block
    /// checks `scope?` itself, such as `user_exporter`).
    pub also: &'static [&'static str],
    /// The permission fine-grained tokens and apps need on the subject
    /// account (`programmatic_access.yaml` `permission_sets`). `None`:
    /// refused (the endpoint is not enabled for granular actors, or its
    /// permission is not modelled).
    pub permission: Option<(&'static str, AccountLevel)>,
    /// Whether installations (server-to-server) may pass at all
    /// (`server_to_server: enabled`, `allow_integrations: true`).
    pub installations: bool,
    /// Whether OAuth app tokens may pass (some roles refuse
    /// `using_auth_via_oauth_application?`).
    pub oauth_apps: bool,
}

use AccountLevel::{Read, Write};

const fn scope(
    verb: &'static str,
    scopes: &'static [&'static str],
    permission: Option<(&'static str, AccountLevel)>,
    installations: bool,
) -> AccountScope {
    AccountScope { verb, scopes, also: &[], permission, installations, oauth_apps: true }
}

// ------------------------------------------------------------------ users

/// `:read_user_private` (`users_access.rb:17`, role `user_self_reader`,
/// scope `read:user`, `roles.rb:1996`). `users.rb:419` checks it with
/// `allow_user_via_granular_actor: false`: granular actors get the public
/// view.
pub const READ_USER_PRIVATE: AccountScope = scope("read_user_private", &["read:user"], None, false);

/// `:read_user_plan` (role `user_plan_reader`, scope `user`,
/// `roles.rb:2245`; `plan: read`).
pub const READ_USER_PLAN: AccountScope = scope("read_user_plan", &["user"], Some(("plan", Read)), false);

/// `:list_user_emails` (`users_access.rb:49`): classic `user_emailer`
/// (scope `user:email`), granular `user_email_reader` (`emails: read`).
pub const LIST_USER_EMAILS: AccountScope =
    scope("list_user_emails", &["user:email"], Some(("emails", Read)), false);

/// `:add_user_emails`, `:delete_user_emails`, `:toggle_email_visibility`
/// (`users_access.rb:85`): classic `user_editor` (scope `user`), granular
/// `user_email_writer` (`emails: write`).
pub const WRITE_USER_EMAILS: AccountScope = scope("add_user_emails", &["user"], Some(("emails", Write)), false);

/// `:read_user_followers` (`user_followers_reader`, no scope;
/// `followers: read`).
pub const READ_USER_FOLLOWERS: AccountScope =
    scope("read_user_followers", &[], Some(("followers", Read)), false);

/// `:follow`, `:unfollow` (`user_followers_writer`, scope `user:follow`;
/// `followers: write`).
pub const FOLLOW: AccountScope = scope("follow", &["user:follow"], Some(("followers", Write)), false);

/// `:read_blocks` (`user_blocking_reader`, scope `user`; `blocking: read`).
pub const READ_BLOCKS: AccountScope = scope("read_blocks", &["user"], Some(("blocking", Read)), false);

/// `:block`, `:unblock` (`user_blocking_writer`, scope `user`;
/// `blocking: write`).
pub const BLOCK: AccountScope = scope("block", &["user"], Some(("blocking", Write)), false);

/// `:read_user_interaction_limits` (`user_interaction_limits_reader`,
/// scope `read:user`; `interaction_limits: read`).
pub const READ_USER_INTERACTION_LIMITS: AccountScope =
    scope("read_user_interaction_limits", &["read:user"], Some(("interaction_limits", Read)), false);

/// `:write_user_interaction_limits` (`user_interaction_limits_writer`,
/// scope `user`; `interaction_limits: write`).
pub const WRITE_USER_INTERACTION_LIMITS: AccountScope =
    scope("write_user_interaction_limits", &["user"], Some(("interaction_limits", Write)), false);

/// `:create_gist`, `:update_gist`, `:delete_gist`, `:fork_gist`,
/// `:star_gist`, `:unstar_gist`, `:create_gist_comment`,
/// `:update_gist_comment`, `:delete_gist_comment` (`gist_creator`,
/// `gist_editor`, `gist_forker`, `gist_starrer`, `gist_comment_*`,
/// `roles.rb:2446-2567`): OAuth needs `scope?(user, "gist")`, granular
/// actors `gists: write`.
pub const WRITE_GISTS: AccountScope = scope("create_gist", &["gist"], Some(("gists", Write)), false);

/// `:migration_export` for a user (`migration_access.rb:10`, role
/// `user_exporter`, `roles.rb:2021`): `scope?(actor, "repo") &&
/// scope?(actor, "user")`; not enabled for granular actors.
pub const USER_MIGRATION_EXPORT: AccountScope =
    AccountScope {
        verb: "migration_export",
        scopes: &["repo"],
        also: &["user"],
        permission: None,
        installations: false,
        oauth_apps: true,
    };

/// `:read_user_audit_log` (`user_audit_log_reader`, scope `user`; only
/// personal access tokens and basic auth).
pub const READ_USER_AUDIT_LOG: AccountScope = scope("read_user_audit_log", &["user"], None, false);

/// `:read_user_dashboard` (`user_self_reader`, scope `read:user`).
pub const READ_USER_DASHBOARD: AccountScope = scope("read_user_dashboard", &["read:user"], None, false);

/// `:read_packages` (`packages_reader_v2`, scope `read:packages`; the
/// `packages: read` permission on the owner).
pub const READ_PACKAGES: AccountScope = scope("read_packages", &["read:packages"], Some(("packages", Read)), true);

/// `:write_packages` (`packages_writer_v2`, scope `write:packages`;
/// `packages: write`).
pub const WRITE_PACKAGES: AccountScope =
    scope("write_packages", &["write:packages"], Some(("packages", Write)), true);

/// `:delete_packages` (`packages_deleter_v2`: scope `read:packages` and
/// `scope?(user, "delete:packages")`; `packages: write`).
pub const DELETE_PACKAGES: AccountScope = AccountScope {
    verb: "delete_packages",
    scopes: &["read:packages"],
    also: &["delete:packages"],
    permission: Some(("packages", Write)),
    installations: true,
    oauth_apps: true,
};

/// `:notification_dashboard` (`notification_dashboard_reader`, scope
/// `notifications repo`, `roles.rb:3077`; not enabled for granular actors).
pub const NOTIFICATIONS: AccountScope = scope("notification_dashboard", &["notifications", "repo"], None, false);

// ---------------------------------------------------------- organizations

/// `org_member_reader` (scope `read:org repo user`, `roles.rb:1146`;
/// `members: read`): `:get_org_private`, `:list_private_org_members`,
/// `:get_member`, `:list_member_repositories`, `:list_teams`.
pub const READ_ORG_MEMBERS: AccountScope =
    scope("list_private_org_members", &["read:org", "repo", "user"], Some(("members", Read)), true);

/// `:list_outside_collaborators` (`org_outside_collaborator_reader`,
/// scope `read:org repo`; `members: read`).
pub const LIST_OUTSIDE_COLLABORATORS: AccountScope =
    scope("list_outside_collaborators", &["read:org", "repo"], Some(("members", Read)), true);

/// `:manage_org_users`, `:remove_outside_collaborator`
/// (`orgs_access.rb:115`: `v3_org_admin`, scope `admin:org repo`; granular
/// actors `org_member_writer`, `members: write`).
pub const MANAGE_ORG_USERS: AccountScope =
    scope("manage_org_users", &["admin:org", "repo"], Some(("members", Write)), true);

/// `:list_current_user_accessible_orgs` (`user_self_accessible_orgs_lister`,
/// scope `read:org repo user`). Without it `/user/orgs` lists public
/// memberships only (`organizations.rb:15`); the endpoint has no permission
/// set, so granular actors get the public list.
pub const LIST_CURRENT_USER_ACCESSIBLE_ORGS: AccountScope =
    scope("list_current_user_accessible_orgs", &["read:org", "repo", "user"], None, false);

/// `:list_associated_public_org_owned_repos` (role
/// `associated_public_org_owned_repo_lister`, scope `public_repo read:org`,
/// `roles.rb:152`, no block). `GET /user/repos` lists organization-owned
/// repositories only when it passes (`repositories.rb:120`); granular
/// actors carry no scopes, so `Scope#allowed_by?` passes them (the caller
/// treats them as passing: there is no permission to check).
pub const LIST_ASSOCIATED_PUBLIC_ORG_OWNED_REPOS: AccountScope =
    scope("list_associated_public_org_owned_repos", &["public_repo", "read:org"], None, false);

/// `Api::AccessControl.scope?(current_user, "repo")`, which search uses to
/// decide whether a viewer's private repositories are searched
/// (`search.rb`, `can_search_private`). Scope-less credentials pass in
/// legacy; granular actors are refused here (no permission is modelled for
/// the private search filter), so they search public data only.
pub const SEARCH_PRIVATE: AccountScope = scope("search_private", &["repo"], None, false);

/// `:get_current_user_org_membership` (`user_self_org_membership_reader`,
/// scope `read:org repo user`; `members: read`).
pub const GET_CURRENT_USER_ORG_MEMBERSHIP: AccountScope =
    scope("get_current_user_org_membership", &["read:org", "repo", "user"], Some(("members", Read)), true);

/// `:update_current_user_org_membership`, `:publicize_membership`
/// (`user_self_org_membership_writer`, scope `write:org repo user`;
/// `members: write`).
pub const UPDATE_CURRENT_USER_ORG_MEMBERSHIP: AccountScope =
    scope("update_current_user_org_membership", &["write:org", "repo", "user"], Some(("members", Write)), true);

/// `:create_team` (`team_creator`, scope `admin:org repo`; `members: write`).
pub const CREATE_TEAM: AccountScope = scope("create_team", &["admin:org", "repo"], Some(("members", Write)), true);

/// `:admin_team`, `:admin_team_membership` (`v3_org_admin` /
/// `team_maintainer`, scope `admin:org repo`; `members: write`).
pub const ADMIN_TEAM: AccountScope = scope("admin_team", &["admin:org", "repo"], Some(("members", Write)), true);

/// `:get_team`, `:get_team_membership` (`team_member_reader`, scope
/// `read:org repo user`; `members: read`).
pub const GET_TEAM: AccountScope = scope("get_team", &["read:org", "repo", "user"], Some(("members", Read)), true);

/// `:get_team_repo`, `:list_team_repos` (`team_repo_reader`, scope
/// `read:org repo user`; `members: read`).
pub const GET_TEAM_REPO: AccountScope =
    scope("get_team_repo", &["read:org", "repo", "user"], Some(("members", Read)), true);

/// `:view_org_settings` (`organization_administration_reader`, scope
/// `admin:org repo`; `organization_administration: read`).
pub const VIEW_ORG_SETTINGS: AccountScope =
    scope("view_org_settings", &["admin:org", "repo"], Some(("organization_administration", Read)), true);

/// `:view_org_usage` (`organization_usage_reader`, scope `admin:org repo`;
/// `organization_administration: read`).
pub const VIEW_ORG_USAGE: AccountScope =
    scope("view_org_usage", &["admin:org", "repo"], Some(("organization_administration", Read)), true);

/// `:update_org` (`organization_administration_writer`, scope
/// `admin:org repo`; `organization_administration: write`).
pub const UPDATE_ORG: AccountScope =
    scope("update_org", &["admin:org", "repo"], Some(("organization_administration", Write)), true);

/// `:get_org_plan` (`organization_plan_reader`, scope `read:org`;
/// `organization_plan: read`).
pub const GET_ORG_PLAN: AccountScope =
    scope("get_org_plan", &["read:org"], Some(("organization_plan", Read)), true);

/// `:read_org_blocks` (`organization_blocks_reader`, scope `admin:org
/// repo`; `organization_user_blocking: read`).
pub const READ_ORG_BLOCKS: AccountScope =
    scope("read_org_blocks", &["admin:org", "repo"], Some(("organization_user_blocking", Read)), true);

/// `:manage_org_blocks` (`organization_blocks_writer`, scope `admin:org
/// repo`; `organization_user_blocking: write`).
pub const MANAGE_ORG_BLOCKS: AccountScope =
    scope("manage_org_blocks", &["admin:org", "repo"], Some(("organization_user_blocking", Write)), true);

/// `:read_organization_interaction_limits`
/// (`organization_interaction_limits_reader`, scope `admin:org`;
/// `organization_administration: read`).
pub const READ_ORG_INTERACTION_LIMITS: AccountScope = scope(
    "read_organization_interaction_limits",
    &["admin:org"],
    Some(("organization_administration", Read)),
    true,
);

/// `:set_organization_interaction_limits`
/// (`organization_interaction_limits_writer`, scope `admin:org`;
/// `organization_administration: write`).
pub const SET_ORG_INTERACTION_LIMITS: AccountScope = scope(
    "set_organization_interaction_limits",
    &["admin:org"],
    Some(("organization_administration", Write)),
    true,
);

/// `:read_org_audit_log_via_api` (`audit_log_access.rb:5`): `org_admin`
/// (scope `admin:org`), `v4_organization_administration_reader` (scope
/// `read:org`), `org_audit_log_reader` (`admin:org` or `read:audit_log`);
/// `organization_administration: read`.
pub const READ_ORG_AUDIT_LOG: AccountScope = scope(
    "read_org_audit_log_via_api",
    &["admin:org", "read:org", "read:audit_log"],
    Some(("organization_administration", Read)),
    true,
);

/// `:write_migration` (`org_admin`, scope `admin:org`; not enabled for
/// granular actors).
pub const WRITE_MIGRATION: AccountScope = scope("write_migration", &["admin:org"], None, false);

/// `:migration_export` for an organization (`octoshift_exporter`,
/// `roles.rb:6065`): `admin:org` and `repo`, never an OAuth app or a
/// granular actor.
pub const ORG_MIGRATION_EXPORT: AccountScope = AccountScope {
    verb: "migration_export",
    scopes: &["admin:org"],
    also: &["repo"],
    permission: None,
    installations: false,
    oauth_apps: false,
};

/// `:org_scim_reader` / SAML identities (`v3_org_admin`, scope
/// `admin:org repo`; `members: read` for granular actors through
/// `org_member_reader`).
pub const ORG_SCIM_READER: AccountScope =
    scope("org_scim_reader", &["admin:org", "repo"], Some(("members", Read)), true);

/// `:view_org_external_identities`, `:view_org_identity_provider`
/// (`org_admin_reader`, scope `read:org`; granular actors
/// `installation_org_member_writer` / `organization_administration: read`).
pub const VIEW_ORG_EXTERNAL_IDENTITIES: AccountScope = scope(
    "view_org_external_identities",
    &["read:org"],
    Some(("organization_administration", Read)),
    true,
);

/// `:authorized_org_credentials_reader` (`orgs_access.rb:492`,
/// `v4_organization_administration_reader`, scope `read:org`;
/// `organization_administration: read`).
pub const READ_ORG_CREDENTIALS: AccountScope = scope(
    "authorized_org_credentials_reader",
    &["read:org"],
    Some(("organization_administration", Read)),
    true,
);

/// `:authorized_org_credentials_writer` (`orgs_access.rb:497`,
/// `v4_organization_administration_writer`, scope `admin:org`;
/// `organization_administration: write`).
pub const WRITE_ORG_CREDENTIALS: AccountScope = scope(
    "authorized_org_credentials_writer",
    &["admin:org"],
    Some(("organization_administration", Write)),
    true,
);

/// `:admin_org_hooks` (`org_hook_reader` / `org_hook_writer`, scope
/// `admin:org_hook`; `organization_hooks: read` / `write`).
pub const READ_ORG_HOOKS: AccountScope =
    scope("read_org_hook", &["admin:org_hook"], Some(("organization_hooks", Read)), true);

/// See [`READ_ORG_HOOKS`].
pub const WRITE_ORG_HOOKS: AccountScope =
    scope("update_org_hook", &["admin:org_hook"], Some(("organization_hooks", Write)), true);

// ------------------------------------------------------- organization Actions

/// `:read_actions_secrets_org` (`actions_access.rb:70`,
/// `organization_actions_secrets_reader`, scope `admin:org`;
/// `organization_secrets: read`).
pub const READ_ORG_ACTIONS_SECRETS: AccountScope =
    scope("read_actions_secrets_org", &["admin:org"], Some(("organization_secrets", Read)), true);

/// `:write_actions_secrets_org` (`organization_actions_secrets_writer`,
/// scope `admin:org`; `organization_secrets: write`).
pub const WRITE_ORG_ACTIONS_SECRETS: AccountScope =
    scope("write_actions_secrets_org", &["admin:org"], Some(("organization_secrets", Write)), true);

/// `:read_actions_variables_org` (`organization_actions_variables_reader`,
/// scope `admin:org`; `organization_actions_variables: read`).
pub const READ_ORG_ACTIONS_VARIABLES: AccountScope =
    scope("read_actions_variables_org", &["admin:org"], Some(("organization_actions_variables", Read)), true);

/// `:write_actions_variables_org` (`organization_actions_variables_writer`,
/// scope `admin:org`; `organization_actions_variables: write`).
pub const WRITE_ORG_ACTIONS_VARIABLES: AccountScope =
    scope("write_actions_variables_org", &["admin:org"], Some(("organization_actions_variables", Write)), true);

/// `:read_actions_settings_org` (`organization_actions_settings_reader`,
/// scope `admin:org`; `organization_administration: read`).
pub const READ_ORG_ACTIONS_SETTINGS: AccountScope =
    scope("read_actions_settings_org", &["admin:org"], Some(("organization_administration", Read)), true);

/// `:write_actions_settings_org` (`organization_actions_settings_writer`,
/// scope `admin:org`; `organization_administration: write`).
pub const WRITE_ORG_ACTIONS_SETTINGS: AccountScope =
    scope("write_actions_settings_org", &["admin:org"], Some(("organization_administration", Write)), true);

/// `:read_org_self_hosted_runners_or_runners_and_runner_groups`
/// (`org_self_hosted_runners_or_runners_and_runner_groups_reader`, scope
/// `admin:org`; `organization_self_hosted_runners: read`).
pub const READ_ORG_RUNNERS: AccountScope = scope(
    "read_org_self_hosted_runners_or_runners_and_runner_groups",
    &["admin:org"],
    Some(("organization_self_hosted_runners", Read)),
    true,
);

/// The writer of [`READ_ORG_RUNNERS`]: `organization_self_hosted_runners:
/// write`.
pub const WRITE_ORG_RUNNERS: AccountScope = scope(
    "write_org_self_hosted_runners_or_runners_and_runner_groups",
    &["admin:org"],
    Some(("organization_self_hosted_runners", Write)),
    true,
);

/// `:read_org_actions_cache`, `:read_org_oidc_sub_template`,
/// `:read_required_workflows` (`v4_organization_administration_reader`,
/// scope `read:org`; `organization_administration: read`).
pub const READ_ORG_ACTIONS_ADMINISTRATION: AccountScope =
    scope("read_org_oidc_sub_template", &["read:org"], Some(("organization_administration", Read)), true);

/// `:write_org_oidc_sub_template`, `:write_required_workflows`
/// (`v4_organization_administration_writer`, scope `admin:org`;
/// `organization_administration: write`).
pub const WRITE_ORG_ACTIONS_ADMINISTRATION: AccountScope =
    scope("write_org_oidc_sub_template", &["admin:org"], Some(("organization_administration", Write)), true);

/// Every constant, for tests and documentation.
pub const ALL: &[AccountScope] = &[
    READ_ORG_ACTIONS_SECRETS,
    WRITE_ORG_ACTIONS_SECRETS,
    READ_ORG_ACTIONS_VARIABLES,
    WRITE_ORG_ACTIONS_VARIABLES,
    READ_ORG_ACTIONS_SETTINGS,
    WRITE_ORG_ACTIONS_SETTINGS,
    READ_ORG_RUNNERS,
    WRITE_ORG_RUNNERS,
    READ_ORG_ACTIONS_ADMINISTRATION,
    WRITE_ORG_ACTIONS_ADMINISTRATION,
    READ_USER_PRIVATE,
    READ_USER_PLAN,
    LIST_USER_EMAILS,
    WRITE_USER_EMAILS,
    READ_USER_FOLLOWERS,
    FOLLOW,
    READ_BLOCKS,
    BLOCK,
    READ_USER_INTERACTION_LIMITS,
    WRITE_USER_INTERACTION_LIMITS,
    WRITE_GISTS,
    USER_MIGRATION_EXPORT,
    READ_USER_AUDIT_LOG,
    READ_USER_DASHBOARD,
    READ_PACKAGES,
    WRITE_PACKAGES,
    DELETE_PACKAGES,
    NOTIFICATIONS,
    READ_ORG_MEMBERS,
    LIST_OUTSIDE_COLLABORATORS,
    MANAGE_ORG_USERS,
    LIST_CURRENT_USER_ACCESSIBLE_ORGS,
    LIST_ASSOCIATED_PUBLIC_ORG_OWNED_REPOS,
    SEARCH_PRIVATE,
    GET_CURRENT_USER_ORG_MEMBERSHIP,
    UPDATE_CURRENT_USER_ORG_MEMBERSHIP,
    CREATE_TEAM,
    ADMIN_TEAM,
    GET_TEAM,
    GET_TEAM_REPO,
    VIEW_ORG_SETTINGS,
    VIEW_ORG_USAGE,
    UPDATE_ORG,
    GET_ORG_PLAN,
    READ_ORG_BLOCKS,
    MANAGE_ORG_BLOCKS,
    READ_ORG_INTERACTION_LIMITS,
    SET_ORG_INTERACTION_LIMITS,
    READ_ORG_AUDIT_LOG,
    WRITE_MIGRATION,
    ORG_MIGRATION_EXPORT,
    ORG_SCIM_READER,
    VIEW_ORG_EXTERNAL_IDENTITIES,
    READ_ORG_CREDENTIALS,
    WRITE_ORG_CREDENTIALS,
    READ_ORG_HOOKS,
    WRITE_ORG_HOOKS,
];
