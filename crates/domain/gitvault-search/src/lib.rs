//! Search (legacy `packages/search*`, `lib/elastomer`, `app/api/search.rb`).
//! Domain only: the query language, permission filtering, index documents,
//! the REST response shape, and the `SearchBackend` port with an in-memory
//! adapter. Elasticsearch itself and code search (Blackbird) are not here.
//!
//! Flow: [`query::compile`] parses a phrase ([`parser`], [`qualifiers`]),
//! applies the per-type qualifier rules, builds field filters ([`fields`],
//! [`range`]) and the repository scope ([`visibility`]), validates with the
//! legacy messages, and returns a [`SearchRequest`]. [`backend::search`] runs
//! it and shapes a [`SearchResponse`].

pub mod backend;
pub mod consumer;
pub mod documents;
pub mod error;
pub mod fields;
pub mod filter;
pub mod memory;
pub mod parser;
pub mod qualifiers;
pub mod query;
pub mod range;
pub mod response;
pub mod visibility;

pub use consumer::{IssueDocuments, IssueIndexWriter, IssueIndexer};
pub use backend::{search, SearchBackend, SearchHits, SearchRequest, SortKey, SortOrder};
pub use documents::{Document, Index};
pub use error::SearchError;
pub use fields::Directory;
pub use filter::Filter;
pub use memory::MemorySearchBackend;
pub use parser::{parse, stringify, Component, ParseOptions, Term, TermValue};
pub use qualifiers::{BoolCollection, ParsedQuery, Qualifiers, Val};
pub use query::{compile, SearchInput, SearchType};
pub use response::{Pagination, SearchResponse};
pub use visibility::{RepoAccess, RepositoryScope, ScopeOptions, Viewer};

/// Legacy `Search::Query::MACRO_ME` (packages/search/app/models/search/query.rb:95).
pub const MACRO_ME: &str = "@me";
/// Legacy `Search::Query::MACRO_TODAY` (query.rb:96).
pub const MACRO_TODAY: &str = "@today";

#[cfg(test)]
mod tests;
