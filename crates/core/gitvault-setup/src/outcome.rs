//! What each step did, and the errors a step can fail with.

use std::fmt;

use gitvault_core::StorageError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The thing did not exist and was created.
    Created,
    /// The thing existed but was brought in line (for example a missing
    /// email, or a role permission added or purged).
    Updated,
    /// Nothing to do.
    Unchanged,
    /// The step does not apply to this deployment (the reason says why).
    Skipped(&'static str),
}

impl Outcome {
    /// `true` for `Created` and `Updated`.
    pub fn changed(&self) -> bool {
        matches!(self, Self::Created | Self::Updated)
    }
}

/// One line of the setup report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepReport {
    pub step: String,
    pub outcome: Outcome,
    /// Human-readable detail. Never contains a secret.
    pub detail: String,
}

impl StepReport {
    pub fn new(step: impl Into<String>, outcome: Outcome, detail: impl Into<String>) -> Self {
        Self { step: step.into(), outcome, detail: detail.into() }
    }
}

impl fmt::Display for StepReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let o = match &self.outcome {
            Outcome::Created => "created".to_owned(),
            Outcome::Updated => "updated".to_owned(),
            Outcome::Unchanged => "unchanged".to_owned(),
            Outcome::Skipped(why) => format!("skipped ({why})"),
        };
        if self.detail.is_empty() {
            write!(f, "{}: {o}", self.step)
        } else {
            write!(f, "{}: {o} - {}", self.step, self.detail)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupError {
    /// A destructive or development-only action was refused (legacy `db:protect`).
    Refused(String),
    /// Existing data contradicts what setup must create (for example a user
    /// named `ghost` that is an organization). Setup does not overwrite it.
    Conflict(String),
    /// A schema file or schema.toml is invalid, or an applied migration was edited.
    Schema(String),
    /// The adapter cannot do what the step needs (a missing port capability).
    Unsupported(String),
    Storage(StorageError),
    Io(String),
    Invalid(String),
}

impl fmt::Display for SetupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(m) => write!(f, "refused: {m}"),
            Self::Conflict(m) => write!(f, "conflict: {m}"),
            Self::Schema(m) => write!(f, "schema: {m}"),
            Self::Unsupported(m) => write!(f, "unsupported: {m}"),
            Self::Storage(e) => write!(f, "storage: {e:?}"),
            Self::Io(m) => write!(f, "io: {m}"),
            Self::Invalid(m) => write!(f, "invalid: {m}"),
        }
    }
}

impl std::error::Error for SetupError {}

impl From<StorageError> for SetupError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl From<gitvault_orgs::OrgError> for SetupError {
    fn from(e: gitvault_orgs::OrgError) -> Self {
        match e {
            gitvault_orgs::OrgError::Storage(s) => Self::Storage(s),
            other => Self::Conflict(format!("{other:?}")),
        }
    }
}

impl From<std::io::Error> for SetupError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}
