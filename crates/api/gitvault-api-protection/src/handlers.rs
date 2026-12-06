//! Classic branch protection handlers (`app/api/repository_branches.rb`,
//! cited as RB:<line>).
//!
//! Every endpoint runs the same prelude, in legacy order:
//! 1. (deletes and the two `POST` toggles) the body is received first;
//! 2. `find_repo!`;
//! 3. `ensure_plan_supports_protected_branches!` (feature flag
//!    `bp_check_access_before_plan` off: before access control);
//! 4. `repo.heads.find(splat)`, and `pass` when it is missing but
//!    `splat + suffix` is a branch;
//! 5. `control_access :read_branch_protection` / `:update_branch_protection`
//!    (`repo_protection_reader` / `_writer`: may edit repo protections,
//!    which is `Action::AdminRepo` here);
//! 6. writes: `ensure_user_can_update_branch_protection!`;
//! 7. `ensure_branch_exists!` / `ensure_branch_exists_and_is_protected!` and
//!    the per-setting `ensure_*_enabled!`;
//! 8. writes: `ensure_repo_writable!`, then the body.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

use gitvault_api::response::json_response;
use gitvault_api::shared::request::{allowed, find_repo, principal, Authed};
use gitvault_api::Backend;
use gitvault_core::auth::{Action, Credential, Principal};
use gitvault_core::error::StorageError;
use gitvault_core::ports::{RefStore, RepoInfo};
use gitvault_core::refs::RefName;

use crate::body;
use crate::model::{self, ActorSet, Level, ProtectionRecord, StatusCheck};
use crate::serial::{custom_error, Fail, Json, Obj};
use crate::views::{ProtectionView, Resolved};
use crate::{ActorDirectory, PolicySource, ProtectionBackend, ProtectionWriter, RepoPolicy};

pub(crate) type R<T = Response> = Result<T, Fail>;

pub(crate) fn storage(_: StorageError) -> Fail {
    Fail::status(500)
}

fn ok(body: &impl serde::Serialize) -> Response {
    json_response(StatusCode::OK, body)
}

/// The protection endpoints under `/repositories/{id}/branches/*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchEndpoint {
    Protection,
    PushControl,
    RequiredStatusChecks,
    Contexts,
    Restrictions,
    RestrictionUsers,
    RestrictionTeams,
    RestrictionApps,
    PullRequestReviews,
    RequiredSignatures,
    EnforceAdmins,
}

impl BranchEndpoint {
    /// Path suffixes, as `gitvault_api::shared::routes::BRANCH_SUFFIXES`.
    pub const ALL: [(&'static str, BranchEndpoint); 11] = [
        ("/protection", BranchEndpoint::Protection),
        ("/push_control", BranchEndpoint::PushControl),
        ("/protection/required_status_checks", BranchEndpoint::RequiredStatusChecks),
        ("/protection/required_status_checks/contexts", BranchEndpoint::Contexts),
        ("/protection/restrictions", BranchEndpoint::Restrictions),
        ("/protection/restrictions/users", BranchEndpoint::RestrictionUsers),
        ("/protection/restrictions/teams", BranchEndpoint::RestrictionTeams),
        ("/protection/restrictions/apps", BranchEndpoint::RestrictionApps),
        ("/protection/required_pull_request_reviews", BranchEndpoint::PullRequestReviews),
        ("/protection/required_signatures", BranchEndpoint::RequiredSignatures),
        ("/protection/enforce_admins", BranchEndpoint::EnforceAdmins),
    ];

    /// The endpoint and branch name for a splat (everything after
    /// `branches/`). The branch must be non-empty, as Sinatra's `(.*?)`
    /// before a `/` requires at least the separator.
    pub fn split(rest: &str) -> Option<(BranchEndpoint, &str)> {
        Self::ALL.iter().find_map(|(suffix, ep)| {
            let branch = rest.strip_suffix(suffix)?;
            (!branch.is_empty()).then_some((*ep, branch))
        })
    }

    fn suffix(self) -> &'static str {
        Self::ALL.iter().find(|(_, e)| *e == self).map(|(s, _)| *s).unwrap_or("")
    }

    /// Whether legacy defines this method for the endpoint.
    pub fn handles(self, m: &Method) -> bool {
        use BranchEndpoint::*;
        match self {
            Protection => [Method::GET, Method::PUT, Method::DELETE].contains(m),
            PushControl => m == Method::GET,
            RequiredStatusChecks | PullRequestReviews => [Method::GET, Method::PATCH, Method::DELETE].contains(m),
            Contexts | RestrictionUsers | RestrictionTeams | RestrictionApps => {
                [Method::GET, Method::PUT, Method::POST, Method::DELETE].contains(m)
            }
            Restrictions => [Method::GET, Method::DELETE].contains(m),
            RequiredSignatures | EnforceAdmins => [Method::GET, Method::POST, Method::DELETE].contains(m),
        }
    }
}

enum Outcome {
    Fail(Fail),
    /// Sinatra `pass`: the next matching route runs.
    Pass,
}

impl From<Fail> for Outcome {
    fn from(f: Fail) -> Self {
        Outcome::Fail(f)
    }
}

