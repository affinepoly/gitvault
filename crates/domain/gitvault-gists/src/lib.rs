//! Gists, ported from `packages/gists` (models) and `app/api/gists.rb`,
//! `app/api/gist_comments.rb` (behaviour the API relies on).
//!
//! A gist is a database record ([`model::Gist`]) plus a git repository that
//! holds its files. The record lives behind [`ports::GistStore`]; the
//! repository behind two ports:
//!
//! - [`ports::GistGit`] writes and reads objects (blobs, trees, commits) and
//!   history. It never moves a ref.
//! - [`ports::GistRefs`] reads the gist's branch and moves it with one
//!   compare-and-swap method. [`ref_writer::CoreGistRefs`] implements it over
//!   `gitvault-core`'s `UpdateRefService`, so gist commits take the one ref
//!   write path (fundamental 01) even though gists have no branch
//!   protections (`Gist#supports_protected_branches?` is false,
//!   `packages/gists/app/models/gist.rb:506`).
//!
//! [`git_cli::CliGistGit`] implements `GistGit` over `gitvault-git`'s public
//! `GitRunner`; [`memory::MemGistGit`] is the in-memory adapter.
//! [`service::GistService`] holds the domain operations; authorization rules
//! (`config/access_control/gists_access.rb`, `config/access_control/roles.rb`)
//! are in [`authz`].

pub mod authz;
pub mod error;
pub mod files;
pub mod git_cli;
pub mod memory;
pub mod model;
pub mod ports;
pub mod ref_writer;
pub mod service;
pub mod validation;

pub use error::GistError;
pub use model::{Gist, GistComment};
pub use service::GistService;
