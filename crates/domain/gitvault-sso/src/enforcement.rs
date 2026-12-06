//! SAML SSO enforcement.
//!
//! - Who must satisfy SAML for an organization:
//!   `Organization::SamlEnforcementPolicy` and `Business::SamlEnforcementPolicy`
//!   (packages/external_identities/app/models/{organization,business}/saml_enforcement_policy.rb),
//!   with the SSO owner from `external_identity_session_owner`
//!   (organization/saml_sso_enforcement_dependency.rb).
//! - The credential rule: a token used against an SSO-enforced organization
//!   must have an active credential authorization for it, else 403 with the
//!   `X-GitVault-SSO` header (`organization_credential_authorized?`,
//!   app/platform/authorization.rb:1808-1874).
//! - Partial results: list endpoints spanning organizations name the ones
//!   the credential is not authorized for (`set_sso_partial_results_header`,
//!   authorization.rb:409-414).

use gitvault_orgs::{Business, BusinessRole, OrgError, OrgStore, Organization};

use crate::credential::{business_wide, pick, CredentialRef, ResourceVisibility};
use crate::error::SsoError;
use crate::ids::{OrgId, ProviderTarget, UserId, UserSessionId};
use crate::store::{AccountFacts, AuthorizationRequests, IdentityQuery, SsoStore};

/// The base 403 message (authorization.rb:1820).
pub const ENFORCED_MESSAGE: &str = "Resource protected by organization SAML enforcement.";

/// `sso_credential_authorization_help_url` path under the docs base
/// (lib/github/config.rb:3729-3732).
pub const HELP_PATH: &str = "/articles/authenticating-to-a-gitvault-organization-with-saml-single-sign-on/";

/// The response header.
pub const SSO_HEADER: &str = "x-gitvault-sso";

