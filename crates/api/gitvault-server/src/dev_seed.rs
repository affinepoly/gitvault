//! Development seed, enabled only by `GITVAULT_DEV_SEED_TOKEN_FILE`.
//!
//! Creates:
//! - user `dev` (id 1) and the public repository `dev/hello` (id 1), backed
//!   by a bare git repository with one commit on `main`;
//! - a classic personal access token for `dev` with every scope a classic
//!   token can be granted (`gitvault_auth::scopes::all_classic_pat_scopes`);
//! - organization `devorg` (id 2), owned by `dev`, with team `Core` (`dev`
//!   a member);
//! - in `dev/hello`: label `bug`, two issues (the first labelled `bug`, with
//!   one comment), branch `feature` one commit ahead of `main`, an open pull
//!   request `feature` -> `main`, and release `v0.1.0` on `main`.
//!
//! The token is freshly generated on every start and written once, with
//! owner-only permissions, to the configured file, which must not exist
//! yet. Only its hash is kept in the token store. Nothing here runs unless
//! that setting is present.
//!
//! On MySQL (`GITVAULT_MYSQL_URL_FILE`) the seed runs only on an empty
//! database (no `users` row; the server checks before calling [`seed`]),
//! so a restart neither duplicates the data nor rewrites the token file.
//! The ids above are then the first ones the tables hand out: the user is
//! created through the users store and the repository id is allocated,
//! and either differing is an error. The release is left out there,
//! because releases are still in memory and would not survive the restart
//! that the issues and the pull request do; its tag `v0.1.0` (in git) is
//! created alone.
//!
//! Accounts, the repository row, the token and the organization and team
//! go straight into the domain stores: no endpoint creates them. Everything
//! else goes through the endpoints, in process, as `dev` with that token
//! (`gitvault_app::seeding_app`, which accepts writes before the server
//! binds whatever `GITVAULT_ALLOW_EPHEMERAL_WRITES` says), so the domain
//! services, events, search index and git writes are those of real
//! requests.
//!
//! The bare repository is created with the git CLI directly: no endpoint
//! creates a repository's first commit. That commit is authored as `dev`
//! with the identity commits made through the endpoints get
//! (`gitvault_app::identity`: the login and the noreply address), so commit
//! bodies link it to the account. It never touches an existing
//! repository, and the endpoint steps skip what an existing repository
//! already has (the `feature` branch, the `v0.1.0` tag).

use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_app::identity::Identities;
use gitvault_app::Full;
use gitvault_auth::format::{generate_oauth, TokenKind};
use gitvault_auth::token::{StoredToken, TokenAccess};
use gitvault_auth::TokenStore;
use gitvault_authz::OrgRole;
use gitvault_core::ids::RepoId;
use gitvault_git::FlatLocator;
use gitvault_orgs::{OrgId, OrgStore, Organization, Team, TeamId, UserId};
use gitvault_repos::model::{Account, NetworkId, Repository, Visibility};
use gitvault_repos::store::RepoStore;
use gitvault_users::{AccountType, NewUser, UserStore};

pub const DEV_USER_ID: u64 = 1;
pub const DEV_USER_LOGIN: &str = "dev";
pub const DEV_REPO_ID: u64 = 1;
pub const DEV_REPO_NAME: &str = "hello";
pub const DEV_ORG_ID: u64 = 2;
pub const DEV_ORG_LOGIN: &str = "devorg";
pub const DEV_TEAM_ID: u64 = 1;
pub const DEV_TEAM_NAME: &str = "Core";

