//! MySQL adapters for `gitvault-jobs` (tables in `schemas/jobs`).
//!
//! - [`MysqlJobState`]: `LeaseStore` and `AttemptStore` over `job_leases`
//!   and `job_attempts`. Leases are taken with `SELECT ... FOR UPDATE SKIP
//!   LOCKED`, so two workers racing for a partition never wait on each
//!   other: one gets the row lock, the other skips the row.
//! - [`MysqlReconcileQueue`]: the core `ReconcileQueue` and the jobs
//!   `ReconcileStore` over `reconcile_queue`; claims use `SKIP LOCKED` too.
//! - [`MysqlHistoryLookup`]: the reconciler's read of `ref_history` (owned by
//!   `gitvault-store-mysql`, schema `repositories_pushes`; read only here).
//!
//! Errors map through `gitvault_store_mysql::map_error`.

pub mod history;
pub mod leases;
pub mod reconcile;

pub use history::MysqlHistoryLookup;
pub use leases::MysqlJobState;
pub use reconcile::MysqlReconcileQueue;

use gitvault_core::StorageError;

pub(crate) fn se(table: &'static str) -> impl Fn(sqlx::Error) -> StorageError {
    move |e| gitvault_store_mysql::map_error(&e, table)
}

/// `?, ?, ?` for a dynamic `IN (...)` list. Only placeholders are
/// interpolated, never values.
pub(crate) fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}

/// Owner names are `varchar(128)`.
pub const MAX_OWNER_LEN: usize = 128;

pub(crate) fn check_owner(owner: &str) -> Result<(), StorageError> {
    if owner.is_empty() || owner.len() > MAX_OWNER_LEN {
        return Err(StorageError::Other(format!("lease owner must be 1..={MAX_OWNER_LEN} bytes")));
    }
    Ok(())
}

/// `text` columns hold 65 535 bytes; error messages are clipped on a char
/// boundary.
pub(crate) fn clip(s: &str) -> &str {
    const MAX: usize = 65_535;
    if s.len() <= MAX {
        return s;
    }
    let mut end = MAX;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(placeholders(3), "?, ?, ?");
        assert!(check_owner("").is_err());
        assert!(check_owner(&"x".repeat(129)).is_err());
        assert!(check_owner("host-1:42").is_ok());
        assert_eq!(clip(&"é".repeat(40_000)).len(), 65_534);
    }
}
