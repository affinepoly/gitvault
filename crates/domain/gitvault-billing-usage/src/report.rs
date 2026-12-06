//! Usage records and report aggregation.
//!
//! Legacy asks the billing platform for `reportItems`
//! (`Billing::Platform::Api::Client#get_usage_report`, called at
//! app/api/billing.rb:251, 311, 351) and serializes them with
//! `usage_report_hash` / `user_usage_report_hash`
//! (app/api/serializer/billing_dependency.rb:11-58). Here usage is recorded
//! through the [`UsageStore`] port and [`aggregate`] builds the items.

use std::collections::BTreeMap;
use std::future::Future;

use crate::budget::SpendDecision;
use crate::period::TimePeriod;
use crate::products::{rate_plan, Product};
use crate::quota::{amounts, BillableQuantity, QuotaState};
use crate::UsageError;

/// One metered usage, priced. `usage_entity_id` is the billing customer
/// (or cost center) the usage is charged to.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageRecord {
    pub usage_entity_id: String,
    /// Seconds since the epoch.
    pub usage_at: i64,
    pub product: String,
    pub sku: String,
    /// In priced units (`unitTypeString`).
    pub quantity: f64,
    pub unit_type: String,
    pub price_per_unit: f64,
    pub gross_amount: f64,
    pub discount_amount: f64,
    pub net_amount: f64,
    pub org_id: Option<u64>,
    pub repo_id: Option<u64>,
}

/// A usage event before pricing, in the SKU's logical unit (Actions
/// minutes, package bytes transferred, storage byte-hours).
#[derive(Clone, Debug, PartialEq)]
pub struct UsageEvent {
    pub usage_entity_id: String,
    pub usage_at: i64,
    pub product: Product,
    pub sku: String,
    pub logical_quantity: f64,
    pub org_id: Option<u64>,
    pub repo_id: Option<u64>,
}

/// Price an event against the remaining included quantity and the budget
/// decision. Returns the record and the billable classification.
pub fn meter(
    event: &UsageEvent,
    quota: &mut QuotaState,
    spend: SpendDecision,
) -> Result<(UsageRecord, BillableQuantity), UsageError> {
    let date = {
        let (y, m, d) = crate::civil_from_days(event.usage_at.div_euclid(86_400));
        format!("{y:04}-{m:02}-{d:02}")
    };
    let rate = rate_plan(event.product, &event.sku, Some(&date))?;
    let priced = rate.priced_quantity(event.logical_quantity);
    let billable = quota.consume(priced, spend);
    let (gross, discount, net) = amounts(rate, &billable);
    Ok((
        UsageRecord {
            usage_entity_id: event.usage_entity_id.clone(),
            usage_at: event.usage_at,
            product: event.product.key().to_owned(),
            sku: rate.sku.to_owned(),
            quantity: priced,
            unit_type: rate.priced_unit.to_owned(),
            price_per_unit: rate.price,
            gross_amount: gross,
            discount_amount: discount,
            net_amount: net,
            org_id: event.org_id,
            repo_id: event.repo_id,
        },
        billable,
    ))
}

/// What to report: `usage_entity_id`, the period, and for an organization
/// whose billing is delegated to its enterprise, the `org_id` filter
/// (billing.rb:343-350).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageQuery {
    pub usage_entity_id: String,
    pub period: TimePeriod,
    pub org_id: Option<u64>,
}

/// The usage store (legacy billing platform usage API).
pub trait UsageStore: Send + Sync {
    fn record<'a>(&'a self, record: UsageRecord) -> impl Future<Output = Result<(), UsageError>> + Send + 'a;

    /// Records for the entity inside the period (and org, when set).
    fn query<'a>(&'a self, q: &'a UsageQuery) -> impl Future<Output = Result<Vec<UsageRecord>, UsageError>> + Send + 'a;
}

/// One `reportItems` entry: usage summed per day, product, SKU,
/// organization and repository.
#[derive(Clone, Debug, PartialEq)]
pub struct ReportItem {
    /// Start of the UTC day, seconds since the epoch (`usageDate`).
    pub usage_date: i64,
    pub product: String,
    pub sku: String,
    pub quantity: f64,
    pub unit_type: String,
    pub price_per_unit: f64,
    pub gross_amount: f64,
    pub discount_amount: f64,
    pub net_amount: f64,
    pub org_id: Option<u64>,
    pub repo_id: Option<u64>,
}

type GroupKey = (i64, String, String, Option<u64>, Option<u64>);

/// Group records into report items, ordered by day, product, SKU,
/// organization and repository. Records outside the query are skipped.
pub fn aggregate(records: &[UsageRecord], q: &UsageQuery) -> Vec<ReportItem> {
    let (start, end) = q.period.range();
    let mut groups: BTreeMap<GroupKey, ReportItem> = BTreeMap::new();
    for r in records {
        if r.usage_entity_id != q.usage_entity_id || r.usage_at < start || r.usage_at >= end {
            continue;
        }
        if q.org_id.is_some() && r.org_id != q.org_id {
            continue;
        }
        let day = r.usage_at.div_euclid(86_400) * 86_400;
        let key = (day, r.product.clone(), r.sku.clone(), r.org_id, r.repo_id);
        let item = groups.entry(key).or_insert_with(|| ReportItem {
            usage_date: day,
            product: r.product.clone(),
            sku: r.sku.clone(),
            quantity: 0.0,
            unit_type: r.unit_type.clone(),
            price_per_unit: r.price_per_unit,
            gross_amount: 0.0,
            discount_amount: 0.0,
            net_amount: 0.0,
            org_id: r.org_id,
            repo_id: r.repo_id,
        });
        item.quantity += r.quantity;
        item.gross_amount += r.gross_amount;
        item.discount_amount += r.discount_amount;
        item.net_amount += r.net_amount;
    }
    groups.into_values().collect()
}

