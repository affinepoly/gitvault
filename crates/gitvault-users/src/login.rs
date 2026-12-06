//! Login rules: presence, length, format, reserved logins.
//!
//! Legacy validations run in this order and all errors are collected
//! (`packages/users/app/models/user.rb:250-262`): presence, length, format
//! (personal or EMU), reserved, uniqueness. Uniqueness needs the store and is
//! checked by `UserStore::create_user`; reserved staff/tombstone records come
//! from `UserStore::reserved_login`.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use crate::denylist::{DOTCOM_DENYLIST, ENTERPRISE_DENYLIST, GLOBAL_DENYLIST, VIEW_DIRECTORIES};
use crate::error::LoginError;
use crate::user::{AccountType, Timestamp};

/// user.rb:73.
pub const LOGIN_VALIDATION_MESSAGE: &str =
    "may only contain alphanumeric characters or single hyphens, and cannot begin or end with a hyphen";
/// user.rb:87.
pub const LOGIN_VALIDATION_MESSAGE_FOR_EMUS: &str = "prefix may only contain alphanumeric characters or a hyphen separating two portions of a username and the end of it, and it cannot begin with a hyphen, followed by a separator and a business shortcode.";
/// user.rb:74.
pub const LOGIN_MIN_LENGTH: usize = 1;
/// user.rb:75. Multi-tenant shortening (user.rb:374-381) is not ported.
pub const LOGIN_MAX_LENGTH: usize = 39;
/// user.rb:77.
pub const NOT_UNIQUE_LOGIN_MESSAGE: &str = "is not available";
/// `ReservedLogin::RESTRICTED_KEYWORDS` (`packages/community_and_safety/app/models/reserved_login.rb:8`).
pub const RESTRICTED_KEYWORDS: &[&str] = &["dependabot", "gitvault"];
/// `GitVault::AllowedLogins` (`config/initializers/allowlist.rb:11-14`). Empty in legacy.
pub const ALLOWED_LOGINS: &[&str] = &[];

/// Deployment switches that change login rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoginPolicy {
    /// `GitVault.enterprise?`: selects the denylist set (denylist.rb:524-525, 541).
    pub enterprise: bool,
    /// `GitVault.docker_api_routes_reserved?` (denylist.rb:554-556).
    pub docker_api_routes_reserved: bool,
    /// `GitVault.reserved_login_keywords_enabled?` (`lib/github/config.rb:764-772`):
    /// false in test, development, and enterprise.
    pub reserved_login_keywords_enabled: bool,
    /// `GitVault.tombstone_user_logins?` (`lib/github/config.rb:2729-2731`).
    pub tombstone_user_logins: bool,
}

impl LoginPolicy {
    /// Production dotcom defaults.
    pub const DOTCOM: Self = Self {
        enterprise: false,
        docker_api_routes_reserved: false,
        reserved_login_keywords_enabled: true,
        tombstone_user_logins: true,
    };
    /// Production enterprise server defaults.
    pub const ENTERPRISE: Self = Self {
        enterprise: true,
        docker_api_routes_reserved: false,
        reserved_login_keywords_enabled: false,
        tombstone_user_logins: false,
    };

    /// `GitVault::DeniedLogins.include?(login.downcase)` (reserved_login.rb:75-77).
    pub fn is_denied(&self, login: &str) -> bool {
        denied_logins(self.enterprise, self.docker_api_routes_reserved).contains(&login.to_lowercase())
    }
}

/// Builds `GitVault::DeniedLogins` (`config/initializers/denylist.rb:522-567`).
/// Multi-tenant (Proxima) adjustments (denylist.rb:526-528) are not ported.
fn build_denied(enterprise: bool, docker: bool) -> BTreeSet<String> {
    let mut set: BTreeSet<String> = GLOBAL_DENYLIST.iter().map(|s| s.to_string()).collect();
    if enterprise {
        set.extend(ENTERPRISE_DENYLIST.iter().map(|s| s.to_string()));
    } else {
        set.extend(DOTCOM_DENYLIST.iter().map(|s| s.to_string()));
        set.extend(VIEW_DIRECTORIES.iter().map(|s| s.to_string()));
    }
    if docker {
        set.insert("v2".into());
    }
    for allowed in ["integrations", "actions", "community"] {
        set.remove(allowed);
    }
    for code in (400..=431).chain(500..=511) {
        set.insert(code.to_string());
    }
    set
}

fn denied_logins(enterprise: bool, docker: bool) -> &'static BTreeSet<String> {
    static SETS: [OnceLock<BTreeSet<String>>; 4] = [OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let idx = (enterprise as usize) * 2 + docker as usize;
    SETS[idx].get_or_init(|| build_denied(enterprise, docker))
}

/// `ReservedLogin.kind` (reserved_login.rb:27-30).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReservedLoginKind {
    StaffReserved,
    Tombstoned,
}

