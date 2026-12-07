//! Web sign-in (roadmap item 3): passwords, two-factor authentication,
//! server-side browser sessions, sudo mode and password reset.
//!
//! - [`secret`]: random bearer secrets, stored only as hashes.
//! - [`password`]: Argon2id hashing, legacy bcrypt verification with re-hash.
//! - [`policy`]: rules for new passwords and the common-password list.
//! - [`totp`]: RFC 6238 codes and Base32 secrets.
//! - [`recovery`]: one-time recovery codes, hashed one by one.
//! - [`codec`]: the port secrets at rest go through.
//! - [`limits`]: attempt limits for every factor.
//! - [`mail`]: account mail (reset, password changed, verification), text and HTML.
//! - [`model`]: sessions, half-finished sign-ins, reset tokens, two-factor
//!   credentials, passkeys.
//! - [`ports`]: the store, accounts, credential revocation, mail.
//! - [`service`]: sign-in, the second factor, sessions, sudo mode.
//! - [`two_factor`]: two-factor settings.
//! - [`reset`]: password reset.
//! - [`memory`]: in-memory adapters and the development mailer.
//!
//! Plaintext secrets (passwords, codes, session keys, reset tokens) are
//! never stored, logged or put in events; `Debug` redacts them.

pub mod codec;
pub mod limits;
pub mod mail;
pub mod memory;
pub mod model;
pub mod password;
pub mod policy;
pub mod ports;
pub mod recovery;
pub mod reset;
pub mod secret;
pub mod service;
pub mod totp;
pub mod two_factor;

pub use codec::{AeadCodec, SecretCodec, SecretField};
pub use mail::AccountMail;
pub use memory::{DirMailer, MemMailer, MemSignInStore};
pub use model::{ClientInfo, Passkey, WebSession};
pub use password::{HashCost, PasswordHasher};
pub use policy::{CommonPasswords, PasswordPolicy};
pub use ports::{CredentialRevoker, Mail, Mailer, Revoked, SignInAccount, SignInAccounts, SignInStore, WeakPasswords};
pub use reset::{ResetLink, ResetOutcome, ResetRequest, ResetTwoFactor};
pub use service::{
    CurrentSession, IssuedSession, SignInConfig, SignInOutcome, SignInPorts, SignInService, SudoFactor, SudoOutcome,
    TwoFactorOutcome,
};
pub use two_factor::{TwoFactorEnabled, TwoFactorError, TwoFactorSetup, TwoFactorStatus};
