//! Password rules for new passwords (legacy `password_dependency.rb`):
//! at least 15 characters, or at least 8 with a number and a lowercase
//! letter; at most 72; not built around the login; not on a list of
//! commonly used or breached passwords. Messages are legacy's, prefixed
//! with "Password " as the legacy full messages are.

use crate::ports::WeakPasswords;

/// The rules and their limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasswordPolicy {
    /// Minimum length for passwords shorter than the passphrase length.
    pub min_length: usize,
    /// Maximum length in characters.
    pub max_length: usize,
    /// From this length on, the character-class rules do not apply.
    pub passphrase_length: usize,
}

impl Default for PasswordPolicy {
    /// Legacy's rules, with the documented minimum of 8.
    fn default() -> Self {
        Self { min_length: 8, max_length: 72, passphrase_length: 15 }
    }
}

impl PasswordPolicy {
    /// Checks a new password.
    ///
    /// # Parameters:
    /// - `password`: the candidate.
    /// - `confirmation`: the repeated entry, when the form has one.
    /// - `login`: the account's login.
    /// - `weak`: the weak-password list.
    ///
    /// # Returns
    /// Every failed rule's message; empty when the password is acceptable.
    pub fn check(&self, password: &str, confirmation: Option<&str>, login: &str, weak: &impl WeakPasswords) -> Vec<String> {
        let mut errors = Vec::new();
        let len = password.chars().count();
        if len > self.max_length {
            errors.push(format!("Password is too long (maximum is {} characters)", self.max_length));
        }
        if len < self.passphrase_length {
            if len < self.min_length {
                errors.push(format!("Password is too short (minimum is {} characters)", self.min_length));
            }
            if !password.chars().any(|c| c.is_lowercase()) {
                errors.push("Password needs at least 1 lowercase letter".into());
            }
            if !password.chars().any(|c| c.is_ascii_digit()) {
                errors.push("Password needs at least 1 number".into());
            }
        }
        if !login.is_empty() {
            let rest = password.to_lowercase().replace(&login.to_lowercase(), "");
            if rest.chars().count() <= 3 {
                errors.push("Password cannot include your login".into());
            }
        }
        if confirmation.is_some_and(|c| c != password) {
            errors.push("Password confirmation doesn't match the password".into());
        }
        if errors.is_empty() && weak.contains(password) {
            errors.push("Password is in a list of passwords commonly used on other websites".into());
        }
        errors
    }

    /// The strength hint under password fields
    /// (`password_strength_sentence`).
    ///
    /// # Returns
    /// "Make sure it's at least 15 characters OR at least 8 characters
    /// including a number and a lowercase letter."
    pub fn hint(&self) -> String {
        format!(
            "Make sure it's at least {} characters OR at least {} characters including a number and a lowercase letter.",
            self.passphrase_length, self.min_length
        )
    }
}

/// A small built-in list of the most common passwords, compared
/// case-insensitively, until a breached-password corpus adapter exists.
#[derive(Clone, Debug, Default)]
pub struct CommonPasswords;

impl CommonPasswords {
    const LIST: &'static [&'static str] = &[
        "password1", "password12", "password123", "password1234", "passw0rd1", "qwerty123", "qwerty1234",
        "abc12345", "abcd1234", "1q2w3e4r", "1qaz2wsx", "iloveyou1", "welcome1", "welcome123", "letmein1",
        "monkey123", "dragon123", "sunshine1", "princess1", "football1", "baseball1", "master123", "admin123",
        "changeme1", "trustno1", "superman1", "starwars1", "zaq12wsx", "qazwsx123", "123qweasd", "a1b2c3d4",
        "p4ssw0rd", "secret123", "test1234", "hello123", "computer1", "michael1", "jordan23", "whatever1",
        "password1!", "correcthorsebatterystaple",
    ];
}

impl WeakPasswords for CommonPasswords {
    fn contains(&self, password: &str) -> bool {
        let p = password.to_lowercase();
        Self::LIST.contains(&p.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(pw: &str) -> Vec<String> {
        PasswordPolicy::default().check(pw, None, "octo", &CommonPasswords)
    }

    #[test]
    fn legacy_rules() {
        assert!(check("abcdefg1").is_empty());
        assert_eq!(check("abc1"), vec!["Password is too short (minimum is 8 characters)"]);
        assert_eq!(check("ABCDEFG1"), vec!["Password needs at least 1 lowercase letter"]);
        assert_eq!(check("abcdefgh"), vec!["Password needs at least 1 number"]);
        // Passphrases skip the class rules.
        assert!(check("ABCDEFGHIJKLMNOP").is_empty());
        assert_eq!(check(&"a1".repeat(40)), vec!["Password is too long (maximum is 72 characters)"]);
        assert_eq!(check("octo1abc"), Vec::<String>::new());
        assert_eq!(check("OCTOocto1"), vec!["Password cannot include your login"]);
        assert_eq!(check("Password123"), vec!["Password is in a list of passwords commonly used on other websites"]);
        assert_eq!(
            PasswordPolicy::default().check("abcdefg1", Some("abcdefg2"), "octo", &CommonPasswords),
            vec!["Password confirmation doesn't match the password"]
        );
    }

    #[test]
    fn hint_names_both_rules() {
        assert!(PasswordPolicy::default().hint().contains("at least 15 characters OR at least 8"));
    }
}
