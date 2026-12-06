//! Forks (app/api/repositories.rb:1382-1560).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::Value;

use gitvault_api::shared::request::Authed;
use gitvault_core::auth::{Action, CredentialKind, Principal};
use gitvault_repo_admin::fork::{self, ForkError, ForkOutcome, ForkReason, ForkRequest};
use gitvault_repo_admin::star::StarStore;
use gitvault_repos::{AccountLookup, RepoStore};

use super::{doc, run};
use crate::access::{can, control, find_repo, store, viewer, who, Deny, FORBID_MESSAGE};
use crate::error::Fail;
use crate::input::{inspect, optional_object, string_attr};
use crate::json::{raw, Obj, J};
use crate::serial::{ok, paginate, param, query_pairs, status_json, with_link};
use crate::{AdminLookups, AdminPolicy, NetworkIndex, RepoAdminBackend};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Newest,
    Oldest,
    Stargazers,
}

/// GET /repositories/{id}/forks (repositories.rb:1382): public forks, plus
/// private forks of a private parent that the caller can read.
pub async fn list<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    RawQuery(q): RawQuery,
    authed: Authed,
    headers: HeaderMap,
) -> Response {
    run(&*b, doc::LIST_FORKS, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control(&*b, &p, Action::ReadRefs, &repo, Deny::default())?;
        let pairs = query_pairs(q.as_deref());
        let sort = match param(&pairs, "sort") {
            None | Some("newest") => Sort::Newest,
            Some("oldest") => Sort::Oldest,
            Some("stargazers") | Some("watchers") => Sort::Stargazers,
            Some(other) => {
                return Err(Fail::new(400, format!("Invalid sort: {}.", inspect(&Value::String(other.to_owned())))));
            }
        };
        let logged_in = !matches!(p, Principal::Anonymous);
        let with_private = logged_in && !repo.visibility.is_public();
        let mut forks = Vec::new();
        for fid in b.network().forks(repo.id).await? {
            let Some(f) = b.repos().get(fid).await.map_err(store)?.filter(|r| r.active) else { continue };
            if f.visibility.is_public() || (with_private && can(&*b, &p, Action::ReadRefs, &f)) {
                forks.push(f);
            }
        }
        match sort {
            Sort::Newest => forks.sort_by_key(|f| std::cmp::Reverse(f.id.get())),
            Sort::Oldest => forks.sort_by_key(|f| f.id.get()),
            Sort::Stargazers => {
                let mut counted = Vec::with_capacity(forks.len());
                for f in forks {
                    counted.push((b.stars().count(f.id).await?, f));
                }
                counted.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
                forks = counted.into_iter().map(|(_, f)| f).collect();
            }
        }
        let (page, link) = paginate(&*b, forks, &format!("/repositories/{}/forks", repo.id.get()), q.as_deref());
        let me = viewer(&p);
        let body = J::A(page.iter().map(|f| raw(b.lookups().repository(f, me))).collect());
        Ok(with_link(ok(&body), link))
    })
    .await
}

/// Ruby truthiness of a JSON value.
fn truthy(v: Option<&Value>) -> bool {
    !matches!(v, None | Some(Value::Null) | Some(Value::Bool(false)))
}

