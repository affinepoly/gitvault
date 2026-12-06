//! Handlers. `B:` cites app/api/user_blocking.rb, `I:` app/api/interaction_limits.rb.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::value::RawValue;

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::{find_repo, principal, Authed};
use gitvault_api::shared::time::xmlschema;
use gitvault_api::Backend;
use gitvault_core::auth::{Credential, CredentialKind, Principal};
use gitvault_core::error::StorageError;
use gitvault_moderation::block::BlockRequest;
use gitvault_moderation::blocks::{self, BlockError};
use gitvault_moderation::interaction::{
    has_active_limits, overall_limit, owner_subject, set_interaction_limit, Expiry, LimitInput, RepoRef, SetLimitError, Subject,
};
use gitvault_moderation::ports::Directory;
use gitvault_moderation::{Account, AccountId, AccountKind, RepoId};

use crate::body::{self, json, Fail, Obj};
use crate::{Ability, ModerationBackend, ModerationLookups};

type R<T = Response> = Result<T, Fail>;
type St<B> = State<Arc<B>>;

/// Default `forbid: true` message (app/platform/authorization.rb:1897).
const FORBID_MESSAGE: &str = "Must have admin rights to Repository.";
/// `PRIVATE_REPO_ERROR_MESSAGE` (I:9).
const PRIVATE_REPO_ERROR_MESSAGE: &str = "Interaction limits are not available for private repositories.";

async fn run<B: ModerationBackend>(b: &B, f: impl Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config()),
    }
}

fn storage(e: StorageError) -> Fail {
    Fail::Api(match e {
        StorageError::Unavailable | StorageError::Deadlock => ApiError::status(503),
        _ => ApiError::status(500),
    })
}

fn who<B: ModerationBackend>(b: &B, authed: &Authed, headers: &HeaderMap) -> R<Principal> {
    Ok(principal(authed, b.api().authn(), headers)?)
}

#[derive(Clone, Copy)]
struct Opts {
    challenge: bool,
    forbid: bool,
    integrations: bool,
}

/// `control_access` then `deliver_authorization_error!`
/// (app/platform/authorization.rb:420-433): anonymous and challenged is
/// 401; a credential that is what is missing is 403 with its message; a set
/// forbid message is 403; anything else 404.
fn access<B: ModerationBackend>(b: &B, p: &Principal, ability: Ability, o: Opts) -> R<()> {
    if !o.integrations {
        if let Principal::Installation { .. } = p {
            return Err(ApiError::new(403, CredentialKind::App.forbidden_message()).into());
        }
    }
    if b.lookups().allows(p, ability) {
        return Ok(());
    }
    let err = match p {
        Principal::Anonymous if o.challenge => ApiError::status(401),
        Principal::Actor { id, credential: Credential::Grant(g) } if b.lookups().allows(&Principal::actor(*id), ability) => {
            ApiError::new(403, g.0.kind().forbidden_message())
        }
        Principal::Installation { grant, .. } => ApiError::new(403, grant.0.kind().forbidden_message()),
        _ if o.forbid => ApiError::new(403, FORBID_MESSAGE),
        _ => ApiError::not_found(),
    };
    Err(err.into())
}

/// `current_user`: the acting account.
async fn current_user<B: ModerationBackend>(b: &B, p: &Principal) -> R<Account> {
    let id = p.actor_id().ok_or_else(ApiError::not_found)?;
    b.directory().account(AccountId(id)).await.map_err(storage)?.ok_or_else(|| ApiError::not_found().into())
}

/// `this_user` (finders_dependency.rb:250-254): `User.find_by_login`, else 404.
async fn this_user<B: ModerationBackend>(b: &B, login: &str) -> R<Account> {
    b.directory().account_by_login(login).await.map_err(storage)?.ok_or_else(|| ApiError::not_found().into())
}

/// `find_org!` (finders_dependency.rb:293-295): the numeric id names an
/// organization, else 404.
async fn find_org<B: ModerationBackend>(b: &B, id: &str) -> R<Account> {
    let n = if !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit()) { id.parse::<u64>().ok() } else { None };
    let Some(n) = n else { return Err(ApiError::not_found().into()) };
    match b.directory().account(AccountId(n)).await.map_err(storage)? {
        Some(a) if a.kind == AccountKind::Organization => Ok(a),
        _ => Err(ApiError::not_found().into()),
    }
}

fn no_content() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

// ---------------------------------------------------------------------------
// Blocks

const BLOCKS_USER: Opts = Opts { challenge: true, forbid: false, integrations: false };
const BLOCKS_ORG: Opts = Opts { challenge: true, forbid: false, integrations: true };

