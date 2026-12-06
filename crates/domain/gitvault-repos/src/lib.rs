//! gitvault-repos: the repository model (unit 2a).
//!
//! Ported from legacy `packages/repositories`:
//! * [`name`]: `EntityName.normalize` and the `Repository` name/description/homepage
//!   validations, with the legacy messages and order (repository.rb:732-745, 922-941).
//! * [`model`]: `Repository` with visibility, archived, default branch, fork parent and network.
//! * [`store`]: the `RepoStore` port, [`memory`]: its in-memory adapter.
//! * [`service`]: create, rename (with redirects), visibility, archive, delete.
//! * [`locator`]: the network storage layout (`GitVault::Routing.nw_storage_path`).
//! * [`time`]: `Api::Serializer#time` (xmlschema, UTC).
//! * [`settings`]: discussions and merge settings (configuration entries in legacy).
//! * [`counts`]: an account's repository counters (`UserRepositoryCounts`).
//! * [`link`]: the scheme check for user-supplied URLs rendered as links.

pub mod counts;
pub mod link;
pub mod locator;
pub mod memory;
pub mod model;
pub mod name;
pub mod service;
pub mod settings;
pub mod store;
pub mod time;

pub use locator::{nw_storage_path, route_hash, NetworkLocator};
pub use memory::{MemAccounts, MemRepoStore};
pub use model::{Account, AccountKind, NetworkId, Repository, Visibility};
pub use name::{normalize, FieldError};
pub use counts::RepoCounts;
pub use settings::{MemRepoSettings, RepoSettings};
pub use store::{AccountLookup, RepoStore, StoreError};
