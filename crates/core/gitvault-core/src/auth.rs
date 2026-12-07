//! Authentication and authorization ports (fundamental 07).
//!
//! One authenticator turns a credential into a `Principal`. One pure decision
//! function answers "may this principal do this action on this repository?".
//!
//! A principal carries the credential it authenticated with, so authorization
//! can apply "credentials only narrow" (fundamental 07, decision 5): the
//! effective permission is the user's ability intersected with the
//! credential's grant. `CredentialAuthorizer` is that intersection.
//!
//! User-layer authorizers (abilities) answer only for `Principal::user_id()`,
//! which is `None` for a principal carrying a grant. So an authorizer that is
//! used without `CredentialAuthorizer` around it denies token and app
//! principals instead of silently ignoring their grant.

use std::fmt;
use std::sync::Arc;

use crate::ids::RepoId;

pub mod account;
pub use account::{AccountLevel, AccountScope};

/// Who is making the request. Produced only by an `Authenticator`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Principal {
    Anonymous,
    /// A user, and how they authenticated.
    Actor { id: u64, credential: Credential },
    /// A GitVault App installation (server-to-server token). It acts as its
    /// bot user `bot_id` (legacy `Bot`, whose `ability_delegate` is the
    /// installation) and is authorized by its grant alone.
    Installation { installation_id: u64, bot_id: u64, grant: Grant },
}

impl Principal {
    /// A user with a credential that does not narrow (a session, or a test).
    pub fn actor(id: u64) -> Self {
        Principal::Actor { id, credential: Credential::Full }
    }

    /// A user authenticated with a narrowing credential.
    pub fn with_grant(id: u64, grant: Arc<dyn CredentialGrant>) -> Self {
        Principal::Actor { id, credential: Credential::Grant(Grant(grant)) }
    }

    /// The acting user id: the user, or the installation's bot. For
    /// attribution, protection allowances and hooks; never for authorization.
    pub fn actor_id(&self) -> Option<u64> {
        match self {
            Principal::Anonymous => None,
            Principal::Actor { id, .. } => Some(*id),
            Principal::Installation { bot_id, .. } => Some(*bot_id),
        }
    }

    /// The user id when the principal is a user whose credential does not
    /// narrow. User-layer authorizers answer only for this.
    pub fn user_id(&self) -> Option<u64> {
        match self {
            Principal::Actor { id, credential: Credential::Full } => Some(*id),
            _ => None,
        }
    }

    /// The signed-in person behind the principal, whatever the credential:
    /// `None` for anonymous callers and installations. Account-level checks
    /// pair it with [`Principal::account_credential`].
    pub fn person_id(&self) -> Option<u64> {
        match self {
            Principal::Actor { id, .. } => Some(*id),
            _ => None,
        }
    }

    /// The credential layer of an account-level check (legacy roles with a
    /// `scope:` and a granular branch): `Ok` for anonymous callers and
    /// non-narrowing credentials (the endpoint decides the user layer),
    /// and for grants that carry `scope` on `account`. `Err(Some(message))`
    /// is a 403 with the credential's message (the grant can see the
    /// account), `Err(None)` the endpoint's own denial.
    pub fn account_credential(&self, scope: &AccountScope, account: &AccountFacts) -> Result<(), Option<&'static str>> {
        let Some(grant) = self.grant() else { return Ok(()) };
        if matches!(self, Principal::Installation { .. }) && !scope.installations {
            return Err(Some(CredentialKind::App.forbidden_message()));
        }
        if grant.permits_account(scope, account) {
            return Ok(());
        }
        if grant.discloses_account(account) {
            Err(Some(grant.kind().forbidden_message()))
        } else {
            Err(None)
        }
    }

    /// Whether the credential passes `scope` on `account`
    /// ([`Principal::account_credential`] is `Ok`).
    pub fn has_account_scope(&self, scope: &AccountScope, account: &AccountFacts) -> bool {
        self.account_credential(scope, account).is_ok()
    }

    /// The narrowing grant, if any.
    pub fn grant(&self) -> Option<&dyn CredentialGrant> {
        match self {
            Principal::Actor { credential: Credential::Grant(g), .. } | Principal::Installation { grant: g, .. } => {
                Some(&*g.0)
            }
            _ => None,
        }
    }

    /// The same principal without its credential: the user layer of the
    /// intersection. `None` for anonymous and installations.
    fn user_layer(&self) -> Option<Principal> {
        match self {
            Principal::Actor { id, .. } => Some(Principal::actor(*id)),
            _ => None,
        }
    }
}

