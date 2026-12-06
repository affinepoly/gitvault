//! Included quantities per plan and the billable quantity calculation.
//!
//! Included amounts come from the plan table (`GitVault::Plan`
//! `gitvault_actions` / `package_registry` / `shared_storage` sections,
//! plan.rb:447-531, ported in `gitvault_billing::plan::Included`). The
//! calculation result mirrors `Billing::MeteredUsage::BillableQuantityCalculatorResult`
//! (metered_usage/billable_quantity_calculator_result.rb:7): a quantity and
//! one of `included_usage`, `partial_overage`, `overage`, `over_budget`.
//! The calculator itself lives in the billing platform service in legacy;
//! the rules here follow the YAML header (metered_products.yml:38-43):
//! included usage is shared across SKUs and consumed in priced units scaled
//! by the SKU multiplier.

use gitvault_billing::Plan;

use crate::budget::SpendDecision;
use crate::products::{Product, RatePlan};

/// Included quantity of `product` for `plan`, in priced units: Actions
/// minutes, package bandwidth gigabytes, and shared storage megabyte-hours
/// (`shared_storage_mb` held for `hours_in_period`). A plan without the
/// section includes nothing.
pub fn included_quantity(plan: &Plan, product: Product, hours_in_period: u64) -> f64 {
    let inc = &plan.included;
    match product {
        Product::Actions => inc.actions_private_minutes.unwrap_or(0) as f64,
        Product::Packages => inc.package_bandwidth_gb.unwrap_or(0) as f64,
        Product::SharedStorage => (inc.shared_storage_mb.unwrap_or(0) * hours_in_period) as f64,
    }
}

/// Hours in the calendar month (`year`, `month`).
pub fn hours_in_month(year: i64, month: u32) -> u64 {
    let start = crate::days_from_civil(year, month, 1);
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    ((crate::days_from_civil(ny, nm, 1) - start) * 24) as u64
}

/// `billable_quantity_reason`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BillableReason {
    IncludedUsage,
    PartialOverage,
    Overage,
    OverBudget,
}

impl BillableReason {
    pub fn key(self) -> &'static str {
        match self {
            BillableReason::IncludedUsage => "included_usage",
            BillableReason::PartialOverage => "partial_overage",
            BillableReason::Overage => "overage",
            BillableReason::OverBudget => "over_budget",
        }
    }
}

/// `BillableQuantityCalculatorResult`: the billable (beyond included)
/// part of one usage, in priced units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BillableQuantity {
    pub quantity: f64,
    /// Priced units covered by the included quantity.
    pub included: f64,
    pub reason: BillableReason,
}

/// Included quantity and how much of it has been used this cycle, for one
/// product and account.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuotaState {
    pub included: f64,
    pub consumed: f64,
}

impl QuotaState {
    pub fn new(included: f64) -> Self {
        Self { included, consumed: 0.0 }
    }

    pub fn remaining(&self) -> f64 {
        (self.included - self.consumed).max(0.0)
    }

    /// Consume `priced_quantity` and classify it. `spend` is the budget
    /// decision for the overage part; a denied overage is `over_budget`
    /// (the quantity is still reported so the caller can block or drop it).
    pub fn consume(&mut self, priced_quantity: f64, spend: SpendDecision) -> BillableQuantity {
        let covered = priced_quantity.min(self.remaining());
        self.consumed += priced_quantity;
        let billable = priced_quantity - covered;
        let reason = if billable <= 0.0 {
            BillableReason::IncludedUsage
        } else if !spend.allowed() {
            BillableReason::OverBudget
        } else if covered > 0.0 {
            BillableReason::PartialOverage
        } else {
            BillableReason::Overage
        };
        BillableQuantity { quantity: billable.max(0.0), included: covered, reason }
    }
}

/// Gross, discount (included) and net amounts in dollars for one usage.
/// Quantities are already multiplier-scaled, so the multiplier also scales
/// the price (metered_products.yml:40).
pub fn amounts(rate: &RatePlan, b: &BillableQuantity) -> (f64, f64, f64) {
    let unit = rate.price;
    let gross = (b.quantity + b.included) * unit;
    let discount = b.included * unit;
    (gross, discount, gross - discount)
}
