//! Handlers. Each keeps the legacy order of checks (app/api/repositories.rb).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use gitvault_authz::{AbilityStore, OrgRole};
use gitvault_core::auth::{
    credential_permits_on_account, AccountAction, AccountFacts, Action, Authorizer, CredentialKind, Principal,
};
use gitvault_core::RepoId;
use gitvault_repos::model::{Account, AccountKind, Repository, Visibility};
use gitvault_repos::service::{self, CreateError, NewRepo, SaveError, CREATE_FAILURE_MESSAGE};
use gitvault_repos::store::{AccountLookup, RepoStore};
use gitvault_repos::settings::MergeSettingsUpdate;
use gitvault_repos::FieldError;

use super::body::{apply_settings, full_repository_hash, repository_hash, repository_with_custom_properties_hash, HashOptions};
use super::{
    access, allowed, authenticate, coerce_string, control_access, link_header, org_role, page_params, parse_bool, parse_json,
    respond, truthy, validation_errors, Access, Authed, RError, ReposBackend, ReposConfig, Result,
};
use crate::response::json_response;

fn parse_id(id: &str) -> Result<RepoId> {
    id.parse::<u64>().ok().and_then(RepoId::new).ok_or_else(RError::not_found)
}

fn store_err<E: std::fmt::Debug>(_: E) -> RError {
    RError::status(500)
}

/// `find_repo!`: unknown, deleted or malformed ids are 404.
async fn find_repo<B: ReposBackend>(b: &B, id: &str) -> Result<Repository> {
    let id = parse_id(id)?;
    service::find_active(b.repos(), id)
        .await
        .map_err(store_err)?
        .ok_or_else(RError::not_found)
}

fn hash_options(acc: &Access, show_merge_settings: bool) -> HashOptions {
    HashOptions {
        permissions: acc.logged_in.then_some(acc.role),
        show_merge_settings,
    }
}

/// `full_repository_hash` with the fork parent and network root loaded.
async fn full_body<B: ReposBackend>(b: &B, repo: &Repository, opts: HashOptions) -> Result<Response> {
    let cfg = b.repos_config();
    let (parent, source) = match repo.parent_id {
        None => (None, None),
        Some(pid) => {
            let parent = b.repos().get(pid).await.map_err(store_err)?;
            let root = service::root(b.repos(), repo).await.map_err(store_err)?;
            (parent, Some(root))
        }
    };
    let mut h = full_repository_hash(cfg, repo, parent.as_ref(), source.as_ref(), opts);
    apply_settings(&mut h, &b.repo_settings(repo.id).await, opts.show_merge_settings);
    if let Some(n) = b.open_issues_count(repo.id).await {
        h.set("open_issues_count", n).set("open_issues", n);
    }
    Ok(json_response(StatusCode::OK, &h))
}

fn with_status(mut r: Response, s: StatusCode) -> Response {
    *r.status_mut() = s;
    r
}

// ------------------------------------------------------------------- get

/// repos/get: `GET /repositories/{id}` (repositories.rb:389-440).
/// find_repo!, then `control_access :get_repo` (404 when hidden).
pub async fn get<B: ReposBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.repos_config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        let repo = find_repo(&*b, &id).await?;
        control_access(&*b, &principal, Action::ReadMetadata, repo.id)?;
        let acc = access(&*b, &principal, &repo);
        full_body(&*b, &repo, hash_options(&acc, acc.view_merge_settings())).await
    })
    .await
}

// ---------------------------------------------------------------- delete

/// repos/delete: `DELETE /repositories/{id}` (repositories.rb:1228-1266).
pub async fn delete<B: ReposBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.repos_config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        // receive_with_schema("repository", "delete", skip_validation: true)
        parse_json(&body, false)?;
        let repo = find_repo(&*b, &id).await?;
        // control_access :delete_repo (role repo_deleter: scope
        // `delete_repo`, administration write), forbid:
        // forbids_when_deleting_repo? (repositories.rb:1237-1242, 2114-2124).
        if !allowed(&*b, &principal, Action::DeleteRepo, repo.id) {
            return Err(delete_denied(&*b, &principal, &repo));
        }
        // cannot_delete_repository_reason: :members_cant_delete_repositories
        if repo.owner_kind == AccountKind::Organization {
            let org = b.accounts().by_id(repo.owner_id);
            let is_owner = org_role(&*b, &principal, repo.owner_id) == Some(OrgRole::Owner);
            if !is_owner && org.is_some_and(|o| !o.members_can_delete_repositories) {
                return Err(RError::new(403, "Organization members cannot delete repositories."));
            }
        }
        service::delete(b.repos(), &repo, b.now()).await.map_err(store_err)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// The denial of `control_access :delete_repo, forbid: forbids_when_deleting_repo?(repo, user)`.
