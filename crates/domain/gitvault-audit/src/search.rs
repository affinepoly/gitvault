//! Querying an audit log: the request, the page, and the [`AuditSearch`] port.
//!
//! Legacy builds the request in `Api::AuditLog::Helpers`
//! (`app/api/audit_log/helpers.rb`) and runs it in Driftwood
//! (`Audit::Driftwood::Query`, `lib/audit/driftwood/query.rb`), which pages by
//! opaque `after`/`before` cursors.

use std::future::Future;

use crate::catalog::LogKind;
use crate::entry::AuditEntry;
use crate::phrase::AuditQuery;
use crate::time::Millis;

/// The `include` parameter (`events_type`, helpers.rb:88-96): anything but
/// `git` and `all` is `web`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Include {
    Web,
    Git,
    All,
}

impl Include {
    pub fn parse(s: Option<&str>) -> Self {
        match s {
            Some("all") => Include::All,
            Some("git") => Include::Git,
            _ => Include::Web,
        }
    }

    pub fn admits(self, action: &str) -> bool {
        let git = crate::catalog::is_git_action(action);
        match self {
            Include::Web => !git,
            Include::Git => git,
            Include::All => true,
        }
    }
}

/// Sort order of `@timestamp` (`build_sort`, audit_log_query.rb:320-326).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Desc,
    Asc,
}

impl Order {
    /// `params[:order] || params[:sort] || params[:sort_dir] || "DESC"`
    /// (helpers.rb:178-180), then `to_s.upcase == "ASC"` (audit_log_query.rb:85).
    pub fn parse(order: Option<&str>, sort: Option<&str>, sort_dir: Option<&str>) -> Self {
        match order.or(sort).or(sort_dir) {
            Some(s) if s.eq_ignore_ascii_case("asc") => Order::Asc,
            _ => Order::Desc,
        }
    }
}

/// Whose log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Organization(u64),
    Business(u64),
}

/// One page request.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchRequest {
    pub target: Target,
    pub log: LogKind,
    pub include: Include,
    pub query: AuditQuery,
    /// Opaque cursors from a previous page's links. Empty strings are absent
    /// (the `first` link sends `before=&after=`, helpers.rb:186-189).
    pub after: Option<String>,
    pub before: Option<String>,
    pub order: Order,
    pub per_page: usize,
    /// Limit reads to the last three months of slices (organization queries
    /// on cloud).
    pub limit_history: bool,
    pub now: Millis,
}

/// One page of results.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchPage {
    pub entries: Vec<AuditEntry>,
    /// Set when there is a next page (`has_next_page?`, `after_cursor`).
    pub after_cursor: Option<String>,
    /// Set when there is a previous page (`has_previous_page?`, `before_cursor`).
    pub before_cursor: Option<String>,
    /// `results.cost`, echoed as `X-AuditLog-Query-Cost`.
    pub cost: Option<u64>,
}

/// Query failures, mapped as legacy maps Driftwood errors
/// (`app/api/audit_log/organization.rb:30-33`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchError {
    /// `InvalidArgumentError`: 400 "The supplied query is invalid".
    InvalidQuery,
    /// `RateLimitedError`: 429.
    RateLimited,
    /// Anything else: 500.
    Unavailable,
}

/// Runs audit log queries. Implemented by the log store.
pub trait AuditSearch: Send + Sync {
    fn search<'a>(&'a self, req: &'a SearchRequest) -> impl Future<Output = Result<SearchPage, SearchError>> + Send + 'a;
}
