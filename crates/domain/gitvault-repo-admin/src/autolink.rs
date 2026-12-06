//! Autolink references (`KeyLink`).
//!
//! Legacy: `packages/repositories/app/models/key_link.rb` and
//! `packages/repositories/app/public/repositories/domain/key_links.rb`.

use std::future::Future;

use gitvault_core::error::StorageError;
use gitvault_core::RepoId;
use gitvault_repos::FieldError;

use crate::events::{AdminEvent, AdminEvents};

/// `Repositories::Domain::KeyLinks::URL_NUMBER_TEMPLATE` (key_links.rb:9).
pub const URL_NUMBER_TEMPLATE: &str = "<num>";
/// `KeyLink::MAX_PER_OWNER[:Repository]` (key_link.rb:16).
pub const MAX_PER_REPOSITORY: usize = 500;
/// `length: { maximum: 32 }` (key_link.rb:26).
pub const KEY_PREFIX_MAX_LENGTH: usize = 32;
/// `Unicode3Validator::ERROR_MESSAGE` (lib/github/validations/unicode_3.rb:22).
pub const UNICODE3_MESSAGE: &str = "doesn't accept 4-byte Unicode";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Autolink {
    pub id: u64,
    pub repository_id: RepoId,
    pub key_prefix: String,
    pub url_template: String,
    pub is_alphanumeric: bool,
}

/// `Repositories::CreateKeyLinkAttributes` (`is_alphanumeric` defaults to true).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewAutolink {
    pub key_prefix: String,
    pub url_template: String,
    pub is_alphanumeric: bool,
}

