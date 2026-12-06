//! gitvault-repo-admin: repository administration.
//!
//! * [`ssh_key`]: OpenSSH public key normalisation, parsing and fingerprints.
//! * [`deploy_key`]: deploy keys (`PublicKey` with a repository), their
//!   validations and messages.
//! * [`autolink`]: autolink references (`KeyLink`).
//! * [`topic`]: repository topics and their name rules.
//! * [`invitation`]: repository invitations and the collaborator checks.
//! * [`star`](crate::star): stars.
//! * [`fork`]: fork checks, names and creation over `gitvault-repos`.
//! * [`transfer`]: transfer validations and the executor port.
//! * [`events`]: what happened, for the outbox.
//! * [`memory`]: in-memory adapters for every port.
//!
//! Validation errors are `gitvault_repos::FieldError` (attribute and
//! message, legacy order); storage errors are `gitvault_core::error::StorageError`.

pub mod autolink;
pub mod deploy_key;
pub mod events;
pub mod fork;
pub mod invitation;
pub mod memory;
pub mod ssh_key;
pub mod star;
pub mod topic;
pub mod transfer;

pub use events::{AdminEvent, AdminEvents};
