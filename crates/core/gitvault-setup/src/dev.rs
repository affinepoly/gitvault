//! Development seed (`setup --dev`): a development user with a fresh
//! personal access token, a sample organization and a sample repository with
//! a bare git repository on disk.
//!
//! Legacy seeds "monalisa" (db/seeds.rb:19-29) with a fixed, predetermined
//! token (db/seeds.rb:31-58). That token is NOT ported: each `--dev` run
//! generates a random classic PAT in the auth crate's format
//! (`gitvault_auth::format::generate_oauth`), stores only its hash, and
//! returns the raw value once for the caller to print. The token store has no
//! lookup by user, so a second `--dev` run issues another token (see the
//! crate gaps); everything else is unchanged on a second run.
//!
//! Scopes follow legacy (grantable top-level scopes, db/seeds.rb:36-37)
//! except `site_admin`, which legacy keeps on dotcom; a development token
//! does not need site admin. Expiry is one year (db/seeds.rb:52).

use std::path::{Path, PathBuf};
use std::process::Command;

use gitvault_auth::format::generate_oauth;
use gitvault_auth::scopes::{Visibility, SCOPES};
use gitvault_auth::{StoreError, StoredToken, TokenAccess, TokenKind, TokenStore};
use gitvault_core::RepoId;
use gitvault_orgs::OrgStore;
use gitvault_repos::model::{AccountKind, Repository, Visibility as RepoVisibility};
use gitvault_repos::store::{RepoStore, StoreError as RepoStoreError};
use gitvault_users::{Timestamp, UserId, UserStore};
use sha2::{Digest, Sha256};

use crate::accounts::{ensure_org, ensure_system_user, OrgAccountCreator};
use crate::env::DevAuthorization;
use crate::outcome::{Outcome, SetupError, StepReport};

/// db/seeds.rb:19-21.
pub const DEV_LOGIN: &str = "monalisa";
pub const DEV_EMAIL: &str = "octocat@gitvault.com";
pub const DEV_ORG: &str = "octo-org";
pub const DEV_REPO: &str = "hello-world";
const YEAR_SECS: u64 = 365 * 24 * 60 * 60;

/// The raw development token. `Debug` redacts it; print `raw` once.
pub struct DevToken {
    pub raw: String,
    pub last_eight: String,
}

impl std::fmt::Debug for DevToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DevToken").field("raw", &"[REDACTED]").field("last_eight", &self.last_eight).finish()
    }
}

pub struct DevSeed {
    pub reports: Vec<StepReport>,
    pub token: DevToken,
    pub user: UserId,
    pub repo: RepoId,
    pub bare_repo: PathBuf,
}

/// Grantable top-level scopes, without `site_admin`.
pub fn dev_token_scopes() -> Vec<String> {
    SCOPES
        .iter()
        .filter(|s| s.visibility == Visibility::Grantable && s.parent.is_none() && s.name != "site_admin")
        .map(|s| s.name.to_owned())
        .collect()
}

fn issue_token<T: TokenStore + ?Sized>(tokens: &T, user: UserId, now: u64) -> Result<DevToken, SetupError> {
    for _ in 0..3 {
        let new = generate_oauth(TokenKind::ClassicPat);
        // A 53-bit id derived from the random token: unique in practice; a
        // collision is a conflict and is retried with a new token.
        let digest = Sha256::digest(new.raw.as_bytes());
        let id = (u64::from_be_bytes(digest[..8].try_into().expect("8 bytes")) & ((1 << 53) - 1)).max(1);
        let stored = StoredToken {
            id,
            actor_id: user.0,
            kind: TokenKind::ClassicPat,
            hashed_token: new.hashed.clone(),
            token_last_eight: new.last_eight.clone(),
            access: TokenAccess::Scopes(dev_token_scopes()),
            expires_at: Some(now + YEAR_SECS),
            accessed_at: None,
            created_at: now,
            app_token_expiration_enabled: false,
        };
        match tokens.insert(stored) {
            Ok(()) => return Ok(DevToken { last_eight: new.last_eight.clone(), raw: new.raw }),
            Err(StoreError::Conflict) => continue,
            Err(StoreError::Unavailable) => return Err(SetupError::Storage(gitvault_core::StorageError::Unavailable)),
        }
    }
    Err(SetupError::Conflict("could not issue a unique development token".into()))
}

