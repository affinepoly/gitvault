//! The legacy `original_positioning` / `latest_positioning` JSON columns
//! (`PullRequests::CommentPosition::Positions`, serialized by
//! `Positions#serialize`: the struct's fields plus `"type"` upcased,
//! positions.rb:41-50, stored through `Positions::Coder`).
//!
//! At creation legacy writes the same value into both columns
//! (`original_positioning: positioning`, positioner processors `blobs.rb`
//! and `diff_relative.rb`). `commit_oid` is the side's commit: the base for
//! the left side, the head for the right (`Inputs::Blobs#end_commit_oid`).

use gitvault_core::refs::Oid;
use gitvault_review_comments::model::{Side, SubjectType, Thread};
use serde_json::{json, Value};

/// One stored position: `Positions::File`, `Positions::Line` or
/// `Positions::Multiline`. Oids are the stored strings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Positioning {
    /// A comment on the whole file.
    File { path: String, commit_oid: String, base_commit_oid: String, head_commit_oid: String },
    /// A comment on one line.
    Line { path: String, commit_oid: String, line: u32, base_commit_oid: String, head_commit_oid: String },
    /// A comment on a range of lines.
    Multiline {
        start_path: String,
        start_line: u32,
        start_commit_oid: String,
        end_path: String,
        end_line: u32,
        end_commit_oid: String,
        base_commit_oid: String,
        head_commit_oid: String,
    },
}

impl Positioning {
    /// The position the thread was created at (`original_positioning`).
    ///
    /// # Parameters:
    /// - `thread`: the thread, with its `original_*` fields.
    ///
    /// # Returns
    /// The position, or `None` when the thread has no base commit or a line
    /// thread has no original line.
    pub fn original(thread: &Thread) -> Option<Self> {
        Self::build(thread, &thread.original_commit_id, thread.original_line, thread.original_start_line)
    }

    /// The thread's current position (`latest_positioning`).
    ///
    /// # Parameters:
    /// - `thread`: the thread, with its current fields.
    ///
    /// # Note
    /// Threads are not repositioned when the head moves, so the base stays
    /// the creation's merge base.
    ///
    /// # Returns
    /// The position, or `None` when the thread has no base commit or a line
    /// thread has no current line (outdated).
    pub fn latest(thread: &Thread) -> Option<Self> {
        Self::build(thread, &thread.commit_id, thread.line, thread.start_line)
    }

    fn build(thread: &Thread, head: &Oid, line: Option<u32>, start_line: Option<u32>) -> Option<Self> {
        let base = thread.original_base_commit_id.as_ref()?.as_str().to_owned();
        let head = head.as_str().to_owned();
        let side_oid = |side: Side| if side == Side::Left { base.clone() } else { head.clone() };
        let end_oid = side_oid(thread.side());
        let path = thread.path.clone();
        Some(match (thread.subject_type, line, start_line) {
            (SubjectType::File, _, _) => {
                Self::File { path, commit_oid: end_oid, base_commit_oid: base, head_commit_oid: head }
            }
            (SubjectType::Line, Some(end_line), Some(start_line)) => Self::Multiline {
                start_path: path.clone(),
                start_line,
                start_commit_oid: side_oid(thread.start_side.unwrap_or_default()),
                end_path: path,
                end_line,
                end_commit_oid: end_oid,
                base_commit_oid: base,
                head_commit_oid: head,
            },
            (SubjectType::Line, Some(line), None) => {
                Self::Line { path, commit_oid: end_oid, line, base_commit_oid: base, head_commit_oid: head }
            }
            (SubjectType::Line, None, _) => return None,
        })
    }

