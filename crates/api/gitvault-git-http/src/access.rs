//! Who is pushing or fetching, and may they.
//!
//! Legacy: babeld forwards the Basic credentials of every git request to
//! gitauth (`lib/github/repo_permissions.rb#handle_request`), which runs the
//! authentication pipeline (`lib/git_auth/pipeline.rb`; for HTTP the
//! `RequestCredentials` method with `Api::RequestCredentials
//! #initialize_token_from_login_or_password`) and then
//! `GitAuth::Authorization#check`. A failure status becomes a message
//! (`GitAuth::Failure#message`) and an HTTP status (401 for `:auth_error`,
//! 403 otherwise).
//!
//! Status codes seen by the git client:
//!
//! - bad credentials, or a password that is not a token: 401 with the
//!   `:auth_error` message and a `WWW-Authenticate: Basic` challenge;
//! - anonymous request that needs credentials (private or missing
//!   repository, any anonymous push): 401 with the challenge, so git asks
//!   for credentials as it does against the legacy front end;
//! - authenticated, repository not visible (`:missing`,
//!   `:unauthorized_access_to_private_repository`): 404 "Repository not
//!   found." (git then reports "repository not found");
//! - every other denial: 403 with the legacy message;
//! - credential store outage: 503 (fundamental 07: never a 401).
//!
//! Suspended accounts are refused ([`crate::RepoGate`]); deploy keys act
//! through [`DeployKeyGrant`] (the SSH transport authenticates them).
//!
//! Not ported (no data in the rewrite yet): private mode, email
//! verification, spammy / DMCA / country-blocked repositories, IP allow
//! lists, SAML, OAuth app policies, fork maintainers, temporary clone
//! tokens.

use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;

use gitvault_auth::format::looks_like_token;
use gitvault_core::auth::{Action, AuthError, Authenticator, Authorizer, Decision, Principal};

use crate::GitRepo;

/// `WWW-Authenticate` sent with every 401 (`authenticated_system.rb`).
pub const CHALLENGE: &str = "Basic realm=\"GitVault\"";

/// `GitAuth::Failure` for `:auth_error` when password auth is not supported.
pub const AUTH_ERROR: &str = "Invalid username or token. Password authentication is not supported for Git operations.";
pub const REPOSITORY_NOT_FOUND: &str = "Repository not found.";
pub const NO_ANONYMOUS_WRITES: &str = "No anonymous write access.";
pub const WRITE_ACCESS_NOT_GRANTED: &str = "Write access to repository not granted.";
pub const ARCHIVED: &str = "This repository was archived so it is read-only.";

/// What the request wants to do (gitauth `action`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitAction {
    Read,
    Write,
}

/// The credentials of a git request.
#[derive(Clone, PartialEq, Eq)]
pub enum Credentials {
    None,
    Token(String),
    /// A login and password that is not a token: password authentication,
    /// which git operations do not support.
    Password,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Credentials::None => f.write_str("None"),
            Credentials::Token(_) => f.write_str("Token([REDACTED])"),
            Credentials::Password => f.write_str("Password"),
        }
    }
}

/// `OAUTH_BASIC_PASSWORD = /^(x-oauth-basic)?$/`.
fn is_oauth_basic_password(p: &str) -> bool {
    p.is_empty() || p == "x-oauth-basic"
}

/// Basic credentials, as `initialize_token_from_login_or_password` reads
/// them: the token as the login with an empty or `x-oauth-basic` password,
/// or the token as the password. Any other scheme or an undecodable header
/// is treated as a failed login.
pub fn parse_credentials(headers: &HeaderMap) -> Credentials {
    let Some(raw) = headers.get(header::AUTHORIZATION) else { return Credentials::None };
    let Ok(raw) = raw.to_str() else { return Credentials::Password };
    let (scheme, params) = raw.split_once(' ').unwrap_or((raw, ""));
    if !scheme.eq_ignore_ascii_case("basic") {
        return Credentials::Password;
    }
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(params.trim()) else {
        return Credentials::Password;
    };
    let decoded = String::from_utf8_lossy(&decoded);
    let (login, password) = decoded.split_once(':').unwrap_or((&decoded, ""));
    if looks_like_token(login) && is_oauth_basic_password(password) {
        Credentials::Token(login.to_owned())
    } else if looks_like_token(password) {
        Credentials::Token(password.to_owned())
    } else {
        Credentials::Password
    }
}

