//! Actions configuration variables: validation, limits, and scoping.
//!
//! Variables are stored in plaintext by Kredz's Varz service
//! (`lib/github/kredz_client/varz.rb`); Rails validates and forwards. Scoping
//! and visibility reuse the secrets vocabulary (`secrets::SecretOwner`,
//! `secrets::Visibility`), as legacy does (varz.rb:52-73).

use crate::error::ActionsError;
use crate::secrets::{valid_identifier, Visibility};

/// `VARIABLE_VALUE_MAX_SIZE` bytes (varz.rb:35).
pub const VARIABLE_VALUE_MAX_SIZE: usize = 48_000;
pub const VARIABLE_VALUE_MAX_SIZE_MESSAGE: &str = "Value is too large.";
/// `VARIABLE_KEY_VALUE_NOT_SET` (varz.rb:37).
pub const VARIABLE_KEY_VALUE_NOT_SET: &str = "Failed to add variable. The variable key and value are empty.";
/// `VARIABLE_KEY_MAX_SIZE` (varz.rb:38). Unlike secrets, legacy rejects `length > 300`.
pub const VARIABLE_KEY_MAX_SIZE: usize = 300;
pub const VARIABLE_KEY_MAX_SIZE_MESSAGE: &str = "Variable key maximum size is 300 characters.";
pub const VARIABLE_KEY_RESERVED_PREFIX: &str = "GITVAULT_";
pub const VARIABLE_KEY_RESERVED_PREFIX_MESSAGE: &str = "Variable names must not start with GITVAULT_.";
pub const VARIABLE_KEY_EMPTY_MESSAGE: &str = "Variable name cannot be empty.";
pub const VARIABLE_VALUE_EMPTY_MESSAGE: &str = "Variable value cannot be empty.";
pub const VARIABLE_KEY_VALID_CHAR_MESSAGE: &str = "Variable names can only contain alphanumeric characters ([a-z], [A-Z], [0-9]) or underscores (_). Spaces are not allowed. Must start with a letter ([a-z], [A-Z]) or underscores (_).";
pub const UNKNOWN_VISIBILITY_MESSAGE: &str = "Unknown visibility.";
/// Count limits (varz.rb:46-48).
pub const VARIABLE_ORG_MAX: usize = 1_000;
pub const VARIABLE_REPO_MAX: usize = 100;
pub const VARIABLE_ENV_MAX: usize = 100;
/// Paging (varz.rb:49-50).
pub const MAX_VARIABLES_PER_PAGE: usize = 30;
pub const DEFAULT_VARIABLES_PER_PAGE: usize = 10;

/// `Varz.validate_key` (varz.rb:449-464).
pub fn validate_key(key: Option<&str>) -> Result<(), ActionsError> {
    let key = match key {
        None | Some("") => return Err(ActionsError::invalid(VARIABLE_KEY_EMPTY_MESSAGE)),
        Some(k) => k,
    };
    if !valid_identifier(key) {
        return Err(ActionsError::invalid(VARIABLE_KEY_VALID_CHAR_MESSAGE));
    }
    if key.chars().count() > VARIABLE_KEY_MAX_SIZE {
        return Err(ActionsError::invalid(VARIABLE_KEY_MAX_SIZE_MESSAGE));
    }
    if key.to_ascii_uppercase().starts_with(VARIABLE_KEY_RESERVED_PREFIX) {
        return Err(ActionsError::invalid(VARIABLE_KEY_RESERVED_PREFIX_MESSAGE));
    }
    Ok(())
}

/// `Varz.validate_value` (varz.rb:467-476).
pub fn validate_value(value: Option<&str>) -> Result<(), ActionsError> {
    match value {
        None | Some("") => Err(ActionsError::invalid(VARIABLE_VALUE_EMPTY_MESSAGE)),
        Some(v) if v.len() > VARIABLE_VALUE_MAX_SIZE => Err(ActionsError::invalid(VARIABLE_VALUE_MAX_SIZE_MESSAGE)),
        Some(_) => Ok(()),
    }
}

