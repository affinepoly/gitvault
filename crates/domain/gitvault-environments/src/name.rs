//! Environment names (`environment.rb` validations and
//! `normalize_environment_name`).
//!
//! Legacy's API creates environments with `INSERT IGNORE`
//! (`Environment.create_for_repository`), which skips the model
//! validations; only the web UI applied them. Here every creation applies
//! them: names reach workflow expressions, URLs and logs, so quotes,
//! backslashes and control characters are refused everywhere.

use crate::EnvironmentError;

/// The longest name (`validates_length_of :name, maximum: 255`).
pub const MAX_NAME_LENGTH: usize = 255;

/// `INVALID_NAME_CHARS`.
const INVALID_NAME_CHARS: [char; 6] = ['\'', '"', '`', ',', ';', '\\'];

/// A validated environment name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvironmentName(String);

impl EnvironmentName {
    /// Ruby `String#strip`: ASCII whitespace and NUL at both ends.
    ///
    /// # Parameters:
    /// - `raw`: the name from the request path.
    ///
    /// # Returns
    /// The stripped name (legacy strips before every lookup too).
    pub fn strip(raw: &str) -> &str {
        raw.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0' || c == '\x0b')
    }

    /// Normalizes and validates a name for a new environment, in the order
    /// of the model validations; the first failure is the message
    /// (`errors.full_messages.first`).
    ///
    /// # Parameters:
    /// - `raw`: the name from the request path.
    ///
    /// # Returns
    /// The name.
    ///
    /// # Errors
    /// A blank name, `.`, `..` or `~`, more than 255 characters, or a
    /// non-printable or forbidden character.
    pub fn parse(raw: &str) -> Result<Self, EnvironmentError> {
        let name = Self::strip(raw);
        if name.is_empty() {
            return Err(EnvironmentError::new("Name can't be blank"));
        }
        if matches!(name, "." | ".." | "~") {
            return Err(EnvironmentError::new("Name must be other than \".\", \"..\", or \"~\""));
        }
        if name.chars().count() > MAX_NAME_LENGTH {
            return Err(EnvironmentError::new(format!("Name is too long (maximum is {MAX_NAME_LENGTH} characters)")));
        }
        let mut non_printable: Vec<char> = Vec::new();
        for c in name.chars().filter(|c| Self::non_printable(*c)) {
            if !non_printable.contains(&c) {
                non_printable.push(c);
            }
        }
        if !non_printable.is_empty() || name.contains(INVALID_NAME_CHARS) {
            let invalid = INVALID_NAME_CHARS.iter().map(|c| Self::inspect(*c)).collect::<Vec<_>>().join(", ");
            let listed = if non_printable.is_empty() {
                String::new()
            } else {
                format!(" ({})", non_printable.iter().map(|c| Self::inspect(*c)).collect::<Vec<_>>().join(", "))
            };
            return Err(EnvironmentError::new(format!(
                "Name must not contain non-printable characters{listed} or the characters {invalid}"
            )));
        }
        Ok(Self(name.to_owned()))
    }

    /// The name.
    ///
    /// # Returns
    /// The validated name.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name, owned.
    ///
    /// # Returns
    /// The validated name.
    pub fn into_string(self) -> String {
        self.0
    }

    /// Outside Onigmo's `[[:print:]]`: controls and the line and paragraph
    /// separators.
    fn non_printable(c: char) -> bool {
        c.is_control() || c == '\u{2028}' || c == '\u{2029}'
    }

    /// Ruby `String#inspect` of one character.
    fn inspect(c: char) -> String {
        let body = match c {
            '"' => "\\\"".to_owned(),
            '\\' => "\\\\".to_owned(),
            '\n' => "\\n".to_owned(),
            '\t' => "\\t".to_owned(),
            '\r' => "\\r".to_owned(),
            '\x0c' => "\\f".to_owned(),
            '\x0b' => "\\v".to_owned(),
            '\x07' => "\\a".to_owned(),
            '\x08' => "\\b".to_owned(),
            '\x1b' => "\\e".to_owned(),
            c if Self::non_printable(c) => format!("\\u{:04X}", c as u32),
            c => c.to_string(),
        };
        format!("\"{body}\"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(raw: &str) -> String {
        EnvironmentName::parse(raw).unwrap_err().message().to_owned()
    }

    #[test]
    fn names_are_stripped_and_checked() {
        assert_eq!(EnvironmentName::parse("  production ").unwrap().as_str(), "production");
        assert_eq!(EnvironmentName::parse("staging/eu-1 (blue)").unwrap().as_str(), "staging/eu-1 (blue)");
        assert_eq!(err("   "), "Name can't be blank");
        assert_eq!(err(".."), "Name must be other than \".\", \"..\", or \"~\"");
        assert_eq!(err(&"x".repeat(256)), "Name is too long (maximum is 255 characters)");
        assert!(EnvironmentName::parse(&"é".repeat(255)).is_ok());
    }

    #[test]
    fn forbidden_characters_are_listed() {
        let tail = r#"the characters "'", "\"", "`", ",", ";", "\\""#;
        assert_eq!(err("a'b"), format!("Name must not contain non-printable characters or {tail}"));
        assert_eq!(err("a\tb\u{1}"), format!("Name must not contain non-printable characters (\"\\t\", \"\\u0001\") or {tail}"));
    }
}