///
/// `forbids_when_deleting_repo?` (repositories.rb:2114-2124) is true for a
/// public repository, or when the caller passes `:get_repo`; otherwise
/// false for apps and fine-grained tokens, and for others true when the user
/// can pull and the token has the `delete_repo` scope. Without `forbid` the
/// answer is a 404. With it, the message is the granular authorizer's for
/// fine-grained tokens (`user_via_granular_actor_authorizer.rb:96-99`), the
/// server-to-server authorizer's for an installation that covers the
/// repository (`server_to_server_authorizer.rb:28-37`), else
/// `access_grant`'s default "Must have admin rights to Repository."
/// (`app/platform/authorization.rb:1896-1900`).
fn delete_denied<B: ReposBackend>(b: &B, principal: &Principal, repo: &Repository) -> RError {
    const ADMIN: &str = "Must have admin rights to Repository.";
    let reads = allowed(b, principal, Action::ReadMetadata, repo.id);
    let kind = principal.grant().map(|g| g.kind());
    let forbid = repo.visibility.is_public()
        || reads
        || match (principal, kind) {
            (Principal::Installation { .. }, _) | (_, Some(CredentialKind::FineGrainedToken | CredentialKind::App)) => false,
            (Principal::Actor { id, .. }, Some(_)) => {
                // `repo.pullable_by?(user) && scope?(user, "delete_repo")`
                let user_pulls = b.authz().decide(&Principal::actor(*id), Action::ReadMetadata, repo.id)
                    == gitvault_core::auth::Decision::Allow;
                user_pulls && principal.grant().is_some_and(|g| g.permits(Action::DeleteRepo, &core_facts(repo)))
            }
            _ => false,
        };
    if !forbid {
        return RError::not_found();
    }
    let message = match principal {
        Principal::Installation { .. } => b.authz().credential_denial(principal, repo.id).unwrap_or(ADMIN),
        _ => match kind {
            Some(k @ (CredentialKind::FineGrainedToken | CredentialKind::App)) => k.forbidden_message(),
            _ => ADMIN,
        },
    };
    RError::new(403, message)
}

/// The repository as the credential layer sees it.
fn core_facts(repo: &Repository) -> gitvault_core::auth::RepoFacts {
    gitvault_core::auth::RepoFacts {
        id: repo.id,
        public: repo.visibility.is_public(),
        owner_id: repo.owner_id,
        owner_is_org: repo.owner_kind == AccountKind::Organization,
    }
}

/// The account as the credential layer sees it.
fn account_facts(a: &Account) -> AccountFacts {
    AccountFacts { id: a.id, is_org: a.is_org() }
}

/// `deliver_create_private_repo_denied!` (repositories.rb:2095-2101).
fn private_repo_denied() -> RError {
    RError::new(
        403,
        "You'll need a different OAuth scope to create a private repository. \
         Please see the documentation for full details.",
    )
    .with_doc("/rest/reference/repos#create-a-repository-for-the-authenticated-user")
}

// ---------------------------------------------------------------- create

/// `data.fetch(:public) { !data.fetch(:private, false) }`, Ruby truthiness.
fn requested_public(data: &Value) -> bool {
    match data.get("public") {
        Some(v) => truthy(Some(v)),
        None => !truthy(data.get("private")),
    }
}

fn bool_attr(data: &Value, key: &str) -> Option<bool> {
    data.get(key).map(|v| parse_bool(v).unwrap_or(false))
}

fn new_repo(data: &Value, visibility: Visibility) -> NewRepo {
    NewRepo {
        name: coerce_string(data.get("name")),
        description: coerce_string(data.get("description")),
        homepage: coerce_string(data.get("homepage")),
        visibility: Some(visibility),
        is_template: bool_attr(data, "is_template").unwrap_or(false),
        has_issues: bool_attr(data, "has_issues"),
        has_projects: bool_attr(data, "has_projects"),
        has_wiki: bool_attr(data, "has_wiki"),
    }
}

async fn created<B: ReposBackend>(b: &B, principal: &Principal, repo: &Repository) -> Result<Response> {
    // The row is useless without its git directory: when the git layer
    // cannot create it, the row is removed again and creation fails like
    // legacy's `GH::Result::Error::NotSaved` (repositories.rb:530-531).
    if b.init_repository(repo.id, &repo.default_branch).await.is_err() {
        service::delete(b.repos(), repo, b.now()).await.map_err(store_err)?;
        return Err(RError::new(500, CREATE_FAILURE_MESSAGE));
    }
    let acc = access(b, principal, repo);
    let r = full_body(b, repo, hash_options(&acc, true)).await?;
    Ok(with_status(r, StatusCode::CREATED))
}

