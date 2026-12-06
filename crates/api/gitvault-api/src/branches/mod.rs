//! Branch and compare endpoints, ported from `app/api/repository_branches.rb`
//! (list and get branch) and `app/api/repositories.rb` (compare commits).
//!
//! Like `refs.rs`, each handler keeps the legacy order of checks, and a
//! repository the caller cannot read is a 404.
//!
//! This module defines its own backend trait, [`BranchesBackend`], instead of
//! extending `Backend`. Mount the routes with
//! `.merge(branches::routes::<B>().with_state(backend))`.
//!
//! Classic protections from the `ProtectionStore` port fill the `protected`
//! fields. Repository rulesets are not ported, so a branch covered only by a
//! ruleset reads as unprotected.

pub(crate) mod common;
pub(crate) mod serial;

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;

use gitvault_core::auth::{Action, Authenticator, Authorizer};
use gitvault_core::ports::{
    PreReceiveHooks, ProtectionStore, RulesetStore, ReconcileQueue, RefReader, RefStore, RepoDirectory, RepoInfo,
    Transactional,
};
use gitvault_core::protection::{select, BranchProtection};
use gitvault_core::refs::Oid;
use gitvault_git::compare::{CompareReader, DEFAULT_MAX_FILES};

use crate::platform::pagination::{LinkCollection, Paginator};
use crate::response::{json_response, ApiError};
use crate::shared::commit::link_users;
use crate::shared::routes;
use crate::{Backend, Deps};

use common::{authenticate, control_access, Authed, find_repo, internal, respond, with_doc, Result};
use serial::Urls;

/// What the branch and compare endpoints need beyond `Backend`.
pub trait BranchesBackend: Backend {
    type Compare: CompareReader + Send + Sync;

    fn compare(&self) -> &Self::Compare;
}

/// `Deps` compares with its ref store when that is also a `CompareReader`
/// (as `GitCli` is).
impl<R, T, Q, Z, N, D, P, H, S> BranchesBackend for Deps<R, T, Q, Z, N, D, P, H, S>
where
    R: RefStore + RefReader + CompareReader + Send + Sync + 'static,
    T: Transactional + Send + Sync + 'static,
    Q: ReconcileQueue + Send + Sync + 'static,
    Z: Authorizer + 'static,
    N: Authenticator + 'static,
    D: RepoDirectory + Send + Sync + 'static,
    P: ProtectionStore + Send + Sync + 'static,
    H: PreReceiveHooks + Send + Sync + 'static,
    S: RulesetStore + Send + Sync + 'static,
{
    type Compare = R;
    fn compare(&self) -> &R {
        &self.refs
    }
}

/// The routes, without state.
pub fn routes<B: BranchesBackend>() -> Router<Arc<B>> {
    // repos/get-branch (splat: branch names contain slashes)
    routes_without_get_branch::<B>().route("/repositories/{id}/branches/{*name}", get(get_branch::<B>))
}

/// [`routes`] without repos/get-branch, for an application that serves
/// `branches/*` through a dispatcher (the protection endpoints share the
/// splat; see [`get_branch_named`]).
pub fn routes_without_get_branch<B: BranchesBackend>() -> Router<Arc<B>> {
    Router::new()
        // repos/list-branches
        .route("/repositories/{id}/branches", get(list::<B>))
        // repos/compare-commits
        .route("/repositories/{id}/compare/{*basehead}", get(compare::<B>))
}

const BRANCH_PREFIX: &str = "refs/heads/";
/// `repo.comparison(base, head, 250)` without pagination.
const COMPARE_COMMIT_LIMIT: usize = 250;
/// `build_paginator(default_per_page: 250, max_per_page: 1000)`.
const COMPARE_PER_PAGE: u64 = 250;
const COMPARE_MAX_PER_PAGE: u64 = 1000;

/// `ActiveRecord::Type::Boolean#deserialize`: `None` for absent or empty.
fn parse_bool(v: Option<&str>) -> Option<bool> {
    match v? {
        "" => None,
        "0" | "f" | "F" | "false" | "FALSE" | "off" | "OFF" => Some(false),
        _ => Some(true),
    }
}

async fn protections<B: Backend>(b: &B, repo: &RepoInfo) -> Result<Vec<BranchProtection>> {
    b.protections().protections(repo.id).await.map_err(internal)
}

async fn branch_commit<B: BranchesBackend>(
    b: &B,
    repo: &RepoInfo,
    oid: &Oid,
) -> Result<gitvault_git::compare::CommitSummary> {
    b.compare()
        .commit_summaries(repo.id, std::slice::from_ref(oid))
        .await
        .map_err(internal)?
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::status(500))
}

