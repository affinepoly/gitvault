//! The organization or enterprise an SSO route names.

use gitvault_core::StorageError;
use gitvault_orgs::{Business, BusinessRole, MemberRole, Organization};
use gitvault_sso::assertion::ServiceProvider;
use gitvault_sso::ids::{ProviderTarget, UserId, UserSessionId};
use gitvault_sso::store::{IdentityQuery, SsoStore};

use crate::WebSsoBackend;

/// An organization or an enterprise.
#[derive(Clone, Debug)]
pub enum Owner {
    /// `/orgs/{org}`.
    Org(Organization),
    /// `/enterprises/{slug}`.
    Business(Business),
}

impl Owner {
    /// Looks up an organization by login.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `login`: the login.
    ///
    /// # Returns
    /// The owner, if it exists.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn org<B: WebSsoBackend>(b: &B, login: &str) -> Result<Option<Self>, StorageError> {
        Ok(b.org_by_login(login).await?.map(Self::Org))
    }

    /// Looks up an enterprise by slug.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `slug`: the slug.
    ///
    /// # Returns
    /// The owner, if it exists.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn business<B: WebSsoBackend>(b: &B, slug: &str) -> Result<Option<Self>, StorageError> {
        Ok(b.business_by_slug(slug).await?.map(Self::Business))
    }

    /// The provider target.
    ///
    /// # Returns
    /// `Org` or `Business` with the id.
    pub fn target(&self) -> ProviderTarget {
        match self {
            Self::Org(o) => ProviderTarget::Org(o.id),
            Self::Business(b) => ProviderTarget::Business(b.id),
        }
    }

    /// The path segment: `orgs` or `enterprises`.
    ///
    /// # Returns
    /// The segment.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Org(_) => "orgs",
            Self::Business(_) => "enterprises",
        }
    }

    /// The login or slug.
    ///
    /// # Returns
    /// The name in URLs.
    pub fn name(&self) -> &str {
        match self {
            Self::Org(o) => &o.login,
            Self::Business(b) => &b.slug,
        }
    }

    /// The URL segment after `orgs/` or `enterprises/`: the organization
    /// login, or the enterprise id (enterprises are looked up by id; slug
    /// lookup needs an organization store method not yet available).
    ///
    /// # Returns
    /// The segment.
    pub fn segment(&self) -> String {
        match self {
            Self::Org(o) => o.login.clone(),
            Self::Business(b) => b.id.0.to_string(),
        }
    }

    /// The SSO page path, `/orgs/{org}/sso` or `/enterprises/{id}/sso`.
    ///
    /// # Returns
    /// The path.
    pub fn sso_path(&self) -> String {
        format!("/{}/{}/sso", self.kind(), self.segment())
    }

    /// The SP entity id and ACS URL.
    ///
    /// # Parameters:
    /// - `web_base`: the deployment's web URL.
    ///
    /// # Returns
    /// The service provider.
    pub fn service_provider(&self, web_base: &str) -> ServiceProvider {
        ServiceProvider::for_owner(web_base, self.kind(), &self.segment())
    }

    /// Whether the user administers SSO here: an organization owner or an
    /// enterprise owner.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// `true` for owners.
    pub fn is_admin(&self, user: u64) -> bool {
        match self {
            Self::Org(o) => o.member_role(UserId(user)) == Some(MemberRole::Owner),
            Self::Business(b) => b.role_of(UserId(user)) == BusinessRole::Owner,
        }
    }

    /// Whether the user may see this owner's SSO page: a member (or
    /// outside collaborator) of the organization, or anyone affiliated
    /// with the enterprise.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// `true` when the page is theirs to see.
    pub fn is_affiliated(&self, user: u64) -> bool {
        match self {
            Self::Org(o) => o.member_role(UserId(user)).is_some() || o.is_outside_collaborator(UserId(user)),
            Self::Business(b) => b.role_of(UserId(user)) != BusinessRole::Unaffiliated,
        }
    }

    /// Whether this browser session has an active SSO session here.
    ///
    /// # Parameters:
    /// - `store`: the identity store.
    /// - `user`: the user id.
    /// - `user_session`: the browser session id.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// `(linked, active)`: the user has an identity here, and an active
    /// SSO session for this browser session.
    ///
    /// # Errors
    /// When the store is unavailable.
    pub async fn session_state<S: SsoStore>(&self, store: &S, user: u64, user_session: u64, now: i64) -> Result<(bool, bool), StorageError> {
        let identities = store.identities(self.target(), IdentityQuery::User(UserId(user))).await?;
        let mut active = false;
        for i in identities.iter().filter(|i| i.deleted_at.is_none()) {
            if store
                .sessions(i.id)
                .await?
                .iter()
                .any(|s| s.user_session_id == UserSessionId(user_session) && s.is_active(now))
            {
                active = true;
                break;
            }
        }
        Ok((identities.iter().any(|i| i.deleted_at.is_none()), active))
    }
}
