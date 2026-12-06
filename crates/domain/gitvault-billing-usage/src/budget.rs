//! Budgets (spending limits): model, request validation with the legacy
//! messages, the store port and the enforcement decision.
//!
//! Legacy keeps budgets in the billing platform; the REST layer
//! (app/api/billing.rb:1196-2496, helpers 3119-3215 and 3677-4256) validates
//! and translates requests, and `Billing::Platform::Api::UpsertBudgetRequest`
//! (packages/billing/app/models/billing/platform/api/upsert_budget_request.rb)
//! checks the final payload. Alert thresholds are `Billing::Notifications`
//! (notifications.rb:6-13); default spending limits per trust tier are
//! `Billing::BudgetLimit::FindBudget` (budget_limit/find_budget.rb:4-17).

use std::future::Future;

use crate::UsageError;

/// `ORGANIZATION_BUDGET_SCOPES` (billing.rb:33).
pub const ORGANIZATION_BUDGET_SCOPES: &[&str] = &["repository", "organization", "multi_user_customer", "user"];
/// `ENTERPRISE_BUDGET_SCOPES` (billing.rb:34).
pub const ENTERPRISE_BUDGET_SCOPES: &[&str] =
    &["cost_center", "repository", "organization", "enterprise", "multi_user_customer", "multi_user_cost_center", "user"];
/// `USER_LEVEL_BUDGET_SCOPES` (billing.rb:35).
pub const USER_LEVEL_BUDGET_SCOPES: &[&str] = &["multi_user_cost_center", "multi_user_customer", "user"];
/// `VALID_BUDGET_TYPES` (billing.rb:37).
pub const VALID_BUDGET_TYPES: &[&str] = &["ProductPricing", "SkuPricing", "BundlePricing"];
/// `VALID_BUNDLE_PRICING_TARGET_IDS` (billing.rb:38).
pub const VALID_BUNDLE_PRICING_TARGET_IDS: &[&str] = &["premium_requests", "ai_credits"];
/// Fields a PATCH may not change (billing.rb:3120).
pub const RESTRICTED_UPDATE_FIELDS: &[&str] = &["budget_scope", "budget_entity_name", "budget_product_sku", "budget_type"];
/// `API_FIELD_NAMES` (billing.rb:41-50), applied in order.
pub const API_FIELD_NAMES: &[(&str, &str)] = &[
    ("targetId", "budget_entity_name"),
    ("targetType", "budget_scope"),
    ("targetAmount", "budget_amount"),
    ("includedUsageTargetAmount", "budget_included_amount"),
    ("pricingTargetType", "budget_type"),
    ("pricingTargetId", "budget_product_sku"),
    ("alertEnabled", "budget_alerting.will_alert"),
    ("alertRecipientUserIds", "budget_alerting.alert_recipient_user_ids"),
];
/// Alert thresholds in percent (notifications.rb:6-8).
pub const THRESHOLDS: [u32; 3] = [75, 90, 100];

/// Billing platform `targetType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TargetType {
    CustomerResource,
    Org,
    Repo,
    CostCenterResource,
    MultiUserCustomer,
    MultiUserCostCenter,
    User,
}

impl TargetType {
    pub fn key(self) -> &'static str {
        match self {
            TargetType::CustomerResource => "CustomerResource",
            TargetType::Org => "Org",
            TargetType::Repo => "Repo",
            TargetType::CostCenterResource => "CostCenterResource",
            TargetType::MultiUserCustomer => "MultiUserCustomer",
            TargetType::MultiUserCostCenter => "MultiUserCostCenter",
            TargetType::User => "User",
        }
    }

    /// `map_target_type_to_scope` (billing.rb:3846-3863).
    pub fn scope(self) -> &'static str {
        match self {
            TargetType::CustomerResource => "enterprise",
            TargetType::Org => "organization",
            TargetType::Repo => "repository",
            TargetType::CostCenterResource => "cost_center",
            TargetType::MultiUserCustomer => "multi_user_customer",
            TargetType::MultiUserCostCenter => "multi_user_cost_center",
            TargetType::User => "user",
        }
    }

    /// The scope label: `CustomerResource` seen through an organization
    /// endpoint is `organization` (billing.rb:3680-3686).
    pub fn scope_for(self, via_org: bool) -> &'static str {
        if via_org && self == TargetType::CustomerResource {
            "organization"
        } else {
            self.scope()
        }
    }

    pub fn is_multi_user(self) -> bool {
        matches!(self, TargetType::MultiUserCustomer | TargetType::MultiUserCostCenter)
    }
}