fn repo_err(e: RepoStoreError) -> SetupError {
    match e {
        RepoStoreError::NameTaken => SetupError::Storage(gitvault_core::StorageError::Conflict { table: "repositories" }),
        RepoStoreError::NotFound => SetupError::Invalid("repository not found".into()),
        RepoStoreError::Unavailable(m) => SetupError::Storage(gitvault_core::StorageError::Other(m)),
    }
}

/// `<git_root>/<repo_id>.git`, the layout `gitvault-git`'s `FlatLocator` reads.
pub fn bare_repo_path(git_root: &Path, repo: RepoId) -> PathBuf {
    git_root.join(format!("{}.git", repo.get()))
}

/// `git init --bare` unless the directory already holds a repository.
pub fn ensure_bare_repo(path: &Path, default_branch: &str) -> Result<bool, SetupError> {
    if path.join("HEAD").is_file() {
        return Ok(false);
    }
    let status = Command::new("git")
        .args(["init", "--bare", "-q"])
        .arg(format!("--initial-branch={default_branch}"))
        .arg(path)
        .status()
        .map_err(|e| SetupError::Io(format!("running git: {e}")))?;
    if !status.success() {
        return Err(SetupError::Io(format!("git init --bare {} failed", path.display())));
    }
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
pub async fn seed_dev<U, O, C, T, R>(
    _auth: &DevAuthorization,
    users: &U,
    orgs: &O,
    creator: &C,
    tokens: &T,
    repos: &R,
    git_root: &Path,
    now: Timestamp,
) -> Result<DevSeed, SetupError>
where
    U: UserStore + Sync,
    O: OrgStore + Sync,
    C: OrgAccountCreator,
    T: TokenStore + ?Sized,
    R: RepoStore,
{
    let mut reports = Vec::new();
    let (user, r) = ensure_system_user(users, "dev user", DEV_LOGIN, DEV_EMAIL).await?;
    reports.push(r);

    let now_secs = u64::try_from(now.0).unwrap_or(0);
    let token = issue_token(tokens, user.id, now_secs)?;
    reports.push(StepReport::new(
        "dev token",
        Outcome::Created,
        format!("classic PAT for @{DEV_LOGIN} ending in {}, expires in one year", token.last_eight),
    ));

    let (org_id, r) = ensure_org(users, orgs, creator, "dev org", DEV_ORG, user.id).await?;
    reports.push(r);

    let (repo, created) = match repos.find_by_name(org_id, DEV_REPO).await.map_err(repo_err)? {
        Some(r) => (r, false),
        None => {
            let id = repos.allocate_id().await.map_err(repo_err)?;
            let network_id = repos.allocate_network().await.map_err(repo_err)?;
            let repo = Repository {
                id,
                owner_id: org_id,
                owner_login: DEV_ORG.into(),
                owner_kind: AccountKind::Organization,
                name: DEV_REPO.into(),
                description: Some("Sample repository created by gitvault-admin setup --dev".into()),
                homepage: None,
                visibility: RepoVisibility::Public,
                archived: false,
                locked: false,
                default_branch: "main".into(),
                parent_id: None,
                network_id,
                active: true,
                is_template: false,
                has_issues: true,
                has_projects: true,
                has_wiki: true,
                created_at: now.0,
                updated_at: now.0,
                pushed_at: None,
            };
            repos.insert(repo.clone()).await.map_err(repo_err)?;
            (repo, true)
        }
    };
    let bare = bare_repo_path(git_root, repo.id);
    let initialised = ensure_bare_repo(&bare, &repo.default_branch)?;
    let outcome = match (created, initialised) {
        (true, _) => Outcome::Created,
        (false, true) => Outcome::Updated,
        (false, false) => Outcome::Unchanged,
    };
    reports.push(StepReport::new(
        "dev repository",
        outcome,
        format!("{DEV_ORG}/{DEV_REPO} (id {}) at {}", repo.id, bare.display()),
    ));
    Ok(DevSeed { reports, token, user: user.id, repo: repo.id, bare_repo: bare })
}