/// Seeds the stores and writes the token to `token_file`.
///
/// # Parameters:
/// - `full`: the application state.
/// - `locator`: where the bare repositories live.
/// - `token_file`: the file the token is written to; it must not exist.
/// - `now`: Unix seconds, the accounts' creation time.
///
/// # Note
/// On MySQL, call it only on an empty database (see the module docs).
///
/// # Returns
/// Ok() when everything was created, Err() and a message otherwise.
///
/// # Errors
/// When a store or an endpoint refuses a step, the ids differ from the
/// expected ones on MySQL, or the token file cannot be created.
pub async fn seed(full: &Arc<Full>, locator: &FlatLocator, token_file: &Path, now: u64) -> Result<(), String> {
    let core = &full.core;
    let mysql = core.users.is_some();
    let repo_id = RepoId::new(DEV_REPO_ID).ok_or("invalid repository id")?;
    let user = Account::user(DEV_USER_ID, DEV_USER_LOGIN).created(now as i64);
    if let Some(users) = &core.users {
        let new = NewUser { login: DEV_USER_LOGIN.into(), account_type: AccountType::User, enterprise_managed: false };
        let created = users.create_user(&new).await.map_err(|e| format!("cannot create {DEV_USER_LOGIN}: {e:?}"))?;
        if created.id.0 != DEV_USER_ID {
            return Err(format!("{DEV_USER_LOGIN} got id {}, not {DEV_USER_ID}: the database is not empty", created.id.0));
        }
        let allocated = core.repos.allocate_id().await.map_err(|e| format!("cannot allocate a repository id: {e:?}"))?;
        if allocated != repo_id {
            return Err(format!("the repository got id {allocated:?}, not {DEV_REPO_ID}: the database is not empty"));
        }
        // `insert` claims an allocated network (its root on first use).
        let network = core.repos.allocate_network().await.map_err(|e| format!("cannot allocate a network: {e:?}"))?;
        if network != NetworkId(DEV_REPO_ID) {
            return Err(format!("the network got id {network:?}, not {DEV_REPO_ID}: the database is not empty"));
        }
    }
    core.accounts.insert(user.clone());
    let author = Identities::of(full).git_author(DEV_USER_ID).ok_or("no development user")?;
    ensure_bare_repo(&locator.path_for(repo_id), &author)?;
    core.repos.put(Repository {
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
    // `put` reports a store failure on stderr only.
    if !matches!(core.repos.get(repo_id).await, Ok(Some(_))) {
        return Err(format!("the repository row {DEV_USER_LOGIN}/{DEV_REPO_NAME} was not stored"));
    }

    let token = generate_oauth(TokenKind::ClassicPat);
    core.tokens
        .store()
        .insert(StoredToken {
            id: 1,
            actor_id: DEV_USER_ID,
            kind: TokenKind::ClassicPat,
            hashed_token: token.hashed.clone(),
            token_last_eight: token.last_eight.clone(),
            access: TokenAccess::Scopes(gitvault_auth::scopes::all_classic_pat_scopes()),
            expires_at: None,
            accessed_at: None,
            created_at: now,
            app_token_expiration_enabled: false,
        })
        .map_err(|_| "could not store the development token".to_string())?;
    write_token(token_file, &token.raw)?;

    seed_org(full, now).await?;
    seed_repository(full, &token.raw, mysql).await
}

/// The development user's verified email (for password reset).
pub const DEV_USER_EMAIL: &str = "dev@example.invalid";

/// Gives the development user a random password, written to
/// `password_file` (mode 0600, must not exist), and a verified email.
pub async fn seed_password(full: &Arc<Full>, password_file: &Path) -> Result<(), String> {
    use gitvault_users::{EmailId, EmailRole, EmailState, UserEmail, UserStore};
    let password = gitvault_signin::secret::SecretToken::generate().raw;
    full.signin.set_password(DEV_USER_ID, &password).await.map_err(|_| "could not store the development password".to_string())?;
    let mut email = UserEmail::new(EmailId(0), gitvault_users::UserId(DEV_USER_ID), DEV_USER_EMAIL);
    email.state = EmailState::Verified;
    email.roles.insert(EmailRole::Primary);
    full.people.accounts.users.store.add_email(&email).await.map_err(|_| "could not store the development email".to_string())?;
    write_token(password_file, &password)
}

/// `create_new` with mode 0600: an existing file is an error, never
/// overwritten.
fn write_token(token_file: &Path, raw: &str) -> Result<(), String> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(token_file)
        .map_err(|e| format!("cannot create {}: {e}", token_file.display()))?;
    writeln!(f, "{raw}").map_err(|e| format!("cannot write {}: {e}", token_file.display()))
}

/// `devorg`, owned by `dev`, with team `Core`.
async fn seed_org(full: &Full, now: u64) -> Result<(), String> {
    let core = &full.core;
    core.accounts.insert(Account::org(DEV_ORG_ID, DEV_ORG_LOGIN).created(now as i64));
    core.orgs
        .create_org(&Organization::new(OrgId(DEV_ORG_ID), DEV_ORG_LOGIN, UserId(DEV_USER_ID)))
        .await
        .map_err(|e| format!("cannot create {DEV_ORG_LOGIN}: {e:?}"))?;
    core.abilities.set_org_role(DEV_USER_ID, DEV_ORG_ID, OrgRole::Owner);
    let mut team = Team::new(TeamId(DEV_TEAM_ID), OrgId(DEV_ORG_ID), DEV_TEAM_NAME);
    team.assign_slug(false, &[]);
    core.orgs.create_team(team).await.map_err(|e| format!("cannot create team {DEV_TEAM_NAME}: {e:?}"))?;
    core.abilities.add_team_member(DEV_TEAM_ID, DEV_USER_ID);
    Ok(())
}

/// Labels, issues, a comment, a branch, a pull request and a release in
/// `dev/hello`, through the endpoints.
async fn seed_repository(full: &Arc<Full>, token: &str, mysql: bool) -> Result<(), String> {
    let api = Api { app: gitvault_app::seeding_app(full.clone()), token };
    let repo = format!("/repos/{DEV_USER_LOGIN}/{DEV_REPO_NAME}");

    api.call(
        "POST",
        &format!("{repo}/labels"),
        json!({"name": "bug", "color": "d73a4a", "description": "Something isn't working"}),
    )
    .await?;
    let first = api
        .call(
            "POST",
            &format!("{repo}/issues"),
            json!({
                "title": "README does not say how to run the server",
                "body": "The README should list the environment variables `gitvault-server` reads.",
                "labels": ["bug"],
            }),
        )
        .await?;
    let number = first["number"].as_u64().ok_or("issue without a number")?;
    api.call(
        "POST",
        &format!("{repo}/issues/{number}/comments"),
        json!({"body": "`GITVAULT_API_BASE` and `GITVAULT_GIT_ROOT` are the required ones."}),
    )
    .await?;
    api.call(
        "POST",
        &format!("{repo}/issues"),
        json!({"title": "Add a contributing guide", "body": "Explain how to propose changes."}),
    )
    .await?;

    // `feature`: one commit ahead of `main`, unless the repository has it.
    if api.get(&format!("{repo}/branches/feature")).await?.is_none() {
        let main = api.get(&format!("{repo}/branches/main")).await?.ok_or("no main branch")?;
        let sha = main["commit"]["sha"].as_str().ok_or("main without a commit")?.to_owned();
        api.call("POST", &format!("{repo}/git/refs"), json!({"ref": "refs/heads/feature", "sha": sha})).await?;
        api.call(
            "PUT",
            &format!("{repo}/contents/CONTRIBUTING.md"),
            json!({
                "message": "Add a contributing guide",
                // "# Contributing\n\nOpen an issue first, then a pull request against main.\n"
                "content": "IyBDb250cmlidXRpbmcKCk9wZW4gYW4gaXNzdWUgZmlyc3QsIHRoZW4gYSBwdWxsIHJlcXVlc3QgYWdhaW5zdCBtYWluLgo=",
                "branch": "feature",
            }),
        )
        .await?;
    }
    api.call(
        "POST",
        &format!("{repo}/pulls"),
        json!({
            "title": "Add a contributing guide",
            "head": "feature",
            "base": "main",
            "body": "Closes #2.",
        }),
    )
    .await?;
    if mysql {
        // Releases are in memory (see the module docs); the tag lives in
        // git, so it is created alone.
        let main = api.get(&format!("{repo}/git/ref/heads/main")).await?.ok_or("main is missing")?;
        let sha = main["object"]["sha"].as_str().ok_or("main has no sha")?.to_owned();
        api.call("POST", &format!("{repo}/git/refs"), json!({ "ref": "refs/tags/v0.1.0", "sha": sha })).await?;
        return Ok(());
    }

    api.call(
        "POST",
        &format!("{repo}/releases"),
        json!({
            "tag_name": "v0.1.0",
            "target_commitish": "main",
            "name": "v0.1.0",
            "body": "The first development release.",
        }),
    )
    .await?;
    Ok(())
}

/// The seeding router, called as `dev`.
struct Api<'a> {
    app: axum::Router,
    token: &'a str,
}

