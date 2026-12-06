//! Installation access tokens (`ghs_...`) and the legacy downscoping rules.
//!
//! Legacy:
//! - token format, hash and lifetime: packages/server_to_server_tokens/app/models/authentication_token.rb
//!   (`EXPIRATION_WINDOW = 1.hour` :11, `TOKEN_PREFIX = "ghs_"` :17,
//!   `TOKEN_BYTES = 30` :26, SHA-256 base64 hash :59-61, checksum :68-78,
//!   :112-121) and lib/base62.rb.
//! - the request: `POST /app/installations/:id/access_tokens`
//!   (app/api/integrations.rb:161-275, helpers :733-794, :927-957, :969-1048).
//! - downscoping: ScopedIntegrationInstallation::Creator
//!   (scoped_integration_installation/creator.rb) and
//!   ScopedIntegrationInstallation::Permissions (scoped_integration_installation/permissions.rb).
//!
//! Out of scope: stateless (JWT-shaped) `ghs_` tokens issued by authnd,
//! Redis storage, the scoped-installation cache (creator.rb:86-104), store
//! scoping, single-file metadata, `valid_after`. The other agent's
//! gitvault-auth crate owns general token handling; this module only
//! issues and recognises installation tokens.

use std::collections::BTreeSet;

use base64::Engine;
use gitvault_core::{ErrorKind, RepoId};
use sha2::{Digest, Sha256};

use crate::installation::{Installation, InstallationId, RepositorySelection};
use crate::integration::{Account, AccountKind};
use crate::permissions::{self, Level, Permissions, PermissionsDiff, ResourceGroup};

/// `TOKEN_PREFIX` (authentication_token.rb:17).
pub const TOKEN_PREFIX: &str = "ghs_";
/// `TOKEN_BYTES`: length of the random alphanumeric body (authentication_token.rb:26).
pub const TOKEN_RANDOM_LENGTH: usize = 30;
/// `TOKEN_CHECKSUM_LENGTH` (authentication_token.rb:19).
pub const TOKEN_CHECKSUM_LENGTH: usize = 6;
/// `EXPIRATION_WINDOW = 1.hour` (authentication_token.rb:11).
pub const TOKEN_LIFETIME_SECS: i64 = 3600;
/// Lifetime of the scoped installation record behind a downscoped token
/// (`Creators::Base::EXPIRATION_WINDOW = 25.hours`, creators/base.rb:13).
pub const SCOPED_INSTALLATION_LIFETIME_SECS: i64 = 25 * 3600;
/// `MAX_REPOSITORY_IDS` (creator.rb:13), enforced only behind feature flags.
pub const MAX_REPOSITORY_IDS: usize = 500;

const BASE62: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// `Base62.encode(int, min_length:)` (lib/base62.rb).
pub fn base62(mut n: u64, min_length: usize) -> String {
    let mut out = Vec::new();
    while n > 0 {
        out.push(BASE62[(n % 62) as usize]);
        n /= 62;
    }
    while out.len() < min_length {
        out.push(b'0');
    }
    out.reverse();
    String::from_utf8(out).expect("ascii")
}

/// `Zlib.crc32` (IEEE 802.3, reflected).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// `AuthenticationToken.checksum` (authentication_token.rb:118-121).
pub fn checksum(body: &str) -> String {
    base62(u64::from(crc32(body.as_bytes())), TOKEN_CHECKSUM_LENGTH)
}