/// How a user authenticated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Credential {
    /// Does not narrow: a browser session, or a test principal.
    Full,
    /// A token whose grant narrows the user's abilities.
    Grant(Grant),
}

/// A shared credential grant. Equality is identity: two principals are equal
/// when they share the same grant object.
#[derive(Clone)]
pub struct Grant(pub Arc<dyn CredentialGrant>);

impl Grant {
    pub fn new(g: impl CredentialGrant + 'static) -> Self {
        Grant(Arc::new(g))
    }
}

impl fmt::Debug for Grant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl PartialEq for Grant {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.0) as *const (), Arc::as_ptr(&other.0) as *const ())
    }
}

impl Eq for Grant {}

/// Which kind of credential carries a grant. Chooses legacy messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialKind {
    /// Classic personal access token (scopes).
    PersonalAccessToken,
    /// OAuth app token (scopes).
    OauthApp,
    /// Fine-grained personal access token (legacy "programmatic access").
    FineGrainedToken,
    /// GitVault App: installation token, or user-to-server token.
    App,
}

impl CredentialKind {
    /// The 403 message legacy `control_access` sets when the credential, not
    /// the user, is what is missing (`server_to_server_authorizer.rb:37`,
    /// `user_programmatic_access_authorizer.rb:10`).
    pub fn forbidden_message(self) -> &'static str {
        match self {
            CredentialKind::App => "Resource not accessible by integration",
            CredentialKind::FineGrainedToken | CredentialKind::PersonalAccessToken | CredentialKind::OauthApp => {
                "Resource not accessible by personal access token"
            }
        }
    }

    /// Legacy `WorkflowUpdatesPolicy#bot_action_prohibited_message`.
    pub fn workflow_prohibited_message(self, path: &str) -> String {
        match self {
            CredentialKind::App => {
                format!("refusing to allow a GitVault App to create or update workflow `{path}` without `workflows` permission")
            }
            CredentialKind::PersonalAccessToken | CredentialKind::FineGrainedToken => {
                format!("refusing to allow a Personal Access Token to create or update workflow `{path}` without `workflow` scope")
            }
            CredentialKind::OauthApp => {
                format!("refusing to allow an OAuth App to create or update workflow `{path}` without `workflow` scope")
            }
        }
    }
}

/// Repository facts a grant may need: visibility (public-repo scopes, apps'
/// public reads) and owner (an installation on "all repositories" reaches
/// only its target's repositories).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepoFacts {
    pub id: RepoId,
    pub public: bool,
    pub owner_id: u64,
    pub owner_is_org: bool,
}

/// Facts per repository. `None` (unknown repository, or the store is down)
/// makes a narrowing credential deny.
pub trait RepoFactsSource: Send + Sync {
    fn facts(&self, repo: RepoId) -> Option<RepoFacts>;
}

/// What a credential permits, independent of the user. Implemented by the
/// domains that own the formats (classic scopes and fine-grained grants in
/// `gitvault-auth`, installation grants in `gitvault-apps`).
pub trait CredentialGrant: fmt::Debug + Send + Sync {
    fn kind(&self) -> CredentialKind;
    /// Whether the credential permits `action` on the repository. For a user
    /// token this only narrows; for an installation it is the whole decision.
    fn permits(&self, action: Action, repo: &RepoFacts) -> bool;

    /// Whether the credential can see the repository at all (legacy
    /// `UserViaGranularActorAuthorizer#can_see_resource?`,
    /// `ServerToServerAuthorizer#current_integration_installation_can_see_repo?`).
    /// When it can, a denied action is a 403 with `kind().forbidden_message()`
    /// instead of a 404. Classic scopes never set such a message
    /// (`UserWithScopesAuthorizer`), so the default is `false`.
    fn discloses(&self, _repo: &RepoFacts) -> bool {
        false
    }

    /// Whether the credential permits `action` on the account: the
    /// action's [`AccountScope`].
    fn permits_on_account(&self, action: AccountAction, account: &AccountFacts) -> bool {
        self.permits_account(&action.scope(), account)
    }

    /// Whether the credential carries the account scope on `account`
    /// (classic scopes, or the granular permission on the account; see
    /// [`account`]). Fails closed.
    fn permits_account(&self, _scope: &AccountScope, _account: &AccountFacts) -> bool {
        false
    }

