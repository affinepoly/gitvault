//! The full GitVault application: every endpoint crate mounted over one
//! state ([`Full`]) behind `gitvault_api`'s middleware stack (URL rewrite,
//! request id, authentication, write guard, platform layers).
//!
//! `gitvault_api::app::app` serves only that crate's own modules; the endpoint
//! crates depend on `gitvault-api`, so the assembly lives here, and
//! `gitvault-server` serves [`app`].
//!
//! - [`state`]: [`Full`] and the `gitvault-api` backend impls.
//! - [`mount`]: one module per endpoint crate (its stores, its backend impl
//!   for [`Full`], its routes).
//! - [`actor`]: the request's user, for the stores that record events.
//! - [`avatars`]: identicon avatars at the URLs `avatar_url` renders.
//! - [`identity`]: users as git authors (commit identities, commit email
//!   lookup).
//! - [`headers`]: baseline security headers (legacy `secure_headers`).
//! - [`routes`]: [`app`], and the dispatchers for paths that several crates
//!   share (`branches/*`, `commits/*`, collaborators).
//!
//! Partly mounted: `gitvault-api-actions` (see `mount::repo::actions`).
//!
//! Not mounted (see `mount` docs): `gitvault-api-security`, and the crates
//! a group module holds back (`mount::repo`: wikis, pages). Git over HTTP
//! and LFS are dispatched in front of the API (`mount::git`); the SSH
//! server is `gitvault-server`'s second listener over the same state.

pub mod actor;
pub mod avatars;
pub mod completion;
pub mod headers;
pub mod hooks;
pub mod identity;
pub mod mount;
pub mod persistence;
pub mod routes;
pub mod state;
pub mod stores;

pub use hooks::AnyHooks;
pub use routes::{app, seeding_app};
pub use state::{Core, Full, Git};
