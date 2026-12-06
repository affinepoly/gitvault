//! Package visibility.
//!
//! A repository-backed (v1) package has no visibility of its own: it is the
//! repository's, reduced to public or private
//! (`Registry::Package#visibility` = `repository.public_or_private_visibility`,
//! registry/package.rb:648-650). A granular (v2) package stores `public`,
//! `private` or `internal` (`PackageRegistry::Package#visibility`,
//! package_registry/package.rb:146-160).

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Visibility {
    Public,
    Private,
    Internal,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Public => "public",
            Visibility::Private => "private",
            Visibility::Internal => "internal",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "public" => Some(Visibility::Public),
            "private" => Some(Visibility::Private),
            "internal" => Some(Visibility::Internal),
            _ => None,
        }
    }

    /// The visibility of a v1 package from its repository's.
    pub fn of_repository(public: bool) -> Self {
        if public {
            Visibility::Public
        } else {
            Visibility::Private
        }
    }
}

impl fmt::Display for Visibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `string_visibility_param!(key: :visibility, halt_on_invalid: true)`
/// (packages.rb:1505-1523): the value is downcased and matched as a
/// substring, in the order public, private, internal. Absent is no filter;
/// anything else (the empty string included) is the 422
/// "The visibility parameter is invalid.".
pub fn parse_filter(param: Option<&str>) -> Result<Option<Visibility>, InvalidVisibility> {
    let Some(v) = param else { return Ok(None) };
    let v = v.to_lowercase();
    if v.contains("public") {
        Ok(Some(Visibility::Public))
    } else if v.contains("private") {
        Ok(Some(Visibility::Private))
    } else if v.contains("internal") {
        Ok(Some(Visibility::Internal))
    } else {
        Err(InvalidVisibility)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidVisibility;

impl InvalidVisibility {
    pub const MESSAGE: &'static str = "The visibility parameter is invalid.";
}

/// Owner settings that govern visibility (`Configurable::MembersCanPublishPackages`,
/// `lib/configurable/members_can_publish_packages.rb`) and access
/// inheritance (`Configurable::PackagesCanInheritAccessFromRepo`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnerPackageSettings {
    pub is_organization: bool,
    /// `members_can_publish_public_packages?` (config key enabled).
    pub members_can_publish_public: bool,
    /// `members_can_publish_internal_packages?`.
    pub members_can_publish_internal: bool,
    /// `enterprise_managed_user_enabled?` (org) / `is_enterprise_managed?` (user).
    pub enterprise_managed: bool,
    /// The `packages_org_public_visibility` flag and not an enterprise
    /// server install (owner_api_handler.rb:42-44).
    pub org_public_creation_enabled: bool,
    /// The `inherit_packages_access_from_repo_enabled` config value; `None`
    /// when never set.
    pub inherit_access_setting: Option<bool>,
}

impl OwnerPackageSettings {
    /// A personal account with defaults.
    pub fn user() -> Self {
        Self {
            is_organization: false,
            members_can_publish_public: false,
            members_can_publish_internal: false,
            enterprise_managed: false,
            org_public_creation_enabled: false,
            inherit_access_setting: None,
        }
    }

    /// An organization with defaults.
    pub fn organization() -> Self {
        Self { is_organization: true, ..Self::user() }
    }

    /// `PackageRegistry::Package#members_can_publish_public_packages?`
    /// (package_registry/package.rb:222-226).
    pub fn can_publish_public(&self) -> bool {
        if self.enterprise_managed {
            return false;
        }
        !self.is_organization || self.members_can_publish_public
    }

    /// `members_can_publish_internal_packages?` (package_registry/package.rb:228-230).
    pub fn can_publish_internal(&self) -> bool {
        self.is_organization && self.members_can_publish_internal
    }

    /// `packages_can_inherit_access_from_repo?`
    /// (packages_can_inherit_access_from_repo.rb:39-43): true unless set.
    pub fn inherits_access_from_repository(&self) -> bool {
        self.inherit_access_setting.unwrap_or(true)
    }

    /// The visibility a newly published v2 package gets
    /// (`get_owner_info`, owner_api_handler.rb:37-50).
    pub fn creation_visibility(&self) -> Visibility {
        if !self.is_organization {
            return Visibility::Private;
        }
        if self.members_can_publish_public && self.org_public_creation_enabled {
            Visibility::Public
        } else if self.members_can_publish_internal {
            Visibility::Internal
        } else {
            Visibility::Private
        }
    }
}

/// A rejected visibility change, with the legacy flash messages
/// (`RegistryTwo::PackageSettingsController#change_visibility`,
/// package_settings_controller.rb:393-434).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisibilityChangeError {
    ConfirmationMismatch,
    Missing,
    InternalDisabled,
    PublicDisabled,
    /// Not a known visibility value (legacy forwards it to the registry,
    /// which rejects it).
    Unknown,
    /// The registry denied the actor.
    PermissionDenied,
}

