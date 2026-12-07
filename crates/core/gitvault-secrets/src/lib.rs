//! Secrets at rest (roadmap item 4).
//!
//! - [`keyring`]: the [`Keyring`] of 256-bit master keys, loaded from a key
//!   file or directory that only its owner may read. New writes use the
//!   newest key; older keys stay for reading until every value has been
//!   re-encrypted.
//! - [`codec`]: the [`SecretCodec`] port stores call for every secret
//!   column, and [`SecretField`], which names the column and the row a
//!   value belongs to.
//! - [`aead`]: [`AeadCodec`], AES-256-GCM with a key derived per column
//!   (HKDF-SHA256) and the column, row and key id bound as additional
//!   data, so a value copied to another row or column does not decrypt.
//! - [`reencrypt`]: [`Reencryptor`], which rewrites every value of the
//!   registered columns under the newest key, in resumable batches,
//!   through the [`SecretRows`] port.
//!
//! Key material never leaves this crate: `Debug` of a key or keyring
//! prints ids only, and errors name the column, never the value or a key.

#![warn(missing_docs)]

pub mod aead;
pub mod codec;
pub mod keyring;
pub mod reencrypt;

pub use aead::{AeadCodec, Envelope, PlaintextReads};
pub use codec::{SecretCodec, SecretField};
pub use keyring::{KeyId, Keyring, KeyringError};
pub use reencrypt::{ColumnReport, MemSecretRows, Reencryptor, SecretRow, SecretRows};