/// `pricingTargetType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PricingType {
    ProductPricing,
    SkuPricing,
    BundlePricing,
}

impl PricingType {
    pub fn key(self) -> &'static str {
        match self {
            PricingType::ProductPricing => "ProductPricing",
            PricingType::SkuPricing => "SkuPricing",
            PricingType::BundlePricing => "BundlePricing",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        match s {
            "ProductPricing" => Some(PricingType::ProductPricing),
            "SkuPricing" => Some(PricingType::SkuPricing),
            "BundlePricing" => Some(PricingType::BundlePricing),
            _ => None,
        }
    }
}

/// `budgetLimitType` (billing.rb:4233-4247).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitType {
    PreventFurtherUsage,
    AlertingOnly,
}

/// A budget as stored.
#[derive(Clone, Debug, PartialEq)]
pub struct Budget {
    pub uuid: String,
    pub customer_id: String,
    pub target_type: TargetType,
    pub target_id: String,
    /// Display name of the target (`target_name`).
    pub target_name: String,
    pub pricing_target_type: PricingType,
    pub pricing_target_id: String,
    /// Dollars.
    pub target_amount: f64,
    pub limit_type: LimitType,
    pub alert_enabled: bool,
    /// Logins (`alert_recipient_user_logins`).
    pub alert_recipients: Vec<String>,
    pub exclude_cost_center_usage: bool,
    /// `YYYY-MM-DD`.
    pub expires_at: Option<String>,
    /// Spent this cycle, dollars (`current_amount`).
    pub current_amount: f64,
}

/// The uniqueness key (`check_duplicate_budget`, billing.rb:3988-3997).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BudgetKey {
    pub customer_id: String,
    pub target_type: TargetType,
    pub target_id: String,
    pub pricing_target_id: String,
    pub pricing_target_type: PricingType,
}

impl Budget {
    pub fn key(&self) -> BudgetKey {
        BudgetKey {
            customer_id: self.customer_id.clone(),
            target_type: self.target_type,
            target_id: self.target_id.clone(),
            pricing_target_id: self.pricing_target_id.clone(),
            pricing_target_type: self.pricing_target_type,
        }
    }
}

/// One page of budgets (`get_all_budgets`).
#[derive(Clone, Debug, PartialEq)]
pub struct BudgetPage {
    pub budgets: Vec<Budget>,
    pub has_next_page: bool,
    pub total_count: u64,
}

/// List filter (`scope`, `exclude_scope` query parameters, compared with
/// [`TargetType::scope`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BudgetFilter {
    pub page: u64,
    pub per_page: u64,
    pub scope: Option<String>,
    pub exclude_scope: Option<String>,
}

/// Budget storage (legacy billing platform budgets API).
pub trait BudgetStore: Send + Sync {
    fn list<'a>(
        &'a self,
        customer_id: &'a str,
        filter: &'a BudgetFilter,
    ) -> impl Future<Output = Result<BudgetPage, UsageError>> + Send + 'a;
    fn get<'a>(&'a self, customer_id: &'a str, uuid: &'a str) -> impl Future<Output = Result<Option<Budget>, UsageError>> + Send + 'a;
    fn find_by_key<'a>(&'a self, key: &'a BudgetKey) -> impl Future<Output = Result<Option<Budget>, UsageError>> + Send + 'a;
    /// Insert (empty `uuid`, one is assigned) or replace.
    fn upsert(&self, budget: Budget) -> impl Future<Output = Result<Budget, UsageError>> + Send + '_;
    /// `false` when no such budget.
    fn delete<'a>(&'a self, customer_id: &'a str, uuid: &'a str) -> impl Future<Output = Result<bool, UsageError>> + Send + 'a;
}

