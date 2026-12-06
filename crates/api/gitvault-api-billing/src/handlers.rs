//! Handlers. Each runs `find_*!`, then `control_access`, then the
//! endpoint body, in the legacy order.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::json;

use gitvault_api::platform::pagination::Paginator;
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{principal, Authed};
use gitvault_api::shared::time::xmlschema;
use gitvault_billing_usage::budget::{
    self, check_duplicate, prepare_org_upsert, valid_repo_entity_name, Budget, BudgetError, BudgetFilter, BudgetRequest,
    RepoRef, Resolved, TargetType,
};
use gitvault_billing_usage::period::{PeriodParams, TimePeriod};
use gitvault_billing_usage::report::aggregate;
use gitvault_billing_usage::{BudgetStore, UsageQuery, UsageStore};
use gitvault_core::auth::{Decision, Principal};

use crate::serial::{budget_json, parse_budget_request, BudgetJson, MovedBody, UsageItem, UsageReport};
use crate::{BillingAccounts, BillingAction, BillingAuthorizer, BillingBackend, BillingResource, OrgAccount};

type Q = Query<HashMap<String, String>>;
type R = Result<Response, ApiError>;

fn finish<B: BillingBackend>(b: &B, r: R) -> Response {
    r.unwrap_or_else(|e| e.render(b.config()))
}

fn ok(body: &impl serde::Serialize) -> R {
    Ok(json_response(StatusCode::OK, body))
}

fn parse_id(id: &str) -> Result<u64, ApiError> {
    id.parse::<u64>().map_err(|_| ApiError::not_found())
}

/// `control_access`: anonymous is 401; an installation on an endpoint with
/// `allow_integrations: false` is 403; any other deny is 404 (fundamental
/// 07, decision 9).
fn control_access<B: BillingBackend>(
    b: &B,
    authed: &Authed,
    headers: &HeaderMap,
    action: BillingAction,
    resource: BillingResource,
    allow_integrations: bool,
) -> Result<Principal, ApiError> {
    let p = principal(authed, b.authn(), headers)?;
    if p == Principal::Anonymous {
        return Err(ApiError::status(401));
    }
    if !allow_integrations && matches!(p, Principal::Installation { .. }) {
        return Err(ApiError::new(403, "Resource not accessible by integration"));
    }
    if b.authz().decide(&p, action, resource) != Decision::Allow {
        return Err(ApiError::not_found());
    }
    Ok(p)
}

async fn find_org<B: BillingBackend>(b: &B, id: &str) -> Result<OrgAccount, ApiError> {
    b.accounts().org(parse_id(id)?).await.ok_or_else(ApiError::not_found)
}

// ---------------------------------------------------------------------------
// Retired endpoints (billing.rb:95-230)

fn moved(url: &str) -> Response {
    json_response(
        StatusCode::GONE,
        &MovedBody { message: "This endpoint has been moved.", documentation_url: url, status: "410" },
    )
}

pub async fn moved_user<B: BillingBackend>(State(b): State<Arc<B>>, authed: Authed, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let r: R = async {
        let user = b.accounts().user(parse_id(&id)?).await.ok_or_else(ApiError::not_found)?;
        control_access(&*b, &authed, &headers, BillingAction::ReadUserPlan, BillingResource::User(user.id), false)?;
        Ok(moved("https://gh.io/billing-api-updates-user"))
    }
    .await;
    finish(&*b, r)
}

pub async fn moved_org<B: BillingBackend>(State(b): State<Arc<B>>, authed: Authed, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let r: R = async {
        let org = find_org(&*b, &id).await?;
        control_access(&*b, &authed, &headers, BillingAction::ViewOrgSettings, BillingResource::Org(org.id), true)?;
        Ok(moved("https://gh.io/billing-api-updates-org"))
    }
    .await;
    finish(&*b, r)
}

pub async fn moved_enterprise<B: BillingBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let r: R = async {
        let ent = b.accounts().enterprise(parse_id(&id)?).await.ok_or_else(ApiError::not_found)?;
        control_access(&*b, &authed, &headers, BillingAction::ManageBusinessBilling, BillingResource::Enterprise(ent.id), true)?;
        Ok(moved("https://gh.io/billing-api-updates"))
    }
    .await;
    finish(&*b, r)
}

// ---------------------------------------------------------------------------
// Usage reports (billing.rb:233-365)

