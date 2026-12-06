//! Billing endpoints end to end over the in-memory backend. Expected
//! bodies and messages come from `app/api/billing.rb` and
//! `app/api/serializer/billing_dependency.rb`.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::ApiConfig;
use gitvault_api_billing::memory::MemBillingBackend;
use gitvault_api_billing::{routes, BillingAction as A, BillingResource as Res, EnterpriseAccount, OrgAccount, UserAccount};
use gitvault_billing_usage::budget::RepoRef;
use gitvault_billing_usage::{UsageRecord, UsageStore};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Grant, Principal, RepoFacts};

const ORG: u64 = 10;
const DELEGATED: u64 = 11;
const NOCUST: u64 = 12;
const ENT: u64 = 20;
const ADMIN: u64 = 1;
const MEMBER: u64 = 2;
const BOB: u64 = 3;
// 2024-03-15T00:00:00Z
const NOW: u64 = 1_710_460_800;
const MAR5: i64 = 1_709_596_800;

#[derive(Debug)]
struct Narrow;
impl CredentialGrant for Narrow {
    fn kind(&self) -> CredentialKind {
        CredentialKind::FineGrainedToken
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        false
    }
}

fn record(entity: &str, at: i64, sku: &str, qty: f64, org: Option<u64>, repo: Option<u64>) -> UsageRecord {
    UsageRecord {
        usage_entity_id: entity.into(),
        usage_at: at,
        product: "actions".into(),
        sku: sku.into(),
        quantity: qty,
        unit_type: "Minutes".into(),
        price_per_unit: 0.008,
        gross_amount: qty * 0.008,
        discount_amount: 0.0,
        net_amount: qty * 0.008,
        org_id: org,
        repo_id: repo,
    }
}

async fn setup() -> Arc<MemBillingBackend> {
    let b = MemBillingBackend::new(
        ApiConfig { api_base: "https://api.gitvault.test".into(), docs_base: "https://docs.gitvault.test".into() },
        NOW,
    );
    b.authn.insert("admin", ADMIN);
    b.authn.insert("member", MEMBER);
    b.authn.insert_principal("narrow", Principal::with_grant(ADMIN, Arc::new(Narrow)));
    b.authn.insert_principal(
        "inst",
        Principal::Installation { installation_id: 99, bot_id: 500, grant: Grant::new(Narrow) },
    );
    let acc = &b.accounts;
    acc.add_user(UserAccount { id: ADMIN, login: "admin".into(), customer_id: Some("cu-admin".into()) });
    acc.add_user(UserAccount { id: MEMBER, login: "member".into(), customer_id: None });
    acc.add_user(UserAccount { id: BOB, login: "bob".into(), customer_id: None });
    acc.add_org(OrgAccount { id: ORG, login: "acme".into(), customer_id: Some("cu-acme".into()), delegate_billing_to_business: false, business_customer_id: None });
    acc.add_org(OrgAccount { id: DELEGATED, login: "sub".into(), customer_id: None, delegate_billing_to_business: true, business_customer_id: Some("cu-ent".into()) });
    acc.add_org(OrgAccount { id: NOCUST, login: "poor".into(), customer_id: None, delegate_billing_to_business: false, business_customer_id: None });
    acc.add_enterprise(EnterpriseAccount { id: ENT, slug: "big".into(), customer_id: "cu-ent".into() });
    acc.add_member(ORG, BOB);
    acc.add_repo(RepoRef { id: 100, name: "widgets".into(), owner_id: ORG, owner_is_org: true }, "acme");
    acc.add_repo(RepoRef { id: 101, name: "other".into(), owner_id: 77, owner_is_org: true }, "elsewhere");
    acc.add_cost_center("cu-ent", "cc-1");
    let z = &b.authz;
    for org in [ORG, DELEGATED, NOCUST] {
        for a in [A::ViewOrgSettings, A::ViewOrgUsage, A::UpdateOrg, A::ManageOrgBilling] {
            z.allow(ADMIN, a, Res::Org(org));
        }
    }
    z.allow(MEMBER, A::ViewOrgSettings, Res::Org(ORG));
    z.allow(ADMIN, A::ReadUserPlan, Res::User(ADMIN));
    z.allow(ADMIN, A::ManageBusinessBilling, Res::Enterprise(ENT));
    z.allow(ADMIN, A::ViewBusinessBilling, Res::Enterprise(ENT));
    z.allow_installation(99, A::ViewOrgSettings, Res::Org(ORG));
    z.allow_installation(99, A::ReadUserPlan, Res::User(ADMIN));

    b.usage.record(record("cu-acme", MAR5 + 60, "linux", 10.0, Some(ORG), Some(100))).await.unwrap();
    b.usage.record(record("cu-acme", MAR5 + 120, "linux", 5.0, Some(ORG), Some(100))).await.unwrap();
    b.usage.record(record("cu-acme", MAR5 - 400 * 86_400, "linux", 1.0, Some(ORG), None)).await.unwrap();
    b.usage.record(record("cu-ent", MAR5, "macos", 20.0, Some(DELEGATED), None)).await.unwrap();
    b.usage.record(record("cu-ent", MAR5, "linux", 3.0, Some(55), None)).await.unwrap();
    b.usage.record(record("cu-admin", MAR5, "linux", 2.0, None, Some(100))).await.unwrap();
    Arc::new(b)
}

