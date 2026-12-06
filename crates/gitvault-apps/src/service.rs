//! Use cases over the ports: authenticate an app, install it, issue and
//! recognise installation tokens.

use gitvault_core::RepoId;
use jsonwebtoken::DecodingKey;

use crate::installation::{Installation, InstallationId, RepositorySelection};
use crate::integration::{Account, Integration, IntegrationId};
use crate::jwt::{self, AppCredentials, Issuer, JwtError};
use crate::permissions::{self};
use crate::ports::{AppStore, RepositoryDirectory, TokenStore};
use crate::token::{self, AccessGrant, InstallationToken, ScopeOptions, TokenError, TokenRequest};

/// The JSON body of `POST /app/installations/:id/access_tokens`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenRequestBody {
    pub permissions: Option<Vec<(String, String)>>,
    pub repository_ids: Vec<u64>,
    pub repositories: Vec<String>,
}

/// Why an app cannot be installed (`Integration::Permissions#can_install?`
/// reasons, integration/permissions.rb:90-115). Actor checks (admin of the
/// target, spammy, verified email) are the caller's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallDenied {
    AttributionOnlySystemIdentity,
    Suspended,
    NotInstallableOn,
    MissingVersion,
    AlreadyInstalled,
}

pub struct AppService<S, R, T> {
    pub apps: S,
    pub repos: R,
    pub tokens: T,
    pub scope_options: ScopeOptions,
}

impl<S: AppStore, R: RepositoryDirectory, T: TokenStore> AppService<S, R, T> {
    pub fn new(apps: S, repos: R, tokens: T) -> Self {
        AppService { apps, repos, tokens, scope_options: ScopeOptions::default() }
    }

    /// `Api::IntegrationAssertion#valid?`: the app a JWT authenticates.
    pub async fn authenticate_app(&self, assertion: &str, now: i64) -> Result<Integration, TokenError> {
        let issuer = jwt::parse_assertion(assertion, now).map_err(TokenError::Unauthenticated)?;
        let found = match issuer {
            Issuer::Id(id) => match u64::try_from(id) {
                Ok(id) => self.apps.get_integration(IntegrationId(id)).await,
                Err(_) => Ok(None),
            },
            Issuer::ClientId(key) => self.apps.find_integration_by_client_id(&key).await,
        }
        .map_err(TokenError::Storage)?;
        let app = found.ok_or(TokenError::Unauthenticated(JwtError::NotFound))?;
        let pems = self.apps.public_keys(app.id).await.map_err(TokenError::Storage)?;
        let keys: Vec<DecodingKey> =
            pems.iter().filter_map(|p| DecodingKey::from_rsa_pem(p.as_bytes()).ok()).collect();
        let creds = AppCredentials {
            public_keys: &keys,
            suspended: app.suspended(),
            attribution_only: app.attribution_only,
        };
        jwt::verify_assertion(assertion, &creds, now).map_err(TokenError::Unauthenticated)?;
        Ok(app)
    }

    /// Installs `app` on `target` at its latest version.
    pub async fn install(
        &self,
        app: &Integration,
        id: InstallationId,
        target: Account,
        target_business: Option<u64>,
        selection: RepositorySelection,
    ) -> Result<Result<Installation, InstallDenied>, gitvault_core::StorageError> {
        if app.attribution_only {
            return Ok(Err(InstallDenied::AttributionOnlySystemIdentity));
        }
        if app.suspended() {
            return Ok(Err(InstallDenied::Suspended));
        }
        let Some(version) = self.apps.get_version(app.id, app.latest_version).await? else {
            return Ok(Err(InstallDenied::MissingVersion));
        };
        if !app.installable_on(target, target_business, &version.permissions) {
            return Ok(Err(InstallDenied::NotInstallableOn));
        }
        let installation = Installation::new(id, target, selection, &version);
        match self.apps.save_installation(&installation).await {
            Ok(()) => Ok(Ok(installation)),
            Err(gitvault_core::StorageError::Conflict { .. }) => Ok(Err(InstallDenied::AlreadyInstalled)),
            Err(e) => Err(e),
        }
    }

    /// `POST /app/installations/:installation_id/access_tokens`
    /// (integrations.rb:161-275). Returns the plaintext token and the
    /// stored record.
    pub async fn create_installation_token(
        &self,
        app: &Integration,
        installation_id: InstallationId,
        body: &TokenRequestBody,
        now: i64,
    ) -> Result<(String, InstallationToken), TokenError> {
        // validate_access_token_request_payload! runs first.
        if let Some(raw) = &body.permissions {
            permissions::parse_map(raw.iter().map(|(r, l)| (r.as_str(), l.as_str())))
                .ok_or(TokenError::InvalidPermissionActions)?;
        }
        let installation = self
            .apps
            .get_installation(installation_id)
            .await
            .map_err(TokenError::Storage)?
            .filter(|i| i.integration_id == app.id)
            .ok_or(TokenError::InstallationNotFound)?;
        if installation.suspended() {
            return Err(TokenError::InstallationSuspended);
        }

        // fetch_repository_ids: ids, then names (all must resolve), deduped.
        let mut ids: Vec<RepoId> = Vec::new();
        for raw in &body.repository_ids {
            ids.push(RepoId::new(*raw).ok_or(TokenError::Scope(
                token::ScopeDenied::RepositoriesNotAvailableToTarget,
            ))?);
        }
        if !body.repositories.is_empty() {
            let found = self
                .repos
                .find_by_names(installation.target, &body.repositories)
                .await
                .map_err(TokenError::Storage)?;
            let all_found = body
                .repositories
                .iter()
                .all(|n| found.iter().any(|r| r.name.eq_ignore_ascii_case(n)));
            if !all_found {
                return Err(TokenError::RepositoryNamesNotFound);
            }
            ids.extend(found.iter().map(|r| r.id));
        }
        let mut owners = std::collections::HashMap::new();
        for id in &ids {
            if let Some(info) = self.repos.get_repo(*id).await.map_err(TokenError::Storage)? {
                owners.insert(*id, info.owner);
            }
        }
        let request = TokenRequest { permissions: body.permissions.clone(), repository_ids: ids };
        let grant = token::plan_token(&installation, &request, self.scope_options, |id| owners.get(&id).copied())?;
        let (plain, record) = token::issue(grant, now);
        self.tokens.insert(&record).await.map_err(TokenError::Storage)?;
        Ok((plain, record))
    }

    /// The grant behind a `ghs_` token, or `None` if it is malformed,
    /// unknown, expired, or its installation is gone or suspended.
    pub async fn authenticate_installation_token(
        &self,
        plaintext: &str,
        now: i64,
    ) -> Result<Option<AccessGrant>, gitvault_core::StorageError> {
        if !token::valid_checksum(plaintext) {
            return Ok(None);
        }
        let Some(record) = self.tokens.find_by_hash(&token::hash_token(plaintext)).await? else {
            return Ok(None);
        };
        if record.expires_at <= now {
            return Ok(None);
        }
        match self.apps.get_installation(record.grant.installation_id).await? {
            Some(i) if !i.suspended() => Ok(Some(record.grant)),
            _ => Ok(None),
        }
    }
}
