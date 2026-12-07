//! What a token permits, as a `gitvault_core::auth::CredentialGrant`. The
//! authorizer intersects it with the user's abilities ("credentials only
//! narrow", fundamental 07, decision 5).
//!
//! Legacy:
//! - Classic scopes: `Api::AccessControl.oauth_allows_access?`
//!   (`lib/github/egress.rb:15-17`): `public_repo` on public repositories,
//!   `repo` otherwise. Reads of public repositories need no scope
//!   (`config/access_control/repos_access.rb:33-62`,
//!   `access.allow(:everyone) { resource.public? }` for `:get_ref` / `:list_refs`).
//! - The `workflow` scope and the `workflows: write` permission:
//!   `RefUpdates::WorkflowUpdatesPolicy#auth_via_pat_without_workflow_scope`,
//!   `#auth_via_oauth_app_without_workflow_scope` and
//!   `#auth_via_programmatic_access_without_workflow_permission`
//!   (`packages/actions/app/models/ref_updates/workflow_updates_policy.rb`).
//! - Fine-grained refs permissions: `contents: read` / `contents: write`
//!   (`config/access_control/programmatic_access.yaml:11538-11690`).

use gitvault_core::auth::{AccountFacts, AccountLevel, AccountScope, Action, CredentialGrant, CredentialKind, RepoFacts};

use crate::format::TokenKind;
use crate::scopes;
use crate::token::{FineGrantedAccess, PermissionLevel, Target, TokenAccess};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenGrant {
    /// Classic OAuth scopes (PAT classic, OAuth app, user-to-server).
    Classic { kind: CredentialKind, scopes: Vec<String> },
    /// Fine-grained personal access token.
    FineGrained(FineGrantedAccess),
}

impl TokenGrant {
    pub fn new(kind: TokenKind, access: &TokenAccess) -> Self {
        match access {
            TokenAccess::Scopes(s) => TokenGrant::Classic { kind: credential_kind(kind), scopes: s.clone() },
            TokenAccess::FineGrained(g) => TokenGrant::FineGrained(g.clone()),
        }
    }
}

/// The credential kind, for legacy messages. A 40-hex legacy token is an OAuth token.
pub fn credential_kind(kind: TokenKind) -> CredentialKind {
    match kind {
        TokenKind::ClassicPat => CredentialKind::PersonalAccessToken,
        TokenKind::OAuth | TokenKind::LegacyHex => CredentialKind::OauthApp,
        TokenKind::UserToServer => CredentialKind::App,
        TokenKind::FineGrained => CredentialKind::FineGrainedToken,
    }
}

fn has(granted: &[String], scope: &str) -> bool {
    scopes::satisfies_any(granted, &[scope])
}

/// The fine-grained permission a repository-resource action needs, for the
/// actions that map to exactly one.
fn resource_permission(action: Action) -> Option<(&'static str, PermissionLevel)> {
    use PermissionLevel::{Read, Write};
    Some(match action {
        Action::ReadIssues => ("issues", Read),
        Action::WriteIssues => ("issues", Write),
        Action::ReadPullRequests => ("pull_requests", Read),
        Action::WritePullRequests => ("pull_requests", Write),
        Action::ReadDiscussions => ("discussions", Read),
        Action::WriteDiscussions => ("discussions", Write),
        Action::ReadActions => ("actions", Read),
        Action::WriteActions => ("actions", Write),
        Action::ReadSecrets => ("secrets", Read),
        Action::WriteSecrets => ("secrets", Write),
        Action::ReadVariables => ("actions_variables", Read),
        Action::WriteVariables => ("actions_variables", Write),
        Action::ReadEnvironments => ("environments", Read),
        Action::WriteEnvironments => ("environments", Write),
        Action::ReadAdministration => ("administration", Read),
        Action::ReadPages => ("pages", Read),
        Action::WritePages => ("pages", Write),
        Action::ReadRepoHooks => ("repository_hooks", Read),
        Action::WriteRepoHooks | Action::AdminRepoHooks => ("repository_hooks", Write),
        Action::ReadSecurityEvents => ("security_events", Read),
        Action::WriteSecurityEvents => ("security_events", Write),
        _ => return None,
    })
}

/// `oauth_allows_access?(user, repo)`.
fn oauth_allows_access(granted: &[String], repo: &RepoFacts) -> bool {
    has(granted, if repo.public { "public_repo" } else { "repo" })
}

impl CredentialGrant for TokenGrant {
    fn kind(&self) -> CredentialKind {
        match self {
            TokenGrant::Classic { kind, .. } => *kind,
            TokenGrant::FineGrained(_) => CredentialKind::FineGrainedToken,
        }
    }

