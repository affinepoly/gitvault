//! `gitvault-api-repo-admin`: deploy keys, autolinks, topics, invitations
//! and add-collaborator, stars, list-forks.
//!
//! Repositories and accounts are the core stores; collaborators are the
//! core ability store's direct user grants, so an accepted invitation (or an
//! organization member added directly) gets the access the authorizer
//! checks.
//!
//! Held back (see [`routes`]):
//! - `POST /repositories/{id}/forks` (create-fork): authorized with
//!   `ReadRefs` only, where legacy's `repo_forker` requires `administration:
//!   write` on an all-repositories grant for apps and fine-grained tokens
//!   (`config/access_control/roles.rb:932-950`); and no fork cloner copies
//!   the git data yet.
//! - `POST /repositories/{id}/transfer`: no transfer executor exists (the
//!   crate's is a recorder), so it would answer 202 without transferring.

use std::future::{ready, Future};
use std::sync::Arc;

use axum::routing::{get, patch, put};
use axum::Router;

use gitvault_api::repos::body::{full_repository_hash, repository_hash, HashOptions};
use gitvault_api::repos::ReposBackend;
use gitvault_api_repo_admin::gitvault_repo_admin::events::{AdminEvent, AdminEvents};
use gitvault_api_repo_admin::gitvault_repo_admin::fork::ForkFacts;
use gitvault_api_repo_admin::gitvault_repo_admin::invitation::{Collaborators, InvitePermission, InviteFacts};
use gitvault_api_repo_admin::gitvault_repo_admin::memory::{
    MemAutolinks, MemDeployKeys, MemInvitations, MemKeyScreen, MemStars, MemTopics, RecordingCloner,
    RecordingTransfers,
};
use gitvault_api_repo_admin::gitvault_repo_admin::transfer::TransferFacts;
use gitvault_api_repo_admin::handlers::{autolinks, forks, invitations, keys, stars, topics};
use gitvault_api_repo_admin::memory::MemNetwork;
use gitvault_api_repo_admin::{AdminLookups, AdminPolicy, AdminSettings, RepoAdminBackend, UserGrant};
use gitvault_authz::{AbilityStore, RepoRole, RoleRef};
use gitvault_core::auth::{AccountAction, AccountFacts, Credential, CredentialKind, Principal};
use gitvault_core::error::StorageError;
use gitvault_core::RepoId;
use gitvault_repos::{Account, MemAccounts, MemRepoStore, Repository};

use crate::state::{Core, Full};

pub struct Stores {
    pub network: MemNetwork,
    pub keys: MemDeployKeys,
    pub key_screen: MemKeyScreen,
    pub autolinks: MemAutolinks,
    pub topics: MemTopics,
    pub invitations: MemInvitations,
    pub collaborators: CoreCollaborators,
    pub stars: MemStars,
    /// Unused: create-fork is not mounted.
    pub cloner: RecordingCloner,
    /// Unused: transfer is not mounted.
    pub transfers: RecordingTransfers,
    pub policy: CorePolicy,
    pub settings: AdminSettings,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Self {
            network: MemNetwork::default(),
            keys: MemDeployKeys::default(),
            key_screen: MemKeyScreen::default(),
            autolinks: MemAutolinks::default(),
            topics: MemTopics::default(),
            invitations: MemInvitations::default(),
            collaborators: CoreCollaborators(core.clone()),
            stars: MemStars::default(),
            cloner: RecordingCloner::default(),
            transfers: RecordingTransfers::default(),
            policy: CorePolicy,
            settings: AdminSettings::default(),
        }
    }
}

/// The mounted routes: the crate's table without create-fork and transfer.
pub fn routes() -> Router<Arc<Full>> {
    type B = Full;
    Router::new()
        .route("/repositories/{id}/keys", get(keys::list::<B>).post(keys::create::<B>))
        .route("/repositories/{id}/keys/{key_id}", get(keys::get::<B>).delete(keys::delete::<B>))
        .route("/repositories/{id}/autolinks", get(autolinks::list::<B>).post(autolinks::create::<B>))
        .route("/repositories/{id}/autolinks/{autolink_id}", get(autolinks::get::<B>).delete(autolinks::delete::<B>))
        .route("/repositories/{id}/topics", get(topics::get::<B>).put(topics::replace::<B>))
        .route("/repositories/{id}/invitations", get(invitations::list::<B>))
        .route(
            "/repositories/{id}/invitations/{invitation_id}",
            patch(invitations::update::<B>).delete(invitations::rescind::<B>),
        )
        // GET on this path is accounts' check-collaborator; the method
        // routers merge (same parameter name).
        .route("/repositories/{id}/collaborators/{username}", put(invitations::add_collaborator::<B>))
        .route("/user/repository_invitations", get(invitations::list_for_user::<B>))
        .route(
            "/user/repository_invitations/{invitation_id}",
            patch(invitations::accept::<B>).delete(invitations::decline::<B>),
        )
        .route("/repositories/{id}/stargazers", get(stars::stargazers::<B>))
        .route("/user/starred", get(stars::starred_by_me::<B>))
        .route("/user/starred/{owner}/{repo}", get(stars::check::<B>).put(stars::star::<B>).delete(stars::unstar::<B>))
        .route("/user/{user_id}/starred", get(stars::starred_by_user::<B>))
        // Create-fork is held back (see the module docs): 404, not 405.
        .route("/repositories/{id}/forks", get(forks::list::<B>).post(not_mounted))
}