/// Validation and lookup failures, each with its legacy status and message.
#[derive(Clone, Debug, PartialEq)]
pub enum BudgetError {
    /// billing.rb:3911.
    InvalidScope { scope: String, valid: &'static [&'static str] },
    /// billing.rb:3924.
    RepoEntityNameRequired,
    /// billing.rb:3935.
    InvalidRepoEntityName,
    /// billing.rb:3949, 4041.
    RepoNotFound(String),
    /// billing.rb:3960.
    RepoNotInOrg { repo: String, org: String },
    /// billing.rb:3975.
    ExcludeCostCenterOrgRequest,
    /// billing.rb:2028.
    ExcludeCostCenterEnterpriseOnly,
    /// billing.rb:1875.
    UserLevelSku { sku: String, scope: String },
    /// billing.rb:1883.
    InvalidBudgetType(String),
    /// billing.rb:3159.
    BundleNotFound(String),
    /// billing.rb:3183.
    SkuNotFound { sku: String, available: Vec<String> },
    /// billing.rb:3190.
    ProductNotFound { sku: String, available: Vec<String> },
    /// billing.rb:3125.
    RestrictedFields(Vec<&'static str>),
    /// `InvalidBudgetParametersError` (billing.rb:4221, 4243, 4180, 4195):
    /// the message as raised.
    InvalidParameters(String),
    /// billing.rb:1904.
    InvalidAlertRecipients(Vec<String>),
    /// `UpsertBudgetRequest::InvalidRequestError` (billing.rb:1956-1961),
    /// message already translated.
    InvalidRequest(String),
    /// billing.rb:4011.
    Duplicate,
    /// billing.rb:4006.
    DuplicateCheckUnavailable,
}

impl BudgetError {
    pub fn status(&self) -> u16 {
        match self {
            BudgetError::RepoNotFound(_)
            | BudgetError::BundleNotFound(_)
            | BudgetError::SkuNotFound { .. }
            | BudgetError::ProductNotFound { .. } => 404,
            BudgetError::RepoNotInOrg { .. } => 403,
            BudgetError::Duplicate => 409,
            BudgetError::DuplicateCheckUnavailable => 503,
            _ => 400,
        }
    }