async fn list_blocked<B: ModerationBackend>(b: &B, blocker: AccountId, q: &HashMap<String, String>, raw_query: Option<&str>, path: String) -> R {
    let accounts = blocks::blocked_accounts(b.blocks(), b.directory(), blocker, b.now()).await.map_err(storage)?;
    let users: Vec<Box<RawValue>> = accounts
        .iter()
        .filter_map(|a| b.lookups().user_json(a.id))
        .filter_map(|s| RawValue::from_string(s).ok())
        .collect();
    let mut pager = Paginator::new(q.get("page").map(String::as_str), q.get("per_page").map(String::as_str));
    pager.collection_size = Some(users.len() as u64);
    let page: Vec<&Box<RawValue>> = users.iter().skip(pager.offset() as usize).take(pager.per_page as usize).collect();
    let mut res = json(StatusCode::OK, &page);
    let mut links = LinkCollection::new(format!("{}{}", b.api().config().api_base, path), raw_query);
    pager.add_links(&mut links, false);
    if let Some(v) = links.to_header() {
        res.headers_mut().insert(header::LINK, v);
    }
    Ok(res)
}

/// `!other_user.spammy? && blocker.blocking?(other_user)` → 204, else 404 (B:29-33, 98-102).
async fn check<B: ModerationBackend>(b: &B, blocker: AccountId, other: &Account) -> R {
    if !other.spammy && blocks::is_blocking(b.blocks(), blocker, &[other.id], b.now()).await.map_err(storage)? {
        Ok(no_content())
    } else {
        Err(ApiError::not_found().into())
    }
}

/// `can_block` then `block` (B:51-60, 121-131): 422 with the reason.
async fn do_block<B: ModerationBackend>(b: &B, blocker: &Account, target: &Account, actor: AccountId) -> R {
    match blocks::block(b.blocks(), b.directory(), blocker, target, actor, &BlockRequest::default(), b.now()).await {
        Ok(_) => Ok(no_content()),
        Err(e @ BlockError::Invalid(_)) => Err(ApiError::validation(e.reason().unwrap_or_default()).into()),
        Err(BlockError::Storage(e)) => Err(storage(e)),
    }
}

pub async fn user_list<B: ModerationBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(rq): RawQuery,
) -> Response {
    run(&*b, async {
        let p = who(&*b, &a, &h)?;
        access(&*b, &p, Ability::ReadBlocks, BLOCKS_USER)?;
        let me = current_user(&*b, &p).await?;
        list_blocked(&*b, me.id, &q, rq.as_deref(), "/user/blocks".into()).await
    })
    .await
}

pub async fn user_check<B: ModerationBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(login): Path<String>) -> Response {
    run(&*b, async {
        let p = who(&*b, &a, &h)?;
        access(&*b, &p, Ability::ReadBlocks, BLOCKS_USER)?;
        let me = current_user(&*b, &p).await?;
        let other = this_user(&*b, &login).await?;
        check(&*b, me.id, &other).await
    })
    .await
}

pub async fn user_block<B: ModerationBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(login): Path<String>, raw: Bytes) -> Response {
    run(&*b, async {
        let p = who(&*b, &a, &h)?;
        body::null_or_empty_object(&raw, false)?;
        access(&*b, &p, Ability::ManageBlocks, BLOCKS_USER)?;
        let me = current_user(&*b, &p).await?;
        let other = this_user(&*b, &login).await?;
        do_block(&*b, &me, &other, me.id).await
    })
    .await
}

pub async fn user_unblock<B: ModerationBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(login): Path<String>, raw: Bytes) -> Response {
    run(&*b, async {
        let p = who(&*b, &a, &h)?;
        body::null_or_empty_object(&raw, true)?;
        access(&*b, &p, Ability::ManageBlocks, BLOCKS_USER)?;
        let me = current_user(&*b, &p).await?;
        let other = this_user(&*b, &login).await?;
        blocks::unblock(b.blocks(), me.id, other.id).await.map_err(storage)?;
        Ok(no_content())
    })
    .await
}

pub async fn org_list<B: ModerationBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path(org_id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(rq): RawQuery,
) -> Response {
    run(&*b, async {
        let p = who(&*b, &a, &h)?;
        let org = find_org(&*b, &org_id).await?;
        access(&*b, &p, Ability::ReadOrgBlocks(org.id), BLOCKS_ORG)?;
        list_blocked(&*b, org.id, &q, rq.as_deref(), format!("/organizations/{}/blocks", org.id.0)).await
    })
    .await
}

pub async fn org_check<B: ModerationBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path((org_id, login)): Path<(String, String)>,
) -> Response {
    run(&*b, async {
        let p = who(&*b, &a, &h)?;
        let org = find_org(&*b, &org_id).await?;
        access(&*b, &p, Ability::ReadOrgBlocks(org.id), BLOCKS_ORG)?;
        let other = this_user(&*b, &login).await?;
        check(&*b, org.id, &other).await
    })
    .await
}