fn invalid(errs: &[FieldError]) -> RError {
    RError::new(422, CREATE_FAILURE_MESSAGE).with_errors(validation_errors(errs))
}

/// repos/create-for-authenticated-user: `POST /user/repos` (repositories.rb:442-546).
pub async fn create_for_user<B: ReposBackend>(
    State(b): State<Arc<B>>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.repos_config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        // control_access :create_repo, challenge: true
        // Only a user (session or user token) may create a repo for itself;
        // an installation acting as its bot may not.
        let actor = match &principal {
            Principal::Actor { id, .. } => *id,
            Principal::Installation { .. } => {
                return Err(RError::new(403, "Resource not accessible by integration"))
            }
            Principal::Anonymous => return Err(RError::status(401)),
        };
        let owner = b.accounts().by_id(actor).ok_or_else(RError::not_found)?;
        // role repo_creator (scope `public_repo`; fine-grained
        // `administration: write`). Classic tokens get no forbidden message,
        // so the logged-in caller sees a 404; granular actors a 403.
        credential_permits_on_account(&principal, AccountAction::CreatePublicRepo, &account_facts(&owner))
            .map_err(|m| m.map_or_else(RError::not_found, |m| RError::new(403, m)))?;
        // receive_with_schema(..., expected_type: Hash)
        let data = parse_json(&body, true)?;
        if data.get("public").is_some() && data.get("private").is_some() {
            return Err(RError::new(422, "Cannot send public and private attributes. Pick one."));
        }
        // This endpoint ignores `visibility`.
        let visibility = if requested_public(&data) { Visibility::Public } else { Visibility::Private };
        // `access_allowed?(:create_private_repo, ...)` (repositories.rb:510-513):
        // role private_repo_creator, scope `repo`.
        if visibility == Visibility::Private
            && credential_permits_on_account(&principal, AccountAction::CreatePrivateRepo, &account_facts(&owner)).is_err()
        {
            return Err(private_repo_denied());
        }
        match service::create(b.repos(), &owner, new_repo(&data, visibility), b.now()).await {
            Ok(repo) => created(&*b, &principal, &repo).await,
            Err(CreateError::Invalid(errs)) => Err(invalid(&errs)),
            Err(CreateError::Rejected(m)) => Err(RError::new(422, m)),
            Err(CreateError::Store(_)) => Err(RError::new(500, CREATE_FAILURE_MESSAGE)),
        }
    })
    .await
}

/// `find_org!`: the organization `:organization_id` names (the router
/// rewrote `/orgs/:org`), else 404.
fn find_org<B: ReposBackend>(b: &B, id: &str) -> Result<Account> {
    find_account(b, id).filter(Account::is_org).ok_or_else(RError::not_found)
}

/// The account a numeric path id names; `0` and non-numbers name nothing.
fn find_account<B: ReposBackend>(b: &B, id: &str) -> Option<Account> {
    id.parse::<u64>().ok().filter(|&i| i != 0).and_then(|i| b.accounts().by_id(i))
}

/// repos/create-in-org: `POST /organizations/{organization_id}/repos` (repositories.rb:548-723).
pub async fn create_in_org<B: ReposBackend>(
    State(b): State<Arc<B>>,
    Path(org): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.repos_config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        let org = find_org(&*b, &org)?;
        // control_access :create_repo_for_org (org_repo_creator), challenge: true,
        // with set_forbidden_message.
        if principal == Principal::Anonymous {
            return Err(RError::status(401));
        }
        const NEED_ADMIN: &str = "You need admin access to the organization before adding a repository to it.";
        let facts = account_facts(&org);
        // `org.can_create_repository?(user)`: an installation is decided by
        // its grant alone; a user by the org role, then narrowed by the
        // credential (scope `public_repo`, or `administration: write`).
        let user_layer = match &principal {
            Principal::Installation { .. } => true,
            _ => match org_role(&*b, &principal, org.id) {
                Some(OrgRole::Owner) => true,
                Some(OrgRole::Member) => org.members_can_create_repositories,
                None => false,
            },
        };
        if !user_layer {
            return Err(RError::new(403, NEED_ADMIN));
        }
        credential_permits_on_account(&principal, AccountAction::CreatePublicRepo, &facts)
            .map_err(|m| RError::new(403, m.unwrap_or(NEED_ADMIN)))?;
        let data = parse_json(&body, false)?;
        if data.get("public").is_some() && data.get("private").is_some() {
            return Err(RError::new(422, "Cannot send public and private attributes. Pick one."));
        }
        let mut visibility = if requested_public(&data) { Visibility::Public } else { Visibility::Private };
        if let Some(v) = data.get("visibility") {
            match v.as_str().and_then(Visibility::parse) {
                Some(v) => visibility = v,
                None => {
                    return Err(RError::new(
                        422,
                        "Invalid visibility. Valid visibilities are: public, private, internal",
                    ))
                }
            }
        }
        // `creating_private_repo?(attributes) && !access_allowed?(:create_private_repo_for_org, ...)`
        // (repositories.rb:671-675): role org_private_repo_creator, scope `repo`.
        if visibility == Visibility::Private
            && credential_permits_on_account(&principal, AccountAction::CreatePrivateRepo, &facts).is_err()
        {
            return Err(private_repo_denied());
        }
        match service::create(b.repos(), &org, new_repo(&data, visibility), b.now()).await {
            Ok(repo) => created(&*b, &principal, &repo).await,
            Err(CreateError::Invalid(errs)) => Err(invalid(&errs)),
            // `result.error_message` with the (empty) model errors.
            Err(CreateError::Rejected(m)) => Err(RError::new(422, m).with_errors(Vec::new())),
            Err(CreateError::Store(_)) => Err(RError::new(500, CREATE_FAILURE_MESSAGE)),
        }
    })
    .await
}

