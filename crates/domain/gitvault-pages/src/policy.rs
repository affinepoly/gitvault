//! The rules the Pages endpoints apply before changing a site
//! (`app/api/repository_pages.rb`), as pure functions over repository facts.

use crate::settings::{PagesFlags, PagesSettings};
use crate::site::Page;
use crate::url::UrlFacts;

/// What the Pages rules need to know about a repository and its owner. The
/// composition root fills it from the repository, billing and organization
/// domains (the [`crate::ports::PagesRepoFacts`] port).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoPagesFacts {
    pub owner_id: u64,
    pub owner_is_org: bool,
    pub owner_spammy: bool,
    /// `repository.public?`
    pub public: bool,
    pub default_branch: String,
    /// `repository.is_user_pages_repo?`
    pub primary: bool,
    /// `repository.is_enterprise_managed?`
    pub enterprise_managed: bool,
    /// `repository.plan_supports_pages?`
    pub plan_supports_pages: bool,
    /// `repository.plan_supports_private_pages?`
    pub plan_supports_private_pages: bool,
    /// `repository.org_members_can_create_pages?(visibility: :public)`
    pub org_members_can_create_public_pages: bool,
    /// `repository.org_members_can_create_pages?(visibility: :private)`
    pub org_members_can_create_private_pages: bool,
    /// `repository.can_have_public_pages?`
    pub can_have_public_pages: bool,
    /// `repository.can_have_private_pages?`
    pub can_have_private_pages: bool,
    pub url: UrlFacts,
    pub flags: PagesFlags,
}

impl RepoPagesFacts {
    /// `org_members_can_create_pages?` with no visibility: either kind.
    pub fn org_members_can_create_pages(&self) -> bool {
        self.org_members_can_create_public_pages || self.org_members_can_create_private_pages
    }
}

/// The failures of the Pages endpoints. Each carries the legacy message;
/// [`PagesError::status`] is the legacy HTTP status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PagesError {
    /// 409 "Repository is archived." (`find_repo!`, `repository_pages.rb:172`)
    Archived,
    /// 409 "GitVault Pages is already enabled."
    AlreadyEnabled,
    /// 422 "Your current plan does not support GitVault Pages for this repository."
    PlanDoesNotSupportPages,
    /// 422 "GitVault organization administrators disabled Pages creation."
    OrgDisabledCreation,
    /// 422 "Public visibility is not supported for enterprise managed repository pages."
    PublicNotSupportedForEmu,
    /// 422 "Organization repositories can only have public pages and public
    /// visibility of pages is disabled by organization policy."
    OrgPublicDisabledForUserPages,
    /// 422 "The <branch> branch must exist before GitVault Pages can be built."
    BranchMissing(String),
    /// 400 "Invalid source/path value"
    InvalidSourcePath,
    /// 400 "Invalid source value"
    InvalidSource,
    /// 422 "Deactivating GitVault pages for this repository is not allowed."
    DeactivationNotAllowed,
    /// 422 "Current plan does not support private GitVault Pages"
    PlanDoesNotSupportPrivatePages,
    /// 422 "Page is disabled because current plan does not support private GitVault Pages"
    DisabledByPlan,
    /// 422 "Private visibility is not supported for organization pages."
    PrivateNotSupportedForUserPages,
    /// 422 "Private visibility is not supported for public repositories."
    PrivateNotSupportedForPublicRepo,
    /// 400 "Custom domains are not available for GitVault Pages"
    CustomDomainsUnavailable,
    /// 400 "Invalid cname", with `errors: [message]`.
    InvalidCname(String),
    /// 404 with no message (feature flag off).
    NotFound,
    /// 404 "Custom domains are not available for GitVault Pages" (HTTPS toggle).
    HttpsUnavailable,
    /// 404 "The certificate does not exist yet"
    CertificateMissing,
    /// 404 "The certificate has not finished being issued"
    CertificateNotIssued,
    /// 404 "Unavailable for your site because a certificate has not yet been issued for your domain"
    CertificatePending,
    /// 404 "Toggling https is disabled"
    HttpsNotToggleable,
    /// 422 "Unable to commit CNAME because the Pages branch is protected."
    CnameBranchProtected,
    /// 422 "Only repository admins can change the visibility of GitVault Pages"
    VisibilityAdminOnly,
    /// 400 "Private pages is not enabled for this repository. All Pages will be public."
    PrivatePagesNotEnabled,
    /// 403 "The repository does not have a GitVault Pages site. See <help>/v3/repos/pages/"
    NoPagesSite(String),
    /// 422 "There isn't a cname for this page."
    NoCname,
}

