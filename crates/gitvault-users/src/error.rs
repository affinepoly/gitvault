//! Closed error enums for the users domain (fundamental 04).
//!
//! Validation errors carry the legacy attribute-relative message via `message()`
//! (the text Rails stores in `errors[:attr]`). `full_message()` adds the
//! attribute prefix the way `errors.full_messages` does.

use std::fmt;

use gitvault_core::{ErrorKind, StorageError};

use crate::login::LOGIN_MIN_LENGTH;

/// A login validation failure. Legacy: `packages/users/app/models/user.rb:250-266`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginError {
    /// `validates_presence_of :login` (user.rb:252). Rails default message.
    Blank,
    /// `validates_length_of` below `LOGIN_MIN_LENGTH` (user.rb:253, 360-362).
    TooShort,
    /// `validates_length_of` above the maximum (user.rb:253, 363-365).
    TooLong { max: usize },
    /// `LOGIN_VALIDATION_MESSAGE` (user.rb:73, 257).
    InvalidFormat,
    /// `LOGIN_VALIDATION_MESSAGE_FOR_EMUS` (user.rb:87, 259).
    InvalidEnterpriseManagedFormat,
    /// Bot / programmatic-access bot login without a slug (`packages/apps/app/models/botable.rb:229-234`).
    InvalidBotFormat,
    /// `:restricted_login_keyword` (user.rb:2027-2028).
    ReservedKeyword { display_login: String },
    /// `:login_unavailable` (user.rb:2029-2030).
    Unavailable { display_login: String },
    /// `NOT_UNIQUE_LOGIN_MESSAGE` (user.rb:77, 2041-2048).
    NotUnique,
}

impl LoginError {
    pub fn message(&self) -> String {
        match self {
            Self::Blank => "can't be blank".to_owned(),
            Self::TooShort => {
                let unit = if LOGIN_MIN_LENGTH == 1 { "character" } else { "characters" };
                format!("is too short (minimum is {LOGIN_MIN_LENGTH} {unit})")
            }
            Self::TooLong { max } => format!("is too long (maximum is {max} characters)"),
            Self::InvalidFormat => crate::login::LOGIN_VALIDATION_MESSAGE.to_owned(),
            Self::InvalidEnterpriseManagedFormat => crate::login::LOGIN_VALIDATION_MESSAGE_FOR_EMUS.to_owned(),
            Self::InvalidBotFormat => "is not in the correct format".to_owned(),
            Self::ReservedKeyword { display_login } => format!("'{display_login}' contains a reserved keyword"),
            Self::Unavailable { display_login } => format!("'{display_login}' is unavailable"),
            Self::NotUnique => crate::login::NOT_UNIQUE_LOGIN_MESSAGE.to_owned(),
        }
    }

    pub fn full_message(&self) -> String {
        format!("Login {}", self.message())
    }
}

/// An email address validation failure. Legacy: `packages/users/app/models/user_email.rb:63-83`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmailError {
    /// `must_end_with_tld_or_uuid` (user_email.rb:65, 666-669) and the format
    /// check (user_email.rb:69-71) share this message.
    DoesNotLookLikeEmail,
    /// `validates_length_of :email, within: 3..100` (user_email.rb:67).
    TooShort,
    TooLong,
    /// `cannot_create_duplicate_emails` (user_email.rb:581-583).
    Taken,
    /// `validates :email, unicode3: true` (user_email.rb:72; `lib/github/validations/unicode_3.rb:22`).
    NotUnicode3,
    /// `cannot_add_gitvault_stealth_emails` (user_email.rb:467-471).
    Stealth { email: String },
    /// `cannot_use_abusive_special_characters` (user_email.rb:308-312).
    InvalidSpecialCharacters,
}

