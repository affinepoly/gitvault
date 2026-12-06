//! Errors (fundamental 04): one closed enum with `kind()`.

use std::fmt;

use gitvault_core::{ErrorKind, StorageError};

/// One failed validation, shaped like an ActiveRecord error: the attribute
/// (already humanized, `"Title"`, `"Settings"`, or empty for `:base`) and the
/// legacy message. [`ValidationError::full_message`] is what legacy's
/// `errors.full_messages` returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError {
    pub attribute: &'static str,
    pub message: String,
}

impl ValidationError {
    pub fn new(attribute: &'static str, message: impl Into<String>) -> Self {
        Self { attribute, message: message.into() }
    }

    /// An error on `:base`: its full message is the message itself.
    pub fn base(message: impl Into<String>) -> Self {
        Self::new("", message)
    }

    /// `ActiveModel::Errors#full_message`: `"#{Attr} #{message}"`, or the
    /// message alone for `:base`.
    pub fn full_message(&self) -> String {
        if self.attribute.is_empty() {
            self.message.clone()
        } else {
            format!("{} {}", self.attribute, self.message)
        }
    }
}

/// `Array#to_sentence` over the full messages (legacy API errors use it:
/// `invalid.record.errors.full_messages.to_sentence`).
pub fn to_sentence(errors: &[ValidationError]) -> String {
    let msgs: Vec<String> = errors.iter().map(ValidationError::full_message).collect();
    match msgs.len() {
        0 => String::new(),
        1 => msgs[0].clone(),
        2 => format!("{} and {}", msgs[0], msgs[1]),
        n => format!("{}, and {}", msgs[..n - 1].join(", "), msgs[n - 1]),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectError {
    /// Input failed validation; never empty.
    Invalid(Vec<ValidationError>),
    /// No such project, field, item or view.
    NotFound,
    /// The issue or pull request is already an item of the project
    /// (`Api::ProjectsV2::Helpers::CONTENT_ALREADY_EXISTS`).
    ContentAlreadyExists,
    /// The item is archived (`projects_v2.rb:760`).
    ItemArchived,
    /// Views cannot be created on a closed project (`helpers.rb:759`).
    ProjectClosed,
    Storage(StorageError),
}

impl ProjectError {
    pub fn invalid(attribute: &'static str, message: impl Into<String>) -> Self {
        Self::Invalid(vec![ValidationError::new(attribute, message)])
    }

    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Invalid(_) | Self::ContentAlreadyExists | Self::ItemArchived | Self::ProjectClosed => {
                ErrorKind::Client
            }
            Self::NotFound => ErrorKind::NotFound,
            Self::Storage(StorageError::Conflict { .. }) => ErrorKind::Conflict,
            Self::Storage(StorageError::Deadlock | StorageError::Unavailable) => ErrorKind::Retryable,
            Self::Storage(StorageError::Other(_)) => ErrorKind::Internal,
        }
    }

    /// The validation errors, if this is `Invalid`.
    pub fn validation(&self) -> &[ValidationError] {
        match self {
            Self::Invalid(v) => v,
            _ => &[],
        }
    }
}

impl From<StorageError> for ProjectError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(v) => write!(f, "{}", to_sentence(v)),
            Self::NotFound => f.write_str("not found"),
            Self::ContentAlreadyExists => f.write_str("Content already exists in this project"),
            Self::ItemArchived => f.write_str("This item is archived and cannot be updated"),
            Self::ProjectClosed => f.write_str("Cannot create view for closed project"),
            Self::Storage(e) => write!(f, "storage: {e:?}"),
        }
    }
}

impl std::error::Error for ProjectError {}
