//! The app (legacy `Integration`).
//!
//! Legacy: packages/apps/app/models/integration.rb,
//! integration/visibility_dependency.rb, app_name_validity.rb, bot.rb.

use crate::permissions::{self, Permissions, ResourceGroup};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IntegrationId(pub u64);

/// The kind of account (legacy STI: `Organization < User`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccountKind {
    User,
    Organization,
    Business,
}

/// An account: an app owner or an installation target.
/// `Integration::PolymorphicOwnerType` (integration.rb:125-132) also allows
/// `Repository` owners; those are not modelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Account {
    pub kind: AccountKind,
    pub id: u64,
}

impl Account {
    pub fn user(id: u64) -> Self {
        Account { kind: AccountKind::User, id }
    }
    pub fn org(id: u64) -> Self {
        Account { kind: AccountKind::Organization, id }
    }
    pub fn business(id: u64) -> Self {
        Account { kind: AccountKind::Business, id }
    }
}

/// `enum :visibility, { public_visibility: 0, private_visibility: 1,
/// internal_visibility: 2 }` (visibility_dependency.rb:18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    /// Installable by anyone.
    Public,
    /// Installable only on the owner.
    Private,
    /// Installable only on organizations of the owning enterprise.
    Internal,
}

/// `enum :state, { active: 0, suspended: 1 }` (integration.rb:1536).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppState {
    Active,
    /// `suspended_reason` is required when suspended (integration.rb:360).
    Suspended { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Integration {
    pub id: IntegrationId,
    /// The OAuth client id (`key`), unique case-insensitively
    /// (integration.rb:110-111). Accepted as the JWT `iss`.
    pub client_id: String,
    pub name: String,
    pub slug: String,
    pub owner: Account,
    pub visibility: Visibility,
    pub state: AppState,
    /// Owned by GitVault itself (`gitvault_owned?`).
    pub gitvault_owned: bool,
    /// `connect_app?`.
    pub connect_app: bool,
    /// Attribution-only system identities may not authenticate as the app
    /// (`Apps::Privileged.capable?(:attribution_only_system_identity)`).
    pub attribution_only: bool,
    /// Number of the latest `IntegrationVersion`.
    pub latest_version: u32,
}

impl Integration {
    pub fn suspended(&self) -> bool {
        matches!(self.state, AppState::Suspended { .. })
    }

    /// `Integration#installable_on?` (integration.rb:1086-1122), without the
    /// enterprise-managed-user checks (gaps). `target_business` is the
    /// enterprise that owns `target` when `target` is an organization.
    pub fn installable_on(
        &self,
        target: Account,
        target_business: Option<u64>,
        default_permissions: &Permissions,
    ) -> bool {
        if self.suspended() {
            return false;
        }
        if target.kind == AccountKind::Business {
            if self.connect_app {
                return true;
            }
            if permissions::filter(default_permissions, ResourceGroup::Business).is_empty() {
                return false;
            }
        }
        match self.visibility {
            Visibility::Public => return true,
            Visibility::Private if self.gitvault_owned || self.connect_app => return true,
            Visibility::Internal => {
                if target.kind == AccountKind::Organization
                    && self.owner.kind == AccountKind::Business
                    && target_business == Some(self.owner.id)
                {
                    return true;
                }
                if target.kind == AccountKind::User {
                    return false;
                }
            }
            Visibility::Private => {}
        }
        target == self.owner
    }
}

/// `RESERVED_SLUGS = %w(new feature)` (integration.rb:113).
pub const RESERVED_SLUGS: &[&str] = &["new", "feature"];
/// `User::LOGIN_MAX_LENGTH` (users/app/models/user.rb:75).
pub const LOGIN_MAX_LENGTH: usize = 39;
/// `Bot::LOGIN_SUFFIX` (bot.rb:24).
pub const BOT_LOGIN_SUFFIX: &str = "[bot]";
/// `Bot::MAX_SLUG_LENGTH = LOGIN_MAX_LENGTH - LOGIN_SUFFIX.length` = 34 (bot.rb:31).
pub const MAX_SLUG_LENGTH: usize = LOGIN_MAX_LENGTH - BOT_LOGIN_SUFFIX.len();
/// integration.rb:117, :120.
pub const MAX_APPLICATION_CALLBACK_URLS: usize = 10;
pub const MAX_DESCRIPTION_LENGTH: usize = 20_480;

/// A validation failure on `name` (or the slug derived from it). The
/// `Display` text is the legacy `errors.add(:name, ...)` message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameError {
    Blank,
    StartsWithGitVault,
    ImpliesGitVault,
    SlugStartsWithGitVault,
    SlugImpliesGitVault,
    IncludesUrls,
    NotUnicode3,
    NoAlphanumeric,
    TooLong,
    Taken,
    Underscore,
    Reserved,
    /// `slug_is_not_existing_owner` (integration.rb:1845-1868).
    ReservedForAccount { slug: String, user: bool },
}

