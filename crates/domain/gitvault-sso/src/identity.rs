//! Linked external identities (legacy
//! `packages/external_identities/app/models/external_identity.rb`, table
//! `external_identities`, attributes in `external_identity_attributes`).

use crate::ids::{Guid, IdentityId, ProviderTarget, UserId};
use crate::user_data::UserData;

#[derive(Clone, Debug, PartialEq)]
pub struct ExternalIdentity {
    pub id: IdentityId,
    /// Set on create (`set_guid`); the SCIM `id`.
    pub guid: Guid,
    pub provider: ProviderTarget,
    /// The linked GitVault user; `None` until the person signs in with SSO.
    pub user: Option<UserId>,
    pub external_id: Option<String>,
    /// Set from SCIM `userName`; non-null marks a SCIM-provisioned identity
    /// (`provisioned_by(:scim)`, external_identity.rb:272-278).
    pub user_name: Option<String>,
    /// Set from the SAML NameID; non-null marks a SAML-provisioned identity.
    pub name_id: Option<String>,
    /// Attributes with scheme `scim`.
    pub scim: UserData,
    /// Attributes with scheme `saml`.
    pub saml: UserData,
    /// Unix seconds.
    pub created_at: i64,
    pub updated_at: i64,
    pub disabled_at: Option<i64>,
    pub deleted_at: Option<i64>,
}

impl ExternalIdentity {
    /// A new, unsaved identity under a provider (`ExternalIdentity.new(provider:)`).
    pub fn new(provider: ProviderTarget) -> Self {
        Self {
            id: IdentityId(0),
            guid: Guid(String::new()),
            provider,
            user: None,
            external_id: None,
            user_name: None,
            name_id: None,
            scim: UserData::default(),
            saml: UserData::default(),
            created_at: 0,
            updated_at: 0,
            disabled_at: None,
            deleted_at: None,
        }
    }

    pub fn is_scim_provisioned(&self) -> bool {
        self.user_name.is_some()
    }

    /// The generated `active` column: neither disabled nor deleted.
    pub fn is_active(&self) -> bool {
        self.disabled_at.is_none() && self.deleted_at.is_none()
    }

    /// `ScimMapper.set_user_data` (scim_mapper.rb:101-119): stores the SCIM
    /// attributes; fills `external_id` when given; `user_name` from
    /// `userName`, or the primary email when there is no user name yet.
    pub fn set_scim_user_data(&mut self, data: UserData) {
        if let Some(x) = data.external_id().filter(|x| !x.trim().is_empty()) {
            self.external_id = Some(x.to_owned());
        }
        if let Some(u) = data.user_name().filter(|u| !u.trim().is_empty()) {
            self.user_name = Some(u.to_owned());
        }
        if self.user_name.is_none() {
            if let Some(p) = data.primary_email().filter(|p| !p.trim().is_empty()) {
                self.user_name = Some(p.to_owned());
            }
        }
        self.scim = data;
    }

    /// `before_save :truncate_*` (external_identity.rb:64-67): column limits
    /// 255 (`user_name`, `name_id`) and 128 (`external_id`).
    pub fn truncate_columns(&mut self) {
        fn cut(v: &mut Option<String>, max: usize) {
            if let Some(s) = v {
                if s.chars().count() > max {
                    *s = s.chars().take(max).collect();
                }
            }
        }
        cut(&mut self.user_name, 255);
        cut(&mut self.name_id, 255);
        cut(&mut self.external_id, 128);
    }
}

/// `validate_scim_user_name_is_unique` (external_identity.rb:924-947).
/// `taken_by` is the login of the user linked to the other identity;
/// legacy interpolates the user object, which renders as empty when absent.
pub fn user_name_taken_message(user_name: &str, taken_by: Option<&str>) -> String {
    format!("External login '{user_name}' is already linked to @{}'s account.", taken_by.unwrap_or(""))
}

/// `validate_external_id_is_unique` (external_identity.rb:949-961).
pub fn external_id_taken_message(external_id: &str) -> String {
    format!("External ID '{external_id}' is already linked to a GitVault user account.")
}

/// `duplicate_saml_identity_error_message` (external_identity.rb:897-922).
pub fn duplicate_saml_identity_message(
    provider: ProviderTarget,
    help_url: &str,
    login: Option<&str>,
    previous_name_id: Option<&str>,
    name_id: &str,
    taken: bool,
) -> String {
    let mut m = format!("Your GitVault user account @{} is currently ", login.unwrap_or(""));
    match previous_name_id {
        Some(was) => m += &format!("linked to the '{was}' SAML identity. "),
        None => m += "unlinked. ",
    }
    m += &format!("However, you are attempting to authenticate with your Identity Provider using the '{name_id}' SAML identity ");
    let owner = provider.owner_noun();
    if taken {
        m += &format!("which is already linked to a different GitVault user account in the {owner}. Please reach out to one of your GitVault {owner} owners for assistance.");
    } else {
        m += &format!("which is currently unlinked in the {owner}. Please reach out to one of your GitVault {owner} owners for assistance.");
    }
    let doc = match provider {
        ProviderTarget::Business(_) => format!("{help_url}/admin/managing-iam/understanding-iam-for-enterprises/troubleshooting-identity-and-access-management-for-your-enterprise#conflicting-saml-identity-errors"),
        ProviderTarget::Org(_) => format!("{help_url}/organizations/managing-saml-single-sign-on-for-your-organization/troubleshooting-identity-and-access-management-for-your-organization#conflicting-saml-identity-error"),
    };
    m += &format!(" For troubleshooting, please use the following link: {doc}");
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::OrgId;
    use crate::json::Json;

    #[test]
    fn set_user_data_fills_columns() {
        let mut i = ExternalIdentity::new(ProviderTarget::Org(OrgId(1)));
        let d = UserData::load_scim_user(
            &Json::parse(r#"{"externalId":"e1","emails":[{"value":"p@x.io","primary":true}]}"#).unwrap(),
        )
        .unwrap();
        i.set_scim_user_data(d);
        assert_eq!(i.external_id.as_deref(), Some("e1"));
        assert_eq!(i.user_name.as_deref(), Some("p@x.io"));
        assert!(i.is_scim_provisioned());
    }

    #[test]
    fn messages() {
        assert_eq!(user_name_taken_message("m", Some("mona")), "External login 'm' is already linked to @mona's account.");
        assert_eq!(user_name_taken_message("m", None), "External login 'm' is already linked to @'s account.");
        assert!(duplicate_saml_identity_message(ProviderTarget::Org(OrgId(1)), "https://docs", Some("a"), None, "n", true)
            .starts_with("Your GitVault user account @a is currently unlinked. However"));
    }
}
