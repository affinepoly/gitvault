//! The mounted endpoint crates, in four groups. Each group module owns its
//! stores (`Stores`, a field of [`crate::Full`]), implements its crates'
//! backend traits for `Full` (one submodule per crate), and returns its
//! routes from `routes()`, which [`crate::routes`] merges.
//!
//! - [`protection`]: `gitvault-api-protection` (its stores are also `Full`'s
//!   core protection and ruleset stores).
//! - [`collab`]: issues, pull requests, discussions and what hangs off them.
//! - [`repo`]: repository features (checks, contents, assets, admin, pages,
//!   Actions, webhooks, ...); `gitvault-api-actions` without the routes that
//!   need Launch, the runner token signer, the results service or the
//!   `environments` permission.
//! - [`people`]: accounts, apps, credentials and site-wide endpoints.
//! - [`git`]: git over HTTP and SSH and Git LFS on the web host
//!   (`gitvault-git-http`, `gitvault-git-ssh`, `gitvault-lfs`), dispatched
//!   in front of the API middleware ([`git::GitHost::dispatch`]).
//! - [`signin`]: web sign-in, sessions, sudo mode and password reset,
//!   served outside the API middleware.
//! - [`sso_web`]: organization and enterprise SAML and OIDC sign-in,
//!   recovery codes and provider settings, also outside the middleware;
//!   [`sso_enforce`]: the SSO requirement on organization resources.
//!
//! Hooks [`crate::routes`] and [`crate::state`] call into the groups, with
//! fixed signatures: `skip_auth` and `write_exempt` (every group), the
//! commit splat handlers (`repo::commit_checks`,
//! `collab::commit_comments_list`, `collab::commit_comments_create`), the
//! release hooks (`repo::release_assets_json`, `repo::release_deleting`)
//! and `people::simple_user_json`.
//!
//! Partly mounted:
//! - `gitvault-api-security`: only the code scanning routes
//!   (`repo::code_scanning`); its secret scanning, Dependabot and settings
//!   routes keep the interim credential mapping and are held back.
//!
//! Each group module documents the routes it holds back and why.

pub mod collab;
pub mod git;
pub mod people;
pub mod protection;
pub mod repo;
pub mod signin;
pub mod sso_enforce;
pub mod sso_web;