impl PagesError {
    pub fn status(&self) -> u16 {
        use PagesError::*;
        match self {
            Archived | AlreadyEnabled => 409,
            InvalidSourcePath | InvalidSource | CustomDomainsUnavailable | InvalidCname(_) | PrivatePagesNotEnabled => {
                400
            }
            NotFound | HttpsUnavailable | CertificateMissing | CertificateNotIssued | CertificatePending
            | HttpsNotToggleable => 404,
            NoPagesSite(_) => 403,
            _ => 422,
        }
    }

    /// The message, or `None` for the default of the status.
    pub fn message(&self) -> Option<String> {
        use PagesError::*;
        Some(match self {
            Archived => "Repository is archived.".into(),
            AlreadyEnabled => "GitVault Pages is already enabled.".into(),
            PlanDoesNotSupportPages => "Your current plan does not support GitVault Pages for this repository.".into(),
            OrgDisabledCreation => "GitVault organization administrators disabled Pages creation.".into(),
            PublicNotSupportedForEmu => "Public visibility is not supported for enterprise managed repository pages.".into(),
            OrgPublicDisabledForUserPages => "Organization repositories can only have public pages and public visibility of pages is disabled by organization policy.".into(),
            BranchMissing(b) => format!("The {b} branch must exist before GitVault Pages can be built."),
            InvalidSourcePath => "Invalid source/path value".into(),
            InvalidSource => "Invalid source value".into(),
            DeactivationNotAllowed => "Deactivating GitVault pages for this repository is not allowed.".into(),
            PlanDoesNotSupportPrivatePages => "Current plan does not support private GitVault Pages".into(),
            DisabledByPlan => "Page is disabled because current plan does not support private GitVault Pages".into(),
            PrivateNotSupportedForUserPages => "Private visibility is not supported for organization pages.".into(),
            PrivateNotSupportedForPublicRepo => "Private visibility is not supported for public repositories.".into(),
            CustomDomainsUnavailable | HttpsUnavailable => "Custom domains are not available for GitVault Pages".into(),
            InvalidCname(_) => "Invalid cname".into(),
            NotFound => return None,
            CertificateMissing => "The certificate does not exist yet".into(),
            CertificateNotIssued => "The certificate has not finished being issued".into(),
            CertificatePending => "Unavailable for your site because a certificate has not yet been issued for your domain".into(),
            HttpsNotToggleable => "Toggling https is disabled".into(),
            CnameBranchProtected => "Unable to commit CNAME because the Pages branch is protected.".into(),
            VisibilityAdminOnly => "Only repository admins can change the visibility of GitVault Pages".into(),
            PrivatePagesNotEnabled => "Private pages is not enabled for this repository. All Pages will be public.".into(),
            NoPagesSite(help) => format!("The repository does not have a GitVault Pages site. See {help}/v3/repos/pages/"),
            NoCname => "There isn't a cname for this page.".into(),
        })
    }
}

/// The checks of `repos/create-pages-site` before the body is read
/// (`repository_pages.rb:202-232`).
pub fn check_create(s: &PagesSettings, f: &RepoPagesFacts, existing: Option<&Page>) -> Result<(), PagesError> {
    if existing.is_some() {
        return Err(PagesError::AlreadyEnabled);
    }
    if !f.public && !f.plan_supports_pages {
        return Err(PagesError::PlanDoesNotSupportPages);
    }
    if !f.org_members_can_create_pages() {
        return Err(PagesError::OrgDisabledCreation);
    }
    if f.enterprise_managed && f.public {
        return Err(PagesError::PublicNotSupportedForEmu);
    }
    if s.private_pages_enabled
        && f.flags.private_pages_org_toggle
        && f.primary
        && !f.org_members_can_create_public_pages
    {
        return Err(PagesError::OrgPublicDisabledForUserPages);
    }
    if f.flags.private_pages_org_toggle && f.public && !f.org_members_can_create_public_pages {
        return Err(PagesError::OrgDisabledCreation);
    }
    Ok(())
}