// ------------------------------------------------------------------ list

fn query_map(raw: &Option<String>) -> (HashMap<String, String>, Vec<(String, String)>) {
    let mut map = HashMap::new();
    let mut ordered = Vec::new();
    for pair in raw.as_deref().unwrap_or("").split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(k.to_owned(), v.to_owned());
        ordered.push((k.to_owned(), v.to_owned()));
    }
    (map, ordered)
}

/// `Repository.sorted_by` (repository.rb:479-508).
fn sort_repos(repos: &mut [Repository], sort: Option<&str>, direction: Option<&str>, default: &str) {
    let sort = sort.filter(|s| !s.is_empty()).unwrap_or(default);
    let asc_default = matches!(sort, "full_name" | "id" | "name");
    let asc = match direction.filter(|d| !d.is_empty()) {
        None => asc_default,
        Some(d) => d.eq_ignore_ascii_case("asc"),
    };
    repos.sort_by(|a, b| {
        let o = match sort {
            "updated" => a.updated_at.cmp(&b.updated_at),
            "pushed" => a.pushed_at.cmp(&b.pushed_at),
            "full_name" => (&a.owner_login, &a.name).cmp(&(&b.owner_login, &b.name)),
            "name" => a.name.cmp(&b.name),
            "id" => a.id.cmp(&b.id),
            _ => a.created_at.cmp(&b.created_at),
        };
        if asc {
            o
        } else {
            o.reverse()
        }
    });
}

fn paginate(
    cfg: &ReposConfig,
    path: &str,
    ordered: &[(String, String)],
    q: &HashMap<String, String>,
    items: Vec<super::body::Obj>,
) -> Response {
    let p = page_params(q);
    let last = items.len().div_ceil(p.per_page).max(1);
    let start = (p.page - 1).saturating_mul(p.per_page);
    let page: Vec<_> = items.into_iter().skip(start).take(p.per_page).collect();
    let mut res = json_response(StatusCode::OK, &page);
    let extra: String = ordered
        .iter()
        .filter(|(k, _)| k != "page" && k != "per_page")
        .map(|(k, v)| format!("{k}={v}&"))
        .collect();
    if let Some(link) = link_header(&format!("{}{}", cfg.api_base, path), &extra, &p, last) {
        res.headers_mut().insert(header::LINK, link);
    }
    res
}

/// repos/list-for-user: `GET /user/{user_id}/repos` (repositories.rb:180-226).
/// Public repositories only, whoever asks.
pub async fn list_for_user<B: ReposBackend>(
    State(b): State<Arc<B>>,
    Path(login): Path<String>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.repos_config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        // `find_user!` on `:user_id` (the router rewrote `/users/:username`).
        let user = find_account(&*b, &login).ok_or_else(RError::not_found)?;
        let (q, ordered) = query_map(&raw);
        let ty = q.get("type").map_or("owner", String::as_str).to_ascii_lowercase();
        let owned = b.repos().list_by_owner(user.id).await.map_err(store_err)?;
        // case type when /all/i, /member/i, /owner/i; no match is
        // `user.public_repositories` sorted by name.
        let (scope, default_sort): (Vec<Repository>, &str) = if ty.contains("all") {
            (owned, "full_name")
        } else if ty.contains("member") {
            (Vec::new(), "full_name")
        } else {
            (owned, "name")
        };
        let mut repos: Vec<Repository> = scope.into_iter().filter(|r| r.visibility.is_public()).collect();
        sort_repos(
            &mut repos,
            q.get("sort").map(String::as_str),
            q.get("direction").map(String::as_str),
            default_sort,
        );
        let mut items = Vec::with_capacity(repos.len());
        for r in &repos {
            let acc = access(&*b, &principal, r);
            let mut h = repository_hash(&cfg, r, hash_options(&acc, false));
            apply_settings(&mut h, &b.repo_settings(r.id).await, false);
            items.push(h);
        }
        Ok(paginate(&cfg, &format!("/user/{login}/repos"), &ordered, &q, items))
    })
    .await
}

