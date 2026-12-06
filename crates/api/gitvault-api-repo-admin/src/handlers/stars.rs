//! Stars (app/api/repository_activity_stars.rb).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap};
use axum::response::Response;

use gitvault_api::platform::AcceptedMediaTypes;
use gitvault_api::shared::request::Authed;
use gitvault_api::shared::time::xmlschema;
use gitvault_core::auth::{Action, CredentialKind, Principal};
use gitvault_repo_admin::star::{self, Star, StarStore};
use gitvault_repos::service::find_by_nwo;
use gitvault_repos::{Account, AccountLookup, RepoStore, Repository};

use super::{doc, run, R};
use crate::access::{can, control, find_repo, int_id, require_authentication, store, user_only, viewer, who, Deny};
use crate::error::Fail;
use crate::input::lenient_object;
use crate::json::{raw, Obj, J};
use crate::serial::{empty, ok, paginate, param, query_pairs, with_link};
use crate::{AdminLookups, AdminPolicy, RepoAdminBackend, UserGrant};

/// `medias.api_param?(:star)`: the timestamped bodies.
fn star_media(headers: &HeaderMap, path: &str) -> bool {
    let accept = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).unwrap_or("");
    AcceptedMediaTypes::parse(accept, path).api_param("star")
}

/// GET /repositories/{id}/stargazers (repository_activity_stars.rb:290):
/// `stargazer_hash` or `stargazer_hash_with_timestamps`, oldest first.
pub async fn stargazers<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    RawQuery(q): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::STARGAZERS, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control(&*b, &p, Action::ReadRefs, &repo, Deny::default())?;
        let path = format!("/repositories/{}/stargazers", repo.id.get());
        let stars = b.stars().for_repo(repo.id).await?;
        let (page, link) = paginate(&*b, stars, &path, q.as_deref());
        let timestamps = star_media(&headers, &path);
        let body = J::A(
            page.iter()
                .map(|s| {
                    let user = raw(b.lookups().user(s.user_id));
                    if timestamps {
                        J::O(Obj::new().put("starred_at", xmlschema(s.created_at)).put_j("user", user))
                    } else {
                        user
                    }
                })
                .collect(),
        );
        Ok(with_link(ok(&body), link))
    })
    .await
}

/// `stars_for` (repository_activity_stars.rb:404): private profiles list
/// nothing; private repositories only for the user themself with the
/// `list_private_stars` grant, and only those the viewer can read.
async fn stars_for<B: RepoAdminBackend>(b: &B, p: &Principal, user: &Account, q: &[(String, String)]) -> R<Vec<(Star, Repository)>> {
    let me = viewer(p);
    if b.policy().private_profile(user.id, me) {
        return Ok(Vec::new());
    }
    let private = me == Some(user.id) && b.policy().user_grant(p, UserGrant::PrivateStars);
    let mut rows = Vec::new();
    for s in b.stars().for_user(user.id).await? {
        let Some(repo) = b.repos().get(s.repository_id).await.map_err(store)?.filter(|r| r.active) else { continue };
        let visible = repo.visibility.is_public() || (private && can(b, p, Action::ReadRefs, &repo));
        if visible {
            rows.push((s, repo));
        }
    }
    let desc = param(q, "direction") != Some("asc");
    match param(q, "sort") {
        Some("updated") => {
            rows.sort_by_key(|(_, r)| r.id.get());
            rows.sort_by(|(_, a), (_, b)| {
                let o = a.pushed_at.cmp(&b.pushed_at);
                if desc { o.reverse() } else { o }
            });
        }
        Some("stars") => {
            let mut counted = Vec::with_capacity(rows.len());
            for row in rows {
                let n = b.stars().count(row.1.id).await?;
                counted.push((n, row));
            }
            counted.sort_by_key(|(_, (_, r))| r.id.get());
            counted.sort_by(|(x, _), (y, _)| if desc { y.cmp(x) } else { x.cmp(y) });
            rows = counted.into_iter().map(|(_, r)| r).collect();
        }
        _ => {
            rows.sort_by(|(a, _), (b, _)| {
                let o = a.created_at.cmp(&b.created_at);
                if desc { o.reverse() } else { o }
            });
        }
    }
    Ok(rows)
}

