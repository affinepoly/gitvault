//! Pure parsers for commit and tag objects and their signature (identity)
//! headers. Used by `objects`, `compare` and `merge`. No I/O.

use gitvault_core::refs::{ObjectType, Oid};

use crate::objects::{Commit, GitActor, Tag};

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

/// Like [`parse_actor`], but never fails: a missing email or time becomes
/// empty or `0` (the rules the compare endpoints have always used).
pub fn parse_actor_lenient(raw: &str) -> GitActor {
    parse_actor(raw).unwrap_or_else(|| {
        let (name, rest) = raw.split_once(" <").unwrap_or((raw, ""));
        let (email, rest) = rest.split_once('>').unwrap_or((rest, ""));
        let time = rest.split_whitespace().next().and_then(|t| t.parse().ok()).unwrap_or(0);
        GitActor { name: name.to_owned(), email: email.to_owned(), time, tz: "+0000".to_owned() }
    })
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

/// The headers of a commit, before any field is required to be valid.
pub(crate) struct CommitFields {
    pub tree: Option<Oid>,
    /// `None` entries are parent headers that are not valid oids.
    pub parents: Vec<Option<Oid>>,
    pub author: Option<String>,
    pub committer: Option<String>,
    /// The first `gpgsig` / `gpgsig-sha256` header, continuation lines unfolded.
    pub signature: Option<String>,
    /// Everything after the first blank line.
    pub message: String,
}

pub(crate) fn commit_fields(raw: &str) -> CommitFields {
    let (headers, message) = split_headers(raw);
    let mut f = CommitFields { tree: None, parents: Vec::new(), author: None, committer: None, signature: None, message };
    for (k, v) in headers {
        match k.as_str() {
            "tree" => f.tree = Oid::new(&v),
            "parent" => f.parents.push(Oid::new(&v)),
            "author" => f.author = Some(v),
            "committer" => f.committer = Some(v),
            "gpgsig" | "gpgsig-sha256" if f.signature.is_none() => f.signature = Some(format!("{v}\n")),
            _ => {}
        }
    }
    f
}

/// Parses a raw commit. `None` if a required header is missing or malformed.
pub fn parse_commit(oid: Oid, raw: &str) -> Option<Commit> {
    let f = commit_fields(raw);
    let payload = f.signature.as_ref().map(|_| {
        let s = strip_signature_header(raw, "gpgsig");
        strip_signature_header(&s, "gpgsig-sha256")
    });
    Some(Commit {
        oid,
        tree: f.tree?,
        parents: f.parents.into_iter().collect::<Option<Vec<_>>>()?,
        author: parse_actor(f.author.as_deref()?)?,
        committer: parse_actor(f.committer.as_deref()?)?,
        message: f.message,
        signature: f.signature,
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
    fn lenient_actor_tolerates_missing_parts() {
        let a = parse_actor_lenient("Nobody");
        assert_eq!((a.name.as_str(), a.email.as_str(), a.time), ("Nobody", "", 0));
        let b = parse_actor_lenient("A <a@x> 5 +0100");
        assert_eq!((b.name.as_str(), b.time, b.tz.as_str()), ("A", 5, "+0100"));
    }
}