impl Api<'_> {
    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> Result<(StatusCode, Value), String> {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("token {}", self.token))
            .header("x-client-ip", "127.0.0.1")
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .map_err(|e| format!("{method} {path}: {e}"))?;
        let res = self.app.clone().oneshot(req).await.map_err(|e| format!("{method} {path}: {e}"))?;
        let status = res.status();
        let bytes = res.into_body().collect().await.map_err(|e| format!("{method} {path}: {e}"))?.to_bytes();
        Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
    }

    /// A write that must succeed; the response body.
    async fn call(&self, method: &str, path: &str, body: Value) -> Result<Value, String> {
        let (status, res) = self.send(method, path, Some(body)).await?;
        if !status.is_success() {
            return Err(format!("{method} {path}: {status} {res}"));
        }
        Ok(res)
    }

    /// A read; `None` on 404.
    async fn get(&self, path: &str) -> Result<Option<Value>, String> {
        match self.send("GET", path, None).await? {
            (StatusCode::NOT_FOUND, _) => Ok(None),
            (s, res) if s.is_success() => Ok(Some(res)),
            (s, res) => Err(format!("GET {path}: {s} {res}")),
        }
    }
}

/// Creates `dir` as a bare repository with one commit on `main`, unless it
/// already exists (an existing repository is left untouched).
fn ensure_bare_repo(dir: &Path, author: &(String, String)) -> Result<(), String> {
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
    let blob = git(dir, author, &["hash-object", "-w", "--stdin"], readme)?;
    let tree = git(dir, author, &["mktree"], &format!("100644 blob {blob}\tREADME.md\n"))?;
    let commit = git(dir, author, &["commit-tree", &tree, "-m", "Initial commit"], "")?;
    git(dir, author, &["update-ref", "refs/heads/main", &commit], "")?;
    Ok(())
}