    pub fn message(&self) -> String {
        match self {
            BudgetError::InvalidScope { scope, valid } => {
                format!("Invalid budget_scope '{scope}'. Must be one of: {}.", valid.join(", "))
            }
            BudgetError::RepoEntityNameRequired => "budget_entity_name is required for repository scope budgets.".into(),
            BudgetError::InvalidRepoEntityName => "Invalid budget_entity_name format. Repository budgets must use 'owner/repo' format or just 'repo' for organization endpoints.".into(),
            BudgetError::RepoNotFound(r) => format!("Repository '{r}' not found."),
            BudgetError::RepoNotInOrg { repo, org } => format!("Repository '{repo}' does not belong to organization '{org}'."),
            BudgetError::ExcludeCostCenterOrgRequest => "exclude_cost_center_usage is not supported for organization budget requests.".into(),
            BudgetError::ExcludeCostCenterEnterpriseOnly => "exclude_cost_center_usage can only be used with enterprise-scoped budgets.".into(),
            BudgetError::UserLevelSku { sku, scope } => format!(
                "Invalid budget_product_sku '{sku}'. Must be one of: {} for {scope} budget scope.",
                VALID_BUNDLE_PRICING_TARGET_IDS.join(", ")
            ),
            BudgetError::InvalidBudgetType(t) => {
                format!("Invalid budget_type '{t}'. Must be one of: {}.", VALID_BUDGET_TYPES.join(", "))
            }
            BudgetError::BundleNotFound(s) => format!(
                "Bundle '{s}' not found. Available bundles: {}.",
                VALID_BUNDLE_PRICING_TARGET_IDS.join(", ")
            ),
            BudgetError::SkuNotFound { sku, available } => format!("SKU '{sku}' not found. Available SKUs: {}.", available.join(", ")),
            BudgetError::ProductNotFound { sku, available } => {
                format!("Product '{sku}' not found. Available products: {}.", available.join(", "))
            }
            BudgetError::RestrictedFields(f) => format!("The following fields cannot be updated: {}.", f.join(", ")),
            BudgetError::InvalidParameters(m) => m.clone(),
            BudgetError::InvalidAlertRecipients(m) => format!("Invalid alert recipients: {} do not exist.", m.join(", ")),
            BudgetError::InvalidRequest(m) => {
                if m.is_empty() {
                    "Invalid request parameters.".into()
                } else {
                    format!("Invalid request parameters. {m}")
                }
            }
            BudgetError::Duplicate => "A budget with the same scope and entity already exists.".into(),
            BudgetError::DuplicateCheckUnavailable => "Unable to verify budget uniqueness. Please try again later.".into(),
        }
    }
}

/// A budget amount as sent: a JSON number, a string, or anything else.
#[derive(Clone, Debug, PartialEq)]
pub enum AmountInput {
    Number(f64),
    Text(String),
    Invalid,
}

/// A create/update request body, after JSON parsing. `keys` holds the
/// top-level keys present (legacy checks `key?`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BudgetRequest {
    pub keys: Vec<String>,
    pub budget_scope: Option<String>,
    pub budget_entity_name: Option<String>,
    pub budget_type: Option<String>,
    pub budget_product_sku: Option<String>,
    pub budget_amount: Option<AmountInput>,
    pub prevent_further_usage: Option<bool>,
    pub will_alert: Option<bool>,
    /// `budget_alerting.alert_recipients`, when the key is present.
    pub alert_recipients: Option<Vec<String>>,
    pub user: Option<String>,
}

fn present(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|v| !v.trim().is_empty())
}

impl BudgetRequest {
    pub fn has_key(&self, k: &str) -> bool {
        self.keys.iter().any(|x| x == k)
    }

    pub fn scope(&self) -> Option<&str> {
        present(&self.budget_scope)
    }

    pub fn product_sku(&self) -> Option<&str> {
        present(&self.budget_product_sku)
    }

    pub fn budget_type(&self) -> Option<&str> {
        present(&self.budget_type)
    }
}

/// A repository as seen by budget validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoRef {
    pub id: u64,
    pub name: String,
    pub owner_id: u64,
    pub owner_is_org: bool,
}

/// Is `name` an acceptable repository `budget_entity_name` (billing.rb:3933):
/// `repo` or `owner/repo`.
pub fn valid_repo_entity_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    matches!(parts.len(), 1 | 2) && parts.iter().all(|p| !p.is_empty())
}

/// `validate_organization_budget_request` (billing.rb:3904-3984). `repo` is
/// the result of `find_repository_by_name` for the entity name, looked up
/// by the caller when the scope is `repository` and the name is well formed.
pub fn validate_org_request(
    req: &BudgetRequest,
    org_id: u64,
    org_login: &str,
    repo: Option<&RepoRef>,
) -> Result<(), BudgetError> {
    if let Some(scope) = req.scope() {
        if !ORGANIZATION_BUDGET_SCOPES.contains(&scope) {
            return Err(BudgetError::InvalidScope { scope: scope.to_owned(), valid: ORGANIZATION_BUDGET_SCOPES });
        }
        if scope == "repository" {
            let name = present(&req.budget_entity_name).ok_or(BudgetError::RepoEntityNameRequired)?;
            if !valid_repo_entity_name(name) {
                return Err(BudgetError::InvalidRepoEntityName);
            }
            let repo = repo.ok_or_else(|| BudgetError::RepoNotFound(name.to_owned()))?;
            if repo.owner_id != org_id || !repo.owner_is_org {
                return Err(BudgetError::RepoNotInOrg { repo: name.to_owned(), org: org_login.to_owned() });
            }
        }
    }
    if req.has_key("exclude_cost_center_usage") {
        return Err(BudgetError::ExcludeCostCenterOrgRequest);
    }
    Ok(())
}