async fn call(b: &Arc<MemBillingBackend>, method: &str, uri: &str, token: Option<&str>, body: Option<&str>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let req = req.body(body.map_or_else(Body::empty, |s| Body::from(s.to_owned()))).unwrap();
    let res = routes::<MemBillingBackend>().with_state(b.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    LAST_RAW.with(|r| *r.borrow_mut() = text.clone());
    (status, if text.is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap() })
}

thread_local! {
    static LAST_RAW: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The keys' first occurrences in the last raw response body are in this
/// order (`Value` does not keep key order).
fn assert_order(keys: &[&str]) {
    LAST_RAW.with(|raw| {
        let raw = raw.borrow();
        let pos: Vec<usize> = keys
            .iter()
            .map(|k| raw.find(&format!("\"{k}\":")).unwrap_or_else(|| panic!("{k} missing in {raw}")))
            .collect();
        assert!(pos.windows(2).all(|w| w[0] < w[1]), "order {keys:?} in {raw}");
    });
}

#[tokio::test]
async fn retired_endpoints_are_gone() {
    let b = setup().await;
    let (s, body) = call(&b, "GET", "/organizations/10/settings/billing/actions", Some("admin"), None).await;
    assert_eq!(s, StatusCode::GONE);
    assert_eq!(
        body,
        json!({"message": "This endpoint has been moved.", "documentation_url": "https://gh.io/billing-api-updates-org", "status": "410"})
    );
    let (s, body) = call(&b, "GET", "/user/1/settings/billing/packages", Some("admin"), None).await;
    assert_eq!((s, body["documentation_url"].as_str()), (StatusCode::GONE, Some("https://gh.io/billing-api-updates-user")));
    let (s, body) = call(&b, "GET", "/enterprises/20/settings/billing/shared-storage", Some("admin"), None).await;
    assert_eq!((s, body["documentation_url"].as_str()), (StatusCode::GONE, Some("https://gh.io/billing-api-updates")));
    // allow_integrations: false on the user endpoints.
    let (s, body) = call(&b, "GET", "/user/1/settings/billing/actions", Some("inst"), None).await;
    assert_eq!((s, body["message"].as_str()), (StatusCode::FORBIDDEN, Some("Resource not accessible by integration")));
    assert_eq!(call(&b, "GET", "/organizations/10/settings/billing/actions", Some("inst"), None).await.0, StatusCode::GONE);
    assert_eq!(call(&b, "GET", "/organizations/10/settings/billing/actions", None, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&b, "GET", "/organizations/10/settings/billing/actions", Some("bogus"), None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&b, "GET", "/organizations/999/settings/billing/actions", Some("admin"), None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&b, "GET", "/enterprises/20/settings/billing/actions", Some("member"), None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn org_usage_report() {
    let b = setup().await;
    let (s, body) = call(&b, "GET", "/organizations/10/settings/billing/usage?year=2024&month=3", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    let items = body["usageItems"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_order(&["date", "product", "sku", "quantity", "unitType", "pricePerUnit", "grossAmount", "discountAmount", "netAmount", "organizationName", "repositoryName"]);
    assert_eq!(items[0]["date"], "2024-03-05T00:00:00Z");
    assert_eq!(items[0]["quantity"], 15.0);
    assert_eq!(items[0]["organizationName"], "acme");
    assert_eq!(items[0]["repositoryName"], "widgets");
    // Year defaults to the current one and excludes 2023 usage.
    let (_, body) = call(&b, "GET", "/organizations/10/settings/billing/usage", Some("admin"), None).await;
    assert_eq!(body["usageItems"].as_array().unwrap().len(), 1);
    // Delegated: the enterprise customer, filtered to the org.
    let (_, body) = call(&b, "GET", "/organizations/11/settings/billing/usage", Some("admin"), None).await;
    let items = body["usageItems"].as_array().unwrap();
    assert_eq!((items.len(), items[0]["sku"].as_str(), items[0]["repositoryName"].as_str()), (1, Some("macos"), Some("")));

    let (s, body) = call(&b, "GET", "/organizations/10/settings/billing/usage?hour=1", Some("admin"), None).await;
    assert_eq!((s, body["message"].as_str()), (StatusCode::BAD_REQUEST, Some("Hourly time period filtering is deprecated")));
    let (s, body) = call(&b, "GET", "/organizations/12/settings/billing/usage", Some("admin"), None).await;
    assert_eq!((s, body["message"].as_str()), (StatusCode::FORBIDDEN, Some("No access to billing usage data.")));
    assert_eq!(call(&b, "GET", "/organizations/10/settings/billing/usage", Some("member"), None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&b, "GET", "/organizations/10/settings/billing/usage", Some("narrow"), None).await.0, StatusCode::NOT_FOUND);
    b.usage.fail_unavailable(true);
    let (s, body) = call(&b, "GET", "/organizations/10/settings/billing/usage", Some("admin"), None).await;
    assert_eq!((s, body["message"].as_str()), (StatusCode::SERVICE_UNAVAILABLE, Some("Unable to get billing usage data.")));
}

#[tokio::test]
async fn user_and_enterprise_usage_reports() {
    let b = setup().await;
    let (s, body) = call(&b, "GET", "/user/1/settings/billing/usage?year=2024&month=3&day=5", Some("admin"), None).await;
    assert_eq!(s, StatusCode::OK);
    let item = &body["usageItems"][0];
    assert!(item.get("organizationName").is_none());
    assert_eq!(item["repositoryName"], "widgets");
    let (s, body) = call(&b, "GET", "/user/1/settings/billing/usage", Some("inst"), None).await;
    assert_eq!((s, body["message"].as_str()), (StatusCode::FORBIDDEN, Some("Resource not accessible by integration")));

    let (_, body) = call(&b, "GET", "/enterprises/20/settings/billing/usage", Some("admin"), None).await;
    let items = body["usageItems"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["organizationName"], "");
    assert_eq!(items[1]["organizationName"], "sub");
    let (s, body) = call(&b, "GET", "/enterprises/20/settings/billing/usage?cost_center_id=nope", Some("admin"), None).await;
    assert_eq!((s, body), (StatusCode::OK, json!({"usageItems": []})));
    let (_, body) = call(&b, "GET", "/enterprises/20/settings/billing/usage?cost_center_id=cc-1", Some("admin"), None).await;
    assert_eq!(body, json!({"usageItems": []}));
}

const CREATE: &str = r#"{"budget_scope":"organization","budget_type":"ProductPricing","budget_product_sku":"actions","budget_amount":100,"prevent_further_usage":true,"budget_alerting":{"will_alert":true,"alert_recipients":["admin"]}}"#;

#[tokio::test]
async fn budget_crud() {
    let b = setup().await;
    let (s, body) = call(&b, "POST", "/organizations/10/settings/billing/budgets", Some("admin"), Some(CREATE)).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_order(&["message", "budget"]);
    assert_eq!(body["message"], "Budget successfully created.");
    let budget = &body["budget"];
    assert_order(&["id", "budget_type", "budget_product_sku", "budget_scope", "budget_amount", "prevent_further_usage", "budget_entity_name", "budget_alerting"]);
    assert_eq!(budget["budget_scope"], "organization");
    assert_eq!(budget["budget_entity_name"], "acme");
    assert_eq!(budget["budget_amount"], 100);
    assert_eq!(budget["budget_alerting"], json!({"will_alert": true, "alert_recipients": ["admin"]}));
    let id = budget["id"].as_str().unwrap().to_owned();

    let (s, body) = call(&b, "POST", "/organizations/10/settings/billing/budgets", Some("admin"), Some(CREATE)).await;
    assert_eq!((s, body["message"].as_str()), (StatusCode::CONFLICT, Some("A budget with the same scope and entity already exists.")));

    let (s, body) = call(&b, "GET", &format!("/organizations/10/settings/billing/budgets/{id}"), Some("admin"), None).await;
    assert_eq!((s, body["id"].as_str()), (StatusCode::OK, Some(id.as_str())));
    let (s, body) = call(&b, "GET", &format!("/organizations/10/settings/billing/budgets/{id}"), Some("member"), None).await;
    assert_eq!((s, body["message"].as_str()), (StatusCode::FORBIDDEN, Some("Insufficient permissions to view this budget.")));
    let (s, body) = call(&b, "GET", "/organizations/10/settings/billing/budgets/missing", Some("admin"), None).await;
    assert_eq!((s, body["message"].as_str()), (StatusCode::NOT_FOUND, Some("Budget with ID missing not found.")));

    let path = format!("/organizations/10/settings/billing/budgets/{id}");
    let (s, body) = call(&b, "PATCH", &path, Some("admin"), Some(r#"{"budget_scope":"repository","budget_type":"x"}"#)).await;
    assert_eq!(
        (s, body["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("The following fields cannot be updated: budget_scope, budget_type."))
    );
    let (s, body) = call(&b, "PATCH", &path, Some("admin"), Some(r#"{"exclude_cost_center_usage":true}"#)).await;
    assert_eq!(
        (s, body["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("exclude_cost_center_usage can only be used with enterprise-scoped budgets."))
    );
    let (s, body) = call(&b, "PATCH", &path, Some("admin"), Some(r#"{"budget_amount":250,"prevent_further_usage":false}"#)).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["message"], "Budget successfully updated.");
    assert_eq!((body["budget"]["budget_amount"].as_i64(), body["budget"]["prevent_further_usage"].as_bool()), (Some(250), Some(false)));
    assert_eq!(body["budget"]["budget_alerting"]["alert_recipients"], json!(["admin"]));

    let (s, body) = call(&b, "DELETE", &path, Some("admin"), None).await;
    assert_eq!((s, body), (StatusCode::OK, json!({"message": "Budget successfully deleted.", "id": id})));
    let (s, body) = call(&b, "DELETE", &path, Some("admin"), None).await;
    assert_eq!(
        (s, body["message"].as_str().map(str::to_owned)),
        (StatusCode::NOT_FOUND, Some(format!("Budget with ID {id} not found for organization acme.")))
    );
    let (s, body) = call(&b, "DELETE", &format!("/organizations/11/settings/billing/budgets/{id}"), Some("admin"), None).await;
    assert_eq!(
        (s, body["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("Organization is managed by an enterprise. Please use the enterprise API instead."))
    );
    assert_eq!(call(&b, "DELETE", &path, Some("member"), None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn budget_validation() {
    let b = setup().await;
    let post = |body: &'static str| {
        let b = b.clone();
        async move { call(&b, "POST", "/organizations/10/settings/billing/budgets", Some("admin"), Some(body)).await }
    };
    let cases: [(&str, u16, &str); 9] = [
        ("{not json", 400, "Invalid JSON in request body."),
        (r#"{"budget_scope":"enterprise"}"#, 400, "Invalid budget_scope 'enterprise'. Must be one of: repository, organization, multi_user_customer, user."),
        (r#"{"budget_scope":"repository"}"#, 400, "budget_entity_name is required for repository scope budgets."),
        (r#"{"budget_scope":"repository","budget_entity_name":"nope"}"#, 404, "Repository 'nope' not found."),
        (r#"{"budget_scope":"repository","budget_entity_name":"elsewhere/other"}"#, 403, "Repository 'elsewhere/other' does not belong to organization 'acme'."),
        (r#"{"budget_scope":"user","budget_product_sku":"actions"}"#, 400, "Invalid budget_product_sku 'actions'. Must be one of: premium_requests, ai_credits for user budget scope."),
        (r#"{"budget_type":"BundlePricing","budget_product_sku":"x"}"#, 404, "Bundle 'x' not found. Available bundles: premium_requests, ai_credits."),
        (r#"{"budget_type":"ProductPricing","budget_product_sku":"actions","budget_amount":5}"#, 400, "prevent_further_usage must be provided"),
        (r#"{"budget_type":"ProductPricing","budget_product_sku":"actions","budget_amount":"abc","prevent_further_usage":true}"#, 400, "Invalid request parameters. budget_amount must be a valid number"),
    ];
    for (body, status, message) in cases {
        let (s, out) = post(body).await;
        assert_eq!((s.as_u16(), out["message"].as_str()), (status, Some(message)), "{body}");
    }
    let (s, out) = post(r#"{"budget_type":"ProductPricing","budget_product_sku":"actions","budget_amount":5,"prevent_further_usage":true,"budget_alerting":{"will_alert":true,"alert_recipients":["ghost"]}}"#).await;
    assert_eq!((s.as_u16(), out["message"].as_str()), (400, Some("Invalid alert recipients: ghost do not exist.")));

    b.accounts.set_products("cu-acme", &["actions", "packages"], &[]);
    let (s, out) = post(r#"{"budget_type":"ProductPricing","budget_product_sku":"lfs"}"#).await;
    assert_eq!((s.as_u16(), out["message"].as_str()), (404, Some("Product 'lfs' not found. Available products: actions, packages.")));

    // Repository and user budgets.
    let (s, out) = post(r#"{"budget_scope":"repository","budget_entity_name":"acme/widgets","budget_type":"ProductPricing","budget_product_sku":"actions","budget_amount":5,"prevent_further_usage":true}"#).await;
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!((out["budget"]["budget_scope"].as_str(), out["budget"]["budget_entity_name"].as_str()), (Some("repository"), Some("widgets")));
    let (s, out) = post(r#"{"budget_scope":"user","user":"bob","budget_type":"BundlePricing","budget_product_sku":"premium_requests","budget_amount":5,"prevent_further_usage":true}"#).await;
    assert_eq!(s, StatusCode::OK, "{out}");
    assert_eq!((out["budget"]["user"].as_str(), out["budget"]["consumed_amount"].as_f64()), (Some("bob"), Some(0.0)));

    assert_eq!(call(&b, "POST", "/organizations/10/settings/billing/budgets", Some("member"), Some(CREATE)).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&b, "POST", "/organizations/10/settings/billing/budgets", None, Some(CREATE)).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn budget_list_pagination_and_user_filter() {
    let b = setup().await;
    for i in 0..12 {
        let body = format!(
            r#"{{"budget_type":"SkuPricing","budget_product_sku":"sku{i}","budget_amount":{i},"prevent_further_usage":false}}"#
        );
        let (s, out) = call(&b, "POST", "/organizations/10/settings/billing/budgets", Some("admin"), Some(&body)).await;
        assert_eq!(s, StatusCode::OK, "{out}");
    }
    let (s, body) = call(&b, "GET", "/organizations/10/settings/billing/budgets?per_page=50", Some("member"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_order(&["budgets", "has_next_page", "total_count"]);
    assert_eq!((body["budgets"].as_array().unwrap().len(), body["has_next_page"].as_bool(), body["total_count"].as_u64()), (10, Some(true), Some(12)));
    let (_, body) = call(&b, "GET", "/organizations/10/settings/billing/budgets?page=2", Some("member"), None).await;
    assert_eq!((body["budgets"].as_array().unwrap().len(), body["has_next_page"].as_bool()), (2, Some(false)));
    assert_eq!(body["budgets"][0]["budget_product_sku"], "sku10");

    let _ = call(&b, "GET", "/organizations/10/settings/billing/budgets?user=bob", Some("member"), None).await;
    assert_order(&["budgets", "user", "has_next_page", "total_count"]);
    let (s, body) = call(&b, "GET", "/organizations/10/settings/billing/budgets?user=member", Some("member"), None).await;
    assert_eq!((s, body["message"].as_str()), (StatusCode::BAD_REQUEST, Some("User member is not a member of this organization.")));
    let (s, body) = call(&b, "GET", "/organizations/12/settings/billing/budgets", Some("admin"), None).await;
    assert_eq!((s, body["message"].as_str()), (StatusCode::BAD_REQUEST, Some("Unable to get budgets.")));
    assert_eq!(call(&b, "GET", "/organizations/10/settings/billing/budgets", Some("inst"), None).await.0, StatusCode::OK);
    b.budgets.fail_unavailable(true);
    let (s, body) = call(&b, "GET", "/organizations/10/settings/billing/budgets", Some("admin"), None).await;
    assert_eq!((s, body["message"].as_str()), (StatusCode::INTERNAL_SERVER_ERROR, Some("Unable to get budgets.")));
}
