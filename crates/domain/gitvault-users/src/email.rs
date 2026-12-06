//! `UserEmail`: address rules, normalization, roles, and the primary/verified rules.

use std::collections::BTreeSet;

use crate::error::{EmailError, EmailRuleError};
use crate::user::{Timestamp, UserId};

/// `user_emails.id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EmailId(pub u64);

/// `UserEmail::States` (`packages/users/app/models/user_email.rb:45`). New
/// emails default to `Unverified` (user_email.rb:560-563).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EmailState {
    #[default]
    Unverified,
    Verified,
}

/// `EmailRole::Roles` (`packages/users/app/models/email_role.rb:8`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EmailRole {
    Primary,
    Backup,
    Stealth,
    HardBounce,
    Suppressed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserEmail {
    pub id: EmailId,
    pub user_id: UserId,
    pub email: String,
    pub state: EmailState,
    pub verified_at: Option<Timestamp>,
    pub roles: BTreeSet<EmailRole>,
    /// `email_roles.public` on the primary role; visibility is delegated to
    /// the primary role (user_email.rb:155, email_role.rb:46-48).
    pub public: bool,
}

impl UserEmail {
    pub fn new(id: EmailId, user_id: UserId, email: impl Into<String>) -> Self {
        Self {
            id,
            user_id,
            email: email.into(),
            state: EmailState::Unverified,
            verified_at: None,
            roles: BTreeSet::new(),
            public: true,
        }
    }

    /// user_email.rb:565-567.
    pub fn is_verified(&self) -> bool {
        self.state == EmailState::Verified
    }

    /// `primary?` aliases `primary_role?` (user_email.rb:506-508, 532).
    pub fn is_primary(&self) -> bool {
        self.roles.contains(&EmailRole::Primary)
    }

    pub fn is_backup(&self) -> bool {
        self.roles.contains(&EmailRole::Backup)
    }

    pub fn is_stealth(&self) -> bool {
        self.roles.contains(&EmailRole::Stealth)
    }

    /// `bouncing?` checks only `hard_bounce` (user_email.rb:526-529).
    pub fn is_bouncing(&self) -> bool {
        self.roles.contains(&EmailRole::HardBounce)
    }

    pub fn is_suppressed(&self) -> bool {
        self.roles.contains(&EmailRole::Suppressed)
    }

    /// `user_entered_emails` excludes stealth emails (user_email.rb:103).
    pub fn is_user_entered(&self) -> bool {
        !self.is_stealth()
    }

    /// `private?` is `!public?`, and `public?` is delegated with
    /// `allow_nil: true` to the primary role (user_email.rb:155, 519-521), so a
    /// non-primary email is private.
    pub fn is_private(&self) -> bool {
        !(self.is_primary() && self.public)
    }

    /// `mark_as_verified` (user_email.rb:892-895).
    pub fn mark_verified(&mut self, now: Timestamp) {
        self.state = EmailState::Verified;
        self.verified_at = Some(now);
    }

    /// `unverify!` (user_email.rb:417-420).
    pub fn unverify(&mut self) {
        self.state = EmailState::Unverified;
        self.verified_at = None;
    }
}

/// Deployment switches for email rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmailPolicy {
    /// `GitVault.enterprise?`: skips the TLD-or-UUID rule (user_email.rb:65).
    pub enterprise: bool,
    /// `GitVault.stealth_email_host_name`, e.g. `users.noreply.gitvault.com`
    /// (`lib/github/config.rb:1630-1634`).
    pub stealth_email_host_name: String,
}

impl Default for EmailPolicy {
    fn default() -> Self {
        Self { enterprise: false, stealth_email_host_name: "users.noreply.gitvault.com".into() }
    }
}

/// Ruby `\s`: `[ \t\n\v\f\r]`.
fn is_ruby_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r')
}

