//! The one domain error: a rule that refused a change, with the legacy
//! message (`Environment::EnvironmentError`, `errors.full_messages`).

use std::fmt;

/// A refused change. The endpoints answer 422 with the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvironmentError {
    message: String,
}

impl EnvironmentError {
    /// A refusal with its message.
    ///
    /// # Parameters:
    /// - `message`: the legacy message, as the client sees it.
    ///
    /// # Returns
    /// The error.
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }

    /// The message for the response body.
    ///
    /// # Returns
    /// The legacy message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for EnvironmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EnvironmentError {}
