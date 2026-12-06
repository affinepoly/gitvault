//! Request steps shared by the handlers: caller, repository, role, issue.

use axum::http::HeaderMap;

use gitvault_api::response::ApiError;
use gitvault_api::shared::request::{self, Authed};
use gitvault_authz::RepoRole;
use gitvault_core::auth::{Action, Principal};
use gitvault_core::ports::RepoInfo;
use gitvault_issues::ids::{IssueNumber, UserId};
use gitvault_issues::{Access, Issue, IssueStore};

use crate::error::{internal, msg, not_found, Failure, Result};
use crate::IssuesBackend;

/// Default message of a `forbid:` control_access (platform/authorization.rb:1896-1899).
pub const FORBID_MESSAGE: &str = "Must have admin rights to Repository.";

/// The caller and its view of one repository.
pub struct Ctx {
    pub principal: Principal,
    pub repo: RepoInfo,
    pub role: Option<RepoRole>,
}

impl Ctx {
    /// The domain's actor, `None` when anonymous.
    pub fn access(&self) -> Option<Access> {
        self.principal.actor_id().map(|id| Access::new(UserId(id), self.role))
    }

    pub fn actor(&self) -> Option<UserId> {
        self.principal.actor_id().map(UserId)
    }

    pub fn at_least(&self, r: RepoRole) -> bool {
        self.role.is_some_and(|have| have >= r)
    }
}

/// `find_repo!` then `control_access` for a read: unknown or unreadable
/// repositories are 404 (fundamental 07, decision 9).
pub async fn read_ctx<B: IssuesBackend>(b: &B, auth: &Authed, headers: &HeaderMap, id: &str) -> Result<Ctx> {
    let principal = request::principal(auth, b.authn(), headers)?;
    let repo = request::find_repo(b, id).await?;
    request::control_access(b, &principal, &repo, Action::ReadRefs)?;
    let role = b.repo_role(&principal, repo.id);
    Ok(Ctx { principal, repo, role })
}

/// Whether an anonymous caller can read the repository (`repo.public?`).
pub fn is_public<B: IssuesBackend>(b: &B, repo: &RepoInfo) -> bool {
    request::allowed(b, &Principal::Anonymous, Action::ReadRefs, repo.id)
}

/// `deliver_authorization_error!` (platform/authorization.rb:420-430): 401
/// when challenged and anonymous, 403 when a forbid message is set, else 404.
pub fn deny(ctx: &Ctx, challenge: bool, forbid: bool) -> Failure {
    if challenge && matches!(ctx.principal, Principal::Anonymous) {
        msg(401, "Requires authentication")
    } else if forbid {
        msg(403, FORBID_MESSAGE)
    } else {
        not_found()
    }
}

/// A write gated with `challenge: repo.public?, forbid: <readable>`, as the
/// issue label and update routes do: the caller can already read here.
pub fn deny_write<B: IssuesBackend>(b: &B, ctx: &Ctx) -> Failure {
    deny(ctx, is_public(b, &ctx.repo), true)
}

/// A write gated with `challenge: repo.public?, forbid: repo.public?`
/// (lock, assignees).
pub fn deny_public<B: IssuesBackend>(b: &B, ctx: &Ctx) -> Failure {
    let public = is_public(b, &ctx.repo);
    deny(ctx, public, public)
}

/// `ensure_repo_writable!`.
pub fn ensure_writable(repo: &RepoInfo) -> Result<()> {
    if repo.archived {
        return Err(msg(403, "Repository was archived so is read-only."));
    }
    if repo.locked {
        return Err(msg(403, "Repository has been locked."));
    }
    Ok(())
}

/// `int_id_param!`: anything but a positive integer is a 404.
pub fn parse_number(s: &str) -> Result<u64> {
    s.parse::<u64>().ok().filter(|n| *n > 0).ok_or_else(|| ApiError::not_found().into())
}

/// `Issues.domain.by_number`, 404 when missing (`handle_issue_not_found`;
/// transfers and deleted issues are not modelled, so always 404).
pub async fn find_issue<B: IssuesBackend>(b: &B, ctx: &Ctx, number: &str) -> Result<Issue> {
    let n = parse_number(number)?;
    b.issues().issue(ctx.repo.id, IssueNumber(n)).await.map_err(internal)?.ok_or_else(not_found)
}