/// Handles a request under `/repositories/{id}/branches/{rest}` when `rest`
/// ends in a protection suffix and the method is one legacy defines for it.
///
/// `None` means legacy would try the next route: the path is not a
/// protection path, the method is not defined for it, or the handler
/// `pass`ed (the branch is missing but `branch + suffix` is a branch). For
/// `GET`, the caller then runs get-branch with the whole `rest` as the
/// branch name (`repository_branches.rb:1218`); for other methods, a 404.
pub async fn dispatch_branch_suffix<B: ProtectionBackend>(
    b: &B,
    method: &Method,
    authed: &Authed,
    headers: &HeaderMap,
    id: &str,
    rest: &str,
    raw: &[u8],
) -> Option<Response> {
    let (ep, branch) = BranchEndpoint::split(rest)?;
    if !ep.handles(method) {
        return None;
    }
    match run(b, ep, method, authed, headers, id, branch, raw).await {
        Ok(r) => Some(r),
        Err(Outcome::Pass) => None,
        Err(Outcome::Fail(f)) => Some(f.render(b.api().config())),
    }
}

/// [`crate::branch_routes`]: dispatch, and 404 for everything else.
pub(crate) async fn branch_catch_all<B: ProtectionBackend>(
    State(b): State<Arc<B>>,
    Path((id, rest)): Path<(String, String)>,
    method: Method,
    authed: Authed,
    headers: HeaderMap,
    raw: Bytes,
) -> Response {
    match dispatch_branch_suffix(&*b, &method, &authed, &headers, &id, &rest, &raw).await {
        Some(r) => r,
        None => Fail::not_found().render(b.api().config()),
    }
}

/// Everything the handlers share after the prelude.
struct Ctx {
    p: Principal,
    repo: RepoInfo,
    policy: RepoPolicy,
    branch: String,
    /// The branch's current target, `None` when it does not exist.
    head: Option<String>,
    records: Vec<ProtectionRecord>,
}

impl Ctx {
    fn in_org(&self) -> bool {
        self.policy.owner_org.is_some()
    }
    fn protection(&self) -> Option<&ProtectionRecord> {
        model::governing(&self.records, &self.branch)
    }
    fn base_path(&self) -> String {
        format!("/repos/{}/{}/branches/{}/protection", self.repo.owner_login, self.repo.name, self.branch)
    }
    fn actor(&self) -> u64 {
        self.p.actor_id().unwrap_or(0)
    }
}

/// A narrowing credential whose user would be allowed: 403 with the
/// credential's message; otherwise the 404 that hides the resource.
pub(crate) fn credential_denied(p: &Principal, user_allowed: impl Fn(u64) -> bool) -> Fail {
    match p {
        Principal::Actor { id, credential: Credential::Grant(g) } if user_allowed(*id) => {
            Fail::new(403, g.0.kind().forbidden_message())
        }
        Principal::Installation { grant, .. } => Fail::new(403, grant.0.kind().forbidden_message()),
        _ => Fail::not_found(),
    }
}

/// `control_access` for a repository ability (`allow_integrations: true`,
/// `allow_user_via_granular_actor: true`).
pub(crate) fn repo_access<A: Backend>(api: &A, p: &Principal, repo: &RepoInfo, action: Action) -> R<()> {
    let ok = |who: &Principal| allowed(api, who, Action::ReadRefs, repo.id) && (action == Action::ReadRefs || allowed(api, who, action, repo.id));
    if ok(p) {
        return Ok(());
    }
    Err(credential_denied(p, |uid| ok(&Principal::actor(uid))))
}

/// `ensure_plan_supports_protected_branches!` (RB:1395-1403).
fn ensure_plan(policy: &RepoPolicy) -> R<()> {
    if !policy.plan_supports_protected_branches {
        return Err(Fail::new(403, "Upgrade to GitVault Pro or make this repository public to enable this feature."));
    }
    if policy.branch_protection_disabled {
        return Err(Fail::new(404, "Branch protection has been disabled on this repository."));
    }
    Ok(())
}

/// `ensure_repo_writable!` (`app/api/app/repositories_dependency.rb:28-44`):
/// archived, then locked. Migration locks and quotas are not modelled.
fn ensure_writable(repo: &RepoInfo) -> R<()> {
    if repo.archived {
        return Err(Fail::new(403, "Repository was archived so is read-only."));
    }
    if repo.locked {
        return Err(Fail::new(403, "Repository has been locked."));
    }
    Ok(())
}