/// A held-back method on a mounted path: 404, as an unknown route.
async fn not_mounted(axum::extract::State(full): axum::extract::State<Arc<Full>>) -> axum::response::Response {
    gitvault_api::response::ApiError::not_found().render(full.api_config())
}

// ------------------------------------------------------------- collaborators

fn to_role(p: InvitePermission) -> RepoRole {
    match p {
        InvitePermission::Read => RepoRole::Read,
        InvitePermission::Triage => RepoRole::Triage,
        InvitePermission::TriagePlus => RepoRole::TriagePlus,
        InvitePermission::Write => RepoRole::Write,
        InvitePermission::Maintain => RepoRole::Maintain,
        InvitePermission::Admin => RepoRole::Admin,
    }
}

fn from_role(r: RepoRole) -> InvitePermission {
    match r {
        RepoRole::Read => InvitePermission::Read,
        RepoRole::Triage => InvitePermission::Triage,
        RepoRole::TriagePlus => InvitePermission::TriagePlus,
        RepoRole::Write => InvitePermission::Write,
        RepoRole::Maintain => InvitePermission::Maintain,
        RepoRole::Admin => InvitePermission::Admin,
    }
}

fn authz_err(e: gitvault_authz::StoreError) -> StorageError {
    StorageError::Other(format!("ability store: {}", e.0))
}

/// Direct collaborators as the core ability store's user grants.
pub struct CoreCollaborators(Arc<Core>);

impl CoreCollaborators {
    fn permission_now(&self, repo: RepoId, user: u64) -> Result<Option<InvitePermission>, StorageError> {
        let abilities = &self.0.abilities;
        Ok(match abilities.user_grant(user, repo).map_err(authz_err)? {
            None => None,
            Some(RoleRef::Preset(r)) => Some(from_role(r)),
            Some(RoleRef::Custom(id)) => abilities.custom_role(id).map_err(authz_err)?.map(|c| from_role(c.base)),
        })
    }
}

impl Collaborators for CoreCollaborators {
    fn permission(
        &self,
        repo: RepoId,
        user: u64,
    ) -> impl Future<Output = Result<Option<InvitePermission>, StorageError>> + Send + '_ {
        ready(self.permission_now(repo, user))
    }
    fn add(&self, repo: RepoId, user: u64, p: InvitePermission) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.0.abilities.grant_user(user, repo, RoleRef::Preset(to_role(p)));
        ready(Ok(()))
    }
    fn update(&self, repo: RepoId, user: u64, p: InvitePermission) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.0.abilities.grant_user(user, repo, RoleRef::Preset(to_role(p)));
        ready(Ok(()))
    }
    fn is_org_member(&self, org: u64, user: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(self.0.abilities.org_role(user, org).map(|r| r.is_some()).map_err(authz_err))
    }
}

// ------------------------------------------------------------- policy

/// Policy facts. Nothing here is looser than legacy: user-level grants of
/// narrowing credentials are recognised only where a classic scope implies
/// them, and the fork and transfer facts refuse (those routes are not
/// mounted anyway).
pub struct CorePolicy;

/// The classic scope check behind a narrowing credential.
fn classic_scope(p: &Principal, action: AccountAction) -> bool {
    let Some(g) = p.grant() else { return false };
    let user = p.actor_id().unwrap_or(0);
    matches!(g.kind(), CredentialKind::PersonalAccessToken | CredentialKind::OauthApp)
        && g.permits_on_account(action, &AccountFacts { id: user, is_org: false })
}

fn is_classic(p: &Principal) -> bool {
    p.grant().is_some_and(|g| matches!(g.kind(), CredentialKind::PersonalAccessToken | CredentialKind::OauthApp))
}

