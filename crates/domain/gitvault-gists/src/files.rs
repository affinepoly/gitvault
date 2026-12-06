//! File limits, truncation and file metadata for responses.

use crate::model::GistFile;
use crate::ports::StoredFile;

/// Legacy `Gist::MAX_FILES` (`gist.rb:42`): responses carry at most this
/// many files (`Gist.limit_files`, `gist.rb:362`).
pub const MAX_FILES: usize = 300;

/// Legacy `Gist::MAX_BINARY_TEST_SIZE` (`gist.rb:53`).
pub const MAX_BINARY_TEST_SIZE: usize = 4096;

/// Legacy `Gist::MAX_DESCRIPTION_BYTESIZE` (`gist.rb:58`).
pub const MAX_DESCRIPTION_BYTESIZE: usize = 1024;

/// The total content loaded for one revision. Legacy reads blobs through
/// GitRPC's tree summary, capped at `tree_summary_maximum_data_size`;
/// "Gists with a total on-disk size of greater than ~1MB start to truncate
/// files" (`gist.rb:1686-1689`). The exact GitRPC value is not in the
/// decoded source; 1 MiB follows that comment.
pub const READ_BUDGET_BYTES: usize = 1024 * 1024;

/// Loads files with the shared [`READ_BUDGET_BYTES`] budget, in tree order:
/// once the budget is spent, later files are truncated (`truncated: true`).
pub fn apply_read_budget(files: Vec<StoredFile>) -> Vec<GistFile> {
    let mut left = READ_BUDGET_BYTES;
    files
        .into_iter()
        .map(|f| {
            let size = f.data.len() as u64;
            let take = f.data.len().min(left);
            left -= take;
            let truncated = take < f.data.len();
            let mut data = f.data;
            data.truncate(take);
            GistFile { name: f.name, oid: f.oid, size, data, truncated }
        })
        .collect()
}

/// `Gist.limit_files` (`gist.rb:362`): untruncated files first, then the
/// first `limit`.
pub fn limit_files(files: &[GistFile], limit: usize) -> Vec<&GistFile> {
    let (mut keep, rest): (Vec<&GistFile>, Vec<&GistFile>) = files.iter().partition(|f| !f.truncated);
    keep.extend(rest);
    keep.truncate(limit);
    keep
}

/// `TreeEntry#mime_type` and `#language` come from Linguist. This table
/// covers common extensions; anything else is `text/plain` with no language.
/// See the crate report for the gap.
pub fn mime_and_language(name: &str, binary: bool) -> (&'static str, Option<&'static str>) {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    let known: Option<(&str, Option<&str>)> = match ext.as_deref() {
        Some("rb") => Some(("application/x-ruby", Some("Ruby"))),
        Some("py") => Some(("application/x-python", Some("Python"))),
        Some("js") => Some(("application/javascript", Some("JavaScript"))),
        Some("ts") => Some(("application/typescript", Some("TypeScript"))),
        Some("json") => Some(("application/json", Some("JSON"))),
        Some("md") | Some("markdown") => Some(("text/markdown", Some("Markdown"))),
        Some("rs") => Some(("text/rust", Some("Rust"))),
        Some("go") => Some(("text/x-go", Some("Go"))),
        Some("sh") => Some(("application/x-sh", Some("Shell"))),
        Some("html") | Some("htm") => Some(("text/html", Some("HTML"))),
        Some("css") => Some(("text/css", Some("CSS"))),
        Some("yml") | Some("yaml") => Some(("application/x-yaml", Some("YAML"))),
        Some("txt") => Some(("text/plain", Some("Text"))),
        Some("png") => Some(("image/png", None)),
        Some("jpg") | Some("jpeg") => Some(("image/jpeg", None)),
        Some("gif") => Some(("image/gif", None)),
        _ => None,
    };
    known.unwrap_or(if binary { ("application/octet-stream", None) } else { ("text/plain", None) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_core::refs::Oid;

    fn stored(name: &str, len: usize) -> StoredFile {
        StoredFile { name: name.into(), oid: Oid::new(&"a".repeat(40)).unwrap(), data: vec![b'x'; len] }
    }

    #[test]
    fn budget_truncates_later_files() {
        let files = apply_read_budget(vec![stored("a", READ_BUDGET_BYTES - 10), stored("b", 30), stored("c", 5)]);
        assert!(!files[0].truncated);
        assert!(files[1].truncated);
        assert_eq!(files[1].data.len(), 10);
        assert_eq!(files[1].size, 30);
        assert!(files[2].truncated);
        let limited = limit_files(&files, 2);
        assert_eq!(limited.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    }
}
