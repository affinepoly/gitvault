//! The `SearchBackend` port and the request it receives.

use crate::documents::{Document, Index};
use crate::error::SearchError;
use crate::filter::Filter;
use crate::query::{compile, SearchInput, SearchType};
use crate::response::SearchResponse;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortOrder {
    Asc,
    Desc,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SortKey {
    Field(String, SortOrder),
    /// Relevance (`_score`).
    Score,
}

/// A compiled search. A backend must match documents that satisfy `text`
/// (over `fields`), `filter` **and** `visibility`. `visibility` is the
/// repository permission filter and is never optional: a backend that
/// ignores it leaks private data.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchRequest {
    pub index: Index,
    /// Escaped free text (legacy `escaped_query`, a Lucene `query_string`).
    /// Empty means filters only.
    pub text: String,
    /// The text before escaping (legacy `query`).
    pub raw_text: String,
    /// Fields to match text against, with boosts (`title^1.5`).
    pub fields: Vec<String>,
    pub filter: Filter,
    pub visibility: Filter,
    pub sort: Vec<SortKey>,
    pub offset: usize,
    pub size: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchHits {
    /// Total matches, before paging.
    pub total: u64,
    pub timed_out: bool,
    pub shard_failures: bool,
    pub documents: Vec<Document>,
}

impl SearchHits {
    pub fn empty() -> Self {
        Self { total: 0, timed_out: false, shard_failures: false, documents: vec![] }
    }
}

pub trait SearchBackend: Send + Sync {
    fn search(&self, request: &SearchRequest) -> Result<SearchHits, SearchError>;
}

/// Compile and run a search, then shape the response (legacy
/// `results_for` plus `search_result_hash`, app/api/search.rb:28-47).
///
/// As in legacy, a backend failure is not an error for the caller: a
/// timeout gives an empty page with `incomplete_results: true`, any other
/// failure an empty page. Invalid queries and offsets are errors.
pub fn search<T>(
    backend: &dyn SearchBackend,
    search_type: SearchType,
    input: &SearchInput<'_>,
    serialize: impl Fn(&Document) -> Option<T>,
) -> Result<SearchResponse<T>, SearchError> {
    input.pagination.check_bigint()?;
    let request = compile(search_type, input)?;
    let hits = match backend.search(&request) {
        Ok(h) => h,
        Err(SearchError::Unavailable) => SearchHits { timed_out: true, ..SearchHits::empty() },
        Err(SearchError::Backend(_)) => SearchHits::empty(),
        Err(e) => return Err(e),
    };
    let items = hits.documents.iter().filter_map(serialize).collect();
    Ok(SearchResponse::new(hits.total, hits.timed_out, hits.shard_failures, items))
}
