//! Repository and organization rulesets, rule suites and branch rules
//! (`app/api/repository_rules.rb`, cited as RR:<line>).

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use gitvault_api::platform::pagination::{cgi_escape, LinkCollection, Paginator, DEFAULT_PER_PAGE, MAX_PER_PAGE};
use gitvault_api::response::json_response;
use gitvault_api::shared::request::{allowed, find_repo, principal, Authed};
use gitvault_api::Backend;
use gitvault_core::auth::{Action, Credential, Principal};
use gitvault_core::error::StorageError;
use gitvault_core::ports::RepoInfo;
use gitvault_core::rulesets::ruleset_matches;
use gitvault_orgs::{MemberRole, OrgError, OrgId, OrgStore, Organization, UserId};

use crate::body;
use crate::handlers::{credential_denied, repo_access, storage, R};
use crate::ruleset::{self, Enforcement, PatchContext, PatchError, RulesetRecord, RulesetSource};
use crate::serial::{Fail, Json, Obj};
use crate::views::{self, RequestSource, RulesetView};
use crate::{ActorDirectory, PolicySource, ProtectionBackend, RepoPolicy, RuleSuiteQuery, RuleSuiteStore, RulesetWriter};

type St<B> = State<Arc<B>>;
type P1 = Path<String>;
type P2 = Path<(String, String)>;

/// `RULESET_TARGETS` (RR:10).
const RULESET_TARGETS: &[&str] = &["branch", "push", "tag", "repository"];

async fn run<B: ProtectionBackend>(b: &B, f: impl std::future::Future<Output = R>) -> Response {
    match f.await {
        Ok(r) => r,
        Err(e) => e.render(b.api().config()),
    }
}

fn ok(body: &impl serde::Serialize) -> Response {
    json_response(StatusCode::OK, body)
}

fn query(raw: &Option<String>) -> Vec<(String, String)> {
    body::query_pairs(raw.as_deref())
}

fn param<'a>(q: &'a [(String, String)], k: &str) -> Option<&'a str> {
    q.iter().find(|(qk, _)| qk == k).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
}

/// `params[:includes_parents].present? ? parse_bool(...) : true`.
fn include_parents(q: &[(String, String)]) -> bool {
    match param(q, "includes_parents") {
        None => true,
        v => body::parse_bool(v).unwrap_or(false),
    }
}

/// `targets` (RR:105-112): a comma list, each one of `RULESET_TARGETS`.
fn targets(q: &[(String, String)]) -> R<Vec<String>> {
    let Some(raw) = q.iter().find(|(k, _)| k == "targets").map(|(_, v)| v.as_str()) else {
        return Ok(RULESET_TARGETS.iter().map(|s| (*s).to_owned()).collect());
    };
    let mut ts: Vec<String> = Vec::new();
    // Ruby `"".split(",")` is `[]`: all targets.
    for t in raw.split(',').map(str::trim).filter(|_| !raw.is_empty()) {
        if !ts.iter().any(|x| x == t) {
            ts.push(t.to_owned());
        }
    }
    if !ts.iter().all(|t| RULESET_TARGETS.contains(&t.as_str())) {
        return Err(Fail::new(422, "Invalid target found"));
    }
    if ts.is_empty() {
        ts = RULESET_TARGETS.iter().map(|s| (*s).to_owned()).collect();
    }
    Ok(ts)
}

/// `paginate_rel` over an array, with the `Link` header.
fn paginated<B: ProtectionBackend>(b: &B, path: &str, raw: &Option<String>, items: Vec<Obj>) -> Response {
    let q = query(raw);
    let mut pager = Paginator::new(param(&q, "page"), param(&q, "per_page"));
    pager.collection_size = Some(items.len() as u64);
    let page: Vec<Json> =
        items.into_iter().skip(pager.offset() as usize).take(pager.per_page as usize).map(Json::O).collect();
    let mut res = ok(&page);
    let mut links = LinkCollection::new(format!("{}{path}", b.api().config().api_base), raw.as_deref());
    pager.add_links(&mut links, false);
    if let Some(v) = links.to_header() {
        res.headers_mut().insert(header::LINK, v);
    }
    res
}

