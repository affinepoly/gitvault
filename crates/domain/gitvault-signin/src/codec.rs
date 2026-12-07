//! Secrets at rest (TOTP seeds) pass through a [`SecretCodec`], one call per
//! column value, with the column and row bound to the ciphertext. The
//! port and its encrypting implementation live in `gitvault-secrets`.

pub use gitvault_secrets::{AeadCodec, SecretCodec, SecretField};
