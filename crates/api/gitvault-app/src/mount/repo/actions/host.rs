//! The application side of the Actions engine ([`EngineHost`]) and of the
//! runner endpoints ([`ActionsService`]), both implemented for [`Full`].
//!
//! - Settings: the repository's stored Actions values under its
//!   organization's (`gitvault_actions::config::RepoSettings`).
//! - Secrets a job reads: organization secrets visible to the repository
//!   (`all`; `private` for private and internal repositories only;
//!   `selected` when the repository is listed), then repository secrets,
//!   then the job environment's; a later level wins on a name clash (as
//!   GitHub: environment over repository over organization). Values are
//!   opened with the engine's keys; errors never carry them.
//! - Variables: the same levels and order.
//! - Job tokens: a fine-grained token in the core token store, granted on
//!   the one repository with the job's permissions (plus `metadata: read`),
//!   acting as the run's triggering user (credentials only narrow), expiring
//!   with the job, and revoked by the engine at the job's end.
//! - Branch protection: the classic protections only (rulesets are not
//!   consulted for `protected_branches` deployment policies).

use std::collections::BTreeMap;
use std::future::Future;

use gitvault_actions::config::{RepoKind, RepoSettings};
use gitvault_actions::policy::DefaultWorkflowPermissions;
use gitvault_actions::oidc::RepoSubjectClaim;
use gitvault_actions::ports::{ActionsConfigStore, CredentialKind, CredentialStore};
use gitvault_actions::runners::RunnerOwner;
use gitvault_actions::secrets::{SecretOwner, Visibility as SecretVisibility};
use gitvault_actions_engine::logs::AnyLogStore;
use gitvault_actions_engine::ports::{ActionsSettings, EngineHost, IssuedJobToken, JobTokenRequest, RepoFacts};
use gitvault_actions_engine::store::MemEngineStore;
use gitvault_actions_engine::EngineError;
use gitvault_actions_service::ActionsService;
use gitvault_api::app::RepoAbilities;
use gitvault_auth::token::{FineGrantedAccess, Grant, PermissionLevel, RepositorySelection, StoredToken, Target, TokenAccess};
use gitvault_auth::TokenStore;
use gitvault_authz::{AbilityStore, RepoRole};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::ProtectionStore;
use gitvault_environments::{Environment, EnvironmentName, EnvironmentStore, Reviewer, ReviewerKind};
use gitvault_repos::model::{AccountKind, Visibility};
use gitvault_repos::store::{AccountLookup, RepoStore};

use super::ActionsEngine;
use crate::state::Full;

/// Lookups the host answers from.
pub struct HostLookups;

impl HostLookups {
    /// A repository's facts, for active repositories only.
    ///
    /// # Parameters:
    /// - `full`: the application.
    /// - `repo`: the repository id.
    ///
    /// # Returns
    /// The facts, or `None`.
    pub fn facts(full: &Full, repo: u64) -> Option<RepoFacts> {
        let row = super::super::repo_row(full, RepoId::new(repo)?)?;
        Some(RepoFacts {
            id: repo,
            name: row.name,
            owner_login: row.owner_login,
            owner_id: row.owner_id,
            owner_is_org: row.owner_kind == AccountKind::Organization,
            visibility: match row.visibility {
                Visibility::Public => "public",
                Visibility::Private => "private",
                Visibility::Internal => "internal",
            }
            .into(),
            default_branch: row.default_branch,
        })
    }

    /// The credentials a job may read at one level.
    async fn level(full: &Full, kind: CredentialKind, owner: SecretOwner, repo: &RepoFacts, out: &mut BTreeMap<String, String>) -> Result<(), EngineError> {
        let store = &full.repo.actions.credentials;
        let rows = store.list(kind, owner).await.map_err(|_| EngineError::Internal("the credential store is unavailable".into()))?;
        for row in rows {
            let visible = match (&owner, &row.visibility) {
                (SecretOwner::Organization(_), SecretVisibility::All) => true,
                (SecretOwner::Organization(_), SecretVisibility::Private) => !repo.public(),
                (SecretOwner::Organization(_), SecretVisibility::Selected(ids)) => ids.contains(&repo.id),
                (SecretOwner::Organization(_), SecretVisibility::Owner) => false,
                _ => true,
            };
            if !visible {
                continue;
            }
            let value = match kind {
                CredentialKind::Variable => row.value.clone().unwrap_or_default(),
                CredentialKind::Secret => {
                    let Some(raw) = store.raw_value(kind, owner, &row.name) else { continue };
                    full.repo.actions.engine.open_secret(owner, &raw).await?
                }
            };
            out.insert(row.name, value);
        }
        Ok(())
    }

