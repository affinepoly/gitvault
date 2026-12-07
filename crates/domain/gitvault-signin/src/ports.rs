//! Ports: the sign-in store, the accounts it signs in, credential
//! revocation in other domains, outgoing mail and weak-password lists.
//!
//! Methods that must be atomic say so; the in-memory adapter holds one lock
//! per call and the MySQL adapter uses conditional updates.

use std::future::Future;

use gitvault_core::StorageError;

use crate::limits::{Counter, Limit};
use crate::model::{Passkey, PendingSignIn, ResetToken, TwoFactorRecord, WebSession};

/// Persistence for sessions, pending sign-ins, reset tokens, passwords,
/// two-factor credentials, passkeys and attempt counters.
pub trait SignInStore: Send + Sync {
    // ----- passwords

    /// The stored password hash of a user, if any.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// The PHC or bcrypt string, `None` for an account without a password.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn password_hash(&self, user: u64) -> impl Future<Output = Result<Option<String>, StorageError>> + Send;

    /// Replaces a user's password hash.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    /// - `hash`: the new hash.
    /// - `now`: Unix seconds.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn set_password_hash(&self, user: u64, hash: &str, now: u64) -> impl Future<Output = Result<(), StorageError>> + Send;

    // ----- sessions

    /// Inserts a session and returns it with its id.
    ///
    /// # Parameters:
    /// - `session`: the new session (its `id` is ignored).
    ///
    /// # Returns
    /// The stored session.
    ///
    /// # Errors
    /// `Conflict` when the key hash is taken; unavailable store.
    fn insert_session(&self, session: WebSession) -> impl Future<Output = Result<WebSession, StorageError>> + Send;

    /// The session whose key hash equals `hashed_key`, whatever its state.
    ///
    /// # Parameters:
    /// - `hashed_key`: hash of the cookie value.
    ///
    /// # Returns
    /// The session, if any.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn session_by_key(&self, hashed_key: &str) -> impl Future<Output = Result<Option<WebSession>, StorageError>> + Send;

    /// A session by id.
    ///
    /// # Parameters:
    /// - `id`: the session id.
    ///
    /// # Returns
    /// The session, if any.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn session(&self, id: u64) -> impl Future<Output = Result<Option<WebSession>, StorageError>> + Send;

    /// Every session of a user, newest first, revoked ones included.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// The sessions.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn sessions_for_user(&self, user: u64) -> impl Future<Output = Result<Vec<WebSession>, StorageError>> + Send;

    /// Records a use: `accessed_at` and `last_ip`.
    ///
    /// # Parameters:
    /// - `id`: the session id.
    /// - `now`: Unix seconds.
    /// - `ip`: the client address.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn touch_session(&self, id: u64, now: u64, ip: &str) -> impl Future<Output = Result<(), StorageError>> + Send;

    /// Replaces a live session's key hash (rotation on privilege change)
    /// and optionally its sudo deadline.
    ///
    /// # Parameters:
    /// - `id`: the session id.
    /// - `new_hashed_key`: the new key hash.
    /// - `sudo_until`: `Some` to set the sudo deadline as well.
    ///
    /// # Returns
    /// Whether a live (unrevoked) session was updated.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn rotate_session(&self, id: u64, new_hashed_key: &str, sudo_until: Option<u64>) -> impl Future<Output = Result<bool, StorageError>> + Send;

    /// Moves a live session's sudo deadline (extension on use).
    ///
    /// # Parameters:
    /// - `id`: the session id.
    /// - `sudo_until`: the new deadline.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn extend_sudo(&self, id: u64, sudo_until: u64) -> impl Future<Output = Result<(), StorageError>> + Send;

    /// Revokes one session.
    ///
    /// # Parameters:
    /// - `id`: the session id.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// Whether a live session was revoked.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn revoke_session(&self, id: u64, now: u64) -> impl Future<Output = Result<bool, StorageError>> + Send;

    /// Revokes every live session of a user, except one.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    /// - `except`: a session to keep (the current one), if any.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// How many sessions were revoked.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn revoke_user_sessions(&self, user: u64, except: Option<u64>, now: u64) -> impl Future<Output = Result<u64, StorageError>> + Send;

    // ----- pending sign-ins

    /// Inserts a pending sign-in and returns it with its id.
    ///
    /// # Parameters:
    /// - `pending`: the record (its `id` is ignored).
    ///
    /// # Returns
    /// The stored record.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn insert_pending(&self, pending: PendingSignIn) -> impl Future<Output = Result<PendingSignIn, StorageError>> + Send;

    /// The pending sign-in with this handle hash.
    ///
    /// # Parameters:
    /// - `hashed_handle`: hash of the pending cookie value.
    ///
    /// # Returns
    /// The record, if any.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn pending_by_handle(&self, hashed_handle: &str) -> impl Future<Output = Result<Option<PendingSignIn>, StorageError>> + Send;

