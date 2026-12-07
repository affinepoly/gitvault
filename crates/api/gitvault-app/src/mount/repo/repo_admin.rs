//! `gitvault-api-repo-admin`: deploy keys, autolinks, topics, invitations
//! and add-collaborator, stars, forks (list and create) and transfer.
//!
//! Repositories and accounts are the core stores; collaborators are the
//! core ability store's direct user grants, so an accepted invitation (or an
//! organization member added directly) gets the access the authorizer
//! checks.
//!
//! - Create-fork (`POST /repositories/{id}/forks`) is authorized with the
//!   core `Action::Fork` (`repo_forker`, `roles.rb:933-951`), plus
//!   `can_create_repository?` on a target organization ([`AdminPolicy`] for
//!   [`Full`]). The fork row is created by `gitvault_repos::service::fork`
//!   and its git data copied before answering 202 ([`ForkCloner`] for
//!   [`Full`]: `GitCli::fork_into`). Installations are refused (they fork
//!   into their target account, which the credential port does not expose),
//!   and so are OAuth app tokens forking into an organization (organization
//!   OAuth app policies are not modelled). Not modelled: spammy or blocked
//!   forkers, enterprise fork policies, repository limits and the
//!   per-network fork rate limit.
//! - Transfer (`POST /repositories/{id}/transfer`) is authorized as
//!   `repo_transferer` (`roles.rb:807-830`: `Action::EditRepo`, never a
//!   granular actor) and validated by `gitvault_repo_admin::transfer`. The
//!   immediate transfers move at once ([`TransferExecutor`] for [`Full`]):
//!   to the requester from an organization, or to an organization where the
//!   requester can create repositories. A transfer to another user needs a
//!   transfer request the recipient accepts by mail, which does not exist
//!   here: it is refused with 422 and nothing moves. The answer is legacy's
//!   202 with the repository as it was when the request was made.

use gitvault_api::stores::{AnyAccounts, AnyRepos};
use std::future::{ready, Future};
use std::sync::Arc;

use axum::routing::{get, patch, post, put};
use axum::Router;

use gitvault_api::repos::body::{full_repository_hash, repository_hash, HashOptions};
use gitvault_api::repos::ReposBackend;
use gitvault_repo_admin::events::{AdminEvent, AdminEvents};
use gitvault_repo_admin::fork::{ForkCloner, ForkFacts};
use gitvault_repo_admin::invitation::{Collaborators, InvitePermission, InviteFacts};
use gitvault_repo_admin::memory::MemKeyScreen;
use sqlx::MySqlPool;

use crate::stores::{AnyAutolinks, AnyDeployKeys, AnyInvitations, AnyStars, AnyTopics};
use gitvault_repo_admin::transfer::{TransferExecutor, TransferFacts};
use gitvault_api_repo_admin::handlers::{autolinks, forks, invitations, keys, stars, topics, transfer};
use gitvault_api_repo_admin::memory::MemNetwork;
use gitvault_api_repo_admin::{AdminLookups, AdminPolicy, AdminSettings, RepoAdminBackend, UserGrant};
use gitvault_authz::{AbilityStore, OrgRole, RepoRole, RoleRef};
use gitvault_core::auth::{AccountAction, AccountFacts, Credential, CredentialKind, Principal};
use gitvault_core::error::StorageError;
use gitvault_core::RepoId;
use gitvault_repos::{Account, AccountKind, RepoStore, Repository, StoreError};

use crate::state::{Core, Full};

pub struct Stores {
    pub network: MemNetwork,
    pub keys: AnyDeployKeys,
    pub key_screen: MemKeyScreen,
    pub autolinks: AnyAutolinks,
    pub topics: AnyTopics,
    pub invitations: AnyInvitations,
    pub collaborators: CoreCollaborators,
    pub stars: AnyStars,
    pub settings: AdminSettings,
}

impl Stores {
    pub fn new(core: &Arc<Core>) -> Self {
        Self {
            network: MemNetwork::default(),
            keys: AnyDeployKeys::default(),
            key_screen: MemKeyScreen::default(),
            autolinks: AnyAutolinks::default(),
            topics: AnyTopics::default(),
            invitations: AnyInvitations::default(),
            collaborators: CoreCollaborators(core.clone()),
            stars: AnyStars::default(),
            settings: AdminSettings::default(),
        }
    }

