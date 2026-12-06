//! Billing entitlements (legacy `packages/billing` plan data and
//! `packages/licensing` seat rules). Domain only: no payment, tax or
//! screening flows. Other crates ask [`Entitlements`] whether a feature is
//! allowed for an account and what its limits are.

pub mod entitlements;
pub mod memory;
pub mod messages;
pub mod plan;
pub mod seats;
pub mod trade;

pub use entitlements::{
    plan_allows, plan_limit, Account, AccountId, AccountKind, Decision, DenyReason, Entitlements, FeatureCheck,
    Quota, UpgradeGate,
};
pub use memory::{MemEntitlements, UnlimitedEntitlements};
pub use plan::{Feature, Limit, Plan, Visibility};
pub use trade::{TradeOwner, TradeOwnerKind, TradeRepo, TradeRestriction};

#[cfg(test)]
mod tests;