fn period<B: BillingBackend>(b: &B, q: &HashMap<String, String>) -> Result<TimePeriod, ApiError> {
    let p = PeriodParams {
        year: q.get("year").cloned(),
        month: q.get("month").cloned(),
        day: q.get("day").cloned(),
        hour: q.get("hour").cloned(),
    };
    let now_year = gitvault_billing_usage::civil_from_days((b.now_unix() / 86_400) as i64).0;
    TimePeriod::from_params(&p, now_year).map_err(|m| ApiError::new(400, m))
}

async fn report<B: BillingBackend>(b: &B, query: UsageQuery, with_org: bool) -> R {
    let records = b
        .usage()
        .query(&query)
        .await
        .map_err(|_| ApiError::new(503, "Unable to get billing usage data."))?;
    let mut items = Vec::new();
    for i in aggregate(&records, &query) {
        let repository_name = match i.repo_id {
            Some(id) => b.accounts().repo_name(id).await.unwrap_or_default(),
            None => String::new(),
        };
        let organization_name = if with_org {
            Some(match i.org_id {
                Some(id) => b.accounts().org_login(id).await.unwrap_or_default(),
                None => String::new(),
            })
        } else {
            None
        };
        items.push(UsageItem {
            date: xmlschema(i.usage_date),
            product: i.product,
            sku: i.sku,
            quantity: i.quantity,
            unit_type: i.unit_type,
            price_per_unit: i.price_per_unit,
            gross_amount: i.gross_amount,
            discount_amount: i.discount_amount,
            net_amount: i.net_amount,
            organization_name,
            repository_name,
        });
    }
    ok(&UsageReport { usage_items: items })
}

pub async fn usage_user<B: BillingBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Q,
) -> Response {
    let r: R = async {
        let user = b.accounts().user(parse_id(&id)?).await.ok_or_else(ApiError::not_found)?;
        control_access(&*b, &authed, &headers, BillingAction::ReadUserPlan, BillingResource::User(user.id), false)?;
        let customer = user.customer_id.ok_or_else(|| ApiError::new(403, "No access to billing usage data."))?;
        let period = period(&*b, &q)?;
        report(&*b, UsageQuery { usage_entity_id: customer, period, org_id: None }, false).await
    }
    .await;
    finish(&*b, r)
}

pub async fn usage_org<B: BillingBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Q,
) -> Response {
    let r: R = async {
        let org = find_org(&*b, &id).await?;
        control_access(&*b, &authed, &headers, BillingAction::ViewOrgUsage, BillingResource::Org(org.id), true)?;
        if !org.delegate_billing_to_business && org.customer_id.is_none() {
            return Err(ApiError::new(403, "No access to billing usage data."));
        }
        let period = period(&*b, &q)?;
        let (entity, org_id) = if org.delegate_billing_to_business {
            (org.business_customer_id.clone().unwrap_or_default(), Some(org.id))
        } else {
            (org.customer_id.clone().unwrap_or_default(), None)
        };
        report(&*b, UsageQuery { usage_entity_id: entity, period, org_id }, true).await
    }
    .await;
    finish(&*b, r)
}

pub async fn usage_enterprise<B: BillingBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Q,
) -> Response {
    let r: R = async {
        let ent = b.accounts().enterprise(parse_id(&id)?).await.ok_or_else(ApiError::not_found)?;
        control_access(&*b, &authed, &headers, BillingAction::ViewBusinessBilling, BillingResource::Enterprise(ent.id), true)?;
        let period = period(&*b, &q)?;
        let entity = match q.get("cost_center_id") {
            None => ent.customer_id.clone(),
            Some(cc) => {
                if !b.accounts().cost_center_exists(&ent.customer_id, cc).await {
                    return ok(&json!({ "usageItems": [] }));
                }
                cc.clone()
            }
        };
        report(&*b, UsageQuery { usage_entity_id: entity, period, org_id: None }, true).await
    }
    .await;
    finish(&*b, r)
}

// ---------------------------------------------------------------------------
// Organization budgets

fn budget_err(e: BudgetError) -> ApiError {
    ApiError::new(e.status(), e.message())
}

async fn user_login<B: BillingBackend>(b: &B, budget: &Budget) -> Option<Option<String>> {
    if budget.target_type != TargetType::User {
        return None;
    }
    let id = budget.target_id.parse::<u64>().ok();
    Some(match id {
        Some(id) => b.accounts().user(id).await.map(|u| u.login),
        None => None,
    })
}