    fn permits(&self, action: Action, repo: &RepoFacts) -> bool {
        // `access.allow(:everyone) { resource.public? }` on every read.
        if action.public_read() && repo.public {
            return true;
        }
        match self {
            TokenGrant::Classic { scopes, .. } => {
                let base = oauth_allows_access(scopes, repo);
                match action {
                    Action::WriteWorkflowRef => base && has(scopes, "workflow"),
                    // `role :repo_deleter, scope: "delete_repo"` (roles.rb:982):
                    // the scope alone, no `oauth_allows_access?`.
                    Action::DeleteRepo => has(scopes, "delete_repo"),
                    // `oauth_allows_status_access?` / `oauth_allows_deploy_access?`
                    // (egress.rb:34-44): the narrow scope, or `public_repo`
                    // on a public repository.
                    Action::WriteStatuses => has(scopes, "repo:status") || (repo.public && has(scopes, "public_repo")),
                    Action::WriteDeployments => {
                        has(scopes, "repo_deployment") || (repo.public && has(scopes, "public_repo"))
                    }
                    // Check writers are granular actors only (roles.rb:3495-3555).
                    Action::WriteChecks => false,
                    // `role :status_reader, scope: "repo:status"`,
                    // `role :deployment_lister, scope: "repo_deployment"`
                    // (roles.rb:988, 1001); check readers fall back to
                    // `oauth_allows_access?` (roles.rb:3490, 3544).
                    Action::ReadStatuses => has(scopes, "repo:status"),
                    Action::ReadDeployments => has(scopes, "repo_deployment"),
                    Action::ReadChecks => base,
                    // Secrets and variables: `repo` whatever the visibility
                    // (a `public_repo` token never reaches them).
                    // Environment secrets and variables follow the
                    // repository ones (the docs ask for `repo`).
                    Action::ReadSecrets
                    | Action::WriteSecrets
                    | Action::ReadVariables
                    | Action::WriteVariables
                    | Action::ReadEnvironments
                    | Action::WriteEnvironments => has(scopes, "repo"),
                    // `role :repo_hook_*, scope: "...:repo_hook"`
                    // (roles.rb:1028-1052), without `oauth_allows_access?`.
                    Action::ReadRepoHooks => has(scopes, "read:repo_hook"),
                    Action::WriteRepoHooks => has(scopes, "write:repo_hook"),
                    Action::AdminRepoHooks => has(scopes, "admin:repo_hook"),
                    // `scope?(actor, "security_events")`, else `public_repo`
                    // on a public repository (roles.rb:5213-5216, 5232-5235).
                    Action::ReadSecurityEvents | Action::WriteSecurityEvents => {
                        has(scopes, "security_events") || (repo.public && has(scopes, "public_repo"))
                    }
                    Action::ReadRefs
                    | Action::ReadMetadata
                    | Action::WriteRef
                    | Action::AdminRepo
                    | Action::EditRepo
                    | Action::ReadAdministration
                    | Action::BypassBranchProtection
                    | Action::ReadIssues
                    | Action::WriteIssues
                    | Action::ReadPullRequests
                    | Action::WritePullRequests
                    | Action::ReadDiscussions
                    | Action::WriteDiscussions
                    | Action::ReadActions
                    | Action::WriteActions
                    | Action::ReadPages
                    | Action::WritePages
                    | Action::AdminPages
                    | Action::Fork => base,
                }
            }
            TokenGrant::FineGrained(access) => {
                let Some(grant) = fine_grained_grant(access, repo) else { return false };
                match action {
                    Action::ReadRefs => grant.allows("contents", PermissionLevel::Read),
                    // Every fine-grained token holds `metadata: read` on the
                    // repositories it covers (legacy makes it mandatory).
                    Action::ReadMetadata => true,
                    Action::EditRepo | Action::DeleteRepo => grant.allows("administration", PermissionLevel::Write),
                    Action::WriteRef => grant.allows("contents", PermissionLevel::Write),
                    Action::WriteWorkflowRef => {
                        grant.allows("contents", PermissionLevel::Write) && grant.allows("workflows", PermissionLevel::Write)
                    }
                    Action::BypassBranchProtection => grant.allows("administration", PermissionLevel::Write),
                    Action::WriteStatuses => grant.allows("statuses", PermissionLevel::Write),
                    Action::WriteDeployments => grant.allows("deployments", PermissionLevel::Write),
                    Action::WriteChecks => grant.allows("checks", PermissionLevel::Write),
                    Action::ReadStatuses => grant.allows("statuses", PermissionLevel::Read),
                    Action::ReadDeployments => grant.allows("deployments", PermissionLevel::Read),
                    Action::ReadChecks => grant.allows("checks", PermissionLevel::Read),
                    Action::AdminPages => {
                        grant.allows("pages", PermissionLevel::Write)
                            && grant.allows("administration", PermissionLevel::Write)
                    }
                    // `actor.installed_on_all_repositories? &&
                    // permissions["administration"] == :write`.
                    Action::Fork => {
                        grant.allows("contents", PermissionLevel::Read)
                            && grant.repository_selection == crate::token::RepositorySelection::All
                            && grant.allows("administration", PermissionLevel::Write)
                    }
                    Action::ReadIssues
                    | Action::WriteIssues
                    | Action::ReadPullRequests
                    | Action::WritePullRequests
                    | Action::ReadDiscussions
                    | Action::WriteDiscussions
                    | Action::ReadActions
                    | Action::WriteActions
                    | Action::ReadSecrets
                    | Action::WriteSecrets
                    | Action::ReadVariables
                    | Action::WriteVariables
                    | Action::ReadEnvironments
                    | Action::WriteEnvironments
                    | Action::ReadAdministration
                    | Action::ReadPages
                    | Action::WritePages
                    | Action::ReadRepoHooks
                    | Action::WriteRepoHooks
                    | Action::AdminRepoHooks
                    | Action::ReadSecurityEvents
                    | Action::WriteSecurityEvents => {
                        resource_permission(action).is_some_and(|(permission, level)| grant.allows(permission, level))
                    }
                    // Repository administration is not one fine-grained
                    // permission in legacy; fail closed (as gitvault-apps does).
                    Action::AdminRepo => false,
                }
            }
        }
    }