/// `ACCESS_TOKEN_PATTERN`: `ghs_[a-zA-Z0-9]{36}` (server_to_server_tokens/domain.rb:41-46).
pub fn matches_pattern(token: &str) -> bool {
    token
        .strip_prefix(TOKEN_PREFIX)
        .is_some_and(|rest| rest.len() == 36 && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// `validate_token_checksum` (authentication_token.rb:68-78).
pub fn valid_checksum(token: &str) -> bool {
    if !matches_pattern(token) {
        return false;
    }
    let body = &token[TOKEN_PREFIX.len()..token.len() - TOKEN_CHECKSUM_LENGTH];
    token[token.len() - TOKEN_CHECKSUM_LENGTH..] == checksum(body)
}

/// `hash_token`: `Digest::SHA256.base64digest` (authentication_token.rb:59-61).
pub fn hash_token(token: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(Sha256::digest(token.as_bytes()))
}

/// `SecureRandom.alphanumeric(30)`, rejection-sampled from the OS RNG.
fn random_alphanumeric(len: usize) -> String {
    const ALNUM: &[u8; 62] = BASE62;
    let mut out = String::with_capacity(len);
    let mut buf = [0u8; 64];
    while out.len() < len {
        getrandom::fill(&mut buf).expect("OS random source");
        for &b in &buf {
            // 248 = 62 * 4: unbiased.
            if b < 248 && out.len() < len {
                out.push(ALNUM[(b % 62) as usize] as char);
            }
        }
    }
    out
}

/// `generate_random_token_pair` (authentication_token.rb:112-116):
/// returns `(plaintext, hashed)`.
pub fn generate_token() -> (String, String) {
    let body = random_alphanumeric(TOKEN_RANDOM_LENGTH);
    let token = format!("{TOKEN_PREFIX}{body}{}", checksum(&body));
    let hashed = hash_token(&token);
    (token, hashed)
}

/// What a token may do: permissions over the target and a repository set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessGrant {
    pub installation_id: InstallationId,
    pub target: Account,
    pub permissions: Permissions,
    pub repositories: RepositorySelection,
    /// True for a downscoped (`ScopedIntegrationInstallation`) token.
    pub scoped: bool,
}

impl AccessGrant {
    /// The `repository_selection` response field (integrations.rb:792-794).
    pub fn repository_selection(&self) -> &'static str {
        self.repositories.as_str()
    }
}

/// A stored token. Only the hash is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallationToken {
    pub hashed_value: String,
    pub grant: AccessGrant,
    /// Unix seconds.
    pub expires_at: i64,
}

/// The parsed request body. `permissions` holds raw strings so the level
/// check runs here, in legacy order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenRequest {
    pub permissions: Option<Vec<(String, String)>>,
    /// `repository_ids` plus ids resolved from `repositories` names, as
    /// `fetch_repository_ids` builds them (integrations.rb:733-763).
    pub repository_ids: Vec<RepoId>,
}

/// Why `scoped_integration_installation` creation failed (`HUMAN_READABLE_REASONS`,
/// scoped_integration_installation/permissions.rb:17-30).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeDenied {
    PermissionsAdded,
    PermissionsUpgraded,
    RepositoriesNotAvailableToTarget,
    InvalidAction,
    NotInstalledOnAll,
    NotInstalledOnSelected,
    MissingRepositories,
    SuspendedParent,
}

impl ScopeDenied {
    pub fn message(self) -> &'static str {
        match self {
            ScopeDenied::PermissionsAdded => "The permissions requested are not granted to this installation.",
            ScopeDenied::PermissionsUpgraded => "The level of access for permissions requested are not granted to this installation.",
            ScopeDenied::RepositoriesNotAvailableToTarget => "There is at least one repository that does not exist or is not accessible to the parent installation.",
            ScopeDenied::InvalidAction => "There is at least one permission action that is not supported. It should be one of: \"read\", \"write\" or \"admin\".",
            ScopeDenied::NotInstalledOnAll => "This installation is not installed on all repositories.",
            ScopeDenied::NotInstalledOnSelected => "This installation is not installed on selected repositories.",
            ScopeDenied::MissingRepositories => "No repositories were provided.",
            ScopeDenied::SuspendedParent => "The parent installation is suspended.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenError {
    /// The JWT did not authenticate an app. 401.
    Unauthenticated(crate::jwt::JwtError),
    /// No installation of this app with that id. 404.
    InstallationNotFound,
    /// `INVALID_PERMISSIONS_ACTIONS_MSG` (integrations.rb:16). 422.
    InvalidPermissionActions,
    /// A repository name did not resolve (integrations.rb:753-755). 422.
    RepositoryNamesNotFound,
    /// `INSTALLATION_SUSPENDED_MSG` (integrations.rb:12). 403.
    InstallationSuspended,
    /// Downscoping rejected. 422.
    Scope(ScopeDenied),
    /// `TOO_MANY_REPOSITORY_IDS_MSG` (creator.rb:14). 422.
    TooManyRepositories,
    Storage(gitvault_core::StorageError),
}

impl TokenError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            TokenError::Unauthenticated(_) => ErrorKind::Client,
            TokenError::InstallationNotFound => ErrorKind::NotFound,
            TokenError::Storage(gitvault_core::StorageError::Conflict { .. }) => ErrorKind::Conflict,
            TokenError::Storage(
                gitvault_core::StorageError::Deadlock | gitvault_core::StorageError::Unavailable,
            ) => ErrorKind::Retryable,
            TokenError::Storage(_) => ErrorKind::Internal,
            _ => ErrorKind::Client,
        }
    }

    /// The legacy HTTP status.
    pub fn status(&self) -> u16 {
        match self {
            TokenError::Unauthenticated(_) => 401,
            TokenError::InstallationNotFound => 404,
            TokenError::InstallationSuspended => 403,
            TokenError::Storage(_) => 500,
            _ => 422,
        }
    }

    pub fn message(&self) -> String {
        match self {
            TokenError::Unauthenticated(e) => e.message().to_owned(),
            TokenError::InstallationNotFound => "Not Found".into(),
            TokenError::InvalidPermissionActions | TokenError::Scope(ScopeDenied::InvalidAction) => {
                ScopeDenied::InvalidAction.message().into()
            }
            TokenError::RepositoryNamesNotFound => {
                ScopeDenied::RepositoriesNotAvailableToTarget.message().into()
            }
            TokenError::InstallationSuspended => "This installation has been suspended".into(),
            TokenError::Scope(s) => s.message().into(),
            TokenError::TooManyRepositories => format!(
                "Too many repositories for installation. Please supply up to {MAX_REPOSITORY_IDS} repositories using the `repositories` or `repository_ids` request attributes or try again later"
            ),
            TokenError::Storage(_) => "Server Error".into(),
        }
    }
}