// ------------------------------------------------------------------ scopes

struct RepoScope {
    p: Principal,
    repo: RepoInfo,
    policy: RepoPolicy,
    org: Option<Organization>,
}

impl RepoScope {
    fn full_name(&self) -> String {
        format!("{}/{}", self.repo.owner_login, self.repo.name)
    }
    fn source(&self) -> RulesetSource {
        RulesetSource::Repository(self.repo.id)
    }
    fn path(&self, suffix: &str) -> String {
        format!("/repositories/{}{suffix}", self.repo.id.get())
    }
}

async fn get_org<B: ProtectionBackend>(b: &B, id: u64) -> R<Organization> {
    match b.orgs().get_org(OrgId(id)).await {
        Ok(o) => Ok(o),
        Err(OrgError::OrgNotFound(_)) => Err(Fail::not_found()),
        Err(_) => Err(Fail::status(500)),
    }
}

fn is_owner(org: &Organization, user: Option<u64>) -> bool {
    user.is_some_and(|u| org.member_role(UserId(u)) == Some(MemberRole::Owner))
}

/// `find_repo!`, `control_access` (`:get_repo` is `ReadRefs`;
/// `:update_repository_rulesets` is `repo_protection_writer`, `AdminRepo`),
/// then `ensure_plan_supports_rules!` (RR:85-89 of the dependency).
async fn repo_scope<B: ProtectionBackend>(b: &B, a: &Authed, h: &HeaderMap, id: &str, action: Action) -> R<RepoScope> {
    let api = b.api();
    let p = principal(a, api.authn(), h)?;
    let repo = find_repo(api, id).await?;
    repo_access(api, &p, &repo, action)?;
    let policy = b.policy().repo(&repo, p.actor_id()).await.map_err(storage)?;
    if !policy.plan_supports_protected_branches {
        return Err(Fail::new(403, "Upgrade to GitVault Pro or make this repository public to enable this feature."));
    }
    let org = match policy.owner_org {
        Some(o) => Some(get_org(b, o).await?),
        None => None,
    };
    Ok(RepoScope { p, repo, policy, org })
}

/// `find_org!` and `control_access :manage_organization_ref_rules` (an
/// organization owner, with a full credential).
async fn org_scope<B: ProtectionBackend>(b: &B, a: &Authed, h: &HeaderMap, id: &str) -> R<(Principal, Organization)> {
    let p = principal(a, b.api().authn(), h)?;
    let org_id = body::int_id(id).ok_or_else(Fail::not_found)?;
    let org = get_org(b, org_id).await?;
    let owner = |uid: u64| org.member_role(UserId(uid)) == Some(MemberRole::Owner);
    match &p {
        Principal::Actor { id, credential: Credential::Full } if owner(*id) => Ok((p, org)),
        _ => Err(credential_denied(&p, owner)),
    }
}

/// `ensure_plan_supports_org_rulesets!` (dependency :99-103).
async fn org_plan<B: ProtectionBackend>(b: &B, org: &Organization) -> R<crate::OrgPolicy> {
    let pol = b.policy().org(org.id.0).await.map_err(storage)?;
    if !pol.plan_supports_rulesets {
        return Err(Fail::new(403, "Upgrade to GitVault Team to enable this feature."));
    }
    Ok(pol)
}

/// `ensure_plan_supports_org_and_enterprise_rules!` (dependency :92-96).
async fn org_enterprise_plan<B: ProtectionBackend>(b: &B, org: &Organization) -> R<()> {
    let pol = b.policy().org(org.id.0).await.map_err(storage)?;
    if !pol.plan_supports_enterprise_rulesets {
        return Err(Fail::new(403, "Upgrade to GitVault Enterprise to enable this feature."));
    }
    Ok(())
}

