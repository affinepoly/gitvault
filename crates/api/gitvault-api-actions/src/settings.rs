//! Repository Actions settings (`app/api/repository_actions_permissions.rb`,
//! "R" below): whether Actions runs, the allowed actions, workflow access
//! to a private repository, the default `GITVAULT_TOKEN` permissions, fork
//! pull request policies and retention.

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde::Serialize;

use gitvault_actions::config::{AllowedTypes, ForkPrWorkflowsRequest, SharePolicy};
use gitvault_actions::policy::{
    check_actions_allowed_by_owner, check_repo_permissions_update, check_workflow_permissions_update, validate_patterns,
    ActionsAccess, AllowedActions, ForkPrApprovalPolicy, OwnerActionsState, PrivateForkPrApprovalPolicy,
};
use gitvault_actions::storage::{validate_retention, RetentionContext, RETENTION_DOTCOM_PUBLIC_REPO_MAX};
use gitvault_api::response::ApiError;

use crate::access::{empty, json, Req, READ_SETTINGS, WRITE_SETTINGS};
use crate::body::{self, Json};
use crate::reply::{Fail, Reply};
use crate::scope::RepoScope;
use crate::ActionsBackend;

/// `policy_text` (R:569-571).
const POLICY_TEXT: &str = "actions and workflows";

/// The repository settings endpoints.
pub struct RepoSettingsApi;

impl RepoSettingsApi {
    /// `check_actions_allowed_by_owner!` (R:544-553): organization
    /// repositories only.
    fn owner_allows(s: &RepoScope) -> Result<(), Fail> {
        if s.org.is_none() {
            return Ok(());
        }
        let state = OwnerActionsState {
            disabled_for_repo_by_org: s.settings().disabled_by_owner(),
            org_disabled: s.org_config.as_ref().is_some_and(|o| o.access == ActionsAccess::None),
            ..OwnerActionsState::default()
        };
        check_actions_allowed_by_owner(state).map_err(Fail::in_errors)
    }

    /// `check_allow_specified_actions!` (R:555-562).
    fn check_specified(s: &RepoScope) -> Result<(), Fail> {
        Self::owner_allows(s)?;
        let v = s.settings();
        if v.disabled() {
            return Err(Fail::errors(409, "GitVault Actions is disabled on this repository"));
        }
        match v.allowed_actions() {
            AllowedActions::Selected => Ok(()),
            AllowedActions::All => Err(Fail::errors(409, format!("All {POLICY_TEXT} are allowed on this repository"))),
            AllowedActions::LocalOnly => Err(Fail::errors(409, format!("Only local {POLICY_TEXT} are allowed on this repository"))),
        }
    }