pub async fn org_block<B: ModerationBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path((org_id, login)): Path<(String, String)>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        let p = who(&*b, &a, &h)?;
        body::null_or_empty_object(&raw, false)?;
        let org = find_org(&*b, &org_id).await?;
        access(&*b, &p, Ability::ManageOrgBlocks(org.id), BLOCKS_ORG)?;
        let other = this_user(&*b, &login).await?;
        // `org.block(this_user)`: the actor defaults to the organization
        // (ignore_dependency.rb:151).
        do_block(&*b, &org, &other, org.id).await
    })
    .await
}

pub async fn org_unblock<B: ModerationBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path((org_id, login)): Path<(String, String)>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        let p = who(&*b, &a, &h)?;
        body::null_or_empty_object(&raw, true)?;
        let org = find_org(&*b, &org_id).await?;
        access(&*b, &p, Ability::ManageOrgBlocks(org.id), BLOCKS_ORG)?;
        let other = this_user(&*b, &login).await?;
        blocks::unblock(b.blocks(), org.id, other.id).await.map_err(storage)?;
        Ok(no_content())
    })
    .await
}

// ---------------------------------------------------------------------------
// Interaction limits

/// `before { deliver_error!(404) unless GitVault.interaction_limits_enabled? }` (I:11-13).
fn enabled<B: ModerationBackend>(b: &B) -> R<()> {
    if b.settings().interaction_limits_enabled {
        Ok(())
    } else {
        Err(ApiError::not_found().into())
    }
}

/// `interaction_ability_hash` (serializer/interaction_limits_dependency.rb:11-33):
/// `{}` without a limit.
async fn ability_hash<B: ModerationBackend>(b: &B, subject: Subject, status: StatusCode) -> R {
    let body = match overall_limit(b.limits(), subject, b.now()).await.map_err(storage)? {
        None => Obj::new(),
        Some(l) => Obj::new()
            .set("limit", l.restriction.api_name())
            .set("origin", l.origin.name())
            .set("expires_at", &xmlschema(l.expires_at.0)),
    };
    Ok(json(status, &body))
}

async fn find_repo_ref<B: ModerationBackend>(b: &B, id: &str) -> R<RepoRef> {
    let info = find_repo(b.api(), id).await?;
    b.lookups().repository(RepoId(info.id.get())).ok_or_else(|| ApiError::not_found().into())
}

/// `ensure_public_repo!` (I:498-502).
fn ensure_public(r: &RepoRef) -> R<()> {
    if r.private {
        Err(Fail::WithErrors { status: 405, errors: PRIVATE_REPO_ERROR_MESSAGE.into() })
    } else {
        Ok(())
    }
}

/// The owner-level 409 (I:44-47, 89-92).
async fn ensure_no_owner_limit<B: ModerationBackend>(b: &B, r: &RepoRef) -> R<()> {
    if has_active_limits(b.limits(), owner_subject(*r), b.now()).await.map_err(storage)? {
        let phrase = if r.owner_is_org { "an organization" } else { "a user" };
        return Err(Fail::WithErrors {
            status: 409,
            errors: format!("You cannot set repository level interaction limits when {phrase} level limit is enabled."),
        });
    }
    Ok(())
}

/// `InteractionLimits::SetInteractionLimit.call`; failures are 422 with the
/// result's error (I:62-69). Access was checked by `control_access`.
async fn apply<B: ModerationBackend>(b: &B, subject: Subject, limit: Option<LimitInput>, duration: Option<Expiry>) -> R<()> {
    match set_interaction_limit(b.limits(), subject, limit, duration, true, b.now()).await {
        Ok(_) => Ok(()),
        Err(SetLimitError::Storage(e)) => Err(storage(e)),
        Err(e) => Err(Fail::WithErrors { status: 422, errors: e.message() }),
    }
}

fn repo_opts(r: &RepoRef) -> Opts {
    Opts { challenge: false, forbid: !r.private, integrations: true }
}

const ORG_LIMITS: Opts = Opts { challenge: false, forbid: true, integrations: true };
const USER_LIMITS: Opts = Opts { challenge: true, forbid: true, integrations: false };

pub async fn repo_get<B: ModerationBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): Path<String>) -> Response {
    run(&*b, async {
        enabled(&*b)?;
        let p = who(&*b, &a, &h)?;
        let r = find_repo_ref(&*b, &id).await?;
        access(&*b, &p, Ability::ReadRepoInteractionLimits(r.id), repo_opts(&r))?;
        ensure_public(&r)?;
        ability_hash(&*b, Subject::Repository(r), StatusCode::OK).await
    })
    .await
}

