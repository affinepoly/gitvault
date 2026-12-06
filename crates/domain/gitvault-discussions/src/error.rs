//! Errors (fundamental 04): one closed enum with `kind()`.

use std::fmt;

use gitvault_core::{ErrorKind, StorageError};

/// One failed validation: the attribute and the legacy message text
/// (rendered by legacy as `"#{Attr} #{message}"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError {
    pub field: &'static str,
    pub message: String,
}

impl ValidationError {
    pub fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self { field, message: message.into() }
    }

    /// `ActiveModel::Errors#full_messages` style: `"Title can't be blank"`.
    pub fn full_message(&self) -> String {
        let human = self.field.replace('_', " ");
        let mut c = human.chars();
        let attr = match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => String::new(),
        };
        format!("{attr} {}", self.message)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiscussionError {
    /// Input failed validation; never empty.
    Invalid(Vec<ValidationError>),
    /// The actor may not perform the action.
    Forbidden,
    /// No such discussion, comment, category or poll.
    NotFound,
    Storage(StorageError),
}

impl DiscussionError {
    pub fn invalid(field: &'static str, message: impl Into<String>) -> Self {
        Self::Invalid(vec![ValidationError::new(field, message)])
    }

    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Invalid(_) => ErrorKind::Client,
            Self::Forbidden | Self::NotFound => ErrorKind::NotFound,
            Self::Storage(StorageError::Conflict { .. }) => ErrorKind::Conflict,
            Self::Storage(StorageError::Deadlock | StorageError::Unavailable) => ErrorKind::Retryable,
            Self::Storage(StorageError::Other(_)) => ErrorKind::Internal,
        }
    }

    pub fn validation(&self) -> &[ValidationError] {
        match self {
            Self::Invalid(v) => v,
            _ => &[],
        }
    }
}

impl From<StorageError> for DiscussionError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl From<gitvault_issues::IssueError> for DiscussionError {
    fn from(e: gitvault_issues::IssueError) -> Self {
        use gitvault_issues::IssueError as E;
        match e {
            E::Invalid(v) => Self::Invalid(v.into_iter().map(|e| ValidationError::new(e.field, e.message)).collect()),
            E::Forbidden => Self::Forbidden,
            E::NotFound => Self::NotFound,
            E::Storage(s) => Self::Storage(s),
        }
    }
}

impl fmt::Display for DiscussionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(v) => {
                let parts: Vec<String> = v.iter().map(ValidationError::full_message).collect();
                write!(f, "invalid: {}", parts.join(", "))
            }
            Self::Forbidden => f.write_str("forbidden"),
            Self::NotFound => f.write_str("not found"),
            Self::Storage(e) => write!(f, "storage: {e:?}"),
        }
    }
}

impl std::error::Error for DiscussionError {}

/// Collects validation errors.
#[derive(Default)]
pub(crate) struct Errors(Vec<ValidationError>);

impl Errors {
    pub(crate) fn add(&mut self, field: &'static str, message: impl Into<String>) {
        self.0.push(ValidationError::new(field, message));
    }
    pub(crate) fn finish(self) -> Result<(), DiscussionError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(DiscussionError::Invalid(self.0))
        }
    }
}