/// User-level scopes only take bundles (billing.rb:1872-1876).
pub fn validate_user_level_sku(req: &BudgetRequest) -> Result<(), BudgetError> {
    let scope = req.budget_scope.as_deref().unwrap_or("");
    let sku = req.budget_product_sku.as_deref().unwrap_or("");
    if USER_LEVEL_BUDGET_SCOPES.contains(&scope) && !VALID_BUNDLE_PRICING_TARGET_IDS.contains(&sku) {
        return Err(BudgetError::UserLevelSku { sku: sku.to_owned(), scope: scope.to_owned() });
    }
    Ok(())
}

/// `validate_budget_product_sku!` (billing.rb:3148-3200) without the
/// token-based-billing SKU renames. `products` and `skus` are what the
/// customer has enabled; an empty list skips the check, as in legacy.
pub fn validate_product_sku(req: &BudgetRequest, products: &[String], skus: &[String]) -> Result<(), BudgetError> {
    let (Some(sku), Some(kind)) = (req.product_sku(), req.budget_type()) else {
        return Ok(());
    };
    let sorted = |v: &[String]| {
        let mut v = v.to_vec();
        v.sort();
        v
    };
    match kind {
        "BundlePricing" if !VALID_BUNDLE_PRICING_TARGET_IDS.contains(&sku) => Err(BudgetError::BundleNotFound(sku.to_owned())),
        "BundlePricing" => Ok(()),
        "SkuPricing" if !skus.is_empty() && !skus.iter().any(|s| s == sku) => {
            Err(BudgetError::SkuNotFound { sku: sku.to_owned(), available: sorted(skus) })
        }
        "SkuPricing" => Ok(()),
        _ if !products.is_empty() && !products.iter().any(|p| p == sku) => {
            Err(BudgetError::ProductNotFound { sku: sku.to_owned(), available: sorted(products) })
        }
        _ => Ok(()),
    }
}

/// `budget_type` must be known (billing.rb:1880-1884).
pub fn validate_budget_type(req: &BudgetRequest) -> Result<(), BudgetError> {
    match req.budget_type() {
        Some(t) if !VALID_BUDGET_TYPES.contains(&t) => Err(BudgetError::InvalidBudgetType(t.to_owned())),
        _ => Ok(()),
    }
}

/// `validate_budget_update_restricted_fields` (billing.rb:3119-3128).
pub fn validate_restricted_fields(req: &BudgetRequest) -> Result<(), BudgetError> {
    let found: Vec<&'static str> = RESTRICTED_UPDATE_FIELDS.iter().copied().filter(|f| req.has_key(f)).collect();
    if found.is_empty() {
        Ok(())
    } else {
        Err(BudgetError::RestrictedFields(found))
    }
}

/// `translate_budget_field_names` (billing.rb:3131-3143).
pub fn translate_field_names(message: &str, user_scope: bool) -> String {
    let mut out = message.to_owned();
    for (schema, api) in API_FIELD_NAMES {
        let api = if *schema == "targetId" && user_scope { "user" } else { api };
        out = out.replace(schema, api);
    }
    out
}

/// What the caller resolved before [`prepare_org_upsert`]: the `user`
/// login's id for user-scoped budgets, and the alert recipient logins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolved {
    /// `Some(None)`: a `user` was given and not found.
    pub user_id: Option<Option<u64>>,
    /// Recipient logins that do not exist.
    pub missing_recipients: Vec<String>,
}