/// A `reserved_logins` row. Logins are stored downcased (reserved_login.rb:22, 135-137).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReservedLogin {
    pub login: String,
    pub kind: ReservedLoginKind,
    pub expires_at: Option<Timestamp>,
}

impl ReservedLogin {
    /// `tombstone_expired?` (reserved_login.rb:124-126).
    pub fn tombstone_expired(&self, now: Timestamp) -> bool {
        self.kind == ReservedLoginKind::Tombstoned && self.expires_at.is_some_and(|e| e <= now)
    }
}

/// Why a login is reserved (reserved_login.rb:50-71).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReservedReason {
    Hardcoded,
    ReservedLoginKeyword,
    StaffReserved,
    Tombstoned,
}

/// Who is taking the login. Drives which format applies and whether the
/// keyword check is skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoginContext {
    pub account_type: AccountType,
    pub enterprise_managed: bool,
    /// The actor creating an organization is an employee (user.rb:2008).
    pub actor_is_employee: bool,
}

impl LoginContext {
    pub fn user() -> Self {
        Self { account_type: AccountType::User, enterprise_managed: false, actor_is_employee: false }
    }

    pub fn of(account_type: AccountType) -> Self {
        Self { account_type, ..Self::user() }
    }

    /// `skip_keyword_check:` in `login_reserved_with_reason?` (user.rb:2005-2010).
    fn skip_keyword_check(&self) -> bool {
        self.account_type.is_bot()
            || self.enterprise_managed
            || (self.account_type.is_organization() && self.actor_is_employee)
    }
}