    /// Deploy keys, stars, topics, autolinks and invitations in MySQL
    /// (`store-mysql::repo_admin`); the rest as [`Stores::new`].
    ///
    /// # Parameters:
    /// - `core`: the core state.
    /// - `pool`: the database.
    ///
    /// # Returns
    /// The stores.
    pub fn mysql(core: &Arc<Core>, pool: &MySqlPool) -> Self {
        use gitvault_store_mysql::repo_admin::{MysqlAutolinks, MysqlDeployKeys, MysqlInvitations, MysqlStars, MysqlTopics};
        Self {
            keys: AnyDeployKeys::Mysql(MysqlDeployKeys::new(pool.clone())),
            autolinks: AnyAutolinks::Mysql(MysqlAutolinks::new(pool.clone())),
            topics: AnyTopics::Mysql(MysqlTopics::new(pool.clone())),
            invitations: AnyInvitations::Mysql(MysqlInvitations::new(pool.clone())),
            stars: AnyStars::Mysql(MysqlStars::new(pool.clone())),
            ..Self::new(core)
        }
    }
}

/// The crate's routes.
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
        .route("/repositories/{id}/forks", get(forks::list::<B>).post(forks::create::<B>))
        .route("/repositories/{id}/transfer", post(transfer::transfer::<B>))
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
        ready(self.0.abilities.try_grant_user(user, repo, RoleRef::Preset(to_role(p))))
    }
    fn update(&self, repo: RepoId, user: u64, p: InvitePermission) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        ready(self.0.abilities.try_grant_user(user, repo, RoleRef::Preset(to_role(p))))
    }
    fn is_org_member(&self, org: u64, user: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(self.0.abilities.org_role(user, org).map(|r| r.is_some()).map_err(authz_err))
    }
}

// ------------------------------------------------------------- policy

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

impl Full {
    /// `owner.can_create_repository?(user)`: an organization by the user's
    /// role (owners always; members when `members_can_create_repositories`;
    /// never in an archived organization), a user account only for itself.
    fn can_create_repository_in(&self, owner: &Account, user: u64) -> bool {
        if !owner.is_org() {
            return owner.id == user;
        }
        if owner.archived {
            return false;
        }
        match self.core.abilities.org_role(user, owner.id) {
            Ok(Some(OrgRole::Owner)) => true,
            Ok(Some(OrgRole::Member)) => owner.members_can_create_repositories,
            Ok(None) | Err(_) => false,
        }
    }

    /// `blocker.blocking?(blocked)`; an unreadable block store reads as a
    /// block (fail closed).
    fn blocks(&self, blocker: u64, blocked: u64) -> bool {
        use gitvault_moderation::ports::BlockStore;
        use gitvault_moderation::{AccountId, Timestamp};
        let now = Timestamp(super::unix_now());
        let f = self.people.moderation.blocks.get(AccountId(blocker), AccountId(blocked), now);
        !matches!(super::ready_now(f), Some(Ok(None)))
    }
}

/// `repo.forking_disabled?` (organizations_dependency.rb:527): a private
/// or internal repository of an organization, whose
/// `allow_private_repository_forking` setting defaults to off (and is not
/// modelled).
fn forking_disabled_now(repo: &Repository) -> bool {
    repo.owner_kind == AccountKind::Organization && !repo.visibility.is_public()
}

