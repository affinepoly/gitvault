use gitvault_billing::plan::{BUSINESS_PLUS, FREE};

use crate::budget::*;
use crate::period::{BillingPeriod, PeriodParams, TimePeriod, HOURLY_DEPRECATED};
use crate::products::{rate_plan, Product};
use crate::quota::{amounts, hours_in_month, included_quantity, BillableReason, QuotaState};
use crate::report::{aggregate, meter, net_usage_cents, summary, UsageEvent, UsageQuery, UsageStore};
use crate::{days_from_civil, MemBudgets, MemUsage, UsageError};

fn ts(y: i64, m: u32, d: u32) -> i64 {
    days_from_civil(y, m, d) * 86_400
}

#[test]
fn rate_plans_follow_metered_products_yml() {
    let mac = rate_plan(Product::Actions, "macos", None).unwrap();
    assert_eq!(mac.multiplier, 10.0);
    assert_eq!(rate_plan(Product::Actions, "UBUNTU", None).unwrap().sku, "linux");
    assert_eq!(
        rate_plan(Product::Actions, "solaris", None).unwrap_err().to_string(),
        "Unknown SKU solaris for the metered product actions"
    );
    assert_eq!(Product::find("lfs").unwrap_err().to_string(), "Unknown metered product lfs");
    let pkg = rate_plan(Product::Packages, "default", None).unwrap();
    assert_eq!(pkg.priced_quantity(2.0 * 1_073_741_824.0), 2.0);
}

#[test]
fn included_quantity_comes_from_the_plan() {
    assert_eq!(included_quantity(&BUSINESS_PLUS, Product::Actions, 0), 50_000.0);
    assert_eq!(included_quantity(&FREE, Product::Actions, 0), 0.0);
    assert_eq!(hours_in_month(2024, 2), 29 * 24);
    assert_eq!(included_quantity(&BUSINESS_PLUS, Product::SharedStorage, 720), 51_200.0 * 720.0);
}

#[test]
fn billable_quantity_reasons() {
    let mut q = QuotaState::new(100.0);
    let a = q.consume(60.0, SpendDecision::Allow);
    assert_eq!((a.quantity, a.reason), (0.0, BillableReason::IncludedUsage));
    let b = q.consume(60.0, SpendDecision::Allow);
    assert_eq!((b.quantity, b.included, b.reason), (20.0, 40.0, BillableReason::PartialOverage));
    let c = q.consume(10.0, SpendDecision::Allow);
    assert_eq!(c.reason, BillableReason::Overage);
    let d = q.consume(10.0, SpendDecision::Deny { budget: "x".into() });
    assert_eq!(d.reason.key(), "over_budget");
}

#[test]
fn macos_minutes_count_ten_times() {
    let mut q = QuotaState::new(100.0);
    let ev = UsageEvent {
        usage_entity_id: "c1".into(),
        usage_at: ts(2024, 3, 5) + 3600,
        product: Product::Actions,
        sku: "macos".into(),
        logical_quantity: 15.0,
        org_id: Some(7),
        repo_id: Some(9),
    };
    let (rec, b) = meter(&ev, &mut q, SpendDecision::Allow).unwrap();
    assert_eq!(rec.quantity, 150.0);
    assert_eq!(b.included, 100.0);
    let rate = rate_plan(Product::Actions, "macos", None).unwrap();
    let (gross, discount, net) = amounts(rate, &b);
    assert!((gross - 1.2).abs() < 1e-9 && (discount - 0.8).abs() < 1e-9 && (net - 0.4).abs() < 1e-9);
    assert!((rec.net_amount - 0.4).abs() < 1e-9);
}

#[test]
fn period_params() {
    let p = |y: Option<&str>, m: Option<&str>, d: Option<&str>| PeriodParams {
        year: y.map(Into::into),
        month: m.map(Into::into),
        day: d.map(Into::into),
        hour: None,
    };
    let t = TimePeriod::from_params(&p(None, None, None), 2025).unwrap();
    assert_eq!((t.year, t.month, t.day, t.period), (2025, 1, 1, BillingPeriod::Yearly));
    assert_eq!(TimePeriod::from_params(&p(Some("2024"), Some("2"), None), 2025).unwrap().period, BillingPeriod::Monthly);
    let d = TimePeriod::from_params(&p(None, Some("2"), Some("29")), 2024).unwrap();
    assert_eq!(d.range(), (ts(2024, 2, 29), ts(2024, 3, 1)));
    let bad = TimePeriod::from_params(&p(Some("2023"), Some("2"), Some("30")), 2024).unwrap();
    assert_eq!(bad.range(), (0, 0));
    let hourly = PeriodParams { hour: Some("3".into()), ..Default::default() };
    assert_eq!(TimePeriod::from_params(&hourly, 2024), Err(HOURLY_DEPRECATED));
}