/// `ALLOWED_AFFILIATIONS` (repositories.rb:20).
const AFFILIATIONS: [&str; 3] = ["owner", "collaborator", "organization_member"];

/// repos/list-for-authenticated-user: `GET /user/repos`
/// (repositories.rb:43-176, `Repositories.domain.repo_ids_for_actor`,
/// domain.rb:877-943).
///
/// `type` maps onto `affiliation` and `visibility` (and may not be combined
/// with them: 422). Affiliations: `owner` (the user's own repositories),
/// `collaborator` (direct grants), `organization_member` (repositories of
/// the user's organizations the user can reach through the org: owners,
/// teams, base permission). Organization-owned repositories, from any
/// affiliation, need `public_repo` or `read:org` on classic tokens
/// (`list_associated_public_org_owned_repos`); without it only user-owned
/// ones are listed. Private repositories are listed when the caller,
/// credential included, may read them: classic tokens need `repo`
/// (`list_private_repos`), fine-grained tokens and user-to-server tokens
/// the repositories their grant covers (`ProgrammaticActor::RepositoryFilter`).
/// Installations are refused (`allow_integrations: false`). Not modelled:
/// SSO/conditional-access filtering, spam filtering, `since`/`before`.
pub async fn list_for_authenticated_user<B: ReposBackend>(
    State(b): State<Arc<B>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.repos_config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        // control_access :list_repos, challenge: true, allow_integrations: false
        let user_id = match &principal {
            Principal::Actor { id, .. } => *id,
            Principal::Installation { .. } => return Err(RError::new(403, "Resource not accessible by integration")),
            Principal::Anonymous => return Err(RError::status(401)),
        };
        let user = b.accounts().by_id(user_id).ok_or_else(RError::not_found)?;
        let (q, ordered) = query_map(&raw);
        if q.contains_key("type") && (q.contains_key("visibility") || q.contains_key("affiliation")) {
            return Err(RError::new(422, "If you specify visibility or affiliation, you cannot specify type.")
                .with_doc("/rest/reference/repos#list-repositories-for-the-authenticated-user"));
        }
        let all = AFFILIATIONS.join(",");
        let mut default_sort = "full_name";
        let (affiliation, visibility): (String, String) = match q.get("type").map(String::as_str) {
            Some("all") => (all, "all".into()),
            Some("owner") => {
                default_sort = "name";
                ("owner".into(), "all".into())
            }
            Some("public") => (all, "public".into()),
            Some("private") => {
                default_sort = "name";
                (all, "private".into())
            }
            Some("member") => ("collaborator".into(), "all".into()),
            _ => (
                q.get("affiliation").cloned().unwrap_or(all),
                q.get("visibility").cloned().unwrap_or_else(|| "all".into()),
            ),
        };
        let visibility = if ["all", "public", "private"].contains(&visibility.as_str()) { visibility } else { "all".into() };
        let wanted: Vec<&str> = affiliation.split(',').map(str::trim).collect();
        let wants = |a: &str| wanted.contains(&a);

        let classic = principal
            .grant()
            .is_some_and(|g| matches!(g.kind(), CredentialKind::PersonalAccessToken | CredentialKind::OauthApp));
        let include_org_owned = !classic
            || principal.has_account_scope(
                &gitvault_core::auth::account::LIST_ASSOCIATED_PUBLIC_ORG_OWNED_REPOS,
                &AccountFacts { id: user.id, is_org: false },
            );

        // User#associated_repository_ids(including: ...)
        let mut ids: Vec<RepoId> = Vec::new();
        let mut rows: Vec<Repository> = Vec::new();
        if wants("owner") {
            rows.extend(b.repos().list_by_owner(user.id).await.map_err(store_err)?);
        }
        if wants("collaborator") {
            ids.extend(b.abilities().user_grant_repos(user.id).map_err(|_| RError::status(500))?);
        }
        if wants("organization_member") && include_org_owned {
            for org in b.abilities().orgs_of(user.id).map_err(|_| RError::status(500))? {
                for r in b.repos().list_by_owner(org).await.map_err(store_err)? {
                    // Indirect: reachable through the organization (owners,
                    // teams, base permission), not merely public.
                    let overlay = super::Overlay { inner: b.abilities(), id: r.id, facts: r.authz_facts() };
                    let role = gitvault_authz::effective_permission(&overlay, user.id, r.id).ok().and_then(|e| e.role);
                    if role.is_some() {
                        rows.push(r);
                    }
                }
            }
        }
        for id in ids {
            if let Some(r) = b.repos().get(id).await.map_err(store_err)? {
                rows.push(r);
            }
        }
        let mut seen = std::collections::HashSet::new();
        rows.retain(|r| seen.insert(r.id));

        let mut repos: Vec<(Repository, Access)> = rows
            .into_iter()
            .filter(|r| r.active)
            .filter(|r| include_org_owned || r.owner_kind == AccountKind::User)
            .filter(|r| match visibility.as_str() {
                "public" => r.visibility.is_public(),
                "private" => !r.visibility.is_public(),
                _ => true,
            })
            .map(|r| {
                let a = access(&*b, &principal, &r);
                (r, a)
            })
            .filter(|(r, a)| r.visibility.is_public() || a.can_read())
            .collect();
        let mut sorted: Vec<Repository> = repos.iter().map(|(r, _)| r.clone()).collect();
        sort_repos(&mut sorted, q.get("sort").map(String::as_str), q.get("direction").map(String::as_str), default_sort);
        let mut items = Vec::with_capacity(sorted.len());
        for r in &sorted {
            let i = repos.iter().position(|(x, _)| x.id == r.id).expect("listed");
            let (_, acc) = repos.swap_remove(i);
            let mut h = repository_hash(&cfg, r, hash_options(&acc, false));
            apply_settings(&mut h, &b.repo_settings(r.id).await, false);
            items.push(h);
        }
        Ok(paginate(&cfg, "/user/repos", &ordered, &q, items))
    })
    .await
}