    /// actions/get-gitvault-actions-permissions-repository (R:26-58).
    /// `actions_repository_permissions_hash` compacts nils, so a disabled
    /// repository has only `enabled` and `sha_pinning_required`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_permissions<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = RepoScope::enter(&*b, &r, READ_SETTINGS).await?;
            let v = s.settings();
            #[derive(Serialize)]
            struct Body {
                enabled: bool,
                #[serde(skip_serializing_if = "Option::is_none")]
                allowed_actions: Option<&'static str>,
                #[serde(skip_serializing_if = "Option::is_none")]
                selected_actions_url: Option<String>,
                sha_pinning_required: bool,
            }
            let enabled = !v.disabled();
            let allowed = v.allowed_actions();
            Ok(json(
                200,
                &Body {
                    enabled,
                    allowed_actions: enabled.then(|| allowed.as_str()),
                    selected_actions_url: (enabled && allowed == AllowedActions::Selected).then(|| {
                        format!("{}/repositories/{}/actions/permissions/selected-actions", b.config().api_base, s.repo.id.get())
                    }),
                    sha_pinning_required: v.sha_pinning_required(),
                },
            ))
        })
        .await
    }

    /// actions/set-gitvault-actions-permissions-repository (R:60-118).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_permissions<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let mut s = RepoScope::enter(&*b, &r, WRITE_SETTINGS).await?;
            let data = body::object(&r.body)?;
            let enabled = Json::req_bool(&data, "enabled")?;
            let allowed = match body::opt_str(&data, "allowed_actions")? {
                None => None,
                Some(a) => Some(AllowedActions::parse(a).ok_or_else(|| {
                    body::wrong_type("allowed_actions", &data["allowed_actions"], "a member of [\"all\", \"local_only\", \"selected\"]")
                })?),
            };
            let sha = body::opt_bool(&data, "sha_pinning_required")?;
            let v = s.settings();
            let owner_state = if s.org.is_some() {
                OwnerActionsState {
                    disabled_for_repo_by_org: v.disabled_by_owner(),
                    org_disabled: s.org_config.as_ref().is_some_and(|o| o.access == ActionsAccess::None),
                    ..OwnerActionsState::default()
                }
            } else {
                OwnerActionsState::default()
            };
            let access = check_repo_permissions_update(
                enabled,
                allowed,
                sha,
                v.owner_requires_sha_pinning(),
                v.owner_allowed_actions(),
                owner_state,
            )
            .map_err(Fail::in_errors)?;
            s.config.enabled = Some(access == ActionsAccess::All);
            if !s.settings().disabled() && (allowed.is_some() || sha.is_some()) {
                s.config.allowlist = AllowedTypes::apply(s.config.allowlist.take(), allowed, sha);
            }
            s.save(&*b).await?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/get-allowed-actions-repository (R:120-141).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_selected<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = RepoScope::enter(&*b, &r, READ_SETTINGS).await?;
            Self::check_specified(&s)?;
            let v = s.settings();
            #[derive(Serialize)]
            struct Body {
                gitvault_owned_allowed: bool,
                verified_allowed: bool,
                patterns_allowed: Vec<String>,
            }
            Ok(json(
                200,
                &Body {
                    gitvault_owned_allowed: v.gitvault_owned_allowed(),
                    verified_allowed: v.verified_allowed(),
                    patterns_allowed: v.patterns(),
                },
            ))
        })
        .await
    }

    /// actions/set-allowed-actions-repository (R:143-185).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_selected<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let api_base = b.config().api_base.clone();
        Reply::run(b.config(), async {
            let mut s = RepoScope::enter(&*b, &r, WRITE_SETTINGS).await?;
            let data = body::object(&r.body)?;
            let owned = body::opt_bool(&data, "gitvault_owned_allowed")?;
            let verified = body::opt_bool(&data, "verified_allowed")?;
            let patterns = Json::opt_str_list(&data, "patterns_allowed")?;
            Self::check_specified(&s)?;
            if s.settings().owner_restricts_allowed_actions() {
                return Err(Fail::errors(409, format!("Selected {POLICY_TEXT} are already set at the organization or enterprise level")));
            }
            let v = s.settings();
            let owned = owned.unwrap_or_else(|| v.gitvault_owned_allowed());
            let verified = verified.unwrap_or_else(|| v.verified_allowed());
            if !owned && !verified && patterns.as_ref().is_none_or(Vec::is_empty) {
                return Err(Fail::errors(
                    409,
                    format!(
                        "You cannot have 'verified_allowed', 'gitvault_owned_allowed', and 'patterns_allowed' all disabled at the same time. If you want to allow local {POLICY_TEXT} only, set 'local_only' for 'allowed_actions' on {api_base}/repositories/{}/actions/permissions.",
                        s.repo.id.get()
                    ),
                ));
            }
            let patterns = match patterns {
                None => None,
                Some(p) => Some(validate_patterns(&p, true).map_err(|e| Fail::errors(409, e.message()))?),
            };
            s.config.allowlist = Some(AllowedTypes::specify(s.config.allowlist.take(), owned, verified, patterns));
            s.save(&*b).await?;
            Ok(empty(204))
        })
        .await
    }

    /// `is_actions_repository_sharing_applicable?` (R:192, R:217).
    fn check_sharing(s: &RepoScope) -> Result<(), Fail> {
        if s.settings().sharing_applicable() {
            Ok(())
        } else {
            Err(ApiError::validation("Access policy only applies to internal and private repositories.").into())
        }
    }

    /// actions/get-workflow-access-to-repository (R:187-211).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_access<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = RepoScope::enter(&*b, &r, READ_SETTINGS).await?;
            Self::check_sharing(&s)?;
            #[derive(Serialize)]
            struct Body {
                access_level: &'static str,
            }
            Ok(json(200, &Body { access_level: s.settings().share_policy().as_api() }))
        })
        .await
    }

    /// actions/set-workflow-access-to-repository (R:213-261).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_access<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let mut s = RepoScope::enter(&*b, &r, WRITE_SETTINGS).await?;
            Self::check_sharing(&s)?;
            let data = body::object(&r.body)?;
            let policy = body::opt_str(&data, "access_level")?.and_then(SharePolicy::from_api);
            let (options, message) = SharePolicy::options(s.kind.owner_is_org, s.kind.in_enterprise);
            let policy = policy.filter(|p| options.contains(p)).ok_or_else(|| Fail::errors(422, message))?;
            s.config.share_policy = Some(policy);
            s.save(&*b).await?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/get-gitvault-actions-default-workflow-permissions-repository
    /// (R:263-283).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_workflow<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = RepoScope::enter(&*b, &r, READ_SETTINGS).await?;
            let w = s.settings().workflow_permissions();
            Ok(json(200, &WorkflowBody::of(&w)))
        })
        .await
    }

    /// actions/set-gitvault-actions-default-workflow-permissions-repository
    /// (R:285-318).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_workflow<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let mut s = RepoScope::enter(&*b, &r, WRITE_SETTINGS).await?;
            let data = body::object(&r.body)?;
            let perms = body::opt_str(&data, "default_workflow_permissions")?;
            let approve = body::opt_bool(&data, "can_approve_pull_request_reviews")?;
            let current = s.settings().workflow_permissions();
            check_workflow_permissions_update(&current, perms, approve).map_err(Fail::in_errors)?;
            if let Some(p) = perms {
                s.config.workflow_permissions_read = p == "read";
            }
            if let Some(a) = approve {
                s.config.pr_approval_disabled = !a;
            }
            s.save(&*b).await?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/get-fork-pr-contributor-approval-permissions-repository
    /// (R:320-335): public repositories only.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_fork_approval<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = RepoScope::enter(&*b, &r, READ_SETTINGS).await?;
            if !s.kind.public {
                return Err(Fail::errors(422, "Fork PR approval is not allowed for private repositories."));
            }
            #[derive(Serialize)]
            struct Body {
                approval_policy: &'static str,
            }
            Ok(json(200, &Body { approval_policy: s.settings().fork_pr_approval().api() }))
        })
        .await
    }

    /// actions/set-fork-pr-contributor-approval-permissions-repository
    /// (R:337-360).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_fork_approval<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let mut s = RepoScope::enter(&*b, &r, WRITE_SETTINGS).await?;
            if !s.kind.public {
                return Err(Fail::errors(422, "Fork PR approval is not allowed for private repositories."));
            }
            let data = body::object(&r.body)?;
            let raw = body::opt_str(&data, "approval_policy")?.unwrap_or("");
            let policy = ForkPrApprovalPolicy::from_api(raw)
                .ok_or_else(|| ApiError::validation(format!("Invalid request parameter value, approval_policy: '{raw}'")))?;
            s.config.fork_pr_approval = Some(policy);
            s.save(&*b).await?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/get-private-repo-fork-pr-workflows-settings-repository
    /// (R:362-385): private repositories only.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_fork_workflows<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = RepoScope::enter(&*b, &r, READ_SETTINGS).await?;
            if s.kind.public {
                return Err(ApiError::validation("Fork PR workflow settings is not allowed for public repositories.").into());
            }
            let v = s.settings();
            Ok(json(200, &ForkWorkflowsBody::of(v.fork_pr_workflows(), v.private_fork_pr_approvals())))
        })
        .await
    }

    /// actions/set-private-repo-fork-pr-workflows-settings-repository
    /// (R:387-406).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_fork_workflows<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let mut s = RepoScope::enter(&*b, &r, WRITE_SETTINGS).await?;
            if s.kind.public {
                return Err(ApiError::validation("Fork PR workflow settings is not allowed for public repositories.").into());
            }
            let data = body::object(&r.body)?;
            let req = ForkWorkflowsBody::request(&data)?;
            let v = s.settings();
            let (policy, approvals) = req.apply(v.fork_pr_workflows(), v.private_fork_pr_approvals());
            v.validate_fork_pr_workflows(policy, approvals)
                .map_err(|e| ApiError::validation(format!("Error saving settings: {}", e.message())))?;
            s.config.fork_pr_workflows = Some(policy);
            s.config.private_fork_pr_approvals = Some(approvals);
            s.save(&*b).await?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/get-artifact-and-log-retention-settings-repository
    /// (R:475-493).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_retention<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = RepoScope::enter(&*b, &r, READ_SETTINGS).await?;
            #[derive(Serialize)]
            struct Body {
                days: u32,
                maximum_allowed_days: u32,
            }
            let v = s.settings();
            Ok(json(200, &Body { days: v.retention_days(), maximum_allowed_days: v.max_retention_days() }))
        })
        .await
    }

    /// actions/set-artifact-and-log-retention-settings-repository
    /// (R:496-523).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_retention<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let mut s = RepoScope::enter(&*b, &r, WRITE_SETTINGS).await?;
            let days = body::req_u32(&body::object(&r.body)?, "days")?;
            let max = s.settings().max_retention_days();
            if s.kind.public && days > RETENTION_DOTCOM_PUBLIC_REPO_MAX {
                return Err(Fail::errors(
                    409,
                    format!("Public repositories are limited to {RETENTION_DOTCOM_PUBLIC_REPO_MAX} days for artifact and log retention settings"),
                ));
            }
            if s.org.is_some() && days > max {
                return Err(Fail::errors(409, format!("Artifact and log retention settings are limited by the organization to {max} days")));
            }
            let ctx = RetentionContext { is_repository: true, repository_public: s.kind.public, enterprise: false, owner_limit: Some(max) };
            validate_retention(days, ctx).map_err(|e| Fail::errors(422, e.message()))?;
            s.config.retention_days = Some(days);
            s.save(&*b).await?;
            Ok(empty(204))
        })
        .await
    }
}