/// `load_rulesets(repo, include_inherited:, targets:)`: the repository's own
/// rulesets, then the organization's that apply to it.
async fn load_repo_rulesets<B: ProtectionBackend>(b: &B, s: &RepoScope, inherited: bool, targets: &[String]) -> R<Vec<RulesetRecord>> {
    let mut out = b.rulesets().list(s.source()).await.map_err(storage)?;
    if inherited {
        if let Some(org) = &s.org {
            let theirs = b.rulesets().list(RulesetSource::Organization(org.id.0)).await.map_err(storage)?;
            out.extend(theirs.into_iter().filter(|r| r.applies_to_repo(s.repo.id, &s.repo.name)));
        }
    }
    out.retain(|r| targets.contains(&r.target));
    Ok(out)
}

// --------------------------------------------------------------- rendering

fn source_name(s: &RepoScope, r: &RulesetRecord) -> String {
    match r.source {
        RulesetSource::Repository(_) => s.full_name(),
        RulesetSource::Organization(_) => s.org.as_ref().map(|o| o.login.clone()).unwrap_or_default(),
    }
}

/// `allowed_ruleset_bypass_modes` for the current user on a repository
/// request, as `current_user_can_bypass` (`hash_builder.rb:47-58`).
fn can_bypass<B: ProtectionBackend>(b: &B, s: &RepoScope, r: &RulesetRecord, user: u64) -> &'static str {
    let api = b.api();
    let who = Principal::actor(user);
    let can_write = allowed(api, &who, Action::ReadRefs, s.repo.id) && allowed(api, &who, Action::WriteRef, s.repo.id);
    let is_admin = allowed(api, &who, Action::ReadRefs, s.repo.id) && allowed(api, &who, Action::AdminRepo, s.repo.id);
    let org_admin = s.org.as_ref().is_some_and(|o| is_owner(o, Some(user)));
    let roles = b.repository_roles();
    let mut modes: Vec<&str> = Vec::new();
    for a in &r.bypass_actors {
        let hit = match (a.actor_type.as_str(), a.actor_id) {
            ("User", Some(id)) => can_write && id == user,
            ("RepositoryRole", Some(id)) => match roles.role(id) {
                gitvault_core::rulesets::RepoRole::Write => can_write || is_admin,
                gitvault_core::rulesets::RepoRole::Maintain | gitvault_core::rulesets::RepoRole::Admin => is_admin,
                gitvault_core::rulesets::RepoRole::Custom(_) => false,
            },
            ("OrganizationAdmin", _) => org_admin,
            _ => false,
        };
        if hit {
            modes.push(a.bypass_mode.as_str());
        }
    }
    if modes.contains(&"always") {
        "always"
    } else if modes.contains(&"pull_request") {
        "pull_requests_only"
    } else if modes.contains(&"exempt") {
        "exempt"
    } else {
        "never"
    }
}

fn repo_view<'a, B: ProtectionBackend>(b: &'a B, s: &'a RepoScope, full: &'a str, r: &RulesetRecord) -> RulesetView<'a> {
    RulesetView {
        cfg: b.api().config(),
        settings: b.settings(),
        request: RequestSource::Repo { full_name: full },
        source_name: source_name(s, r),
    }
}

/// `repository_ruleset_hash` for a repository request.
fn repo_full_hash<B: ProtectionBackend>(b: &B, s: &RepoScope, r: &RulesetRecord) -> Obj {
    let full = s.full_name();
    let user = s.p.actor_id();
    let show_bypass = match r.source {
        RulesetSource::Repository(_) => user.is_some_and(|u| {
            let who = Principal::actor(u);
            allowed(b.api(), &who, Action::ReadRefs, s.repo.id) && allowed(b.api(), &who, Action::AdminRepo, s.repo.id)
        }),
        RulesetSource::Organization(_) => s.org.as_ref().is_some_and(|o| is_owner(o, user)),
    };
    let bypass = user.map(|u| can_bypass(b, s, r, u));
    repo_view(b, s, &full, r).full(r, show_bypass, bypass, false)
}

