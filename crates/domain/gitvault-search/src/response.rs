//! REST search response shape and pagination limits.
//!
//! - `search_result_hash` (app/api/serializer/search_dependency.rb:178-197):
//!   `total_count`, `incomplete_results`, `items`, each item with `score: 1.0`
//!   (the real score could reveal terms in private documents).
//! - `Rest::Paginator` (packages/substrate/app/models/rest/paginator.rb:13-31)
//!   with `DEFAULT_PER_PAGE = 30`, `MAX_PER_PAGE = 100` (app/api/app.rb:28-29).
//! - The code search 1000-result cap (app/api/search.rb:515-523).

use serde::Serialize;

use crate::error::SearchError;

pub const DEFAULT_PER_PAGE: usize = 30;
pub const MAX_PER_PAGE: usize = 100;
/// Code search result cap (app/api/search.rb:515).
pub const CODE_SEARCH_RESULT_LIMIT: usize = 1000;
/// Legacy `WillPaginate::PageNumber::BIGINT`.
pub const PAGINATION_BIGINT: u128 = 9_223_372_036_854_775_807;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pagination {
    pub page: usize,
    pub per_page: usize,
}

/// Ruby `Integer(str)` on a request parameter: decimal with optional sign
/// and surrounding whitespace.
fn ruby_int(s: &str) -> Option<i128> {
    let t = s.trim();
    let digits = t.strip_prefix(['-', '+']).unwrap_or(t);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit() || c == '_') || digits.starts_with('_') {
        return None;
    }
    let v: i128 = digits.replace('_', "").parse().ok()?;
    Some(if t.starts_with('-') { -v } else { v })
}

impl Pagination {
    /// Legacy `Rest::Paginator.new(page:, per_page:)`: page at least 1,
    /// per_page defaulted when absent or not positive, capped at 100.
    pub fn from_params(page: Option<&str>, per_page: Option<&str>) -> Self {
        let page = page.and_then(ruby_int).map_or(1, |p| p.max(1)) as usize;
        let per_page = match per_page.and_then(ruby_int) {
            None => DEFAULT_PER_PAGE,
            Some(p) if p <= 0 => DEFAULT_PER_PAGE,
            Some(p) if p > MAX_PER_PAGE as i128 => MAX_PER_PAGE,
            Some(p) => p as usize,
        };
        Self { page, per_page }
    }

    /// Legacy `Api::App#pagination` overflow check (app/api/app.rb:1179-1183).
    pub fn check_bigint(&self) -> Result<(), SearchError> {
        if (self.per_page as u128) * (self.page as u128) > PAGINATION_BIGINT {
            return Err(SearchError::Pagination(format!(
                "Pagination exceeds maximum limit of {PAGINATION_BIGINT}"
            )));
        }
        Ok(())
    }

    pub fn offset(&self) -> usize {
        (self.page - 1) * self.per_page
    }

    /// The code search cap: `Cannot access beyond the first 1000 results`
    /// when the page lies past `ceil(1000 / per_page)`.
    pub fn check_result_limit(&self, limit: usize) -> Result<(), SearchError> {
        let max_page = limit.div_ceil(self.per_page);
        if self.page > max_page {
            return Err(SearchError::MaxOffset(format!("Cannot access beyond the first {limit} results")));
        }
        Ok(())
    }
}

impl Default for Pagination {
    fn default() -> Self {
        Self { page: 1, per_page: DEFAULT_PER_PAGE }
    }
}

/// One serialized result with the fixed score.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SearchItem<T> {
    #[serde(flatten)]
    pub item: T,
    pub score: f64,
}

/// `{ total_count, incomplete_results, items }`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SearchResponse<T> {
    pub total_count: u64,
    pub incomplete_results: bool,
    pub items: Vec<SearchItem<T>>,
}

impl<T> SearchResponse<T> {
    /// `incomplete_results` is legacy `more_results?`: the backend timed out
    /// or some shards failed (packages/search/app/models/search/results.rb:94-96).
    pub fn new(total_count: u64, timed_out: bool, shard_failures: bool, items: Vec<T>) -> Self {
        Self {
            total_count,
            incomplete_results: timed_out || shard_failures,
            items: items.into_iter().map(|item| SearchItem { item, score: 1.0 }).collect(),
        }
    }

    /// Code search: `total_count` capped at 1000 (app/api/search.rb:593).
    pub fn capped(mut self, cap: u64) -> Self {
        self.total_count = self.total_count.min(cap);
        self
    }
}

/// The 422 body legacy sends for an invalid query
/// (`api_error(:Search, :q, :invalid, message:)`, app/api/search.rb:29-34;
/// default message from app/api/app/error_dependency.rb:96-106). The API
/// layer prefixes `documentation_url` with the developer help host.
pub fn invalid_query_body(message: &str) -> serde_json::Value {
    serde_json::json!({
        "message": "Validation Failed",
        "errors": [{ "resource": "Search", "field": "q", "code": "invalid", "message": message }],
        "documentation_url": "/v3/search/",
        "status": "422",
    })
}

/// The 422 body for offset errors (app/api/search.rb:39-42).
pub fn max_offset_body(message: &str) -> serde_json::Value {
    serde_json::json!({ "message": message, "documentation_url": "/v3/search/", "status": "422" })
}