pub trait AutolinkStore: Send + Sync {
    /// `list_for_repo`: id order.
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Autolink>, StorageError>> + Send + '_;
    fn get(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<Autolink>, StorageError>> + Send + '_;
    /// Assigns the id. `Conflict` on the unique `(owner, key_prefix)` index.
    fn insert(&self, link: Autolink) -> impl Future<Output = Result<Autolink, StorageError>> + Send + '_;
    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutolinkError {
    /// Resource `KeyLink`.
    Invalid(Vec<FieldError>),
    NotFound,
    Storage(StorageError),
}

impl From<StorageError> for AutolinkError {
    fn from(e: StorageError) -> Self {
        AutolinkError::Storage(e)
    }
}

/// `GitVault::UTF8.valid_unicode3?`: no code points above U+FFFF.
fn unicode3(s: &str) -> bool {
    s.chars().all(|c| (c as u32) <= 0xFFFF)
}

/// Ruby `blank?` for a string.
fn blank(s: &str) -> bool {
    s.chars().all(char::is_whitespace)
}

/// `KEY_PREFIX_VALIDATION_RE` (key_link.rb:14):
/// `\A[a-z]([a-z0-9\.\-_+=:/#]{0,30}[a-z\.\-_+=:/#]){0,1}\z`, case-insensitive.
fn key_prefix_chars_ok(p: &str) -> bool {
    let b = p.as_bytes();
    let middle = |c: u8| c.is_ascii_alphanumeric() || b".-_+=:/#".contains(&c);
    let last = |c: u8| c.is_ascii_alphabetic() || b".-_+=:/#".contains(&c);
    match b.len() {
        0 => false,
        1 => b[0].is_ascii_alphabetic(),
        n if n <= 32 => {
            b[0].is_ascii_alphabetic() && b[1..n - 1].iter().all(|c| middle(*c)) && last(b[n - 1])
        }
        _ => false,
    }
}

/// `/[0-9]\Z/`: ends with a digit, or a digit then a final newline.
fn ends_with_digit(p: &str) -> bool {
    let t = p.strip_suffix('\n').unwrap_or(p);
    t.as_bytes().last().is_some_and(u8::is_ascii_digit)
}

/// `Addressable::URI.parse` as far as `ensure_url_template_valid` needs it:
/// `Ok(Some(scheme))` for an absolute URI, `Ok(None)` for a relative one,
/// `Err` where Addressable raises `InvalidURIError`.
fn uri_scheme(s: &str) -> Result<Option<String>, ()> {
    // RFC 3986 appendix B: scheme is everything before the first ':' when no
    // '/', '?' or '#' comes first.
    let Some(colon) = s.find(':') else { return Ok(None) };
    if s[..colon].contains(['/', '?', '#']) {
        return Ok(None);
    }
    let scheme = &s[..colon];
    if scheme.is_empty() {
        return Ok(None);
    }
    // Addressable `scheme=`: "Invalid scheme format".
    let mut chars = scheme.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    if !first_ok || !chars.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
        return Err(());
    }
    // `validate`: an ip-based scheme needs a host or a path.
    let rest = &s[colon + 1..];
    let lower = scheme.to_ascii_lowercase();
    if matches!(lower.as_str(), "http" | "https" | "ftp" | "ssh" | "git" | "telnet") {
        let (authority, path) = match rest.strip_prefix("//") {
            Some(r) => {
                let end = r.find(['/', '?', '#']).unwrap_or(r.len());
                (Some(&r[..end]), &r[end..])
            }
            None => (None, rest),
        };
        let host = authority.map(|a| {
            let a = a.rsplit_once('@').map_or(a, |(_, h)| h);
            a.split(':').next().unwrap_or("")
        });
        let path = path.split(['?', '#']).next().unwrap_or("");
        if host.is_none_or(str::is_empty) && path.is_empty() {
            return Err(());
        }
    }
    Ok(Some(lower))
}

/// `ensure_url_template_valid` (key_link.rb:83-104).
fn url_template_errors(t: &str, errs: &mut Vec<FieldError>) {
    if blank(t) {
        return;
    }
    if t.chars().any(char::is_whitespace) {
        errs.push(FieldError::new("url_template", "must not contain white space"));
        return;
    }
    if t.contains(['"', '\'']) {
        errs.push(FieldError::new("url_template", "must not contain quotes"));
        return;
    }
    match uri_scheme(t) {
        Err(()) => errs.push(FieldError::new("url_template", "is invalid")),
        Ok(None) => errs.push(FieldError::new("url_template", "must be an absolute URL")),
        Ok(Some(scheme)) => {
            if scheme != "http" && scheme != "https" {
                errs.push(FieldError::new("url_template", "must be an http(s) URL"));
            }
            if !t.contains(URL_NUMBER_TEMPLATE) {
                errs.push(FieldError::new("url_template", format!("is missing a {URL_NUMBER_TEMPLATE} token")));
            }
        }
    }
}

/// `KeyLink` validations on create, in declaration order (key_link.rb:20-53).
pub fn validate_new(new: &NewAutolink, existing: &[Autolink]) -> Vec<FieldError> {
    let mut errs = Vec::new();
    let p = new.key_prefix.as_str();
    if !unicode3(p) {
        errs.push(FieldError::new("key_prefix", UNICODE3_MESSAGE));
    }
    if blank(p) {
        errs.push(FieldError::new("key_prefix", "can't be blank"));
    }
    let len = p.chars().count();
    if len < 1 {
        errs.push(FieldError::new("key_prefix", "is too short (minimum is 1 character)"));
    } else if len > KEY_PREFIX_MAX_LENGTH {
        errs.push(FieldError::new("key_prefix", format!("is too long (maximum is {KEY_PREFIX_MAX_LENGTH} characters)")));
    }
    let mut taken = false;
    if !errs.iter().any(|e| e.field == "key_prefix") && existing.iter().any(|l| l.key_prefix.to_lowercase() == p.to_lowercase()) {
        errs.push(FieldError::new("key_prefix", "has already been taken"));
        taken = true;
    }
    let t = new.url_template.as_str();
    if !unicode3(t) {
        errs.push(FieldError::new("url_template", UNICODE3_MESSAGE));
    }
    if blank(t) {
        errs.push(FieldError::new("url_template", "can't be blank"));
    }
    if !p.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
        errs.push(FieldError::new("key_prefix", "must begin with a letter"));
    }
    if ends_with_digit(p) {
        errs.push(FieldError::new("key_prefix", "must not end with a number"));
    }
    if !key_prefix_chars_ok(p) {
        errs.push(FieldError::new("key_prefix", "must only contain letters, numbers, or .-_+=:/#"));
    }
    url_template_errors(t, &mut errs);
    if existing.len() >= MAX_PER_REPOSITORY {
        errs.push(FieldError::new(
            "base",
            format!("A maximum of {MAX_PER_REPOSITORY} autolink references may be created per Repository"),
        ));
    }
    // ensure_alphanumeric_prefix_does_not_match_existing (key_link.rb:119)
    if !blank(p) && !taken {
        let new_lower = p.to_lowercase();
        for e in existing {
            let old_lower = e.key_prefix.to_lowercase();
            if old_lower.starts_with(&new_lower) {
                errs.push(FieldError::new(
                    "base",
                    format!("The existing prefix \"{}\" starts with the new prefix, which could cause overlap. Please choose a different prefix.", e.key_prefix),
                ));
                break;
            }
            if new_lower.starts_with(&old_lower) {
                errs.push(FieldError::new(
                    "base",
                    format!("The new prefix starts with the existing prefix \"{}\", which could cause overlap. Please choose a different prefix.", e.key_prefix),
                ));
                break;
            }
        }
    }
    errs
}