/// A gitauth failure status that the HTTP layer reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// `:auth_error`.
    AuthError,
    /// The credential store could not answer.
    Unavailable,
    /// `:missing`, `:unauthorized_access_to_private_repository`.
    NotFound { anonymous: bool },
    /// `:no_anonymous_writes`.
    NoAnonymousWrites,
    /// `:locked`, with the message chosen by whether the member owns the repository.
    Locked { message: String },
    /// `:archived`.
    Archived,
    /// `:unauthorized_write_access_to_private_repository`.
    WriteAccessNotGranted,
    /// `:access_denied_to_user`.
    AccessDeniedToUser { message: String },
    /// `:suspended`: the account behind the credential is suspended.
    Suspended,
    /// `:read_only_key`: a push with a read-only deploy key.
    ReadOnlyKey,
    /// `:invalid_deploy_key`: a deploy key used on another repository.
    DeployKeyDenied { path: String },
    /// Every git slot is busy (the concurrency limit).
    Busy,
}

/// `GitAuth::Failure` for `:suspended` on an instance where suspended users
/// cannot reactivate themselves.
pub const SUSPENDED: &str = "Your account is suspended. Please check with your installation administrator.";
/// `GitAuth::Failure` for `:read_only_key`.
pub const READ_ONLY_KEY: &str = "The key you are authenticating with has been marked as read only.";
/// The answer when the concurrency limit is reached.
pub const BUSY: &str = "Too many git operations are in progress. Please try again later.";

impl Failure {
    pub fn status(&self) -> StatusCode {
        match self {
            Failure::AuthError | Failure::NoAnonymousWrites | Failure::NotFound { anonymous: true } => {
                StatusCode::UNAUTHORIZED
            }
            Failure::Unavailable | Failure::Busy => StatusCode::SERVICE_UNAVAILABLE,
            Failure::NotFound { anonymous: false } => StatusCode::NOT_FOUND,
            Failure::Locked { .. }
            | Failure::Archived
            | Failure::WriteAccessNotGranted
            | Failure::AccessDeniedToUser { .. }
            | Failure::Suspended
            | Failure::ReadOnlyKey
            | Failure::DeployKeyDenied { .. } => StatusCode::FORBIDDEN,
        }
    }

    /// The text shown to the git user.
    pub fn message(&self) -> String {
        match self {
            Failure::DeployKeyDenied { path } => format!("Permission to {path} denied to deploy key"),
            other => other.fixed_message().to_owned(),
        }
    }

    fn fixed_message(&self) -> &str {
        match self {
            Failure::Suspended => SUSPENDED,
            Failure::ReadOnlyKey => READ_ONLY_KEY,
            Failure::Busy => BUSY,
            Failure::DeployKeyDenied { .. } => "Permission denied to deploy key",
            Failure::AuthError => AUTH_ERROR,
            Failure::Unavailable => "Authentication is temporarily unavailable. Please try again later.",
            Failure::NotFound { .. } => REPOSITORY_NOT_FOUND,
            Failure::NoAnonymousWrites => NO_ANONYMOUS_WRITES,
            Failure::Locked { message } | Failure::AccessDeniedToUser { message } => message,
            Failure::Archived => ARCHIVED,
            Failure::WriteAccessNotGranted => WRITE_ACCESS_NOT_GRANTED,
        }
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let status = self.status();
        let mut body = self.message().to_owned();
        if !body.ends_with('\n') {
            body.push('\n');
        }
        let mut res = (status, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], body).into_response();
        if status == StatusCode::UNAUTHORIZED {
            res.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static(CHALLENGE));
        }
        res
    }
}

