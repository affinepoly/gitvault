//! Repository name normalization and record validations.
//!
//! Legacy sources:
//! * `EntityName.normalize` (packages/repositories/app/models/entity_name.rb:20-24).
//! * `Repository` validations (packages/repositories/app/models/repository.rb):
//!   `validates_presence_of :name` (:732, create only), description control
//!   characters and length (:736-743), `validates_length_of :name` (:922),
//!   `validates_exclusion_of :name` (:923), `name_is_not_a_wiki_repo` (:924, :1712-1717),
//!   homepage length (:926), `ensure_uniqueness_of_name` (:934, :1423-1442),
//!   `ensure_name_not_retired` (:935, :1448-1463).
//!
//! Rails runs every validator and collects all messages in declaration
//! order; [`validate_record`] does the same.

/// `Repository::NAME_MAX_LENGTH` (repository.rb:186).
pub const NAME_MAX_LENGTH: usize = 100;
/// `Repository::DESCRIPTION_CHAR_LIMIT` (repository.rb:201).
pub const DESCRIPTION_CHAR_LIMIT: usize = 350;
/// `validates :homepage, length: { maximum: 255 }` (repository.rb:926).
pub const HOMEPAGE_MAX_LENGTH: usize = 255;
/// `validates_exclusion_of :name, in: %w( . .. followers following repositories )` (repository.rb:923).
pub const RESERVED_NAMES: [&str; 5] = [".", "..", "followers", "following", "repositories"];

/// One ActiveModel error: attribute and message (not the full message).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldError {
    /// `"name"`, `"description"`, `"homepage"` or `"base"`.
    pub field: &'static str,
    pub message: String,
}

impl FieldError {
    pub fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self { field, message: message.into() }
    }

    /// `errors.full_messages` entry: base messages are bare, others are
    /// prefixed with the humanized attribute.
    pub fn full_message(&self) -> String {
        if self.field == "base" {
            self.message.clone()
        } else {
            let mut h = self.field.replace('_', " ");
            if let Some(first) = h.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            format!("{h} {}", self.message)
        }
    }
}

/// `EntityName.normalize`: every run of characters outside `[\w.-]` (ASCII,
/// as in Ruby without `/u`) becomes one `-`; trailing `.git` (repeated, any
/// case) is stripped; names ending in `.gitvault.com` are downcased.
pub fn normalize(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_run = false;
    for c in value.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-' {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('-');
            in_run = true;
        }
    }
    // sub(/(\.git)+\z/i, "")
    loop {
        let n = out.len();
        if n >= 4 && out[n - 4..].eq_ignore_ascii_case(".git") {
            out.truncate(n - 4);
        } else {
            break;
        }
    }
    if out.ends_with(".gitvault.com") {
        out = out.to_lowercase();
    }
    out
}

/// What the store knows that the validations need.
#[derive(Clone, Copy, Debug, Default)]
pub struct NameFacts {
    /// Another active repository of the same owner has this name.
    pub taken: bool,
    /// A retired namespace not claimable by the owner.
    pub retired: bool,
}

/// What is being validated.
#[derive(Clone, Copy, Debug)]
pub struct RecordCheck<'a> {
    pub creating: bool,
    /// Normalized name.
    pub name: &'a str,
    /// `will_save_change_to_name?`
    pub name_changed: bool,
    pub description: Option<&'a str>,
    /// `will_save_change_to_description?`
    pub description_changed: bool,
    /// `validate_description_length` (true on create, or when the update
    /// request carries `description`; repositories.rb:936).
    pub validate_description_length: bool,
    pub homepage: Option<&'a str>,
}

