//! Error model for this crate (fundamental 04): one closed enum, each variant
//! with a fixed `ErrorKind`.

use gitvault_core::{ErrorKind, StorageError};

use crate::ids::{BusinessId, OrgId, TeamId, UserId};

/// A team validation failure. Legacy collects these with `errors.add`; the
/// validators here return every failure, in legacy order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TeamValidationError {
    /// `validates_presence_of :name` (team.rb:185).
    NameBlank,
    /// `length: { maximum: MAX_TEAM_NAME_LENGTH }` (team.rb:44, :189).
    NameTooLong,
    /// `unicode3: true` (team.rb:188): characters outside the BMP.
    NameNotUnicode3,
    /// "must be unique for this org", case-insensitive (team.rb:2569).
    NameTaken,
    /// "must be unique for this org", case-sensitive (team.rb:2570).
    SlugTaken,
    /// "must be a member of the same org" (team.rb:2574-2578).
    ParentInOtherOrg,
    /// "can't be a child of the current team" (team.rb:2581-2589).
    ParentCycle,
    /// "can't be a secret team" (team.rb:2592-2596).
    ParentSecret,
    /// "can't have team sync enabled" (team.rb:2598-2602).
    ParentExternallyManaged,
    /// "can't be enterprise team managed" (team.rb:2604-2608).
    ParentEnterpriseManaged,
    /// "can't be secret for a child team" (team.rb:2613).
    SecretChild,
    /// "can't be secret for a parent team" (team.rb:2614).
    SecretParent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrgError {
    /// Team failed validation; never empty.
    InvalidTeam(Vec<TeamValidationError>),
    /// Enterprise slug fails `SLUG_REGEX` or length (business.rb:94-101, :535-539).
    InvalidBusinessSlug,
    /// Enterprise slug is in `DeniedBusinessSlugs` (business.rb:5110-5121).
    ReservedBusinessSlug,
    /// Enterprise slug already used, case-insensitive (business.rb:540-548).
    BusinessSlugTaken,
    /// No free enterprise slug after 11 attempts; legacy returns "" (business.rb:4836).
    NoUniqueBusinessSlug,
    /// Legacy `NoAdminsError`: the last owner would be removed or demoted
    /// (organization.rb:663-675, business.rb:5173-5177).
    LastOwner {
        user: UserId,
    },
    /// Legacy `CannotConvertNonMemberToCollaboratorError` (organization.rb:1105).
    NotAMember {
        user: UserId,
    },
    OrgNotFound(OrgId),
    TeamNotFound(TeamId),
    BusinessNotFound(BusinessId),
    Storage(StorageError),
}

impl OrgError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::InvalidTeam(_)
            | Self::InvalidBusinessSlug
            | Self::ReservedBusinessSlug
            | Self::NotAMember { .. } => ErrorKind::Client,
            Self::BusinessSlugTaken | Self::NoUniqueBusinessSlug | Self::LastOwner { .. } => {
                ErrorKind::Conflict
            }
            Self::OrgNotFound(_) | Self::TeamNotFound(_) | Self::BusinessNotFound(_) => {
                ErrorKind::NotFound
            }
            Self::Storage(StorageError::Conflict { .. }) => ErrorKind::Conflict,
            Self::Storage(StorageError::Deadlock | StorageError::Unavailable) => {
                ErrorKind::Retryable
            }
            Self::Storage(StorageError::Other(_)) => ErrorKind::Internal,
        }
    }
}

impl From<StorageError> for OrgError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}