fn org_view<'a, B: ProtectionBackend>(b: &'a B, org: &'a Organization) -> RulesetView<'a> {
    RulesetView {
        cfg: b.api().config(),
        settings: b.settings(),
        request: RequestSource::Org { login: &org.login },
        source_name: org.login.clone(),
    }
}

// ------------------------------------------------------------------ writes

fn patch_error(e: PatchError) -> Fail {
    match e {
        PatchError::Message(m) => Fail::error_string(m),
        PatchError::List(l) => Fail::errors(l),
    }
}

/// `update_repository_ruleset` (dependency :10-33): patch, validate, save.
async fn apply<B: ProtectionBackend>(b: &B, mut rec: RulesetRecord, data: &body::Body, supports_evaluate: bool) -> R<RulesetRecord> {
    ruleset::patch(&mut rec, data, &PatchContext { supports_evaluate }).map_err(patch_error)?;
    let siblings = b.rulesets().list(rec.source).await.map_err(storage)?;
    // validates_uniqueness_of :name, scope: :source, case_sensitive: false
    if siblings.iter().any(|o| o.id != rec.id && o.name.to_lowercase() == rec.name.to_lowercase()) {
        return Err(Fail::errors(vec!["Name must be unique".into()]));
    }
    let now = b.now();
    if rec.id == 0 {
        rec.created_at = now;
    }
    rec.updated_at = now;
    match b.rulesets().save(rec).await {
        Ok(r) => Ok(r),
        Err(StorageError::Conflict { .. }) => Err(Fail::errors(vec!["Name must be unique".into()])),
        Err(e) => Err(storage(e)),
    }
}

/// `Repositories.domain.rulesets.limit_reached?`: the source's own rulesets
/// at `RULESET_LIMIT`.
async fn limit_reached<B: ProtectionBackend>(b: &B, source: RulesetSource) -> R<bool> {
    let n = b.rulesets().list(source).await.map_err(storage)?.len();
    Ok(n >= b.settings().ruleset_limit)
}

fn ensure_writable(repo: &RepoInfo) -> R<()> {
    if repo.archived {
        return Err(Fail::new(403, "Repository was archived so is read-only."));
    }
    if repo.locked {
        return Err(Fail::new(403, "Repository has been locked."));
    }
    Ok(())
}

// ------------------------------------------------------------- rule suites

/// `check_rule_suite_filters` (RR:507-547). `Err(Ok(response))` is the
/// empty list legacy delivers for an unknown actor or ruleset.
async fn suite_filters<B: ProtectionBackend>(
    b: &B,
    q: &[(String, String)],
    source: RulesetSource,
) -> Result<RuleSuiteQuery, R> {
    let mut out = RuleSuiteQuery { ref_name: param(q, "ref").map(str::to_owned), ..RuleSuiteQuery::default() };
    if let Some(login) = param(q, "actor_name") {
        let users = b.actors().users_by_login(&[login.to_owned()]).await.map_err(|e| Err(storage(e)))?;
        match users.first() {
            Some(u) => out.actor_id = Some(u.id),
            None => return Err(Ok(ok(&Vec::<Value>::new()))),
        }
    }
    out.time_period = match param(q, "time_period") {
        Some(t @ ("hour" | "day" | "week" | "month")) => t.to_owned(),
        _ => "day".into(),
    };
    if let Some(rid) = param(q, "ruleset_id") {
        let own = b.rulesets().list(source).await.map_err(|e| Err(storage(e)))?;
        match rid.parse::<u64>().ok().filter(|id| own.iter().any(|r| r.id == *id)) {
            Some(id) => out.ruleset_id = Some(id),
            None => return Err(Ok(ok(&Vec::<Value>::new()))),
        }
    }
    out.rule_suite_result = match param(q, "rule_suite_result") {
        Some(r @ ("all" | "pass" | "fail" | "bypass")) => r.to_owned(),
        _ => "all".into(),
    };
    out.evaluate_status = match param(q, "evaluate_status") {
        None => "all".into(),
        Some(e @ ("all" | "active" | "evaluate")) => e.to_owned(),
        Some(_) => return Err(Err(Fail::new(422, "Invalid evaluate_status. Must be one of: all, active, evaluate"))),
    };
    // `params[:per_page].to_i`, capped at MAX_PER_PAGE.
    out.per_page = match q.iter().find(|(k, _)| k == "per_page") {
        Some((_, v)) => ruby_to_i(v).max(0) as u64,
        None => DEFAULT_PER_PAGE,
    }
    .min(MAX_PER_PAGE);
    out.page = ruby_to_i(param(q, "page").unwrap_or("0")).max(0) as u64;
    Ok(out)
}

