//! Users as git authors: the identity written into commits made on a user's
//! behalf, and the user a commit email belongs to.
//!
//! Legacy: `User#git_author_name` / `#git_author_email` / `#outbound_email`
//! (`packages/users/app/models/user.rb:1202-1210, 2560-2600`), `StealthEmail`
//! (`packages/users/app/models/stealth_email.rb`), `GitVault.stealth_email_host_name`
//! (`lib/github/config.rb:1630-1634`) and `User.find_by_email` /
//! `find_by_emails` (`packages/users/app/models/user/author_emails_dependency.rb:16-225`).

use crate::email::UserEmail;

/// `Bot::LOGIN_SUFFIX`.
const BOT_SUFFIX: &str = "[bot]";

/// `GitVault.stealth_email_host_name`: `users.noreply.` and the host of the
/// web base URL, without scheme, path or port.
pub fn stealth_email_host(web_base: &str) -> String {
    let host = web_base.split_once("://").map_or(web_base, |(_, rest)| rest);
    let host = host.split('/').next().unwrap_or(host);
    let host = host.rsplit_once(':').filter(|(_, p)| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())).map_or(host, |(h, _)| h);
    format!("users.noreply.{host}")
}

/// `StealthEmail#email`: `{id}+{login}@{host}`.
pub fn stealth_email(user_id: u64, login: &str, host: &str) -> String {
    format!("{user_id}+{login}@{host}")
}

/// Who a noreply address names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StealthRef {
    /// `STEALTH_EMAIL_REGEX`: `{id}+{login}@{host}`; the id decides.
    Id(u64),
    /// `OLD_STEALTH_EMAIL_REGEX`: `{login}@{host}`.
    Login(String),
}

/// Matches `STEALTH_EMAIL_REGEX` (`/\A(\d+)\+[a-zA-Z0-9\-_]+(\[bot\])?@host\z/`)
/// and `OLD_STEALTH_EMAIL_REGEX` (`/\A([a-zA-Z0-9\-]+(\[bot\])?)@host\z/`).
/// `find_by_emails` downcases addresses first, so the host compares
/// case-insensitively.
pub fn parse_stealth_email(email: &str, host: &str) -> Option<StealthRef> {
    let (local, domain) = email.rsplit_once('@')?;
    if !domain.eq_ignore_ascii_case(host) {
        return None;
    }
    let login_chars = |s: &str, underscore: bool| {
        !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || (underscore && c == '_'))
    };
    if let Some((id, login)) = local.split_once('+') {
        let login = login.strip_suffix(BOT_SUFFIX).unwrap_or(login);
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) && login_chars(login, true) {
            return id.parse().ok().map(StealthRef::Id);
        }
        return None;
    }
    let bare = local.strip_suffix(BOT_SUFFIX).unwrap_or(local);
    login_chars(bare, false).then(|| StealthRef::Login(local.to_owned()))
}

/// `strip_illegal_git_chars` (user.rb:2614-2616): `None` unless the value has
/// a word character; angle brackets, LF and CR removed.
pub fn strip_illegal_git_chars(s: &str) -> Option<String> {
    s.chars().any(|c| c.is_alphanumeric() || c == '_').then(|| s.chars().filter(|c| !matches!(c, '<' | '>' | '\n' | '\r')).collect())
}

/// `git_author_name` (user.rb:2560-2563): the profile name, else the login.
pub fn git_author_name(profile_name: Option<&str>, login: &str) -> String {
    profile_name.and_then(strip_illegal_git_chars).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| login.to_owned())
}