    fn discloses(&self, repo: &RepoFacts) -> bool {
        match self {
            TokenGrant::Classic { .. } => false,
            TokenGrant::FineGrained(access) => repo.public || fine_grained_grant(access, repo).is_some(),
        }
    }

    /// Classic tokens: one of the scope's `scopes` and all of its `also`
    /// (with the scope hierarchy); user-to-server tokens carry no scopes in
    /// legacy and their app permissions are not readable here, so they
    /// fail closed. Fine-grained tokens: the permission on their grant for
    /// the account (`resources.<permission>.readable_by?/writable_by?`).
    fn permits_account(&self, scope: &AccountScope, account: &AccountFacts) -> bool {
        match self {
            TokenGrant::Classic { kind: CredentialKind::App, .. } => false,
            TokenGrant::Classic { kind, scopes } => {
                (scope.oauth_apps || *kind != CredentialKind::OauthApp)
                    && scopes::satisfies_any(scopes, scope.scopes)
                    && scope.also.iter().all(|s| has(scopes, s))
            }
            TokenGrant::FineGrained(access) => {
                let Some((permission, level)) = scope.permission else { return false };
                let level = match level {
                    AccountLevel::Read => PermissionLevel::Read,
                    AccountLevel::Write => PermissionLevel::Write,
                    AccountLevel::Admin => PermissionLevel::Admin,
                };
                access.grant_for(account_target(account)).is_some_and(|g| g.allows(permission, level))
            }
        }
    }

    fn discloses_account(&self, account: &AccountFacts) -> bool {
        match self {
            TokenGrant::Classic { .. } => false,
            TokenGrant::FineGrained(access) => access.grant_for(account_target(account)).is_some(),
        }
    }
}

fn account_target(account: &AccountFacts) -> Target {
    if account.is_org {
        Target::Organization(account.id)
    } else {
        Target::User(account.id)
    }
}