/// `Billing::Platform::Api::UpsertBudgetRequest#sanitize_budget_amount`
/// (upsert_budget_request.rb:272-291), with schema field names.
fn sanitize_amount(v: &AmountInput) -> Result<f64, String> {
    let n = match v {
        AmountInput::Number(n) => *n,
        AmountInput::Text(s) => s.trim().parse::<f64>().map_err(|_| "targetAmount must be a valid number".to_owned())?,
        AmountInput::Invalid => return Err("targetAmount must be a valid number".into()),
    };
    if !n.is_finite() {
        return Err("targetAmount must be a valid number".into());
    }
    if n % 1.0 != 0.0 {
        return Err("targetAmount must be a whole number".into());
    }
    if !(0.0..=100_000_000.0).contains(&n) {
        return Err("targetAmount must be between 0 and 100,000,000".into());
    }
    Ok(n)
}

/// Builds the budget to store for an organization endpoint create
/// (`existing` is `None`) or update: `transform_budget_upsert_request_data`
/// with `use_org_api: true` (billing.rb:4065-4214), the repository target
/// override (billing.rb:1909-1918), and `UpsertBudgetRequest#validate_params`
/// (upsert_budget_request.rb:185-216). Feature-flagged paths
/// (`billing_budget_expiration`, `billing_fungible_ai_credits`,
/// `billing_disable_user_level_budget_alerts`) take their flag-off branch.
pub fn prepare_org_upsert(
    req: &BudgetRequest,
    customer_id: &str,
    org_login: &str,
    existing: Option<&Budget>,
    repo: Option<&RepoRef>,
    resolved: &Resolved,
) -> Result<Budget, BudgetError> {
    // Target.
    let (mut target_type, mut target_id, mut target_name) = match existing {
        Some(b) => (b.target_type, Some(b.target_id.clone()), b.target_name.clone()),
        None => {
            let mut t = (TargetType::CustomerResource, Some(customer_id.to_owned()), org_login.to_owned());
            match req.budget_scope.as_deref() {
                Some("multi_user_customer") => t.0 = TargetType::MultiUserCustomer,
                Some("user") => {
                    t.0 = TargetType::User;
                    t.1 = match (&req.user, resolved.user_id) {
                        (Some(login), _) if login.trim().is_empty() => None,
                        (None, _) => None,
                        (Some(login), Some(None)) | (Some(login), None) => {
                            return Err(BudgetError::InvalidParameters(format!("User '{login}' not found")))
                        }
                        (Some(login), Some(Some(id))) => {
                            t.2 = login.clone();
                            Some(id.to_string())
                        }
                    };
                }
                _ => {}
            }
            t
        }
    };

    // Alert recipients.
    let recipients: Vec<String> = match &req.alert_recipients {
        Some(list) => {
            if !resolved.missing_recipients.is_empty() {
                return Err(BudgetError::InvalidAlertRecipients(resolved.missing_recipients.clone()));
            }
            list.clone()
        }
        None => existing.map(|b| b.alert_recipients.clone()).unwrap_or_default(),
    };

    let limit_type = match (req.prevent_further_usage, existing) {
        (Some(true), _) => LimitType::PreventFurtherUsage,
        (Some(false), _) => LimitType::AlertingOnly,
        (None, Some(b)) => b.limit_type,
        (None, None) => return Err(BudgetError::InvalidParameters("prevent_further_usage must be provided".into())),
    };
    let alert_enabled = req.will_alert.unwrap_or_else(|| existing.is_some_and(|b| b.alert_enabled));
    if alert_enabled && recipients.is_empty() {
        return Err(BudgetError::InvalidParameters("Alert recipients are required when budget alerting is enabled".into()));
    }
    if req.has_key("budget_included_amount") {
        return Err(BudgetError::InvalidParameters("budget_included_amount is not supported.".into()));
    }

    if existing.is_none() && req.budget_scope.as_deref() == Some("repository") {
        let name = req.budget_entity_name.clone().unwrap_or_default();
        let repo = repo.ok_or(BudgetError::RepoNotFound(name))?;
        target_type = TargetType::Repo;
        target_id = Some(repo.id.to_string());
        target_name = repo.name.clone();
    }

    let pricing_type = req.budget_type.clone().or_else(|| existing.map(|b| b.pricing_target_type.key().to_owned()));
    let pricing_id = req.budget_product_sku.clone().or_else(|| existing.map(|b| b.pricing_target_id.clone()));
    let amount = match &req.budget_amount {
        Some(a) => Some(a.clone()),
        None => existing.map(|b| AmountInput::Number(b.target_amount)),
    };

    // validate_params.
    let user_scope = req.budget_scope.as_deref() == Some("user");
    let invalid = |m: &str| BudgetError::InvalidRequest(translate_field_names(m, user_scope));
    let mut missing = Vec::new();
    if target_id.is_none() {
        missing.push("targetId");
    }
    if pricing_type.is_none() {
        missing.push("pricingTargetType");
    }
    if pricing_id.is_none() {
        missing.push("pricingTargetId");
    }
    if !missing.is_empty() {
        return Err(invalid(&format!("Missing required fields: {}", missing.join(", "))));
    }
    let amount = amount.ok_or_else(|| invalid("targetAmount is required"))?;
    let amount = sanitize_amount(&amount).map_err(|m| invalid(&m))?;
    let pricing_id = pricing_id.unwrap_or_default();
    if pricing_id.trim().is_empty() {
        return Err(invalid("pricingTargetId must be provided"));
    }
    let pricing_type = PricingType::from_key(pricing_type.as_deref().unwrap_or("")).ok_or_else(|| invalid(""))?;

    Ok(Budget {
        uuid: existing.map(|b| b.uuid.clone()).unwrap_or_default(),
        customer_id: customer_id.to_owned(),
        target_type,
        target_id: target_id.unwrap_or_default(),
        target_name,
        pricing_target_type: pricing_type,
        pricing_target_id: pricing_id,
        target_amount: amount,
        limit_type,
        alert_enabled,
        alert_recipients: recipients,
        exclude_cost_center_usage: existing.is_some_and(|b| b.exclude_cost_center_usage),
        expires_at: existing.and_then(|b| b.expires_at.clone()),
        current_amount: existing.map_or(0.0, |b| b.current_amount),
    })
}

