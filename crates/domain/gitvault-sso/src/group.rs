//! SCIM-provisioned enterprise groups (legacy
//! `packages/external_identities/app/models/external_group.rb`, tables
//! `external_groups` and `external_identity_group_memberships`).

use crate::ids::{GroupId, Guid, IdentityId, ProviderTarget};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalGroup {
    pub id: GroupId,
    pub guid: Guid,
    pub provider: ProviderTarget,
    pub external_id: String,
    pub display_name: String,
    /// Member identities, in membership creation order.
    pub members: Vec<IdentityId>,
    /// Unix seconds.
    pub created_at: i64,
    pub updated_at: i64,
    /// Soft deletion (`mark_group_deleted`).
    pub deleted_at: Option<i64>,
}

impl ExternalGroup {
    pub fn new(provider: ProviderTarget) -> Self {
        Self {
            id: GroupId(0),
            guid: Guid(String::new()),
            provider,
            external_id: String::new(),
            display_name: String::new(),
            members: Vec::new(),
            created_at: 0,
            updated_at: 0,
            deleted_at: None,
        }
    }
}

/// `ExternalGroup` validations (external_group.rb:22-29, 177-183), as full
/// messages in legacy order.
pub fn validate(g: &ExternalGroup) -> Vec<String> {
    let mut errors = Vec::new();
    if g.external_id.trim().is_empty() {
        errors.push("External can't be blank".into());
    }
    if g.display_name.trim().is_empty() {
        errors.push("Display name can't be blank".into());
    }
    if g.display_name.chars().count() > 128 {
        errors.push("Display name (SCIM: displayName) is too long (maximum is 128 characters).".into());
    }
    if g.external_id.chars().count() > 128 {
        errors.push("External id (SCIM: externalId) is too long (maximum is 128 characters).".into());
    }
    if g.display_name.chars().any(|c| c as u32 >= 0x10000) {
        errors.push("Display name contains invalid 4-byte characters".into());
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::BusinessId;

    #[test]
    fn messages() {
        let mut g = ExternalGroup::new(ProviderTarget::Business(BusinessId(1)));
        assert_eq!(validate(&g), ["External can't be blank", "Display name can't be blank"]);
        g.external_id = "x".repeat(129);
        g.display_name = "\u{1F600}".into();
        assert_eq!(
            validate(&g),
            [
                "External id (SCIM: externalId) is too long (maximum is 128 characters).",
                "Display name contains invalid 4-byte characters"
            ]
        );
    }
}
