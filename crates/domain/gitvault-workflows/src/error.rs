//! The one error type of the crate.

use std::fmt;

/// A workflow file, expression or input that cannot be used.
///
/// The message is safe to show to the person who wrote the workflow: it
/// names keys, positions and rules, never secret values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowError {
    message: String,
    line: Option<usize>,
    column: Option<usize>,
}

impl WorkflowError {
    /// An error with no position.
    ///
    /// # Parameters:
    /// - `message`: what is wrong.
    ///
    /// # Returns
    /// The error.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            line: None,
            column: None,
        }
    }

    /// An error at a position of the workflow file.
    ///
    /// # Parameters:
    /// - `line`: the 1-based line.
    /// - `column`: the 1-based column.
    /// - `message`: what is wrong.
    ///
    /// # Returns
    /// The error.
    pub fn at(line: usize, column: usize, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            line: Some(line),
            column: Some(column),
        }
    }

    /// The message, without the position.
    ///
    /// # Returns
    /// The message.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The 1-based line, when known.
    ///
    /// # Returns
    /// The line.
    pub fn line(&self) -> Option<usize> {
        self.line
    }

    /// The 1-based column, when known.
    ///
    /// # Returns
    /// The column.
    pub fn column(&self) -> Option<usize> {
        self.column
    }
}

impl fmt::Display for WorkflowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.line, self.column) {
            (Some(l), Some(c)) => write!(f, "(Line: {l}, Col: {c}): {}", self.message),
            _ => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for WorkflowError {}