/// Ruby `String#to_i`: leading digits, 0 otherwise.
fn ruby_to_i(s: &str) -> i64 {
    let s = s.trim_start();
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let n: i64 = digits.parse().unwrap_or(0);
    if neg {
        -n
    } else {
        n
    }
}

/// `build_pagination_link_headers` (dependency :78-82): first and prev when
/// `page > 1`, next when there is more.
fn suite_links(api_base: &str, path: &str, raw: &Option<String>, q: &RuleSuiteQuery, has_more: bool) -> Option<HeaderValue> {
    let base = query(raw);
    let link = |page: u64, rel: &str| {
        let mut params = base.clone();
        for (k, v) in [("page", page.to_string()), ("per_page", q.per_page.to_string())] {
            match params.iter_mut().find(|(pk, _)| pk == k) {
                Some(e) => e.1 = v,
                None => params.push((k.to_owned(), v)),
            }
        }
        let qs: Vec<String> = params.iter().map(|(k, v)| format!("{}={}", cgi_escape(k), cgi_escape(v))).collect();
        format!("<{api_base}{path}?{}>; rel=\"{rel}\"", qs.join("&"))
    };
    let mut links = Vec::new();
    if q.page > 1 {
        links.push(link(1, "first"));
        links.push(link(q.page - 1, "prev"));
    }
    if has_more {
        links.push(link(q.page + 1, "next"));
    }
    if links.is_empty() {
        None
    } else {
        HeaderValue::from_str(&links.join(", ")).ok()
    }
}

async fn list_suites<B: ProtectionBackend>(b: &B, source: RulesetSource, path: String, raw: Option<String>, repository: Option<String>, org: Option<u64>) -> R {
    let q = query(&raw);
    let mut filters = match suite_filters(b, &q, source).await {
        Ok(f) => f,
        Err(early) => return early,
    };
    // An unknown repository name filters nothing (`find_by` returns nil, RR:282-284).
    if let (Some(name), Some(org)) = (repository, org) {
        filters.repository_id = b.actors().org_repository(org, &name).await.map_err(storage)?.map(|r| r.get());
    }
    let mut store_q = filters.clone();
    store_q.page = filters.page.max(1);
    let (suites, has_more) = match b.suites().list(source, &store_q).await {
        Ok(v) => v,
        Err(StorageError::Unavailable) => {
            return Err(Fail::new(408, "This query timed out. Please adjust your filters or try a shorter time period."))
        }
        Err(e) => return Err(storage(e)),
    };
    let body: Vec<Json> = suites.iter().map(|s| Json::O(views::simple_suite(s))).collect();
    let mut res = ok(&body);
    if let Some(v) = suite_links(&b.api().config().api_base, &path, &raw, &filters, has_more) {
        res.headers_mut().insert(header::LINK, v);
    }
    Ok(res)
}