/// repos/list-for-org: `GET /organizations/{organization_id}/repos` (repositories.rb:229-386).
pub async fn list_for_org<B: ReposBackend>(
    State(b): State<Arc<B>>,
    Path(login): Path<String>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.repos_config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        let org = find_org(&*b, &login)?;
        let (q, ordered) = query_map(&raw);
        let ty = q.get("type").map_or("all", String::as_str).to_ascii_lowercase();
        // list_private_repos: org members see the private repositories they can read.
        let member = org_role(&*b, &principal, org.id).is_some();
        let owned = b.repos().list_by_owner(org.id).await.map_err(store_err)?;
        let visible: Vec<(Repository, Access)> = owned
            .into_iter()
            .map(|r| {
                let a = access(&*b, &principal, &r);
                (r, a)
            })
            .filter(|(r, a)| r.visibility.is_public() || (member && a.can_read()))
            .collect();
        let selected: Vec<(Repository, Access)> = if ty.contains("public") {
            visible.into_iter().filter(|(r, _)| r.visibility.is_public()).collect()
        } else if ty.contains("private") {
            if member {
                visible.into_iter().filter(|(r, _)| r.visibility == Visibility::Private).collect()
            } else {
                Vec::new()
            }
        } else if ty.contains("internal") {
            // Enterprise membership is not modelled.
            Vec::new()
        } else if ty.contains("member") {
            visible
                .into_iter()
                .filter(|(r, a)| member && (a.role > public_role(r)))
                .collect()
        } else if ty.contains("fork") {
            visible.into_iter().filter(|(r, _)| r.is_fork()).collect()
        } else if ty.contains("source") {
            visible.into_iter().filter(|(r, _)| !r.is_fork()).collect()
        } else {
            visible
        };
        let mut repos: Vec<Repository> = selected.iter().map(|(r, _)| r.clone()).collect();
        sort_repos(
            &mut repos,
            q.get("sort").map(String::as_str),
            q.get("direction").map(String::as_str),
            "id",
        );
        // options[:current_user] is `current_user || User.new`, so
        // permissions are always present.
        let mut items = Vec::with_capacity(repos.len());
        for r in &repos {
            let acc = access(&*b, &principal, r);
            let opts = HashOptions { permissions: Some(acc.role), show_merge_settings: false };
            let mut h = repository_with_custom_properties_hash(&cfg, r, opts);
            apply_settings(&mut h, &b.repo_settings(r.id).await, false);
            items.push(h);
        }
        Ok(paginate(&cfg, &format!("/organizations/{login}/repos"), &ordered, &q, items))
    })
    .await
}

fn public_role(r: &Repository) -> Option<gitvault_authz::RepoRole> {
    r.visibility.is_public().then_some(gitvault_authz::RepoRole::Read)
}

// ---------------------------------------------------------------- update

