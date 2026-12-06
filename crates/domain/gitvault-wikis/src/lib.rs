//! Repository wikis.
//!
//! Ported from the `Unsullied` engine (`lib/github/unsullied/wiki.rb`,
//! `page.rb`, `pages_collection.rb`), `Repository::WikiDependency`
//! (`packages/wikis/app/models/repository/wiki_dependency.rb`) and
//! `ContentAuthorizer::WikiAuthorizer`.
//!
//! A wiki is a separate git repository (`<nwo>.wiki.git`) with its own
//! `RepoId` ([`ports::WikiRepo`]). Pages are files on `refs/heads/master`;
//! the history of a page is the git log of its path. Every edit is one
//! commit: objects through [`ports::WikiObjectWriter`], then the ref through
//! `gitvault_core`'s `UpdateRefService`, authorized by
//! [`authz::WikiRefAuthorizer`] (the wiki rules over the parent's
//! permissions). Reads go through [`ports::WikiReader`], whose production
//! adapter is [`git::GitWikiReader`] over `gitvault_git`.

pub mod audit;
pub mod authz;
pub mod git;
pub mod memory;
pub mod page;
pub mod policy;
pub mod ports;
pub mod service;