pub async fn repo_set<B: ModerationBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): Path<String>, raw: Bytes) -> Response {
    run(&*b, async {
        enabled(&*b)?;
        let p = who(&*b, &a, &h)?;
        let r = find_repo_ref(&*b, &id).await?;
        access(&*b, &p, Ability::SetRepoInteractionLimits(r.id), repo_opts(&r))?;
        ensure_public(&r)?;
        ensure_no_owner_limit(&*b, &r).await?;
        let (limit, expiry) = body::limit_body(&raw)?;
        apply(&*b, Subject::Repository(r), limit, expiry).await?;
        ability_hash(&*b, Subject::Repository(r), StatusCode::OK).await
    })
    .await
}

pub async fn repo_delete<B: ModerationBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): Path<String>, raw: Bytes) -> Response {
    run(&*b, async {
        enabled(&*b)?;
        let p = who(&*b, &a, &h)?;
        let r = find_repo_ref(&*b, &id).await?;
        access(&*b, &p, Ability::SetRepoInteractionLimits(r.id), repo_opts(&r))?;
        body::null_body(&raw)?;
        ensure_public(&r)?;
        ensure_no_owner_limit(&*b, &r).await?;
        apply(&*b, Subject::Repository(r), Some(LimitInput::NoLimit), Some(Expiry::OneDay)).await?;
        Ok(no_content())
    })
    .await
}

pub async fn org_limits_get<B: ModerationBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(org_id): Path<String>) -> Response {
    run(&*b, async {
        enabled(&*b)?;
        let p = who(&*b, &a, &h)?;
        let org = find_org(&*b, &org_id).await?;
        access(&*b, &p, Ability::ReadOrgInteractionLimits(org.id), ORG_LIMITS)?;
        ability_hash(&*b, Subject::Organization(org.id), StatusCode::OK).await
    })
    .await
}

pub async fn org_limits_set<B: ModerationBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path(org_id): Path<String>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        enabled(&*b)?;
        let p = who(&*b, &a, &h)?;
        let org = find_org(&*b, &org_id).await?;
        access(&*b, &p, Ability::SetOrgInteractionLimits(org.id), ORG_LIMITS)?;
        let (limit, expiry) = body::limit_body(&raw)?;
        apply(&*b, Subject::Organization(org.id), limit, expiry).await?;
        ability_hash(&*b, Subject::Organization(org.id), StatusCode::OK).await
    })
    .await
}

pub async fn org_limits_delete<B: ModerationBackend>(
    State(b): St<B>,
    a: Authed,
    h: HeaderMap,
    Path(org_id): Path<String>,
    raw: Bytes,
) -> Response {
    run(&*b, async {
        enabled(&*b)?;
        let p = who(&*b, &a, &h)?;
        let org = find_org(&*b, &org_id).await?;
        access(&*b, &p, Ability::SetOrgInteractionLimits(org.id), ORG_LIMITS)?;
        body::null_body(&raw)?;
        apply(&*b, Subject::Organization(org.id), Some(LimitInput::NoLimit), Some(Expiry::OneDay)).await?;
        Ok(no_content())
    })
    .await
}

pub async fn user_limits_get<B: ModerationBackend>(State(b): St<B>, a: Authed, h: HeaderMap) -> Response {
    run(&*b, async {
        enabled(&*b)?;
        let p = who(&*b, &a, &h)?;
        access(&*b, &p, Ability::ReadUserInteractionLimits, USER_LIMITS)?;
        let me = current_user(&*b, &p).await?;
        ability_hash(&*b, Subject::User(me.id), StatusCode::OK).await
    })
    .await
}

pub async fn user_limits_set<B: ModerationBackend>(State(b): St<B>, a: Authed, h: HeaderMap, raw: Bytes) -> Response {
    run(&*b, async {
        enabled(&*b)?;
        let p = who(&*b, &a, &h)?;
        access(&*b, &p, Ability::WriteUserInteractionLimits, USER_LIMITS)?;
        let me = current_user(&*b, &p).await?;
        let (limit, expiry) = body::limit_body(&raw)?;
        apply(&*b, Subject::User(me.id), limit, expiry).await?;
        ability_hash(&*b, Subject::User(me.id), StatusCode::OK).await
    })
    .await
}

pub async fn user_limits_delete<B: ModerationBackend>(State(b): St<B>, a: Authed, h: HeaderMap, raw: Bytes) -> Response {
    run(&*b, async {
        enabled(&*b)?;
        let p = who(&*b, &a, &h)?;
        access(&*b, &p, Ability::WriteUserInteractionLimits, USER_LIMITS)?;
        let me = current_user(&*b, &p).await?;
        body::null_body(&raw)?;
        apply(&*b, Subject::User(me.id), Some(LimitInput::NoLimit), Some(Expiry::OneDay)).await?;
        Ok(no_content())
    })
    .await
}