fn default_branch_error(message: String) -> RError {
    // api_error(:Repository, :default_branch, :invalid, message:): the
    // options hash starts with message, then resource, field, code.
    let mut m = serde_json::Map::new();
    m.insert("message".into(), message.into());
    m.insert("resource".into(), "Repository".into());
    m.insert("field".into(), "default_branch".into());
    m.insert("code".into(), "invalid".into());
    RError::status(422).with_errors(vec![Value::Object(m)])
}

/// repos/update: `PATCH|POST /repositories/{id}` (repositories.rb:885-1225).
///
/// Ported fields: name (rename), description, homepage, has_issues,
/// has_projects, has_wiki, is_template, visibility, private, archived,
/// default_branch. Like legacy, `saved` is reassigned by each step, so a
/// later successful step can mask an earlier failure.
pub async fn update<B: ReposBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.repos_config().clone();
    respond(&cfg, async {
        let principal = authenticate(&*b, &auth, &headers)?;
        // data = receive(Hash)
        let mut data = parse_json(&body, true)?;
        // control_access :edit_repo (repo_administration_writer,
        // repositories.rb:903): 404 when denied, 403 with the credential's
        // message when only a granular credential lacks the permission.
        let stored = find_repo(&*b, &id).await?;
        control_access(&*b, &principal, Action::EditRepo, stored.id)?;
        let acc = access(&*b, &principal, &stored);
        let now = b.now();
        let store = b.repos();
        let owner = b.accounts().by_id(stored.owner_id);
        let mut repo = stored.clone();
        let mut errors: Vec<FieldError> = Vec::new();

        // attributes = attr(data, :description, :homepage, :has_issues, ...)
        let obj = data.as_object().cloned().unwrap_or_default();
        let mut attributes_present = false;
        if obj.contains_key("description") {
            repo.description = coerce_string(obj.get("description"));
            attributes_present = true;
        }
        if obj.contains_key("homepage") {
            repo.homepage = coerce_string(obj.get("homepage"));
            attributes_present = true;
        }
        for (key, slot) in [
            ("has_issues", &mut repo.has_issues),
            ("has_projects", &mut repo.has_projects),
            ("has_wiki", &mut repo.has_wiki),
        ] {
            if let Some(v) = obj.get(key) {
                *slot = truthy(Some(v));
                attributes_present = true;
            }
        }
        // set_template_attribute
        if let Some(v) = obj.get("is_template") {
            repo.is_template = parse_bool(v).unwrap_or(false);
            attributes_present = true;
        }
        let validate_description_length = obj.contains_key("description");

        // has_discussions: `turn_on_discussions` / `turn_off_discussions`
        // (repositories.rb:942-950), a configuration entry, not a column.
        let settings_before = b.repo_settings(stored.id).await;
        let mut settings = settings_before.clone();
        if obj.contains_key("has_discussions") {
            settings.has_discussions = truthy(obj.get("has_discussions"));
        }

        // saved = rename / save / true
        let new_name = obj.get("name").filter(|v| !v.is_null()).map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        });
        let mut saved = if let Some(n) = new_name.filter(|n| *n != stored.name) {
            match service::rename(store, &stored, &mut repo, &n, validate_description_length, now).await {
                Ok(()) => true,
                Err(SaveError::Invalid(e)) => {
                    errors.extend(e);
                    false
                }
                Err(SaveError::Store(e)) => return Err(store_err(e)),
            }
        } else if attributes_present {
            let before = stored.clone();
            match service::save(store, &before, &mut repo, validate_description_length, now).await {
                Ok(()) => true,
                Err(SaveError::Invalid(e)) => {
                    errors.extend(e);
                    false
                }
                Err(SaveError::Store(e)) => return Err(store_err(e)),
            }
        } else {
            true
        };
        let owner_acct = owner.clone().unwrap_or_else(|| Account::user(repo.owner_id, &repo.owner_login));

        // visibility (overrides `private`)
        if let Some(v) = obj.get("visibility").cloned() {
            if let Some(m) = data.as_object_mut() {
                m.remove("private");
            }
            match v.as_str() {
                Some("private") => {
                    data["private"] = Value::Bool(true);
                    if repo.visibility != Visibility::Private {
                        service::set_visibility(store, &mut repo, &owner_acct, Visibility::Private, now)
                            .await
                            .map_err(|m| RError::new(422, m))?;
                        saved = true;
                    }
                }
                Some("public") => {
                    data["private"] = Value::Bool(false);
                }
                Some("internal") if repo.visibility != Visibility::Internal => {
                    service::set_visibility(store, &mut repo, &owner_acct, Visibility::Internal, now)
                        .await
                        .map_err(|m| RError::new(422, m))?;
                    saved = true;
                }
                _ => {}
            }
        }

        // private
        if let Some(p) = data.get("private") {
            let p = parse_bool(p).unwrap_or(false);
            let public = repo.visibility.is_public();
            if (p && public) || (!p && !public) {
                let locked = repo.is_fork()
                    && service::matches_root_visibility(store, &repo).await.map_err(store_err)?;
                if locked {
                    let (current, attempted) = if public { ("Public", "private") } else { ("Private", "public") };
                    errors.push(FieldError::new("base", format!("{current} forks can't be made {attempted}")));
                    return Err(RError::status(422).with_errors(validation_errors(&errors)));
                }
                let target = repo.visibility.toggled();
                service::set_visibility(store, &mut repo, &owner_acct, target, now)
                    .await
                    .map_err(|m| RError::new(422, m))?;
                saved = true;
            }
        }

        // archived
        if let Some(a) = obj.get("archived") {
            match parse_bool(a) {
                Some(true) if !repo.archived => {
                    service::set_archived(store, &mut repo, true, now).await.map_err(store_err)?;
                    saved = true;
                }
                Some(false) if repo.archived => {
                    if service::unarchive_blocked(&owner_acct) {
                        return Err(RError::new(
                            422,
                            "Repository cannot be unarchived because its parent organization is archived.",
                        ));
                    }
                    service::set_archived(store, &mut repo, false, now).await.map_err(store_err)?;
                    saved = true;
                }
                _ => {}
            }
        }

        // update_merge_settings (repositories.rb:1062-1121): each key
        // present is parsed, absent keys keep their value.
        let flag = |k: &str| obj.get(k).map(|v| parse_bool(v).unwrap_or(false));
        let text = |k: &str| match obj.get(k) {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(other) => Some(other.to_string()),
        };
        let merge_update = MergeSettingsUpdate {
            allow_merge_commit: flag("allow_merge_commit"),
            allow_squash_merge: flag("allow_squash_merge"),
            allow_rebase_merge: flag("allow_rebase_merge"),
            allow_auto_merge: flag("allow_auto_merge"),
            delete_branch_on_merge: flag("delete_branch_on_merge"),
            allow_update_branch: flag("allow_update_branch"),
            use_squash_pr_title_as_default: flag("use_squash_pr_title_as_default"),
            squash_merge_commit_title: text("squash_merge_commit_title"),
            squash_merge_commit_message: text("squash_merge_commit_message"),
            merge_commit_title: text("merge_commit_title"),
            merge_commit_message: text("merge_commit_message"),
        };
        let linear_history = b.linear_history_required(repo.id).await;
        settings = merge_update.apply(&settings, linear_history).map_err(|e| {
            let mut m = serde_json::Map::new();
            m.insert("resource".into(), "Repository".into());
            m.insert("code".into(), "invalid".into());
            m.insert("field".into(), "merge_commit_allowed".into());
            m.insert("message".into(), format!("{} ({})", e.message(), e.reason()).into());
            RError::status(422)
                .with_errors(vec![Value::Object(m)])
                .with_doc("/rest/repos/repos#update-a-repository")
        })?;
        if settings != settings_before {
            b.save_repo_settings(repo.id, &settings_before, &settings).await.map_err(|m| RError::new(422, m))?;
        }

        // default_branch: "have to go through a model method to update git"
        let empty = b.repo_is_empty(repo.id).await;
        let requested = obj.get("default_branch");
        let attempt = empty || requested.and_then(Value::as_str) != Some(repo.default_branch.as_str());
        if let (true, Some(nb)) = (attempt, requested.filter(|v| truthy(Some(v)))) {
            let new_branch = match nb {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let switched = saved
                && !empty
                && !new_branch.starts_with("refs/heads/")
                && b.branch_exists(repo.id, &new_branch).await;
            if switched {
                repo.default_branch = new_branch.clone();
                repo.updated_at = now;
                service::update_stored(store, repo.id, |r| {
                    r.default_branch = new_branch;
                    r.updated_at = now;
                })
                .await
                .map_err(store_err)?;
            } else {
                if !empty && new_branch == repo.default_branch {
                    return full_body(&*b, &repo, hash_options(&acc, true)).await;
                }
                let message = if empty {
                    "Cannot update default branch for an empty repository. \
                     Please init the repository and push first."
                        .to_owned()
                } else if new_branch.starts_with("refs/heads/") {
                    "Sorry, branch names starting with 'refs/heads/' are not allowed.".to_owned()
                } else {
                    format!(
                        "The branch {new_branch} was not found. \
                         Please push that ref first or create it via the Git Data API."
                    )
                };
                return Err(default_branch_error(message));
            }
        }

        if saved {
            let acc = access(&*b, &principal, &repo);
            full_body(&*b, &repo, hash_options(&acc, acc.view_merge_settings())).await
        } else {
            Err(RError::status(422).with_errors(validation_errors(&errors)))
        }
    })
    .await
}