async fn head<B: ProtectionBackend>(b: &B, repo: &RepoInfo, branch: &str) -> R<Option<String>> {
    let Ok(name) = RefName::new(&format!("refs/heads/{branch}")) else { return Ok(None) };
    match b.api().refs().current(repo.id, &name).await {
        Ok(oid) => Ok(oid.map(|o| o.as_str().to_owned())),
        Err(_) => Err(Fail::status(500)),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run<B: ProtectionBackend>(
    b: &B,
    ep: BranchEndpoint,
    method: &Method,
    authed: &Authed,
    headers: &HeaderMap,
    id: &str,
    branch: &str,
    raw: &[u8],
) -> Result<Response, Outcome> {
    use BranchEndpoint::*;
    let write = *method != Method::GET;
    // Bodies received before find_repo! (RB:313, 383, 1072, 1104, 1153, 1185, and
    // the skip_validation deletes at RB:524, 896).
    if *method == Method::DELETE && matches!(ep, Protection | RequiredStatusChecks | Restrictions | PullRequestReviews | RequiredSignatures | EnforceAdmins) {
        body::check_parses(raw)?;
    }
    if *method == Method::POST && matches!(ep, RequiredSignatures | EnforceAdmins) {
        body::check_empty(raw)?;
    }

    let api = b.api();
    let p = principal(authed, api.authn(), headers).map_err(Fail::from)?;
    let repo = find_repo(api, id).await.map_err(Fail::from)?;
    let policy = b.policy().repo(&repo, p.actor_id()).await.map_err(storage)?;

    if ep == PushControl {
        return push_control(b, p, repo, policy, branch).await;
    }

    ensure_plan(&policy)?;
    let head = head(b, &repo, branch).await?;
    if head.is_none() && self::head(b, &repo, &format!("{branch}{}", ep.suffix())).await?.is_some() {
        return Err(Outcome::Pass);
    }
    repo_access(api, &p, &repo, Action::AdminRepo)?;
    if write && !policy.can_update_protected_branches {
        return Err(Fail::new(403, "Protected branch updating is disabled on this repository.").into());
    }
    let records = b.protections().list(repo.id).await.map_err(storage)?;
    let ctx = Ctx { p, repo, policy, branch: branch.to_owned(), head, records };

    // ensure_branch_exists! (RB:1371-1375); the PUT protection only needs the branch.
    if ctx.head.is_none() {
        return Err(Fail::new(404, "Branch not found").into());
    }
    if !(ep == Protection && *method == Method::PUT) && ctx.protection().is_none() {
        return Err(Fail::new(404, "Branch not protected").into());
    }
    let r = match (ep, method.as_str()) {
        (Protection, "GET") => get_protection(b, &ctx).await,
        (Protection, "PUT") => put_protection(b, &ctx, raw).await,
        (Protection, "DELETE") => delete_protection(b, &ctx).await,
        (RequiredStatusChecks, m) => status_checks(b, &ctx, m, raw).await,
        (Contexts, m) => contexts(b, &ctx, m, raw).await,
        (Restrictions, m) => restrictions(b, &ctx, m).await,
        (RestrictionUsers | RestrictionTeams | RestrictionApps, m) => restriction_list(b, &ctx, ep, m, raw).await,
        (PullRequestReviews, m) => reviews(b, &ctx, m, raw).await,
        (RequiredSignatures, m) => signatures(b, &ctx, m).await,
        (EnforceAdmins, m) => enforce_admins(b, &ctx, m).await,
        _ => Err(Fail::not_found()),
    };
    r.map_err(Outcome::Fail)
}

// ------------------------------------------------------------- rendering

async fn resolve<B: ProtectionBackend>(b: &B, set: &ActorSet) -> R<Resolved> {
    let d = b.actors();
    Ok(Resolved {
        users: if set.users.is_empty() { Vec::new() } else { d.users(&set.users).await.map_err(storage)? },
        teams: if set.teams.is_empty() { Vec::new() } else { d.teams(&set.teams).await.map_err(storage)? },
        apps: if set.apps.is_empty() { Vec::new() } else { d.apps(&set.apps).await.map_err(storage)? },
    })
}

async fn view<'a, B: ProtectionBackend>(b: &'a B, ctx: &Ctx, rec: &'a ProtectionRecord) -> R<ProtectionView<'a>> {
    let in_org = ctx.in_org();
    let restrictions = if in_org && rec.authorized_actors_only { resolve(b, &rec.authorized).await? } else { Resolved::default() };
    let dismissal = if rec.restricted_dismissed_reviews(in_org) { resolve(b, &rec.dismissal_actors).await? } else { Resolved::default() };
    let bypass = resolve(b, &rec.pull_request_allowances).await?;
    Ok(ProtectionView {
        cfg: b.api().config(),
        settings: b.settings(),
        base: ctx.base_path(),
        rec,
        in_org,
        codeowners: ctx.policy.plan_supports_codeowners,
        restrictions,
        dismissal,
        bypass,
    })
}

// ----------------------------------------------------------- persistence

/// The record to modify: the exact rule, or a copy of the wildcard rule
/// under the branch's name (`with_protected_branch_for_modification`,
/// RB:1342-1362). The copy is stored with the change, in one save.
fn for_modification(ctx: &Ctx) -> ProtectionRecord {
    let p = ctx.protection().expect("checked by the prelude");
    if p.name == ctx.branch {
        p.clone()
    } else {
        p.deep_copy_as(&ctx.branch, ctx.actor())
    }
}

/// Model validations that can fail from this API (`protected_branch.rb:97-128`),
/// as `Api::Serializer.validation_errors` with resource `ProtectedBranch`.
fn validate(rec: &ProtectionRecord, policy: &RepoPolicy) -> R<()> {
    let mut errs = Vec::new();
    if !valid_rule(&rec.name) {
        errs.push(Obj::default().put("resource", "ProtectedBranch").put("code", "invalid").put("field", "rule"));
    }
    if rec.linear_history_level.enabled() && !policy.non_merge_strategy_allowed {
        errs.push(custom_error(
            "ProtectedBranch",
            "linear_history_requirement_enforcement_level",
            "cannot enforce linear history without a non-merge strategy enabled",
        ));
    }
    if rec.required_approving_review_count > model::MAX_REQUIRED_APPROVING_REVIEW_COUNT {
        errs.push(custom_error("ProtectedBranch", "required_approving_review_count", "must be less than or equal to 255"));
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(Fail::model(errs))
    }
}

/// `VALID_RULE` (`protected_branch.rb:1475-1476`).
fn valid_rule(name: &str) -> bool {
    !name.is_empty()
        && name.split('/').all(|c| {
            !c.is_empty() && c.bytes().all(|b| b >= 0x20 && !b.is_ascii_whitespace() && !b"\\:^~/".contains(&b))
        })
}

async fn save<B: ProtectionBackend>(b: &B, ctx: &Ctx, mut rec: ProtectionRecord) -> R<ProtectionRecord> {
    rec.sync_create_protected();
    validate(&rec, &ctx.policy)?;
    let now = b.now();
    if rec.id == 0 {
        rec.created_at = now;
    }
    rec.updated_at = now;
    match b.protections().save(rec).await {
        Ok(r) => Ok(r),
        Err(StorageError::Conflict { .. }) => Err(Fail::model(vec![custom_error(
            "ProtectedBranch",
            "name",
            &format!("already protected: {}", ctx.branch),
        )])),
        Err(e) => Err(storage(e)),
    }
}

/// Logins, slugs or app slugs to ids, dropping unknown names.
async fn user_ids<B: ProtectionBackend>(b: &B, logins: &[String]) -> R<Vec<u64>> {
    if logins.is_empty() {
        return Ok(Vec::new());
    }
    let mut ids: Vec<u64> = b.actors().users_by_login(logins).await.map_err(storage)?.into_iter().map(|u| u.id).collect();
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

async fn team_ids<B: ProtectionBackend>(b: &B, ctx: &Ctx, slugs: &[String]) -> R<Vec<u64>> {
    if slugs.is_empty() {
        return Ok(Vec::new());
    }
    let mut ids: Vec<u64> = b.actors().repo_teams_by_slug(ctx.repo.id, slugs).await.map_err(storage)?.into_iter().map(|t| t.id).collect();
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

async fn app_ids<B: ProtectionBackend>(b: &B, slugs: &[String]) -> R<Vec<u64>> {
    if slugs.is_empty() {
        return Ok(Vec::new());
    }
    let mut ids: Vec<u64> = b.actors().apps_by_slug(slugs).await.map_err(storage)?.into_iter().map(|a| a.id).collect();
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

fn strings(v: Option<&Value>) -> Option<Vec<String>> {
    match v {
        None | Some(Value::Null) => None,
        Some(Value::Array(a)) => Some(a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()),
        Some(_) => Some(Vec::new()),
    }
}

/// `{users, teams, apps}` names to an actor set (`User.where(login:)`,
/// `organization.teams.where(slug:)`, `Integration.where(slug:)`).
async fn actor_set<B: ProtectionBackend>(b: &B, ctx: &Ctx, v: &Value) -> R<ActorSet> {
    Ok(ActorSet {
        users: user_ids(b, &strings(v.get("users")).unwrap_or_default()).await?,
        teams: team_ids(b, ctx, &strings(v.get("teams")).unwrap_or_default()).await?,
        apps: app_ids(b, &strings(v.get("apps")).unwrap_or_default()).await?,
    })
}

/// `BranchProtector.extract_required_status_checks` (`branch_protector.rb:20-40`).
type StatusCheckInput = (Option<bool>, Option<Vec<String>>, Option<Vec<StatusCheck>>);

fn extract_status_checks(data: &serde_json::Map<String, Value>) -> R<StatusCheckInput> {
    let strict = data.get("strict").and_then(Value::as_bool);
    let contexts = strings(data.get("contexts"));
    let checks = match data.get("checks") {
        Some(Value::Array(items)) => {
            let checks: Vec<StatusCheck> = items
                .iter()
                .map(|c| StatusCheck {
                    context: c.get("context").and_then(Value::as_str).unwrap_or("").to_owned(),
                    // app_id -1 means any source (`:any`).
                    app_id: c.get("app_id").and_then(Value::as_i64).filter(|a| *a > 0).map(|a| a as u64),
                })
                .collect();
            let mut seen = std::collections::HashSet::new();
            if !checks.iter().all(|c| seen.insert(c.context.clone())) {
                return Err(Fail::new(422, "Context must be unique per branch protection."));
            }
            Some(checks)
        }
        _ => None,
    };
    Ok((strict, contexts, checks))
}

// -------------------------------------------------------------- handlers

/// RB:232-248.
async fn get_protection<B: ProtectionBackend>(b: &B, ctx: &Ctx) -> R {
    let rec = ctx.protection().expect("prelude");
    Ok(ok(&view(b, ctx, rec).await?.protection()))
}

/// RB:277-306, `BranchProtector#protect_branch` and `Repository#protect_branch`
/// (`refs_dependency.rb:560-690`).
async fn put_protection<B: ProtectionBackend>(b: &B, ctx: &Ctx, raw: &[u8]) -> R {
    ensure_writable(&ctx.repo)?;
    let data = body::check_protection(raw)?;
    // An exact rule is updated; otherwise a wildcard rule is copied, or a
    // new rule created.
    let mut rec = match ctx.records.iter().find(|r| r.name == ctx.branch) {
        Some(r) => r.clone(),
        None => match ctx.protection() {
            Some(w) => w.deep_copy_as(&ctx.branch, ctx.actor()),
            None => ProtectionRecord::new(ctx.repo.id, ctx.branch.clone(), ctx.actor()),
        },
    };
    let errors = |m: &str| Fail::errors(vec![m.to_owned()]);
    let only_orgs = "Only organization repositories can have users and team restrictions";

    match data.get("required_status_checks").and_then(Value::as_object) {
        Some(rsc) => {
            let (strict, contexts, checks) = extract_status_checks(rsc).map_err(|e| errors(&e.message))?;
            let include_admins = rsc.get("include_admins").and_then(Value::as_bool);
            rec.update_required_status_checks(include_admins, strict, contexts, checks);
        }
        None => rec.clear_required_status_checks(),
    }
    match data.get("required_pull_request_reviews").and_then(Value::as_object) {
        Some(prr) => {
            rec.enable_required_pull_request_reviews(
                prr.get("dismiss_stale_reviews").and_then(Value::as_bool),
                prr.get("require_code_owner_reviews").and_then(Value::as_bool),
                prr.get("required_approving_review_count").and_then(Value::as_u64).map(|n| n as u32),
                prr.get("require_last_push_approval").and_then(Value::as_bool),
            );
            apply_review_actors(b, ctx, &mut rec, prr).await.map_err(|e| if e.message == only_orgs { errors(only_orgs) } else { e })?;
        }
        None => rec.clear_required_pull_request_reviews(),
    }
    if let Some(v) = data.get("required_signatures").and_then(Value::as_bool) {
        if v {
            rec.enable_required_signatures();
        } else {
            rec.clear_required_signatures();
        }
    }
    if let Some(v) = data.get("required_linear_history").and_then(Value::as_bool) {
        rec.set_required_linear_history(v);
    }
    // `block_force_pushes: !allow_force_pushes`, `block_deletions: !allow_deletions`:
    // a missing or null value blocks (branch_protector.rb:68-69).
    rec.set_block_force_pushes(data.get("allow_force_pushes").and_then(Value::as_bool) != Some(true));
    rec.set_block_deletions(data.get("allow_deletions").and_then(Value::as_bool) != Some(true));
    if let Some(v) = data.get("enforce_admins").and_then(Value::as_bool) {
        rec.set_admin_enforced(v);
    }
    match data.get("restrictions").filter(|v| v.is_object()) {
        Some(r) => {
            if !ctx.in_org() {
                return Err(errors(only_orgs));
            }
            let users = match strings(r.get("users")) {
                Some(l) => user_ids(b, &l).await?,
                None => rec.authorized.users.clone(),
            };
            let teams = match strings(r.get("teams")) {
                Some(l) => team_ids(b, ctx, &l).await?,
                None => rec.authorized.teams.clone(),
            };
            let apps = match strings(r.get("apps")) {
                Some(l) => app_ids(b, &l).await?,
                None => rec.authorized.apps.clone(),
            };
            rec.replace_authorized_actors(ActorSet { users, teams, apps }).map_err(errors)?;
        }
        None => rec.clear_restrictions(),
    }
    if let Some(v) = data.get("required_conversation_resolution").and_then(Value::as_bool) {
        rec.set_review_thread_resolution(v);
    }
    if let Some(v) = data.get("lock_branch").and_then(Value::as_bool) {
        rec.set_lock_branch(v);
    }
    match data.get("allow_fork_syncing").and_then(Value::as_bool) {
        Some(true) if rec.lock_branch_level.enabled() => rec.lock_allows_fetch_and_merge = true,
        Some(false) => rec.lock_allows_fetch_and_merge = false,
        _ => {}
    }
    if let Some(v) = data.get("block_creations").and_then(Value::as_bool) {
        rec.create_protected = v;
    }
    let saved = save(b, ctx, rec).await?;
    Ok(ok(&view(b, ctx, &saved).await?.protection()))
}

/// Dismissal restrictions and pull request bypass allowances
/// (`protected_branch.rb:506-529`). A present value (even `{}`) on a
/// personal repository raises `OnlyOrgsHaveAuthorizedActors`.
async fn apply_review_actors<B: ProtectionBackend>(
    b: &B,
    ctx: &Ctx,
    rec: &mut ProtectionRecord,
    prr: &serde_json::Map<String, Value>,
) -> R<()> {
    let only_orgs = || Fail::new(422, "Only organization repositories can have users and team restrictions");
    if let Some(d) = prr.get("dismissal_restrictions").filter(|v| v.is_object()) {
        if !ctx.in_org() {
            return Err(only_orgs());
        }
        if d.as_object().is_some_and(|m| m.is_empty()) {
            rec.clear_dismissal_restrictions();
        } else {
            let set = actor_set(b, ctx, d).await?;
            if set.len() > model::MAX_AUTHORIZED_ACTORS {
                return Err(Fail::errors(vec![model::TOO_MANY_ACTORS.into()]));
            }
            rec.authorized_dismissal_actors_only = true;
            rec.dismissal_actors = set;
        }
    }
    if let Some(a) = prr.get("bypass_pull_request_allowances").filter(|v| v.is_object()) {
        if !ctx.in_org() {
            return Err(only_orgs());
        }
        if a.as_object().is_some_and(|m| m.is_empty()) {
            rec.pull_request_allowances = ActorSet::default();
        } else {
            let set = actor_set(b, ctx, a).await?;
            if set.len() > model::MAX_AUTHORIZED_ACTORS {
                return Err(Fail::errors(vec![model::TOO_MANY_ACTORS.into()]));
            }
            rec.pull_request_allowances = set;
        }
    }
    Ok(())
}

/// RB:309-337. Only an exact rule is deleted; a branch covered by a
/// wildcard rule still answers 204.
async fn delete_protection<B: ProtectionBackend>(b: &B, ctx: &Ctx) -> R {
    ensure_writable(&ctx.repo)?;
    let p = ctx.protection().expect("prelude");
    if p.name == ctx.branch {
        b.protections().delete(ctx.repo.id, p.id).await.map_err(storage)?;
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// RB:356-436: get, update and remove required status checks.
async fn status_checks<B: ProtectionBackend>(b: &B, ctx: &Ctx, m: &str, raw: &[u8]) -> R {
    let current = ctx.protection().expect("prelude");
    if !current.required_status_checks_level.enabled() {
        return Err(Fail::new(404, "Required status checks not enabled"));
    }
    match m {
        "GET" => Ok(ok(&view(b, ctx, current).await?.status_checks())),
        "PATCH" => {
            ensure_writable(&ctx.repo)?;
            let data = body::check_status_checks_body(raw)?;
            let (strict, contexts, checks) = extract_status_checks(&data)?;
            let include_admins = data.get("include_admins").and_then(Value::as_bool);
            let mut rec = for_modification(ctx);
            rec.update_required_status_checks(include_admins, strict, contexts, checks);
            let saved = save(b, ctx, rec).await?;
            Ok(ok(&view(b, ctx, &saved).await?.status_checks()))
        }
        _ => {
            ensure_writable(&ctx.repo)?;
            let mut rec = for_modification(ctx);
            rec.clear_required_status_checks();
            save(b, ctx, rec).await?;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
    }
}

/// `RequiredStatusCheck` validations (`required_status_check.rb:25-28`)
/// for contexts about to be created.
fn validate_new_contexts(rec: &ProtectionRecord, new: &[String]) -> R<()> {
    let mut errs = Vec::new();
    let mut seen: Vec<&str> = rec.status_checks.iter().map(|c| c.context.as_str()).collect();
    for (count, c) in (rec.status_checks.len()..).zip(new.iter()) {
        if c.is_empty() {
            errs.push(Obj::default().put("resource", "RequiredStatusCheck").put("code", "missing_field").put("field", "context"));
        } else if c.len() > 1020 {
            errs.push(custom_error("RequiredStatusCheck", "context", "is too long (maximum is 1020 bytes)"));
        } else if seen.contains(&c.as_str()) {
            errs.push(Obj::default().put("resource", "RequiredStatusCheck").put("code", "already_exists").put("field", "context"));
        } else if count >= 900 {
            errs.push(custom_error("RequiredStatusCheck", "base", "maximum number of status contexts for this branch reached"));
        }
        if !errs.is_empty() {
            // `create!` raises on the first invalid record.
            return Err(Fail::model(errs));
        }
        seen.push(c);
    }
    Ok(())
}

/// RB:439-535: get, replace, add and remove required status check contexts.
async fn contexts<B: ProtectionBackend>(b: &B, ctx: &Ctx, m: &str, raw: &[u8]) -> R {
    let current = ctx.protection().expect("prelude");
    if !current.required_status_checks_level.enabled() {
        return Err(Fail::new(404, "Required status checks not enabled"));
    }
    let list = |r: &ProtectionRecord| -> Vec<String> { r.status_checks.iter().map(|c| c.context.clone()).collect() };
    if m == "GET" {
        return Ok(ok(&list(current)));
    }
    ensure_writable(&ctx.repo)?;
    let given = body::name_list(raw, "contexts")?;
    let mut rec = for_modification(ctx);
    match m {
        "PUT" => {
            let new: Vec<String> = given.iter().filter(|c| !rec.status_checks.iter().any(|s| &s.context == *c)).cloned().collect();
            rec.status_checks.retain(|c| given.contains(&c.context));
            validate_new_contexts(&rec, &new)?;
            rec.create_required_status_checks(&new);
        }
        "POST" => {
            validate_new_contexts(&rec, &given)?;
            rec.create_required_status_checks(&given);
        }
        _ => rec.destroy_required_status_checks(&given),
    }
    let saved = save(b, ctx, rec).await?;
    Ok(ok(&list(&saved)))
}

/// RB:538-583: get and remove push restrictions.
async fn restrictions<B: ProtectionBackend>(b: &B, ctx: &Ctx, m: &str) -> R {
    let current = ctx.protection().expect("prelude");
    if !current.has_authorized_actors(ctx.in_org()) {
        return Err(Fail::new(404, "Push restrictions not enabled"));
    }
    if m == "GET" {
        return Ok(ok(&view(b, ctx, current).await?.restrictions()));
    }
    ensure_writable(&ctx.repo)?;
    let mut rec = for_modification(ctx);
    rec.clear_restrictions();
    save(b, ctx, rec).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// RB:586-870: users, teams and apps of the push restrictions.
async fn restriction_list<B: ProtectionBackend>(b: &B, ctx: &Ctx, ep: BranchEndpoint, m: &str, raw: &[u8]) -> R {
    let current = ctx.protection().expect("prelude");
    if !current.has_authorized_actors(ctx.in_org()) {
        return Err(Fail::new(404, "Push restrictions not enabled"));
    }
    let render = |v: &ProtectionView<'_>| match ep {
        BranchEndpoint::RestrictionUsers => v.restriction_users(),
        BranchEndpoint::RestrictionTeams => v.restriction_teams(),
        _ => v.restriction_apps(),
    };
    if m == "GET" {
        return Ok(ok(&render(&view(b, ctx, current).await?)));
    }
    ensure_writable(&ctx.repo)?;
    let key = match ep {
        BranchEndpoint::RestrictionUsers => "users",
        BranchEndpoint::RestrictionTeams => "teams",
        _ => "apps",
    };
    let names = body::name_list(raw, key)?;
    let mut rec = for_modification(ctx);
    let given = match ep {
        BranchEndpoint::RestrictionUsers => user_ids(b, &names).await?,
        BranchEndpoint::RestrictionTeams => team_ids(b, ctx, &names).await?,
        _ => app_ids(b, &names).await?,
    };
    let mut set = rec.authorized.clone();
    let slot = match ep {
        BranchEndpoint::RestrictionUsers => &mut set.users,
        BranchEndpoint::RestrictionTeams => &mut set.teams,
        _ => &mut set.apps,
    };
    match m {
        // update_restrictions(users: data)
        "PUT" => *slot = given,
        // add_*_to_restrictions: given + present
        "POST" => {
            slot.extend(given);
            slot.sort_unstable();
            slot.dedup();
        }
        // remove_*_from_restrictions: present - given
        _ => slot.retain(|i| !given.contains(i)),
    }
    rec.replace_authorized_actors(set).map_err(|e| Fail::errors(vec![e.to_owned()]))?;
    let saved = save(b, ctx, rec).await?;
    Ok(ok(&render(&view(b, ctx, &saved).await?)))
}

/// RB:873-984: get, update and remove pull request review enforcement.
async fn reviews<B: ProtectionBackend>(b: &B, ctx: &Ctx, m: &str, raw: &[u8]) -> R {
    let current = ctx.protection().expect("prelude");
    match m {
        "GET" => Ok(ok(&view(b, ctx, current).await?.reviews())),
        "PATCH" => {
            ensure_writable(&ctx.repo)?;
            let data = body::check_reviews_body(raw)?;
            // RB:922
            if data.get("dismissal_restrictions").is_some_and(|v| !v.is_null() && v != &Value::Bool(false)) && !ctx.in_org() {
                return Err(Fail::new(422, "Dismissal restrictions are supported only for repositories owned by an organization."));
            }
            let mut rec = for_modification(ctx);
            rec.enable_required_pull_request_reviews(
                data.get("dismiss_stale_reviews").and_then(Value::as_bool),
                data.get("require_code_owner_reviews").and_then(Value::as_bool),
                data.get("required_approving_review_count").and_then(Value::as_u64).map(|n| n as u32),
                data.get("require_last_push_approval").and_then(Value::as_bool),
            );
            // OnlyOrgsHaveAuthorizedActors is not rescued here (RB:924-936): a 500.
            apply_review_actors(b, ctx, &mut rec, &data)
                .await
                .map_err(|e| if e.status == 422 && e.errors.is_none() { Fail::status(500) } else { e })?;
            let saved = save(b, ctx, rec).await?;
            Ok(ok(&view(b, ctx, &saved).await?.reviews()))
        }
        _ => {
            ensure_writable(&ctx.repo)?;
            let mut rec = for_modification(ctx);
            rec.clear_required_pull_request_reviews();
            save(b, ctx, rec).await?;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
    }
}

/// RB:987-1063: get, enable and disable required signatures.
async fn signatures<B: ProtectionBackend>(b: &B, ctx: &Ctx, m: &str) -> R {
    let current = ctx.protection().expect("prelude");
    match m {
        "GET" => Ok(ok(&view(b, ctx, current).await?.signatures())),
        "POST" => {
            ensure_writable(&ctx.repo)?;
            let mut rec = for_modification(ctx);
            rec.enable_required_signatures();
            let saved = save(b, ctx, rec).await?;
            Ok(ok(&view(b, ctx, &saved).await?.signatures()))
        }
        _ => {
            ensure_writable(&ctx.repo)?;
            let mut rec = for_modification(ctx);
            rec.clear_required_signatures();
            save(b, ctx, rec).await?;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
    }
}

/// RB:1066-1145: get, enable and disable admin enforcement.
async fn enforce_admins<B: ProtectionBackend>(b: &B, ctx: &Ctx, m: &str) -> R {
    let current = ctx.protection().expect("prelude");
    match m {
        "GET" => Ok(ok(&view(b, ctx, current).await?.enforce_admins())),
        "POST" => {
            ensure_writable(&ctx.repo)?;
            let mut rec = for_modification(ctx);
            rec.set_admin_enforced(true);
            let saved = save(b, ctx, rec).await?;
            Ok(ok(&view(b, ctx, &saved).await?.enforce_admins()))
        }
        _ => {
            ensure_writable(&ctx.repo)?;
            let mut rec = for_modification(ctx);
            rec.set_admin_enforced(false);
            save(b, ctx, rec).await?;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
    }
}

/// RB:340-354 and `branch_pushability_hash` (`repositories_dependency.rb:1624-1652`):
/// what the caller must satisfy to push. A missing branch is shown as an
/// unprotected one. No plan check; `control_access :list_branches`.
async fn push_control<B: ProtectionBackend>(b: &B, p: Principal, repo: RepoInfo, _policy: RepoPolicy, branch: &str) -> Result<Response, Outcome> {
    let api = b.api();
    repo_access(api, &p, &repo, Action::ReadRefs)?;
    let head = head(b, &repo, branch).await?;
    if head.is_none() && self::head(b, &repo, &format!("{branch}/push_control")).await?.is_some() {
        return Err(Outcome::Pass);
    }
    let records = b.protections().list(repo.id).await.map_err(storage)?;
    let prot = model::governing(&records, branch).cloned();
    let can_bypass = allowed(api, &p, Action::BypassBranchProtection, repo.id);
    let enforced = |l: Level| match l {
        Level::Off => false,
        Level::Everyone => true,
        Level::NonAdmins => !can_bypass,
    };
    let writable = allowed(api, &p, Action::ReadRefs, repo.id) && allowed(api, &p, Action::WriteRef, repo.id);
    let commit_url = head.as_ref().map(|sha| format!("{}/repos/{}/{}/commits/{sha}", api.config().api_base, repo.owner_login, repo.name));
    let mut h = Obj::default()
        .put("name", branch)
        .put("commit", Obj::default().put("sha", head.clone()).put("url", commit_url))
        .put("protected", prot.is_some());
    match &prot {
        Some(r) => {
            let actor = p.actor_id();
            let reviews_enforced = r.pull_request_reviews_level.enabled()
                && !(actor.is_some_and(|a| r.pull_request_allowances.users.contains(&a)) || (r.pull_request_reviews_level == Level::NonAdmins && can_bypass));
            let authorized = !r.authorized_actors_only || actor.is_some_and(|a| r.authorized.users.contains(&a));
            h.set("pattern", r.name.as_str());
            h.set("required_signatures", enforced(r.signature_level));
            h.set(
                "required_status_checks",
                if enforced(r.required_status_checks_level) { r.status_checks.iter().map(|c| c.context.clone()).collect::<Vec<_>>() } else { Vec::new() },
            );
            h.set("required_approving_review_count", if reviews_enforced { r.required_approving_review_count } else { 0 });
            h.set("required_linear_history", enforced(r.linear_history_level));
            h.set("allow_actor", writable && authorized);
            h.set("allow_deletions", !r.block_deletions_level.enabled());
            h.set("allow_force_pushes", !r.block_force_pushes_level.enabled());
            h.set("block_creations", r.create_protected);
        }
        None => {
            h.set("pattern", Json::V(Value::Null));
            h.set("required_signatures", false);
            h.set("required_status_checks", Vec::<String>::new());
            h.set("required_approving_review_count", 0);
            h.set("required_linear_history", false);
            h.set("allow_actor", writable);
            h.set("allow_deletions", true);
            h.set("allow_force_pushes", true);
            h.set("block_creations", false);
        }
    }
    Ok(ok(&h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_finds_the_suffix_and_branch() {
        assert_eq!(BranchEndpoint::split("main/protection"), Some((BranchEndpoint::Protection, "main")));
        assert_eq!(
            BranchEndpoint::split("rel/1.0/protection/restrictions/users"),
            Some((BranchEndpoint::RestrictionUsers, "rel/1.0"))
        );
        assert_eq!(BranchEndpoint::split("a/protection/x/protection"), Some((BranchEndpoint::Protection, "a/protection/x")));
        assert_eq!(BranchEndpoint::split("main"), None);
        assert_eq!(BranchEndpoint::split("/protection"), None);
    }

    #[test]
    fn suffixes_match_gitvault_api() {
        let mut ours: Vec<&str> = BranchEndpoint::ALL.iter().map(|(s, _)| *s).collect();
        let mut theirs = gitvault_api::shared::routes::BRANCH_SUFFIXES.to_vec();
        ours.sort_unstable();
        theirs.sort_unstable();
        assert_eq!(ours, theirs);
    }

    #[test]
    fn rule_names() {
        assert!(valid_rule("release/*"));
        assert!(!valid_rule("a b"));
        assert!(!valid_rule("a//b"));
        assert!(!valid_rule("a:b"));
    }
}
