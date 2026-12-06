//! Polls (discussion_poll.rb, discussion_poll_option.rb, discussion_poll_vote.rb).

use crate::error::{DiscussionError, Errors};
use crate::ids::{DiscussionId, PollId, PollOptionId};
use crate::validation::{length_message, too_short_message, BLANK};

/// discussion_poll.rb:12-14.
pub const MIN_OPTIONS: usize = 2;
pub const MAX_OPTIONS: usize = 8;
pub const MAX_QUESTION_LENGTH: usize = 255;
/// discussion_poll_option.rb (MAX_CHAR / MIN_CHAR).
pub const OPTION_MAX_CHAR: usize = 128;
pub const OPTION_MIN_CHAR: usize = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollOption {
    pub id: PollOptionId,
    pub option: String,
    pub vote_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Poll {
    pub id: PollId,
    pub discussion: DiscussionId,
    pub question: String,
    pub options: Vec<PollOption>,
    pub total_vote_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollSpec {
    pub question: String,
    pub options: Vec<String>,
}

/// `purge_blank_options` then the validations of discussion_poll.rb:18-19 and
/// discussion_poll_option.rb:155-156. Returns the kept options.
pub fn validate(spec: &PollSpec) -> Result<PollSpec, DiscussionError> {
    let options: Vec<String> = spec.options.iter().filter(|o| !o.trim().is_empty()).cloned().collect();
    let mut e = Errors::default();
    if spec.question.trim().is_empty() {
        e.add("question", BLANK);
    } else if spec.question.chars().count() > MAX_QUESTION_LENGTH {
        e.add("question", length_message(MAX_QUESTION_LENGTH));
    }
    if options.len() < MIN_OPTIONS {
        e.add("options", format!("is too short (minimum is {MIN_OPTIONS} characters)"));
    } else if options.len() > MAX_OPTIONS {
        e.add("options", format!("is too long (maximum is {MAX_OPTIONS} characters)"));
    }
    for o in &options {
        let n = o.chars().count();
        if n > OPTION_MAX_CHAR {
            e.add("option", length_message(OPTION_MAX_CHAR));
        } else if n < OPTION_MIN_CHAR {
            e.add("option", too_short_message(OPTION_MIN_CHAR));
        }
    }
    e.finish()?;
    Ok(PollSpec { question: spec.question.clone(), options })
}
