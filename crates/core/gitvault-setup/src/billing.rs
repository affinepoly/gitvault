//! Billing product ids, ported from `Seeds::Runner::BillingProductUUIDs`
//! (script/seeds/runners/billing_product_uuids.rb), which db/seeds.rb:10-13
//! runs for every product type in development.
//!
//! Only the identifying columns are ported (product type, key, billing
//! cycle, name, Zuora product and rate plan ids); the charge tables are not.
//! The Zuora ids are random placeholders (rotated), not the legacy values;
//! a deployment replaces them with the ids of its own billing tenant.
//! Copilot and Codespaces products are out of scope. Uniqueness follows
//! `Billing::ProductUUID` (packages/billing/app/models/billing/product_uuid.rb:46):
//! the rate plan id, case-insensitive. Legacy rescues "has already been
//! taken" (billing_product_uuids.rb:59-61), so a second row with the same rate
//! plan id (advanced security, month and year) is skipped, here as well.

use std::future::Future;

use gitvault_core::StorageError;

use crate::outcome::{Outcome, SetupError, StepReport};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProductUuidDef {
    pub product_type: &'static str,
    pub product_key: &'static str,
    pub billing_cycle: &'static str,
    pub name: Option<&'static str>,
    pub zuora_product_id: &'static str,
    pub zuora_product_rate_plan_id: &'static str,
}

pub trait ProductUuidStore: Send + Sync {
    /// Case-insensitive lookup by `zuora_product_rate_plan_id`.
    fn exists<'a>(&'a self, rate_plan_id: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
    fn insert<'a>(&'a self, def: &'a ProductUuidDef) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

const fn p(
    product_type: &'static str,
    product_key: &'static str,
    billing_cycle: &'static str,
    name: &'static str,
    zuora_product_id: &'static str,
    zuora_product_rate_plan_id: &'static str,
) -> ProductUuidDef {
    ProductUuidDef {
        product_type,
        product_key,
        billing_cycle,
        name: Some(name),
        zuora_product_id,
        zuora_product_rate_plan_id,
    }
}

const fn unnamed(
    product_type: &'static str,
    product_key: &'static str,
    zuora_product_id: &'static str,
    zuora_product_rate_plan_id: &'static str,
) -> ProductUuidDef {
    ProductUuidDef { product_type, product_key, billing_cycle: "month", name: None, zuora_product_id, zuora_product_rate_plan_id }
}

include!("billing_plans.rs");

/// Non-plan products, in runner order (billing_product_uuids.rb:296-560).
pub const OTHER_PRODUCTS: &[ProductUuidDef] = &[
    // :297
    p("gitvault.ghec", "GitVault Enterprise Cloud Usage", "month", "GitVault Enterprise Cloud Usage", "6f47163545a79fe04b845056b435c467", "6d5abdee16684b4c1be5774a34a17dd7"),
    // :313
    p("gitvault.actions", "Public Repos Usage", "month", "GitVault Actions - Public Repos Usage", "f71b05352e4cf4b2c91b78d34d5535a4", "d50888e926ff3af4faefaa887fd3c640"),
    // :323
    p("gitvault.actions", "Private Repos Usage", "month", "GitVault Actions - Private Repos Usage", "f71b05352e4cf4b2c91b78d34d5535a4", "766b0262ef4468eeb98501ffe8aaa3de"),
    // :334
    p("gitvault.actions", "GitVault Actions - Runners", "month", "GitVault Actions - Runners", "f71b05352e4cf4b2c91b78d34d5535a4", "e92eb7e05fa523bf24f9582dcf223786"),
    // :351
    p("gitvault.actions", "GitVault Actions - ARM Usage", "month", "GitVault Actions - ARM Usage", "f71b05352e4cf4b2c91b78d34d5535a4", "9057e5531b55052e4e9061790f1edfb2"),
    // :375
    p("gitvault.actions", "GitVault Actions - GPU Usage", "month", "GitVault Actions - GPU Usage", "f71b05352e4cf4b2c91b78d34d5535a4", "b7401d38ceee206a22ebbf70cda27b7f"),
    // :389
    p("gitvault.actions", "GitVault Actions - Advanced Usage", "month", "GitVault Actions - Advanced Usage", "f71b05352e4cf4b2c91b78d34d5535a4", "04d575c61f251789ed25324c55c1d9d3"),
    // :403
    p("gitvault.actions", "GitVault Actions - macOS 12-Core Usage", "month", "GitVault Actions - macOS 12-Core Usage", "f71b05352e4cf4b2c91b78d34d5535a4", "3fdd263d6b4e183ccd43f11b6acf54bb"),
    // :417
    p("gitvault.actions", "GitVault Actions Usage", "month", "GitVault Actions Usage", "f02dfdb0000c8dd51cbbb6609608bb1a", "2420931aa71596209790883f86305853"),
    // :440; product type/key from Billing::PackageRegistry::ZuoraProduct (zuora_product.rb:27-33)
    unnamed("gitvault.package_registry", "data transfer", "b993ea89d5b45d681dd31f1e3846b11f", "f69e117dbcb40f2b578518767a98cb56"),
    // :453; Billing::SharedStorage::ZuoraProduct (zuora_product.rb:35-41)
    unnamed("gitvault.shared_storage", "v0", "0c2536b8bb1364f27da8e7a84ce82476", "145e8bda4a0b57ebd5399bb079b39e2d"),
    // :485
    p("gitvault.advanced_security", "v0", "month", "GitVault Advanced Security", "b7c63ff817c97d16296a574e78eabb33", "b145735a817588c2222cccfd0f3df567"),
    // :503 (same rate plan id as the month row: skipped, as legacy)
    p("gitvault.advanced_security", "v0", "year", "GitVault Advanced Security", "b7c63ff817c97d16296a574e78eabb33", "b145735a817588c2222cccfd0f3df567"),
    // :524
    p("gitvault.git_lfs", "GitVault LFS Usage", "month", "GitVault LFS Usage", "f02dfdb0000c8dd51cbbb6609608bb1a", "e24ca1790c4c36d7b53fc0125cedce79"),
    // :547
    p("gitvault.sandbox", "usage", "month", "GitVault Sandbox Usage", "108cf56920af49b4408eb087003624ca", "51c5f29a68f67445d22eef7caab3894e"),
];

pub async fn ensure_products<B: ProductUuidStore>(store: &B) -> Result<StepReport, SetupError> {
    let mut created = 0;
    let all: Vec<&ProductUuidDef> = PAID_PLAN_PRODUCTS.iter().chain(OTHER_PRODUCTS).collect();
    for def in &all {
        if !store.exists(def.zuora_product_rate_plan_id).await? {
            store.insert(def).await?;
            created += 1;
        }
    }
    let outcome = if created == 0 { Outcome::Unchanged } else { Outcome::Created };
    Ok(StepReport::new("billing product ids", outcome, format!("{created} of {} definitions inserted", all.len())))
}