async fn get_suite<B: ProtectionBackend>(b: &B, source: RulesetSource, id: &str) -> R {
    let not_found = || Fail::new(404, "Rule suite not found");
    let id = body::int_id(id).ok_or_else(not_found)?;
    let s = b.suites().get(source, id).await.map_err(storage)?.ok_or_else(not_found)?;
    Ok(ok(&views::suite(&s)))
}

// ---------------------------------------------------------------- handlers

/// RR:12-62, `repos/get-repo-rule-suites`. Flag `rule_api_admin_read_access`
/// off: `update_repository_rulesets`.
pub async fn repo_suites<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): P1, RawQuery(raw): RawQuery) -> Response {
    run(&*b, async {
        let s = repo_scope(&*b, &a, &h, &id, Action::AdminRepo).await?;
        list_suites(&*b, s.source(), s.path("/rulesets/rule-suites"), raw, None, None).await
    })
    .await
}

/// RR:64-91, `repos/get-repo-rule-suite`.
pub async fn repo_suite<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, sid)): P2) -> Response {
    run(&*b, async {
        let s = repo_scope(&*b, &a, &h, &id, Action::AdminRepo).await?;
        get_suite(&*b, s.source(), &sid).await
    })
    .await
}

/// RR:93-119, `repos/get-repo-rulesets`: own and inherited rulesets; an
/// inherited one only when active.
pub async fn repo_list<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): P1, RawQuery(raw): RawQuery) -> Response {
    run(&*b, async {
        let s = repo_scope(&*b, &a, &h, &id, Action::ReadRefs).await?;
        let q = query(&raw);
        let inherited = include_parents(&q);
        let ts = targets(&q)?;
        let mut sets = load_repo_rulesets(&*b, &s, inherited, &ts).await?;
        sets.retain(|r| r.enforcement == Enforcement::Active || r.source == s.source());
        let full = s.full_name();
        let items = sets.iter().map(|r| repo_view(&*b, &s, &full, r).simple(r, false)).collect();
        Ok(paginated(&*b, &s.path("/rulesets"), &raw, items))
    })
    .await
}

/// RR:121-142, `repos/create-repo-ruleset`: 201.
pub async fn repo_create<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): P1, raw: Bytes) -> Response {
    run(&*b, async {
        let s = repo_scope(&*b, &a, &h, &id, Action::AdminRepo).await?;
        ensure_writable(&s.repo)?;
        let data = body::check_ruleset_body(&raw, true)?;
        if limit_reached(&*b, s.source()).await? {
            return Err(Fail::error_string("The ruleset limit has been reached."));
        }
        let rec = apply(&*b, RulesetRecord::new(s.source()), &data, s.policy.supports_evaluate).await?;
        Ok(json_response(StatusCode::CREATED, &repo_full_hash(&*b, &s, &rec)))
    })
    .await
}

/// RR:144-168, `repos/get-repo-ruleset`.
pub async fn repo_get<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, rid)): P2, RawQuery(raw): RawQuery) -> Response {
    run(&*b, async {
        let s = repo_scope(&*b, &a, &h, &id, Action::ReadRefs).await?;
        // `params[:ruleset_id].to_i`
        let rid = ruby_to_i(&rid).max(0) as u64;
        let q = query(&raw);
        let found = if include_parents(&q) {
            let all: Vec<String> = RULESET_TARGETS.iter().map(|t| (*t).to_owned()).collect();
            load_repo_rulesets(&*b, &s, true, &all)
                .await?
                .into_iter()
                .find(|r| r.id == rid && (r.enforcement == Enforcement::Active || r.source == s.source()))
        } else {
            b.rulesets().list(s.source()).await.map_err(storage)?.into_iter().find(|r| r.id == rid)
        };
        let r = found.ok_or_else(Fail::not_found)?;
        Ok(ok(&repo_full_hash(&*b, &s, &r)))
    })
    .await
}