/// `KeyLinks#create` (key_links.rb:218).
pub async fn create<S: AutolinkStore, E: AdminEvents>(
    store: &S,
    events: &E,
    repo: RepoId,
    new: NewAutolink,
) -> Result<Autolink, AutolinkError> {
    let existing = store.list(repo).await?;
    let errs = validate_new(&new, &existing);
    if !errs.is_empty() {
        return Err(AutolinkError::Invalid(errs));
    }
    let row = Autolink {
        id: 0,
        repository_id: repo,
        key_prefix: new.key_prefix,
        url_template: new.url_template,
        is_alphanumeric: new.is_alphanumeric,
    };
    let saved = match store.insert(row).await {
        Ok(l) => l,
        // `rescue ActiveRecord::RecordNotUnique` (key_links.rb:227).
        Err(StorageError::Conflict { .. }) => {
            return Err(AutolinkError::Invalid(vec![FieldError::new("key_prefix", "is already in use")]))
        }
        Err(e) => return Err(e.into()),
    };
    events.emit(AdminEvent::AutolinkCreated { repo, autolink_id: saved.id });
    Ok(saved)
}

/// `KeyLinks#destroy` (key_links.rb:237).
pub async fn destroy<S: AutolinkStore, E: AdminEvents>(store: &S, events: &E, repo: RepoId, id: u64) -> Result<(), AutolinkError> {
    if store.get(repo, id).await?.is_none() || !store.delete(repo, id).await? {
        return Err(AutolinkError::NotFound);
    }
    events.emit(AdminEvent::AutolinkDeleted { repo, autolink_id: id });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(p: &str, t: &str) -> NewAutolink {
        NewAutolink { key_prefix: p.into(), url_template: t.into(), is_alphanumeric: true }
    }

    fn link(p: &str) -> Autolink {
        Autolink { id: 1, repository_id: RepoId::new(1).unwrap(), key_prefix: p.into(), url_template: "https://x/<num>".into(), is_alphanumeric: true }
    }

    fn msgs(v: Vec<FieldError>) -> Vec<String> {
        v.into_iter().map(|e| e.full_message()).collect()
    }

    #[test]
    fn valid_prefixes() {
        assert!(validate_new(&new("TICKET-", "https://example.com/TICKET?query=<num>"), &[]).is_empty());
        assert!(validate_new(&new("a", "http://x/<num>"), &[]).is_empty());
    }

    #[test]
    fn prefix_rules_in_legacy_order() {
        assert_eq!(
            msgs(validate_new(&new("", "https://x/<num>"), &[])),
            vec![
                "Key prefix can't be blank",
                "Key prefix is too short (minimum is 1 character)",
                "Key prefix must begin with a letter",
                "Key prefix must only contain letters, numbers, or .-_+=:/#",
            ]
        );
        assert_eq!(
            msgs(validate_new(&new("1AB2", "https://x/<num>"), &[])),
            vec!["Key prefix must begin with a letter", "Key prefix must not end with a number", "Key prefix must only contain letters, numbers, or .-_+=:/#"]
        );
        assert_eq!(msgs(validate_new(&new("JIRA-", "https://x/<num>"), &[link("jira-")])), vec!["Key prefix has already been taken"]);
        assert_eq!(
            msgs(validate_new(&new("JIRA-", "https://x/<num>"), &[link("JIRA-X")])),
            vec!["The existing prefix \"JIRA-X\" starts with the new prefix, which could cause overlap. Please choose a different prefix."]
        );
    }

    #[test]
    fn url_template_rules() {
        let e = |t: &str| msgs(validate_new(&new("T-", t), &[]));
        assert_eq!(e("https://x/ <num>"), vec!["Url template must not contain white space"]);
        assert_eq!(e("https://x/'<num>"), vec!["Url template must not contain quotes"]);
        assert_eq!(e("/relative/<num>"), vec!["Url template must be an absolute URL"]);
        assert_eq!(e("ftp://x/a"), vec!["Url template must be an http(s) URL", "Url template is missing a <num> token"]);
        assert_eq!(e(""), vec!["Url template can't be blank"]);
    }
}
