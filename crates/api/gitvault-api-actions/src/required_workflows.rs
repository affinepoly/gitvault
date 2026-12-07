//! Required workflows (`app/api/required_workflows.rb`). The feature moved
//! to repository rulesets: after the access check every endpoint answers
//! the deprecation 422.

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;

use gitvault_api::response::ApiError;
use gitvault_core::auth::account;

use crate::access::{enter, Req, READ_ACTIONS};
use crate::reply::Reply;
use crate::scope::{OrgNeed, OrgScope};
use crate::ActionsBackend;

/// `handle_deprecation_notice` (required_workflows.rb:166-171) outside
/// GVES.
const DEPRECATED: &str = "As of January 2024, this feature is fully deprecated and creating required workflows is only available with repository rulesets. All existing workflows have been automatically migrated to rulesets. Learn more about rulesets: https://gitvault.blog/2023-10-11-enforcing-code-reliability-by-requiring-workflows-with-gitvault-repository-rules/";

/// `control_access :read_required_workflows, forbid: true` (no
/// `forbid_message`: the default one).
const READ: OrgNeed = OrgNeed { scope: &account::READ_ORG_ACTIONS_ADMINISTRATION, forbid_message: crate::access::DEFAULT_FORBID };
/// `control_access :write_required_workflows, forbid: true`.
const WRITE: OrgNeed = OrgNeed { scope: &account::WRITE_ORG_ACTIONS_ADMINISTRATION, forbid_message: crate::access::DEFAULT_FORBID };

/// The required workflow endpoints.
pub struct RequiredWorkflowsApi;

impl RequiredWorkflowsApi {
    fn deprecated() -> ApiError {
        ApiError::validation(DEPRECATED)
    }

    /// The organization reads: list, get, list repositories.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The access check's 403/404, else the deprecation 422.
    pub async fn org_read<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            OrgScope::enter(&*b, &r, READ).await?;
            Err::<Response, _>(Self::deprecated().into())
        })
        .await
    }

    /// The organization writes: create, update, delete, repositories.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The access check's 403/404, else the deprecation 422.
    pub async fn org_write<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            OrgScope::enter(&*b, &r, WRITE).await?;
            Err::<Response, _>(Self::deprecated().into())
        })
        .await
    }

    /// The repository reads: list, get, timing.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The access check's 403/404, else the deprecation 422.
    pub async fn repo_read<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            enter(&*b, &r, READ_ACTIONS).await?;
            Err::<Response, _>(Self::deprecated().into())
        })
        .await
    }
}
