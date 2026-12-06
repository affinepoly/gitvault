//! Reactions: the emotion set, the per-user uniqueness rule and the REST
//! rollup shape.

use std::collections::BTreeMap;

use crate::error::FieldError;
use crate::ids::{CommentId, IssueId, ReactionId, Timestamp, UserId};

/// One allowed reaction. Order matters: it is `Emotion.all` order, which the
/// rollup JSON follows (packages/issues/app/models/emotion.rb:103-110).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Emotion {
    ThumbsUp,
    ThumbsDown,
    Laugh,
    Hooray,
    Confused,
    Heart,
    Rocket,
    Eyes,
}

impl Emotion {
    pub const ALL: [Emotion; 8] = [
        Self::ThumbsUp,
        Self::ThumbsDown,
        Self::Laugh,
        Self::Hooray,
        Self::Confused,
        Self::Heart,
        Self::Rocket,
        Self::Eyes,
    ];

    /// Database `content` value (emotion.rb:103-110).
    pub fn content(self) -> &'static str {
        match self {
            Self::ThumbsUp => "+1",
            Self::ThumbsDown => "-1",
            Self::Laugh => "smile",
            Self::Hooray => "tada",
            Self::Confused => "thinking_face",
            Self::Heart => "heart",
            Self::Rocket => "rocket",
            Self::Eyes => "eyes",
        }
    }

    /// REST label: `label || content` (emotion.rb:92-93). Used in the rollup
    /// keys and in `reaction_hash[:content]`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Laugh => "laugh",
            Self::Hooray => "hooray",
            Self::Confused => "confused",
            other => other.content(),
        }
    }

    /// GraphQL `ReactionContent`: `pronounceable_label.gsub(" ", "_").upcase`
    /// (emotion.rb:96).
    pub fn platform_enum(self) -> &'static str {
        match self {
            Self::ThumbsUp => "THUMBS_UP",
            Self::ThumbsDown => "THUMBS_DOWN",
            Self::Laugh => "LAUGH",
            Self::Hooray => "HOORAY",
            Self::Confused => "CONFUSED",
            Self::Heart => "HEART",
            Self::Rocket => "ROCKET",
            Self::Eyes => "EYES",
        }
    }

    /// `Emotion.find(content)` (emotion.rb:28).
    pub fn from_content(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.content() == s)
    }

    /// `Emotion.find_by_label` (emotion.rb:55): downcased lookup. The REST API
    /// accepts labels (`+1`, `laugh`, `confused`, ...).
    pub fn from_label(s: &str) -> Option<Self> {
        let s = s.to_ascii_lowercase();
        Self::ALL.into_iter().find(|e| e.label() == s)
    }

    /// `Emotion.find_by_platform_enum` (emotion.rb:46).
    pub fn from_platform_enum(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.platform_enum() == s)
    }
}

/// Validates a raw `content` string as the model does
/// (packages/releases/app/models/reaction.rb:51-65).
pub fn parse_content(content: &str) -> Result<Emotion, FieldError> {
    Emotion::from_content(content)
        .ok_or_else(|| FieldError::new("content", "is not a valid emotion for this subject"))
}

/// What can be reacted to in this domain. Issues and issue comments have
/// their own tables (`IssueReaction`, `IssueCommentReaction`;
/// packages/issues/app/models/issue_comment_reaction.rb:5), keyed by
/// subject id. A pull request's reactions are its issue's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ReactionSubject {
    Issue(IssueId),
    IssueComment(CommentId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub id: ReactionId,
    pub subject: ReactionSubject,
    pub user_id: UserId,
    pub emotion: Emotion,
    pub created_at: Timestamp,
    /// `user_hidden`: the reacting user is spammy; excluded from counts when
    /// the spamminess check is on (packages/issues/app/models/reaction/summary.rb:27).
    pub user_hidden: bool,
}

/// `Reaction::RecordStatus` values (reaction/common.rb:73-123).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReactStatus {
    Created,
    /// The same user already had this emotion on this subject: idempotent.
    Exists,
    /// Unreact; also returned when nothing existed (reaction/common.rb:114-118).
    Deleted,
}

/// Per-emotion counts for one subject (`reactions_count`,
/// reaction/summary.rb:35-41): only emotions with a count are present.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReactionCounts(pub BTreeMap<Emotion, u64>);

impl ReactionCounts {
    /// Builds counts from reactions, dropping `user_hidden` ones when
    /// `spamminess_check` is on (reaction/summary.rb:27-32).
    pub fn tally<'a>(reactions: impl IntoIterator<Item = &'a Reaction>, spamminess_check: bool) -> Self {
        let mut m = BTreeMap::new();
        for r in reactions {
            if spamminess_check && r.user_hidden {
                continue;
            }
            *m.entry(r.emotion).or_insert(0) += 1;
        }
        Self(m)
    }

    /// `reactions_rollup` (app/api/serializer/reactions_dependency.rb:33-45).
    pub fn rollup(&self, url: impl Into<String>) -> Rollup {
        let counts: Vec<(Emotion, u64)> =
            Emotion::ALL.iter().map(|e| (*e, self.0.get(e).copied().unwrap_or(0))).collect();
        Rollup { url: url.into(), total_count: counts.iter().map(|(_, c)| c).sum(), counts }
    }
}

/// The REST `reactions` object:
/// `{"url":..,"total_count":N,"+1":..,"-1":..,"laugh":..,"hooray":..,
/// "confused":..,"heart":..,"rocket":..,"eyes":..}`; every emotion present,
/// zero when absent, keys in `Emotion.all` order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rollup {
    pub url: String,
    pub total_count: u64,
    pub counts: Vec<(Emotion, u64)>,
}

impl Rollup {
    /// Serializes in legacy key order.
    pub fn to_json(&self) -> String {
        let mut s = String::from("{\"url\":");
        json_str(&mut s, &self.url);
        s.push_str(&format!(",\"total_count\":{}", self.total_count));
        for (e, c) in &self.counts {
            s.push(',');
            json_str(&mut s, e.label());
            s.push_str(&format!(":{c}"));
        }
        s.push('}');
        s
    }
}

fn json_str(out: &mut String, v: &str) {
    out.push('"');
    for ch in v.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}