/// `repos/delete-pages-site` (`repository_pages.rb:280`).
pub fn check_delete(f: &RepoPagesFacts, has_gh_pages_branch: bool) -> Result<(), PagesError> {
    if f.primary || has_gh_pages_branch {
        return Err(PagesError::DeactivationNotAllowed);
    }
    Ok(())
}

/// The keys of `attr(data, :cname, :build_type, :source, :public, :https_enforced)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateKeys {
    pub cname: bool,
    pub build_type: bool,
    pub source: bool,
    /// `Some(v)` when `public` was sent.
    pub public: Option<bool>,
    pub https_enforced: bool,
}

impl UpdateKeys {
    fn any_but_public(&self) -> bool {
        self.cname || self.build_type || self.source || self.https_enforced
    }
}

/// The visibility checks of `repos/update-information-about-pages-site`
/// (`repository_pages.rb:315-342`).
pub fn check_update_visibility(
    s: &PagesSettings,
    f: &RepoPagesFacts,
    page: &Page,
    keys: &UpdateKeys,
) -> Result<(), PagesError> {
    if s.private_pages_enabled && keys.public == Some(false) && !f.plan_supports_private_pages {
        return Err(PagesError::PlanDoesNotSupportPrivatePages);
    }
    if page.disabled_by_plan(f.flags.soft_deletion) && keys.any_but_public() {
        return Err(PagesError::DisabledByPlan);
    }
    if s.private_pages_enabled && keys.public == Some(false) && f.primary {
        return Err(PagesError::PrivateNotSupportedForUserPages);
    }
    if s.private_pages_enabled && keys.public == Some(false) && f.public {
        return Err(PagesError::PrivateNotSupportedForPublicRepo);
    }
    if keys.public == Some(true) && !f.can_have_public_pages {
        return Err(PagesError::PublicNotSupportedForEmu);
    }
    Ok(())
}

/// The organization visibility policy check (`repository_pages.rb:357`).
pub fn check_org_visibility(f: &RepoPagesFacts, public: Option<bool>) -> Result<(), PagesError> {
    if let (true, Some(p)) = (f.flags.private_pages_org_toggle, public) {
        let ok = if p { f.org_members_can_create_public_pages } else { f.org_members_can_create_private_pages };
        if !ok {
            return Err(PagesError::OrgDisabledCreation);
        }
    }
    Ok(())
}

/// What the HTTPS toggle checks read (`repository_pages.rb:364-370`).
pub struct HttpsToggleFacts {
    pub certificate_present: bool,
    pub certificate_usable: bool,
    pub certificate_is_new: bool,
    pub https_available: bool,
    pub eligible_for_certificate: bool,
    pub toggleable: bool,
}

pub fn check_https_toggle(s: &PagesSettings, f: &RepoPagesFacts, h: &HttpsToggleFacts) -> Result<(), PagesError> {
    if !f.flags.health_check {
        return Err(PagesError::NotFound);
    }
    if !s.custom_domain_https {
        return Err(PagesError::HttpsUnavailable);
    }
    if !h.certificate_present {
        return Err(PagesError::CertificateMissing);
    }
    if !h.https_available && !h.certificate_usable && !h.certificate_is_new {
        return Err(PagesError::CertificateNotIssued);
    }
    if !h.https_available && h.eligible_for_certificate {
        return Err(PagesError::CertificatePending);
    }
    if !h.toggleable {
        return Err(PagesError::HttpsNotToggleable);
    }
    Ok(())
}

/// The visibility switch at the end of the update (`repository_pages.rb:391-405`).
/// `Ok(Some(v))` sets `public` to `v`.
pub fn visibility_change(
    s: &PagesSettings,
    f: &RepoPagesFacts,
    page: &Page,
    public: Option<bool>,
    actor_is_admin: bool,
) -> Result<Option<bool>, PagesError> {
    let Some(p) = public else { return Ok(None) };
    if s.private_pages_enabled && page.public != p {
        if actor_is_admin {
            return Ok(Some(p));
        }
        return Err(PagesError::VisibilityAdminOnly);
    }
    if !f.can_have_private_pages {
        return Err(PagesError::PrivatePagesNotEnabled);
    }
    Ok(None)
}