/// `actions_default_workflow_permissions_hash`.
#[derive(Serialize)]
pub struct WorkflowBody {
    default_workflow_permissions: &'static str,
    can_approve_pull_request_reviews: bool,
}

impl WorkflowBody {
    /// The body of the settings.
    ///
    /// # Parameters:
    /// - `w`: the settings.
    ///
    /// # Returns
    /// The body.
    pub fn of(w: &gitvault_actions::policy::WorkflowPermissionSettings) -> Self {
        Self { default_workflow_permissions: w.default_permissions.as_str(), can_approve_pull_request_reviews: w.can_approve_pull_request_reviews }
    }
}

/// `actions_fork_pr_workflows_private_repos_hash`.
#[derive(Serialize)]
pub struct ForkWorkflowsBody {
    run_workflows_from_fork_pull_requests: bool,
    send_write_tokens_to_workflows: bool,
    send_secrets_and_variables: bool,
    require_approval_for_fork_pr_workflows: bool,
}

impl ForkWorkflowsBody {
    /// The body of a policy: the other values are false when workflows do
    /// not run.
    ///
    /// # Parameters:
    /// - `p`: the policy.
    /// - `approvals`: the approval policy.
    ///
    /// # Returns
    /// The body.
    pub fn of(p: gitvault_actions::config::ForkPrWorkflows, approvals: PrivateForkPrApprovalPolicy) -> Self {
        let run = p.runs();
        Self {
            run_workflows_from_fork_pull_requests: run,
            send_write_tokens_to_workflows: run && p.write_tokens(),
            send_secrets_and_variables: run && p.secrets(),
            require_approval_for_fork_pr_workflows: run && approvals == PrivateForkPrApprovalPolicy::ReadOnlyUsers,
        }
    }

    /// `map_fork_pr_workflows_params` (actions_fork_pr_workflow_helper.rb:9-16).
    ///
    /// # Parameters:
    /// - `data`: the request body.
    ///
    /// # Returns
    /// The request.
    ///
    /// # Errors
    /// The schema's 422 for a value that is not a boolean.
    pub fn request(data: &serde_json::Map<String, serde_json::Value>) -> Result<ForkPrWorkflowsRequest, ApiError> {
        Ok(ForkPrWorkflowsRequest {
            run_workflows: body::opt_bool(data, "run_workflows_from_fork_pull_requests")?,
            write_tokens: body::opt_bool(data, "send_write_tokens_to_workflows")?,
            send_secrets: body::opt_bool(data, "send_secrets_and_variables")?,
            require_approval: body::opt_bool(data, "require_approval_for_fork_pr_workflows")?,
        })
    }
}