/// Options that legacy keeps behind feature flags.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScopeOptions {
    /// `installations_max_repository_ids` / `installation_max_repositories_enforce_on_subset`.
    pub enforce_max_repository_ids: bool,
}

/// The permissions a grant actually carries for its target
/// (`create_record`, creator.rb:142-180): business resources on an
/// enterprise; repository resources on a user; repository and
/// organization resources on an organization. `organization_packages` is
/// dropped (creator.rb:270-272).
pub fn grantable_for_target(perms: &Permissions, target: AccountKind) -> Permissions {
    let mut out = match target {
        AccountKind::Business => permissions::filter(perms, ResourceGroup::Business),
        AccountKind::User => permissions::filter(perms, ResourceGroup::Repository),
        AccountKind::Organization => {
            let mut p = permissions::filter(perms, ResourceGroup::Repository);
            p.extend(permissions::filter(perms, ResourceGroup::Organization));
            p
        }
    };
    out.remove("organization_packages");
    out
}

/// The access of an installation's own (not downscoped) token.
pub fn installation_grant(installation: &Installation) -> AccessGrant {
    AccessGrant {
        installation_id: installation.id,
        target: installation.target,
        permissions: grantable_for_target(&installation.permissions, installation.target.kind),
        repositories: installation.repository_selection.clone(),
        scoped: false,
    }
}

