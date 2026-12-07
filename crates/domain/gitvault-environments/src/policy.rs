//! Deployment branch and tag policy names (`gate_branch_policy.rb`).

use crate::model::{BranchPolicy, PROTECTED_TAG_PREFIX};
use crate::EnvironmentError;

/// The longest pattern in bytes (`bytesize: { maximum: 1024 }`).
pub const MAX_NAME_BYTES: usize = 1024;

/// A policy pattern being created or renamed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyName {
    /// The pattern as given (no prefix).
    name: String,
    is_tag: bool,
}

impl PolicyName {
    /// A pattern of the given kind.
    ///
    /// # Parameters:
    /// - `name`: the pattern from the request.
    /// - `is_tag`: whether it targets tags (`type: "tag"`).
    ///
    /// # Returns
    /// The pattern.
    pub fn new(name: &str, is_tag: bool) -> Self {
        Self { name: name.to_owned(), is_tag }
    }

    /// The column value: the tag prefix in front of a tag pattern.
    ///
    /// # Returns
    /// The stored name.
    pub fn stored(&self) -> String {
        if self.is_tag {
            format!("{PROTECTED_TAG_PREFIX}{}", self.name)
        } else {
            self.name.clone()
        }
    }

    /// The model validations, in their order (presence, uniqueness per
    /// kind, size, format), joined like `full_messages.to_sentence`.
    ///
    /// # Parameters:
    /// - `existing`: the gate's other policies (the one being renamed
    ///   excluded).
    ///
    /// # Returns
    /// Nothing when the pattern is valid.
    ///
    /// # Errors
    /// Every failed validation, in one message.
    pub fn validate(&self, existing: &[BranchPolicy]) -> Result<(), EnvironmentError> {
        let mut errors: Vec<String> = Vec::new();
        if self.name.trim().is_empty() {
            errors.push("Name can't be blank".into());
        }
        let stored = self.stored();
        if existing.iter().any(|p| p.is_tag() == self.is_tag && p.stored_name == stored) {
            errors.push(if self.is_tag {
                format!("Name tag pattern already exist: {}", self.name)
            } else {
                format!("Name branch pattern already exists: {}", self.name)
            });
        }
        if self.name.len() > MAX_NAME_BYTES {
            errors.push(format!("Name is too long (maximum is {} characters)", MAX_NAME_BYTES / 4));
        }
        if !self.name.is_empty() && !Self::valid_rule(&self.name) {
            errors.push("Name is invalid".into());
        }
        match errors.pop() {
            None => Ok(()),
            Some(last) if errors.is_empty() => Err(EnvironmentError::new(last)),
            // `Array#to_sentence`: "a and b", "a, b, and c".
            Some(last) if errors.len() == 1 => Err(EnvironmentError::new(format!("{} and {last}", errors[0]))),
            Some(last) => Err(EnvironmentError::new(format!("{}, and {last}", errors.join(", ")))),
        }
    }

    /// `VALID_RULE` (from `protected_branch.rb`), on bytes: components of
    /// one or more bytes that are not controls, whitespace, `\`, `:`, `^`,
    /// `~` or `/`, joined by single slashes.
    fn valid_rule(name: &str) -> bool {
        let component_byte = |b: u8| !(b <= 0x1f || matches!(b, b' ' | b'\\' | b':' | b'^' | b'~' | b'/'));
        name.split('/').all(|part| !part.is_empty() && part.bytes().all(component_byte))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(id: u64, stored: &str) -> BranchPolicy {
        BranchPolicy { id, stored_name: stored.into(), created_at: 0, updated_at: 0 }
    }

    #[test]
    fn patterns_follow_the_ref_rule() {
        assert!(PolicyName::new("release/*", false).validate(&[]).is_ok());
        assert!(PolicyName::new("v*.*.*", true).validate(&[]).is_ok());
        assert!(PolicyName::new("ünïcode", false).validate(&[]).is_ok());
        for bad in ["a b", "a//b", "/a", "a/", "a:b", "a^b", "a~b", "a\\b", "a\tb"] {
            assert_eq!(PolicyName::new(bad, false).validate(&[]).unwrap_err().message(), "Name is invalid", "{bad:?}");
        }
        assert_eq!(PolicyName::new("", false).validate(&[]).unwrap_err().message(), "Name can't be blank");
    }

    #[test]
    fn uniqueness_is_per_kind() {
        let existing = [policy(1, "main"), policy(2, "refs/tags/gh/v1")];
        assert_eq!(
            PolicyName::new("main", false).validate(&existing).unwrap_err().message(),
            "Name branch pattern already exists: main"
        );
        assert!(PolicyName::new("main", true).validate(&existing).is_ok());
        assert_eq!(PolicyName::new("v1", true).validate(&existing).unwrap_err().message(), "Name tag pattern already exist: v1");
        assert_eq!(PolicyName::new("v1", true).stored(), "refs/tags/gh/v1");
    }

    #[test]
    fn several_failures_make_one_sentence() {
        let long = "a ".repeat(600);
        assert_eq!(
            PolicyName::new(&long, false).validate(&[]).unwrap_err().message(),
            "Name is too long (maximum is 256 characters) and Name is invalid"
        );
    }
}