    /// Organization, repository, then environment credentials.
    async fn credentials(full: &Full, kind: CredentialKind, repo: &RepoFacts, environment_id: Option<u64>) -> Result<BTreeMap<String, String>, EngineError> {
        let mut out = BTreeMap::new();
        if repo.owner_is_org {
            Self::level(full, kind, SecretOwner::Organization(repo.owner_id), repo, &mut out).await?;
        }
        Self::level(full, kind, SecretOwner::Repository(repo.id), repo, &mut out).await?;
        if let Some(environment_id) = environment_id {
            Self::level(full, kind, SecretOwner::Environment { repository_id: repo.id, environment_id }, repo, &mut out).await?;
        }
        Ok(out)
    }

    /// The fine-grained permission names of the job token's scopes
    /// (`pull-requests` → `pull_requests`); `id-token` is the engine's own.
    fn permissions(scopes: &BTreeMap<String, String>) -> BTreeMap<String, PermissionLevel> {
        let mut out = BTreeMap::from([("metadata".to_owned(), PermissionLevel::Read)]);
        for (scope, level) in scopes {
            if scope == "id-token" {
                continue;
            }
            let level = match level.as_str() {
                "write" => PermissionLevel::Write,
                "read" => PermissionLevel::Read,
                _ => continue,
            };
            out.insert(scope.replace('-', "_"), level);
        }
        out
    }
}