#[tokio::test]
async fn report_aggregates_per_day_product_and_repo() {
    let store = MemUsage::new();
    let mut q = QuotaState::new(0.0);
    for (day, mins, repo) in [(5, 10.0, 1), (5, 5.0, 1), (5, 1.0, 2), (6, 2.0, 1)] {
        let ev = UsageEvent {
            usage_entity_id: "c1".into(),
            usage_at: ts(2024, 3, day) + 60,
            product: Product::Actions,
            sku: "linux".into(),
            logical_quantity: mins,
            org_id: Some(7),
            repo_id: Some(repo),
        };
        store.record(meter(&ev, &mut q, SpendDecision::Allow).unwrap().0).await.unwrap();
    }
    let query = UsageQuery {
        usage_entity_id: "c1".into(),
        period: TimePeriod { year: 2024, month: 3, day: 1, period: BillingPeriod::Monthly },
        org_id: None,
    };
    let recs = store.query(&query).await.unwrap();
    let items = aggregate(&recs, &query);
    assert_eq!(items.len(), 3);
    assert_eq!((items[0].usage_date, items[0].quantity, items[0].repo_id), (ts(2024, 3, 5), 15.0, Some(1)));
    assert_eq!(net_usage_cents(&recs, &["actions"]), 14);
    let s = summary::actions(&recs, 0.0);
    assert_eq!(s.total_minutes_used, 18.0);
    assert_eq!(s.minutes_used_breakdown.last().unwrap(), &("total", 18.0));
    store.fail_unavailable(true);
    assert_eq!(store.query(&query).await.unwrap_err(), UsageError::Unavailable);
}

fn req() -> BudgetRequest {
    BudgetRequest {
        keys: vec!["budget_scope".into(), "budget_type".into(), "budget_product_sku".into(), "budget_amount".into()],
        budget_scope: Some("organization".into()),
        budget_type: Some("ProductPricing".into()),
        budget_product_sku: Some("actions".into()),
        budget_amount: Some(AmountInput::Number(100.0)),
        prevent_further_usage: Some(true),
        ..Default::default()
    }
}

#[test]
fn org_request_validation_messages() {
    let mut r = req();
    r.budget_scope = Some("enterprise".into());
    assert_eq!(
        validate_org_request(&r, 1, "acme", None).unwrap_err().message(),
        "Invalid budget_scope 'enterprise'. Must be one of: repository, organization, multi_user_customer, user."
    );
    r.budget_scope = Some("repository".into());
    assert_eq!(validate_org_request(&r, 1, "acme", None).unwrap_err(), BudgetError::RepoEntityNameRequired);
    r.budget_entity_name = Some("a/b/c".into());
    assert_eq!(validate_org_request(&r, 1, "acme", None).unwrap_err(), BudgetError::InvalidRepoEntityName);
    r.budget_entity_name = Some("widgets".into());
    let e = validate_org_request(&r, 1, "acme", None).unwrap_err();
    assert_eq!((e.status(), e.message()), (404, "Repository 'widgets' not found.".to_owned()));
    let other = RepoRef { id: 5, name: "widgets".into(), owner_id: 2, owner_is_org: true };
    assert_eq!(validate_org_request(&r, 1, "acme", Some(&other)).unwrap_err().status(), 403);
    let mut r = req();
    r.keys.push("exclude_cost_center_usage".into());
    assert_eq!(validate_org_request(&r, 1, "acme", None).unwrap_err(), BudgetError::ExcludeCostCenterOrgRequest);

    let mut r = req();
    r.budget_scope = Some("user".into());
    assert_eq!(
        validate_user_level_sku(&r).unwrap_err().message(),
        "Invalid budget_product_sku 'actions'. Must be one of: premium_requests, ai_credits for user budget scope."
    );
    r.budget_type = Some("Fancy".into());
    assert_eq!(
        validate_budget_type(&r).unwrap_err().message(),
        "Invalid budget_type 'Fancy'. Must be one of: ProductPricing, SkuPricing, BundlePricing."
    );
    let r = req();
    assert_eq!(
        validate_product_sku(&r, &["packages".into(), "git_lfs".into()], &[]).unwrap_err().message(),
        "Product 'actions' not found. Available products: git_lfs, packages."
    );
    assert!(validate_product_sku(&r, &[], &[]).is_ok());
    assert_eq!(
        validate_restricted_fields(&r).unwrap_err().message(),
        "The following fields cannot be updated: budget_scope, budget_product_sku, budget_type."
    );
}