/// `Varz.validate_visibility` (varz.rb:479-485).
pub fn validate_visibility(visibility: Option<&Visibility>) -> Result<(), ActionsError> {
    match visibility {
        Some(Visibility::All | Visibility::Private | Visibility::Selected(_)) => Ok(()),
        _ => Err(ActionsError::invalid(UNKNOWN_VISIBILITY_MESSAGE)),
    }
}

/// `validate_variable` / `validate_new_variable` (varz.rb:488-510).
pub fn validate_new_variable(key: Option<&str>, value: Option<&str>) -> Result<(), ActionsError> {
    validate_key(key)?;
    validate_value(value)
}

/// `validate_new_org_variable` (varz.rb:519-526): visibility first.
pub fn validate_new_org_variable(key: Option<&str>, value: Option<&str>, visibility: Option<&Visibility>) -> Result<(), ActionsError> {
    validate_visibility(visibility)?;
    validate_new_variable(key, value)
}

/// `validate_update_request` (varz.rb:529-548): only provided fields are checked.
pub fn validate_update(key: Option<&str>, value: Option<&str>) -> Result<(), ActionsError> {
    if key.is_none() && value.is_none() {
        return Err(ActionsError::invalid(VARIABLE_KEY_VALUE_NOT_SET));
    }
    if key.is_some() {
        validate_key(key)?;
    }
    if value.is_some() {
        validate_value(value)?;
    }
    Ok(())
}

/// `validate_org_update_request` (varz.rb:560-588).
pub fn validate_org_update(
    key: Option<&str>,
    value: Option<&str>,
    visibility: Option<Option<&Visibility>>,
    selected_repository_ids_given: bool,
) -> Result<(), ActionsError> {
    if key.is_none() && value.is_none() && visibility.is_none() && !selected_repository_ids_given {
        return Err(ActionsError::invalid(VARIABLE_KEY_VALUE_NOT_SET));
    }
    if key.is_some() {
        validate_key(key)?;
    }
    if value.is_some() {
        validate_value(value)?;
    }
    if let Some(v) = visibility {
        validate_visibility(v)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_rules() {
        assert_eq!(validate_key(None).unwrap_err().message(), VARIABLE_KEY_EMPTY_MESSAGE);
        assert_eq!(validate_key(Some("a-b")).unwrap_err().message(), VARIABLE_KEY_VALID_CHAR_MESSAGE);
        assert!(validate_key(Some(&"A".repeat(300))).is_ok());
        assert_eq!(validate_key(Some(&"A".repeat(301))).unwrap_err().message(), VARIABLE_KEY_MAX_SIZE_MESSAGE);
        assert_eq!(validate_key(Some("GitVault_X")).unwrap_err().message(), VARIABLE_KEY_RESERVED_PREFIX_MESSAGE);
    }

    #[test]
    fn value_rules() {
        assert_eq!(validate_value(Some("")).unwrap_err().message(), VARIABLE_VALUE_EMPTY_MESSAGE);
        assert!(validate_value(Some(&"x".repeat(48_000))).is_ok());
        assert_eq!(validate_value(Some(&"x".repeat(48_001))).unwrap_err().message(), VARIABLE_VALUE_MAX_SIZE_MESSAGE);
    }

    #[test]
    fn updates() {
        assert_eq!(validate_update(None, None).unwrap_err().message(), VARIABLE_KEY_VALUE_NOT_SET);
        assert!(validate_update(None, Some("v")).is_ok());
        assert_eq!(validate_org_update(None, None, Some(None), false).unwrap_err().message(), UNKNOWN_VISIBILITY_MESSAGE);
        assert!(validate_org_update(None, None, None, true).is_ok());
        assert_eq!(
            validate_new_org_variable(Some("bad name"), Some("v"), None).unwrap_err().message(),
            UNKNOWN_VISIBILITY_MESSAGE
        );
    }
}