impl EngineHost for Full {
    fn repo_facts(&self, repo: u64) -> impl Future<Output = Option<RepoFacts>> + Send + '_ {
        std::future::ready(HostLookups::facts(self, repo))
    }

    fn user_login(&self, user: u64) -> Option<String> {
        self.people.accounts.users.store.user_now(user).map(|u| u.login)
    }

    fn user_can_write(&self, repo: &RepoFacts, user: u64) -> impl Future<Output = bool> + Send + '_ {
        let abilities = RepoAbilities { repos: self.core.repos.clone(), abilities: self.core.abilities.clone() };
        let can = RepoId::new(repo.id)
            .and_then(|id| gitvault_authz::effective_permission(&abilities, user, id).ok())
            .and_then(|e| e.role)
            .is_some_and(|r| r >= RepoRole::Write);
        std::future::ready(can)
    }

    fn settings(&self, repo: &RepoFacts) -> impl Future<Output = ActionsSettings> + Send + '_ {
        let repo = repo.clone();
        async move {
            let store = &self.repo.actions.settings;
            let Ok(config) = store.repo_config(repo.id).await else { return ActionsSettings { enabled: false, ..ActionsSettings::default() } };
            let org = if repo.owner_is_org {
                match store.org_config(repo.owner_id).await {
                    Ok(o) => Some(o),
                    Err(_) => return ActionsSettings { enabled: false, ..ActionsSettings::default() },
                }
            } else {
                None
            };
            let kind = RepoKind { public: repo.public(), owner_is_org: repo.owner_is_org, in_enterprise: false };
            let view = RepoSettings::new(&config, org.as_ref(), kind);
            let fork = view.fork_pr_workflows();
            let claim = RepoSubjectClaim::resolve(&config.oidc, org.as_ref());
            let oidc_claim_keys = if claim.include_claim_keys.is_empty() {
                ActionsSettings::default().oidc_claim_keys
            } else {
                claim.include_claim_keys
            };
            ActionsSettings {
                enabled: !view.disabled(),
                default_write: view.workflow_permissions().default_permissions == DefaultWorkflowPermissions::Write,
                fork_runs: fork.runs(),
                fork_write_tokens: fork.write_tokens(),
                fork_secrets: fork.secrets(),
                fork_approval_required: true,
                oidc_claim_keys,
                repo_runners_disabled: view.runners_disabled_by_owner(),
            }
        }
    }

    fn job_secrets(&self, repo: &RepoFacts, environment_id: Option<u64>) -> impl Future<Output = Result<BTreeMap<String, String>, EngineError>> + Send + '_ {
        let repo = repo.clone();
        async move { HostLookups::credentials(self, CredentialKind::Secret, &repo, environment_id).await }
    }

    fn job_variables(&self, repo: &RepoFacts, environment_id: Option<u64>) -> impl Future<Output = Result<BTreeMap<String, String>, EngineError>> + Send + '_ {
        let repo = repo.clone();
        async move { HostLookups::credentials(self, CredentialKind::Variable, &repo, environment_id).await }
    }

    fn issue_job_token(&self, request: JobTokenRequest) -> impl Future<Output = Result<IssuedJobToken, EngineError>> + Send + '_ {
        let tokens = &self.repo.actions.job_tokens;
        let new = gitvault_auth::format::generate_fine_grained();
        let handle = tokens.allocate();
        let target = if request.owner_is_org { Target::Organization(request.owner_id) } else { Target::User(request.owner_id) };
        let grant = Grant {
            target,
            repository_selection: RepositorySelection::Subset,
            repository_ids: vec![request.repository_id],
            permissions: HostLookups::permissions(&request.permissions),
        };
        let stored = StoredToken {
            id: super::JobTokens::ID_BASE + handle,
            actor_id: request.actor_id,
            kind: new.kind,
            hashed_token: new.hashed.clone(),
            token_last_eight: new.last_eight.clone(),
            access: TokenAccess::FineGrained(FineGrantedAccess { grants: vec![grant] }),
            expires_at: Some(request.expires_at.max(0) as u64),
            accessed_at: None,
            created_at: self.now().max(0) as u64,
            app_token_expiration_enabled: false,
        };
        let result = match self.core.tokens.store().insert(stored) {
            Ok(()) => {
                tokens.remember(handle, new.hashed);
                Ok(IssuedJobToken { token: new.raw, handle })
            }
            Err(_) => Err(EngineError::Internal("the token store is unavailable".into())),
        };
        std::future::ready(result)
    }

    fn revoke_job_token(&self, handle: u64) -> impl Future<Output = ()> + Send + '_ {
        if let Some(hash) = self.repo.actions.job_tokens.take(handle) {
            let _ = self.core.tokens.store().revoke_by_hash(&hash, self.now().max(0) as u64);
        }
        std::future::ready(())
    }

    async fn environment(&self, repo: u64, name: String) -> Result<Environment, EngineError> {
        let store = &*self.repo.environments.environments;
        let valid = EnvironmentName::parse(&name).map_err(|e| EngineError::invalid(e.message()))?;
        if let Some(e) = store.find(repo, valid.as_str().to_owned()).await.map_err(EngineError::Storage)? {
            return Ok(e);
        }
        let (e, _) = store.create(repo, valid.into_string(), self.now()).await.map_err(EngineError::Storage)?;
        Ok(e)
    }

    async fn branch_protected(&self, repo: u64, branch: String) -> bool {
        let Some(id) = RepoId::new(repo) else { return false };
        match self.protection.protections.protections(id).await {
            Ok(ps) => gitvault_core::protection::select(&ps, &format!("refs/heads/{branch}")).is_some(),
            Err(_) => false,
        }
    }

    fn is_reviewer(&self, user: u64, reviewer: Reviewer) -> impl Future<Output = bool> + Send + '_ {
        let yes = match reviewer.kind {
            ReviewerKind::User => reviewer.id == user,
            ReviewerKind::Team => self.core.abilities.teams_of(user).is_ok_and(|t| t.contains(&reviewer.id)),
        };
        std::future::ready(yes)
    }
}

impl ActionsService for Full {
    type Store = MemEngineStore;
    type Logs = AnyLogStore;
    type Host = Full;

    fn engine(&self) -> &ActionsEngine {
        &self.repo.actions.engine
    }

    fn host(&self) -> &Full {
        self
    }

    async fn resolve_owner(&self, owner: String, repo: Option<String>) -> Option<RunnerOwner> {
        let account = self.core.accounts.by_login(&owner)?;
        match repo {
            Some(name) => {
                let r = self.core.repos.find_by_name(account.id, &name).await.ok()??;
                r.active.then(|| RunnerOwner::Repository(r.id.get()))
            }
            None => (account.kind == AccountKind::Organization).then_some(RunnerOwner::Organization(account.id)),
        }
    }
}