#[test]
fn prepare_upsert_rules() {
    let b = prepare_org_upsert(&req(), "42", "acme", None, None, &Resolved::default()).unwrap();
    assert_eq!((b.target_type, b.target_id.as_str(), b.target_amount), (TargetType::CustomerResource, "42", 100.0));
    assert_eq!(b.target_type.scope_for(true), "organization");

    let mut r = req();
    r.prevent_further_usage = None;
    assert_eq!(
        prepare_org_upsert(&r, "42", "acme", None, None, &Resolved::default()).unwrap_err().message(),
        "prevent_further_usage must be provided"
    );
    let mut r = req();
    r.will_alert = Some(true);
    assert_eq!(
        prepare_org_upsert(&r, "42", "acme", None, None, &Resolved::default()).unwrap_err().message(),
        "Alert recipients are required when budget alerting is enabled"
    );
    r.alert_recipients = Some(vec!["ghost".into()]);
    let res = Resolved { missing_recipients: vec!["ghost".into()], ..Default::default() };
    assert_eq!(
        prepare_org_upsert(&r, "42", "acme", None, None, &res).unwrap_err().message(),
        "Invalid alert recipients: ghost do not exist."
    );
    let mut r = req();
    r.budget_amount = Some(AmountInput::Number(1.5));
    assert_eq!(
        prepare_org_upsert(&r, "42", "acme", None, None, &Resolved::default()).unwrap_err().message(),
        "Invalid request parameters. budget_amount must be a whole number"
    );
    let mut r = req();
    r.budget_scope = Some("user".into());
    r.budget_product_sku = Some("premium_requests".into());
    r.budget_type = Some("BundlePricing".into());
    assert_eq!(
        prepare_org_upsert(&r, "42", "acme", None, None, &Resolved::default()).unwrap_err().message(),
        "Invalid request parameters. Missing required fields: user"
    );
    r.user = Some("bob".into());
    let res = Resolved { user_id: Some(Some(9)), ..Default::default() };
    let b = prepare_org_upsert(&r, "42", "acme", None, None, &res).unwrap();
    assert_eq!((b.target_type, b.target_id.as_str()), (TargetType::User, "9"));
    let mut r = req();
    r.budget_type = None;
    assert_eq!(
        prepare_org_upsert(&r, "42", "acme", None, None, &Resolved::default()).unwrap_err().message(),
        "Invalid request parameters. Missing required fields: budget_type"
    );
}

#[tokio::test]
async fn store_duplicates_and_paging() {
    let store = MemBudgets::new();
    let b = prepare_org_upsert(&req(), "42", "acme", None, None, &Resolved::default()).unwrap();
    let saved = store.upsert(b.clone()).await.unwrap();
    assert!(!saved.uuid.is_empty());
    assert_eq!(check_duplicate(&store, &b.key()).await, Err(BudgetError::Duplicate));
    store.fail_unavailable(true);
    assert_eq!(check_duplicate(&store, &b.key()).await.unwrap_err().status(), 503);
    store.fail_unavailable(false);
    let page = store.list("42", &BudgetFilter { page: 1, per_page: 10, ..Default::default() }).await.unwrap();
    assert_eq!((page.total_count, page.has_next_page), (1, false));
    assert!(store.delete("42", &saved.uuid).await.unwrap());
    assert!(!store.delete("42", &saved.uuid).await.unwrap());
}

#[test]
fn enforcement_decisions() {
    let mut b = prepare_org_upsert(&req(), "42", "acme", None, None, &Resolved::default()).unwrap();
    b.uuid = "u1".into();
    b.current_amount = 70.0;
    let charge = ChargeScope { customer_id: "42".into(), product: "actions".into(), sku: "linux".into(), ..Default::default() };
    assert_eq!(evaluate(std::slice::from_ref(&b), &charge, 31.0, "2024-01-01"), SpendDecision::Deny { budget: "u1".into() });
    assert_eq!(evaluate(std::slice::from_ref(&b), &charge, 30.0, "2024-01-01"), SpendDecision::Allow);
    b.alert_enabled = true;
    b.limit_type = LimitType::AlertingOnly;
    assert_eq!(
        evaluate(std::slice::from_ref(&b), &charge, 25.0, "2024-01-01"),
        SpendDecision::AllowWithAlerts(vec![("u1".into(), AlertLevel::Warn)])
    );
    let packages = ChargeScope { product: "packages".into(), ..charge.clone() };
    assert_eq!(evaluate(std::slice::from_ref(&b), &packages, 500.0, "2024-01-01"), SpendDecision::Allow);
    b.limit_type = LimitType::PreventFurtherUsage;
    b.expires_at = Some("2023-12-31".into());
    assert_eq!(evaluate(std::slice::from_ref(&b), &charge, 500.0, "2024-01-01"), SpendDecision::Allow);
    assert_eq!(default_spending_limit_cents(TrustTier::Neutral), Some(100_000));
    assert_eq!(default_spending_limit_cents(TrustTier::Trusted), None);
}