/// POST /repositories/{id}/forks (repositories.rb:1428). Answers 202 with
/// the new (or already existing) fork; the git copy is queued.
pub async fn create<B: RepoAdminBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    RawQuery(q): RawQuery,
    authed: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, doc::CREATE_FORK, async {
        let p = who(&*b, &authed, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        let data = optional_object(&body)?;
        let pairs = query_pairs(q.as_deref());
        let org_name = param(&pairs, "org")
            .or_else(|| param(&pairs, "organization"))
            .map(str::to_owned)
            .or_else(|| string_attr(&data, "organization"))
            .unwrap_or_default()
            .trim()
            .to_owned();
        let using_org = !org_name.is_empty();
        let org = if using_org { b.accounts().by_login(&org_name) } else { None };
        let readable = can(&*b, &p, Action::ReadRefs, &repo);
        let how = Deny { forbid: org.is_some() && readable, challenge: false };
        // `repo_forker` (roles.rb:933-951): `oauth_allows_access?`, contents
        // readable, and for granular actors every repository of their
        // target with `administration: write` (`Action::Fork`).
        control(&*b, &p, Action::Fork, &repo, how)?;
        // An installation forks into its target account, which the
        // credential port does not expose: refused.
        if let Principal::Installation { grant, .. } = &p {
            return Err(Fail::new(403, grant.0.kind().forbidden_message()));
        }
        // `repo_forker` for users and classic tokens: with an organization,
        // `org.can_create_repository?(actor)` (a user account: only the
        // actor itself).
        let granular = p.grant().is_some_and(|g| matches!(g.kind(), CredentialKind::FineGrainedToken | CredentialKind::App));
        if let (Some(o), false) = (&org, granular) {
            let actor = viewer(&p).ok_or_else(Fail::not_found)?;
            if !b.policy().can_create_in_org(o, actor) {
                return Err(if how.forbid { Fail::new(403, FORBID_MESSAGE) } else { Fail::not_found() });
            }
        }
        if using_org {
            let invalid_org = || J::A(vec![J::O(Obj::new().put("resource", "Fork").put("code", "invalid").put("field", "organization"))]);
            match &org {
                None => return Err(Fail::status(422).with_errors(invalid_org())),
                Some(o) if !o.is_org() => {
                    let m = format!("'{org_name}' is the login for a user account. You must pass the login for an organization account.");
                    return Err(Fail::new(422, m).with_errors(invalid_org()));
                }
                Some(_) => {}
            }
            // `requestor_governed_by_oauth_application_policy? &&
            // !org.allows_oauth_application?`: organization OAuth app
            // policies are not modelled, so OAuth app tokens are refused.
            if p.grant().is_some_and(|g| g.kind() == CredentialKind::OauthApp) {
                return Err(Fail::new(403, FORBID_MESSAGE));
            }
        }
        if b.policy().repo_is_empty(&repo).await {
            return Err(Fail::new(403, "The repository exists, but it contains no Git content. Empty repositories cannot be forked."));
        }
        if b.policy().forking_disabled(&repo) {
            return Err(Fail::new(403, "The repository exists, but forking is disabled."));
        }
        let forker_id = viewer(&p).ok_or_else(Fail::not_found)?;
        let owner = match org {
            Some(o) => o,
            None => b.accounts().by_id(forker_id).ok_or_else(Fail::not_found)?,
        };
        let name = string_attr(&data, "name");
        let facts = b.policy().fork_facts(&repo, forker_id, &owner);
        let req = ForkRequest {
            parent: &repo,
            owner: &owner,
            name: name.as_deref(),
            default_branch_only: truthy(data.get("default_branch_only")),
        };
        let me = Some(forker_id);
        match fork::fork(b.repos(), b.cloner(), b.events(), req, &facts, b.now()).await {
            Ok(ForkOutcome::Created(f)) => {
                b.network().record_fork(repo.id, f.id).await?;
                Ok(status_json(202, &raw(b.lookups().full_repository(&f, me))))
            }
            Ok(ForkOutcome::Exists(f)) => Ok(status_json(202, &raw(b.lookups().full_repository(&f, me)))),
            Err(ForkError::Refused(ForkReason::TooManyRequests)) => {
                Err(Fail::new(429, ForkReason::TooManyRequests.message().unwrap_or_default()))
            }
            // No message: legacy delivers a nil fork, a 404.
            Err(ForkError::Refused(reason)) => Err(reason.message().map_or_else(Fail::not_found, |m| Fail::new(403, m))),
            Err(ForkError::Storage(e)) => Err(e.into()),
        }
    })
    .await
}