    /// Whether the credential can see the account (a fine-grained grant or an
    /// installation targeting it), which turns a denial into a 403 with
    /// `kind().forbidden_message()`. Fails closed (404 or the endpoint's own
    /// message).
    fn discloses_account(&self, _account: &AccountFacts) -> bool {
        false
    }
}

/// An account (user or organization) a credential may act on, for actions
/// whose subject is an account rather than a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccountFacts {
    pub id: u64,
    pub is_org: bool,
}

/// Actions on an account (the subject is the owner, not a repository).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountAction {
    /// Create a public (or internal) repository owned by the account. Legacy
    /// `:create_repo` / `:create_repo_for_org`
    /// (`config/access_control/repos_access.rb:132-135,280-282`): roles
    /// `repo_creator` / `org_repo_creator`, classic scope `public_repo`,
    /// fine-grained and app `administration: write`
    /// (`config/access_control/roles.rb:110-118,927-930`).
    CreatePublicRepo,
    /// Create a private repository owned by the account. Legacy
    /// `:create_private_repo` / `:create_private_repo_for_org`: roles
    /// `private_repo_creator` / `org_private_repo_creator`, classic scope
    /// `repo` (`roles.rb:120-128,952-955`).
    CreatePrivateRepo,
}

impl AccountAction {
    /// The account scope the action needs from a credential.
    pub const fn scope(self) -> AccountScope {
        match self {
            AccountAction::CreatePublicRepo => AccountScope {
                verb: "create_repo",
                scopes: &["public_repo"],
                also: &[],
                permission: Some(("administration", AccountLevel::Write)),
                installations: true,
                oauth_apps: true,
            },
            AccountAction::CreatePrivateRepo => AccountScope {
                verb: "create_private_repo",
                scopes: &["repo"],
                also: &[],
                permission: Some(("administration", AccountLevel::Write)),
                installations: true,
                oauth_apps: true,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Read refs (legacy `control_access :get_ref` / `:list_refs`).
    ReadRefs,
    /// Create, update, or delete a ref (legacy `:create_ref_v2`, `:update_ref_v2`, `:delete_ref_v2`).
    WriteRef,
    /// Write a ref whose update creates or changes files under the workflow
    /// directories (legacy `RefUpdates::WorkflowUpdatesPolicy`, checked by
    /// `:repo_refs_writer` / `:repo_refs_updater`). For a user this is the
    /// same ability as `WriteRef`; credentials need `workflow` scope or
    /// `workflows: write`.
    WriteWorkflowRef,
    /// Administer the repository. Grants do not map it to one permission
    /// (credentials fail closed); prefer a specific action.
    AdminRepo,
    /// Read the repository itself (legacy `control_access :get_repo`,
    /// `config/access_control/repos_access.rb:5-21`): everyone on a public
    /// repository, else `repo_metadata_reader` (`roles.rb:841-846`): classic
    /// `repo` scope (`oauth_allows_access?`), fine-grained and app
    /// `metadata: read`. For a user, read access.
    ReadMetadata,
    /// Change repository settings (legacy `control_access :edit_repo`,
    /// `repos_access.rb:326-329`, role `repo_administration_writer`,
    /// `roles.rb:662-667`): `oauth_allows_access?` for classic scopes,
    /// `administration: write` for fine-grained tokens and apps. For a user,
    /// admin.
    EditRepo,
    /// Delete the repository (legacy `control_access :delete_repo`,
    /// `repos_access.rb:306-309`, role `repo_deleter`, `roles.rb:981-985`):
    /// classic scope `delete_repo` (with no `repo` requirement),
    /// `administration: write` for fine-grained tokens and apps. For a user,
    /// admin.
    DeleteRepo,
    /// Create commit statuses (legacy `control_access :write_status`, role
    /// `status_writer`, `roles.rb:994-998`): classic scope `repo:status`
    /// (or `public_repo` on a public repository,
    /// `Egress::AccessControl.oauth_allows_status_access?`,
    /// `lib/github/egress.rb:34-38`), `statuses: write` for fine-grained
    /// tokens and apps. For a user, write access.
    WriteStatuses,
    /// Create or change deployments and their statuses (legacy role
    /// `deployment_writer`, `roles.rb:1013-1018`): classic scope
    /// `repo_deployment` (or `public_repo` on a public repository,
    /// `oauth_allows_deploy_access?`, `egress.rb:40-44`), `deployments:
    /// write` for fine-grained tokens and apps. For a user, write access.
    WriteDeployments,
    /// Create or update check runs and suites (legacy roles
    /// `check_run_writer` / `check_suite_writer`, `roles.rb:3495-3555`):
    /// granular actors only, `checks: write`; classic scopes never grant
    /// it. For a user, write access.
    WriteChecks,
    /// Read commit statuses (legacy `control_access :read_status`,
    /// `commit_statuses_access.rb:5-9`): everyone on a public repository,
    /// else role `status_reader` (`roles.rb:988-992`): classic scope
    /// `repo:status`, `statuses: read` for fine-grained tokens and apps. For
    /// a user, read access.
    ReadStatuses,
    /// Read deployments and their statuses (legacy `:list_deployments`,
    /// `:read_deployment`, `:read_deployment_status`,
    /// `deployments_access.rb:5-26`): everyone on a public repository, else
    /// roles `deployment_lister` / `deployment_reader` (`roles.rb:1001-1011`):
    /// classic scope `repo_deployment`, `deployments: read` for fine-grained
    /// tokens and apps. For a user, read access.
    ReadDeployments,
    /// Read check runs and suites (legacy `:read_check_run`,
    /// `:read_check_suite`, `checks_access.rb:5-15`): everyone on a public
    /// repository, else roles `check_run_reader` / `check_suite_reader`
    /// (`roles.rb:3482-3544`): `checks: read` for granular actors,
    /// `oauth_allows_access?` for classic scopes. For a user, read access.
    ReadChecks,
    /// Bypass branch protection rules whose enforcement level is "non-admins"
    /// (legacy `bypass_branch_protection` fine-grained permission, checked by
    /// `ProtectedBranch#can_override_protection?`). Separate from `AdminRepo`:
    /// custom roles can grant it without admin, and archived or locked
    /// repositories deny it even to admins.
    BypassBranchProtection,

    // Repository resources. Unless noted: everyone on a public repository
    // for the reads (`access.allow(:everyone) { resource.public? }`); for a
    // user the repository's coarse permission (`IntegrationInstallation::
    // AbilityCollection#async_has_coarse_grained_permission?`: read for the
    // reads, write for the writes); classic tokens `oauth_allows_access?`
    // (`repo`, or `public_repo` on a public repository); fine-grained
    // tokens and apps the resource's permission at that level.
    /// Read issues and their comments (`issue_reader`, `roles.rb:2588`).
    ReadIssues,
    /// Create or change issues (`issue_writer`, `roles.rb:2596`):
    /// `issues: write`.
    WriteIssues,
    /// Read pull requests (`pull_request_reader`, `roles.rb:2956`).
    ReadPullRequests,
    /// Create or change pull requests (`pull_request_writer`,
    /// `roles.rb:2965`): `pull_requests: write`.
    WritePullRequests,
    /// Read discussions (`list_discussions`, `discussions_access.rb:24`,
    /// `repo_discussion_reader`).
    ReadDiscussions,
    /// Create or change discussions (`discussions: write`).
    WriteDiscussions,
    /// Read workflows, runs, jobs and artifacts (`read_actions`,
    /// `actions_access.rb:11`, `actions_reader`, `roles.rb:3575`): users by
    /// `contents` (read), granular actors `actions: read`.
    ReadActions,
    /// Run, cancel or delete workflow runs (`actions_writer`,
    /// `roles.rb:3622`): users by `contents` (write), granular actors
    /// `actions: write`.
    WriteActions,
    /// List repository secrets, names only (`repo_actions_secrets_reader`,
    /// `roles.rb:4030`): never public; users need write access (`contents`
    /// writable); classic tokens the `repo` scope (never `public_repo`);
    /// granular actors `secrets: read`.
    ReadSecrets,
    /// Create, update or delete repository secrets
    /// (`repo_actions_secrets_writer`, `roles.rb:4016`): as `ReadSecrets`
    /// with `secrets: write`.
    WriteSecrets,
    /// Read repository variables (`repo_actions_variables_reader`,
    /// `roles.rb:4289`): as `ReadSecrets` with `actions_variables: read`.
    ReadVariables,
    /// Change repository variables (`repo_actions_variables_writer`,
    /// `roles.rb:4275`): `actions_variables: write`.
    WriteVariables,
    /// Read an environment's secrets (names only) and variables
    /// (`environment_secrets_reader` / `environment_variables_reader`,
    /// `roles.rb:3972-3984`, `4260-4272`): never public; users need write
    /// access (`contents` writable, or `write_repository_actions_environments`,
    /// which admins hold); classic tokens the `repo` scope, as the
    /// repository secrets; granular actors `environments: read`.
    ReadEnvironments,
    /// Create, update or delete an environment's secrets and variables
    /// (`environment_secrets_writer` / `environment_variables_writer`,
    /// `roles.rb:3958-3969`, `4246-4257`): as `ReadEnvironments` with
    /// `environments: write`.
    WriteEnvironments,
    /// Read repository administration settings (`repo_administration_reader`,
    /// `roles.rb:634-642`, `control_access :read_admin_actions`): never
    /// public; users need admin; classic tokens `oauth_allows_access?`;
    /// granular actors `administration: read`.
    ReadAdministration,
    /// Read the Pages site (`read_pages`, `repos_access.rb:455`,
    /// `repo_pages_reader`, `roles.rb:728`): never public (a signed-in
    /// user); `pages: read`.
    ReadPages,
    /// Request builds, deploy (`write_pages`, `repo_pages_writer`,
    /// `roles.rb:735`): `pages: write`.
    WritePages,
    /// Create, configure or delete the Pages site (`admin_pages`,
    /// `repo_pages_admin`, `roles.rb:742-756`): users need admin
    /// (`async_can_toggle_page_settings?`; maintainers through an enterprise
    /// organization are not modelled); granular actors `pages: write` and
    /// `administration: write`.
    AdminPages,
    /// Read repository webhooks (`repo_hook_reader`, `roles.rb:1028`, scope
    /// `read:repo_hook`, no `oauth_allows_access?`): never public; users
    /// need `can_manage_webhooks?` (admin); granular actors
    /// `repository_hooks: read`.
    ReadRepoHooks,
    /// Create or change webhooks (`repo_hook_writer`, scope
    /// `write:repo_hook`): `repository_hooks: write`.
    WriteRepoHooks,
    /// Delete webhooks (`repo_hook_admin`, scope `admin:repo_hook`):
    /// `repository_hooks: write`.
    AdminRepoHooks,
    /// Fork the repository (`create_fork`, `repos_access.rb:117`,
    /// `repo_forker`, `roles.rb:933-951`): `oauth_allows_access?` and
    /// `contents` readable; granular actors also need every repository of
    /// their target (`installed_on_all_repositories?`) and `administration:
    /// write`. Forking into an organization also needs
    /// `org.can_create_repository?`, which the endpoint checks.
    Fork,
    /// Read code scanning analyses, alerts and uploads (legacy
    /// `:read_code_scanning`, `repos_access.rb:564`, role
    /// `security_events_reader`, `roles.rb:5202-5219`): never public; classic
    /// tokens need the `security_events` scope (which `repo` includes), or
    /// `public_repo` on a public repository; granular actors
    /// `security_events: read`. For a user, the security product rules
    /// decide (`gitvault_security::permissions`); as a coarse fallback,
    /// write access.
    ReadSecurityEvents,
    /// Upload analyses, dismiss or reopen alerts, delete analyses (legacy
    /// `:write_code_scanning` and `:delete_code_scanning_analysis`, roles
    /// `security_events_writer` / `code_scanning_analysis_deleter`,
    /// `roles.rb:5221-5262`): the same classic scopes, `security_events:
    /// write` for granular actors. For a user, the security product rules
    /// decide; as a coarse fallback, write access.
    WriteSecurityEvents,
}

impl Action {
    /// The reads that `access.allow(:everyone) { resource.public? }` grants
    /// on a public repository, whatever the credential.
    pub fn public_read(self) -> bool {
        matches!(
            self,
            Action::ReadRefs
                | Action::ReadMetadata
                | Action::ReadStatuses
                | Action::ReadDeployments
                | Action::ReadChecks
                | Action::ReadIssues
                | Action::ReadPullRequests
                | Action::ReadDiscussions
                | Action::ReadActions
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny,
}

/// A missing or unreadable answer is a deny (fundamental 07, decision 2).
pub trait Authorizer: Send + Sync {
    fn decide(&self, principal: &Principal, action: Action, repo: RepoId) -> Decision;

    /// After `decide` denied: the 403 message legacy answers with when the
    /// denial comes from the credential and the credential may disclose the
    /// repository. `None` means the endpoint's own rule (usually 404).
    fn credential_denial(&self, _principal: &Principal, _repo: RepoId) -> Option<&'static str> {
        None
    }
}

/// The credential's verdict on an account action. `Ok` for principals
/// without a grant (the endpoint decides the user layer itself);
/// `Err(Some(message))` is a 403 with the credential's message, `Err(None)`
/// the endpoint's own denial.
pub fn credential_permits_on_account(
    principal: &Principal,
    action: AccountAction,
    account: &AccountFacts,
) -> Result<(), Option<&'static str>> {
    let Some(grant) = principal.grant() else { return Ok(()) };
    if grant.permits_on_account(action, account) {
        return Ok(());
    }
    if grant.discloses_account(account) {
        Err(Some(grant.kind().forbidden_message()))
    } else {
        Err(None)
    }
}

/// "Credentials only narrow" (fundamental 07, decision 5).
///
/// - anonymous and full-credential users: the user authorizer's answer;
/// - token users: the user authorizer's answer for the bare user, AND the
///   credential's grant;
/// - installations: the grant alone (legacy server-to-server authorization
///   reads the installation's permissions, not a user's abilities).
pub struct CredentialAuthorizer<U, F> {
    pub users: U,
    pub facts: F,
}

impl<U, F> CredentialAuthorizer<U, F> {
    pub fn new(users: U, facts: F) -> Self {
        Self { users, facts }
    }
}

impl<U: Authorizer, F: RepoFactsSource> Authorizer for CredentialAuthorizer<U, F> {
    fn decide(&self, principal: &Principal, action: Action, repo: RepoId) -> Decision {
        let Some(grant) = principal.grant() else {
            return self.users.decide(principal, action, repo);
        };
        let Some(facts) = self.facts.facts(repo) else { return Decision::Deny };
        if !grant.permits(action, &facts) {
            return Decision::Deny;
        }
        match principal.user_layer() {
            Some(user) => self.users.decide(&user, action, repo),
            None => Decision::Allow,
        }
    }

    /// Legacy answers 403 "Resource not accessible by ..." when the
    /// credential can see the repository, the user behind it may read it,
    /// and only the credential lacks the permission
    /// (`user_via_granular_actor_authorizer.rb:96-131`,
    /// `server_to_server_authorizer.rb:25-41`).
    fn credential_denial(&self, principal: &Principal, repo: RepoId) -> Option<&'static str> {
        let grant = principal.grant()?;
        let facts = self.facts.facts(repo)?;
        if !grant.discloses(&facts) {
            return None;
        }
        let user_reads = match principal.user_layer() {
            Some(user) => self.users.decide(&user, Action::ReadMetadata, repo) == Decision::Allow,
            None => true,
        };
        user_reads.then(|| grant.kind().forbidden_message())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthError {
    /// A credential was sent and is not valid. Legacy: 401 "Bad credentials".
    BadCredentials,
    /// The credential could not be checked (token store outage). Not the
    /// caller's fault: 503, never 401.
    Unavailable,
}

/// The only code that reads credentials (fundamental 07, decision 4).
/// `None` means no credential was sent, which yields `Principal::Anonymous`.
pub trait Authenticator: Send + Sync {
    fn authenticate(&self, credential: Option<&str>) -> Result<Principal, AuthError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Only(Action);
    impl CredentialGrant for Only {
        fn kind(&self) -> CredentialKind {
            CredentialKind::FineGrainedToken
        }
        fn permits(&self, action: Action, _: &RepoFacts) -> bool {
            action == self.0
        }
    }

    struct Users;
    impl Authorizer for Users {
        fn decide(&self, p: &Principal, a: Action, _: RepoId) -> Decision {
            // User 1 may read and write; nobody may administer.
            match (p.user_id(), a) {
                (Some(1), Action::ReadRefs | Action::WriteRef) => Decision::Allow,
                _ => Decision::Deny,
            }
        }
    }

    struct Facts(bool);
    impl RepoFactsSource for Facts {
        fn facts(&self, id: RepoId) -> Option<RepoFacts> {
            self.0.then_some(RepoFacts { id, public: false, owner_id: 9, owner_is_org: true })
        }
    }

    const ALL: [Action; 14] = [
        Action::ReadRefs,
        Action::WriteRef,
        Action::WriteWorkflowRef,
        Action::AdminRepo,
        Action::BypassBranchProtection,
        Action::ReadMetadata,
        Action::EditRepo,
        Action::DeleteRepo,
        Action::WriteStatuses,
        Action::WriteDeployments,
        Action::WriteChecks,
        Action::ReadStatuses,
        Action::ReadDeployments,
        Action::ReadChecks,
    ];

    #[test]
    fn credentials_only_narrow() {
        let repo = RepoId::new(1).unwrap();
        let a = CredentialAuthorizer::new(Users, Facts(true));
        for granted in ALL {
            let p = Principal::with_grant(1, Arc::new(Only(granted)));
            for act in ALL {
                let user = a.decide(&Principal::actor(1), act, repo);
                let tok = a.decide(&p, act, repo);
                // Never wider than the user, never wider than the grant.
                assert!(tok == Decision::Deny || user == Decision::Allow, "{granted:?} {act:?}");
                assert!(tok == Decision::Deny || act == granted, "{granted:?} {act:?}");
                // Exactly the intersection.
                let expect = user == Decision::Allow && act == granted;
                assert_eq!(tok == Decision::Allow, expect);
            }
        }
    }

    #[test]
    fn grant_principals_fail_closed_without_the_composite() {
        let repo = RepoId::new(1).unwrap();
        let p = Principal::with_grant(1, Arc::new(Only(Action::ReadRefs)));
        assert_eq!(Users.decide(&p, Action::ReadRefs, repo), Decision::Deny);
        assert_eq!(p.actor_id(), Some(1));
        assert_eq!(p.user_id(), None);
    }

    #[test]
    fn installations_use_the_grant_and_unknown_repos_deny() {
        let repo = RepoId::new(1).unwrap();
        let inst = Principal::Installation {
            installation_id: 5,
            bot_id: 77,
            grant: Grant::new(Only(Action::AdminRepo)),
        };
        let a = CredentialAuthorizer::new(Users, Facts(true));
        assert_eq!(a.decide(&inst, Action::AdminRepo, repo), Decision::Allow);
        assert_eq!(a.decide(&inst, Action::ReadRefs, repo), Decision::Deny);
        let blind = CredentialAuthorizer::new(Users, Facts(false));
        assert_eq!(blind.decide(&inst, Action::AdminRepo, repo), Decision::Deny);
        // Full-credential users do not need facts.
        assert_eq!(blind.decide(&Principal::actor(1), Action::ReadRefs, repo), Decision::Allow);
    }

    #[test]
    fn grant_equality_is_identity() {
        let g = Grant::new(Only(Action::ReadRefs));
        assert_eq!(g, g.clone());
        assert_ne!(g, Grant::new(Only(Action::ReadRefs)));
    }

    #[derive(Debug)]
    struct Scoped(&'static str);
    impl CredentialGrant for Scoped {
        fn kind(&self) -> CredentialKind {
            CredentialKind::PersonalAccessToken
        }
        fn permits(&self, _: Action, _: &RepoFacts) -> bool {
            false
        }
        fn permits_account(&self, scope: &AccountScope, _: &AccountFacts) -> bool {
            scope.scopes.contains(&self.0)
        }
    }

    #[test]
    fn account_credential_layer() {
        let me = AccountFacts { id: 1, is_org: false };
        // No grant: the endpoint decides.
        assert_eq!(Principal::Anonymous.account_credential(&account::BLOCK, &me), Ok(()));
        assert_eq!(Principal::actor(1).account_credential(&account::BLOCK, &me), Ok(()));
        let p = Principal::with_grant(1, Arc::new(Scoped("user")));
        assert!(p.has_account_scope(&account::BLOCK, &me));
        // Classic grants never disclose: the endpoint's own denial.
        assert_eq!(p.account_credential(&account::WRITE_GISTS, &me), Err(None));
        assert_eq!(p.person_id(), Some(1));
        assert_eq!(Principal::Anonymous.person_id(), None);
        // Fails closed by default.
        assert!(!Only(Action::ReadRefs).permits_account(&account::READ_BLOCKS, &me));
        assert!(!Only(Action::ReadRefs).permits_on_account(AccountAction::CreatePublicRepo, &me));
    }
}
