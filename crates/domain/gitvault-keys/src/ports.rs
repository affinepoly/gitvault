//! Storage and lookup ports. Every method returns `impl Future + Send`.

use std::future::Future;

use gitvault_core::StorageError;

use crate::gpg::GpgKey;
use crate::public_key::{PublicKey, UnverifyReason};
use crate::signing_key::SigningKey;
use crate::UnixTime;

/// A page of rows in id order, with the total for pagination headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: u64,
}

/// `public_keys`: user keys and deploy keys share the table and its unique
/// fingerprint index.
pub trait PublicKeyStore: Send + Sync {
    /// The user's keys by id (`current_user.public_keys.order(:id)`), or only
    /// the verified ones (`user.verified_keys`).
    fn list_for_user(
        &self,
        user_id: u64,
        verified_only: bool,
        offset: u64,
        limit: u64,
    ) -> impl Future<Output = Result<Page<PublicKey>, StorageError>> + Send;

    /// `PublicKey.find_by(user_id:, id:)`.
    fn get_for_user(&self, user_id: u64, id: u64) -> impl Future<Output = Result<Option<PublicKey>, StorageError>> + Send;

    /// Any row (user or deploy key) with the fingerprint.
    fn find_by_fingerprint<'a>(
        &'a self,
        fingerprint_sha256: &'a str,
    ) -> impl Future<Output = Result<Option<PublicKey>, StorageError>> + Send + 'a;

    /// Inserts and assigns the id. A fingerprint already present is
    /// `StorageError::Conflict` (legacy `RecordNotUnique`).
    fn insert(&self, key: PublicKey) -> impl Future<Output = Result<PublicKey, StorageError>> + Send;

    fn delete(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send;

    /// `access!`: sets `accessed_at` unless it is within the throttling
    /// period (the store applies the threshold in the same statement).
    fn record_access(&self, id: u64, at: UnixTime) -> impl Future<Output = Result<(), StorageError>> + Send;

    fn unverify(&self, id: u64, reason: UnverifyReason) -> impl Future<Output = Result<(), StorageError>> + Send;
}

/// `git_signing_ssh_public_keys`.
pub trait SigningKeyStore: Send + Sync {
    fn list_for_user(
        &self,
        user_id: u64,
        offset: u64,
        limit: u64,
    ) -> impl Future<Output = Result<Page<SigningKey>, StorageError>> + Send;

    fn get_for_user(&self, user_id: u64, id: u64) -> impl Future<Output = Result<Option<SigningKey>, StorageError>> + Send;

    fn find_by_fingerprint<'a>(
        &'a self,
        fingerprint_sha256: &'a str,
    ) -> impl Future<Output = Result<Option<SigningKey>, StorageError>> + Send + 'a;

    fn insert(&self, key: SigningKey) -> impl Future<Output = Result<SigningKey, StorageError>> + Send;

    fn delete(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send;
}

/// `gpg_keys` and `gpg_key_emails`.
pub trait GpgKeyStore: Send + Sync {
    /// The user's primary keys with subkeys (`primary_keys.with_subkeys`).
    fn list_primary_for_user(
        &self,
        user_id: u64,
        offset: u64,
        limit: u64,
    ) -> impl Future<Output = Result<Page<(GpgKey, Vec<GpgKey>)>, StorageError>> + Send;

    /// Any key by id, primary or subkey, of any user, with its subkeys.
    fn get(&self, id: u64) -> impl Future<Output = Result<Option<(GpgKey, Vec<GpgKey>)>, StorageError>> + Send;

    /// The user's keys (primary or subkeys) with one of the binary key ids.
    fn find_by_key_ids<'a>(
        &'a self,
        user_id: u64,
        key_ids: &'a [Vec<u8>],
    ) -> impl Future<Output = Result<Vec<GpgKey>, StorageError>> + Send + 'a;

    /// Whether the user has a key with this public key packet.
    fn has_public_key<'a>(
        &'a self,
        user_id: u64,
        public_key: &'a [u8],
    ) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;

    /// Inserts a primary key with its emails and subkeys in one transaction.
    fn insert(
        &self,
        primary: GpgKey,
        subkeys: Vec<GpgKey>,
    ) -> impl Future<Output = Result<(GpgKey, Vec<GpgKey>), StorageError>> + Send;

    /// Deletes a key and its subkeys.
    fn delete(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send;
}

/// What the key rules need about accounts and emails (owned by the users
/// domain).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: u64,
    /// A `User` (not an organization or bot).
    pub is_user: bool,
    pub is_bot: bool,
    pub spammy: bool,
    /// `user_email_state == "verified"`.
    pub email_verified: bool,
    /// `ApplicationMailer::Helpers.user_email(user)` is present.
    pub has_email: bool,
}

/// A `user_emails` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserEmail {
    pub id: u64,
    pub user_id: u64,
    pub email: String,
    pub verified: bool,
}

pub trait UserDirectory: Send + Sync {
    fn account(&self, id: u64) -> impl Future<Output = Result<Option<Account>, StorageError>> + Send;

    fn emails(&self, user_id: u64) -> impl Future<Output = Result<Vec<UserEmail>, StorageError>> + Send;

    fn user_email(&self, id: u64) -> impl Future<Output = Result<Option<UserEmail>, StorageError>> + Send;

    /// `User.find_by_emails_with_business`: the account per lowercased email.
    fn find_by_emails<'a>(
        &'a self,
        business: Option<u64>,
        emails: &'a [String],
    ) -> impl Future<Output = Result<Vec<(String, Account)>, StorageError>> + Send + 'a;

    /// `StealthEmail#legacy_email`.
    fn legacy_stealth_email(&self, user_id: u64) -> impl Future<Output = Result<String, StorageError>> + Send;

    /// `add_emu_shortcode_to_emails`; identity outside EMU enterprises.
    fn emu_email<'a>(&'a self, user_id: u64, email: &'a str) -> impl Future<Output = Result<String, StorageError>> + Send + 'a;
}

/// A verified commit remembered across requests (`authentic_commits`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthenticCommit {
    pub network_id: u64,
    pub oid: String,
    pub verified_at: Option<UnixTime>,
    pub push_id: Option<u64>,
    pub pusher_id: Option<u64>,
    pub pushed_at: Option<UnixTime>,
}

/// `AuthenticCommit` and `RepositoryNetwork::NetworkFamilies`.
pub trait AuthenticCommits: Send + Sync {
    fn find<'a>(
        &'a self,
        network_ids: &'a [u64],
        oids: &'a [String],
    ) -> impl Future<Output = Result<Vec<AuthenticCommit>, StorageError>> + Send + 'a;

    /// Network family ids per network; `None` when the family is invalid
    /// (legacy then checks only the commit's own network).
    fn family_ids(&self, network_id: u64) -> impl Future<Output = Option<Vec<u64>>> + Send;

    fn upsert(&self, rows: Vec<AuthenticCommit>) -> impl Future<Output = Result<(), StorageError>> + Send;
}
