//! Adapters: plan-table backed in-memory, and self-hosted/unlimited.

use std::collections::HashMap;
use std::future::{ready, Future};
use std::sync::Mutex;

use crate::entitlements::{plan_allows, plan_limit, Account, AccountId, Decision, Entitlements, FeatureCheck, Quota};

/// Answers from the legacy plan table; usage and seats are set by tests or
/// a loader.
#[derive(Default)]
pub struct MemEntitlements {
    usage: Mutex<HashMap<(AccountId, Quota), u64>>,
    seats: Mutex<HashMap<AccountId, u64>>,
}

impl MemEntitlements {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_usage(&self, account: AccountId, quota: Quota, value: u64) {
        self.usage.lock().unwrap().insert((account, quota), value);
    }

    pub fn set_seats(&self, account: AccountId, seats: u64) {
        self.seats.lock().unwrap().insert(account, seats);
    }
}

impl Entitlements for MemEntitlements {
    fn allows<'a>(&'a self, account: &'a Account, check: FeatureCheck) -> impl Future<Output = Decision> + Send + 'a {
        ready(plan_allows(account, check))
    }

    fn limit<'a>(&'a self, account: &'a Account, quota: Quota) -> impl Future<Output = Option<u64>> + Send + 'a {
        let v = match quota {
            Quota::Seats if account.plan.per_seat() => Some(self.seats.lock().unwrap().get(&account.id).copied().unwrap_or(0)),
            _ => plan_limit(account, quota, false),
        };
        ready(v)
    }

    fn usage<'a>(&'a self, account: &'a Account, quota: Quota) -> impl Future<Output = Option<u64>> + Send + 'a {
        ready(self.usage.lock().unwrap().get(&(account.id, quota)).copied())
    }
}

/// Deployments without billing: everything allowed, nothing limited, no usage.
///
/// Note: legacy Enterprise Server installs instead use the `enterprise`
/// plan (plans.yml:62-82), which still denies e.g. `merge_queue` and
/// `allow_codespaces`; use [`MemEntitlements`] with
/// [`crate::plan::ENTERPRISE`] for that behaviour.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnlimitedEntitlements;

impl Entitlements for UnlimitedEntitlements {
    fn allows<'a>(&'a self, _: &'a Account, _: FeatureCheck) -> impl Future<Output = Decision> + Send + 'a {
        ready(Decision::Allowed)
    }

    fn limit<'a>(&'a self, _: &'a Account, _: Quota) -> impl Future<Output = Option<u64>> + Send + 'a {
        ready(None)
    }

    fn usage<'a>(&'a self, _: &'a Account, _: Quota) -> impl Future<Output = Option<u64>> + Send + 'a {
        ready(None)
    }
}