/// `Page#set_visibility` (`page.rb:876`), the `before_create` default, with
/// the forked-visibility fix folded into `can_have_private_pages`.
pub fn initial_visibility(s: &PagesSettings, f: &RepoPagesFacts) -> bool {
    if s.multi_tenant_enterprise {
        return false;
    }
    if !s.private_pages_enabled {
        return true;
    }
    if f.can_have_private_pages {
        let only_public = f.org_members_can_create_public_pages && !f.org_members_can_create_private_pages;
        let only_private = !f.org_members_can_create_public_pages && f.org_members_can_create_private_pages;
        if f.primary || only_public {
            return true;
        }
        if only_private && !f.public {
            return false;
        }
        return f.public;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_core::ids::RepoId;

    pub(crate) fn facts() -> RepoPagesFacts {
        RepoPagesFacts {
            owner_id: 1,
            owner_is_org: false,
            owner_spammy: false,
            public: true,
            default_branch: "main".into(),
            primary: false,
            enterprise_managed: false,
            plan_supports_pages: true,
            plan_supports_private_pages: true,
            org_members_can_create_public_pages: true,
            org_members_can_create_private_pages: true,
            can_have_public_pages: true,
            can_have_private_pages: false,
            url: UrlFacts {
                owner_login: "octo".into(),
                repo_name: "site".into(),
                primary: false,
                owner_pages_host_name: "gitvault.io".into(),
                inherited_cname: None,
                repo_created_at: 0,
                owner_created_at: 0,
            },
            flags: PagesFlags::default(),
        }
    }

    #[test]
    fn create_rules() {
        let s = PagesSettings::default();
        let mut f = facts();
        assert!(check_create(&s, &f, None).is_ok());
        let p = Page::new(RepoId::new(1).unwrap());
        assert_eq!(check_create(&s, &f, Some(&p)), Err(PagesError::AlreadyEnabled));
        f.public = false;
        f.plan_supports_pages = false;
        assert_eq!(check_create(&s, &f, None), Err(PagesError::PlanDoesNotSupportPages));
        assert_eq!(
            PagesError::PlanDoesNotSupportPages.message().unwrap(),
            "Your current plan does not support GitVault Pages for this repository."
        );
    }

    #[test]
    fn update_visibility_rules() {
        let s = PagesSettings::default();
        let f = facts();
        let p = Page::new(RepoId::new(1).unwrap());
        let keys = UpdateKeys { public: Some(false), ..Default::default() };
        assert_eq!(check_update_visibility(&s, &f, &p, &keys), Err(PagesError::PrivateNotSupportedForPublicRepo));
        assert_eq!(visibility_change(&s, &f, &p, Some(true), true), Err(PagesError::PrivatePagesNotEnabled));
        assert_eq!(visibility_change(&s, &f, &p, Some(false), false), Err(PagesError::VisibilityAdminOnly));
        assert_eq!(visibility_change(&s, &f, &p, Some(false), true), Ok(Some(false)));
    }

    #[test]
    fn https_toggle_rules() {
        let s = PagesSettings::default();
        let mut f = facts();
        let mut h = HttpsToggleFacts {
            certificate_present: false,
            certificate_usable: false,
            certificate_is_new: false,
            https_available: false,
            eligible_for_certificate: false,
            toggleable: false,
        };
        assert_eq!(check_https_toggle(&s, &f, &h), Err(PagesError::NotFound));
        f.flags.health_check = true;
        assert_eq!(check_https_toggle(&s, &f, &h), Err(PagesError::CertificateMissing));
        h.certificate_present = true;
        assert_eq!(check_https_toggle(&s, &f, &h), Err(PagesError::CertificateNotIssued));
        h.certificate_is_new = true;
        h.eligible_for_certificate = true;
        assert_eq!(check_https_toggle(&s, &f, &h), Err(PagesError::CertificatePending));
        h.https_available = true;
        assert_eq!(check_https_toggle(&s, &f, &h), Err(PagesError::HttpsNotToggleable));
        h.toggleable = true;
        assert!(check_https_toggle(&s, &f, &h).is_ok());
    }
}
