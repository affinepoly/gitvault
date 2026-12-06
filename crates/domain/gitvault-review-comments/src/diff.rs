//! Diff text as review comments see it: one entry per file, its lines from
//! the first `@@` hunk header, and the line walk that maps a blob line to a
//! diff position.
//!
//! Ported from `GitVault::Diff::Enumerator` (`lib/github/diff/enumerator.rb`),
//! `GitVault::Diff::Entry#lines` and `#position_for`
//! (`lib/github/diff/entry.rb:238,287`) and the hunk excerpt of
//! `AbstractPositionData#extract_diff_hunk_lines`
//! (`packages/pull_requests/app/models/pull_request_review_comment/abstract_position_data.rb:318`).

use gitvault_core::refs::Oid;

/// `Enumerator.line_type` (enumerator.rb:16-26).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Hunk,
    Addition,
    Deletion,
    Context,
    InjectedContext,
}

impl LineKind {
    fn of(line: &str) -> Option<Kind> {
        Some(match line.as_bytes().first()? {
            b'@' => Kind::Line(Self::Hunk),
            b'+' => Kind::Line(Self::Addition),
            b'-' => Kind::Line(Self::Deletion),
            b' ' => Kind::Line(Self::Context),
            b'~' => Kind::Line(Self::InjectedContext),
            b'\\' => Kind::NoNewline,
            _ => return None,
        })
    }
}

enum Kind {
    Line(LineKind),
    NoNewline,
}

/// One enumerated diff line (`GitVault::Diff::Line`). Line numbers are
/// 1-based; `None` before the first hunk header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    /// Zero-based offset into the entry's lines: the legacy diff `position`.
    pub position: usize,
    pub left: Option<i64>,
    pub right: Option<i64>,
    /// The right number, or the left one for a deletion.
    pub current: Option<i64>,
}

impl DiffLine {
    /// `Line#blob_left`: the 0-based left blob line.
    pub fn blob_left(&self) -> Option<i64> {
        self.left.map(|l| l - 1)
    }

    pub fn blob_right(&self) -> Option<i64> {
        self.right.map(|r| r - 1)
    }

    fn is_context(&self) -> bool {
        matches!(self.kind, LineKind::Context | LineKind::InjectedContext)
    }
}

/// The diff text is not a diff (`fail "Invalid hunk marker"` /
/// `"Unexpected diff text"`, enumerator.rb:72,78).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadDiff;

/// `Enumerator#each`: skips `--- a/` and `+++ b/` file headers, tracks the
/// left and right line numbers, and drops `\ No newline` markers.
pub fn enumerate<S: AsRef<str>>(lines: &[S]) -> Result<Vec<DiffLine>, BadDiff> {
    let mut start = 0;
    if lines.get(start).is_some_and(|l| is_file_header(l.as_ref(), '-')) {
        start += 1;
    }
    if lines.get(start).is_some_and(|l| is_file_header(l.as_ref(), '+')) {
        start += 1;
    }
    let (mut left, mut right, mut current): (Option<i64>, Option<i64>, Option<i64>) = (None, None, None);
    let mut out = Vec::with_capacity(lines.len().saturating_sub(start));
    for (index, line) in lines.iter().enumerate().skip(start) {
        let line = line.as_ref();
        let kind = match LineKind::of(line).ok_or(BadDiff)? {
            Kind::NoNewline => continue,
            Kind::Line(k) => k,
        };
        match kind {
            LineKind::Addition => {
                if let Some(r) = right.as_mut() {
                    *r += 1;
                    current = Some(*r);
                }
            }
            LineKind::Deletion => {
                let l = left.ok_or(BadDiff)? + 1;
                left = Some(l);
                current = Some(l);
            }
            LineKind::Context | LineKind::InjectedContext => {
                left = left.map(|l| l + 1);
                right = right.map(|r| r + 1);
                if right.is_some() {
                    current = right;
                }
            }
            LineKind::Hunk => {
                let (l, r) = hunk_header(line).ok_or(BadDiff)?;
                left = Some(l - 1);
                right = Some(r - 1);
                current = right;
            }
        }
        out.push(DiffLine { kind, position: index, left, right, current });
    }
    Ok(out)
}

/// `FILE_A_PATTERN` / `FILE_B_PATTERN`: `--- a/x` and `+++ b/x`.
fn is_file_header(line: &str, sign: char) -> bool {
    let mut it = line.chars();
    let prefix_ok = (0..3).all(|_| it.next() == Some(sign)) && it.next() == Some(' ');
    let word = it.next().is_some_and(|c| c.is_alphanumeric() || c == '_');
    prefix_ok && word && it.next() == Some('/') && it.next().is_some()
}

/// `HUNK_HEADER_PATTERN`: `@@ -<left>[,n] +<right>`.
fn hunk_header(line: &str) -> Option<(i64, i64)> {
    let rest = line.strip_prefix("@@ -")?;
    let digits = |s: &str| -> Option<(i64, usize)> {
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        (n > 0).then(|| s[..n].parse().ok().map(|v| (v, n)))?
    };
    let (l, n) = digits(rest)?;
    let mut rest = &rest[n..];
    if let Some(r) = rest.strip_prefix(',') {
        let (_, m) = digits(r)?;
        rest = &r[m..];
    }
    let rest = rest.strip_prefix(" +")?;
    let (r, _) = digits(rest)?;
    Some((l, r))
}