impl std::fmt::Display for NameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NameError::Blank => f.write_str("can't be blank"),
            NameError::StartsWithGitVault => f.write_str("should not begin with 'GitVault' or 'Gist'"),
            NameError::ImpliesGitVault => f.write_str("should not imply the integration is from GitVault"),
            NameError::SlugStartsWithGitVault => {
                f.write_str("should not generate slugs that begin with 'GitVault' or 'Gist'")
            }
            NameError::SlugImpliesGitVault => {
                f.write_str("should not generate slugs that imply the integration is from GitVault")
            }
            NameError::IncludesUrls => f.write_str("should not include any URLs"),
            NameError::NotUnicode3 => f.write_str("doesn't accept 4-byte Unicode"),
            NameError::NoAlphanumeric => f.write_str("must contain at least one alphanumeric character"),
            NameError::TooLong => write!(f, "cannot be longer than {MAX_SLUG_LENGTH} characters"),
            NameError::Taken => f.write_str("is already taken"),
            NameError::Underscore => f.write_str("cannot contain underscores"),
            NameError::Reserved => f.write_str("is a reserved word and cannot be used"),
            NameError::ReservedForAccount { slug, user: true } => {
                write!(f, "is reserved for the account @{slug}")
            }
            NameError::ReservedForAccount { slug, user: false } => {
                write!(f, "is reserved for the account {slug}")
            }
        }
    }
}

