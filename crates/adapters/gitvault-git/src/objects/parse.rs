//! Pure parsers for plumbing output (`ls-tree`, `diff-tree`). No I/O. Commit,
//! tag and signature headers are parsed in [`crate::parse`], re-exported here.

use gitvault_core::refs::{ObjectType, Oid};

use super::{DiffEntry, DiffStatus, TreeEntry};

pub use crate::parse::{parse_actor, parse_commit, parse_tag};

/// One `ls-tree -l -z` record: `<mode> SP <type> SP <oid> SP+ <size|-> TAB <path>`.
pub fn parse_ls_tree_record(rec: &str) -> Option<TreeEntry> {
    let (meta, path) = rec.split_once('\t')?;
    let mut it = meta.split_whitespace();
    let mode = it.next()?.to_owned();
    let object_type = ObjectType::parse(it.next()?)?;
    let oid = Oid::new(it.next()?)?;
    let size = it.next().and_then(|s| s.parse::<u64>().ok());
    Some(TreeEntry {
        mode,
        object_type,
        oid,
        path: path.to_owned(),
        size,
    })
}

/// Parses `diff-tree -r -z --raw --numstat -M` output (raw records first, then
/// numstat records, in the same file order).
pub fn parse_diff_raw_numstat(out: &[u8]) -> Vec<DiffEntry> {
    let fields: Vec<&[u8]> = out.split(|&b| b == 0).collect();
    let mut entries = Vec::new();
    let mut i = 0;
    let s = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    // Raw records: ":<mm> <mm> <oid> <oid> <status>" NUL path [NUL path2]
    while i < fields.len() && fields[i].first() == Some(&b':') {
        let meta = s(fields[i]);
        let parts: Vec<&str> = meta[1..].split(' ').collect();
        if parts.len() < 5 {
            break;
        }
        let code = parts[4].chars().next().unwrap_or('M');
        let two_paths = matches!(code, 'R' | 'C');
        let (old_path, path) = if two_paths {
            let a = fields.get(i + 1).map(|b| s(b)).unwrap_or_default();
            let b = fields.get(i + 2).map(|b| s(b)).unwrap_or_default();
            i += 3;
            (Some(a), b)
        } else {
            let p = fields.get(i + 1).map(|b| s(b)).unwrap_or_default();
            i += 2;
            (None, p)
        };
        let status = match code {
            'A' => DiffStatus::Added,
            'D' => DiffStatus::Removed,
            'R' => DiffStatus::Renamed,
            'C' => DiffStatus::Copied,
            'T' => DiffStatus::Changed,
            _ => DiffStatus::Modified,
        };
        entries.push(DiffEntry {
            status,
            path,
            old_path,
            old_mode: parts[0].to_owned(),
            new_mode: parts[1].to_owned(),
            old_oid: parts[2].to_owned(),
            new_oid: parts[3].to_owned(),
            additions: 0,
            deletions: 0,
            binary: false,
            patch: None,
        });
    }
    // Numstat records: "<add>\t<del>\t<path>" or "<add>\t<del>\t" NUL old NUL new
    let mut n = 0;
    while i < fields.len() && n < entries.len() {
        let rec = s(fields[i]);
        if rec.is_empty() {
            i += 1;
            continue;
        }
        let mut cols = rec.splitn(3, '\t');
        let add = cols.next().unwrap_or("-");
        let del = cols.next().unwrap_or("-");
        let rest = cols.next().unwrap_or("");
        i += if rest.is_empty() { 3 } else { 1 };
        let e = &mut entries[n];
        if add == "-" {
            e.binary = true;
        } else {
            e.additions = add.parse().unwrap_or(0);
            e.deletions = del.parse().unwrap_or(0);
        }
        n += 1;
    }
    entries
}

/// Splits `diff-tree -p` output into per-file hunks (from the first `@@`),
/// in file order. Files without hunks (binary, mode-only) get `None`.
pub fn split_patches(out: &str) -> Vec<Option<String>> {
    let mut patches = Vec::new();
    for chunk in out.split("\ndiff --git ").enumerate().map(|(i, c)| {
        if i == 0 {
            c.strip_prefix("diff --git ").unwrap_or(c)
        } else {
            c
        }
    }) {
        if chunk.trim().is_empty() {
            continue;
        }
        let hunk = chunk
            .find("\n@@")
            .map(|i| chunk[i + 1..].trim_end_matches('\n').to_owned());
        patches.push(hunk);
    }
    patches
}

#[cfg(test)]
mod tests {
    use super::*;

    const OID: &str = "0123456789012345678901234567890123456789";

    #[test]
    fn ls_tree_record() {
        let e = parse_ls_tree_record(&format!("100644 blob {OID}      12\ta b/c")).unwrap();
        assert_eq!((e.mode.as_str(), e.size, e.path.as_str()), ("100644", Some(12), "a b/c"));
        let t = parse_ls_tree_record(&format!("040000 tree {OID}       -\td")).unwrap();
        assert_eq!(t.size, None);
    }
}