/// Policy facts. Nothing here is looser than legacy: user-level grants of
/// narrowing credentials are recognised only where a classic scope implies
/// them; what is not modelled (spam, enterprise policies, limits) is
/// absent rather than assumed.
impl AdminPolicy for Full {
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
    /// `ForkRepositoryOrchestration#can_fork_repository?`'s facts: the
    /// owner's policy (`fork_allowed?`, for an organization
    /// `can_create_repository?`) and `forker.can_fork?(parent, owner)`
    /// (`can_create_repository?` on the owner and `allows_forking?`).
    fn fork_facts(&self, parent: &Repository, forker: u64, owner: &Account) -> ForkFacts {
        let can_create = self.can_create_repository_in(owner, forker);
        // `allows_forking?`: public, or `allow_private_repository_forking?`
        // (on for user-owned repositories, off by default for organizations).
        let allows_forking = parent.visibility.is_public() || parent.owner_kind != AccountKind::Organization;
        ForkFacts {
            forker_spammy: false,
            forking_disabled: forking_disabled_now(parent),
            policy_allows: !owner.is_org() || can_create,
            owner_deleted: false,
            forker_can_fork: can_create && allows_forking,
            owner_hard_limited: false,
            concurrency_limited: false,
        }
    }
    /// `RepositoryTransfer`'s facts. `requester_can_admin` and
    /// `target_name_readable` come from the handler.
    fn transfer_facts(&self, repo: &Repository, requester: &Account, target: &Account) -> TransferFacts {
        let can_create = target.is_org() && self.can_create_repository_in(target, requester.id);
        let retired = super::ready_now(self.core.repos.is_retired(&target.login, &repo.name));
        TransferFacts {
            // `!private_fork?` (transfer_dependency.rb:12).
            can_transfer_ownership: !(repo.is_fork() && !repo.visibility.is_public()),
            policies_allow: true,
            requester_can_admin: false,
            // `requester_is_not_blocked_by_target`, and `owner.blocked_by?(target)`
            // (`async_transfer_ownership_to`).
            requester_blocked_by_target: self.blocks(target.id, requester.id) || self.blocks(target.id, repo.owner_id),
            target_hidden: false,
            owner_spammy: false,
            locked_on_migration: repo.locked,
            can_create_in_target: can_create,
            // Enterprises are not modelled: internal repositories stay.
            target_in_same_enterprise: false,
            target_name_readable: false,
            // An unreadable store reads as retired (fail closed).
            retired_namespace: !matches!(retired, Some(Ok(false))),
            // `requires_transfer_requests_from?`: a user other than the
            // requester; an organization where the requester cannot create.
            requires_request: if target.is_org() { !can_create } else { target.id != requester.id },
        }
    }
    /// Two-factor requirements are not modelled.
    fn two_factor_met(&self, _: &Repository, _: u64) -> bool {
        true
    }
    fn private_profile(&self, _: u64, _: Option<u64>) -> bool {
        false
    }
    /// `repo.empty?`: no refs in the core git repository.
    async fn repo_is_empty(&self, repo: &Repository) -> bool {
        <Core as ReposBackend>::repo_is_empty(&self.core, repo.id).await
    }
    fn can_create_in_org(&self, org: &Account, user: u64) -> bool {
        self.can_create_repository_in(org, user)
    }
    fn forking_disabled(&self, repo: &Repository) -> bool {
        forking_disabled_now(repo)
    }
    fn updates_invite_permission(&self, _: u64) -> bool {
        false
    }
}

// ------------------------------------------------------------- forks

fn store_err(e: StoreError) -> StorageError {
    match e {
        StoreError::Unavailable(_) => StorageError::Unavailable,
        other => StorageError::Other(format!("{other:?}")),
    }
}

/// `clone_fork`, run before answering: the fork's git directory gets the
/// parent's branches and tags (or only the default branch). A failed copy
/// deactivates the new row, so no repository is served without its data.
impl ForkCloner for Full {
    async fn enqueue_clone(&self, parent: &Repository, fork: &Repository, default_branch_only: bool) -> Result<(), StorageError> {
        match self.core.git.fork_into(parent.id, fork.id, &fork.default_branch, default_branch_only).await {
            Ok(()) => Ok(()),
            Err(e) => {
                let mut gone = fork.clone();
                gone.active = false;
                let _ = self.core.repos.update(gone).await;
                Err(StorageError::Other(format!("fork copy: {e:?}")))
            }
        }
    }
}

// ------------------------------------------------------------- transfers

/// `TransferRepositoryOrchestration`, the faithful subset, at once:
/// `update_owner` (with `new_name`), `setup_redirect` and
/// `delete_shadowed_redirects`, `destroy_protected_branches_bypassers` and
/// `destroy_ruleset_bypassers`, `add_new_teams` (read access for the named
/// teams of a target organization) and `update_owning_org_and_collaborators`
/// (team access of the old owner removed; direct collaborators kept,
/// except the new owner). Transfer requests (a user other than the
/// requester) cannot be delivered: [`TransferExecutor::supports_requests`]
/// is false.
impl TransferExecutor for Full {
    fn supports_requests(&self) -> bool {
        false
    }

    async fn start_request(&self, _: &Repository, _: &Account, _: &Account) -> Result<(), StorageError> {
        Err(StorageError::Other("transfer requests are not available".into()))
    }

