//! The credential layer of this group's authorization.
//!
//! The crates check the user layer themselves, but core's `Action` set has
//! no issue, pull request or discussion permissions, so they read a
//! credential's grant through `ReadRefs` / `WriteRef` (contents) where
//! legacy reads `issues`, `pull_requests` or `discussions`, and some read
//! classic scopes not at all (`ReadRefs` on a public repository passes any
//! token). [`credential_check`] runs before them and applies what legacy
//! applies to the credential, from the authenticated token itself
//! (`AuthOutcome::token`):
//!
//! - classic tokens (`oauth_allows_access?`): a write needs `repo`, or
//!   `public_repo` on a public repository;
//! - fine-grained tokens: the repository's grant must give the [`Perm`]
//!   at read (GET) or write level; public repositories are readable by
//!   everyone (`allow(:everyone) { repo.public? }`);
//! - installations and app user tokens: public reads only, because their
//!   grants cannot be read here (fails closed).

use axum::http::Method;
use axum::response::Response;

use gitvault_api::auth::AuthOutcome;
use gitvault_api::response::ApiError;
use gitvault_auth::{scopes, PermissionLevel, Target};
use gitvault_core::auth::{Action, Credential, CredentialGrant, Principal, RepoFacts, RepoFactsSource};
use gitvault_core::ids::RepoId;

use crate::state::Full;

/// The legacy permission a route's credential must carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Perm {
    Issues,
    PullRequests,
    Discussions,
    /// Contents: fine-grained grants are read by the crate itself
    /// (`ReadRefs` / `WriteRef` are contents); classic writes still need
    /// `oauth_allows_access?`.
    Contents,
}

impl Perm {
    fn name(self) -> &'static str {
        match self {
            Perm::Issues => "issues",
            Perm::PullRequests => "pull_requests",
            Perm::Discussions => "discussions",
            Perm::Contents => "contents",
        }
    }
}

/// Whether the request mutates (anything but GET and HEAD).
pub fn is_write(method: &Method) -> bool {
    !(method == Method::GET || method == Method::HEAD)
}

/// The repository facts, `None` for an unknown repository.
pub fn facts(full: &Full, repo: RepoId) -> Option<RepoFacts> {
    full.core.authz.facts.facts(repo)
}

/// `oauth_allows_access?` for a classic token: `repo`, or `public_repo` on
/// a public repository.
pub fn oauth_allows_access(scopes: &[String], public: bool) -> bool {
    scopes::satisfies_any(scopes, &[if public { "public_repo" } else { "repo" }])
}

/// The credential check (see the module docs). `Err` is the response.
pub fn credential_check(
    full: &Full,
    outcome: Option<&AuthOutcome>,
    has_auth_header: bool,
    repo: RepoId,
    perm: Perm,
    write: bool,
) -> Result<(), Response> {
    let cfg = full.api_config();
    let Some(outcome) = outcome else {
        // Every request passes the authentication middleware; without its
        // outcome a credential cannot be narrowed, so it is refused.
        return if has_auth_header { Err(ApiError::status(401).render(cfg)) } else { Ok(()) };
    };
    let grant: &dyn CredentialGrant = match &outcome.principal {
        Principal::Anonymous | Principal::Actor { credential: Credential::Full, .. } => return Ok(()),
        p => p.grant().expect("grant principals carry a grant"),
    };
    // An unknown repository is the crate's 404.
    let Some(facts) = facts(full, repo) else { return Ok(()) };
    let token = outcome.token.as_ref();
    let ok = match (token.and_then(|t| t.scopes.as_deref()), token.and_then(|t| t.fine_grained.as_ref())) {
        (Some(granted), _) => !write || oauth_allows_access(granted, facts.public),
        (None, Some(access)) => {
            if (!write && facts.public) || perm == Perm::Contents {
                true
            } else {
                let target =
                    if facts.owner_is_org { Target::Organization(facts.owner_id) } else { Target::User(facts.owner_id) };
                let level = if write { PermissionLevel::Write } else { PermissionLevel::Read };
                access
                    .grant_for(target)
                    .is_some_and(|g| g.covers_repository(repo.get()) && g.allows(perm.name(), level))
            }
        }
        // Installations and app user-to-server tokens.
        (None, None) => !write && facts.public,
    };
    if ok {
        return Ok(());
    }
    // A credential that can see the repository is told what it lacks
    // (`user_via_granular_actor_authorizer.rb:96-131`); classic scopes
    // never are.
    let user_reads = match &outcome.principal {
        Principal::Actor { id, .. } => {
            gitvault_api::shared::request::allowed(full, &Principal::actor(*id), Action::ReadMetadata, repo)
        }
        _ => true,
    };
    if grant.discloses(&facts) && user_reads {
        Err(ApiError::new(403, grant.kind().forbidden_message()).render(cfg))
    } else {
        Err(ApiError::not_found().render(cfg))
    }
}

/// `/repositories/{id}/...`: the repository id of the path.
pub fn path_repo(path: &str) -> Option<RepoId> {
    let rest = path.strip_prefix("/repositories/")?;
    let id = rest.split('/').next()?;
    id.parse::<u64>().ok().and_then(RepoId::new)
}

/// Whether a classic token carries one of `accepted` (a role's `scope:`).
/// Other credentials are the crates' to refuse.
pub fn classic_scopes_allow(outcome: Option<&AuthOutcome>, accepted: &[&str]) -> bool {
    match outcome.and_then(|o| o.token.as_ref()).and_then(|t| t.scopes.as_deref()) {
        Some(granted) => scopes::satisfies_any(granted, accepted),
        None => true,
    }
}