    /// The column value, as `Positions#serialize` writes it.
    ///
    /// # Returns
    /// A JSON object with the position's fields and its upcased `type`.
    pub fn to_json(&self) -> Value {
        match self {
            Self::File { path, commit_oid, base_commit_oid, head_commit_oid } => json!({
                "path": path, "commit_oid": commit_oid,
                "base_commit_oid": base_commit_oid, "head_commit_oid": head_commit_oid, "type": "FILE",
            }),
            Self::Line { path, commit_oid, line, base_commit_oid, head_commit_oid } => json!({
                "path": path, "commit_oid": commit_oid, "line": line,
                "base_commit_oid": base_commit_oid, "head_commit_oid": head_commit_oid, "type": "LINE",
            }),
            Self::Multiline {
                start_path,
                start_line,
                start_commit_oid,
                end_path,
                end_line,
                end_commit_oid,
                base_commit_oid,
                head_commit_oid,
            } => json!({
                "start_path": start_path, "start_line": start_line, "start_commit_oid": start_commit_oid,
                "end_path": end_path, "end_line": end_line, "end_commit_oid": end_commit_oid,
                "base_commit_oid": base_commit_oid, "head_commit_oid": head_commit_oid, "type": "MULTILINE",
            }),
        }
    }

    /// Reads a column value (`Positions::Parser.parse_or_nil`).
    ///
    /// # Parameters:
    /// - `value`: the stored JSON.
    ///
    /// # Returns
    /// The position, or `None` for `INDETERMINATE`, `ERRORED`, an unknown
    /// type or a value missing a field.
    pub fn from_json(value: &Value) -> Option<Self> {
        let s = |k: &str| value.get(k).and_then(Value::as_str).map(str::to_owned);
        let n = |k: &str| value.get(k).and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()).filter(|v| *v > 0);
        let base_commit_oid = s("base_commit_oid")?;
        let head_commit_oid = s("head_commit_oid")?;
        match value.get("type").and_then(Value::as_str)?.to_ascii_lowercase().as_str() {
            "file" => Some(Self::File { path: s("path")?, commit_oid: s("commit_oid")?, base_commit_oid, head_commit_oid }),
            "line" => Some(Self::Line {
                path: s("path")?,
                commit_oid: s("commit_oid")?,
                line: n("line")?,
                base_commit_oid,
                head_commit_oid,
            }),
            "multiline" => Some(Self::Multiline {
                start_path: s("start_path")?,
                start_line: n("start_line")?,
                start_commit_oid: s("start_commit_oid")?,
                end_path: s("end_path")?,
                end_line: n("end_line")?,
                end_commit_oid: s("end_commit_oid")?,
                base_commit_oid,
                head_commit_oid,
            }),
            _ => None,
        }
    }

    /// The line the comment ends on (`line`, or `end_line` of a range).
    ///
    /// # Returns
    /// The 1-based line, `None` for a file comment.
    pub fn line(&self) -> Option<u32> {
        match self {
            Self::File { .. } => None,
            Self::Line { line, .. } => Some(*line),
            Self::Multiline { end_line, .. } => Some(*end_line),
        }
    }

    /// The range's first line and side.
    ///
    /// # Returns
    /// `Some((start_line, start_side))` for a range, `None` otherwise. The
    /// side is left when `start_commit_oid` is the base
    /// (`left_sided_start?`, positions.rb).
    pub fn start(&self) -> Option<(u32, Side)> {
        match self {
            Self::Multiline { start_line, start_commit_oid, base_commit_oid, .. } => {
                Some((*start_line, if start_commit_oid == base_commit_oid { Side::Left } else { Side::Right }))
            }
            _ => None,
        }
    }

    /// The blob columns legacy writes beside the position
    /// (`Columns::BlobLine`, `Columns::BlobFile`).
    ///
    /// # Returns
    /// `(blob_position, blob_path, blob_commit_oid)`: the 0-based line
    /// (`None` for a file), the path and the end side's commit.
    pub fn blob_columns(&self) -> (Option<u32>, &str, &str) {
        match self {
            Self::File { path, commit_oid, .. } => (None, path, commit_oid),
            Self::Line { path, commit_oid, line, .. } => (Some(line.saturating_sub(1)), path, commit_oid),
            Self::Multiline { end_path, end_commit_oid, end_line, .. } => (Some(end_line.saturating_sub(1)), end_path, end_commit_oid),
        }
    }
}
