//! Billing product ids, ported from `Seeds::Runner::BillingProductUUIDs`
//! (script/seeds/runners/billing_product_uuids.rb), which db/seeds.rb:10-13
//! runs for every product type in development.
//!
//! Only the identifying columns are ported (product type, key, billing
//! cycle, name, Zuora product and rate plan ids); the charge tables are not.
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
    p("gitvault.ghec", "GitVault Enterprise Cloud Usage", "month", "GitVault Enterprise Cloud Usage", "8ad081dd8f0f3616018f168a9d2c16ff", "8ad081dd8f0f3616018f168b79bf1725"),
    // :313
    p("gitvault.actions", "Public Repos Usage", "month", "GitVault Actions - Public Repos Usage", "2c92c0f86cccaa55016ccf2b442b2ca6", "2c92c0f96ccccd81016ccf2b44e90326"),
    // :323
    p("gitvault.actions", "Private Repos Usage", "month", "GitVault Actions - Private Repos Usage", "2c92c0f86cccaa55016ccf2b442b2ca6", "2c92c0f86cccaa55016ccf2b473c6e5c"),
    // :334
    p("gitvault.actions", "GitVault Actions - Runners", "month", "GitVault Actions - Runners", "2c92c0f86cccaa55016ccf2b442b2ca6", "8ad095dd8242de0c01824536fcd1040d"),
    // :351
    p("gitvault.actions", "GitVault Actions - ARM Usage", "month", "GitVault Actions - ARM Usage", "2c92c0f86cccaa55016ccf2b442b2ca6", "8ad081dd8fbe8ed6018fc15ab5083d84"),
    // :375
    p("gitvault.actions", "GitVault Actions - GPU Usage", "month", "GitVault Actions - GPU Usage", "2c92c0f86cccaa55016ccf2b442b2ca6", "8ad08f068b415785018b4500005e5594"),
    // :389
    p("gitvault.actions", "GitVault Actions - Advanced Usage", "month", "GitVault Actions - Advanced Usage", "2c92c0f86cccaa55016ccf2b442b2ca6", "8ad08ae28da7ab63018da93f2b0c611a"),
    // :403
    p("gitvault.actions", "GitVault Actions - macOS 12-Core Usage", "month", "GitVault Actions - macOS 12-Core Usage", "2c92c0f86cccaa55016ccf2b442b2ca6", "8ad09384858682c301859d87382f767a"),
    // :417
    p("gitvault.actions", "GitVault Actions Usage", "month", "GitVault Actions Usage", "8ad08e1a8876289c01887885c7dd14de", "8ad085e2887628ae01887887ec792391"),
    // :440; product type/key from Billing::PackageRegistry::ZuoraProduct (zuora_product.rb:27-33)
    unnamed("gitvault.package_registry", "data transfer", "2c92c0f96cfb2609016cfd7705ea5cb5", "2c92c0f86cfb1829016cfd7707373028"),
    // :453; Billing::SharedStorage::ZuoraProduct (zuora_product.rb:35-41)
    unnamed("gitvault.shared_storage", "v0", "2c92c0f86dcf20a8016dd618f863738b", "2c92c0f96dcf2f3d016dd619033654cc"),
    // :485
    p("gitvault.advanced_security", "v0", "month", "GitVault Advanced Security", "8ad09fc283ac6e180183b38857253a09", "8ad08e0183ac566c0183b3885cb92c2d"),
    // :503 (same rate plan id as the month row: skipped, as legacy)
    p("gitvault.advanced_security", "v0", "year", "GitVault Advanced Security", "8ad09fc283ac6e180183b38857253a09", "8ad08e0183ac566c0183b3885cb92c2d"),
    // :524
    p("gitvault.git_lfs", "GitVault LFS Usage", "month", "GitVault LFS Usage", "8ad08e1a8876289c01887885c7dd14de", "8ad094088a02a333018a0516b4e01213"),
    // :547
    p("gitvault.sandbox", "usage", "month", "GitVault Sandbox Usage", "0a0f8a21ab784618a078a6a7f6b7ea84", "4df4226bb185459991a8582a6fecd169"),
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
