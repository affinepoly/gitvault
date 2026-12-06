//! Pure parsers for git object bodies and plumbing output. No I/O.

use gitvault_core::refs::{ObjectType, Oid};

use super::{Commit, DiffEntry, DiffStatus, GitActor, Tag, TreeEntry};

/// Parses `Name <email> 1700000000 +0100`. Returns `None` when the line does
/// not have that shape.
pub fn parse_actor(raw: &str) -> Option<GitActor> {
    let open = raw.find('<')?;
    let close = open + raw[open..].find('>')?;
    let name = raw[..open].trim_end().to_owned();
    let email = raw[open + 1..close].to_owned();
    let mut rest = raw[close + 1..].split_whitespace();
    let time = rest.next()?.parse::<i64>().ok()?;
    let tz = rest.next().unwrap_or("+0000").to_owned();
    Some(GitActor { name, email, time, tz })
}

/// Splits an object body into headers (with continuation lines joined by
/// `\n`) and the message. The message is everything after the first blank line.
fn split_headers(raw: &str) -> (Vec<(String, String)>, String) {
    let (head, message) = match raw.find("\n\n") {
        Some(i) => (&raw[..i], raw[i + 2..].to_owned()),
        None => (raw.trim_end_matches('\n'), String::new()),
    };
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in head.split('\n') {
        if let Some(cont) = line.strip_prefix(' ') {
            if let Some(last) = headers.last_mut() {
                last.1.push('\n');
                last.1.push_str(cont);
            }
            continue;
        }
        let (k, v) = line.split_once(' ').unwrap_or((line, ""));
        headers.push((k.to_owned(), v.to_owned()));
    }
    (headers, message)
}

/// The object body without the signature header, which is what was signed.
fn strip_signature_header(raw: &str, header: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut skipping = false;
    let mut in_body = false;
    for line in raw.split_inclusive('\n') {
        if in_body {
            out.push_str(line);
            continue;
        }
        if line == "\n" {
            in_body = true;
            out.push_str(line);
            continue;
        }
        if skipping && line.starts_with(' ') {
            continue;
        }
        skipping = line.starts_with(header) && line[header.len()..].starts_with(' ');
        if !skipping {
            out.push_str(line);
        }
    }
    out
}

pub fn parse_commit(oid: Oid, raw: &str) -> Option<Commit> {
    let (headers, message) = split_headers(raw);
    let mut tree = None;
    let mut parents = Vec::new();
    let mut author = None;
    let mut committer = None;
    let mut signature = None;
    for (k, v) in headers {
        match k.as_str() {
            "tree" => tree = Oid::new(&v),
            "parent" => parents.push(Oid::new(&v)?),
            "author" => author = parse_actor(&v),
            "committer" => committer = parse_actor(&v),
            "gpgsig" | "gpgsig-sha256" if signature.is_none() => signature = Some(format!("{v}\n")),
            _ => {}
        }
    }
    let payload = signature.as_ref().map(|_| {
        let s = strip_signature_header(raw, "gpgsig");
        strip_signature_header(&s, "gpgsig-sha256")
    });
    Some(Commit {
        oid,
        tree: tree?,
        parents,
        author: author?,
        committer: committer?,
        message,
        signature,
        payload,
    })
}

/// Tag signatures are appended to the message (`-----BEGIN ... SIGNATURE-----`).
const SIG_MARKERS: &[&str] = &[
    "-----BEGIN PGP SIGNATURE-----",
    "-----BEGIN SSH SIGNATURE-----",
    "-----BEGIN SIGNED MESSAGE-----",
];

pub fn parse_tag(oid: Oid, raw: &str) -> Option<Tag> {
    let (headers, body) = split_headers(raw);
    let mut target = None;
    let mut target_type = None;
    let mut name = None;
    let mut tagger = None;
    for (k, v) in headers {
        match k.as_str() {
            "object" => target = Oid::new(&v),
            "type" => target_type = ObjectType::parse(&v),
            "tag" => name = Some(v),
            "tagger" => tagger = parse_actor(&v),
            _ => {}
        }
    }
    let sig_at = SIG_MARKERS
        .iter()
        .filter_map(|m| body.find(m).filter(|&i| i == 0 || body.as_bytes()[i - 1] == b'\n'))
        .min();
    let (message, signature, payload) = match sig_at {
        Some(i) => {
            let header_len = raw.len() - body.len();
            (body[..i].to_owned(), Some(body[i..].to_owned()), Some(raw[..header_len + i].to_owned()))
        }
        None => (body, None, None),
    };
    Some(Tag {
        oid,
        name: name?,
        target: target?,
        target_type: target_type?,
        tagger,
        message,
        signature,
        payload,
    })
}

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
    fn actor_with_spaces_and_timezone() {
        let a = parse_actor("A B <a@b.c> 1700000000 -0130").unwrap();
        assert_eq!((a.name.as_str(), a.email.as_str(), a.time, a.tz.as_str()), ("A B", "a@b.c", 1700000000, "-0130"));
    }

    #[test]
    fn signed_commit_payload_drops_gpgsig() {
        let raw = format!(
            "tree {OID}\nparent {OID}\nauthor a <a@x> 1 +0000\ncommitter c <c@x> 2 +0000\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n abc\n -----END PGP SIGNATURE-----\n\nmsg\n"
        );
        let c = parse_commit(Oid::new(OID).unwrap(), &raw).unwrap();
        assert_eq!(c.parents.len(), 1);
        assert_eq!(c.message, "msg\n");
        assert_eq!(c.signature.as_deref(), Some("-----BEGIN PGP SIGNATURE-----\n\nabc\n-----END PGP SIGNATURE-----\n"));
        assert_eq!(
            c.payload.as_deref(),
            Some(format!("tree {OID}\nparent {OID}\nauthor a <a@x> 1 +0000\ncommitter c <c@x> 2 +0000\n\nmsg\n").as_str())
        );
    }

    #[test]
    fn tag_signature_split_from_message() {
        let raw = format!("object {OID}\ntype commit\ntag v1\ntagger t <t@x> 5 +0000\n\nhello\n-----BEGIN PGP SIGNATURE-----\nx\n-----END PGP SIGNATURE-----\n");
        let t = parse_tag(Oid::new(OID).unwrap(), &raw).unwrap();
        assert_eq!(t.message, "hello\n");
        assert!(t.signature.unwrap().starts_with("-----BEGIN PGP"));
        assert!(t.payload.unwrap().ends_with("\n\nhello\n"));
    }

    #[test]
    fn tag_without_tagger() {
        let raw = format!("object {OID}\ntype blob\ntag old\n\nm\n");
        let t = parse_tag(Oid::new(OID).unwrap(), &raw).unwrap();
        assert!(t.tagger.is_none());
        assert_eq!(t.target_type, ObjectType::Blob);
    }

    #[test]
    fn ls_tree_record() {
        let e = parse_ls_tree_record(&format!("100644 blob {OID}      12\ta b/c")).unwrap();
        assert_eq!((e.mode.as_str(), e.size, e.path.as_str()), ("100644", Some(12), "a b/c"));
        let t = parse_ls_tree_record(&format!("040000 tree {OID}       -\td")).unwrap();
        assert_eq!(t.size, None);
    }
}
