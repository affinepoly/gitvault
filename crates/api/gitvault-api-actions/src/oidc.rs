//! OIDC subject claim customization: repositories
//! (`app/api/repository_oidc_custom_sub_claim_template.rb`, "R") and
//! organizations (`organization_oidc_custom_sub_claim_template_api.rb`, "O").
//!
//! Cloud trust policies match on the `sub` claim, so changing which claims
//! make it up changes who can assume a role. Both writes therefore require
//! administration of the Actions settings (repository administrators, or
//! organization owners) and record an audit entry.

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde::Serialize;
use serde_json::{json as value, Value};

use gitvault_actions::config::RepoOidcConfig;
use gitvault_actions::oidc::{ClaimTemplate, RepoSubjectClaim};
use gitvault_api::response::ApiError;
use gitvault_audit::AuditEvent;
use gitvault_core::auth::account;

use crate::access::{empty, json, Need, Req, DEFAULT_FORBID, READ_ACTIONS};
use crate::body::{self, Json};
use crate::reply::Reply;
use crate::scope::{Audit, OrgNeed, OrgScope, RepoScope};
use crate::ActionsBackend;

/// Changing a repository's subject template: administration (users need
/// admin, tokens `administration: write`), with the endpoint's message.
const WRITE_TEMPLATE: Need = Need { action: gitvault_core::auth::Action::EditRepo, forbid_message: DEFAULT_FORBID };

/// `:read_org_oidc_sub_template` (O:5-9), default forbid message.
const READ_ORG: OrgNeed = OrgNeed { scope: &account::READ_ORG_ACTIONS_ADMINISTRATION, forbid_message: DEFAULT_FORBID };
/// `:write_org_oidc_sub_template` (O:25-29).
const WRITE_ORG: OrgNeed = OrgNeed { scope: &account::WRITE_ORG_ACTIONS_ADMINISTRATION, forbid_message: DEFAULT_FORBID };

/// The OIDC customization endpoints.
pub struct OidcApi;

impl OidcApi {
    /// The keys as an audit value.
    fn keys_value(keys: &[String]) -> Value {
        Value::Array(keys.iter().map(|k| Value::String(k.clone())).collect())
    }

    /// actions/get-custom-oidc-sub-claim-for-repo (R:6-37).
    /// `include_claim_keys` is left out when there are none.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_repo<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = RepoScope::enter(&*b, &r, READ_ACTIONS).await?;
            let claim = RepoSubjectClaim::resolve(&s.config.oidc, s.org_config.as_ref());
            #[derive(Serialize)]
            struct Body {
                use_default: bool,
                #[serde(skip_serializing_if = "Vec::is_empty")]
                include_claim_keys: Vec<String>,
            }
            Ok(json(200, &Body { use_default: claim.use_default, include_claim_keys: claim.include_claim_keys }))
        })
        .await
    }

    /// actions/set-custom-oidc-sub-claim-for-repo (R:39-68). Legacy checks
    /// `:write_actions`; this port requires administration of the
    /// repository's Actions settings, and audits the change. 201 with an
    /// empty body.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_repo<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let mut s = RepoScope::enter(&*b, &r, WRITE_TEMPLATE).await?;
            let data = body::object(&r.body)?;
            let use_default = Json::req_bool(&data, "use_default")?;
            let keys = Json::opt_str_list(&data, "include_claim_keys")?;
            let before: RepoOidcConfig = s.config.oidc.clone();
            s.config.oidc = RepoSubjectClaim::configure(use_default, keys.as_deref()).map_err(|m| ApiError::new(400, m))?;
            s.save(&*b).await?;
            let event = AuditEvent::new("repo.update_actions_oidc_subject")
                .repo(s.audit_ref())
                .org(s.org.as_ref().map(|o| gitvault_audit::Named::new(o.login.clone(), o.id.0)))
                .with("use_default", use_default)
                .with("include_claim_keys", Self::keys_value(&s.config.oidc.include_claim_keys))
                .with("previous_use_default", value!(before.use_default))
                .with("previous_include_claim_keys", Self::keys_value(&before.include_claim_keys));
            Audit::record(&*b, &r, &s.principal, event).await;
            Ok(empty(201))
        })
        .await
    }

    /// oidc/get-oidc-custom-sub-template-for-org (O:5-23).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_org<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ_ORG).await?;
            let keys = s.config(&*b).await?.oidc_sub_template.ok_or_else(|| {
                ApiError::new(404, format!("No Actions OIDC custom sub claim template found for the organization {}", s.org.login))
            })?;
            Ok(json(200, &value!({ "include_claim_keys": keys })))
        })
        .await
    }

    /// oidc/update-oidc-custom-sub-template-for-org (O:25-64), audited.
    /// 201 with an empty body.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_org<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE_ORG).await?;
            let data = body::object(&r.body)?;
            let keys = Json::opt_str_list(&data, "include_claim_keys")?
                .ok_or_else(|| ApiError::validation("Required parameter missing: include_claim_keys"))?;
            let template = ClaimTemplate::validate(&keys).map_err(|m| ApiError::new(400, m))?;
            let mut config = s.config(&*b).await?;
            let before = config.oidc_sub_template.clone().unwrap_or_default();
            config.oidc_sub_template = Some(template.into_keys());
            let after = config.oidc_sub_template.clone().unwrap_or_default();
            s.save(&*b, config).await?;
            let event = AuditEvent::new("org.update_actions_oidc_subject")
                .org(Some(s.audit_ref()))
                .with("include_claim_keys", Self::keys_value(&after))
                .with("previous_include_claim_keys", Self::keys_value(&before));
            Audit::record(&*b, &r, &s.principal, event).await;
            Ok(empty(201))
        })
        .await
    }
}
