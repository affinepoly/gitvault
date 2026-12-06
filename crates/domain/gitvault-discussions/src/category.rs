//! Discussion categories (packages/discussions/app/models/discussion_category.rb).
//!
//! A category's flags pick the discussion format (`discussion_format`,
//! discussion_category.rb:319-330): polls, then announcements, then
//! question/answer ("answerable", `supports_mark_as_answer`), else open-ended.

use crate::error::{DiscussionError, Errors};
use crate::ids::{CategoryId, RepoId};
use crate::validation::BLANK;

/// discussion_category.rb:5. Per-repository overrides
/// (`DiscussionCategory::LimitOverride`) are not modelled.
pub const MAX_CATEGORIES_PER_REPO: usize = 25;
/// `SingleEmojiValidator::EMOJI_MAX_LENGTH` (lib/github/validations/single_emoji.rb:17).
pub const EMOJI_MAX_LENGTH: usize = 38;
pub const ANNOUNCEMENTS_NAME: &str = "Announcements";
pub const GENERAL_NAME: &str = "General";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscussionFormat {
    Poll,
    Announcement,
    QuestionAnswer,
    OpenEnded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Category {
    pub id: CategoryId,
    pub repo: RepoId,
    pub name: String,
    pub slug: String,
    pub emoji: String,
    pub description: Option<String>,
    pub supports_mark_as_answer: bool,
    pub supports_announcements: bool,
    pub supports_polls: bool,
    /// Set while a background delete runs (`mark_as_deleting!`, :257-261).
    pub deleting: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Category {
    /// discussion_category.rb:319-330.
    pub fn format(&self) -> DiscussionFormat {
        if self.supports_polls {
            DiscussionFormat::Poll
        } else if self.supports_announcements {
            DiscussionFormat::Announcement
        } else if self.supports_mark_as_answer {
            DiscussionFormat::QuestionAnswer
        } else {
            DiscussionFormat::OpenEnded
        }
    }
}

/// Attributes for create/update.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CategorySpec {
    pub name: String,
    pub emoji: String,
    pub description: Option<String>,
    pub supports_mark_as_answer: bool,
    pub supports_announcements: bool,
    pub supports_polls: bool,
    /// Seeded defaults skip the emoji validators (`unless: :seeding?`, :31-32).
    pub seeding: bool,
}

/// `slug_for_name` (:145-148): downcase, runs of non-word characters become
/// `-`, one trailing `-` removed.
pub fn slug_for_name(name: &str) -> String {
    let mut out = String::new();
    let mut in_sep = false;
    for c in name.to_lowercase().chars() {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
            in_sep = false;
        } else if !in_sep {
            out.push('-');
            in_sep = true;
        }
    }
    if out.ends_with('-') {
        out.pop();
    }
    out
}

/// `initial_categories` (:57-115), created when discussions are enabled.
pub fn initial_categories() -> Vec<CategorySpec> {
    let c = |name: &str, desc: &str, emoji: &str, answer: bool, announce: bool, polls: bool| CategorySpec {
        name: name.into(),
        description: Some(desc.into()),
        emoji: emoji.into(),
        supports_mark_as_answer: answer,
        supports_announcements: announce,
        supports_polls: polls,
        seeding: true,
    };
    vec![
        c(ANNOUNCEMENTS_NAME, "Updates from maintainers", ":mega:", false, true, false),
        c(GENERAL_NAME, "Chat about anything and everything here", ":speech_balloon:", false, false, false),
        c("Q&A", "Ask the community for help", ":pray:", true, false, false),
        c("Ideas", "Share ideas for new features", ":bulb:", false, false, false),
        c("Show and tell", "Show off something you've made", ":raised_hands:", false, false, false),
        c("Polls", "Take a vote from the community", ":ballot_box:", false, false, true),
    ]
}

/// Counts `:shortcode:` emoji; a value without shortcodes and without ASCII
/// alphanumerics counts as one native emoji. Approximates the Goomba
/// pipeline used by `SingleEmojiValidator` (no emoji registry here).
fn emoji_count(v: &str) -> (usize, bool) {
    let mut count = 0;
    let mut extra = false;
    let mut rest = v.trim();
    while !rest.is_empty() {
        if let Some(stripped) = rest.strip_prefix(':') {
            if let Some(end) = stripped.find(':') {
                let name = &stripped[..end];
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "_+-".contains(c)) {
                    count += 1;
                    rest = &stripped[end + 1..];
                    continue;
                }
            }
        }
        let c = rest.chars().next().expect("non-empty");
        if c.is_ascii() {
            extra = true;
        } else if count == 0 {
            count = 1;
        }
        rest = &rest[c.len_utf8()..];
    }
    (count, extra)
}

/// Validations of discussion_category.rb:29-34 and `strip_name`. Returns the
/// normalized spec. Slug uniqueness and the count limit are store checks.
pub fn validate(spec: &CategorySpec) -> Result<CategorySpec, DiscussionError> {
    let mut spec = spec.clone();
    spec.name = spec.name.trim().to_owned();
    let mut e = Errors::default();
    if spec.name.is_empty() {
        e.add("name", BLANK);
    }
    if !spec.seeding {
        if spec.emoji.trim().is_empty() {
            e.add("emoji", BLANK);
        } else if spec.emoji.chars().count() > EMOJI_MAX_LENGTH {
            e.add("emoji", format!("is too long (maximum is {EMOJI_MAX_LENGTH} characters)"));
        } else {
            // single_emoji.rb:44-67
            match emoji_count(&spec.emoji) {
                (n, _) if n > 1 => e.add("emoji", "can only be one emoji"),
                (0, _) => e.add("emoji", "does not contain a recognized emoji"),
                (_, true) => e.add("emoji", "can only contain one supported emoji"),
                _ => {}
            }
        }
    }
    e.finish()?;
    Ok(spec)
}

/// `ensure_count_per_repository` message (:370-384).
pub fn too_many_message(max: usize) -> String {
    format!("can only have a maximum of {max} categories")
}
