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

use gitvault_core::auth::{AccountAction, AccountFacts, Action, CredentialGrant, CredentialKind, RepoFacts};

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
        if matches!(
            action,
            Action::ReadRefs | Action::ReadMetadata | Action::ReadStatuses | Action::ReadDeployments | Action::ReadChecks
        ) && repo.public
        {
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
                    Action::ReadRefs
                    | Action::ReadMetadata
                    | Action::WriteRef
                    | Action::AdminRepo
                    | Action::EditRepo
                    | Action::BypassBranchProtection => base,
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

    fn permits_on_account(&self, action: AccountAction, account: &AccountFacts) -> bool {
        match self {
            // `role :repo_creator, scope: "public_repo"`, `:private_repo_creator, scope: "repo"`
            // and their org counterparts (roles.rb:110-128, 927-955).
            TokenGrant::Classic { scopes, .. } => match action {
                AccountAction::CreatePublicRepo => has(scopes, "public_repo"),
                AccountAction::CreatePrivateRepo => has(scopes, "repo"),
            },
            // `actor.permissions["administration"] == :write` on the grant
            // for the owner (roles.rb:110-128).
            TokenGrant::FineGrained(access) => access
                .grant_for(account_target(account))
                .is_some_and(|g| g.allows("administration", PermissionLevel::Write)),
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
}
