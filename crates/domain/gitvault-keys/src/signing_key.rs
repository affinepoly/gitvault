//! SSH signing keys (`GitSigningSshPublicKey`,
//! `packages/authentication/app/models/git_signing_ssh_public_key.rb`).

use crate::UnixTime;

/// A `git_signing_ssh_public_keys` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SigningKey {
    pub id: u64,
    pub user_id: u64,
    pub title: Option<String>,
    pub key: String,
    pub fingerprint_sha256: String,
    pub created_at: UnixTime,
    pub updated_at: UnixTime,
}

impl SigningKey {
    /// `title`: a blank title shows the first 26 characters of the key.
    pub fn title(&self) -> String {
        crate::validate::display_title(self.title.as_deref(), &self.key)
    }

    pub fn fingerprint(&self) -> String {
        format!("SHA256:{}", self.fingerprint_sha256)
    }
}

/// `VALID_DESTROY_REASONS` (git_signing_ssh_public_key.rb:45-51).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigningDestroyReason {
    RemovedByUser,
    RemovedByStaff,
}

impl SigningDestroyReason {
    pub fn explanation(self) -> &'static str {
        match self {
            SigningDestroyReason::RemovedByUser => "Deleted by the user",
            SigningDestroyReason::RemovedByStaff => "Deleted by GitVault",
        }
    }
}