/// `git --git-dir <dir> <args>`, as `(name, email)` for author and committer.
fn git(dir: &Path, (name, email): &(String, String), args: &[&str], stdin: &str) -> Result<String, String> {
    let mut child = Command::new("git")
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", name)
        .env("GIT_AUTHOR_EMAIL", email)
        .env("GIT_COMMITTER_NAME", name)
        .env("GIT_COMMITTER_EMAIL", email)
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

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_api::app::{AppConfig, AppState};
    use gitvault_app::AnyHooks;
    use gitvault_git::GitCli;

    fn full(root: &Path) -> Arc<Full> {
        let locator = FlatLocator::new(root);
        let core = AppState::new(
            GitCli::new(locator),
            AnyHooks::default(),
            AppConfig {
                api_base: "https://api.gitvault.test".into(),
                docs_base: "https://docs.gitvault.test".into(),
                web_base: "https://gitvault.test".into(),
                avatars_base: "https://avatars.gitvault.test".into(),
            },
        );
        Arc::new(Full::new(core))
    }

    /// The seed, then reads through the served router (writes refused) as
    /// `dev`; a second seed into the same git root (a restart) also works.
    #[tokio::test]
    async fn seeds_the_sample_data_and_writes_the_token_once() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("git");
        std::fs::create_dir(&root).unwrap();
        let file = tmp.path().join("token");
        let f = full(&root);
        seed(&f, &FlatLocator::new(&root), &file, 1_700_000_000).await.unwrap();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let token = std::fs::read_to_string(&file).unwrap().trim().to_owned();

        let api = Api { app: gitvault_app::app(f.clone()), token: &token };
        let get = |p: &'static str| {
            let api = &api;
            async move { api.get(p).await.unwrap().unwrap_or_else(|| panic!("{p}: 404")) }
        };
        let issues = get("/repos/dev/hello/issues?state=all").await;
        let titles: Vec<&str> = issues.as_array().unwrap().iter().filter_map(|i| i["title"].as_str()).collect();
        assert!(titles.contains(&"README does not say how to run the server"), "{issues}");
        assert!(titles.contains(&"Add a contributing guide"), "{issues}");
        let first = get("/repos/dev/hello/issues/1").await;
        assert_eq!(first["labels"][0]["name"], "bug", "{first}");
        assert_eq!(first["comments"], 1, "{first}");
        assert_eq!(first["author_association"], "OWNER", "{first}");
        let comments = get("/repos/dev/hello/issues/1/comments").await;
        assert_eq!(comments.as_array().unwrap().len(), 1, "{comments}");
        let pulls = get("/repos/dev/hello/pulls").await;
        assert_eq!(pulls[0]["head"]["ref"], "feature", "{pulls}");
        assert_eq!(pulls[0]["state"], "open", "{pulls}");
        // Commits name `dev`: the initial one and the one the contents
        // endpoint made on `feature`, in the pull request's commits too.
        let commits = get("/repos/dev/hello/commits?sha=feature").await;
        let commits = commits.as_array().unwrap();
        assert_eq!(commits.len(), 2, "{commits:?}");
        for c in commits {
            assert_eq!(c["author"]["login"], "dev", "{c}");
            assert_eq!(c["commit"]["author"]["email"], "1+dev@users.noreply.gitvault.test", "{c}");
        }
        let pr_commits = api.get(&format!("/repos/dev/hello/pulls/{}/commits", pulls[0]["number"])).await.unwrap().unwrap();
        assert_eq!(pr_commits[0]["author"]["login"], "dev", "{pr_commits}");
        // The dashboard's searches find what the seed wrote (indexed from
        // the outbox while seeding).
        let found = get("/search/issues?q=is%3Apr+is%3Aopen+author%3Adev").await;
        assert_eq!(found["total_count"], 1, "{found}");
        assert_eq!(found["items"][0]["number"], pulls[0]["number"], "{found}");
        assert_eq!(found["items"][0]["pull_request"]["url"], pulls[0]["url"], "{found}");
        let found = get("/search/issues?q=is%3Aissue+is%3Aopen+author%3Adev+label%3Abug").await;
        assert_eq!(found["total_count"], 1, "{found}");
        assert_eq!(found["items"][0]["title"], "README does not say how to run the server", "{found}");
        let release = get("/repos/dev/hello/releases/latest").await;
        assert_eq!(release["tag_name"], "v0.1.0", "{release}");
        let org = get("/orgs/devorg").await;
        assert_eq!(org["login"], "devorg", "{org}");
        // The token carries the account scopes of a full classic token: the
        // private views of the user and of the organization it owns.
        let me = get("/user").await;
        assert_eq!(me["user_view_type"], "private", "{me}");
        assert_eq!(org["billing_email"], serde_json::Value::Null, "{org}");
        assert!(org.get("total_private_repos").is_some(), "{org}");
        let members = get("/orgs/devorg/members").await;
        assert_eq!(members[0]["login"], "dev", "{members}");
        get("/user/emails").await;
        // The seed time, not the epoch (1_700_000_000 is 2023-11-14T22:13:20Z).
        assert_eq!(org["created_at"], "2023-11-14T22:13:20Z", "{org}");
        assert_eq!(org["updated_at"], "2023-11-14T22:13:20Z", "{org}");
        for path in ["/users/dev", "/user"] {
            let user = get(path).await;
            assert_eq!(user["created_at"], "2023-11-14T22:13:20Z", "{path}: {user}");
            assert_eq!(user["updated_at"], "2023-11-14T22:13:20Z", "{path}: {user}");
        }
        let team = f.core.orgs.get_team(TeamId(DEV_TEAM_ID)).await;
        assert_eq!(team.unwrap().slug, "core");
        // The served router still refuses writes.
        let (status, _) = api.send("POST", "/repos/dev/hello/issues", Some(json!({"title": "x"}))).await.unwrap();
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);

        // The token file is never overwritten.
        let again = full(&root);
        let err = seed(&again, &FlatLocator::new(&root), &file, 1_700_000_000).await.unwrap_err();
        assert!(err.contains("cannot create"), "{err}");
        // A restart over the same git root (new token file) seeds again.
        let file2 = tmp.path().join("token2");
        seed(&full(&root), &FlatLocator::new(&root), &file2, 1_700_000_000).await.unwrap();
    }
}
