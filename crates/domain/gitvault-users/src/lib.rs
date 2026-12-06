//! Users domain (unit 1b), ported from legacy `packages/users`.
//!
//! - `user`: `User`, `UserId`, `AccountType`, suspension and spam flags.
//! - `login`: login format, length, and reserved-login rules with legacy messages.
//! - `commit_identity`: users as git authors (noreply emails, commit email lookup).
//! - `email`: `UserEmail`, email format rules, normalization, primary/verified rules.
//! - `error`: closed error enums (fundamental 04).
//! - `store`: the `UserStore` port; `memory`: its in-memory adapter.
//! - `service`: `UsersService`, validation composed with the store.
//!
//! Every ported rule cites its legacy source as `path:line` relative to `/work/decoded`.

pub mod commit_identity;
mod denylist;
pub mod email;
pub mod error;
pub mod login;
pub mod memory;
pub mod service;
pub mod store;
pub mod user;

pub use email::{EmailId, EmailPolicy, EmailRole, EmailState, UserEmail};
pub use error::{EmailError, EmailRuleError, LoginError, SuspensionError, UsersError};
pub use login::{LoginContext, LoginPolicy, ReservedLogin, ReservedLoginKind};
pub use memory::MemUserStore;
pub use service::UsersService;
pub use store::{NewUser, UserStore};
pub use user::{AccountType, Timestamp, User, UserId};
