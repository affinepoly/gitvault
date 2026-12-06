//! User keys, ported from legacy `packages/authentication` and `lib/git_signing*`.
//!
//! - `ssh`: OpenSSH public key parsing for all supported algorithms,
//!   SHA-256 and MD5 fingerprints, key sizes, and `SSHSIG` signatures.
//! - `weak`: weak RSA moduli (small prime factors, Infineon/ROCA).
//! - `blocklist`: compromised-key fingerprint lists.
//! - `validate`: the shared key validations with the exact legacy messages.
//! - `public_key`, `signing_key`, `gpg`: the three key models and their
//!   creation rules (duplicates across users, deploy keys and signing keys,
//!   verification states, last-used throttling, GPG subkeys and emails).
//! - `gpgverify`: the port to the gpgverify service (no OpenPGP crate is
//!   available offline, as in legacy, where gpgverify is a separate service).
//! - `signing`: commit and tag signature verification (`GitSigning`), the
//!   `verification` object other crates serialize.
//! - `service`: key creation around the stores.
//! - `ports`, `memory`: storage and lookup ports with in-memory adapters.
//!
//! This crate is the canonical key library; `gitvault-repo-admin::ssh_key`
//! (deploy keys) predates it and should switch to `ssh`.

pub mod blocklist;
pub mod gpg;
pub mod gpgverify;
pub mod md5;
pub mod memory;
pub mod ports;
pub mod public_key;
pub mod service;
pub mod signing;
pub mod signing_key;
pub mod ssh;
pub mod validate;
pub mod weak;

/// Seconds since the Unix epoch, UTC (MySQL `datetime`, second precision).
pub type UnixTime = i64;