    async fn transfer_now(
        &self,
        repo: &Repository,
        target: &Account,
        _requester: &Account,
        team_ids: &[u64],
        new_name: &str,
    ) -> Result<(), StorageError> {
        use gitvault_api_protection::ruleset::RulesetSource;
        use gitvault_api_protection::{ProtectionWriter, RulesetWriter};
        let store = &self.collab.repo_writes;
        let before = store.get(repo.id).await.map_err(store_err)?.filter(|r| r.active).ok_or_else(|| StorageError::Other("repository not found".into()))?;
        let name = gitvault_repos::normalize(new_name);
        // `check_for_retired_namespace`.
        if store.is_retired(&target.login, &name).await.map_err(store_err)? {
            return Err(StorageError::Other("retired namespace".into()));
        }
        let old_nwo = before.name_with_owner();
        let from_org = before.owner_kind == AccountKind::Organization;
        let mut moved = before.clone();
        moved.owner_id = target.id;
        moved.owner_login = target.login.clone();
        moved.owner_kind = target.kind;
        moved.name = name;
        gitvault_repos::service::save(store, &before, &mut moved, false, Full::now(self))
            .await
            .map_err(|e| StorageError::Other(format!("transfer: {e:?}")))?;
        store.add_redirect(&old_nwo, repo.id).await.map_err(store_err)?;
        store.delete_redirects(&moved.name_with_owner()).await.map_err(store_err)?;

        // Bypassers named by the old owner must not carry over.
        let protections = &self.protection.protections;
        for mut rec in protections.list(repo.id).await? {
            rec.force_push_allowances = Default::default();
            if from_org {
                rec.pull_request_allowances = Default::default();
                rec.dismissal_actors = Default::default();
                rec.authorized = Default::default();
            }
            protections.save(rec).await?;
        }
        let rulesets = &self.protection.rulesets;
        for mut rec in rulesets.list(RulesetSource::Repository(repo.id)).await? {
            rec.bypass_actors.clear();
            rulesets.save(rec).await?;
        }

        // Teams: the old owner's lose access; the named teams of a target
        // organization get read (`team.add_repository(repo, :pull)`).
        let abilities = &self.core.abilities;
        abilities.revoke_teams(repo.id);
        if target.is_org() {
            use gitvault_orgs::{OrgStore, TeamId};
            for &id in team_ids {
                if let Ok(team) = self.core.orgs.get_team(TeamId(id)).await {
                    if team.org.0 == target.id && !team.deleted {
                        abilities.grant_team(id, repo.id, RoleRef::Preset(RepoRole::Read));
                    }
                }
            }
        }
        // The new owner cannot also be a collaborator.
        abilities.revoke_user(target.id, repo.id);
        // The Pages CNAME uniqueness lookup reads the owner.
        self.repo.pages.store.set_owner(repo.id, target.id);
        Ok(())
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
    type Repos = AnyRepos;
    type Accounts = AnyAccounts;
    type Network = MemNetwork;
    type Keys = AnyDeployKeys;
    type KeyScreen = MemKeyScreen;
    type Autolinks = AnyAutolinks;
    type Topics = AnyTopics;
    type Invitations = AnyInvitations;
    type Collaborators = CoreCollaborators;
    type Stars = AnyStars;
    type Cloner = Full;
    type Transfers = Full;
    type Events = NoEvents;
    type Lookups = Full;
    type Policy = Full;

    fn api(&self) -> &Full {
        self
    }
    fn repos(&self) -> &AnyRepos {
        &self.core.repos
    }
    fn accounts(&self) -> &AnyAccounts {
        &self.core.accounts
    }
    fn network(&self) -> &MemNetwork {
        &self.repo.repo_admin.network
    }
    fn keys(&self) -> &AnyDeployKeys {
        &self.repo.repo_admin.keys
    }
    fn key_screen(&self) -> &MemKeyScreen {
        &self.repo.repo_admin.key_screen
    }
    fn autolinks(&self) -> &AnyAutolinks {
        &self.repo.repo_admin.autolinks
    }
    fn topics(&self) -> &AnyTopics {
        &self.repo.repo_admin.topics
    }
    fn invitations(&self) -> &AnyInvitations {
        &self.repo.repo_admin.invitations
    }
    fn collaborators(&self) -> &CoreCollaborators {
        &self.repo.repo_admin.collaborators
    }
    fn stars(&self) -> &AnyStars {
        &self.repo.repo_admin.stars
    }
    fn cloner(&self) -> &Full {
        self
    }
    fn transfers(&self) -> &Full {
        self
    }
    fn events(&self) -> &NoEvents {
        &NoEvents
    }
    fn lookups(&self) -> &Full {
        self
    }
    fn policy(&self) -> &Full {
        self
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