impl EmailError {
    pub fn message(&self) -> String {
        match self {
            Self::DoesNotLookLikeEmail => "does not look like an email address".to_owned(),
            Self::TooShort => "is too short (minimum is 3 characters)".to_owned(),
            Self::TooLong => "is too long (maximum is 100 characters)".to_owned(),
            Self::Taken => "is taken".to_owned(),
            Self::NotUnicode3 => "doesn't accept 4-byte Unicode".to_owned(),
            Self::Stealth { email } => format!("cannot add {email} - use private email address toggle"),
            Self::InvalidSpecialCharacters => "has invalid special characters".to_owned(),
        }
    }

    pub fn full_message(&self) -> String {
        format!("Email {}", self.message())
    }
}

/// Violations of the email role and verification rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmailRuleError {
    /// `ensure_only_one_primary` (`packages/users/app/models/email_role.rb:61-68`).
    MultiplePrimary,
    /// `ensure_only_one_backup` (email_role.rb:71-78).
    MultipleBackup,
    /// `EmailRole::CannotDeleteLastPrimaryEmail` (email_role.rb:6, 84-89).
    CannotDeleteLastPrimaryEmail,
    /// The email does not belong to the user.
    NotOwned,
}

impl EmailRuleError {
    pub fn message(&self) -> &'static str {
        match self {
            Self::MultiplePrimary => "Cannot assign multiple primary emails",
            Self::MultipleBackup => "Cannot assign multiple backup emails",
            // Legacy raises the bare class, so its message is the class name.
            Self::CannotDeleteLastPrimaryEmail => "EmailRole::CannotDeleteLastPrimaryEmail",
            Self::NotOwned => "email does not belong to this user",
        }
    }
}

/// Suspension refusals. Legacy: `packages/health/app/models/suspension/suspension_dependency.rb`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SuspensionError {
    /// suspension_dependency.rb:57.
    ReasonRequired,
    /// suspension_dependency.rb:187.
    UnsuspendReasonRequired,
    /// suspension_dependency.rb:60-64 (users; the business variant is not ported).
    Hammy,
}

impl SuspensionError {
    pub fn message(&self) -> &'static str {
        match self {
            Self::ReasonRequired => "You have to specify a reason for the suspension.",
            Self::UnsuspendReasonRequired => "You have to specify a reason for the unsuspension.",
            Self::Hammy => "Hammy users cannot be suspended. Please clear their hamminess first.",
        }
    }
}

/// The users service-level error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsersError {
    Login(Vec<LoginError>),
    Email(Vec<EmailError>),
    EmailRule(EmailRuleError),
    Suspension(SuspensionError),
    Storage(StorageError),
    NotFound,
}

impl UsersError {
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Login(_) | Self::Email(_) | Self::EmailRule(_) | Self::Suspension(_) => ErrorKind::Client,
            Self::Storage(StorageError::Conflict { .. }) => ErrorKind::Conflict,
            Self::Storage(StorageError::Deadlock | StorageError::Unavailable) => ErrorKind::Retryable,
            Self::Storage(StorageError::Other(_)) => ErrorKind::Internal,
            Self::NotFound => ErrorKind::NotFound,
        }
    }
}

impl From<StorageError> for UsersError {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}

impl From<EmailRuleError> for UsersError {
    fn from(e: EmailRuleError) -> Self {
        Self::EmailRule(e)
    }
}

impl From<SuspensionError> for UsersError {
    fn from(e: SuspensionError) -> Self {
        Self::Suspension(e)
    }
}

impl fmt::Display for UsersError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Login(errs) => {
                let msgs: Vec<String> = errs.iter().map(LoginError::full_message).collect();
                write!(f, "{}", msgs.join(", "))
            }
            Self::Email(errs) => {
                let msgs: Vec<String> = errs.iter().map(EmailError::full_message).collect();
                write!(f, "{}", msgs.join(", "))
            }
            Self::EmailRule(e) => f.write_str(e.message()),
            Self::Suspension(e) => f.write_str(e.message()),
            Self::Storage(e) => write!(f, "storage: {e:?}"),
            Self::NotFound => f.write_str("not found"),
        }
    }
}

impl std::error::Error for UsersError {}