/// `LOGIN_REGEX = /\A[a-zA-Z0-9]+(-[a-zA-Z0-9]+)*\z/` (user.rb:72).
pub fn matches_login_regex(login: &str) -> bool {
    !login.is_empty()
        && login.split('-').all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// `LOGIN_REGEX_FOR_EMUS` (user.rb:81-86):
/// `\A[a-zA-Z0-9]+(-[a-zA-Z0-9]+)*-?_[a-zA-Z0-9]+\z`, case-insensitive.
pub fn matches_emu_login_regex(login: &str) -> bool {
    let Some((prefix, suffix)) = login.split_once('_') else { return false };
    let prefix = prefix.strip_suffix('-').unwrap_or(prefix);
    matches_login_regex(prefix) && !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The bot slug: the login without its suffix, if the rest matches the slug
/// pattern (`packages/apps/app/models/bot.rb:25-31, 90-95`,
/// `programmatic_access_bot.rb:8-13, 43-45`).
pub fn bot_slug(login: &str, account_type: AccountType) -> Option<&str> {
    let slug = login.strip_suffix(account_type.bot_login_suffix()?)?;
    matches_login_regex(slug).then_some(slug)
}

/// `ReservedLogin.reserved_with_reason?` (reserved_login.rb:50-71). `record`
/// is the `reserved_logins` row for `login.downcase`, if any. The tombstone
/// grace period for a returning browser session (reserved_login.rb:66,
/// 104-108) is not ported: a live tombstone always reserves.
pub fn reserved_reason(
    login: &str,
    ctx: &LoginContext,
    policy: &LoginPolicy,
    record: Option<&ReservedLogin>,
    now: Timestamp,
) -> Option<ReservedReason> {
    // `User.to_display_login` is the identity outside multi-tenant (user.rb:1852-1853).
    if policy.is_denied(login) {
        return Some(ReservedReason::Hardcoded);
    }
    if !ctx.skip_keyword_check() && policy.reserved_login_keywords_enabled && contains_restricted_keyword(login) {
        return Some(ReservedReason::ReservedLoginKeyword);
    }
    // reserved_login.rb:61: non-Unicode-3 logins never match a row.
    if login.chars().any(|c| c as u32 > 0xFFFF) {
        return None;
    }
    let record = record?;
    match record.kind {
        ReservedLoginKind::StaffReserved => Some(ReservedReason::StaffReserved),
        ReservedLoginKind::Tombstoned if policy.tombstone_user_logins && !record.tombstone_expired(now) => {
            Some(ReservedReason::Tombstoned)
        }
        ReservedLoginKind::Tombstoned => None,
    }
}

/// `contains_restricted_keywords?` (reserved_login.rb:79-83). Substring match on
/// the downcased login.
pub fn contains_restricted_keyword(login: &str) -> bool {
    let lower = login.to_lowercase();
    if ALLOWED_LOGINS.contains(&lower.as_str()) {
        return false;
    }
    RESTRICTED_KEYWORDS.iter().any(|k| lower.contains(k))
}

/// Runs the login validations for a new or changed login, in legacy order,
/// and returns every failure (empty means valid). Uniqueness is not checked here.
pub fn validate_login(
    login: &str,
    ctx: &LoginContext,
    policy: &LoginPolicy,
    record: Option<&ReservedLogin>,
    now: Timestamp,
) -> Vec<LoginError> {
    let mut errors = Vec::new();
    // user.rb:252: presence (`blank?` treats whitespace-only as blank).
    let blank = login.trim().is_empty();
    if blank {
        errors.push(LoginError::Blank);
    }
    // user.rb:253-255, 360-366: length in characters.
    let len = login.chars().count();
    if len < LOGIN_MIN_LENGTH {
        errors.push(LoginError::TooShort);
    } else if len > LOGIN_MAX_LENGTH {
        errors.push(LoginError::TooLong { max: LOGIN_MAX_LENGTH });
    }
    // Format. Bots do not use the user format (`botable.rb:217-219`); they use
    // `validate_login` (`botable.rb:229-234`).
    if ctx.account_type.is_bot() {
        if bot_slug(login, ctx.account_type).is_none() {
            errors.push(LoginError::InvalidBotFormat);
        }
    } else if ctx.enterprise_managed {
        // user.rb:259, 881-885.
        if !matches_emu_login_regex(login) {
            errors.push(LoginError::InvalidEnterpriseManagedFormat);
        }
    } else if !matches_login_regex(login) {
        // user.rb:257, 870-876.
        errors.push(LoginError::InvalidFormat);
    }
    // user.rb:261, 2022-2034: skipped for blank logins.
    if !blank {
        match reserved_reason(login, ctx, policy, record, now) {
            Some(ReservedReason::ReservedLoginKeyword) => {
                errors.push(LoginError::ReservedKeyword { display_login: login.to_owned() })
            }
            Some(_) => errors.push(LoginError::Unavailable { display_login: login.to_owned() }),
            None => {}
        }
    }
    errors
}

/// `User.standardize_login` (user.rb:2378-2386): coerces an arbitrary external
/// login (Windows domain user, email) into the login character set. The result
/// may still be invalid.
pub fn standardize_login(login: &str, suffix: Option<&str>) -> String {
    // Ruby `String#split` drops trailing empty fields, so `"a\\"` gives `"a"`.
    let login = login.split('\\').rev().find(|s| !s.is_empty()).unwrap_or("");
    let login = login.split('@').next().unwrap_or("");
    let mut out: String =
        login.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
    if let Some(s) = suffix.filter(|s| !s.trim().is_empty()) {
        out.push('_');
        out.push_str(s);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Timestamp = Timestamp(1_000);

    fn check(login: &str) -> Vec<LoginError> {
        validate_login(login, &LoginContext::user(), &LoginPolicy::DOTCOM, None, NOW)
    }

    #[test]
    fn valid_logins() {
        for l in ["a", "octocat", "Octo-Cat", "a-b-c", "123", &"a".repeat(39)] {
            assert_eq!(check(l), vec![], "{l}");
        }
    }

    #[test]
    fn format_rules() {
        for l in ["-a", "a-", "a--b", "a_b", "a.b", "a b", "é"] {
            assert_eq!(check(l), vec![LoginError::InvalidFormat], "{l}");
        }
        assert_eq!(LoginError::InvalidFormat.full_message(), format!("Login {LOGIN_VALIDATION_MESSAGE}"));
    }

    #[test]
    fn length_rules() {
        assert_eq!(
            check(&"a".repeat(40)),
            vec![LoginError::TooLong { max: 39 }]
        );
        assert_eq!(LoginError::TooLong { max: 39 }.message(), "is too long (maximum is 39 characters)");
        assert_eq!(check(""), vec![LoginError::Blank, LoginError::TooShort, LoginError::InvalidFormat]);
        assert_eq!(LoginError::TooShort.message(), "is too short (minimum is 1 character)");
        assert_eq!(LoginError::Blank.message(), "can't be blank");
    }

    #[test]
    fn hardcoded_denylist() {
        assert_eq!(check("Admin"), vec![LoginError::Unavailable { display_login: "Admin".into() }]);
        assert_eq!(LoginError::Unavailable { display_login: "Admin".into() }.message(), "'Admin' is unavailable");
        // HTTP status codes.
        assert!(LoginPolicy::DOTCOM.is_denied("404"));
        assert!(LoginPolicy::DOTCOM.is_denied("511"));
        assert!(!LoginPolicy::DOTCOM.is_denied("432"));
        // Explicit removals.
        assert!(!LoginPolicy::DOTCOM.is_denied("actions"));
        assert!(!LoginPolicy::DOTCOM.is_denied("community"));
        assert!(!LoginPolicy::DOTCOM.is_denied("integrations"));
        // Environment-specific lists.
        assert!(LoginPolicy::ENTERPRISE.is_denied("saml"));
        assert!(!LoginPolicy::DOTCOM.is_denied("saml"));
        assert!(LoginPolicy::DOTCOM.is_denied("community-gitvault"));
        assert!(!LoginPolicy::ENTERPRISE.is_denied("community-gitvault"));
        // Docker.
        assert!(!LoginPolicy::DOTCOM.is_denied("v2"));
        assert!(LoginPolicy { docker_api_routes_reserved: true, ..LoginPolicy::DOTCOM }.is_denied("v2"));
    }

    #[test]
    fn mixed_case_denylist_entry_never_matches() {
        // Legacy quirk: `comm-gitVault` is stored with a capital letter but
        // compared against `login.downcase`, so it is never denied.
        assert!(!LoginPolicy::DOTCOM.is_denied("comm-gitVault"));
    }

    #[test]
    fn keywords() {
        assert_eq!(check("my-GitVault-fan"), vec![LoginError::ReservedKeyword { display_login: "my-GitVault-fan".into() }]);
        assert_eq!(
            LoginError::ReservedKeyword { display_login: "x".into() }.message(),
            "'x' contains a reserved keyword"
        );
        let bot = LoginContext::of(AccountType::Bot);
        assert_eq!(validate_login("dependabot[bot]", &bot, &LoginPolicy::DOTCOM, None, NOW), vec![]);
        let org_by_staff = LoginContext { actor_is_employee: true, ..LoginContext::of(AccountType::Organization) };
        assert_eq!(validate_login("gitvault-labs", &org_by_staff, &LoginPolicy::DOTCOM, None, NOW), vec![]);
        assert_eq!(validate_login("gitvault-labs", &LoginContext::user(), &LoginPolicy::ENTERPRISE, None, NOW), vec![]);
    }

    #[test]
    fn staff_reserved_and_tombstones() {
        let staff = ReservedLogin { login: "taken".into(), kind: ReservedLoginKind::StaffReserved, expires_at: None };
        let ctx = LoginContext::user();
        assert_eq!(
            validate_login("Taken", &ctx, &LoginPolicy::DOTCOM, Some(&staff), NOW),
            vec![LoginError::Unavailable { display_login: "Taken".into() }]
        );
        let live = ReservedLogin { login: "gone".into(), kind: ReservedLoginKind::Tombstoned, expires_at: Some(Timestamp(2_000)) };
        assert_eq!(reserved_reason("gone", &ctx, &LoginPolicy::DOTCOM, Some(&live), NOW), Some(ReservedReason::Tombstoned));
        assert_eq!(reserved_reason("gone", &ctx, &LoginPolicy::ENTERPRISE, Some(&live), NOW), None);
        let expired = ReservedLogin { expires_at: Some(NOW), ..live };
        assert_eq!(reserved_reason("gone", &ctx, &LoginPolicy::DOTCOM, Some(&expired), NOW), None);
    }

    #[test]
    fn bots() {
        let bot = LoginContext::of(AccountType::Bot);
        assert_eq!(bot_slug("my-app[bot]", AccountType::Bot), Some("my-app"));
        assert_eq!(bot_slug("my-app[api]", AccountType::Bot), None);
        assert_eq!(bot_slug("my-app[api]", AccountType::ProgrammaticAccessBot), Some("my-app"));
        assert_eq!(validate_login("my-app", &bot, &LoginPolicy::DOTCOM, None, NOW), vec![LoginError::InvalidBotFormat]);
        assert_eq!(LoginError::InvalidBotFormat.message(), "is not in the correct format");
        // Bots are still length-limited (inherited validates_length_of).
        let long = format!("{}[bot]", "a".repeat(35));
        assert_eq!(validate_login(&long, &bot, &LoginPolicy::DOTCOM, None, NOW), vec![LoginError::TooLong { max: 39 }]);
    }

    #[test]
    fn emu_format() {
        let emu = LoginContext { enterprise_managed: true, ..LoginContext::user() };
        for l in ["jane_acme", "jane-doe_ACME", "jane-_acme"] {
            assert_eq!(validate_login(l, &emu, &LoginPolicy::DOTCOM, None, NOW), vec![], "{l}");
        }
        for l in ["jane", "-jane_acme", "jane_", "jane_ac-me", "jane--_acme"] {
            assert_eq!(
                validate_login(l, &emu, &LoginPolicy::DOTCOM, None, NOW),
                vec![LoginError::InvalidEnterpriseManagedFormat],
                "{l}"
            );
        }
    }

    #[test]
    fn standardize() {
        assert_eq!(standardize_login("DOMAIN\\jane.doe", None), "jane-doe");
        assert_eq!(standardize_login("jane+x@example.com", None), "jane-x");
        assert_eq!(standardize_login("jane", Some("acme")), "jane_acme");
        assert_eq!(standardize_login("", None), "");
    }
}