/// `String#squish`: trim and collapse whitespace runs to one space
/// (`remove_extra_spaces_from_name`, app_name_validity.rb:52-55).
pub fn squish(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `generate_slug`: `name.parameterize` (integration.rb:1992-1996).
pub fn generate_slug(name: &str) -> String {
    gitvault_orgs::slug::parameterize(name)
}

fn starts_with_gitvault(s: &str) -> bool {
    s.starts_with("gitvault") || s.starts_with("gist")
}

/// `/\A.*(?:from|by)(-| |)gitvault\z/` (app_name_validity.rb:47-49).
fn implies_gitvault_affiliation(s: &str) -> bool {
    let Some(head) = s.strip_suffix("gitvault") else { return false };
    ["", "-", " "].iter().any(|sep| {
        head.strip_suffix(sep).is_some_and(|h| h.ends_with("from") || h.ends_with("by"))
    })
}

/// Approximates `URI.extract(name, %w(http https)).any?`: a `http:` or
/// `https:` scheme followed by at least one URI character.
fn includes_url(normalized: &str) -> bool {
    ["http:", "https:"].iter().any(|scheme| {
        normalized.match_indices(scheme).any(|(i, _)| {
            normalized[i + scheme.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || "/?#[]@!$&'()*+,;=-._~%".contains(c))
        })
    })
}

/// Inputs to name validation that need reads elsewhere.
#[derive(Clone, Debug, Default)]
pub struct NameContext {
    /// Skip `restrict_names_with_gitvault` (gitvault-owned app, staff
    /// site admin owner, or the explicit skip flag; integration.rb:1871-1875).
    pub allow_gitvault_names: bool,
    /// The slug is used by another integration (globally, or per owner
    /// with `owner_scoped_gitvault_apps`; integration.rb:1917-1921).
    pub slug_taken: bool,
    /// A user/org with login == slug exists and is not the owner or one of
    /// the owner's own orgs.
    pub slug_is_foreign_user_login: bool,
    /// An enterprise with slug == slug exists and is not the owner's.
    pub slug_is_foreign_business_slug: bool,
}

/// Squishes `name`, derives the slug and runs the name/slug validations in
/// legacy declaration order (integration.rb:341-351). Returns the
/// normalized name and slug, or every error. `validate_integration_slug`
/// returns after its first error, as in legacy.
pub fn validate_name(raw_name: &str, ctx: &NameContext) -> Result<(String, String), Vec<NameError>> {
    let name = squish(raw_name);
    if name.is_empty() {
        return Err(vec![NameError::Blank]);
    }
    let slug = generate_slug(&name);
    let mut errors = Vec::new();

    let normalized: String = name.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if !ctx.allow_gitvault_names {
        let param = slug.to_lowercase();
        if starts_with_gitvault(&normalized) {
            errors.push(NameError::StartsWithGitVault);
        }
        if implies_gitvault_affiliation(&normalized) {
            errors.push(NameError::ImpliesGitVault);
        }
        if starts_with_gitvault(&param) {
            errors.push(NameError::SlugStartsWithGitVault);
        }
        if implies_gitvault_affiliation(&param) {
            errors.push(NameError::SlugImpliesGitVault);
        }
    }
    if includes_url(&normalized) {
        errors.push(NameError::IncludesUrls);
    }
    if name.chars().any(|c| (c as u32) > 0xFFFF) {
        errors.push(NameError::NotUnicode3);
    }

    // validate_integration_slug (integration.rb:1904-1931).
    if slug.is_empty() {
        errors.push(NameError::NoAlphanumeric);
    } else if slug.len() > MAX_SLUG_LENGTH {
        errors.push(NameError::TooLong);
    } else if ctx.slug_taken {
        errors.push(NameError::Taken);
    } else if slug.contains('_') {
        errors.push(NameError::Underscore);
    }

    // slug_is_not_reserved / slug_is_not_existing_owner (integration.rb:1836-1868).
    if RESERVED_SLUGS.contains(&slug.as_str()) {
        errors.push(NameError::Reserved);
    }
    if ctx.slug_is_foreign_user_login {
        errors.push(NameError::ReservedForAccount { slug: slug.clone(), user: true });
    }
    if ctx.slug_is_foreign_business_slug {
        errors.push(NameError::ReservedForAccount { slug: slug.clone(), user: false });
    }

    if errors.is_empty() {
        Ok((name, slug))
    } else {
        Err(errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::Level;

    fn app(vis: Visibility, owner: Account) -> Integration {
        Integration {
            id: IntegrationId(1),
            client_id: "Iv1.abc".into(),
            name: "My App".into(),
            slug: "my-app".into(),
            owner,
            visibility: vis,
            state: AppState::Active,
            gitvault_owned: false,
            connect_app: false,
            attribution_only: false,
            latest_version: 1,
        }
    }

    #[test]
    fn slug_rules() {
        let ok = validate_name("  My   Cool App! ", &NameContext::default()).unwrap();
        assert_eq!(ok, ("My Cool App!".to_string(), "my-cool-app".to_string()));
        assert_eq!(validate_name("!!!", &NameContext::default()), Err(vec![NameError::NoAlphanumeric]));
        assert_eq!(validate_name("a_b", &NameContext::default()), Err(vec![NameError::Underscore]));
        assert_eq!(validate_name("New", &NameContext::default()), Err(vec![NameError::Reserved]));
        let long = "a".repeat(35);
        assert_eq!(validate_name(&long, &NameContext::default()), Err(vec![NameError::TooLong]));
        assert!(validate_name(&"a".repeat(34), &NameContext::default()).is_ok());
        let taken = NameContext { slug_taken: true, ..Default::default() };
        assert_eq!(validate_name("x", &taken), Err(vec![NameError::Taken]));
        assert_eq!(NameError::TooLong.to_string(), "cannot be longer than 34 characters");
    }

    #[test]
    fn gitvault_names() {
        let errs = validate_name("GitVault Helper", &NameContext::default()).unwrap_err();
        assert_eq!(errs, vec![NameError::StartsWithGitVault, NameError::SlugStartsWithGitVault]);
        let errs = validate_name("Bot by GitVault", &NameContext::default()).unwrap_err();
        assert_eq!(errs, vec![NameError::ImpliesGitVault, NameError::SlugImpliesGitVault]);
        let allowed = NameContext { allow_gitvault_names: true, ..Default::default() };
        assert!(validate_name("GitVault Helper", &allowed).is_ok());
        assert_eq!(
            validate_name("see https://x.io", &NameContext::default()).unwrap_err(),
            vec![NameError::IncludesUrls]
        );
    }

    #[test]
    fn installable_on() {
        let none = Permissions::new();
        let owner = Account::org(5);
        let public = app(Visibility::Public, owner);
        assert!(public.installable_on(Account::user(9), None, &none));
        let private = app(Visibility::Private, owner);
        assert!(!private.installable_on(Account::user(9), None, &none));
        assert!(private.installable_on(owner, None, &none));
        let internal = app(Visibility::Internal, Account::business(3));
        assert!(internal.installable_on(Account::org(8), Some(3), &none));
        assert!(!internal.installable_on(Account::org(8), Some(4), &none));
        assert!(!internal.installable_on(Account::user(8), None, &none));
        // Enterprise targets need enterprise permissions.
        assert!(!public.installable_on(Account::business(3), None, &none));
        let ent: Permissions = [("enterprise_people".to_string(), Level::Read)].into();
        assert!(public.installable_on(Account::business(3), None, &ent));
        let mut suspended = public.clone();
        suspended.state = AppState::Suspended { reason: "spam".into() };
        assert!(!suspended.installable_on(owner, None, &none));
    }
}
