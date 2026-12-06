//! Labels (legacy packages/issues/app/models/label.rb, labelable.rb,
//! create_label_validator.rb).

use crate::error::{Errors, IssueError};
use crate::ids::{LabelId, RepoId};
use crate::validation::{is_blank, length_message};

/// `NAME_MAX_LENGTH = 50` (labelable.rb:11).
pub const NAME_MAX_LENGTH: usize = 50;
/// `DESCRIPTION_MAX_LENGTH = 100` (labelable.rb:12).
pub const DESCRIPTION_MAX_LENGTH: usize = 100;
/// Color used when none is stored (labelable.rb:113-115).
pub const DEFAULT_COLOR: &str = "ededed";
/// labelable.rb:19-20.
pub const HELP_WANTED_NAME: &str = "help wanted";
pub const GOOD_FIRST_ISSUE_NAME: &str = "good first issue";

/// A stored label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub id: LabelId,
    pub repo: RepoId,
    pub name: String,
    /// Six lowercase-or-uppercase hex digits, no `#`.
    pub color: String,
    pub description: Option<String>,
}

impl Label {
    /// Key for case-insensitive uniqueness (`lowercase_name`, labelable.rb:163-168).
    pub fn lowercase_name(&self) -> String {
        self.name.to_lowercase()
    }

    /// `default?` (label.rb:259-263).
    pub fn is_default(&self) -> bool {
        default_labels().iter().any(|l| l.name == self.name)
    }
}

/// Validated create/update input. Build with [`LabelSpec::new`] and call
/// [`LabelSpec::normalize_and_validate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelSpec {
    pub name: String,
    pub color: Option<String>,
    pub description: Option<String>,
}

impl LabelSpec {
    pub fn new(name: impl Into<String>, color: Option<&str>, description: Option<&str>) -> Self {
        Self { name: name.into(), color: color.map(str::to_owned), description: description.map(str::to_owned) }
    }

    /// Applies the `before_validation` normalizers (label.rb:70-72:
    /// `normalize_name`, `normalize_description`, `expand_color_shorthand`) and
    /// the format validations (label.rb:28-32, 77-81). Uniqueness needs the
    /// repository's labels and is checked by the store
    /// (`uniqueness_of_name`, labelable.rb:189-196). `on_create` enables
    /// `CreateLabelValidator`.
    pub fn normalize_and_validate(mut self, on_create: bool) -> Result<Self, IssueError> {
        self.name = normalize_text(&self.name);
        self.description = self.description.as_deref().map(normalize_text);
        self.color = Some(match self.color.as_deref() {
            None => DEFAULT_COLOR.to_owned(),
            Some(c) => expand_color_shorthand(c.trim_start_matches('#')),
        });

        let mut e = Errors::default();
        let name = &self.name;
        if name.chars().count() > NAME_MAX_LENGTH {
            e.add("name", length_message(NAME_MAX_LENGTH));
        }
        if on_create && !is_blank(name) && (name.contains('\u{0000}') || name.contains('\u{200B}')) {
            e.add("name", "is invalid");
        }
        if let Some(d) = &self.description {
            if d.chars().count() > DESCRIPTION_MAX_LENGTH {
                e.add("description", length_message(DESCRIPTION_MAX_LENGTH));
            }
        }
        if is_blank(name) {
            e.add("name", "can't be blank");
        }
        // NAME_REGEXP = /\A[^,]*\Z/ (labelable.rb:14)
        if name.contains(',') {
            e.add("name", "is invalid");
        }
        if !is_blank(name) && !has_more_than_emoji(name) {
            e.add("name", "must contain more than native emoji");
        }
        if !is_valid_color(self.color.as_deref().unwrap_or_default()) {
            e.add("color", "is invalid");
        }
        e.finish()?;
        Ok(self)
    }
}

/// Unicode spaces to ASCII space, strip, newlines to spaces (labelable.rb:151-161).
pub fn normalize_text(s: &str) -> String {
    let replaced: String = s
        .chars()
        .map(|c| if is_unicode_space(c) { ' ' } else { c })
        .collect();
    replaced.trim().replace('\n', " ")
}

/// `UNICODE_WHITESPACE_REGEXP` (labelable.rb:17).
fn is_unicode_space(c: char) -> bool {
    matches!(c as u32, 0x00A0 | 0x1680 | 0x2000..=0x200A | 0x202F | 0x205F | 0x3000)
}

/// `COLOR_REGEXP = /\A[0-9a-f]{6}\z/i` (labelable.rb:15).
pub fn is_valid_color(c: &str) -> bool {
    c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `"abc"` to `"aabbcc"`; anything else unchanged (labelable.rb:103-107).
pub fn expand_color_shorthand(c: &str) -> String {
    if c.len() == 3 && c.bytes().all(|b| b.is_ascii_hexdigit()) {
        c.chars().flat_map(|ch| [ch, ch]).collect()
    } else {
        c.to_owned()
    }
}

/// `name_has_more_than_emoji` (labelable.rb:170-177). Legacy strips
/// `Label::EMOJI_REGEX`; this approximates it with the emoji blocks plus
/// joiners and variation selectors.
fn has_more_than_emoji(name: &str) -> bool {
    name.chars().any(|c| !(is_emoji_char(c) || c.is_whitespace() || is_unicode_space(c)))
}

fn is_emoji_char(c: char) -> bool {
    matches!(c as u32,
        0x200D | 0x20E3 | 0xFE0E | 0xFE0F | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x2190..=0x21FF
        | 0x1F000..=0x1FAFF | 0xE0020..=0xE007F | 0x00A9 | 0x00AE | 0x203C
        | 0x2049 | 0x2122 | 0x2139 | 0x231A..=0x23FF | 0x25AA..=0x25FE | 0x3030 | 0x303D
        | 0x3297 | 0x3299)
}

/// `initial_labels`, created for every new repository (labelable.rb:31-82).
pub fn default_labels() -> [LabelSpec; 10] {
    let l = |n: &str, c: &str, d: &str| LabelSpec::new(n, Some(c), Some(d));
    [
        l("bug", "d73a4a", "Something isn't working"),
        l("accessibility", "f143ab", "Barrier affecting people with disabilities"),
        l("documentation", "0075ca", "Improvements or additions to documentation"),
        l("duplicate", "cfd3d7", "This issue or pull request already exists"),
        l("enhancement", "a2eeef", "New feature or request"),
        l(HELP_WANTED_NAME, "008672", "Extra attention is needed"),
        l(GOOD_FIRST_ISSUE_NAME, "7057ff", "Good for newcomers"),
        l("invalid", "e4e669", "This doesn't seem right"),
        l("question", "d876e3", "Further information is requested"),
        l("wontfix", "ffffff", "This will not be worked on"),
    ]
}