impl VisibilityChangeError {
    pub fn message(self) -> &'static str {
        match self {
            Self::ConfirmationMismatch => "You must type the name of the package to confirm.",
            Self::Missing => "A visibility setting must be provided.",
            Self::InternalDisabled => {
                "Cannot set package visibility to internal. Setting is disabled by organization administrators."
            }
            Self::PublicDisabled => "Cannot set package visibility to public.",
            Self::Unknown => "The package could not be updated. Please try again later.",
            Self::PermissionDenied => {
                "You do not have permission to change the visibility of this package. Please ensure you have correct permissions on the package and are a member of the organization."
            }
        }
    }
}

/// Checks a visibility change request. `verify` must equal the package name
/// case-insensitively (`casecmp?`).
pub fn check_change(
    package_name: &str,
    verify: &str,
    requested: Option<&str>,
    owner: &OwnerPackageSettings,
) -> Result<Visibility, VisibilityChangeError> {
    if !package_name.eq_ignore_ascii_case(verify) {
        return Err(VisibilityChangeError::ConfirmationMismatch);
    }
    let requested = requested.filter(|s| !s.trim().is_empty()).ok_or(VisibilityChangeError::Missing)?;
    let v = Visibility::parse(requested).ok_or(VisibilityChangeError::Unknown)?;
    match v {
        Visibility::Internal if !owner.can_publish_internal() => Err(VisibilityChangeError::InternalDisabled),
        Visibility::Public if !owner.can_publish_public() => Err(VisibilityChangeError::PublicDisabled),
        _ => Ok(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_matches_substrings_in_order() {
        assert_eq!(parse_filter(None), Ok(None));
        assert_eq!(parse_filter(Some("PUBLIC")), Ok(Some(Visibility::Public)));
        assert_eq!(parse_filter(Some("nonpublicprivate")), Ok(Some(Visibility::Public)));
        assert_eq!(parse_filter(Some("internal")), Ok(Some(Visibility::Internal)));
        assert_eq!(parse_filter(Some("")), Err(InvalidVisibility));
        assert_eq!(parse_filter(Some("secret")), Err(InvalidVisibility));
    }

    #[test]
    fn creation_defaults() {
        assert_eq!(OwnerPackageSettings::user().creation_visibility(), Visibility::Private);
        let mut org = OwnerPackageSettings::organization();
        assert_eq!(org.creation_visibility(), Visibility::Private);
        org.members_can_publish_internal = true;
        assert_eq!(org.creation_visibility(), Visibility::Internal);
        org.members_can_publish_public = true;
        assert_eq!(org.creation_visibility(), Visibility::Internal);
        org.org_public_creation_enabled = true;
        assert_eq!(org.creation_visibility(), Visibility::Public);
    }

    #[test]
    fn change_rules() {
        let user = OwnerPackageSettings::user();
        assert_eq!(check_change("Pkg", "pkg", Some("public"), &user), Ok(Visibility::Public));
        assert_eq!(check_change("Pkg", "x", Some("public"), &user), Err(VisibilityChangeError::ConfirmationMismatch));
        assert_eq!(check_change("p", "p", Some(""), &user), Err(VisibilityChangeError::Missing));
        assert_eq!(check_change("p", "p", Some("internal"), &user), Err(VisibilityChangeError::InternalDisabled));
        let emu = OwnerPackageSettings { enterprise_managed: true, ..user };
        assert_eq!(check_change("p", "p", Some("public"), &emu), Err(VisibilityChangeError::PublicDisabled));
        let org = OwnerPackageSettings::organization();
        assert_eq!(check_change("p", "p", Some("public"), &org), Err(VisibilityChangeError::PublicDisabled));
        assert_eq!(check_change("p", "p", Some("private"), &org), Ok(Visibility::Private));
    }

    #[test]
    fn inherit_defaults_to_true() {
        assert!(OwnerPackageSettings::user().inherits_access_from_repository());
        let off = OwnerPackageSettings { inherit_access_setting: Some(false), ..OwnerPackageSettings::user() };
        assert!(!off.inherits_access_from_repository());
    }
}
