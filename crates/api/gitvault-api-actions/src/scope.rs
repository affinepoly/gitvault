//! What the settings and organization endpoints load before they answer: a
//! repository with its organization and Actions configuration
//! ([`RepoScope`]), an organization after `find_org!` and `control_access
//! ..., forbid: true` ([`OrgScope`]), and audit entries ([`Audit`]).

use gitvault_actions::config::{OrgActionsConfig, RepoActionsConfig, RepoKind, RepoSettings};
use gitvault_actions::ports::ActionsConfigStore;
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::principal;
use gitvault_audit::{prepare, AuditEvent, AuditRecorder, Named, NoGeo, RepoRef, RequestContext};
use gitvault_core::auth::{AccountFacts, AccountScope, Principal};
use gitvault_core::ports::RepoInfo;
use gitvault_orgs::{MemberRole, OrgError, OrgId, OrgStore, Organization, UserId};

use crate::access::{enter, storage, Need, Req};
use crate::ports::OrgRepo;
use crate::ActionsBackend;

/// A repository after `find_repo!` and `control_access`, with its
/// organization and both levels of Actions configuration.
pub struct RepoScope {
    /// The caller.
    pub principal: Principal,
    /// The repository.
    pub repo: RepoInfo,
    /// The owning organization, if any.
    pub org: Option<Organization>,
    /// The repository's stored values.
    pub config: RepoActionsConfig,
    /// The organization's stored values.
    pub org_config: Option<OrgActionsConfig>,
    /// Visibility and ownership.
    pub kind: RepoKind,
}

impl RepoScope {
    /// Enters the repository endpoint and loads its configuration.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    /// - `need`: the endpoint's access check.
    ///
    /// # Returns
    /// The scope.
    ///
    /// # Errors
    /// The access check's 403/404, or a 500 when a store fails.
    pub async fn enter<B: ActionsBackend>(b: &B, r: &Req, need: Need) -> Result<Self, ApiError> {
        let (principal, repo) = enter(b, r, need).await?;
        let org = match b.repo_org(repo.id) {
            Some(id) => Some(b.orgs().get_org(OrgId(id)).await.map_err(|_| ApiError::status(500))?),
            None => None,
        };
        let config = b.settings().repo_config(repo.id.get()).await.map_err(storage)?;
        let org_config = match &org {
            Some(o) => Some(b.settings().org_config(o.id.0).await.map_err(storage)?),
            None => None,
        };
        let kind = RepoKind {
            public: b.repo_public(repo.id),
            owner_is_org: org.is_some(),
            in_enterprise: org.as_ref().is_some_and(|o| o.business.is_some()),
        };
        Ok(Self { principal, repo, org, config, org_config, kind })
    }

    /// `repo_self_hosted_runners_disabled_by_owner?` for a repository that
    /// already passed its access check.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// Whether its organization keeps repository-level runners off.
    ///
    /// # Errors
    /// A 500 when a store fails.
    pub async fn runners_disabled_by_owner<B: ActionsBackend>(b: &B, repo: &RepoInfo) -> Result<bool, ApiError> {
        let Some(org) = b.repo_org(repo.id) else { return Ok(false) };
        let config = b.settings().repo_config(repo.id.get()).await.map_err(storage)?;
        let org_config = b.settings().org_config(org).await.map_err(storage)?;
        let kind = RepoKind { public: b.repo_public(repo.id), owner_is_org: true, in_enterprise: false };
        Ok(RepoSettings::new(&config, Some(&org_config), kind).runners_disabled_by_owner())
    }

    /// The effective settings.
    ///
    /// # Returns
    /// The view over both levels.
    pub fn settings(&self) -> RepoSettings<'_> {
        RepoSettings::new(&self.config, self.org_config.as_ref(), self.kind)
    }

    /// Saves the repository's values.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    ///
    /// # Errors
    /// A 500 when the store fails.
    pub async fn save<B: ActionsBackend>(&self, b: &B) -> Result<(), ApiError> {
        b.settings().save_repo_config(self.repo.id.get(), self.config.clone()).await.map_err(storage)
    }

    /// The repository as an audit reference.
    ///
    /// # Returns
    /// The reference.
    pub fn audit_ref(&self) -> RepoRef {
        RepoRef::new(format!("{}/{}", self.repo.owner_login, self.repo.name), self.repo.id.get(), self.kind.public)
    }
}

/// An organization endpoint's `control_access` verb and `forbid_message`.
#[derive(Clone, Copy)]
pub struct OrgNeed {
    /// The credential layer.
    pub scope: &'static AccountScope,
    /// The 403 message.
    pub forbid_message: &'static str,
}