/// Net amount in cents for the given products (`Billing::UsageChecker`,
/// usage_checker.rb:44-51).
pub fn net_usage_cents(records: &[UsageRecord], products: &[&str]) -> i64 {
    let net: f64 = records.iter().filter(|r| products.contains(&r.product.as_str())).map(|r| r.net_amount).sum();
    (net * 100.0).round() as i64
}

/// The per-product summaries that the retired billing endpoints served
/// (billing.rb:131-150, 188-190, 228-230). Legacy now answers those
/// endpoints with 410, so these are kept for internal callers.
pub mod summary {
    use super::UsageRecord;
    use crate::products::ACTIONS_BREAKDOWN_KEYS;

    /// `serialize_actions_usage`.
    #[derive(Clone, Debug, PartialEq)]
    pub struct ActionsUsage {
        pub total_minutes_used: f64,
        pub total_paid_minutes_used: f64,
        pub included_minutes: f64,
        /// `(label, minutes)` in legacy key order, then `total`.
        pub minutes_used_breakdown: Vec<(&'static str, f64)>,
    }

    fn breakdown_label(sku: &str) -> Option<&'static str> {
        match sku {
            "linux" | "ubuntu" => Some("UBUNTU"),
            "macos" => Some("MACOS"),
            "windows" => Some("WINDOWS"),
            other => ACTIONS_BREAKDOWN_KEYS.iter().copied().find(|k| *k == other),
        }
    }

    /// Minutes are reported in raw (unmultiplied) runner minutes.
    pub fn actions(records: &[UsageRecord], included_minutes: f64) -> ActionsUsage {
        let mut breakdown: Vec<(&'static str, f64)> = ACTIONS_BREAKDOWN_KEYS.iter().map(|k| (*k, 0.0)).collect();
        let mut total = 0.0;
        let mut paid = 0.0;
        for r in records.iter().filter(|r| r.product == "actions") {
            let multiplier = match r.sku.as_str() {
                "windows" => 2.0,
                "macos" => 10.0,
                _ => 1.0,
            };
            let minutes = r.quantity / multiplier;
            total += minutes;
            if r.price_per_unit > 0.0 {
                paid += r.net_amount / r.price_per_unit / multiplier;
            }
            if let Some(label) = breakdown_label(&r.sku) {
                if let Some(slot) = breakdown.iter_mut().find(|(k, _)| *k == label) {
                    slot.1 += minutes;
                }
            }
        }
        breakdown.push(("total", total));
        ActionsUsage { total_minutes_used: total, total_paid_minutes_used: paid, included_minutes, minutes_used_breakdown: breakdown }
    }

    /// `serialize_packages_usage`.
    #[derive(Clone, Debug, PartialEq)]
    pub struct PackagesUsage {
        pub total_gigabytes_bandwidth_used: f64,
        pub total_paid_gigabytes_bandwidth_used: f64,
        pub included_gigabytes_bandwidth: f64,
    }

    pub fn packages(records: &[UsageRecord], included_gb: f64) -> PackagesUsage {
        let mut used = 0.0;
        let mut paid = 0.0;
        for r in records.iter().filter(|r| r.product == "packages") {
            used += r.quantity;
            if r.price_per_unit > 0.0 {
                paid += r.net_amount / r.price_per_unit;
            }
        }
        PackagesUsage { total_gigabytes_bandwidth_used: used, total_paid_gigabytes_bandwidth_used: paid, included_gigabytes_bandwidth: included_gb }
    }

    /// `serialize_shared_storage_usage`: estimates for the month from the
    /// usage so far, in GB-months.
    #[derive(Clone, Debug, PartialEq)]
    pub struct SharedStorageUsage {
        pub days_left_in_billing_cycle: u64,
        pub estimated_paid_storage_for_month: f64,
        pub estimated_storage_for_month: f64,
    }

    pub fn shared_storage(
        records: &[UsageRecord],
        included_mb_hours: f64,
        hours_elapsed: u64,
        hours_in_month: u64,
    ) -> SharedStorageUsage {
        let used_mb_hours: f64 = records.iter().filter(|r| r.product == "shared_storage").map(|r| r.quantity).sum();
        let projected = if hours_elapsed == 0 { 0.0 } else { used_mb_hours / hours_elapsed as f64 * hours_in_month as f64 };
        let to_gb_month = |mb_hours: f64| mb_hours / 1024.0 / hours_in_month.max(1) as f64;
        SharedStorageUsage {
            days_left_in_billing_cycle: hours_in_month.saturating_sub(hours_elapsed) / 24,
            estimated_paid_storage_for_month: to_gb_month((projected - included_mb_hours).max(0.0)),
            estimated_storage_for_month: to_gb_month(projected),
        }
    }
}
