//! In-memory adapters for [`UsageStore`] and [`BudgetStore`].

use std::future::{ready, Future};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::budget::{Budget, BudgetFilter, BudgetKey, BudgetPage, BudgetStore};
use crate::report::{UsageQuery, UsageRecord, UsageStore};
use crate::UsageError;

/// Usage records in a vector.
#[derive(Default)]
pub struct MemUsage {
    records: Mutex<Vec<UsageRecord>>,
    unavailable: AtomicBool,
}

impl MemUsage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Make every call fail with `Unavailable`.
    pub fn fail_unavailable(&self, on: bool) {
        self.unavailable.store(on, Ordering::SeqCst);
    }

    fn check(&self) -> Result<(), UsageError> {
        if self.unavailable.load(Ordering::SeqCst) {
            Err(UsageError::Unavailable)
        } else {
            Ok(())
        }
    }
}

impl UsageStore for MemUsage {
    fn record<'a>(&'a self, record: UsageRecord) -> impl Future<Output = Result<(), UsageError>> + Send + 'a {
        ready(self.check().map(|()| self.records.lock().unwrap().push(record)))
    }

    fn query<'a>(&'a self, q: &'a UsageQuery) -> impl Future<Output = Result<Vec<UsageRecord>, UsageError>> + Send + 'a {
        let res = self.check().map(|()| {
            let (start, end) = q.period.range();
            self.records
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r.usage_entity_id == q.usage_entity_id && r.usage_at >= start && r.usage_at < end)
                .filter(|r| q.org_id.is_none() || r.org_id == q.org_id)
                .cloned()
                .collect()
        });
        ready(res)
    }
}

/// Budgets in insertion order; uuids are counters in UUID form.
#[derive(Default)]
pub struct MemBudgets {
    budgets: Mutex<Vec<Budget>>,
    next: AtomicU64,
    unavailable: AtomicBool,
}

impl MemBudgets {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn fail_unavailable(&self, on: bool) {
        self.unavailable.store(on, Ordering::SeqCst);
    }

    /// Set the spent amount of a budget (usage is tracked elsewhere).
    pub fn set_current_amount(&self, uuid: &str, amount: f64) {
        if let Some(b) = self.budgets.lock().unwrap().iter_mut().find(|b| b.uuid == uuid) {
            b.current_amount = amount;
        }
    }

    fn check(&self) -> Result<(), UsageError> {
        if self.unavailable.load(Ordering::SeqCst) {
            Err(UsageError::Unavailable)
        } else {
            Ok(())
        }
    }
}

impl BudgetStore for MemBudgets {
    fn list<'a>(
        &'a self,
        customer_id: &'a str,
        f: &'a BudgetFilter,
    ) -> impl Future<Output = Result<BudgetPage, UsageError>> + Send + 'a {
        let res = self.check().map(|()| {
            let all: Vec<Budget> = self
                .budgets
                .lock()
                .unwrap()
                .iter()
                .filter(|b| b.customer_id == customer_id)
                .filter(|b| f.scope.as_deref().is_none_or(|s| b.target_type.scope() == s))
                .filter(|b| f.exclude_scope.as_deref().is_none_or(|s| b.target_type.scope() != s))
                .cloned()
                .collect();
            let per_page = f.per_page.max(1) as usize;
            let start = (f.page.max(1) as usize - 1) * per_page;
            let page: Vec<Budget> = all.iter().skip(start).take(per_page).cloned().collect();
            BudgetPage { has_next_page: start + page.len() < all.len(), total_count: all.len() as u64, budgets: page }
        });
        ready(res)
    }

    fn get<'a>(&'a self, customer_id: &'a str, uuid: &'a str) -> impl Future<Output = Result<Option<Budget>, UsageError>> + Send + 'a {
        let res = self.check().map(|()| {
            self.budgets.lock().unwrap().iter().find(|b| b.customer_id == customer_id && b.uuid == uuid).cloned()
        });
        ready(res)
    }

    fn find_by_key<'a>(&'a self, key: &'a BudgetKey) -> impl Future<Output = Result<Option<Budget>, UsageError>> + Send + 'a {
        let res = self.check().map(|()| self.budgets.lock().unwrap().iter().find(|b| &b.key() == key).cloned());
        ready(res)
    }

    fn upsert(&self, mut budget: Budget) -> impl Future<Output = Result<Budget, UsageError>> + Send + '_ {
        let res = self.check().map(|()| {
            let mut all = self.budgets.lock().unwrap();
            if budget.uuid.is_empty() {
                let n = self.next.fetch_add(1, Ordering::SeqCst) + 1;
                budget.uuid = format!("00000000-0000-4000-8000-{n:012x}");
                all.push(budget.clone());
            } else if let Some(slot) = all.iter_mut().find(|b| b.uuid == budget.uuid) {
                *slot = budget.clone();
            } else {
                all.push(budget.clone());
            }
            budget
        });
        ready(res)
    }

    fn delete<'a>(&'a self, customer_id: &'a str, uuid: &'a str) -> impl Future<Output = Result<bool, UsageError>> + Send + 'a {
        let res = self.check().map(|()| {
            let mut all = self.budgets.lock().unwrap();
            let before = all.len();
            all.retain(|b| !(b.customer_id == customer_id && b.uuid == uuid));
            all.len() != before
        });
        ready(res)
    }
}