/// `check_duplicate_budget` (billing.rb:3988-4015).
pub async fn check_duplicate<S: BudgetStore>(store: &S, key: &BudgetKey) -> Result<(), BudgetError> {
    match store.find_by_key(key).await {
        Ok(None) => Ok(()),
        Ok(Some(_)) => Err(BudgetError::Duplicate),
        Err(_) => Err(BudgetError::DuplicateCheckUnavailable),
    }
}

// ---------------------------------------------------------------------------
// Enforcement

/// Alert level of a crossed threshold (notifications.rb:9-13).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AlertLevel {
    Info,
    Warn,
    Error,
}

impl AlertLevel {
    pub fn key(self) -> &'static str {
        match self {
            AlertLevel::Info => "info",
            AlertLevel::Warn => "warn",
            AlertLevel::Error => "error",
        }
    }

    pub fn threshold(self) -> u32 {
        match self {
            AlertLevel::Info => 75,
            AlertLevel::Warn => 90,
            AlertLevel::Error => 100,
        }
    }

    fn from_threshold(t: u32) -> Self {
        match t {
            75 => AlertLevel::Info,
            90 => AlertLevel::Warn,
            _ => AlertLevel::Error,
        }
    }
}

/// Whether a charge may proceed, and which alert it triggers.
#[derive(Clone, Debug, PartialEq)]
pub enum SpendDecision {
    Allow,
    /// Allowed; these budgets crossed a threshold with alerting on.
    AllowWithAlerts(Vec<(String, AlertLevel)>),
    /// A `PreventFurtherUsage` budget would be exceeded (uuid).
    Deny { budget: String },
}