/// Authenticates the request's credentials.
pub fn authenticate<A: Authenticator>(authn: &A, creds: &Credentials) -> Result<Principal, Failure> {
    let token = match creds {
        Credentials::None => None,
        Credentials::Token(t) => Some(t.as_str()),
        Credentials::Password => return Err(Failure::AuthError),
    };
    authn.authenticate(token).map_err(|e| match e {
        AuthError::BadCredentials => Failure::AuthError,
        AuthError::Unavailable => Failure::Unavailable,
    })
}

/// `GitAuth::Authorization#check` for the statuses the rewrite has data
/// for, in legacy order. `login` is the member's display login; `web_base`
/// is `GitVault.url`.
pub fn check<Z: Authorizer>(
    authz: &Z,
    principal: &Principal,
    repo: Option<&GitRepo>,
    action: GitAction,
    login: Option<&str>,
    web_base: &str,
) -> Result<(), Failure> {
    let anonymous = matches!(principal, Principal::Anonymous);
    let Some(repo) = repo else { return Err(Failure::NotFound { anonymous }) };
    let id = repo.info.id;
    if anonymous {
        if action == GitAction::Write {
            return Err(if repo.public { Failure::NoAnonymousWrites } else { Failure::NotFound { anonymous } });
        }
        if !repo.public {
            return Err(Failure::NotFound { anonymous });
        }
        if repo.info.locked {
            return Err(locked(principal, repo, web_base));
        }
        return Ok(());
    }
    // `user_cannot_read_repository_contents?`: not found, whatever the action.
    if authz.decide(principal, Action::ReadRefs, id) != Decision::Allow {
        return Err(Failure::NotFound { anonymous });
    }
    if repo.info.locked {
        return Err(locked(principal, repo, web_base));
    }
    if action == GitAction::Write && repo.info.archived {
        return Err(Failure::Archived);
    }
    if action == GitAction::Read {
        // Public repositories are world readable, and the member can read.
        return Ok(());
    }
    if authz.decide(principal, Action::WriteRef, id) == Decision::Allow {
        return Ok(());
    }
    if !repo.public {
        return Err(Failure::WriteAccessNotGranted);
    }
    if DeployKeyGrant::is_deploy_key(principal) {
        return Err(Failure::DeployKeyDenied { path: repo.path() });
    }
    let login = login.unwrap_or("user");
    Err(Failure::AccessDeniedToUser { message: format!("Permission to {} denied to {login}.", repo.path()) })
}

/// What a deploy key may do: read and (unless read-only) write the refs of
/// its own repository, and read public repositories, like legacy
/// `GitAuth::Authorization` for `repo:` members.
///
/// # Note
/// A deploy key belongs to no user. Its principal is decided by this grant
/// alone (as an installation is) and is attributed to no user: its actor id
/// is [`DeployKeyGrant::ACTOR_ID`], which matches no account, so protection
/// allowances and admin bypasses never apply to it, and activity records
/// the push as a deploy-key push.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeployKeyGrant {
    /// The repository the key belongs to.
    pub repo: gitvault_core::ids::RepoId,
    /// `public_keys.read_only`.
    pub read_only: bool,
}

impl DeployKeyGrant {
    /// The actor id of every deploy-key principal: no account has it.
    pub const ACTOR_ID: u64 = 0;

    /// The principal acting with this deploy key.
    pub fn principal(self) -> Principal {
        Principal::Installation {
            installation_id: Self::ACTOR_ID,
            bot_id: Self::ACTOR_ID,
            grant: gitvault_core::auth::Grant::new(self),
        }
    }