/// `User::EMAIL_REGEX = /\A[^@\s.\0][^@\s\0]*@\[?[a-z0-9.-]+\]?\z/i`
/// (`packages/users/app/models/user.rb:96`). Deliberately loose: allows
/// `johndoe@localhost`.
pub fn matches_email_regex(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else { return false };
    let mut chars = local.chars();
    let Some(first) = chars.next() else { return false };
    if first == '.' || first == '\0' || is_ruby_space(first) {
        return false;
    }
    if chars.any(|c| c == '\0' || is_ruby_space(c)) {
        return false;
    }
    let d = domain.strip_prefix('[').unwrap_or(domain);
    let d = d.strip_suffix(']').unwrap_or(d);
    !d.is_empty() && d.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// `User.valid_email?` (user.rb:1158-1162).
pub fn is_valid_email(email: &str) -> bool {
    !email.trim().is_empty() && matches_email_regex(email)
}

/// `TLD_REGEX = /\.[[:word:]-]{2,}\z/` (user_email.rb:18). `[[:word:]]` is
/// Unicode-aware.
fn ends_with_tld(email: &str) -> bool {
    let tail: Vec<char> =
        email.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-').collect();
    tail.len() >= 2 && email[..email.len() - tail.iter().map(|c| c.len_utf8()).sum::<usize>()].ends_with('.')
}

/// `UUID_REGEX = /[\w]{8}(-[\w]{4}){3}-[\w]{12}\z/` (user_email.rb:22).
/// Ruby `\w` is ASCII here.
fn ends_with_uuid(email: &str) -> bool {
    let b = email.as_bytes();
    if b.len() < 36 {
        return false;
    }
    let tail = &b[b.len() - 36..];
    tail.iter().enumerate().all(|(i, &c)| {
        if matches!(i, 8 | 13 | 18 | 23) {
            c == b'-'
        } else {
            c.is_ascii_alphanumeric() || c == b'_'
        }
    })
}

/// `StealthEmail.stealthy_email?` (`packages/users/app/models/stealth_email.rb:15, 24-26`):
/// `/\A.+@#{host}\s*\z/i`. The host is interpolated without escaping, so each
/// `.` in it matches any character; that is ported.
pub fn is_stealthy_email(email: &str, host: &str) -> bool {
    let trimmed = email.trim_end_matches(is_ruby_space);
    let host: Vec<char> = host.chars().collect();
    let chars: Vec<char> = trimmed.chars().collect();
    // Try each `@` with at least one character before it.
    (1..chars.len()).filter(|&i| chars[i] == '@').any(|i| {
        let rest = &chars[i + 1..];
        rest.len() == host.len()
            && rest.iter().zip(&host).all(|(c, h)| (*h == '.' && *c != '\n') || c.to_lowercase().eq(h.to_lowercase()))
    })
}

/// `has_invalid_special_characters?` (user_email.rb:322-343): unquoted
/// characters that can redirect delivery.
pub fn has_invalid_special_characters(email: &str) -> bool {
    let unquoted = strip_quoted_sections(email);
    // `sub(/@[^@]+\Z/, "")`: drop the domain after the last `@`.
    let mut local: &str = &unquoted;
    if let Some(at) = unquoted.rfind('@') {
        if at + 1 < unquoted.len() {
            local = &unquoted[..at];
        }
    }
    let local = strip_leading_comment(local);
    let local = strip_trailing_comment(local);
    if local.chars().any(|c| matches!(c, '"' | '(' | ')' | ':' | ';' | '<' | '>' | '@' | '\\')) {
        return true;
    }
    has_encoded_abusive_character(email)
}

/// `gsub(/\"([^"]|(?<=\\)")*(?<!\\)"/, "")`: remove each quoted run ending at
/// the first quote not preceded by a backslash.
fn strip_quoted_sections(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '"' {
            let close = (i + 1..chars.len()).find(|&j| chars[j] == '"' && chars[j - 1] != '\\');
            if let Some(j) = close {
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `sub(/\A\([^)]+\)/, "")`.
fn strip_leading_comment(s: &str) -> &str {
    if let Some(rest) = s.strip_prefix('(') {
        if let Some(close) = rest.find(')') {
            if close > 0 {
                return &rest[close + 1..];
            }
        }
    }
    s
}

/// `sub(/\([^)]+\)\Z/, "")`.
fn strip_trailing_comment(s: &str) -> &str {
    if let Some(body) = s.strip_suffix(')') {
        // Leftmost `(` after the last `)` in the body, with a non-empty inside.
        let from = body.rfind(')').map_or(0, |i| i + 1);
        if let Some(open) = body[from..].find('(').map(|i| i + from) {
            if open + 1 < body.len() {
                return &s[..open];
            }
        }
    }
    s
}

/// `has_encoded_abusive_character?` (user_email.rb:345-350): decode RFC 2047
/// encoded words the way `Mail::Encodings.value_decode` does and look for
/// NUL, `<`, `>`, `(`, `)`, CR, LF. Approximation: only `Q` and `B` words are
/// decoded, bytes are read as UTF-8 regardless of the declared charset.
fn has_encoded_abusive_character(email: &str) -> bool {
    let decoded = decode_encoded_words(email);
    decoded != email && decoded.chars().any(|c| matches!(c, '\0' | '<' | '>' | '(' | ')' | '\r' | '\n'))
}

fn decode_encoded_words(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("=?") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match parse_encoded_word(after) {
            Some((decoded, used)) => {
                out.push_str(&decoded);
                rest = &after[used..];
            }
            None => {
                out.push_str("=?");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parses `charset?E?text?=` and returns the decoded text and bytes consumed.
fn parse_encoded_word(s: &str) -> Option<(String, usize)> {
    let q1 = s.find('?')?;
    let enc = s.get(q1 + 1..q1 + 2)?;
    if s.get(q1 + 2..q1 + 3)? != "?" {
        return None;
    }
    let text_start = q1 + 3;
    let end = s[text_start..].find("?=")? + text_start;
    let text = &s[text_start..end];
    let bytes = match enc {
        "Q" | "q" => decode_q(text)?,
        "B" | "b" => decode_b64(text)?,
        _ => return None,
    };
    Some((String::from_utf8_lossy(&bytes).into_owned(), end + 2))
}

fn decode_q(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'_' => out.push(b' '),
            b'=' => {
                let hex = s.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    Some(out)
}

fn decode_b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// `UserEmail` address validations for a new email, in legacy order
/// (user_email.rb:63-83). `strip_spaces` runs first (user_email.rb:488-490);
/// the stripped address is returned with the errors.
///
/// `is_duplicate` is the result of `UserEmail.duplicate?` (user_email.rb:216-230,
/// 581-583), which the caller gets from the store.
///
/// Not ported: sanctioned domains, disposable domains, reserved domains, and the
/// EMU claimed-email conflict (user_email.rb:75-83), which need external data.
pub fn validate_new_email(raw: &str, is_duplicate: bool, policy: &EmailPolicy) -> (String, Vec<EmailError>) {
    let email = raw.trim().to_owned();
    let mut errors = Vec::new();
    // user_email.rb:65, 666-669 (before_validation, on create, not enterprise).
    if !policy.enterprise && !ends_with_tld(&email) && !ends_with_uuid(&email) {
        errors.push(EmailError::DoesNotLookLikeEmail);
    }
    // user_email.rb:67.
    let len = email.chars().count();
    if len < 3 {
        errors.push(EmailError::TooShort);
    } else if len > 100 {
        errors.push(EmailError::TooLong);
    }
    // user_email.rb:68.
    if is_duplicate {
        errors.push(EmailError::Taken);
    }
    // user_email.rb:69-71.
    if !matches_email_regex(&email) {
        errors.push(EmailError::DoesNotLookLikeEmail);
    }
    // user_email.rb:72; `lib/github/utf8.rb:33-38`.
    if email.chars().any(|c| c as u32 > 0xFFFF) {
        errors.push(EmailError::NotUnicode3);
    }
    // user_email.rb:74, 467-471 (on create, unless allow_stealth).
    if is_stealthy_email(&email, &policy.stealth_email_host_name) {
        errors.push(EmailError::Stealth { email: email.clone() });
    }
    // user_email.rb:78, 308-312.
    if has_invalid_special_characters(&email) {
        errors.push(EmailError::InvalidSpecialCharacters);
    }
    (email, errors)
}

/// `UserEmail.normalize` / `UserEmail::Normalization`
/// (`packages/users/app/models/user_email/normalization.rb`): downcase, then
/// provider-specific dot removal and sub-address stripping. Returns `None`
/// where legacy raises `ArgumentError` (invalid email, normalization.rb:19-21).
pub fn normalize(address: &str) -> Option<String> {
    if !is_valid_email(address) {
        return None;
    }
    let (local, domain) = address.split_once('@')?;
    let mut local = local.to_lowercase();
    let domain = domain.to_lowercase();
    // normalization.rb:5-7.
    if domain == "gmail.com" {
        local.retain(|c| c != '.');
    }
    // normalization.rb:9-14: strip from the separator to the end.
    let sep = match domain.as_str() {
        "gmail.com" | "icloud.com" | "mac.com" | "me.com" | "outlook.com" => Some('+'),
        "yahoo.com" | "ymail.com" => Some('-'),
        _ => None,
    };
    if let Some(sep) = sep {
        if let Some(i) = local.find(sep) {
            local.truncate(i);
        }
    }
    Some(format!("{local}@{domain}"))
}

/// Rules over the full set of one user's emails.
pub mod rules {
    use super::*;

    /// At most one primary and one backup role per user (email_role.rb:61-78).
    pub fn check_roles(emails: &[UserEmail]) -> Result<(), EmailRuleError> {
        if emails.iter().filter(|e| e.is_primary()).count() > 1 {
            return Err(EmailRuleError::MultiplePrimary);
        }
        if emails.iter().filter(|e| e.is_backup()).count() > 1 {
            return Err(EmailRuleError::MultipleBackup);
        }
        Ok(())
    }

    /// `set_primary_email` (user.rb:1599-1622): the existing primary role moves
    /// to `target`, so there is still exactly one. When the user resets
    /// passwords via the primary only (backup == primary), backup follows
    /// (user.rb:1614). Legacy does not require the target to be verified.
    pub fn set_primary(emails: &mut [UserEmail], target: EmailId) -> Result<(), EmailRuleError> {
        if !emails.iter().any(|e| e.id == target) {
            return Err(EmailRuleError::NotOwned);
        }
        let backup_follows = emails.iter().any(|e| e.is_primary() && e.is_backup());
        for e in emails.iter_mut() {
            let is_target = e.id == target;
            set_role(e, EmailRole::Primary, is_target);
            if backup_follows {
                set_role(e, EmailRole::Backup, is_target);
            }
        }
        Ok(())
    }

    fn set_role(e: &mut UserEmail, role: EmailRole, on: bool) {
        if on {
            e.roles.insert(role);
        } else {
            e.roles.remove(&role);
        }
    }

    /// `only_verified_email?` (user_email.rb:549-551): no other user-entered
    /// verified email exists.
    pub fn is_only_verified_email(emails: &[UserEmail], id: EmailId) -> bool {
        !emails.iter().any(|e| e.id != id && e.is_user_entered() && e.is_verified())
    }

    /// The state change of `confirm_verification` after the token check
    /// (user_email.rb:767-770): verify, then make it primary if it is the
    /// user's only verified email. Token handling is not ported.
    pub fn confirm_verification(emails: &mut [UserEmail], id: EmailId, now: Timestamp) -> Result<(), EmailRuleError> {
        let e = emails.iter_mut().find(|e| e.id == id).ok_or(EmailRuleError::NotOwned)?;
        e.mark_verified(now);
        if is_only_verified_email(emails, id) {
            set_primary(emails, id)?;
        }
        Ok(())
    }

    /// `prevent_last_primary_email_deletion` (email_role.rb:84-89, with
    /// `last_email?` from user_email.rb:555-557): a primary email that is the
    /// user's only user-entered email cannot be removed.
    pub fn check_removal(emails: &[UserEmail], id: EmailId) -> Result<(), EmailRuleError> {
        let e = emails.iter().find(|e| e.id == id).ok_or(EmailRuleError::NotOwned)?;
        let user_entered = emails.iter().filter(|e| e.is_user_entered()).count();
        if e.is_primary() && user_entered == 1 {
            return Err(EmailRuleError::CannotDeleteLastPrimaryEmail);
        }
        Ok(())
    }

    /// `UserEmail.notifiable` (user_email.rb:258-262): verified, non-bouncing,
    /// user-entered emails if there are any, otherwise all non-bouncing
    /// user-entered emails. The `email_verification_enabled` branch around it
    /// is assumed on.
    pub fn notifiable(emails: &[UserEmail]) -> Vec<&UserEmail> {
        let base: Vec<&UserEmail> = emails.iter().filter(|e| !e.is_bouncing() && e.is_user_entered()).collect();
        let verified: Vec<&UserEmail> = base.iter().copied().filter(|e| e.is_verified()).collect();
        if verified.is_empty() {
            base
        } else {
            verified
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rules::*;
    use super::*;

    fn policy() -> EmailPolicy {
        EmailPolicy::default()
    }

    fn errs(e: &str) -> Vec<EmailError> {
        validate_new_email(e, false, &policy()).1
    }

    #[test]
    fn email_regex() {
        for ok in ["a@b", "johndoe@localhost", "a.b@c.d", "simple-ci[bot]@gmail.com", "x@[1.2.3.4]", "a@B.COM"] {
            assert!(matches_email_regex(ok), "{ok}");
        }
        for bad in [".a@b", "a b@c", "a@b@c", "@b", "a@", "a@b_c", "a@b c", "a@\u{e9}.com"] {
            assert!(!matches_email_regex(bad), "{bad}");
        }
    }

    #[test]
    fn new_email_rules() {
        assert_eq!(errs("  jane@example.com "), vec![]);
        assert_eq!(validate_new_email("  jane@example.com ", false, &policy()).0, "jane@example.com");
        assert_eq!(errs("jane@localhost"), vec![EmailError::DoesNotLookLikeEmail]);
        let ent = EmailPolicy { enterprise: true, ..policy() };
        assert_eq!(validate_new_email("jane@localhost", false, &ent).1, vec![]);
        assert_eq!(errs("a@9ee5f608-8e24-4e5a-ab86-0c9d772af492"), vec![]);
        // Legacy also flags the trailing `@` as an unquoted special character.
        assert_eq!(
            errs("a@"),
            vec![
                EmailError::DoesNotLookLikeEmail,
                EmailError::TooShort,
                EmailError::DoesNotLookLikeEmail,
                EmailError::InvalidSpecialCharacters
            ]
        );
        let long = format!("{}@example.com", "a".repeat(100));
        assert_eq!(errs(&long), vec![EmailError::TooLong]);
        assert_eq!(validate_new_email("jane@example.com", true, &policy()).1, vec![EmailError::Taken]);
        assert_eq!(errs("j\u{1F600}@example.com"), vec![EmailError::NotUnicode3]);
        assert_eq!(EmailError::DoesNotLookLikeEmail.full_message(), "Email does not look like an email address");
    }

    #[test]
    fn stealth() {
        let e = "1+octo@users.noreply.gitvault.com";
        assert_eq!(errs(e), vec![EmailError::Stealth { email: e.into() }]);
        assert_eq!(
            EmailError::Stealth { email: e.into() }.message(),
            format!("cannot add {e} - use private email address toggle")
        );
        assert!(is_stealthy_email("x@USERS.NOREPLY.GITVAULT.COM", "users.noreply.gitvault.com"));
        // Unescaped `.` in the host pattern matches any character.
        assert!(is_stealthy_email("x@usersXnoreply.gitvault.com", "users.noreply.gitvault.com"));
        assert!(!is_stealthy_email("@users.noreply.gitvault.com", "users.noreply.gitvault.com"));
    }

    #[test]
    fn special_characters() {
        assert!(!has_invalid_special_characters("John.O'Brien,and+sons@example.com"));
        assert!(!has_invalid_special_characters("simple-ci[bot]@gmail.com"));
        assert!(!has_invalid_special_characters("\"a<b>\"@example.com"));
        assert!(!has_invalid_special_characters("(comment)jane@example.com"));
        assert!(has_invalid_special_characters("ja<ne@example.com"));
        assert!(!has_invalid_special_characters("jane(x(y)@example.com"));
        assert!(has_invalid_special_characters("ja;ne@example.com"));
        assert!(has_invalid_special_characters("a\\b@example.com"));
        assert!(has_invalid_special_characters("=?utf-8?Q?a=3Cb?=@example.com"));
        assert!(has_invalid_special_characters("=?utf-8?B?YTxi?=@example.com"));
        assert!(!has_invalid_special_characters("=?utf-8?Q?ab?=@example.com"));
        assert_eq!(errs("ja;ne@example.com"), vec![EmailError::InvalidSpecialCharacters]);
    }

    #[test]
    fn normalization() {
        assert_eq!(normalize("J.a.N.e+spam@Gmail.com").as_deref(), Some("jane@gmail.com"));
        assert_eq!(normalize("jane-spam@yahoo.com").as_deref(), Some("jane@yahoo.com"));
        assert_eq!(normalize("j.ane+x@me.com").as_deref(), Some("j.ane@me.com"));
        assert_eq!(normalize("J.Ane+x@example.com").as_deref(), Some("j.ane+x@example.com"));
        assert_eq!(normalize("not an email"), None);
    }

    fn email(id: u64, addr: &str) -> UserEmail {
        UserEmail::new(EmailId(id), UserId(1), addr)
    }

    #[test]
    fn primary_rules() {
        let mut list = vec![email(1, "a@x.com"), email(2, "b@x.com")];
        list[0].roles.insert(EmailRole::Primary);
        check_roles(&list).unwrap();
        list[1].roles.insert(EmailRole::Primary);
        assert_eq!(check_roles(&list), Err(EmailRuleError::MultiplePrimary));
        list[1].roles.remove(&EmailRole::Primary);
        set_primary(&mut list, EmailId(2)).unwrap();
        assert!(!list[0].is_primary() && list[1].is_primary());
        assert_eq!(set_primary(&mut list, EmailId(9)), Err(EmailRuleError::NotOwned));
    }

    #[test]
    fn backup_follows_primary_when_equal() {
        let mut list = vec![email(1, "a@x.com"), email(2, "b@x.com")];
        list[0].roles.extend([EmailRole::Primary, EmailRole::Backup]);
        set_primary(&mut list, EmailId(2)).unwrap();
        assert!(list[1].is_primary() && list[1].is_backup());
        assert!(!list[0].is_backup());
    }

    #[test]
    fn verification_makes_only_verified_email_primary() {
        let mut list = vec![email(1, "a@x.com"), email(2, "b@x.com")];
        list[0].roles.insert(EmailRole::Primary);
        confirm_verification(&mut list, EmailId(2), Timestamp(7)).unwrap();
        assert!(list[1].is_verified() && list[1].is_primary());
        assert_eq!(list[1].verified_at, Some(Timestamp(7)));
        // A second verified email does not take primary.
        confirm_verification(&mut list, EmailId(1), Timestamp(8)).unwrap();
        assert!(list[1].is_primary() && !list[0].is_primary());
    }

    #[test]
    fn stealth_emails_do_not_count() {
        let mut list = vec![email(1, "a@x.com"), email(2, "1+a@users.noreply.gitvault.com")];
        list[1].roles.insert(EmailRole::Stealth);
        list[1].mark_verified(Timestamp(1));
        assert!(is_only_verified_email(&list, EmailId(1)));
        list[0].roles.insert(EmailRole::Primary);
        assert_eq!(check_removal(&list, EmailId(1)), Err(EmailRuleError::CannotDeleteLastPrimaryEmail));
        check_removal(&list, EmailId(2)).unwrap();
    }

    #[test]
    fn notifiable_prefers_verified() {
        let mut list = vec![email(1, "a@x.com"), email(2, "b@x.com"), email(3, "c@x.com")];
        assert_eq!(notifiable(&list).len(), 3);
        list[1].mark_verified(Timestamp(1));
        list[2].mark_verified(Timestamp(1));
        list[2].roles.insert(EmailRole::HardBounce);
        let n = notifiable(&list);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].id, EmailId(2));
    }

    #[test]
    fn visibility() {
        let mut e = email(1, "a@x.com");
        assert!(e.is_private());
        e.roles.insert(EmailRole::Primary);
        assert!(!e.is_private());
        e.public = false;
        assert!(e.is_private());
    }
}