/// repos/list-branches: `GET /repositories/{id}/branches?protected=&page=&per_page=`
/// (`repository_branches.rb:54`).
pub async fn list<B: BranchesBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control_access(&*b, &principal, &repo, Action::ReadRefs)?;

        let heads = b.refs().list_refs(repo.id, BRANCH_PREFIX).await.map_err(internal)?;
        let rules = protections(&*b, &repo).await?;
        let mut branches: Vec<_> = heads
            .iter()
            .map(|r| (r, select(&rules, r.name.as_str())))
            .collect();
        if let Some(want) = parse_bool(query.get("protected").map(String::as_str)) {
            branches.retain(|(_, p)| p.is_some() == want);
        }

        let mut pager = Paginator::new(
            query.get("page").map(String::as_str),
            query.get("per_page").map(String::as_str),
        );
        pager.collection_size = Some(branches.len() as u64);
        let page: Vec<_> = branches
            .iter()
            .skip(pager.offset() as usize)
            .take(pager.per_page as usize)
            .collect();

        // `read_branch_protection` (repo_protection_reader) is approximated by
        // admin access.
        let with_protection = common::allowed(&*b, &principal, Action::AdminRepo, repo.id);
        let u = Urls::new(&cfg, &repo);
        let body: Vec<_> = page
            .iter()
            .map(|(r, p)| {
                let name = &r.name.as_str()[BRANCH_PREFIX.len()..];
                serial::short_branch(&u, name, r.oid.as_str(), *p, with_protection)
            })
            .collect();

        let mut res = json_response(StatusCode::OK, &body);
        let mut links =
            LinkCollection::new(format!("{}/repositories/{}/branches", cfg.api_base, id), raw.as_deref());
        pager.add_links(&mut links, false);
        if let Some(v) = links.to_header() {
            res.headers_mut().insert(header::LINK, v);
        }
        Ok(res)
    })
    .await
}

/// repos/get-branch: `GET /repositories/{id}/branches/{*name}`
/// (`repository_branches.rb:1218`).
pub async fn get_branch<B: BranchesBackend>(
    State(b): State<Arc<B>>,
    Path((id, name)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    // `branches/*/protection...` and `branches/*/push_control` are other
    // endpoints (shared::routes).
    if routes::claimed(&name, routes::BRANCH_SUFFIXES) {
        return ApiError::not_found().render(b.config());
    }
    get_branch_named(b, &id, &name, auth, headers).await
}

/// repos/get-branch for `name`, whatever it ends in: for a dispatcher that
/// has already given the protection endpoints their turn (legacy reaches
/// `branches/*` when those `pass`).
pub async fn get_branch_named<B: BranchesBackend>(
    b: Arc<B>,
    id: &str,
    name: &str,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, id).await?;
        control_access(&*b, &principal, &repo, Action::ReadRefs)?;

        let qualified = format!("{BRANCH_PREFIX}{name}");
        let heads = b.refs().list_refs(repo.id, &qualified).await.map_err(internal)?;
        // The renamed-branch redirect (`RepositoryBranchRename::Detector`)
        // is not ported: a missing branch is always a 404.
        let Some(head) = heads.iter().find(|r| r.name.as_str() == qualified) else {
            return Err(with_doc(
                ApiError::new(404, "Branch not found"),
                "/rest/branches/branches#get-a-branch",
            ));
        };
        let rules = protections(&*b, &repo).await?;
        let commit = branch_commit(&*b, &repo, &head.oid).await?;
        let u = Urls::new(&cfg, &repo);
        let mut body = serial::branch(&u, name, &commit, select(&rules, &qualified));
        link_users(&*b, &mut body.commit);
        Ok(json_response(StatusCode::OK, &body))
    })
    .await
}