    /// Counts a wrong code against a pending sign-in.
    ///
    /// # Parameters:
    /// - `id`: the record id.
    ///
    /// # Returns
    /// The failure count after the increment (0 when the record is gone).
    ///
    /// # Errors
    /// When the store is unavailable.
    fn fail_pending(&self, id: u64) -> impl Future<Output = Result<u32, StorageError>> + Send;

    /// Deletes a pending sign-in, atomically: of two concurrent callers,
    /// exactly one gets `true`.
    ///
    /// # Parameters:
    /// - `id`: the record id.
    ///
    /// # Returns
    /// Whether this call deleted it.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn take_pending(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send;

    /// Deletes every pending sign-in of a user.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn delete_pending_for_user(&self, user: u64) -> impl Future<Output = Result<(), StorageError>> + Send;

    // ----- password reset

    /// Stores a reset token and deletes the user's older ones (a newer
    /// link invalidates every earlier link).
    ///
    /// # Parameters:
    /// - `token`: the record (its `id` is ignored).
    ///
    /// # Returns
    /// The stored record.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn replace_reset_token(&self, token: ResetToken) -> impl Future<Output = Result<ResetToken, StorageError>> + Send;

    /// The reset token with this hash.
    ///
    /// # Parameters:
    /// - `hashed_token`: hash of the token in the link.
    ///
    /// # Returns
    /// The record, if any.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn reset_token(&self, hashed_token: &str) -> impl Future<Output = Result<Option<ResetToken>, StorageError>> + Send;

    /// Marks a reset token as having passed the second factor.
    ///
    /// # Parameters:
    /// - `id`: the record id.
    /// - `now`: Unix seconds.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn mark_reset_two_factor(&self, id: u64, now: u64) -> impl Future<Output = Result<(), StorageError>> + Send;

    /// When the token passed the second factor, if it did.
    ///
    /// # Parameters:
    /// - `id`: the record id.
    ///
    /// # Returns
    /// Unix seconds, if marked.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn reset_two_factor_at(&self, id: u64) -> impl Future<Output = Result<Option<u64>, StorageError>> + Send;

    /// Deletes a reset token, atomically (single use).
    ///
    /// # Parameters:
    /// - `id`: the record id.
    ///
    /// # Returns
    /// Whether this call deleted it.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn take_reset_token(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send;

    /// Deletes every reset token of a user.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn delete_reset_tokens(&self, user: u64) -> impl Future<Output = Result<(), StorageError>> + Send;

    // ----- two-factor

    /// A user's authenticator-app credential.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// The record, if any (enabled or in set-up).
    ///
    /// # Errors
    /// When the store is unavailable.
    fn two_factor(&self, user: u64) -> impl Future<Output = Result<Option<TwoFactorRecord>, StorageError>> + Send;

    /// Inserts or replaces a user's credential.
    ///
    /// # Parameters:
    /// - `record`: the credential.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn put_two_factor(&self, record: TwoFactorRecord) -> impl Future<Output = Result<(), StorageError>> + Send;

    /// Deletes a user's credential and recovery codes.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn delete_two_factor(&self, user: u64) -> impl Future<Output = Result<(), StorageError>> + Send;

    /// Accepts a TOTP time step once: atomically records `step` as the
    /// last one used if it is later than the stored one.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    /// - `step`: the step the code matched.
    ///
    /// # Returns
    /// `true` for the first use of the step, `false` for a replay (or a
    /// step older than one already used).
    ///
    /// # Errors
    /// When the store is unavailable; callers then refuse the code.
    fn claim_totp_step(&self, user: u64, step: u64) -> impl Future<Output = Result<bool, StorageError>> + Send;

    /// Replaces a user's recovery code hashes.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    /// - `hashes`: one hash per code.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn set_recovery_codes(&self, user: u64, hashes: &[String]) -> impl Future<Output = Result<(), StorageError>> + Send;

    /// Uses a recovery code: atomically marks the unused code with this
    /// hash as used.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    /// - `hash`: the submitted code's hash.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// `true` when exactly one unused code matched and is now used.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn consume_recovery_code(&self, user: u64, hash: &str, now: u64) -> impl Future<Output = Result<bool, StorageError>> + Send;

    /// How many unused recovery codes a user has.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// The count.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn recovery_codes_left(&self, user: u64) -> impl Future<Output = Result<u32, StorageError>> + Send;

    // ----- passkeys

    /// A user's registered passkeys and security keys.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// The keys.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn passkeys(&self, user: u64) -> impl Future<Output = Result<Vec<Passkey>, StorageError>> + Send;

    /// Registers a passkey (development seeding and future WebAuthn).
    ///
    /// # Parameters:
    /// - `key`: the key (its `id` is ignored).
    ///
    /// # Returns
    /// The stored key.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn insert_passkey(&self, key: Passkey) -> impl Future<Output = Result<Passkey, StorageError>> + Send;