/// The grant for the repository's owner, when it covers the repository.
fn fine_grained_grant<'a>(access: &'a FineGrantedAccess, repo: &RepoFacts) -> Option<&'a crate::token::Grant> {
    let target = if repo.owner_is_org { Target::Organization(repo.owner_id) } else { Target::User(repo.owner_id) };
    access.grant_for(target).filter(|g| g.covers_repository(repo.id.get()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::{Grant, RepositorySelection};
    use gitvault_core::RepoId;

    fn repo(public: bool) -> RepoFacts {
        RepoFacts { id: RepoId::new(5).unwrap(), public, owner_id: 10, owner_is_org: true }
    }
    fn classic(s: &[&str]) -> TokenGrant {
        TokenGrant::Classic { kind: CredentialKind::PersonalAccessToken, scopes: s.iter().map(|x| x.to_string()).collect() }
    }

    #[test]
    fn classic_scopes() {
        let none = classic(&[]);
        assert!(none.permits(Action::ReadRefs, &repo(true)));
        assert!(!none.permits(Action::ReadRefs, &repo(false)));
        assert!(!none.permits(Action::WriteRef, &repo(true)));

        let public = classic(&["public_repo"]);
        assert!(public.permits(Action::WriteRef, &repo(true)));
        assert!(!public.permits(Action::WriteRef, &repo(false)));
        assert!(!public.permits(Action::WriteWorkflowRef, &repo(true)));

        let full = classic(&["repo"]);
        for a in [Action::ReadRefs, Action::WriteRef, Action::AdminRepo] {
            assert!(full.permits(a, &repo(false)));
            assert!(full.permits(a, &repo(true)));
        }
        assert!(!full.permits(Action::WriteWorkflowRef, &repo(false)));
        assert!(classic(&["repo", "workflow"]).permits(Action::WriteWorkflowRef, &repo(false)));
    }

    #[test]
    fn fine_grained() {
        let g = |perms: &[(&str, PermissionLevel)], sel, owner| {
            TokenGrant::FineGrained(FineGrantedAccess {
                grants: vec![Grant {
                    target: owner,
                    repository_selection: sel,
                    repository_ids: vec![5],
                    permissions: perms.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
                }],
            })
        };
        let w = g(&[("contents", PermissionLevel::Write)], RepositorySelection::Subset, Target::Organization(10));
        assert!(w.permits(Action::ReadRefs, &repo(false)));
        assert!(w.permits(Action::WriteRef, &repo(false)));
        assert!(!w.permits(Action::WriteWorkflowRef, &repo(false)));
        assert!(!w.permits(Action::AdminRepo, &repo(false)));
        // Another owner's grant does not reach the repository.
        let other = g(&[("contents", PermissionLevel::Write)], RepositorySelection::All, Target::User(10));
        assert!(!other.permits(Action::ReadRefs, &repo(false)));
        assert!(other.permits(Action::ReadRefs, &repo(true)));
        let none = g(&[("contents", PermissionLevel::Write)], RepositorySelection::None, Target::Organization(10));
        assert!(!none.permits(Action::WriteRef, &repo(false)));
        let wf = g(
            &[("contents", PermissionLevel::Write), ("workflows", PermissionLevel::Write)],
            RepositorySelection::All,
            Target::Organization(10),
        );
        assert!(wf.permits(Action::WriteWorkflowRef, &repo(false)));

        // contents: write does not stand in for the narrower permissions.
        for a in [Action::WriteStatuses, Action::WriteDeployments, Action::WriteChecks] {
            assert!(!w.permits(a, &repo(false)), "{a:?}");
        }
        let s = g(&[("statuses", PermissionLevel::Write)], RepositorySelection::All, Target::Organization(10));
        assert!(s.permits(Action::WriteStatuses, &repo(false)));
        assert!(!s.permits(Action::WriteRef, &repo(false)));
        let d = g(&[("deployments", PermissionLevel::Write)], RepositorySelection::All, Target::Organization(10));
        assert!(d.permits(Action::WriteDeployments, &repo(false)));
        let c = g(&[("checks", PermissionLevel::Write)], RepositorySelection::All, Target::Organization(10));
        assert!(c.permits(Action::WriteChecks, &repo(false)));
    }

    /// `oauth_allows_status_access?` / `oauth_allows_deploy_access?`
    /// (egress.rb:34-44); check writers are granular only.
    #[test]
    fn classic_narrow_scopes() {
        let status = classic(&["repo:status"]);
        assert!(status.permits(Action::WriteStatuses, &repo(false)));
        assert!(!status.permits(Action::WriteRef, &repo(false)));
        assert!(!status.permits(Action::WriteDeployments, &repo(false)));
        let deploy = classic(&["repo_deployment"]);
        assert!(deploy.permits(Action::WriteDeployments, &repo(false)));
        assert!(!deploy.permits(Action::WriteStatuses, &repo(false)));
        let public = classic(&["public_repo"]);
        assert!(public.permits(Action::WriteStatuses, &repo(true)));
        assert!(!public.permits(Action::WriteStatuses, &repo(false)));
        assert!(public.permits(Action::WriteDeployments, &repo(true)));
        let full = classic(&["repo"]);
        assert!(full.permits(Action::WriteStatuses, &repo(false)));
        assert!(full.permits(Action::WriteDeployments, &repo(false)));
        assert!(!full.permits(Action::WriteChecks, &repo(false)));
    }

    /// `status_reader` / `deployment_lister` (scope `repo:status` /
    /// `repo_deployment`), check readers `oauth_allows_access?`; everyone
    /// reads them on a public repository.
    #[test]
    fn classic_status_deployment_and_check_reads() {
        let reads = [Action::ReadStatuses, Action::ReadDeployments, Action::ReadChecks];
        for a in reads {
            assert!(classic(&[]).permits(a, &repo(true)), "{a:?}");
            assert!(!classic(&[]).permits(a, &repo(false)), "{a:?}");
            assert!(classic(&["repo"]).permits(a, &repo(false)), "{a:?}");
        }
        let status = classic(&["repo:status"]);
        assert!(status.permits(Action::ReadStatuses, &repo(false)));
        assert!(!status.permits(Action::ReadDeployments, &repo(false)));
        assert!(!status.permits(Action::ReadChecks, &repo(false)));
        let deploy = classic(&["repo_deployment"]);
        assert!(deploy.permits(Action::ReadDeployments, &repo(false)));
        assert!(!deploy.permits(Action::ReadStatuses, &repo(false)));
        // `public_repo` does not read a private repository's checks.
        assert!(!classic(&["public_repo"]).permits(Action::ReadChecks, &repo(false)));
    }

    /// Fine-grained reads need the narrow permission; `contents` does not
    /// stand in for it.
    #[test]
    fn fine_grained_status_deployment_and_check_reads() {
        let g = |perm: &str, level| {
            TokenGrant::FineGrained(FineGrantedAccess {
                grants: vec![Grant {
                    target: Target::Organization(10),
                    repository_selection: RepositorySelection::All,
                    repository_ids: vec![],
                    permissions: [(perm.to_string(), level)].into_iter().collect(),
                }],
            })
        };
        let contents = g("contents", PermissionLevel::Write);
        for a in [Action::ReadStatuses, Action::ReadDeployments, Action::ReadChecks] {
            assert!(!contents.permits(a, &repo(false)), "{a:?}");
            assert!(contents.permits(a, &repo(true)), "{a:?}");
        }
        for (perm, a) in
            [("statuses", Action::ReadStatuses), ("deployments", Action::ReadDeployments), ("checks", Action::ReadChecks)]
        {
            assert!(g(perm, PermissionLevel::Read).permits(a, &repo(false)), "{a:?}");
            assert!(g(perm, PermissionLevel::Write).permits(a, &repo(false)), "{a:?}");
            assert!(!g(perm, PermissionLevel::Read).permits(Action::ReadRefs, &repo(false)), "{a:?}");
        }
    }

    // ------------------------------------------------- account scopes

    use gitvault_core::auth::account::{self as acct, AccountScope};

    fn user(id: u64) -> AccountFacts {
        AccountFacts { id, is_org: false }
    }
    fn org(id: u64) -> AccountFacts {
        AccountFacts { id, is_org: true }
    }
    fn allows(g: &TokenGrant, s: AccountScope, on: AccountFacts) -> bool {
        g.permits_account(&s, &on)
    }

    /// `user` implies `read:user`, `user:email` and `user:follow`
    /// (access_control.rb scope parents); the narrow scopes do not imply
    /// `user`.
    #[test]
    fn user_scope_family() {
        let me = user(7);
        let full = classic(&["user"]);
        for s in [
            acct::READ_USER_PRIVATE,
            acct::LIST_USER_EMAILS,
            acct::WRITE_USER_EMAILS,
            acct::FOLLOW,
            acct::READ_BLOCKS,
            acct::BLOCK,
            acct::READ_USER_PLAN,
            acct::READ_USER_INTERACTION_LIMITS,
            acct::WRITE_USER_INTERACTION_LIMITS,
        ] {
            assert!(allows(&full, s, me), "{}", s.verb);
        }
        let read = classic(&["read:user"]);
        assert!(allows(&read, acct::READ_USER_PRIVATE, me));
        assert!(allows(&read, acct::READ_USER_INTERACTION_LIMITS, me));
        assert!(!allows(&read, acct::LIST_USER_EMAILS, me));
        assert!(!allows(&read, acct::WRITE_USER_EMAILS, me));
        assert!(!allows(&read, acct::READ_BLOCKS, me));
        let email = classic(&["user:email"]);
        assert!(allows(&email, acct::LIST_USER_EMAILS, me));
        assert!(!allows(&email, acct::WRITE_USER_EMAILS, me));
        assert!(!allows(&email, acct::READ_USER_PRIVATE, me));
        let follow = classic(&["user:follow"]);
        assert!(allows(&follow, acct::FOLLOW, me));
        assert!(!allows(&follow, acct::READ_USER_PRIVATE, me));
        // Repository scopes say nothing about the user.
        let repo = classic(&["repo"]);
        assert!(!allows(&repo, acct::READ_USER_PRIVATE, me));
        assert!(!allows(&repo, acct::BLOCK, me));
        // No scope at all: only scope-less roles.
        let none = classic(&[]);
        assert!(allows(&none, acct::READ_USER_FOLLOWERS, me));
        assert!(!allows(&none, acct::LIST_USER_EMAILS, me));
    }

    /// `admin:org` implies `write:org` implies `read:org`; several org roles
    /// also accept `repo` or `user` (`scope: %w(read:org repo user)`).
    #[test]
    fn org_scope_family() {
        let o = org(9);
        let admin = classic(&["admin:org"]);
        let write = classic(&["write:org"]);
        let read = classic(&["read:org"]);
        let repo = classic(&["repo"]);
        let user_scope = classic(&["user"]);
        for g in [&admin, &write, &read, &repo, &user_scope] {
            assert!(allows(g, acct::READ_ORG_MEMBERS, o));
            assert!(allows(g, acct::GET_TEAM, o));
            assert!(allows(g, acct::GET_CURRENT_USER_ORG_MEMBERSHIP, o));
        }
        for g in [&admin, &write, &repo, &user_scope] {
            assert!(allows(g, acct::UPDATE_CURRENT_USER_ORG_MEMBERSHIP, o));
        }
        assert!(!allows(&read, acct::UPDATE_CURRENT_USER_ORG_MEMBERSHIP, o));
        for s in [acct::MANAGE_ORG_USERS, acct::CREATE_TEAM, acct::ADMIN_TEAM, acct::UPDATE_ORG, acct::MANAGE_ORG_BLOCKS] {
            assert!(allows(&admin, s, o), "{}", s.verb);
            assert!(allows(&repo, s, o), "{}", s.verb);
            assert!(!allows(&write, s, o), "{}", s.verb);
            assert!(!allows(&read, s, o), "{}", s.verb);
            assert!(!allows(&user_scope, s, o), "{}", s.verb);
        }
        // `admin:org` only (no `repo`).
        for s in [acct::SET_ORG_INTERACTION_LIMITS, acct::WRITE_MIGRATION] {
            assert!(allows(&admin, s, o), "{}", s.verb);
            assert!(!allows(&repo, s, o), "{}", s.verb);
        }
        assert!(allows(&read, acct::GET_ORG_PLAN, o));
        assert!(!allows(&repo, acct::GET_ORG_PLAN, o));
        assert!(allows(&read, acct::READ_ORG_AUDIT_LOG, o));
        assert!(allows(&classic(&["read:audit_log"]), acct::READ_ORG_AUDIT_LOG, o));
        assert!(allows(&classic(&["audit_log"]), acct::READ_ORG_AUDIT_LOG, o));
        assert!(!allows(&repo, acct::READ_ORG_AUDIT_LOG, o));
        assert!(allows(&classic(&["admin:org_hook"]), acct::WRITE_ORG_HOOKS, o));
        assert!(!allows(&admin, acct::WRITE_ORG_HOOKS, o));
    }

    #[test]
    fn gist_package_notification_and_export_scopes() {
        let me = user(7);
        assert!(allows(&classic(&["gist"]), acct::WRITE_GISTS, me));
        assert!(!allows(&classic(&["repo", "user"]), acct::WRITE_GISTS, me));
        // `write:packages` implies `read:packages`; deleting also needs
        // `delete:packages`, which implies nothing.
        let w = classic(&["write:packages"]);
        assert!(allows(&w, acct::READ_PACKAGES, me));
        assert!(allows(&w, acct::WRITE_PACKAGES, me));
        assert!(!allows(&w, acct::DELETE_PACKAGES, me));
        assert!(!allows(&classic(&["delete:packages"]), acct::DELETE_PACKAGES, me));
        assert!(allows(&classic(&["read:packages", "delete:packages"]), acct::DELETE_PACKAGES, me));
        assert!(allows(&classic(&["notifications"]), acct::NOTIFICATIONS, me));
        assert!(allows(&classic(&["repo"]), acct::NOTIFICATIONS, me));
        // `user_exporter` needs both `repo` and `user`.
        assert!(allows(&classic(&["repo", "user"]), acct::USER_MIGRATION_EXPORT, me));
        assert!(!allows(&classic(&["repo"]), acct::USER_MIGRATION_EXPORT, me));
        assert!(!allows(&classic(&["user"]), acct::USER_MIGRATION_EXPORT, me));
        // `octoshift_exporter`: `admin:org` and `repo`, never an OAuth app.
        let both = classic(&["admin:org", "repo"]);
        assert!(allows(&both, acct::ORG_MIGRATION_EXPORT, org(9)));
        assert!(!allows(&classic(&["admin:org"]), acct::ORG_MIGRATION_EXPORT, org(9)));
        let oauth = TokenGrant::Classic {
            kind: CredentialKind::OauthApp,
            scopes: vec!["admin:org".into(), "repo".into()],
        };
        assert!(!allows(&oauth, acct::ORG_MIGRATION_EXPORT, org(9)));
        assert!(allows(&oauth, acct::MANAGE_ORG_USERS, org(9)));
    }

    /// Fine-grained tokens: the permission on the grant for the account,
    /// at the level; verbs without a permission are refused.
    #[test]
    fn fine_grained_account_permissions() {
        let g = |target, perms: &[(&str, PermissionLevel)]| {
            TokenGrant::FineGrained(FineGrantedAccess {
                grants: vec![Grant {
                    target,
                    repository_selection: RepositorySelection::None,
                    repository_ids: vec![],
                    permissions: perms.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
                }],
            })
        };
        let mine = g(Target::User(7), &[("emails", PermissionLevel::Read), ("blocking", PermissionLevel::Write)]);
        assert!(allows(&mine, acct::LIST_USER_EMAILS, user(7)));
        assert!(!allows(&mine, acct::WRITE_USER_EMAILS, user(7)));
        assert!(allows(&mine, acct::READ_BLOCKS, user(7)));
        assert!(allows(&mine, acct::BLOCK, user(7)));
        // Another account's resources are not reachable.
        assert!(!allows(&mine, acct::LIST_USER_EMAILS, user(8)));
        // Not enabled for granular actors.
        assert!(!allows(&mine, acct::READ_USER_PRIVATE, user(7)));
        assert!(!allows(&mine, acct::USER_MIGRATION_EXPORT, user(7)));
        let members = g(Target::Organization(9), &[("members", PermissionLevel::Read)]);
        assert!(allows(&members, acct::READ_ORG_MEMBERS, org(9)));
        assert!(!allows(&members, acct::MANAGE_ORG_USERS, org(9)));
        assert!(!allows(&members, acct::READ_ORG_MEMBERS, org(10)));
        assert!(!allows(&members, acct::VIEW_ORG_SETTINGS, org(9)));
        let admin = g(Target::Organization(9), &[("organization_administration", PermissionLevel::Write)]);
        assert!(allows(&admin, acct::VIEW_ORG_SETTINGS, org(9)));
        assert!(allows(&admin, acct::UPDATE_ORG, org(9)));
        assert!(!allows(&admin, acct::WRITE_MIGRATION, org(9)));
        assert!(mine.discloses_account(&user(7)) && !mine.discloses_account(&user(8)));
    }

    /// User-to-server tokens fail closed on account scopes.
    #[test]
    fn user_to_server_tokens_fail_closed_on_accounts() {
        let u2s = TokenGrant::Classic { kind: CredentialKind::App, scopes: vec!["user".into(), "admin:org".into()] };
        for s in acct::ALL {
            assert!(!allows(&u2s, *s, user(7)), "{}", s.verb);
            assert!(!allows(&u2s, *s, org(9)), "{}", s.verb);
        }
    }

    /// Every verb's classic scopes are known scopes.
    #[test]
    fn account_scope_table_uses_known_scopes() {
        for s in acct::ALL {
            for name in s.scopes.iter().chain(s.also) {
                assert!(scopes::find(name).is_some(), "{}: {name}", s.verb);
            }
        }
    }

    /// Classic scopes for the repository-resource actions: `(scopes, action,
    /// public repository, allowed)`.
    #[test]
    fn classic_scopes_on_repository_resources() {
        #[rustfmt::skip]
        let table: &[(&[&str], Action, bool, bool)] = &[
            (&["repo"], Action::WriteIssues, false, true),
            (&["public_repo"], Action::WriteIssues, false, false),
            (&["public_repo"], Action::WriteIssues, true, true),
            (&[], Action::ReadIssues, true, true),
            (&[], Action::ReadIssues, false, false),
            (&["public_repo"], Action::WritePullRequests, true, true),
            (&["repo"], Action::WriteDiscussions, false, true),
            (&["public_repo"], Action::WriteActions, true, true),
            (&[], Action::ReadActions, true, true),
            // Secrets and variables: `repo`, never `public_repo`.
            (&["repo"], Action::ReadSecrets, false, true),
            (&["repo"], Action::WriteSecrets, true, true),
            (&["public_repo"], Action::ReadSecrets, true, false),
            (&["public_repo"], Action::WriteVariables, true, false),
            (&["repo"], Action::WriteVariables, false, true),
            (&["public_repo"], Action::ReadEnvironments, true, false),
            (&["repo"], Action::WriteEnvironments, false, true),
            (&[], Action::ReadAdministration, true, false),
            (&["public_repo"], Action::ReadAdministration, true, true),
            (&["repo"], Action::ReadAdministration, false, true),
            // Pages: `oauth_allows_access?`, never public by itself.
            (&[], Action::ReadPages, true, false),
            (&["public_repo"], Action::AdminPages, true, true),
            (&["public_repo"], Action::AdminPages, false, false),
            // Hooks: the `*:repo_hook` family only.
            (&["repo"], Action::ReadRepoHooks, false, false),
            (&["read:repo_hook"], Action::ReadRepoHooks, false, true),
            (&["read:repo_hook"], Action::WriteRepoHooks, false, false),
            (&["write:repo_hook"], Action::ReadRepoHooks, true, true),
            (&["write:repo_hook"], Action::WriteRepoHooks, true, true),
            (&["write:repo_hook"], Action::AdminRepoHooks, true, false),
            (&["admin:repo_hook"], Action::AdminRepoHooks, false, true),
            // Fork: `oauth_allows_access?`.
            (&["public_repo"], Action::Fork, true, true),
            (&["public_repo"], Action::Fork, false, false),
            (&["repo"], Action::Fork, false, true),
            // Code scanning: `security_events` (in `repo`), or `public_repo`
            // on a public repository; never public by itself.
            (&[], Action::ReadSecurityEvents, true, false),
            (&["security_events"], Action::WriteSecurityEvents, false, true),
            (&["repo"], Action::ReadSecurityEvents, false, true),
            (&["public_repo"], Action::WriteSecurityEvents, true, true),
            (&["public_repo"], Action::ReadSecurityEvents, false, false),
            (&["read:org"], Action::ReadSecurityEvents, true, false),
        ];
        for (scopes, action, public, want) in table {
            assert_eq!(classic(scopes).permits(*action, &repo(*public)), *want, "{scopes:?} {action:?} public={public}");
        }
    }

    /// Fine-grained permissions for the repository-resource actions.
    #[test]
    fn fine_grained_permissions_on_repository_resources() {
        use PermissionLevel::{Read, Write};
        let token = |perms: &[(&str, PermissionLevel)], selection: RepositorySelection| {
            TokenGrant::FineGrained(FineGrantedAccess {
                grants: vec![Grant {
                    target: Target::Organization(10),
                    repository_selection: selection,
                    repository_ids: vec![5],
                    permissions: perms.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
                }],
            })
        };
        #[rustfmt::skip]
        let table: &[(&str, Action, Action)] = &[
            ("issues", Action::ReadIssues, Action::WriteIssues),
            ("pull_requests", Action::ReadPullRequests, Action::WritePullRequests),
            ("discussions", Action::ReadDiscussions, Action::WriteDiscussions),
            ("actions", Action::ReadActions, Action::WriteActions),
            ("secrets", Action::ReadSecrets, Action::WriteSecrets),
            ("actions_variables", Action::ReadVariables, Action::WriteVariables),
            ("environments", Action::ReadEnvironments, Action::WriteEnvironments),
            ("administration", Action::ReadAdministration, Action::EditRepo),
            ("pages", Action::ReadPages, Action::WritePages),
            ("repository_hooks", Action::ReadRepoHooks, Action::WriteRepoHooks),
            ("security_events", Action::ReadSecurityEvents, Action::WriteSecurityEvents),
        ];
        let private = repo(false);
        for (perm, read, write) in table {
            let r = token(&[(perm, Read)], RepositorySelection::Subset);
            let w = token(&[(perm, Write)], RepositorySelection::Subset);
            let other = token(&[("contents", Write)], RepositorySelection::Subset);
            assert!(r.permits(*read, &private), "{perm} read");
            assert!(!r.permits(*write, &private), "{perm} read cannot write");
            assert!(w.permits(*read, &private) && w.permits(*write, &private), "{perm} write");
            assert!(!other.permits(*read, &private), "{perm} needs its own permission");
        }
        let hooks = token(&[("repository_hooks", Write)], RepositorySelection::Subset);
        assert!(hooks.permits(Action::AdminRepoHooks, &private));
        // Pages admin: pages and administration.
        assert!(!token(&[("pages", Write)], RepositorySelection::Subset).permits(Action::AdminPages, &private));
        assert!(token(&[("pages", Write), ("administration", Write)], RepositorySelection::Subset)
            .permits(Action::AdminPages, &private));
        // Fork: contents, administration, and every repository.
        let fork = [("contents", Read), ("administration", Write)];
        assert!(!token(&fork, RepositorySelection::Subset).permits(Action::Fork, &private));
        assert!(token(&fork, RepositorySelection::All).permits(Action::Fork, &private));
        assert!(!token(&[("contents", Read)], RepositorySelection::All).permits(Action::Fork, &private));
    }
}
