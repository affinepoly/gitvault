//! JSON shapes: `usage_report_hash` / `user_usage_report_hash`
//! (app/api/serializer/billing_dependency.rb:11-58) and
//! `user_friendly_budget_schema` (app/api/billing.rb:3677-3756); request
//! body parsing into the domain `BudgetRequest`.

use serde::Serialize;
use serde_json::Value;

use gitvault_billing_usage::budget::{AmountInput, Budget, BudgetRequest, LimitType, TargetType};

/// Legacy `deliver_error!` body with an absolute documentation URL.
#[derive(Serialize)]
pub struct MovedBody<'a> {
    pub message: &'a str,
    pub documentation_url: &'a str,
    pub status: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageItem {
    pub date: String,
    pub product: String,
    pub sku: String,
    pub quantity: f64,
    pub unit_type: String,
    pub price_per_unit: f64,
    pub gross_amount: f64,
    pub discount_amount: f64,
    pub net_amount: f64,
    /// Absent in the user report.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub organization_name: Option<String>,
    pub repository_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageReport {
    pub usage_items: Vec<UsageItem>,
}

#[derive(Serialize)]
pub struct Alerting {
    pub will_alert: bool,
    pub alert_recipients: Vec<String>,
}

#[derive(Serialize)]
pub struct BudgetJson {
    pub id: String,
    pub budget_type: &'static str,
    pub budget_product_sku: String,
    pub budget_scope: &'static str,
    pub budget_amount: i64,
    pub prevent_further_usage: bool,
    pub budget_entity_name: String,
    pub budget_alerting: Alerting,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_cost_center_usage: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consumed_amount: Option<f64>,
    /// Present (possibly null) for user budgets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<Option<String>>,
}

/// `user_friendly_budget_schema` for an organization endpoint. `user_param`
/// is whether a `user` query parameter was given; `user_login` is the
/// login of a user budget's target.
pub fn budget_json(b: &Budget, org_login: &str, user_param: bool, user_login: Option<Option<String>>) -> BudgetJson {
    let via_org = true;
    let scope = b.target_type.scope_for(via_org);
    let entity = if b.target_type == TargetType::CustomerResource { org_login.to_owned() } else { b.target_name.clone() };
    let consumed = b.target_type == TargetType::User || (b.target_type.is_multi_user() && user_param);
    BudgetJson {
        id: b.uuid.clone(),
        budget_type: b.pricing_target_type.key(),
        budget_product_sku: b.pricing_target_id.clone(),
        budget_scope: scope,
        budget_amount: b.target_amount as i64,
        prevent_further_usage: b.limit_type == LimitType::PreventFurtherUsage,
        budget_entity_name: entity,
        budget_alerting: Alerting { will_alert: b.alert_enabled, alert_recipients: b.alert_recipients.clone() },
        expires_at: b.expires_at.clone(),
        exclude_cost_center_usage: (scope == "enterprise").then_some(b.exclude_cost_center_usage),
        consumed_amount: consumed.then_some(b.current_amount),
        user: if b.target_type == TargetType::User { Some(user_login.flatten()) } else { None },
    }
}

fn text(v: Option<&Value>) -> Option<String> {
    match v {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(other) => Some(other.to_string()),
    }
}

/// A create/update body. `None` when the body is not a JSON object (legacy
/// "Invalid JSON in request body.").
pub fn parse_budget_request(body: &[u8]) -> Option<BudgetRequest> {
    let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(body) else {
        return None;
    };
    let alerting = map.get("budget_alerting").and_then(Value::as_object);
    Some(BudgetRequest {
        keys: map.keys().cloned().collect(),
        budget_scope: text(map.get("budget_scope")),
        budget_entity_name: text(map.get("budget_entity_name")),
        budget_type: text(map.get("budget_type")),
        budget_product_sku: text(map.get("budget_product_sku")),
        budget_amount: match map.get("budget_amount") {
            None | Some(Value::Null) => None,
            Some(Value::Number(n)) => Some(n.as_f64().map_or(AmountInput::Invalid, AmountInput::Number)),
            Some(Value::String(s)) => Some(AmountInput::Text(s.clone())),
            Some(_) => Some(AmountInput::Invalid),
        },
        prevent_further_usage: map.get("prevent_further_usage").and_then(Value::as_bool),
        will_alert: match alerting.and_then(|a| a.get("will_alert")) {
            None | Some(Value::Null) => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(_) => Some(true),
        },
        alert_recipients: alerting.and_then(|a| a.get("alert_recipients")).map(|v| match v {
            Value::Array(items) => items.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect(),
            _ => Vec::new(),
        }),
        user: text(map.get("user")),
    })
}
