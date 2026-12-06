//! Development seed, enabled only by `GITVAULT_DEV_SEED_TOKEN_FILE`.
//!
//! Creates one user (`dev`), one public repository (`dev/hello`, id 1) backed
//! by a bare git repository with a single commit, and a classic personal
//! access token with the `repo` scope. The token is freshly generated on every
//! start and written once to the configured file with owner-only
//! permissions; only its hash is kept in the token store. Nothing here runs
//! unless that setting is present.
//!
//! The bare repository is created with the git CLI directly because the git
//! adapter has no object-write API yet; this is development scaffolding, not
//! a write path, and it never touches an existing repository.

use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use gitvault_api::app::AppState;
use gitvault_auth::format::{generate_oauth, TokenKind};
use gitvault_auth::token::{StoredToken, TokenAccess};
use gitvault_auth::TokenStore;
use gitvault_core::ids::RepoId;
use gitvault_git::FlatLocator;
use gitvault_repos::model::{Account, NetworkId, Repository, Visibility};

pub const DEV_USER_ID: u64 = 1;
pub const DEV_USER_LOGIN: &str = "dev";
pub const DEV_REPO_ID: u64 = 1;
pub const DEV_REPO_NAME: &str = "hello";

/// Seeds the in-memory stores and writes the token to `token_file`.
pub fn seed<G, H>(state: &AppState<G, H>, locator: &FlatLocator, token_file: &Path, now: u64) -> Result<(), String> {
    let repo_id = RepoId::new(DEV_REPO_ID).ok_or("invalid repository id")?;
    ensure_bare_repo(&locator.path_for(repo_id))?;

    let user = Account::user(DEV_USER_ID, DEV_USER_LOGIN);
    state.accounts.insert(user.clone());
    state.repos.put(Repository {
        id: repo_id,
        owner_id: user.id,
        owner_login: user.login.clone(),
        owner_kind: user.kind,
        name: DEV_REPO_NAME.into(),
        description: Some("Development sample repository".into()),
        homepage: None,
        visibility: Visibility::Public,
        archived: false,
        locked: false,
        default_branch: "main".into(),
        parent_id: None,
        network_id: NetworkId(DEV_REPO_ID),
        active: true,
        is_template: false,
        has_issues: true,
        has_projects: true,
        has_wiki: true,
        created_at: now as _,
        updated_at: now as _,
        pushed_at: None,
    });

    let token = generate_oauth(TokenKind::ClassicPat);
    state
        .tokens
        .store()
        .insert(StoredToken {
            id: 1,
            actor_id: DEV_USER_ID,
            kind: TokenKind::ClassicPat,
            hashed_token: token.hashed.clone(),
            token_last_eight: token.last_eight.clone(),
            access: TokenAccess::Scopes(vec!["repo".into()]),
            expires_at: None,
            accessed_at: None,
            created_at: now,
            app_token_expiration_enabled: false,
        })
        .map_err(|_| "could not store the development token".to_string())?;

    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(token_file)
        .map_err(|e| format!("cannot create {}: {e}", token_file.display()))?;
    writeln!(f, "{}", token.raw).map_err(|e| format!("cannot write {}: {e}", token_file.display()))?;
    Ok(())
}

/// Creates `dir` as a bare repository with one commit on `main`, unless it
/// already exists (an existing repository is left untouched).
fn ensure_bare_repo(dir: &Path) -> Result<(), String> {
    if dir.exists() {
        return Ok(());
    }
    let status = Command::new("git")
        .args(["init", "--bare", "-q", "--initial-branch=main"])
        .arg(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !status.success() {
        return Err("git init failed".into());
    }
    let readme = "# hello\n\nDevelopment sample repository created by gitvault-server.\n";
    let blob = git(dir, &["hash-object", "-w", "--stdin"], readme)?;
    let tree = git(dir, &["mktree"], &format!("100644 blob {blob}\tREADME.md\n"))?;
    let commit = git(dir, &["commit-tree", &tree, "-m", "Initial commit"], "")?;
    git(dir, &["update-ref", "refs/heads/main", &commit], "")?;
    Ok(())
}

fn git(dir: &Path, args: &[&str], stdin: &str) -> Result<String, String> {
    let mut child = Command::new("git")
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "GitVault Dev")
        .env("GIT_AUTHOR_EMAIL", "dev@example.invalid")
        .env("GIT_COMMITTER_NAME", "GitVault Dev")
        .env("GIT_COMMITTER_EMAIL", "dev@example.invalid")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot run git: {e}"))?;
    child
        .stdin
        .take()
        .ok_or("no stdin")?
        .write_all(stdin.as_bytes())
        .map_err(|e| format!("git stdin: {e}"))?;
    let out = child.wait_with_output().map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {} failed", args.first().copied().unwrap_or("")));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
