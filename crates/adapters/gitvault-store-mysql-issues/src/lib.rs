//! MySQL adapters for the issues and timeline ports, over the legacy
//! `issues_pull_requests` tables (`schemas/issues_pull_requests/0001_issues.sql`):
//!
//! - `IssueStore` (`gitvault_issues`): [`issues::MysqlIssueStore`].
//! - `CommentStore`, `ReactionStore` and `EventStore` (`gitvault_timeline`):
//!   [`timeline::MysqlTimelineStore`].
//!
//! Every legacy integer enum, discriminator and column codec is in
//! [`legacy`], with its definition cited. Unknown values are storage errors.
//!
//! One pool. It must also reach `repository_sequences` (schema domain
//! `repositories`, schemas/repositories/0001_baseline.sql) so number allocation
//! runs in the issue transaction; point the pool at a database holding both
//! (cross-keyspace deployments need a separate transaction, not done here).
//! Legacy kept `pinned_issues` in collab; the baseline moves it here.
//!
//! Timestamps are written and read as microseconds since the epoch through
//! `TIMESTAMPADD`/`TIMESTAMPDIFF` against `'1970-01-01'`, so the session time
//! zone does not matter (the columns hold UTC, like legacy).

pub mod issues;
pub mod legacy;
pub mod timeline;

pub use issues::MysqlIssueStore;
pub use timeline::MysqlTimelineStore;

pub use gitvault_store_mysql::map_error;

use gitvault_core::StorageError;

/// Shorthand for a `StorageError::Other` describing bad legacy data.
pub(crate) fn bad_data(msg: impl Into<String>) -> StorageError {
    StorageError::Other(msg.into())
}

/// `?,?,?` with `n` placeholders (`n > 0`).
pub(crate) fn placeholders(n: usize) -> String {
    vec!["?"; n].join(",")
}

/// SQL reading a DATETIME column as epoch microseconds.
macro_rules! micros {
    ($col:literal) => {
        concat!("TIMESTAMPDIFF(MICROSECOND, '1970-01-01 00:00:00', ", $col, ")")
    };
}
pub(crate) use micros;

/// SQL writing epoch microseconds (one bind) to a DATETIME column.
pub(crate) const AT_MICROS: &str = "TIMESTAMPADD(MICROSECOND, ?, '1970-01-01 00:00:00')";

#[cfg(test)]
mod tests {
    #[test]
    fn placeholders() {
        assert_eq!(super::placeholders(1), "?");
        assert_eq!(super::placeholders(3), "?,?,?");
    }
}