/// `git_author_email` (user.rb:2590-2593) over `outbound_email` (:1202-1210):
/// the primary email, unless it is private (`use_stealth_email?`), in which
/// case the stealth email; with neither, `anonymous_user_email`, the
/// generated `{id}+{login}@{host}`. Enterprise managed users (the profile
/// email) are not modelled.
pub fn git_author_email(user_id: u64, login: &str, emails: &[UserEmail], host: &str) -> String {
    let primary = emails.iter().find(|e| e.is_primary());
    let outbound = match primary {
        Some(p) if !p.public => emails.iter().find(|e| e.is_stealth()).map(|e| e.email.clone()),
        Some(p) => Some(p.email.clone()),
        None => None,
    };
    outbound
        .as_deref()
        .and_then(strip_illegal_git_chars)
        .filter(|e| !e.trim().is_empty())
        .unwrap_or_else(|| {
            emails.iter().find(|e| e.is_stealth()).map_or_else(|| stealth_email(user_id, login, host), |e| e.email.clone())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::email::{EmailId, EmailRole};
    use crate::user::UserId;

    const HOST: &str = "users.noreply.gitvault.test";

    fn email(id: u64, addr: &str, role: Option<EmailRole>, public: bool) -> UserEmail {
        let mut e = UserEmail::new(EmailId(id), UserId(7), addr);
        if let Some(r) = role {
            e.roles.insert(r);
        }
        e.public = public;
        e
    }

    #[test]
    fn host_from_web_base() {
        assert_eq!(stealth_email_host("https://gitvault.test"), HOST);
        assert_eq!(stealth_email_host("http://localhost:8080/x"), "users.noreply.localhost");
        assert_eq!(stealth_email_host("gitvault.test"), HOST);
    }

    #[test]
    fn stealth_forms() {
        assert_eq!(parse_stealth_email("7+octo@users.noreply.gitvault.test", HOST), Some(StealthRef::Id(7)));
        assert_eq!(parse_stealth_email("7+octo_cat[bot]@USERS.noreply.gitvault.test", HOST), Some(StealthRef::Id(7)));
        assert_eq!(parse_stealth_email("octo@users.noreply.gitvault.test", HOST), Some(StealthRef::Login("octo".into())));
        assert_eq!(parse_stealth_email("dep[bot]@users.noreply.gitvault.test", HOST), Some(StealthRef::Login("dep[bot]".into())));
        // The old form has no underscores; the new one needs digits.
        assert_eq!(parse_stealth_email("oc_to@users.noreply.gitvault.test", HOST), None);
        assert_eq!(parse_stealth_email("x+octo@users.noreply.gitvault.test", HOST), None);
        assert_eq!(parse_stealth_email("7+@users.noreply.gitvault.test", HOST), None);
        assert_eq!(parse_stealth_email("7+octo@example.com", HOST), None);
        assert_eq!(parse_stealth_email("octo", HOST), None);
    }

    #[test]
    fn author_name() {
        assert_eq!(git_author_name(Some("Mona <Lisa>"), "mona"), "Mona Lisa");
        assert_eq!(git_author_name(Some("  "), "mona"), "mona");
        assert_eq!(git_author_name(Some("<>"), "mona"), "mona");
        assert_eq!(git_author_name(None, "mona"), "mona");
    }

    #[test]
    fn author_email_follows_privacy() {
        // No emails: the generated noreply address.
        assert_eq!(git_author_email(7, "octo", &[], HOST), "7+octo@users.noreply.gitvault.test");
        // A public primary email is used as is.
        let public = [email(1, "octo@example.com", Some(EmailRole::Primary), true), email(2, "other@example.com", None, true)];
        assert_eq!(git_author_email(7, "octo", &public, HOST), "octo@example.com");
        // A private primary: the stealth email, stored or generated.
        let private = [email(1, "octo@example.com", Some(EmailRole::Primary), false)];
        assert_eq!(git_author_email(7, "octo", &private, HOST), "7+octo@users.noreply.gitvault.test");
        let stored = [
            email(1, "octo@example.com", Some(EmailRole::Primary), false),
            email(3, "7+old@users.noreply.gitvault.test", Some(EmailRole::Stealth), false),
        ];
        assert_eq!(git_author_email(7, "octo", &stored, HOST), "7+old@users.noreply.gitvault.test");
        // Non-primary emails alone are never used.
        let secondary = [email(2, "other@example.com", None, true)];
        assert_eq!(git_author_email(7, "octo", &secondary, HOST), "7+octo@users.noreply.gitvault.test");
    }
}