/// An organization after `find_org!` and `control_access ..., resource:
/// org, forbid: true`.
pub struct OrgScope {
    /// The caller.
    pub principal: Principal,
    /// The organization.
    pub org: Organization,
}

impl OrgScope {
    /// `find_org!` (404 for an unknown id) and the access check: the user
    /// must be an organization owner (installations are decided by their
    /// permissions alone) and the credential must carry the scope or
    /// permission. Every denial is a 403: the credential's message when its
    /// user would be allowed, else the forbid message (anonymous callers
    /// included, `forbid: true` without `challenge`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request (path parameter `org`).
    /// - `need`: the verb.
    ///
    /// # Returns
    /// The scope.
    ///
    /// # Errors
    /// 404, 403, or 500 when the store fails.
    pub async fn enter<B: ActionsBackend>(b: &B, r: &Req, need: OrgNeed) -> Result<Self, ApiError> {
        let p = principal(&r.auth, b.authn(), &r.headers)?;
        let id = r.p("org").parse::<u64>().ok().filter(|n| *n > 0).ok_or_else(ApiError::not_found)?;
        let org = match b.orgs().get_org(OrgId(id)).await {
            Ok(o) => o,
            Err(OrgError::OrgNotFound(_)) => return Err(ApiError::not_found()),
            Err(_) => return Err(ApiError::status(500)),
        };
        let user_allowed = match &p {
            Principal::Actor { id, .. } => org.member_role(UserId(*id)) == Some(MemberRole::Owner),
            Principal::Installation { .. } => true,
            Principal::Anonymous => false,
        };
        let facts = AccountFacts { id, is_org: true };
        match (user_allowed, p.account_credential(need.scope, &facts)) {
            (true, Ok(())) => Ok(Self { principal: p, org }),
            (true, Err(_)) => {
                let message = p.grant().map(|g| g.kind().forbidden_message()).unwrap_or(need.forbid_message);
                Err(ApiError::new(403, message))
            }
            (false, _) => Err(ApiError::new(403, need.forbid_message)),
        }
    }

    /// The organization's stored Actions values.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    ///
    /// # Returns
    /// The values.
    ///
    /// # Errors
    /// A 500 when the store fails.
    pub async fn config<B: ActionsBackend>(&self, b: &B) -> Result<OrgActionsConfig, ApiError> {
        b.settings().org_config(self.org.id.0).await.map_err(storage)
    }

    /// Saves the organization's values.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `config`: the new values.
    ///
    /// # Errors
    /// A 500 when the store fails.
    pub async fn save<B: ActionsBackend>(&self, b: &B, config: OrgActionsConfig) -> Result<(), ApiError> {
        b.settings().save_org_config(self.org.id.0, config).await.map_err(storage)
    }

    /// The organization's repositories, sorted by full name
    /// (`sorted_by(:full_name, "asc")`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    ///
    /// # Returns
    /// The repositories.
    pub fn repositories<B: ActionsBackend>(&self, b: &B) -> Vec<OrgRepo> {
        let mut all = b.org_repositories(self.org.id.0);
        all.sort_by_key(|a| a.full_name.to_lowercase());
        all
    }

    /// `org.repositories.where(id: ids)`: the ids of this organization's
    /// repositories among `ids`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `ids`: the requested ids.
    ///
    /// # Returns
    /// The ids that belong to the organization, in the organization's order.
    pub fn own_ids<B: ActionsBackend>(&self, b: &B, ids: &[u64]) -> Vec<u64> {
        self.repositories(b).into_iter().map(|r| r.id).filter(|id| ids.contains(id)).collect()
    }

    /// The organization as an audit reference.
    ///
    /// # Returns
    /// The reference.
    pub fn audit_ref(&self) -> Named {
        Named::new(self.org.login.clone(), self.org.id.0)
    }
}

/// Records audit entries for the endpoints.
pub struct Audit;

impl Audit {
    /// Records an event for the caller of a request. Failures to record
    /// are not the caller's concern and are dropped.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    /// - `p`: the caller.
    /// - `event`: the event.
    pub async fn record<B: ActionsBackend>(b: &B, r: &Req, p: &Principal, event: AuditEvent) {
        let h = |name: &str| r.headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let actor = p.actor_id().map(|id| Named::new(b.user_login(id).unwrap_or_default(), id));
        let ctx = RequestContext {
            actor,
            user_agent: h("user-agent"),
            request_id: h("x-gitvault-request-id"),
            ..Default::default()
        };
        let _ = b.audit().record(prepare(event, &ctx, b.now() * 1000, &NoGeo)).await;
    }
}
