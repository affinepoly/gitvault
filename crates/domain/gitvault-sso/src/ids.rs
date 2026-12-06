//! Identifiers. Organization, business and user ids are `gitvault-orgs`'.

pub use gitvault_orgs::{BusinessId, OrgId, UserId};

macro_rules! id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u64);
    };
}

id!(
    /// A SAML provider row (`organization_saml_providers.id` or
    /// `business_saml_providers.id`; the two tables have separate sequences,
    /// so the id is only unique together with [`ProviderTarget`]).
    ProviderId
);
id!(
    /// `external_identities.id`.
    IdentityId
);
id!(
    /// `external_groups.id`.
    GroupId
);
id!(
    /// `organization_credential_authorizations.id`.
    CredentialAuthorizationId
);
id!(
    /// `external_identity_sessions.id`.
    SessionId
);
id!(
    /// `user_sessions.id`, owned by the authentication domain.
    UserSessionId
);

/// Who a SAML provider belongs to (`Organization::SamlProvider` with
/// `organization_id`, or `Business::SamlProvider` with `business_id`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProviderTarget {
    Org(OrgId),
    Business(BusinessId),
}

impl ProviderTarget {
    /// The legacy `provider_type` column value.
    pub fn provider_type(self) -> &'static str {
        match self {
            ProviderTarget::Org(_) => "Organization::SamlProvider",
            ProviderTarget::Business(_) => "Business::SamlProvider",
        }
    }

    /// "organization" or "enterprise", as legacy messages name the owner.
    pub fn owner_noun(self) -> &'static str {
        match self {
            ProviderTarget::Org(_) => "organization",
            ProviderTarget::Business(_) => "enterprise",
        }
    }
}

/// A 36-character GUID (`SimpleUUID::UUID.new.to_guid`), the SCIM `id` of an
/// identity or group.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Guid(pub String);

impl Guid {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `Organization::CredentialAuthorization.jti?`: a lowercase canonical
    /// UUID string.
    pub fn is_canonical(s: &str) -> bool {
        let b = s.as_bytes();
        b.len() == 36
            && b.iter().enumerate().all(|(i, &c)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    c == b'-'
                } else {
                    c.is_ascii_digit() || (b'a'..=b'f').contains(&c)
                }
            })
    }
}

impl std::fmt::Display for Guid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