async fn own_ruleset<B: ProtectionBackend>(b: &B, source: RulesetSource, rid: &str) -> R<RulesetRecord> {
    let rid = body::int_id(rid).ok_or_else(Fail::not_found)?;
    b.rulesets().list(source).await.map_err(storage)?.into_iter().find(|r| r.id == rid).ok_or_else(Fail::not_found)
}

/// RR:170-188, `repos/update-repo-ruleset`: the body is received before the
/// ruleset is looked up.
pub async fn repo_update<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, rid)): P2, raw: Bytes) -> Response {
    run(&*b, async {
        let s = repo_scope(&*b, &a, &h, &id, Action::AdminRepo).await?;
        ensure_writable(&s.repo)?;
        let data = body::check_ruleset_body(&raw, false)?;
        let rec = own_ruleset(&*b, s.source(), &rid).await?;
        let rec = apply(&*b, rec, &data, s.policy.supports_evaluate).await?;
        Ok(ok(&repo_full_hash(&*b, &s, &rec)))
    })
    .await
}

/// RR:190-208, `repos/delete-repo-ruleset`: 204.
pub async fn repo_delete<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, rid)): P2) -> Response {
    run(&*b, async {
        let s = repo_scope(&*b, &a, &h, &id, Action::AdminRepo).await?;
        ensure_writable(&s.repo)?;
        let rec = own_ruleset(&*b, s.source(), &rid).await?;
        b.rulesets().delete(s.source(), rec.id).await.map_err(storage)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

/// RR:210-235, `repos/get-branch-rules`: the rules of active rulesets whose
/// conditions match `refs/heads/<branch>`. The branch need not exist.
pub async fn branch_rules<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, branch)): P2, RawQuery(raw): RawQuery) -> Response {
    run(&*b, async {
        let s = repo_scope(&*b, &a, &h, &id, Action::ReadRefs).await?;
        let ref_name = format!("refs/heads/{branch}");
        let all: Vec<String> = RULESET_TARGETS.iter().map(|t| (*t).to_owned()).collect();
        let sets = load_repo_rulesets(&*b, &s, true, &all).await?;
        let mut items = Vec::new();
        for r in sets.iter().filter(|r| r.enforcement == Enforcement::Active) {
            if ruleset_matches(&r.to_core(&b.repository_roles()), &ref_name, Some(&s.repo.default_branch)) {
                let name = source_name(&s, r);
                items.extend(r.rules.iter().map(|rule| views::rule_with_source(rule, r, &name)));
            }
        }
        Ok(paginated(&*b, &s.path(&format!("/rules/branches/{branch}")), &raw, items))
    })
    .await
}

/// RR:237-261, `repos/get-org-rulesets`. Organizations have no parents here
/// (enterprise rulesets are not ported).
pub async fn org_list<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): P1, RawQuery(raw): RawQuery) -> Response {
    run(&*b, async {
        let (_, org) = org_scope(&*b, &a, &h, &id).await?;
        org_plan(&*b, &org).await?;
        let q = query(&raw);
        let ts = targets(&q)?;
        let mut sets = b.rulesets().list(RulesetSource::Organization(org.id.0)).await.map_err(storage)?;
        sets.retain(|r| ts.contains(&r.target));
        let v = org_view(&*b, &org);
        let items = sets.iter().map(|r| v.simple(r, true)).collect();
        Ok(paginated(&*b, &format!("/organizations/{}/rulesets", org.id.0), &raw, items))
    })
    .await
}

/// RR:263-297, `repos/get-org-rule-suites`.
pub async fn org_suites<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): P1, RawQuery(raw): RawQuery) -> Response {
    run(&*b, async {
        let (_, org) = org_scope(&*b, &a, &h, &id).await?;
        org_enterprise_plan(&*b, &org).await?;
        let q = query(&raw);
        let repo = param(&q, "repository_name").map(str::to_owned);
        let source = RulesetSource::Organization(org.id.0);
        list_suites(&*b, source, format!("/organizations/{}/rulesets/rule-suites", org.id.0), raw, repo, Some(org.id.0)).await
    })
    .await
}

