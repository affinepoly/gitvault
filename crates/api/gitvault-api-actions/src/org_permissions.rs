//! Organization Actions settings (`app/api/organization_actions_permissions.rb`,
//! "P"): which repositories run Actions, the allowed actions, the default
//! `GITVAULT_TOKEN` permissions, fork pull request policies,
//! repository-level self-hosted runners and retention. The organization's
//! values cascade to its repositories ([`gitvault_actions::config`]).

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;

use gitvault_actions::config::{AllowedTypes, OrgActionsConfig, OrgSettings, RepoActionsConfig};
use gitvault_actions::policy::{
    check_workflow_permissions_update, validate_patterns, ActionsAccess, AllowedActions, ForkPrApprovalPolicy,
};
use gitvault_actions::ports::ActionsConfigStore;
use gitvault_actions::storage::{validate_retention, RetentionContext};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::parse_repo_id;
use gitvault_core::auth::account;
use gitvault_core::ports::RepoDirectory;

use crate::access::{empty, json, paginate, storage, with_link, Req};
use crate::body::{self, Json};
use crate::reply::{Fail, Reply};
use crate::scope::{OrgNeed, OrgScope};
use crate::settings::{ForkWorkflowsBody, WorkflowBody};
use crate::ActionsBackend;

/// `ORG_ACTIONS_POLICIES_FORBIDDEN_MESSAGE` (actions_ci_cd_errors.rb:8).
const POLICIES_FORBIDDEN: &str = "You must be an org admin or have the actions policies fine-grained permission.";
const READ: OrgNeed = OrgNeed { scope: &account::READ_ORG_ACTIONS_SETTINGS, forbid_message: POLICIES_FORBIDDEN };
const WRITE: OrgNeed = OrgNeed { scope: &account::WRITE_ORG_ACTIONS_SETTINGS, forbid_message: POLICIES_FORBIDDEN };
/// `policy_text` (P:479-481).
const POLICY_TEXT: &str = "actions and workflows";

/// Which per-repository switch a selected-repositories endpoint edits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Selection {
    /// `actions_allowed_by_owner`.
    Actions,
    /// `repo_self_hosted_runners_allowed_by_owner`.
    Runners,
}

impl Selection {
    fn get(self, c: &RepoActionsConfig) -> bool {
        match self {
            Self::Actions => c.allowed_by_owner == Some(true),
            Self::Runners => c.runners_allowed_by_owner == Some(true),
        }
    }

    fn set(self, c: &mut RepoActionsConfig, on: bool) {
        match self {
            Self::Actions => c.allowed_by_owner = Some(on),
            Self::Runners => c.runners_allowed_by_owner = Some(on),
        }
    }

    /// `check_permissions_selected!` (P:445-455) and
    /// `check_self_hosted_runners_selected!` (P:486-490).
    fn check(self, org: &OrgActionsConfig) -> Result<(), Fail> {
        match (self, self.access(org)) {
            (_, ActionsAccess::Selected) => Ok(()),
            (Self::Actions, ActionsAccess::None) => Err(Fail::errors(409, "GitVault Actions is disabled for all repositories")),
            (Self::Actions, ActionsAccess::All) => Err(Fail::errors(409, "GitVault Actions is enabled for all repositories")),
            (Self::Runners, _) => Err(Fail::errors(409, "Repository-level self-hosted runners policy is not set to 'selected'")),
        }
    }

    fn access(self, org: &OrgActionsConfig) -> ActionsAccess {
        match self {
            Self::Actions => org.access,
            Self::Runners => org.self_hosted_runners,
        }
    }

    /// The 422 `errors` text for repositories outside the organization.
    fn foreign(self) -> &'static str {
        match self {
            Self::Actions => "Some repositories in the given list do not belong to this organization.",
            Self::Runners => "Some repositories in the selection do not belong to this organization.",
        }
    }
}

/// `actions_organization_permissions_hash`, nils compacted.
#[derive(Serialize)]
struct PermissionsBody {
    enabled_repositories: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_repositories_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    allowed_actions: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_actions_url: Option<String>,
    sha_pinning_required: bool,
}

/// The organization settings endpoints.
pub struct OrgPermissionsApi;

impl OrgPermissionsApi {
    fn base<B: ActionsBackend>(b: &B, s: &OrgScope) -> String {
        format!("{}/organizations/{}/actions/permissions", b.config().api_base, s.org.id.0)
    }