    /// Deletes every passkey of a user.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    ///
    /// # Returns
    /// How many were deleted.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn delete_passkeys(&self, user: u64) -> impl Future<Output = Result<u64, StorageError>> + Send;

    // ----- attempt limits

    /// Reads a limit counter.
    ///
    /// # Parameters:
    /// - `key`: [`Limit::key`].
    ///
    /// # Returns
    /// The counter (default when absent).
    ///
    /// # Errors
    /// When the store is unavailable; callers then refuse the attempt.
    fn counter(&self, key: &str) -> impl Future<Output = Result<Counter, StorageError>> + Send;

    /// Counts one attempt, atomically ([`Counter::hit`] under the store's
    /// lock or in one statement).
    ///
    /// # Parameters:
    /// - `key`: [`Limit::key`].
    /// - `limit`: the limit.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The counter after the hit.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn hit(&self, key: &str, limit: &Limit, now: u64) -> impl Future<Output = Result<Counter, StorageError>> + Send;

    /// Forgets a counter (after a password change).
    ///
    /// # Parameters:
    /// - `key`: [`Limit::key`].
    ///
    /// # Errors
    /// When the store is unavailable.
    fn clear_counter(&self, key: &str) -> impl Future<Output = Result<(), StorageError>> + Send;
}

/// An account as sign-in sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInAccount {
    pub id: u64,
    pub login: String,
    /// A person (not an organization or bot), not suspended, not spammy.
    pub can_sign_in: bool,
    /// Verified addresses only: reset and security mail go nowhere else.
    pub verified_emails: Vec<String>,
}

/// The accounts sign-in reads (the users domain in the application).
pub trait SignInAccounts: Send + Sync {
    /// The account a sign-in form names: a login (case-insensitive), or,
    /// when the value contains `@`, a verified email address.
    ///
    /// # Parameters:
    /// - `login_or_email`: the submitted value.
    ///
    /// # Returns
    /// The account, if any.
    ///
    /// # Errors
    /// When the directory is unavailable.
    fn find_for_sign_in(&self, login_or_email: &str) -> impl Future<Output = Result<Option<SignInAccount>, StorageError>> + Send;

    /// The account with a verified email address, for password reset.
    ///
    /// # Parameters:
    /// - `email`: the submitted address.
    ///
    /// # Returns
    /// The account, if a verified address matches (case-insensitively).
    ///
    /// # Errors
    /// When the directory is unavailable.
    fn find_by_verified_email(&self, email: &str) -> impl Future<Output = Result<Option<SignInAccount>, StorageError>> + Send;

    /// An account by id.
    ///
    /// # Parameters:
    /// - `id`: the user id.
    ///
    /// # Returns
    /// The account, if any.
    ///
    /// # Errors
    /// When the directory is unavailable.
    fn account(&self, id: u64) -> impl Future<Output = Result<Option<SignInAccount>, StorageError>> + Send;
}

/// What a credential revocation removed in other domains.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Revoked {
    /// Personal access tokens, OAuth and app user tokens.
    pub tokens: u64,
    /// OAuth authorizations (and their refresh tokens).
    pub oauth_grants: u64,
    /// SSH authentication and signing keys.
    pub ssh_keys: u64,
}

/// Revokes the credentials other domains hold for a user (tokens, OAuth
/// grants, SSH keys). Called on password reset.
pub trait CredentialRevoker: Send + Sync {
    /// Revokes everything for `user`.
    ///
    /// # Parameters:
    /// - `user`: the user id.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// What was removed.
    ///
    /// # Errors
    /// When any domain could not revoke; the reset then fails and the
    /// password is not changed.
    fn revoke_all(&self, user: u64, now: u64) -> impl Future<Output = Result<Revoked, StorageError>> + Send;
}

/// A message to send.
#[derive(Clone, PartialEq, Eq)]
pub struct Mail {
    /// The recipient address.
    pub to: String,
    /// The subject line.
    pub subject: String,
    /// Plain text body. May hold a one-time link; never logged.
    pub body: String,
    /// HTML body, sent as the `multipart/alternative` HTML part. Never logged.
    pub html: Option<String>,
    /// The template's name (`account/new_password`), for logs.
    pub template: &'static str,
}

impl std::fmt::Debug for Mail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mail").field("template", &self.template).field("subject", &self.subject).finish_non_exhaustive()
    }
}

/// Outgoing mail.
pub trait Mailer: Send + Sync {
    /// Sends one message.
    ///
    /// # Parameters:
    /// - `mail`: the message.
    ///
    /// # Errors
    /// When the message could not be handed over.
    fn send(&self, mail: Mail) -> impl Future<Output = Result<(), StorageError>> + Send;
}

/// Passwords known to be weak or breached (legacy `compromised_passwords`).
pub trait WeakPasswords: Send + Sync {
    /// Whether the password is on the list.
    ///
    /// # Parameters:
    /// - `password`: the candidate.
    ///
    /// # Returns
    /// `true` when listed.
    fn contains(&self, password: &str) -> bool;
}
