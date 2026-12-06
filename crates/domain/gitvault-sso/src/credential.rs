//! Credential authorizations: a token or SSH key that its owner authorized
//! for an SSO organization (legacy
//! `packages/external_identities/app/models/organization/credential_authorization.rb`,
//! table `organization_credential_authorizations`).

use crate::ids::{CredentialAuthorizationId, Guid, OrgId, UserId};

/// `credential_type` (credential_authorization.rb:122-123).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CredentialType {
    /// A stored token (personal access token, OAuth or app user token).
    OauthAccess,
    PublicKey,
    /// A stateless token, identified by its JWT id.
    Jti,
}

impl CredentialType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OauthAccess => "OauthAccess",
            Self::PublicKey => "PublicKey",
            Self::Jti => "JTI",
        }
    }
}

/// Which credential (`credential_type` + `credential_id`, or `jti`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CredentialRef {
    OauthAccess(u64),
    PublicKey(u64),
    Jti(String),
}

impl CredentialRef {
    pub fn credential_type(&self) -> CredentialType {
        match self {
            Self::OauthAccess(_) => CredentialType::OauthAccess,
            Self::PublicKey(_) => CredentialType::PublicKey,
            Self::Jti(_) => CredentialType::Jti,
        }
    }

    /// `credential_id`; a JTI row has none.
    pub fn credential_id(&self) -> Option<u64> {
        match self {
            Self::OauthAccess(id) | Self::PublicKey(id) => Some(*id),
            Self::Jti(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialAuthorization {
    pub id: CredentialAuthorizationId,
    pub org: OrgId,
    pub credential: CredentialRef,
    /// The credential owner.
    pub actor: UserId,
    /// Denormalized: an app (OAuth or GitVault App) token, not a PAT
    /// (`set_is_application_value`).
    pub is_application: bool,
    /// Persisted only for JTI rows; stored tokens read it live.
    pub token_last_eight: Option<String>,
    pub fingerprint_sha256: Option<String>,
    /// JTI rows: `expires_at_timestamp`.
    pub expires_at: Option<i64>,
    /// Unix seconds.
    pub created_at: i64,
    pub updated_at: i64,
    pub revoked_at: Option<i64>,
    pub revoked_by: Option<UserId>,
}

impl CredentialAuthorization {
    /// `revoked?`: `revoked_by_id` is set.
    pub fn is_revoked(&self) -> bool {
        self.revoked_by.is_some()
    }

    /// `active?`.
    pub fn is_active(&self) -> bool {
        !self.is_revoked()
    }

    pub fn using_jti(&self) -> bool {
        matches!(self.credential, CredentialRef::Jti(_))
    }
}

/// What other domains know about the authorized credential, for the API
/// view (`credential_authorizations_hash`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CredentialFacts {
    /// `credential.last_access_time`; stored tokens and keys only.
    pub accessed_at: Option<i64>,
    pub token_last_eight: Option<String>,
    pub scopes: Option<Vec<String>>,
    /// The token's note (`description`).
    pub note: Option<String>,
    pub expires_at: Option<i64>,
    /// `application_type`: `"Integration"` or `"OauthApplication"`.
    pub application_type: Option<String>,
    pub personal_access_token: bool,
    pub application_name: Option<String>,
    pub application_client_id: Option<String>,
    /// SSH key title.
    pub key_title: Option<String>,
}

/// `human_credential_type` (credential_authorization.rb:1081-1107).
/// `all_oauth_tokens` is the `org_credential_authorizations_api_all_oauth_tokens`
/// flag for the org or its enterprise.
pub fn human_credential_type(auth: &CredentialAuthorization, facts: &CredentialFacts, all_oauth_tokens: bool) -> &'static str {
    match auth.credential {
        CredentialRef::PublicKey(_) => "SSH key",
        CredentialRef::Jti(_) => {
            if all_oauth_tokens {
                "GitVault app token"
            } else {
                "personal access token"
            }
        }
        CredentialRef::OauthAccess(_) => {
            if !all_oauth_tokens {
                return "personal access token";
            }
            match facts.application_type.as_deref() {
                Some("Integration") => "GitVault app token",
                Some("OauthApplication") if !facts.personal_access_token => "OAuth app token",
                _ => "personal access token",
            }
        }
    }
}

/// `fingerprint` (credential_authorization.rb:1109-1118).
pub fn ssh_fingerprint(fingerprint_sha256: &str, multi_tenant: bool) -> String {
    if multi_tenant {
        format!("SHA256:{}", fingerprint_sha256.split('_').next().unwrap_or(""))
    } else {
        format!("SHA256:{fingerprint_sha256}")
    }
}

/// What a grant needs checked (credential_authorization.rb:116-133,
/// 1183-1215). Messages are full messages, in validation order.
#[derive(Clone, Debug, Default)]
pub struct GrantCheck {
    pub actor_is_member: bool,
    /// The credential belongs to the actor (not checked for app tokens).
    pub credential_owned_by_actor: bool,
    pub application_token: bool,
    /// A non-JTI row with the same credential, org and actor exists.
    pub duplicate: bool,
    /// For SSH keys: a revoked authorization with this fingerprint exists in the org.
    pub key_previously_revoked: bool,
}

pub fn validate_grant(credential: &CredentialRef, c: &GrantCheck) -> Vec<String> {
    let mut errors = Vec::new();
    if !matches!(credential, CredentialRef::Jti(_)) && c.duplicate {
        errors.push("Credential has already been taken".into());
    }
    if let CredentialRef::Jti(jti) = credential {
        if !is_uuid(jti) {
            errors.push("Jti must be a valid UUID".into());
        }
    }
    if !(c.application_token && !matches!(credential, CredentialRef::Jti(_))) && !c.actor_is_member {
        errors.push("Actor must be a member of organization".into());
    }
    if !c.application_token && !c.credential_owned_by_actor {
        errors.push("Credential must be owned by actor".into());
    }
    if matches!(credential, CredentialRef::PublicKey(_)) && c.key_previously_revoked {
        errors.push("Credential has been revoked".into());
    }
    errors
}

/// The JTI format check (`/\A[0-9a-f]{8}-...-[0-9a-f]{12}\z/i`).
fn is_uuid(s: &str) -> bool {
    Guid::is_canonical(&s.to_ascii_lowercase())
}

/// The resource a credential is used against, for choosing which
/// authorizations count (`by_resource`, credential_authorization.rb:609-652).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceVisibility {
    /// No repository (an org-level resource).
    None,
    Public,
    Internal,
    Private,
}

/// `scope_lookup_to_business_v2?` with `is_resource_internal_or_public?`:
/// an authorization for any organization of the enterprise counts for
/// internal resources, public ones in an enterprise, and enterprise-level
/// lookups without a repository. Private resources need the owning org's
/// (the `sso_same_business_cred_authz_private_repos` flag is not ported).
pub fn business_wide(resource: ResourceVisibility, in_business: bool) -> bool {
    match resource {
        ResourceVisibility::Internal => true,
        ResourceVisibility::None | ResourceVisibility::Public => in_business,
        ResourceVisibility::Private => false,
    }
}

/// The authorization that decides (`by_resource(...).first`): matching the
/// credential, in `orgs`, active ones first, then by id.
pub fn pick<'a>(
    auths: impl IntoIterator<Item = &'a CredentialAuthorization>,
    credential: &CredentialRef,
    orgs: &[OrgId],
) -> Option<&'a CredentialAuthorization> {
    let mut matching: Vec<&CredentialAuthorization> =
        auths.into_iter().filter(|a| a.credential == *credential && orgs.contains(&a.org)).collect();
    matching.sort_by_key(|a| (a.is_revoked(), a.id));
    matching.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth(id: u64, org: u64, revoked: bool) -> CredentialAuthorization {
        CredentialAuthorization {
            id: CredentialAuthorizationId(id),
            org: OrgId(org),
            credential: CredentialRef::OauthAccess(9),
            actor: UserId(1),
            is_application: false,
            token_last_eight: None,
            fingerprint_sha256: None,
            expires_at: None,
            created_at: 0,
            updated_at: 0,
            revoked_at: revoked.then_some(1),
            revoked_by: revoked.then_some(UserId(2)),
        }
    }

    #[test]
    fn active_first() {
        let a = [auth(1, 1, true), auth(2, 2, false)];
        assert_eq!(pick(&a, &CredentialRef::OauthAccess(9), &[OrgId(1), OrgId(2)]).unwrap().id.0, 2);
        assert_eq!(pick(&a, &CredentialRef::OauthAccess(9), &[OrgId(1)]).unwrap().id.0, 1);
        assert!(pick(&a, &CredentialRef::OauthAccess(8), &[OrgId(1)]).is_none());
    }

    #[test]
    fn human_types() {
        let a = auth(1, 1, false);
        let mut f = CredentialFacts { application_type: Some("OauthApplication".into()), ..Default::default() };
        assert_eq!(human_credential_type(&a, &f, false), "personal access token");
        assert_eq!(human_credential_type(&a, &f, true), "OAuth app token");
        f.personal_access_token = true;
        assert_eq!(human_credential_type(&a, &f, true), "personal access token");
    }

    #[test]
    fn grant_validation() {
        let c = GrantCheck { actor_is_member: false, credential_owned_by_actor: false, ..Default::default() };
        assert_eq!(
            validate_grant(&CredentialRef::OauthAccess(1), &c),
            ["Actor must be a member of organization", "Credential must be owned by actor"]
        );
        assert_eq!(validate_grant(&CredentialRef::Jti("x".into()), &GrantCheck { actor_is_member: true, credential_owned_by_actor: true, ..Default::default() }), ["Jti must be a valid UUID"]);
        assert!(business_wide(ResourceVisibility::Internal, false));
        assert!(!business_wide(ResourceVisibility::Private, true));
    }
}
