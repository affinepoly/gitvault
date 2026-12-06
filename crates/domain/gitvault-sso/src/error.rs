//! The crate's closed error enum (fundamental 04).

use gitvault_core::{ErrorKind, StorageError};
use gitvault_orgs::OrgError;

use crate::ids::{Guid, ProviderTarget};
use crate::provider::SettingsError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SsoError {
    /// SAML provider settings failed validation; never empty.
    InvalidSettings(Vec<SettingsError>),
    /// The target has no SAML provider.
    ProviderNotFound(ProviderTarget),
    /// No identity with this GUID under the provider.
    IdentityNotFound(Guid),
    /// No group with this GUID under the provider.
    GroupNotFound(Guid),
    /// An identity or group failed validation. Full messages, in legacy order.
    Invalid(Vec<String>),
    Orgs(OrgError),
    Storage(StorageError),
}

impl SsoError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::InvalidSettings(_) | Self::Invalid(_) => ErrorKind::Client,
            Self::ProviderNotFound(_) | Self::IdentityNotFound(_) | Self::GroupNotFound(_) => ErrorKind::NotFound,
            Self::Orgs(e) => e.kind(),
            Self::Storage(StorageError::Conflict { .. }) => ErrorKind::Conflict,
            Self::Storage(StorageError::Deadlock | StorageError::Unavailable) => ErrorKind::Retryable,
            Self::Storage(StorageError::Other(_)) => ErrorKind::Internal,
        }
    }
}

impl From<StorageError> for SsoError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl From<OrgError> for SsoError {
    fn from(e: OrgError) -> Self {
        match e {
            OrgError::Storage(s) => Self::Storage(s),
            other => Self::Orgs(other),
        }
    }
}
