//! Usage-based billing, ported from legacy `packages/billing` and the
//! budget/usage helpers in `app/api/billing.rb`.
//!
//! - [`products`]: metered products, SKUs and rate plans
//!   (`config/metered_products.yml`, `Billing::MeteredProduct`).
//! - [`quota`]: included quantities per plan and the billable quantity
//!   calculation (`Billing::MeteredUsage::BillableQuantityCalculatorResult`).
//! - [`period`]: usage report time periods (`parse_time_period_params`,
//!   `get_billing_period_from_params`).
//! - [`report`]: usage records, the [`report::UsageStore`] port and report
//!   aggregation; [`report::summary`] has the legacy per-product summaries.
//! - [`budget`]: budgets, their validation (exact legacy messages), the
//!   [`budget::BudgetStore`] port and the spending enforcement decision.
//! - [`ports`]: payment processing and invoicing, modelled as ports only.
//!
//! In-memory adapters live in [`memory`].

pub mod budget;
pub mod memory;
pub mod period;
pub mod ports;
pub mod products;
pub mod quota;
pub mod report;

pub use budget::{Budget, BudgetError, BudgetStore, LimitType, PricingType, TargetType};
pub use memory::{MemBudgets, MemUsage};
pub use period::{BillingPeriod, TimePeriod};
pub use products::{Product, RatePlan};
pub use quota::{BillableQuantity, BillableReason, QuotaState};
pub use report::{ReportItem, UsageQuery, UsageRecord, UsageStore};

/// Port and lookup failures. Closed set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsageError {
    /// The backing store (legacy billing platform) could not be reached.
    Unavailable,
    /// `Unknown metered product <name>` (metered_product.rb:36).
    UnknownProduct(String),
    /// `Unknown SKU <sku> for the metered product <product>` (metered_product.rb:43).
    UnknownSku { product: String, sku: String },
}

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UsageError::Unavailable => f.write_str("billing usage store unavailable"),
            UsageError::UnknownProduct(p) => write!(f, "Unknown metered product {p}"),
            UsageError::UnknownSku { product, sku } => write!(f, "Unknown SKU {sku} for the metered product {product}"),
        }
    }
}

impl std::error::Error for UsageError {}

/// Days since the epoch to (year, month, day), proleptic Gregorian.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// (year, month, day) to days since the epoch.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests;