impl AdminPolicy for CorePolicy {
    /// Sessions hold every user-level grant. Classic tokens: invitations
    /// need `repo` (which implies `repo:invite`, `egress.rb:46-50`; a
    /// `public_repo` or bare `repo:invite` token is refused, stricter than
    /// legacy), starring reads are open to them (`roles.rb:2229-2244`),
    /// starring writes need `public_repo` (`oauth_allows_access?`), private
    /// stars `repo`. Fine-grained tokens and apps have no grant here
    /// (their `starring`/`administration` permissions are not visible
    /// through the credential port).
    fn user_grant(&self, principal: &Principal, grant: UserGrant) -> bool {
        match principal {
            Principal::Actor { credential: Credential::Full, .. } => true,
            Principal::Anonymous | Principal::Installation { .. } => false,
            Principal::Actor { .. } => match grant {
                UserGrant::RepositoryInvitations
                | UserGrant::PrivateRepositoryInvitations
                | UserGrant::PrivateStars => classic_scope(principal, AccountAction::CreatePrivateRepo),
                UserGrant::StarringRead => is_classic(principal),
                UserGrant::StarringWrite => classic_scope(principal, AccountAction::CreatePublicRepo),
            },
        }
    }
    fn invite_facts(&self, _: &Repository, _: &Account, _: u64) -> InviteFacts {
        InviteFacts { fine_grained_supported: true, ..InviteFacts::default() }
    }
    fn fork_facts(&self, _: &Repository, _: u64, _: &Account) -> ForkFacts {
        ForkFacts { forking_disabled: true, ..ForkFacts::default() }
    }
    fn transfer_facts(&self, _: &Repository, _: &Account, _: &Account) -> TransferFacts {
        TransferFacts::default()
    }
    /// Two-factor requirements are not modelled.
    fn two_factor_met(&self, _: &Repository, _: u64) -> bool {
        true
    }
    fn private_profile(&self, _: u64, _: Option<u64>) -> bool {
        false
    }
    fn repo_is_empty(&self, _: &Repository) -> bool {
        false
    }
    fn can_create_in_org(&self, _: &Account, _: u64) -> bool {
        false
    }
    fn forking_disabled(&self, _: &Repository) -> bool {
        true
    }
    fn updates_invite_permission(&self, _: u64) -> bool {
        false
    }
}

/// Events have no delivery yet (no outbox consumer): dropped.
pub struct NoEvents;

impl AdminEvents for NoEvents {
    fn emit(&self, _event: AdminEvent) {}
}

// ------------------------------------------------------------- lookups

impl AdminLookups for Full {
    fn user(&self, id: u64) -> Option<String> {
        let v = crate::mount::people::simple_user_json(self, id);
        (!v.is_null()).then(|| v.to_string())
    }
    /// `repository_hash` stands in for `simple_repository_hash` (a superset).
    fn simple_repository(&self, repo: &Repository) -> Option<String> {
        serde_json::to_string(&repository_hash(self.repos_config(), repo, HashOptions::default())).ok()
    }
    fn repository(&self, repo: &Repository, _viewer: Option<u64>) -> Option<String> {
        serde_json::to_string(&repository_hash(self.repos_config(), repo, HashOptions::default())).ok()
    }
    fn full_repository(&self, repo: &Repository, _viewer: Option<u64>) -> Option<String> {
        serde_json::to_string(&full_repository_hash(self.repos_config(), repo, None, None, HashOptions::default())).ok()
    }
}

impl RepoAdminBackend for Full {
    type Api = Full;
    type Repos = MemRepoStore;
    type Accounts = MemAccounts;
    type Network = MemNetwork;
    type Keys = MemDeployKeys;
    type KeyScreen = MemKeyScreen;
    type Autolinks = MemAutolinks;
    type Topics = MemTopics;
    type Invitations = MemInvitations;
    type Collaborators = CoreCollaborators;
    type Stars = MemStars;
    type Cloner = RecordingCloner;
    type Transfers = RecordingTransfers;
    type Events = NoEvents;
    type Lookups = Full;
    type Policy = CorePolicy;

    fn api(&self) -> &Full {
        self
    }
    fn repos(&self) -> &MemRepoStore {
        &self.core.repos
    }
    fn accounts(&self) -> &MemAccounts {
        &self.core.accounts
    }
    fn network(&self) -> &MemNetwork {
        &self.repo.repo_admin.network
    }
    fn keys(&self) -> &MemDeployKeys {
        &self.repo.repo_admin.keys
    }
    fn key_screen(&self) -> &MemKeyScreen {
        &self.repo.repo_admin.key_screen
    }
    fn autolinks(&self) -> &MemAutolinks {
        &self.repo.repo_admin.autolinks
    }
    fn topics(&self) -> &MemTopics {
        &self.repo.repo_admin.topics
    }
    fn invitations(&self) -> &MemInvitations {
        &self.repo.repo_admin.invitations
    }
    fn collaborators(&self) -> &CoreCollaborators {
        &self.repo.repo_admin.collaborators
    }
    fn stars(&self) -> &MemStars {
        &self.repo.repo_admin.stars
    }
    fn cloner(&self) -> &RecordingCloner {
        &self.repo.repo_admin.cloner
    }
    fn transfers(&self) -> &RecordingTransfers {
        &self.repo.repo_admin.transfers
    }
    fn events(&self) -> &NoEvents {
        &NoEvents
    }
    fn lookups(&self) -> &Full {
        self
    }
    fn policy(&self) -> &CorePolicy {
        &self.repo.repo_admin.policy
    }
    fn settings(&self) -> &AdminSettings {
        &self.repo.repo_admin.settings
    }
    fn web_base(&self) -> &str {
        &self.core.config.web_base
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
}