/// Decides what a token request grants, applying every legacy rule.
/// `repo_owner` reports the owner of a repository, or `None` if it does not
/// exist; it decides whether an `All` installation reaches a repository.
///
/// Order (integrations.rb:161-205, creator.rb:33-79, permissions.rb:83-143):
/// 1. every requested level is `read`, `write` or `admin`;
/// 2. the installation is not suspended (403);
/// 3. a scoped token is made only if repository ids were given or the
///    requested permissions differ from the installation's;
/// 4. requested permissions (or, if empty, the installation's) may not add
///    a resource or raise a level;
/// 5. if any repository permission is requested, the repositories must be
///    reachable by the installation;
/// 6. the optional repository-count limit.
pub fn plan_token<F>(
    installation: &Installation,
    request: &TokenRequest,
    options: ScopeOptions,
    repo_owner: F,
) -> Result<AccessGrant, TokenError>
where
    F: Fn(RepoId) -> Option<Account>,
{
    // validate_access_token_request_payload!
    let requested: Option<Permissions> = match &request.permissions {
        None => None,
        Some(raw) if raw.is_empty() => Some(Permissions::new()),
        Some(raw) => Some(
            permissions::parse_map(raw.iter().map(|(r, l)| (r.as_str(), l.as_str())))
                .ok_or(TokenError::InvalidPermissionActions)?,
        ),
    };
    if installation.suspended() {
        return Err(TokenError::InstallationSuspended);
    }

    let repo_ids: BTreeSet<RepoId> = request.repository_ids.iter().copied().collect();
    let permissions_changed = requested
        .as_ref()
        .is_some_and(|r| PermissionsDiff::new(&installation.permissions, r).changed());
    if repo_ids.is_empty() && !permissions_changed {
        return Ok(installation_grant(installation));
    }

    // generate_scoped_token (integrations.rb:927-941).
    enum Repos {
        All,
        AllSelected,
        Ids(BTreeSet<RepoId>),
    }
    let repos = if repo_ids.is_empty() {
        if installation.repository_selection == RepositorySelection::All {
            Repos::All
        } else {
            Repos::AllSelected
        }
    } else {
        Repos::Ids(repo_ids)
    };

    // Creator#initialize: `permissions.present?` else the version defaults.
    let perms = match requested {
        Some(r) if !r.is_empty() => r,
        _ => installation.permissions.clone(),
    };

    // ScopedIntegrationInstallation::Permissions#can_create.
    if !perms.is_empty() {
        let diff = PermissionsDiff::new(&installation.permissions, &perms);
        if !diff.added.is_empty() {
            return Err(TokenError::Scope(ScopeDenied::PermissionsAdded));
        }
        if !diff.upgraded.is_empty() {
            return Err(TokenError::Scope(ScopeDenied::PermissionsUpgraded));
        }
        if !permissions::filter(&perms, ResourceGroup::Repository).is_empty() {
            match (&repos, &installation.repository_selection) {
                (Repos::All, RepositorySelection::All) => {}
                (Repos::All, _) => return Err(TokenError::Scope(ScopeDenied::NotInstalledOnAll)),
                (Repos::AllSelected, RepositorySelection::Selected(_)) => {}
                (Repos::AllSelected, _) => {
                    return Err(TokenError::Scope(ScopeDenied::NotInstalledOnSelected))
                }
                (Repos::Ids(ids), _) => {
                    let all_reachable = ids.iter().all(|id| {
                        repo_owner(*id).is_some_and(|owner| installation.covers_repository(*id, owner))
                    });
                    if !all_reachable {
                        return Err(TokenError::Scope(ScopeDenied::RepositoriesNotAvailableToTarget));
                    }
                }
            }
        }
    }

    // block_too_many_repos! (creator.rb:310-343).
    let repositories = match repos {
        Repos::All => RepositorySelection::All,
        Repos::AllSelected => installation.repository_selection.clone(),
        Repos::Ids(ids) => RepositorySelection::Selected(ids),
    };
    if let RepositorySelection::Selected(ids) = &repositories {
        if options.enforce_max_repository_ids && ids.len() > MAX_REPOSITORY_IDS {
            return Err(TokenError::TooManyRepositories);
        }
    }

    // valid_for_parent then target filtering (permissions.rb:72-81, creator.rb:263-273).
    let perms: Permissions = perms
        .into_iter()
        .filter(|(r, _)| installation.permissions.contains_key(r))
        .collect();
    Ok(AccessGrant {
        installation_id: installation.id,
        target: installation.target,
        permissions: grantable_for_target(&perms, installation.target.kind),
        repositories,
        scoped: true,
    })
}

/// Issues a token for a grant: `(plaintext, stored record)`.
pub fn issue(grant: AccessGrant, now: i64) -> (String, InstallationToken) {
    let (plain, hashed_value) = generate_token();
    let record = InstallationToken { hashed_value, grant, expires_at: now + TOKEN_LIFETIME_SECS };
    (plain, record)
}

/// A raw permission pair helper for callers and tests.
pub fn raw(perms: &[(&str, Level)]) -> Vec<(String, String)> {
    perms.iter().map(|(r, l)| (r.to_string(), l.as_str().to_string())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_format() {
        let (t, h) = generate_token();
        assert!(t.starts_with("ghs_"));
        assert_eq!(t.len(), 40);
        assert!(matches_pattern(&t));
        assert!(valid_checksum(&t));
        assert_eq!(h, hash_token(&t));
        let mut bad = t.clone();
        bad.replace_range(5..6, if &t[5..6] == "a" { "b" } else { "a" });
        assert!(!valid_checksum(&bad));
    }

    #[test]
    fn checksum_matches_ruby() {
        // Ruby: Zlib.crc32("hello") => 907060870; Base62.encode(_, min_length: 6) => "0zNvy2".
        assert_eq!(crc32(b"hello"), 907_060_870);
        assert_eq!(checksum("hello"), "0zNvy2");
        assert_eq!(base62(0, 6), "000000");
        assert_eq!(base62(61, 1), "z");
        assert_eq!(base62(62, 1), "10");
    }
}
