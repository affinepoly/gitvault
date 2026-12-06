//! Metered products and rate plans (`config/metered_products.yml:122-182`,
//! `packages/billing/app/models/billing/metered_product.rb`).

use crate::UsageError;

/// The metered products with rate plans in `metered_products.yml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Product {
    Actions,
    Packages,
    SharedStorage,
}

impl Product {
    pub const ALL: [Product; 3] = [Product::Actions, Product::Packages, Product::SharedStorage];

    /// Product name as in the YAML and `Billing::Notifications`
    /// (notifications.rb:21-24).
    pub fn key(self) -> &'static str {
        match self {
            Product::Actions => "actions",
            Product::Packages => "packages",
            Product::SharedStorage => "shared_storage",
        }
    }

    /// `MeteredProduct.find` (metered_product.rb:33-38).
    pub fn find(name: &str) -> Result<Self, UsageError> {
        Self::ALL
            .into_iter()
            .find(|p| p.key() == name)
            .ok_or_else(|| UsageError::UnknownProduct(name.to_owned()))
    }
}

/// One rate plan of one SKU.
#[derive(Clone, Debug, PartialEq)]
pub struct RatePlan {
    pub product: Product,
    pub sku: &'static str,
    /// Logical unit of measure: the unit usage is recorded in.
    pub logical_unit: &'static str,
    /// `effective_on`, `YYYY-MM-DD`.
    pub effective_on: &'static str,
    /// GitVault plans the rate plan applies to (`gitvault_plans`).
    pub gitvault_plans: &'static [&'static str],
    /// Overage price per priced unit, in dollars.
    pub price: f64,
    /// Priced unit of measure (`overages.unit_of_measure.name`).
    pub priced_unit: &'static str,
    /// Logical units per priced unit (`scale`, default 1).
    pub scale: f64,
    /// Scales usage and price against the shared included quantity
    /// (YAML header lines 38-43).
    pub multiplier: f64,
}

const RATE_PLAN_PLANS: &[&str] = &["free", "free_with_addons", "pro", "business", "business_plus"];

/// Every rate plan in `metered_products.yml`.
pub static RATE_PLANS: [RatePlan; 5] = [
    RatePlan { product: Product::Actions, sku: "linux", logical_unit: "Minutes", effective_on: "2019-09-03",
        gitvault_plans: RATE_PLAN_PLANS, price: 0.008, priced_unit: "Minutes", scale: 1.0, multiplier: 1.0 },
    RatePlan { product: Product::Actions, sku: "windows", logical_unit: "Minutes", effective_on: "2019-09-03",
        gitvault_plans: RATE_PLAN_PLANS, price: 0.008, priced_unit: "Minutes", scale: 1.0, multiplier: 2.0 },
    RatePlan { product: Product::Actions, sku: "macos", logical_unit: "Minutes", effective_on: "2019-09-03",
        gitvault_plans: RATE_PLAN_PLANS, price: 0.008, priced_unit: "Minutes", scale: 1.0, multiplier: 10.0 },
    RatePlan { product: Product::Packages, sku: "default", logical_unit: "Bytes", effective_on: "2019-09-05",
        gitvault_plans: RATE_PLAN_PLANS, price: 0.5, priced_unit: "Gigabytes", scale: 1_073_741_824.0, multiplier: 1.0 },
    RatePlan { product: Product::SharedStorage, sku: "default", logical_unit: "Byte Hours", effective_on: "2019-09-23",
        gitvault_plans: RATE_PLAN_PLANS, price: 0.000_000_328, priced_unit: "Megabytes", scale: 1_048_576.0,
        multiplier: 1.0 },
];

/// `MeteredProduct.effective_rate_plan_for` (metered_product.rb:40-47):
/// `ubuntu` is an alias of `linux`; the newest plan effective on `as_of`
/// (`YYYY-MM-DD`), else the newest plan.
pub fn rate_plan(product: Product, sku: &str, as_of: Option<&str>) -> Result<&'static RatePlan, UsageError> {
    let sku = if sku.eq_ignore_ascii_case("ubuntu") { "linux" } else { sku };
    let mut candidates: Vec<&RatePlan> = RATE_PLANS.iter().filter(|r| r.product == product && r.sku == sku).collect();
    if candidates.is_empty() {
        return Err(UsageError::UnknownSku { product: product.key().to_owned(), sku: sku.to_owned() });
    }
    candidates.sort_by_key(|r| r.effective_on);
    let effective = as_of.and_then(|d| candidates.iter().rev().find(|r| r.effective_on <= d).copied());
    Ok(effective.unwrap_or_else(|| candidates[candidates.len() - 1]))
}

impl RatePlan {
    /// Usage in logical units converted to priced units and scaled by the
    /// multiplier: what counts against the included quantity.
    pub fn priced_quantity(&self, logical_quantity: f64) -> f64 {
        logical_quantity / self.scale * self.multiplier
    }
}

/// Runner OS labels in the Actions usage breakdown (billing.rb:135-149).
pub const ACTIONS_BREAKDOWN_KEYS: [&str; 14] = [
    "UBUNTU", "MACOS", "WINDOWS", "ubuntu_4_core", "ubuntu_8_core", "ubuntu_16_core", "ubuntu_32_core",
    "ubuntu_64_core", "windows_4_core", "windows_8_core", "windows_16_core", "windows_32_core", "windows_64_core",
    "macos_12_core",
];