    /// actions/get-gitvault-actions-permissions-organization (P:8-40).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_permissions<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let c = s.config(&*b).await?;
            let v = OrgSettings::new(&c);
            let base = Self::base(&*b, &s);
            let enabled = v.access();
            let allowed = (enabled != ActionsAccess::None).then(|| v.allowed_actions());
            Ok(json(
                200,
                &PermissionsBody {
                    enabled_repositories: enabled.as_str(),
                    selected_repositories_url: (enabled == ActionsAccess::Selected).then(|| format!("{base}/repositories")),
                    allowed_actions: allowed.map(AllowedActions::as_str),
                    selected_actions_url: (allowed == Some(AllowedActions::Selected)).then(|| format!("{base}/selected-actions")),
                    sha_pinning_required: v.sha_pinning_required(),
                },
            ))
        })
        .await
    }

    /// actions/set-gitvault-actions-permissions-organization (P:42-80).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_permissions<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let data = body::object(&r.body)?;
            let raw = body::req_str(&data, "enabled_repositories")?;
            let access = ActionsAccess::parse(raw).ok_or_else(|| {
                body::wrong_type("enabled_repositories", &data["enabled_repositories"], "a member of [\"all\", \"none\", \"selected\"]")
            })?;
            let allowed = match body::opt_str(&data, "allowed_actions")? {
                None => None,
                Some(a) => Some(AllowedActions::parse(a).ok_or_else(|| {
                    body::wrong_type("allowed_actions", &data["allowed_actions"], "a member of [\"all\", \"local_only\", \"selected\"]")
                })?),
            };
            let sha = body::opt_bool(&data, "sha_pinning_required")?;
            if access == ActionsAccess::None && allowed.is_some() {
                return Err(Fail::errors(409, "You can't specify 'allowed_actions' unless you enable some repositories."));
            }
            let mut c = s.config(&*b).await?;
            c.access = access;
            if access != ActionsAccess::None && (allowed.is_some() || sha.is_some()) {
                c.allowlist = AllowedTypes::apply(c.allowlist.take(), allowed, sha);
            }
            s.save(&*b, c).await?;
            Ok(empty(204))
        })
        .await
    }

    /// The organization's repositories with a switch on, by name, 30 per page
    /// (P:82-93, P:308-319). `actions_organization_allowed_repositories_hash`.
    async fn list_selected<B: ActionsBackend>(b: Arc<B>, r: Req, which: Selection, path: &str) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            which.check(&s.config(&*b).await?)?;
            let mut on: Vec<(String, Value)> = Vec::new();
            for repo in s.repositories(&*b) {
                let rc = b.settings().repo_config(repo.id).await.map_err(storage)?;
                if which.get(&rc) {
                    let name = repo.full_name.rsplit('/').next().unwrap_or("").to_owned();
                    on.push((name, repo.json));
                }
            }
            on.sort_by(|a, b| a.0.cmp(&b.0));
            let repos: Vec<Value> = on.into_iter().map(|(_, j)| j).collect();
            let (page, link) = paginate(&repos, &r, format!("{}{path}", Self::base(&*b, &s)), 30, 100);
            #[derive(Serialize)]
            struct Body {
                total_count: usize,
                repositories: Vec<Value>,
            }
            Ok(with_link(json(200, &Body { total_count: repos.len(), repositories: page }), link))
        })
        .await
    }

    /// Replaces the selection (P:95-110, P:321-335): every repository of
    /// the organization is switched on or off.
    async fn set_selected<B: ActionsBackend>(b: Arc<B>, r: Req, which: Selection) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            which.check(&s.config(&*b).await?)?;
            let data = body::object(&r.body)?;
            let ids = Json::req_ids(&data, "selected_repository_ids")?;
            let repos = s.repositories(&*b);
            if ids.iter().any(|id| !repos.iter().any(|x| x.id == *id)) {
                return Err(Fail::errors(422, which.foreign()));
            }
            for repo in repos {
                let mut rc = b.settings().repo_config(repo.id).await.map_err(storage)?;
                which.set(&mut rc, ids.contains(&repo.id));
                b.settings().save_repo_config(repo.id, rc).await.map_err(storage)?;
            }
            Ok(empty(204))
        })
        .await
    }

    /// Switches one repository (P:112-130, P:337-357): `find_and_check_repo!`
    /// is a 404 for an unknown id and a 422 for another owner's repository.
    async fn switch<B: ActionsBackend>(b: Arc<B>, r: Req, which: Selection, on: bool) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let check_first = which == Selection::Actions;
            let c = s.config(&*b).await?;
            if check_first {
                which.check(&c)?;
            }
            let id = parse_repo_id(r.p("repository_id"))?;
            b.directory().get(id).await.ok_or_else(ApiError::not_found)?;
            if b.repo_org(id) != Some(s.org.id.0) {
                return Err(ApiError::status(422).into());
            }
            if !check_first {
                which.check(&c)?;
            }
            let mut rc = b.settings().repo_config(id.get()).await.map_err(storage)?;
            which.set(&mut rc, on);
            b.settings().save_repo_config(id.get(), rc).await.map_err(storage)?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/list-selected-repositories-enabled-gitvault-actions-organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list_repositories<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::list_selected(b, r, Selection::Actions, "/repositories").await
    }

    /// actions/set-selected-repositories-enabled-gitvault-actions-organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn set_repositories<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::set_selected(b, r, Selection::Actions).await
    }

    /// actions/enable-selected-repository-gitvault-actions-organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn enable_repository<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::switch(b, r, Selection::Actions, true).await
    }

    /// actions/disable-selected-repository-gitvault-actions-organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn disable_repository<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::switch(b, r, Selection::Actions, false).await
    }

    /// actions/list-selected-repositories-self-hosted-runners-organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list_runner_repositories<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::list_selected(b, r, Selection::Runners, "/self-hosted-runners/repositories").await
    }

    /// actions/set-selected-repositories-self-hosted-runners-organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn set_runner_repositories<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::set_selected(b, r, Selection::Runners).await
    }

    /// actions/enable-selected-repository-self-hosted-runners-organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn enable_runner_repository<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::switch(b, r, Selection::Runners, true).await
    }

    /// actions/disable-selected-repository-self-hosted-runners-organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn disable_runner_repository<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::switch(b, r, Selection::Runners, false).await
    }

    /// `check_allow_specified_actions!` (P:457-465).
    fn check_specified(c: &OrgActionsConfig) -> Result<(), Fail> {
        let v = OrgSettings::new(c);
        if v.disabled() {
            return Err(Fail::errors(409, "GitVault Actions is disabled on this organization"));
        }
        match v.allowed_actions() {
            AllowedActions::Selected => Ok(()),
            AllowedActions::All => Err(Fail::errors(409, format!("All {POLICY_TEXT} are allowed on this organization"))),
            AllowedActions::LocalOnly => Err(Fail::errors(409, format!("Only local {POLICY_TEXT} are allowed on this organization"))),
        }
    }

    /// actions/get-allowed-actions-organization (P:132-149).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_selected<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let c = s.config(&*b).await?;
            Self::check_specified(&c)?;
            let v = OrgSettings::new(&c);
            Ok(json(
                200,
                &serde_json::json!({
                    "gitvault_owned_allowed": v.gitvault_owned_allowed(),
                    "verified_allowed": v.verified_allowed(),
                    "patterns_allowed": v.patterns(),
                }),
            ))
        })
        .await
    }

    /// actions/set-allowed-actions-organization (P:151-176).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_selected<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let data = body::object(&r.body)?;
            let owned = body::opt_bool(&data, "gitvault_owned_allowed")?;
            let verified = body::opt_bool(&data, "verified_allowed")?;
            let patterns = Json::opt_str_list(&data, "patterns_allowed")?;
            let mut c = s.config(&*b).await?;
            let v = OrgSettings::new(&c);
            let owned = owned.unwrap_or_else(|| v.gitvault_owned_allowed());
            let verified = verified.unwrap_or_else(|| v.verified_allowed());
            Self::check_specified(&c)?;
            if !owned && !verified && patterns.as_ref().is_none_or(Vec::is_empty) {
                return Err(Fail::errors(
                    409,
                    format!(
                        "You cannot have 'verified_allowed', 'gitvault_owned_allowed', and 'patterns_allowed' all disabled at the same time. If you want to allow local {POLICY_TEXT} only, set 'local_only' for 'allowed_actions' on {}.",
                        Self::base(&*b, &s)
                    ),
                ));
            }
            let patterns = match patterns {
                None => None,
                Some(p) => Some(validate_patterns(&p, true).map_err(|e| Fail::errors(409, e.message()))?),
            };
            c.allowlist = Some(AllowedTypes::specify(c.allowlist.take(), owned, verified, patterns));
            s.save(&*b, c).await?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/get-gitvault-actions-default-workflow-permissions-organization
    /// (P:178-192).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_workflow<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let c = s.config(&*b).await?;
            Ok(json(200, &WorkflowBody::of(&OrgSettings::new(&c).workflow_permissions())))
        })
        .await
    }

    /// actions/set-gitvault-actions-default-workflow-permissions-organization
    /// (P:194-213). An organization's `read` and "cannot approve" are final
    /// for its repositories.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_workflow<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let data = body::object(&r.body)?;
            let perms = body::opt_str(&data, "default_workflow_permissions")?;
            let approve = body::opt_bool(&data, "can_approve_pull_request_reviews")?;
            let mut c = s.config(&*b).await?;
            check_workflow_permissions_update(&OrgSettings::new(&c).workflow_permissions(), perms, approve).map_err(Fail::in_errors)?;
            if let Some(p) = perms {
                c.workflow_permissions_read = p == "read";
            }
            if let Some(a) = approve {
                c.pr_approval_disabled = !a;
            }
            s.save(&*b, c).await?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/get-fork-pr-contributor-approval-permissions-organization
    /// (P:215-222).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_fork_approval<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let c = s.config(&*b).await?;
            Ok(json(200, &serde_json::json!({ "approval_policy": OrgSettings::new(&c).fork_pr_approval().api() })))
        })
        .await
    }

    /// actions/set-fork-pr-contributor-approval-permissions-organization
    /// (P:224-236).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_fork_approval<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let data = body::object(&r.body)?;
            let raw = body::opt_str(&data, "approval_policy")?.unwrap_or("");
            let policy = ForkPrApprovalPolicy::from_api(raw)
                .ok_or_else(|| ApiError::validation(format!("Invalid request parameter value, approval_policy: '{raw}'")))?;
            let mut c = s.config(&*b).await?;
            c.fork_pr_approval = Some(policy);
            s.save(&*b, c).await?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/get-private-repo-fork-pr-workflows-settings-organization
    /// (P:238-251).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_fork_workflows<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let c = s.config(&*b).await?;
            let v = OrgSettings::new(&c);
            Ok(json(200, &ForkWorkflowsBody::of(v.fork_pr_workflows(), v.private_fork_pr_approvals())))
        })
        .await
    }

    /// actions/set-private-repo-fork-pr-workflows-settings-organization
    /// (P:253-264).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_fork_workflows<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let data = body::object(&r.body)?;
            let req = ForkWorkflowsBody::request(&data)?;
            let mut c = s.config(&*b).await?;
            let v = OrgSettings::new(&c);
            let (policy, approvals) = req.apply(v.fork_pr_workflows(), v.private_fork_pr_approvals());
            c.fork_pr_workflows = Some(policy);
            c.private_fork_pr_approvals = Some(approvals);
            s.save(&*b, c).await?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/get-self-hosted-runners-permissions-organization (P:266-281).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_runners<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let access = s.config(&*b).await?.self_hosted_runners;
            #[derive(Serialize)]
            struct Body {
                enabled_repositories: &'static str,
                #[serde(skip_serializing_if = "Option::is_none")]
                selected_repositories_url: Option<String>,
            }
            let url = (access == ActionsAccess::Selected).then(|| format!("{}/self-hosted-runners/repositories", Self::base(&*b, &s)));
            Ok(json(200, &Body { enabled_repositories: access.as_str(), selected_repositories_url: url }))
        })
        .await
    }

    /// actions/set-self-hosted-runners-permissions-organization (P:283-306).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_runners<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let data = body::object(&r.body)?;
            let access = body::opt_str(&data, "enabled_repositories")?
                .and_then(ActionsAccess::parse)
                .ok_or_else(|| Fail::errors(422, "Invalid value for enabled_repositories."))?;
            let mut c = s.config(&*b).await?;
            c.self_hosted_runners = access;
            s.save(&*b, c).await?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/get-artifact-and-log-retention-settings-organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_retention<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let c = s.config(&*b).await?;
            let v = OrgSettings::new(&c);
            Ok(json(200, &serde_json::json!({ "days": v.retention_days(), "maximum_allowed_days": v.max_retention_days() })))
        })
        .await
    }

    /// actions/set-artifact-and-log-retention-settings-organization: a bad
    /// value is a 422 with the message.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_retention<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let days = body::req_u32(&body::object(&r.body)?, "days")?;
            let ctx = RetentionContext { is_repository: false, repository_public: false, enterprise: false, owner_limit: None };
            validate_retention(days, ctx).map_err(|e| ApiError::validation(e.message()))?;
            let mut c = s.config(&*b).await?;
            c.retention_days = Some(days);
            s.save(&*b, c).await?;
            Ok(empty(204))
        })
        .await
    }
}