/// Runs the validations in legacy declaration order and returns every error.
pub fn validate_record(c: &RecordCheck<'_>, facts: NameFacts) -> Vec<FieldError> {
    let mut errs = Vec::new();
    // :732 validates_presence_of :name, on: :create
    if c.creating && c.name.trim().is_empty() {
        errs.push(FieldError::new("name", "can't be blank"));
    }
    // :733 unicode3: unreachable after normalize (only ASCII survives).
    // :736-739 description control characters, when changing.
    if c.description_changed {
        if let Some(d) = c.description {
            if d.chars().any(char::is_control) {
                errs.push(FieldError::new("description", "control characters are not allowed"));
            }
        }
    }
    // :740-743 description length
    if c.validate_description_length {
        if let Some(d) = c.description {
            if d.chars().count() > DESCRIPTION_CHAR_LIMIT {
                errs.push(FieldError::new(
                    "description",
                    format!("cannot be more than {DESCRIPTION_CHAR_LIMIT} characters"),
                ));
            }
        }
    }
    // :922 length 1..100
    let len = c.name.chars().count();
    if len < 1 {
        errs.push(FieldError::new("name", "is too short (minimum is 1 character)"));
    } else if len > NAME_MAX_LENGTH {
        errs.push(FieldError::new(
            "name",
            format!("cannot be more than {NAME_MAX_LENGTH} characters"),
        ));
    }
    // :923 exclusion
    if RESERVED_NAMES.contains(&c.name) {
        errs.push(FieldError::new("name", "is reserved"));
    }
    // :924 wiki
    if c.name.ends_with(".wiki") {
        errs.push(FieldError::new("name", "cannot end in .wiki"));
    }
    // :926 homepage, allow_blank
    if let Some(h) = c.homepage {
        if !h.trim().is_empty() && h.chars().count() > HOMEPAGE_MAX_LENGTH {
            errs.push(FieldError::new(
                "homepage",
                format!("is too long (maximum is {HOMEPAGE_MAX_LENGTH} characters)"),
            ));
        }
        // Not in legacy, which makes the link safe when rendering it
        // (`safe_uri`); see `crate::link`.
        if crate::link::LinkUrl::is_unsafe(h) {
            errs.push(FieldError::new("homepage", crate::link::UNSAFE_SCHEME_MESSAGE));
        }
    }
    // :934 uniqueness, :935 retired; both only when the name changes.
    if c.name_changed && facts.taken {
        errs.push(FieldError::new("name", "already exists on this account"));
    }
    if c.name_changed && facts.retired {
        errs.push(FieldError::new("name", "has been retired and cannot be reused"));
    }
    errs
}

/// `before_validation`: a blank description is stored as nil (repository.rb:735).
pub fn clean_description(d: Option<String>) -> Option<String> {
    d.filter(|s| !s.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_follows_entity_name() {
        assert_eq!(normalize("hello world"), "hello-world");
        assert_eq!(normalize("a  b!!c"), "a-b-c");
        assert_eq!(normalize("repo.git"), "repo");
        assert_eq!(normalize("repo.GIT.git"), "repo");
        assert_eq!(normalize("héllo"), "h-llo");
        assert_eq!(normalize("Foo.gitvault.com"), "foo.gitvault.com");
        // end_with? is case-sensitive.
        assert_eq!(normalize("Foo.GitVault.com"), "Foo.GitVault.com");
        assert_eq!(normalize(".git"), "");
        assert_eq!(normalize("ok_name-1.2"), "ok_name-1.2");
    }

    fn check(name: &str) -> Vec<String> {
        validate_record(
            &RecordCheck {
                creating: true,
                name,
                name_changed: true,
                description: None,
                description_changed: false,
                validate_description_length: true,
                homepage: None,
            },
            NameFacts::default(),
        )
        .into_iter()
        .map(|e| e.full_message())
        .collect()
    }

    #[test]
    fn validations_and_messages() {
        assert_eq!(check(""), vec!["Name can't be blank", "Name is too short (minimum is 1 character)"]);
        assert_eq!(check(&"a".repeat(101)), vec!["Name cannot be more than 100 characters"]);
        assert_eq!(check("followers"), vec!["Name is reserved"]);
        assert_eq!(check("x.wiki"), vec!["Name cannot end in .wiki"]);
        assert!(check(&"a".repeat(100)).is_empty());
    }

    #[test]
    fn description_rules() {
        let errs = validate_record(
            &RecordCheck {
                creating: false,
                name: "ok",
                name_changed: false,
                description: Some("a\nb"),
                description_changed: true,
                validate_description_length: true,
                homepage: None,
            },
            NameFacts::default(),
        );
        assert_eq!(errs, vec![FieldError::new("description", "control characters are not allowed")]);
        assert_eq!(clean_description(Some("  ".into())), None);
    }
}
