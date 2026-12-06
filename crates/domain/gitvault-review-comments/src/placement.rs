//! Placing a new thread in the pull request diff, and the thread's create
//! validations.
//!
//! Legacy builds a position-data object, writes the thread's position
//! attributes from it before validation (swallowing lookup errors, so a
//! failed lookup leaves later attributes unset), then validates. This port
//! keeps that order because it decides which errors appear together:
//!
//! - `PullRequestReviewThread#build_first_comment` and
//!   `#build_first_diff_position_comment` (pull_request_review_thread.rb:207,247)
//! - `DiffPositionData` (line and side), `LegacyPositionData` (diff
//!   position), `FileLevelPositionData` (whole file), under
//!   `packages/pull_requests/app/models/pull_request_review_comment/`
//! - `write_thread_end_position_attributes!` (abstract_position_data.rb:283)
//! - `calculate_start_position_offset` (abstract_position_data.rb:233)
//! - `validate_end_position_data` (pull_request_review_thread.rb:2317),
//!   `validate_start_position_offset` (:2379), then `diff_hunk` presence
//!   (:102) and `original_position` presence (:103, `should_validate_original_position?` :2041).
//!
//! The diff's base is the merge base, so left-side blob positions need no
//! proxy-tree adjustment (`adjustment_source` with `base_sha == sha1`).

use crate::diff::{enumerate, Diff, DiffEntry, LineKind};
use crate::model::{Invalid, Resource, Side, SubjectType};

/// Where the caller asked to comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// `line` (and `side`), with an optional `start_line`/`start_side` for a
    /// range. Lines are 1-based blob lines as given.
    Line { path: Option<String>, line: i64, side: Side, start: Option<(i64, Side)> },
    /// `subject_type: file`.
    File { path: Option<String>, side: Side },
    /// The deprecated diff `position` (`data["position"].to_i`).
    Position { path: Option<String>, position: i64 },
}

/// The thread position attributes written before validation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    pub subject_type: SubjectType,
    pub path: String,
    pub position: Option<u32>,
    pub diff_hunk: Option<String>,
    pub left_blob: bool,
    /// 1-based blob line (`blob_position + 1`), line threads only.
    pub line: Option<u32>,
    pub start_line: Option<u32>,
    pub start_side: Option<Side>,
    pub start_position_offset: Option<u32>,
}

/// Why the entry lookup failed (`InvalidPathError` / `InvalidDiffError`).
fn lookup<'a>(diff: &'a Diff, path: Option<&str>, file_level: bool) -> Result<&'a DiffEntry, &'static str> {
    let path = path.ok_or("is invalid")?;
    let entry = diff.entry(path).ok_or("is invalid")?;
    if entry.binary && !file_level {
        return Err("can't be a binary file");
    }
    Ok(entry)
}

fn err(attribute: &'static str, message: &str) -> Invalid {
    Invalid::new(Resource::Thread, attribute, message)
}

/// Places the thread, or returns its validation errors in legacy order.
pub fn place(diff: &Diff, req: &Request) -> Result<Placement, Vec<Invalid>> {
    match req {
        Request::File { path, side } => place_file(diff, path.as_deref(), *side),
        Request::Line { path, line, side, start } => place_line(diff, path.as_deref(), *line, *side, *start),
        Request::Position { path, position } => place_position(diff, path.as_deref(), *position),
    }
}

fn place_file(diff: &Diff, path: Option<&str>, side: Side) -> Result<Placement, Vec<Invalid>> {
    let placement = Placement {
        subject_type: SubjectType::File,
        path: path.unwrap_or_default().to_owned(),
        left_blob: side == Side::Left,
        ..Placement::default()
    };
    // validate_end_position_data: only the entry lookup applies to files.
    match lookup(diff, path, true) {
        Ok(_) => Ok(placement),
        Err(m) => Err(vec![err("path", m)]),
    }
}