/// billing/get-all-budgets-org (billing.rb:1714-1802).
pub async fn list_budgets_org<B: BillingBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Q,
) -> Response {
    let r: R = async {
        let org = find_org(&*b, &id).await?;
        control_access(&*b, &authed, &headers, BillingAction::ViewOrgSettings, BillingResource::Org(org.id), true)?;
        let customer = org.customer_id.clone().ok_or_else(|| ApiError::new(400, "Unable to get budgets."))?;
        let user_param = q.get("user").filter(|u| !u.trim().is_empty());
        if let Some(login) = user_param {
            let member = match b.accounts().user_by_login(login).await {
                Some(u) => b.accounts().org_member(org.id, u.id).await,
                None => false,
            };
            if !member {
                return Err(ApiError::new(400, format!("User {login} is not a member of this organization.")));
            }
        }
        let pager = Paginator::with_limits(q.get("page").map(String::as_str), q.get("per_page").map(String::as_str), 10, 10);
        let filter = BudgetFilter {
            page: pager.page,
            per_page: pager.per_page,
            scope: q.get("scope").cloned(),
            exclude_scope: q.get("exclude_scope").cloned(),
        };
        let page = b.budgets().list(&customer, &filter).await.map_err(|_| ApiError::new(500, "Unable to get budgets."))?;
        let mut budgets = Vec::new();
        for budget in &page.budgets {
            let login = user_login(&*b, budget).await;
            budgets.push(budget_json(budget, &org.login, user_param.is_some(), login));
        }
        ok(&ListBody { budgets, user: user_param.cloned(), has_next_page: page.has_next_page, total_count: page.total_count })
    }
    .await;
    finish(&*b, r)
}

#[derive(serde::Serialize)]
struct ListBody {
    budgets: Vec<BudgetJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<String>,
    has_next_page: bool,
    total_count: u64,
}

#[derive(serde::Serialize)]
struct Envelope<'a> {
    message: &'a str,
    budget: BudgetJson,
}

#[derive(serde::Serialize)]
struct Deleted<'a> {
    message: &'a str,
    id: &'a str,
}

/// billing/get-budget-org (billing.rb:1804-1849).
pub async fn get_budget_org<B: BillingBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, budget_id)): Path<(String, String)>,
) -> Response {
    let r: R = async {
        let org = find_org(&*b, &id).await?;
        let p = control_access(&*b, &authed, &headers, BillingAction::ViewOrgSettings, BillingResource::Org(org.id), true)?;
        if b.authz().decide(&p, BillingAction::ManageOrgBilling, BillingResource::Org(org.id)) != Decision::Allow {
            return Err(ApiError::new(403, "Insufficient permissions to view this budget."));
        }
        let customer = org.customer_id.clone().ok_or_else(|| ApiError::new(400, "Unable to get budget."))?;
        let budget = b
            .budgets()
            .get(&customer, &budget_id)
            .await
            .map_err(|_| ApiError::new(500, "Unable to retrieve budget."))?
            .ok_or_else(|| ApiError::new(404, format!("Budget with ID {budget_id} not found.")))?;
        let login = user_login(&*b, &budget).await;
        ok(&budget_json(&budget, &org.login, false, login))
    }
    .await;
    finish(&*b, r)
}

async fn find_repository<B: BillingBackend>(b: &B, name: &str, org: &OrgAccount) -> Option<RepoRef> {
    match name.split_once('/') {
        None => b.accounts().org_repo(org.id, name).await,
        Some((owner, repo)) if owner.eq_ignore_ascii_case(&org.login) => b.accounts().org_repo(org.id, repo).await,
        Some(_) => b.accounts().repo_by_nwo(name).await,
    }
}

async fn resolve<B: BillingBackend>(b: &B, req: &BudgetRequest, creating: bool) -> Resolved {
    let mut r = Resolved::default();
    if creating && req.budget_scope.as_deref() == Some("user") {
        if let Some(login) = req.user.as_deref().filter(|l| !l.trim().is_empty()) {
            r.user_id = Some(b.accounts().user_by_login(login).await.map(|u| u.id));
        }
    }
    if let Some(list) = &req.alert_recipients {
        for login in list {
            if b.accounts().user_by_login(login).await.is_none() {
                r.missing_recipients.push(login.clone());
            }
        }
    }
    r
}