/// repos/compare-commits: `GET /repositories/{id}/compare/{base}...{head}`
/// (`repositories.rb:1564`). Same-repository comparisons only.
pub async fn compare<B: BranchesBackend>(
    State(b): State<Arc<B>>,
    Path((id, basehead)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control_access(&*b, &principal, &repo, Action::ReadRefs)?;

        let (base, head) = basehead.split_once("...").ok_or_else(ApiError::not_found)?;
        // `comparison.valid?`: both sides resolve to commits.
        let cmp = b.compare();
        let base_oid = cmp.resolve_commit(repo.id, base).await.map_err(internal)?;
        let head_oid = cmp.resolve_commit(repo.id, head).await.map_err(internal)?;
        let (Some(base_oid), Some(head_oid)) = (base_oid, head_oid) else {
            return Err(ApiError::not_found());
        };
        let Some(merge_base) = cmp.merge_base(repo.id, &base_oid, &head_oid).await.map_err(internal)? else {
            return Err(ApiError::new(404, format!("No common ancestor between {base} and {head}.")));
        };
        let (ahead, behind) = if base_oid == head_oid {
            (0, 0)
        } else {
            cmp.ahead_behind(repo.id, &base_oid, &head_oid).await.map_err(internal)?
        };
        let rev_list = cmp.rev_list(repo.id, &base_oid, &head_oid).await.map_err(internal)?;
        let total = rev_list.len() as u64;

        let wants_pagination = query.contains_key("page") || query.contains_key("per_page");
        let mut links =
            LinkCollection::new(format!("{}/repositories/{}/compare/{}", cfg.api_base, id, basehead), raw.as_deref());
        let (oids, first_page): (&[Oid], bool) = if wants_pagination {
            let pager = Paginator::with_limits(
                query.get("page").map(String::as_str),
                query.get("per_page").map(String::as_str),
                COMPARE_PER_PAGE,
                COMPARE_MAX_PER_PAGE,
            );
            let (page, per_page) = (pager.page, pager.per_page);
            if total > per_page {
                let last = total.div_ceil(per_page);
                links.add_current("page", &last.to_string(), "last");
                if page < last {
                    links.add_current("page", &(page + 1).to_string(), "next");
                }
            }
            links.add_current("page", "1", "first");
            if page > 1 {
                links.add_current("page", &(page - 1).to_string(), "prev");
            }
            let start = ((page - 1) * per_page).min(total) as usize;
            let end = (start + per_page as usize).min(rev_list.len());
            (&rev_list[start..end], page == 1)
        } else {
            let start = rev_list.len().saturating_sub(COMPARE_COMMIT_LIMIT);
            (&rev_list[start..], true)
        };

        let mut wanted = vec![base_oid.clone(), merge_base.clone()];
        wanted.extend(oids.iter().cloned());
        let summaries = cmp.commit_summaries(repo.id, &wanted).await.map_err(internal)?;
        let find = |o: &Oid| summaries.iter().find(|c| &c.oid == o).ok_or_else(|| ApiError::status(500));

        let u = Urls::new(&cfg, &repo);
        let files = if first_page {
            let changes = cmp
                .diff_files(repo.id, &merge_base, &head_oid, DEFAULT_MAX_FILES)
                .await
                .map_err(internal)?;
            Some(
                changes
                    .iter()
                    .map(|f| serial::file(&u, head_oid.as_str(), merge_base.as_str(), f))
                    .collect(),
            )
        } else {
            None
        };
        let to_url = u.html(&format!("/compare/{}", crate::encode::legacy_encode(&basehead)));
        let owner = &repo.owner_login;
        let mut body = serial::Comparison {
            url: u.api(&format!("/compare/{base}...{head}")),
            html_url: to_url.clone(),
            permalink_url: format!(
                "{}/{}/{}/compare/{owner}:{}...{owner}:{}",
                common::web_base(&cfg),
                owner,
                repo.name,
                &base_oid.as_str()[..7],
                &head_oid.as_str()[..7]
            ),
            diff_url: format!("{to_url}.diff"),
            patch_url: format!("{to_url}.patch"),
            base_commit: serial::commit(&u, find(&base_oid)?),
            merge_base_commit: serial::commit(&u, find(&merge_base)?),
            status: serial::status(ahead, behind),
            ahead_by: ahead,
            behind_by: behind,
            total_commits: total,
            commits: oids.iter().map(|o| find(o).map(|c| serial::commit(&u, c))).collect::<Result<_>>()?,
            files,
        };
        link_users(&*b, &mut body.base_commit);
        link_users(&*b, &mut body.merge_base_commit);
        for c in &mut body.commits {
            link_users(&*b, c);
        }
        let mut res = json_response(StatusCode::OK, &body);
        if wants_pagination {
            if let Some(v) = links.to_header() {
                res.headers_mut().insert(header::LINK, v);
            }
        }
        Ok(res)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bool_follows_active_record() {
        assert_eq!(parse_bool(None), None);
        assert_eq!(parse_bool(Some("")), None);
        assert_eq!(parse_bool(Some("false")), Some(false));
        assert_eq!(parse_bool(Some("0")), Some(false));
        assert_eq!(parse_bool(Some("true")), Some(true));
        assert_eq!(parse_bool(Some("yes")), Some(true));
    }

    #[test]
    fn status_labels() {
        assert_eq!(serial::status(1, 1), "diverged");
        assert_eq!(serial::status(1, 0), "ahead");
        assert_eq!(serial::status(0, 2), "behind");
        assert_eq!(serial::status(0, 0), "identical");
    }
}