/// `DiffPositionData` for the end line, plus the start line of a range.
fn place_line(
    diff: &Diff,
    path: Option<&str>,
    line: i64,
    side: Side,
    start: Option<(i64, Side)>,
) -> Result<Placement, Vec<Invalid>> {
    let left = side == Side::Left;
    let adjustment = line - 1;
    let entry = lookup(diff, path, false);
    let diff_position = entry.as_ref().ok().and_then(|e| e.position_for(adjustment, left));

    // write_thread_end_position_attributes!: `blob_path` needs the entry and
    // `blob_position` a positive line; either failure stops the writes
    // before `diff_hunk` and `position`.
    let mut p = Placement {
        subject_type: SubjectType::Line,
        path: path.unwrap_or_default().to_owned(),
        ..Placement::default()
    };
    if let Ok(e) = &entry {
        p.left_blob = left;
        if adjustment >= 0 {
            p.line = u32::try_from(line).ok();
            p.diff_hunk = Some(diff_position.map(|pos| e.hunk_excerpt(pos).join("\n")).unwrap_or_default());
            p.position = diff_position.and_then(|x| u32::try_from(x).ok());
        }
    }

    // write_start_position_offset (before validation, line threads only).
    let mut start_offset: Option<i64> = None;
    if let (Some((start_line, start_side)), Ok(e)) = (start, &entry) {
        let start_pos = e.position_for(start_line - 1, start_side == Side::Left);
        if let (Some(sp), Some(ep)) = (start_pos, e.position_for(adjustment, left)) {
            start_offset = Some(ep as i64 - sp as i64);
        }
    }

    // validate_end_position_data.
    let mut errors = Vec::new();
    let mut path_error = false;
    match &entry {
        Err(m) => {
            errors.push(err("path", m));
            path_error = true;
        }
        Ok(e) if e.too_big => {
            errors.push(err("path", "diff too large"));
            path_error = true;
        }
        Ok(_) => {
            if adjustment < 0 {
                errors.push(err("line", "required and an integer greater than zero"));
            } else if diff_position.is_none() {
                errors.push(err("line", "must be part of the diff"));
            }
        }
    }

    // validate_start_position_offset.
    let hunk_len = p.diff_hunk.as_deref().map_or(0, ruby_split_len);
    if start.is_some() && !path_error {
        match start_offset {
            None => errors.push(err("start_line", "nil offset, thread must be part of the same hunk as the line.")),
            Some(o) if o >= hunk_len as i64 => {
                errors.push(err("start_line", "must be part of the same hunk as the line."))
            }
            Some(o) if o < 1 => errors.push(err("start_line", "must precede the end line.")),
            Some(_) => {}
        }
    }
    if p.diff_hunk.as_deref().is_none_or(|h| h.trim().is_empty()) {
        errors.push(err("diff_hunk", "can't be blank"));
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // The range start as the serializer reads it back: the excerpt line
    // `offset` lines above the end (`original_start_diff_line`,
    // pull_request_review_thread.rb:550).
    if let Some(o) = start_offset {
        let hunk: Vec<&str> = p.diff_hunk.as_deref().unwrap_or_default().split('\n').collect();
        let lines = enumerate(&hunk).unwrap_or_default();
        if let Some(l) = lines.len().checked_sub(1 + o as usize).and_then(|i| lines.get(i)) {
            p.start_side = Some(if l.kind == LineKind::Deletion { Side::Left } else { Side::Right });
            p.start_line = l.current.and_then(|c| u32::try_from(c).ok());
        }
        p.start_position_offset = u32::try_from(o).ok();
    }
    Ok(p)
}

/// `LegacyPositionData`: the comment is on the last line of the excerpt
/// that ends at `position`.
fn place_position(diff: &Diff, path: Option<&str>, position: i64) -> Result<Placement, Vec<Invalid>> {
    let entry = lookup(diff, path, false);
    let excerpt = match (&entry, usize::try_from(position)) {
        (Ok(e), Ok(pos)) => e.hunk_excerpt(pos),
        _ => Vec::new(),
    };
    let last = enumerate(&excerpt).ok().and_then(|l| l.last().cloned());

    let mut p = Placement {
        subject_type: SubjectType::Line,
        path: path.unwrap_or_default().to_owned(),
        ..Placement::default()
    };
    // `left_blob?` reads the excerpt's last line; without one every write
    // after the commit attributes is skipped.
    let mut adjustment = None;
    if let Some(l) = &last {
        let left = l.kind == LineKind::Deletion;
        adjustment = if left { l.blob_left() } else { l.blob_right() };
        p.left_blob = left;
        p.line = adjustment.and_then(|b| u32::try_from(b + 1).ok());
        p.diff_hunk = Some(excerpt.join("\n"));
        p.position = u32::try_from(position).ok();
    }

    let mut errors = Vec::new();
    match &entry {
        Err(m) => errors.push(err("path", m)),
        Ok(e) if e.too_big => errors.push(err("path", "diff too large")),
        Ok(_) => {
            if !adjustment.is_some_and(|a| a >= 0) {
                errors.push(err("position", "is invalid"));
            }
        }
    }
    if p.diff_hunk.as_deref().is_none_or(|h| h.trim().is_empty()) {
        errors.push(err("diff_hunk", "can't be blank"));
    }
    if errors.is_empty() {
        Ok(p)
    } else {
        Err(errors)
    }
}

/// Ruby `String#split("\n").length`: trailing empty fields are dropped.
fn ruby_split_len(s: &str) -> usize {
    let parts: Vec<&str> = s.split('\n').collect();
    let mut n = parts.len();
    while n > 0 && parts[n - 1].is_empty() {
        n -= 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_core::refs::Oid;

    const PATCH: &str = "@@ -1,4 +1,5 @@\n one\n-two\n+TWO\n+2b\n three\n four\n@@ -10,2 +11,2 @@\n ten\n-eleven\n+ELEVEN\n";

    fn diff() -> Diff {
        Diff {
            base: Oid::new(&"a".repeat(40)).unwrap(),
            head: Oid::new(&"b".repeat(40)).unwrap(),
            entries: vec![
                DiffEntry::from_patch("a.txt", None, Some(PATCH)),
                DiffEntry::from_patch("logo.png", None, None),
            ],
        }
    }

    fn line(path: &str, line: i64, side: Side, start: Option<(i64, Side)>) -> Request {
        Request::Line { path: Some(path.into()), line, side, start }
    }

    fn messages(r: Result<Placement, Vec<Invalid>>) -> Vec<String> {
        r.unwrap_err().into_iter().map(|e| format!("{} {}", e.attribute, e.message)).collect()
    }

    #[test]
    fn single_line_on_the_right() {
        let p = place(&diff(), &line("a.txt", 2, Side::Right, None)).unwrap();
        assert_eq!(p.position, Some(3));
        assert_eq!(p.line, Some(2));
        assert!(!p.left_blob);
        assert_eq!(p.diff_hunk.as_deref(), Some("@@ -1,4 +1,5 @@\n one\n-two\n+TWO"));
        assert_eq!(p.start_line, None);
    }

    #[test]
    fn deletion_on_the_left() {
        let p = place(&diff(), &line("a.txt", 11, Side::Left, None)).unwrap();
        assert_eq!((p.position, p.line, p.left_blob), (Some(9), Some(11), true));
        assert_eq!(p.diff_hunk.as_deref(), Some("@@ -10,2 +11,2 @@\n ten\n-eleven"));
    }

    #[test]
    fn range_in_one_hunk() {
        let p = place(&diff(), &line("a.txt", 3, Side::Right, Some((1, Side::Right)))).unwrap();
        assert_eq!(p.position, Some(4));
        assert_eq!(p.start_position_offset, Some(3));
        assert_eq!((p.start_line, p.start_side), (Some(1), Some(Side::Right)));
        let p = place(&diff(), &line("a.txt", 2, Side::Right, Some((2, Side::Left)))).unwrap();
        assert_eq!((p.start_line, p.start_side, p.start_position_offset), (Some(2), Some(Side::Left), Some(1)));
    }

    #[test]
    fn line_errors() {
        assert_eq!(messages(place(&diff(), &line("a.txt", 7, Side::Right, None))), vec![
            "line must be part of the diff",
            "diff_hunk can't be blank"
        ]);
        assert_eq!(messages(place(&diff(), &line("a.txt", 0, Side::Right, None))), vec![
            "line required and an integer greater than zero",
            "diff_hunk can't be blank"
        ]);
        assert_eq!(messages(place(&diff(), &line("nope.txt", 1, Side::Right, None))), vec![
            "path is invalid",
            "diff_hunk can't be blank"
        ]);
        assert_eq!(messages(place(&diff(), &line("logo.png", 1, Side::Right, None))), vec![
            "path can't be a binary file",
            "diff_hunk can't be blank"
        ]);
    }

    #[test]
    fn range_errors() {
        assert_eq!(messages(place(&diff(), &line("a.txt", 12, Side::Right, Some((1, Side::Right))))), vec![
            "start_line must be part of the same hunk as the line."
        ]);
        assert_eq!(messages(place(&diff(), &line("a.txt", 2, Side::Right, Some((2, Side::Right))))), vec![
            "start_line must precede the end line."
        ]);
        assert_eq!(messages(place(&diff(), &line("a.txt", 2, Side::Right, Some((5, Side::Right))))), vec![
            "start_line must precede the end line."
        ]);
        assert_eq!(messages(place(&diff(), &line("a.txt", 2, Side::Right, Some((7, Side::Right))))), vec![
            "start_line nil offset, thread must be part of the same hunk as the line."
        ]);
        assert_eq!(messages(place(&diff(), &line("a.txt", 7, Side::Right, Some((1, Side::Right))))), vec![
            "line must be part of the diff",
            "start_line nil offset, thread must be part of the same hunk as the line.",
            "diff_hunk can't be blank"
        ]);
    }

    #[test]
    fn legacy_position() {
        let pos = |n| Request::Position { path: Some("a.txt".into()), position: n };
        let p = place(&diff(), &pos(2)).unwrap();
        assert_eq!((p.position, p.line, p.left_blob), (Some(2), Some(2), true));
        assert_eq!(p.diff_hunk.as_deref(), Some("@@ -1,4 +1,5 @@\n one\n-two"));
        assert_eq!(messages(place(&diff(), &pos(0))), vec!["position is invalid"]);
        assert_eq!(messages(place(&diff(), &pos(99))), vec!["position is invalid", "diff_hunk can't be blank"]);
        let p = place(&diff(), &pos(7)).unwrap();
        assert_eq!(p.line, Some(10), "a hunk header resolves to the line above the hunk");
    }

    #[test]
    fn file_threads() {
        let p = place(&diff(), &Request::File { path: Some("logo.png".into()), side: Side::Left }).unwrap();
        assert_eq!((p.subject_type, p.left_blob, p.position), (SubjectType::File, true, None));
        assert_eq!(messages(place(&diff(), &Request::File { path: Some("x".into()), side: Side::Right })), vec![
            "path is invalid"
        ]);
    }
}