/// One file of a diff (`GitVault::Diff::Entry`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffEntry {
    /// The new (b) path; the old path for a removal.
    pub path: String,
    /// The old (a) path of a rename or copy.
    pub old_path: Option<String>,
    /// `unicode_text.split("\n")`: from the first `@@` line. Empty for a
    /// binary file or a change without content.
    pub lines: Vec<String>,
    pub binary: bool,
    /// `too_big?`: the diff was truncated for size (entry.rb:359).
    pub too_big: bool,
}

impl DiffEntry {
    /// Builds an entry from patch text, splitting as Ruby `split("\n")` does
    /// (trailing empty lines dropped).
    pub fn from_patch(path: impl Into<String>, old_path: Option<String>, patch: Option<&str>) -> Self {
        let mut lines: Vec<String> = patch.map(|p| p.split('\n').map(str::to_owned).collect()).unwrap_or_default();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        Self { path: path.into(), old_path, binary: patch.is_none(), lines, too_big: false }
    }

    /// `a_path`.
    pub fn a_path(&self) -> &str {
        self.old_path.as_deref().unwrap_or(&self.path)
    }

    /// `b_path`.
    pub fn b_path(&self) -> &str {
        &self.path
    }

    /// `Entry#position_for` (entry.rb:287-298): the diff position of a
    /// 0-based blob line on one side, or `None` when it is not in the diff.
    pub fn position_for(&self, blob_position: i64, left_side: bool) -> Option<usize> {
        let lines = enumerate(&self.lines).ok()?;
        for l in &lines {
            if left_side {
                let bl = l.blob_left();
                if (l.kind == LineKind::Deletion || l.is_context()) && bl == Some(blob_position) {
                    return Some(l.position);
                }
                if bl.is_some_and(|b| b > blob_position) {
                    return None;
                }
            } else {
                let br = l.blob_right();
                if (l.kind == LineKind::Addition || l.is_context()) && br == Some(blob_position) {
                    return Some(l.position);
                }
                if br.is_some_and(|b| b > blob_position) {
                    return None;
                }
            }
        }
        None
    }

    /// `extract_diff_hunk_lines` (abstract_position_data.rb:318-336): the
    /// lines from the closest `@@` header up to `position`. Empty when the
    /// position is past the last line.
    pub fn hunk_excerpt(&self, position: usize) -> Vec<String> {
        if self.lines.is_empty() || position > self.lines.len() - 1 {
            return Vec::new();
        }
        let mut excerpt = Vec::new();
        for line in self.lines[..=position].iter().rev() {
            excerpt.push(line.clone());
            if line.starts_with('@') {
                break;
            }
        }
        excerpt.reverse();
        excerpt
    }
}

/// The diff a new comment is placed in: from the merge base (`sha1`) to the
/// commented commit (`sha2`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diff {
    pub base: Oid,
    pub head: Oid,
    pub entries: Vec<DiffEntry>,
}

impl Diff {
    /// `diff[path]`: the entry whose new or old path is `path`.
    pub fn entry(&self, path: &str) -> Option<&DiffEntry> {
        self.entries.iter().find(|e| e.path == path).or_else(|| self.entries.iter().find(|e| e.a_path() == path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(patch: &str) -> DiffEntry {
        DiffEntry::from_patch("a.txt", None, Some(patch))
    }

    const PATCH: &str = "@@ -1,4 +1,5 @@\n one\n-two\n+TWO\n+2b\n three\n four\n@@ -10,2 +11,2 @@\n ten\n-eleven\n+ELEVEN\n";

    #[test]
    fn enumerates_numbers_and_positions() {
        let e = entry(PATCH);
        let lines = enumerate(&e.lines).unwrap();
        assert_eq!(lines[0].kind, LineKind::Hunk);
        assert_eq!((lines[0].left, lines[0].right), (Some(0), Some(0)));
        assert_eq!((lines[1].left, lines[1].right, lines[1].current), (Some(1), Some(1), Some(1)));
        assert_eq!((lines[2].kind, lines[2].current), (LineKind::Deletion, Some(2)));
        assert_eq!((lines[3].kind, lines[3].current), (LineKind::Addition, Some(2)));
        assert_eq!(lines[7].position, 7);
        assert_eq!((lines[7].left, lines[7].right), (Some(9), Some(10)));
    }

    #[test]
    fn position_for_both_sides() {
        let e = entry(PATCH);
        assert_eq!(e.position_for(0, false), Some(1)); // " one"
        assert_eq!(e.position_for(1, false), Some(3)); // "+TWO"
        assert_eq!(e.position_for(1, true), Some(2)); // "-two"
        assert_eq!(e.position_for(10, true), Some(9)); // "-eleven"
        assert_eq!(e.position_for(11, false), Some(10)); // "+ELEVEN"
        assert_eq!(e.position_for(6, false), None); // between hunks
        assert_eq!(e.position_for(40, false), None);
    }

    #[test]
    fn hunk_excerpt_stops_at_the_closest_header() {
        let e = entry(PATCH);
        assert_eq!(e.hunk_excerpt(3), vec!["@@ -1,4 +1,5 @@", " one", "-two", "+TWO"]);
        assert_eq!(e.hunk_excerpt(9), vec!["@@ -10,2 +11,2 @@", " ten", "-eleven"]);
        assert!(e.hunk_excerpt(11).is_empty());
    }

    #[test]
    fn file_headers_are_skipped_and_garbage_refused() {
        let lines = ["--- a/x", "+++ b/x", "@@ -1 +1 @@", "-a", "+b", "\\ No newline at end of file"];
        let out = enumerate(&lines).unwrap();
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].position, 2);
        assert_eq!(enumerate(&["@@ nope"]), Err(BadDiff));
        assert_eq!(enumerate(&["@@ -1 +1 @@", "?"]), Err(BadDiff));
    }
}