/// RR:299-320, `repos/create-org-ruleset`: 201.
pub async fn org_create<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path(id): P1, raw: Bytes) -> Response {
    run(&*b, async {
        let (p, org) = org_scope(&*b, &a, &h, &id).await?;
        let pol = org_plan(&*b, &org).await?;
        let data = body::check_ruleset_body(&raw, true)?;
        let source = RulesetSource::Organization(org.id.0);
        if limit_reached(&*b, source).await? {
            return Err(Fail::error_string("The ruleset limit has been reached."));
        }
        let rec = apply(&*b, RulesetRecord::new(source), &data, pol.plan_supports_enterprise_rulesets).await?;
        let show = is_owner(&org, p.actor_id());
        Ok(json_response(StatusCode::CREATED, &org_view(&*b, &org).full(&rec, show, None, show)))
    })
    .await
}

/// RR:322-342, `repos/get-org-rule-suite`.
pub async fn org_suite<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, sid)): P2) -> Response {
    run(&*b, async {
        let (_, org) = org_scope(&*b, &a, &h, &id).await?;
        org_enterprise_plan(&*b, &org).await?;
        get_suite(&*b, RulesetSource::Organization(org.id.0), &sid).await
    })
    .await
}

/// RR:344-357, `repos/get-org-ruleset`.
pub async fn org_get<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, rid)): P2) -> Response {
    run(&*b, async {
        let (p, org) = org_scope(&*b, &a, &h, &id).await?;
        org_plan(&*b, &org).await?;
        let rec = own_ruleset(&*b, RulesetSource::Organization(org.id.0), &rid).await?;
        let show = is_owner(&org, p.actor_id());
        Ok(ok(&org_view(&*b, &org).full(&rec, show, None, show)))
    })
    .await
}

/// RR:359-376, `repos/update-org-ruleset`.
pub async fn org_update<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, rid)): P2, raw: Bytes) -> Response {
    run(&*b, async {
        let (p, org) = org_scope(&*b, &a, &h, &id).await?;
        let pol = org_plan(&*b, &org).await?;
        let data = body::check_ruleset_body(&raw, false)?;
        let rec = own_ruleset(&*b, RulesetSource::Organization(org.id.0), &rid).await?;
        let rec = apply(&*b, rec, &data, pol.plan_supports_enterprise_rulesets).await?;
        let show = is_owner(&org, p.actor_id());
        Ok(ok(&org_view(&*b, &org).full(&rec, show, None, show)))
    })
    .await
}

/// RR:378-395, `repos/delete-org-ruleset`: 204.
pub async fn org_delete<B: ProtectionBackend>(State(b): St<B>, a: Authed, h: HeaderMap, Path((id, rid)): P2) -> Response {
    run(&*b, async {
        let (_, org) = org_scope(&*b, &a, &h, &id).await?;
        org_plan(&*b, &org).await?;
        let source = RulesetSource::Organization(org.id.0);
        let rec = own_ruleset(&*b, source, &rid).await?;
        b.rulesets().delete(source, rec.id).await.map_err(storage)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_i_reads_leading_digits() {
        assert_eq!(ruby_to_i("12abc"), 12);
        assert_eq!(ruby_to_i("abc"), 0);
        assert_eq!(ruby_to_i("-3"), -3);
    }

    #[test]
    fn targets_validate() {
        let q = vec![("targets".to_owned(), "branch, tag,branch".to_owned())];
        assert_eq!(targets(&q).unwrap(), vec!["branch", "tag"]);
        let q = vec![("targets".to_owned(), "branch,nope".to_owned())];
        assert_eq!(targets(&q).unwrap_err().message, "Invalid target found");
    }
}