impl SpendDecision {
    pub fn allowed(&self) -> bool {
        !matches!(self, SpendDecision::Deny { .. })
    }
}

/// What a charge is for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChargeScope {
    pub customer_id: String,
    pub product: String,
    pub sku: String,
    pub org_id: Option<u64>,
    pub repo_id: Option<u64>,
    pub user_id: Option<u64>,
    pub cost_center_id: Option<String>,
}

impl Budget {
    /// Expired budgets (`expires_at` before `today`, `YYYY-MM-DD`) no longer apply.
    pub fn active_on(&self, today: &str) -> bool {
        self.expires_at.as_deref().is_none_or(|e| e >= today)
    }

    /// Does this budget cover the charge.
    pub fn applies_to(&self, c: &ChargeScope) -> bool {
        if self.customer_id != c.customer_id {
            return false;
        }
        let pricing = match self.pricing_target_type {
            PricingType::ProductPricing => self.pricing_target_id == c.product,
            PricingType::SkuPricing => self.pricing_target_id == c.sku,
            PricingType::BundlePricing => false,
        };
        let id = |v: Option<u64>| v.map(|v| v.to_string());
        let target = match self.target_type {
            TargetType::CustomerResource | TargetType::MultiUserCustomer => true,
            TargetType::Org => id(c.org_id).as_deref() == Some(self.target_id.as_str()),
            TargetType::Repo => id(c.repo_id).as_deref() == Some(self.target_id.as_str()),
            TargetType::User => id(c.user_id).as_deref() == Some(self.target_id.as_str()),
            TargetType::CostCenterResource | TargetType::MultiUserCostCenter => {
                c.cost_center_id.as_deref() == Some(self.target_id.as_str())
            }
        };
        pricing && target
    }
}

fn percent(amount: f64, target: f64) -> f64 {
    if target <= 0.0 {
        if amount > 0.0 { f64::INFINITY } else { 0.0 }
    } else {
        amount / target * 100.0
    }
}

/// The enforcement decision for a charge of `amount` dollars against the
/// active budgets that cover it. Any covering `PreventFurtherUsage` budget
/// whose spend would go above its amount denies; otherwise budgets with
/// alerting on report the highest threshold the charge crosses.
pub fn evaluate(budgets: &[Budget], charge: &ChargeScope, amount: f64, today: &str) -> SpendDecision {
    let mut alerts = Vec::new();
    for b in budgets.iter().filter(|b| b.active_on(today) && b.applies_to(charge)) {
        let after = b.current_amount + amount;
        if b.limit_type == LimitType::PreventFurtherUsage && after > b.target_amount && amount > 0.0 {
            return SpendDecision::Deny { budget: b.uuid.clone() };
        }
        if b.alert_enabled {
            let (before_pct, after_pct) = (percent(b.current_amount, b.target_amount), percent(after, b.target_amount));
            if let Some(t) = THRESHOLDS.iter().rev().find(|t| before_pct < **t as f64 && after_pct >= **t as f64) {
                alerts.push((b.uuid.clone(), AlertLevel::from_threshold(*t)));
            }
        }
    }
    if alerts.is_empty() {
        SpendDecision::Allow
    } else {
        SpendDecision::AllowWithAlerts(alerts)
    }
}

/// Account trust tier (`TrustTiers::Tier`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustTier {
    Trusted,
    Neutral,
    Untrusted,
}

/// `FindBudget.by_tier`: the default spending limit in cents; `None` is
/// unlimited (find_budget.rb:5-16).
pub fn default_spending_limit_cents(tier: TrustTier) -> Option<u64> {
    match tier {
        TrustTier::Trusted => None,
        TrustTier::Neutral | TrustTier::Untrusted => Some(1000 * 100),
    }
}