/// billing/create-organization-budget (billing.rb:1851-2008).
pub async fn create_budget_org<B: BillingBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let r: R = async {
        let org = find_org(&*b, &id).await?;
        control_access(&*b, &authed, &headers, BillingAction::UpdateOrg, BillingResource::Org(org.id), true)?;
        let customer = org.customer_id.clone().unwrap_or_default();
        let req = parse_budget_request(&body).ok_or_else(|| ApiError::new(400, "Invalid JSON in request body."))?;

        let repo = match (req.scope(), req.budget_entity_name.as_deref()) {
            (Some("repository"), Some(name)) if !name.trim().is_empty() && valid_repo_entity_name(name) => {
                find_repository(&*b, name, &org).await
            }
            _ => None,
        };
        budget::validate_org_request(&req, org.id, &org.login, repo.as_ref()).map_err(budget_err)?;
        budget::validate_user_level_sku(&req).map_err(budget_err)?;
        let (products, skus) = b.accounts().enabled_products(&customer).await;
        budget::validate_product_sku(&req, &products, &skus).map_err(budget_err)?;
        budget::validate_budget_type(&req).map_err(budget_err)?;

        let resolved = resolve(&*b, &req, true).await;
        let draft = prepare_org_upsert(&req, &customer, &org.login, None, repo.as_ref(), &resolved).map_err(budget_err)?;
        check_duplicate(b.budgets(), &draft.key()).await.map_err(budget_err)?;
        let saved = b.budgets().upsert(draft).await.map_err(|_| ApiError::new(500, "Unable to create budget."))?;
        let login = user_login(&*b, &saved).await;
        ok(&Envelope { message: "Budget successfully created.", budget: budget_json(&saved, &org.login, false, login) })
    }
    .await;
    finish(&*b, r)
}

/// billing/update-budget-org (billing.rb:2010-2166).
pub async fn update_budget_org<B: BillingBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, budget_id)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    let r: R = async {
        let org = find_org(&*b, &id).await?;
        control_access(&*b, &authed, &headers, BillingAction::UpdateOrg, BillingResource::Org(org.id), true)?;
        let customer = org.customer_id.clone().unwrap_or_default();
        let req = parse_budget_request(&body).ok_or_else(|| ApiError::new(400, "Invalid JSON in request body."))?;
        budget::validate_restricted_fields(&req).map_err(budget_err)?;
        if req.has_key("exclude_cost_center_usage") {
            return Err(budget_err(BudgetError::ExcludeCostCenterEnterpriseOnly));
        }
        let existing = b
            .budgets()
            .get(&customer, &budget_id)
            .await
            .map_err(|_| ApiError::new(500, "Unable to retrieve budget."))?
            .ok_or_else(|| ApiError::new(404, format!("Budget with ID {budget_id} not found.")))?;
        let resolved = resolve(&*b, &req, false).await;
        let draft = prepare_org_upsert(&req, &customer, &org.login, Some(&existing), None, &resolved).map_err(budget_err)?;
        let saved = b.budgets().upsert(draft).await.map_err(|_| ApiError::new(500, "Unable to update budget."))?;
        let login = user_login(&*b, &saved).await;
        let mut json = budget_json(&saved, &org.login, false, login);
        if existing.target_type == TargetType::User {
            json.consumed_amount = Some((existing.current_amount * 100.0).round() / 100.0);
        }
        ok(&Envelope { message: "Budget successfully updated.", budget: json })
    }
    .await;
    finish(&*b, r)
}

/// billing/delete-budget-org (billing.rb:2404-2496).
pub async fn delete_budget_org<B: BillingBackend>(
    State(b): State<Arc<B>>,
    authed: Authed,
    headers: HeaderMap,
    Path((id, budget_id)): Path<(String, String)>,
) -> Response {
    let r: R = async {
        let org = find_org(&*b, &id).await?;
        control_access(&*b, &authed, &headers, BillingAction::UpdateOrg, BillingResource::Org(org.id), true)?;
        if org.delegate_billing_to_business {
            return Err(ApiError::new(400, "Organization is managed by an enterprise. Please use the enterprise API instead."));
        }
        let customer = org
            .customer_id
            .clone()
            .ok_or_else(|| ApiError::new(400, "Organization does not have a valid customer ID."))?;
        let not_found = || ApiError::new(404, format!("Budget with ID {budget_id} not found for organization {}.", org.login));
        b.budgets()
            .get(&customer, &budget_id)
            .await
            .map_err(|_| ApiError::new(500, "Unable to fetch budget data."))?
            .ok_or_else(not_found)?;
        let deleted = b
            .budgets()
            .delete(&customer, &budget_id)
            .await
            .map_err(|_| ApiError::new(500, "Unable to delete budget."))?;
        if !deleted {
            return Err(not_found());
        }
        ok(&Deleted { message: "Budget successfully deleted.", id: &budget_id })
    }
    .await;
    finish(&*b, r)
}