/// How the caller authenticated, as far as SSO cares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SsoCaller {
    /// Not subject to the rule: app installations (`integration_bot_request?`),
    /// fine-grained tokens (`user_programmatic_access_request?`) and remote
    /// token auth (authorization.rb:1811-1813).
    Exempt,
    /// A stored token or other credential (`@oauth`).
    Token(SsoCredential),
    /// A browser session: satisfied by an active SSO session for it.
    WebSession(UserSessionId),
    /// Anything else (password basic auth).
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SsoCredential {
    pub reference: CredentialRef,
    /// `personal_access_token?`: messages say "Personal Access" not "OAuth".
    pub personal_access_token: bool,
    /// `saml_enforceable?`: tokens that are not (legacy: some first-party
    /// tokens) skip the rule.
    pub saml_enforceable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SsoDecision {
    Allow,
    /// 403 with `message` and the `X-GitVault-SSO: header` value, and the
    /// SSO help URL as `documentation_url`.
    Forbidden { header: String, message: String },
    /// A browser session without SSO: legacy sets no message, so the request
    /// gets the endpoint's ordinary not-found answer.
    NotFound,
}

async fn org_or_storage<O: OrgStore + Sync>(orgs: &O, id: OrgId) -> Result<Option<Organization>, SsoError> {
    match orgs.get_org(id).await {
        Ok(o) => Ok(Some(o)),
        Err(OrgError::OrgNotFound(_)) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// `external_identity_session_owner`: the enterprise when it manages users
/// or has SAML itself, else the organization.
pub async fn session_owner<S: SsoStore, F: AccountFacts>(
    store: &S,
    facts: &F,
    org: &Organization,
) -> Result<ProviderTarget, SsoError> {
    if let Some(b) = org.business {
        if facts.business(b).await?.emu || store.provider(ProviderTarget::Business(b)).await?.is_some() {
            return Ok(ProviderTarget::Business(b));
        }
    }
    Ok(ProviderTarget::Org(org.id))
}

/// `Organization#saml_sso_enabled?`: enterprise plan and a provider.
pub async fn org_saml_enabled<S: SsoStore, F: AccountFacts>(store: &S, facts: &F, org: OrgId) -> Result<bool, SsoError> {
    Ok(facts.org(org).await?.business_plus && store.provider(ProviderTarget::Org(org)).await?.is_some())
}

/// `sso_enabled_on_business?`: the SSO owner is an enterprise with a provider.
pub async fn sso_enabled_on_business<S: SsoStore, F: AccountFacts>(
    store: &S,
    facts: &F,
    org: &Organization,
) -> Result<bool, SsoError> {
    match session_owner(store, facts, org).await? {
        ProviderTarget::Business(b) => {
            Ok(store.provider(ProviderTarget::Business(b)).await?.is_some() || facts.business(b).await?.oidc)
        }
        ProviderTarget::Org(_) => Ok(false),
    }
}

/// `Business#member?`: an owner, billing manager, or member of one of its
/// organizations. Unaffiliated enterprise members (`business_user_accounts`
/// without an organization) are not modelled.
pub async fn business_member<O: OrgStore + Sync>(orgs: &O, business: &Business, user: UserId) -> Result<bool, SsoError> {
    if business.role_of(user) != BusinessRole::Unaffiliated {
        return Ok(true);
    }
    for id in &business.organizations {
        if let Some(o) = org_or_storage(orgs, *id).await? {
            if o.member_role(user).is_some() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// `SamlEnforcementPolicy#enforced?` for an organization and a user.
pub async fn saml_enforced<S: SsoStore, O: OrgStore + Sync, F: AccountFacts>(
    store: &S,
    orgs: &O,
    facts: &F,
    org: &Organization,
    user: UserId,
) -> Result<bool, SsoError> {
    match session_owner(store, facts, org).await? {
        ProviderTarget::Business(b) => {
            // Business::SamlEnforcementPolicy#calculate_enforced_with_oidc
            let has_provider = store.provider(ProviderTarget::Business(b)).await?.is_some();
            if !has_provider && !facts.business(b).await?.oidc {
                return Ok(false);
            }
            let business = orgs.get_business(b).await?;
            if !business_member(orgs, &business, user).await? {
                return Ok(false);
            }
            if org.is_outside_collaborator(user) {
                return Ok(false);
            }
            // `saml_sso_enforced?` is `saml_sso_enabled?` for enterprises.
            Ok(true)
        }
        ProviderTarget::Org(id) => {
            if !org_saml_enabled(store, facts, id).await? {
                return Ok(false);
            }
            if org.member_role(user).is_none() || org.is_outside_collaborator(user) {
                return Ok(false);
            }
            let provider = store.provider(ProviderTarget::Org(id)).await?;
            if provider.as_ref().is_some_and(|p| p.enforced) {
                return Ok(true);
            }
            Ok(!store.identities(ProviderTarget::Org(id), IdentityQuery::User(user)).await?.is_empty())
        }
    }
}

/// Where the authorize URL sends the user (`authorize_path`,
/// authorization.rb:1964-1976).
pub fn authorize_url(web_base: &str, owner: ProviderTarget, owner_name: &str, token: &str) -> String {
    let path = match owner {
        ProviderTarget::Org(_) => format!("/orgs/{owner_name}/sso"),
        ProviderTarget::Business(_) => format!("/enterprises/{owner_name}/sso"),
    };
    format!("{web_base}{path}?authorization_request={}", form_escape(token))
}

/// `URI.encode_www_form_component`.
fn form_escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Inputs to [`check_credential`] that are not ports.
pub struct CredentialCheck<'a> {
    pub org: &'a Organization,
    pub user: UserId,
    pub caller: &'a SsoCaller,
    /// The resource the request touches (an organization resource is `None`).
    pub resource: ResourceVisibility,
    /// Base of web URLs, such as `https://gitvault.com`.
    pub web_base: &'a str,
    /// Login of the SSO owner organization or slug of the enterprise.
    pub owner_name: &'a str,
    /// Unix seconds.
    pub now: i64,
}

/// `organization_credential_authorized?` (authorization.rb:1808-1874).
pub async fn check_credential<S, O, F, A>(
    store: &S,
    orgs: &O,
    facts: &F,
    requests: &A,
    c: &CredentialCheck<'_>,
) -> Result<SsoDecision, SsoError>
where
    S: SsoStore,
    O: OrgStore + Sync,
    F: AccountFacts,
    A: AuthorizationRequests,
{
    if matches!(c.caller, SsoCaller::Exempt) {
        return Ok(SsoDecision::Allow);
    }
    if !saml_enforced(store, orgs, facts, c.org, c.user).await? {
        return Ok(SsoDecision::Allow);
    }
    let internal = c.resource == ResourceVisibility::Internal;
    let target = if internal { "an organization within this enterprise" } else { "this organization" };
    match c.caller {
        SsoCaller::Exempt => Ok(SsoDecision::Allow),
        SsoCaller::Token(cred) => {
            if !cred.saml_enforceable {
                return Ok(SsoDecision::Allow);
            }
            let scope = match c.org.business {
                Some(b) if business_wide(c.resource, true) => orgs.get_business(b).await?.organizations.into_iter().collect(),
                _ => vec![c.org.id],
            };
            let auths = store.authorizations_for_credential(&cred.reference).await?;
            let kind = if cred.personal_access_token { "Personal Access" } else { "OAuth" };
            match pick(&auths, &cred.reference, &scope) {
                Some(a) if a.is_active() => Ok(SsoDecision::Allow),
                Some(_) => Ok(SsoDecision::Forbidden {
                    header: "required".into(),
                    message: format!(
                        "{ENFORCED_MESSAGE} Your token's access was revoked. Please generate a new {kind} token and grant it access to {target}."
                    ),
                }),
                None => {
                    let owner = session_owner(store, facts, c.org).await?;
                    let token = requests.generate(c.org.id, owner, &cred.reference, c.user);
                    Ok(SsoDecision::Forbidden {
                        header: format!("required; url={}", authorize_url(c.web_base, owner, c.owner_name, &token)),
                        message: format!("{ENFORCED_MESSAGE} You must grant your {kind} token access to {target}."),
                    })
                }
            }
        }
        SsoCaller::WebSession(session) => {
            if has_active_session(store, facts, c.org, c.user, *session, c.now).await? {
                Ok(SsoDecision::Allow)
            } else {
                Ok(SsoDecision::NotFound)
            }
        }
        SsoCaller::Other => Ok(SsoDecision::Forbidden {
            header: "required".into(),
            message: format!(
                "{ENFORCED_MESSAGE} Use a Personal Access Token (PAT) or OAuth Token that has been granted access to {target}."
            ),
        }),
    }
}

/// The browser session has an active SSO session for the user's identity at
/// the SSO owner (the conditional access `:saml` policy for web sessions).
pub async fn has_active_session<S: SsoStore, F: AccountFacts>(
    store: &S,
    facts: &F,
    org: &Organization,
    user: UserId,
    session: UserSessionId,
    now: i64,
) -> Result<bool, SsoError> {
    let owner = session_owner(store, facts, org).await?;
    for identity in store.identities(owner, IdentityQuery::User(user)).await? {
        if store.sessions(identity.id).await?.iter().any(|s| s.user_session_id == session && s.is_active(now)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `cap_filter.unauthorized_resource_ids(orgs, only: :saml)`: the
/// organizations whose resources a list must leave out for this caller.
pub async fn unauthorized_org_ids<S, O, F>(
    store: &S,
    orgs: &O,
    facts: &F,
    user: UserId,
    org_ids: &[OrgId],
    caller: &SsoCaller,
    now: i64,
) -> Result<Vec<OrgId>, SsoError>
where
    S: SsoStore,
    O: OrgStore + Sync,
    F: AccountFacts,
{
    struct NoRequests;
    impl AuthorizationRequests for NoRequests {
        fn generate(&self, _: OrgId, _: ProviderTarget, _: &CredentialRef, _: UserId) -> String {
            String::new()
        }
    }
    let mut out = Vec::new();
    for id in org_ids {
        let Some(org) = org_or_storage(orgs, *id).await? else { continue };
        let check = CredentialCheck {
            org: &org,
            user,
            caller,
            resource: ResourceVisibility::None,
            web_base: "",
            owner_name: "",
            now,
        };
        if check_credential(store, orgs, facts, &NoRequests, &check).await? != SsoDecision::Allow {
            out.push(*id);
        }
    }
    Ok(out)
}

/// `partial-results; organizations=1,2` (authorization.rb:409-414).
pub fn partial_results_header(org_ids: &[OrgId]) -> String {
    let ids: Vec<String> = org_ids.iter().map(|o| o.0.to_string()).collect();
    format!("partial-results; organizations={}", ids.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers() {
        assert_eq!(partial_results_header(&[OrgId(3), OrgId(7)]), "partial-results; organizations=3,7");
        assert_eq!(
            authorize_url("https://gitvault.com", ProviderTarget::Org(OrgId(1)), "acme", "a b/c"),
            "https://gitvault.com/orgs/acme/sso?authorization_request=a+b%2Fc"
        );
    }
}