fn starred_body<B: RepoAdminBackend>(b: &B, rows: &[(Star, Repository)], me: Option<u64>, timestamps: bool) -> J {
    J::A(
        rows.iter()
            .map(|(s, r)| {
                let repo = raw(b.lookups().repository(r, me));
                if timestamps {
                    J::O(Obj::new().put("starred_at", xmlschema(s.created_at)).put_j("repo", repo))
                } else {
                    repo
                }
            })
            .collect(),
    )
}

/// GET /user/starred (repository_activity_stars.rb:10).
pub async fn starred_by_me<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    RawQuery(q): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::MY_STARRED, async {
        let p = who(&*b, &authed, &headers)?;
        require_authentication(&p)?;
        let user = user_only(&*b, &p, Some(UserGrant::StarringRead), true)?;
        let pairs = query_pairs(q.as_deref());
        let rows = stars_for(&*b, &p, &user, &pairs).await?;
        let (page, link) = paginate(&*b, rows, "/user/starred", q.as_deref());
        let body = starred_body(&*b, &page, viewer(&p), star_media(&headers, "/user/starred"));
        Ok(with_link(ok(&body), link))
    })
    .await
}

/// GET /user/{user_id}/starred (repository_activity_stars.rb:61). Public.
pub async fn starred_by_user<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(user_id): Path<String>,
    RawQuery(q): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::USER_STARRED, async {
        let p = who(&*b, &authed, &headers)?;
        let user = int_id(&user_id).and_then(|id| b.accounts().by_id(id)).ok_or_else(Fail::not_found)?;
        let pairs = query_pairs(q.as_deref());
        let rows = stars_for(&*b, &p, &user, &pairs).await?;
        let path = format!("/user/{}/starred", user.id);
        let (page, link) = paginate(&*b, rows, &path, q.as_deref());
        let body = starred_body(&*b, &page, viewer(&p), star_media(&headers, &path));
        Ok(with_link(ok(&body), link))
    })
    .await
}

/// `require_authentication!`, `this_repo`, then `control_access` with
/// `allow_integrations: false` and the starring grant.
async fn starrable<B: RepoAdminBackend>(b: &B, p: &Principal, owner: &str, name: &str, grant: UserGrant) -> R<(Account, Repository)> {
    require_authentication(p)?;
    let owner = b.accounts().by_login(owner).ok_or_else(Fail::not_found)?;
    let repo = find_by_nwo(b.repos(), &owner, name).await.map_err(store)?.ok_or_else(Fail::not_found)?;
    if let Principal::Installation { .. } = p {
        return Err(Fail::new(403, CredentialKind::App.forbidden_message()));
    }
    if !can(b, p, Action::ReadRefs, &repo) {
        return Err(crate::access::denied(b, p, Action::ReadRefs, &repo, Deny::default()));
    }
    let user = user_only(b, p, Some(grant), true)?;
    Ok((user, repo))
}

/// GET /user/starred/{owner}/{repo} (repository_activity_stars.rb:124).
pub async fn check<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::CHECK_STAR, async {
        let p = who(&*b, &authed, &headers)?;
        let (user, repo) = starrable(&*b, &p, &owner, &name, UserGrant::StarringRead).await?;
        match b.stars().get(repo.id, user.id).await? {
            Some(_) => Ok(empty(204)),
            None => Err(Fail::not_found()),
        }
    })
    .await
}

/// PUT /user/starred/{owner}/{repo} (repository_activity_stars.rb:156).
pub async fn star<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::STAR, async {
        let p = who(&*b, &authed, &headers)?;
        lenient_object(&body)?;
        let (user, repo) = starrable(&*b, &p, &owner, &name, UserGrant::StarringWrite).await?;
        star::star(b.stars(), b.events(), repo.id, user.id, b.now()).await?;
        Ok(empty(204))
    })
    .await
}

/// DELETE /user/starred/{owner}/{repo} (repository_activity_stars.rb:195).
pub async fn unstar<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name)): Path<(String, String)>,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::UNSTAR, async {
        let p = who(&*b, &authed, &headers)?;
        lenient_object(&body)?;
        let (user, repo) = starrable(&*b, &p, &owner, &name, UserGrant::StarringWrite).await?;
        star::unstar(b.stars(), b.events(), repo.id, user.id).await?;
        Ok(empty(204))
    })
    .await
}