    /// Whether `principal` was made by [`DeployKeyGrant::principal`].
    ///
    /// # Parameters:
    /// - `principal`: any principal.
    pub fn is_deploy_key(principal: &Principal) -> bool {
        matches!(
            principal,
            Principal::Installation { installation_id: Self::ACTOR_ID, bot_id: Self::ACTOR_ID, .. }
        )
    }
}

impl gitvault_core::auth::CredentialGrant for DeployKeyGrant {
    fn kind(&self) -> gitvault_core::auth::CredentialKind {
        gitvault_core::auth::CredentialKind::App
    }

    fn permits(&self, action: Action, repo: &gitvault_core::auth::RepoFacts) -> bool {
        let own = repo.id == self.repo;
        match action {
            Action::ReadRefs | Action::ReadMetadata => own || repo.public,
            Action::WriteRef | Action::WriteWorkflowRef => own && !self.read_only,
            _ => false,
        }
    }
}

/// The `:locked` message: the owner is pointed at the repository page.
fn locked(principal: &Principal, repo: &GitRepo, web_base: &str) -> Failure {
    let nwo = format!("{}/{}", repo.info.owner_login, repo.info.name);
    let message = if principal.actor_id() == Some(repo.owner_id) {
        format!("Your repository is disabled.\nPlease see {web_base}/{nwo} for more information.\n")
    } else {
        format!("Repository '{nwo}' is disabled.\nPlease ask the owner to check their account.\n")
    };
    Failure::Locked { message }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_core::ids::RepoId;
    use gitvault_core::memory::MemGrants;
    use gitvault_core::ports::RepoInfo;

    fn basic(user: &str, pass: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        let v = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
        h.insert(header::AUTHORIZATION, format!("Basic {v}").parse().unwrap());
        h
    }

    const TOKEN: &str = "ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn credentials_follow_initialize_token_from_login_or_password() {
        assert_eq!(parse_credentials(&HeaderMap::new()), Credentials::None);
        assert_eq!(parse_credentials(&basic(TOKEN, "")), Credentials::Token(TOKEN.into()));
        assert_eq!(parse_credentials(&basic(TOKEN, "x-oauth-basic")), Credentials::Token(TOKEN.into()));
        assert_eq!(parse_credentials(&basic("octocat", TOKEN)), Credentials::Token(TOKEN.into()));
        assert_eq!(parse_credentials(&basic("octocat", "hunter2")), Credentials::Password);
        assert_eq!(parse_credentials(&basic(TOKEN, "hunter2")), Credentials::Password);
        let mut bearer = HeaderMap::new();
        bearer.insert(header::AUTHORIZATION, format!("Bearer {TOKEN}").parse().unwrap());
        assert_eq!(parse_credentials(&bearer), Credentials::Password);
        assert_eq!(format!("{:?}", Credentials::Token(TOKEN.into())), "Token([REDACTED])");
    }

    fn repo(public: bool) -> GitRepo {
        GitRepo {
            info: RepoInfo {
                id: RepoId::new(1).unwrap(),
                owner_login: "acme".into(),
                name: "widgets".into(),
                default_branch: "main".into(),
                archived: false,
                locked: false,
                merge_queue_enabled: false,
            },
            owner_id: 10,
            public,
        }
    }

    #[test]
    fn legacy_check_order() {
        let g = MemGrants::default();
        let id = RepoId::new(1).unwrap();
        let w = "https://gitvault.example";
        let anon = Principal::Anonymous;
        let user = Principal::actor(5);
        let read = GitAction::Read;
        let write = GitAction::Write;

        assert_eq!(check(&g, &anon, None, read, None, w), Err(Failure::NotFound { anonymous: true }));
        assert_eq!(check(&g, &anon, Some(&repo(false)), read, None, w), Err(Failure::NotFound { anonymous: true }));
        assert_eq!(check(&g, &anon, Some(&repo(true)), write, None, w), Err(Failure::NoAnonymousWrites));
        g.make_public(id);
        assert_eq!(check(&g, &anon, Some(&repo(true)), read, None, w), Ok(()));

        let private = repo(false);
        let g = MemGrants::default();
        assert_eq!(check(&g, &user, Some(&private), read, None, w), Err(Failure::NotFound { anonymous: false }));
        g.grant(5, Action::ReadRefs, id);
        assert_eq!(check(&g, &user, Some(&private), read, None, w), Ok(()));
        assert_eq!(check(&g, &user, Some(&private), write, None, w), Err(Failure::WriteAccessNotGranted));

        g.make_public(id);
        let denied = check(&g, &user, Some(&repo(true)), write, Some("octo"), w).unwrap_err();
        assert_eq!(denied.message(), "Permission to acme/widgets.git denied to octo.");
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);

        let mut archived = repo(true);
        archived.info.archived = true;
        assert_eq!(check(&g, &user, Some(&archived), write, None, w), Err(Failure::Archived));
        assert_eq!(check(&g, &user, Some(&archived), read, None, w), Ok(()));

        let mut locked = repo(true);
        locked.info.locked = true;
        let other = check(&g, &user, Some(&locked), read, None, w).unwrap_err();
        assert!(other.message().starts_with("Repository 'acme/widgets' is disabled."));
        let owner = check(&g, &Principal::actor(10), Some(&locked), read, None, w).unwrap_err();
        assert!(owner.message().contains("Please see https://gitvault.example/acme/widgets"));
    }

    #[test]
    fn deploy_keys_read_public_repositories_and_write_only_their_own() {
        use gitvault_core::auth::{CredentialAuthorizer, RepoFacts};
        use gitvault_core::memory::MemRepoFacts;
        let facts = MemRepoFacts::default();
        let own = RepoId::new(1).unwrap();
        let other_public = RepoId::new(2).unwrap();
        let other_private = RepoId::new(3).unwrap();
        for (id, public) in [(own, false), (other_public, true), (other_private, false)] {
            facts.insert(RepoFacts { id, public, owner_id: 10, owner_is_org: false });
        }
        let authz = CredentialAuthorizer::new(MemGrants::default(), facts);
        let key = DeployKeyGrant { repo: own, read_only: false }.principal();
        assert!(DeployKeyGrant::is_deploy_key(&key));
        assert_eq!(key.actor_id(), Some(DeployKeyGrant::ACTOR_ID));
        assert_eq!(key.person_id(), None);
        let d = |p: &Principal, a, r| authz.decide(p, a, r) == Decision::Allow;
        assert!(d(&key, Action::WriteRef, own) && d(&key, Action::ReadRefs, own));
        assert!(d(&key, Action::ReadRefs, other_public) && !d(&key, Action::WriteRef, other_public));
        assert!(!d(&key, Action::ReadRefs, other_private));
        assert!(!d(&key, Action::AdminRepo, own) && !d(&key, Action::BypassBranchProtection, own));
        let ro = DeployKeyGrant { repo: own, read_only: true }.principal();
        assert!(d(&ro, Action::ReadRefs, own) && !d(&ro, Action::WriteRef, own));

        let w = "https://gitvault.example";
        let mut public = repo(true);
        public.info.id = other_public;
        let denied = check(&authz, &key, Some(&public), GitAction::Write, None, w).unwrap_err();
        assert_eq!(denied.message(), "Permission to acme/widgets.git denied to deploy key");
        assert!(!DeployKeyGrant::is_deploy_key(&Principal::actor(1)));
    }

    #[test]
    fn statuses() {
        assert_eq!(Failure::AuthError.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(Failure::NotFound { anonymous: false }.status(), StatusCode::NOT_FOUND);
        assert_eq!(Failure::Unavailable.status(), StatusCode::SERVICE_UNAVAILABLE);
        let res = Failure::NoAnonymousWrites.into_response();
        assert_eq!(res.headers()[header::WWW_AUTHENTICATE], CHALLENGE);
    }
}
