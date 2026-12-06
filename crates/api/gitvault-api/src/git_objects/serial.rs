//! Response bodies and byte-exact encodings for the git object endpoints.
//! Field order follows the legacy hashes in
//! `app/api/serializer/git_data_dependency.rb` and
//! `app/api/serializer/repositories_dependency.rb`.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use serde::Serialize;

use gitvault_core::ids::RepoId;
use gitvault_git::objects::{Commit, DiffEntry, DiffStatus, GitActor, Tag, TreeEntry};

/// URL bases used by the serializers.
#[derive(Clone, Debug)]
pub struct Urls {
    /// `GitVault.api_url`.
    pub api: String,
    /// `GitVault.url` (web host), base of `html_url`.
    pub web: String,
    /// Prefix of `download_url` (`TreeEntryRenderHelper.raw_blob_url`).
    pub raw: String,
    /// `owner/name`.
    pub repo_path: String,
    pub repo_id: RepoId,
}

impl Urls {
    pub fn url(&self, suffix: &str) -> String {
        format!("{}{}", self.api, suffix)
    }
    pub fn html(&self, suffix: &str) -> String {
        format!("{}{}", self.web, suffix)
    }
    pub fn permalink(&self) -> String {
        format!("{}/{}", self.web, self.repo_path)
    }
}

// ------------------------------------------------------------- encodings

/// `Time#xmlschema` in UTC: `2023-11-14T22:13:20Z`.
pub fn time(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Ruby `Base64.encode64`: padded, a newline after every 60 characters and
/// at the end (nothing for empty input).
pub fn encode64(data: &[u8]) -> String {
    let flat = STANDARD.encode(data);
    let mut out = String::with_capacity(flat.len() + flat.len() / 60 + 1);
    for chunk in flat.as_bytes().chunks(60) {
        out.push_str(std::str::from_utf8(chunk).expect("base64 is ascii"));
        out.push('\n');
    }
    out
}

/// Node id for an object template `[0, repo_id, oid]` (`app/platform/objects/
/// commit.rb` "C", `blob.rb` "B", `tag.rb` "TA", `tree.rb` "TREE"), encoded as
/// in `encode::ref_node_id`.
pub fn object_node_id(prefix: &str, repo: RepoId, oid: &str) -> String {
    let mut buf = vec![0x93, 0x00];
    let n = repo.get();
    match n {
        0..=0x7f => buf.push(n as u8),
        0x80..=0xff => buf.extend_from_slice(&[0xcc, n as u8]),
        0x100..=0xffff => {
            buf.push(0xcd);
            buf.extend_from_slice(&(n as u16).to_be_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            buf.push(0xce);
            buf.extend_from_slice(&(n as u32).to_be_bytes());
        }
        _ => {
            buf.push(0xcf);
            buf.extend_from_slice(&n.to_be_bytes());
        }
    }
    // Oids are 40 or 64 ASCII characters: str8.
    buf.extend_from_slice(&[0xd9, oid.len() as u8]);
    buf.extend_from_slice(oid.as_bytes());
    format!("{prefix}_{}", URL_SAFE_NO_PAD.encode(buf))
}

/// `Api::Serializer#u`: `LegacyEncode` with the safe set
/// `-_.!~*'()a-zA-Z0-9;/:@&=$,[]`.
pub fn u(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'();/:@&=$,[]".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Approximation of `Addressable::URI.encode` for the URL prefixes built
/// from configuration and ref names: escapes bytes outside the URI character
/// set (space, non-ASCII, `"<>\^`{|}` and `%`).
pub fn addressable(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `UrlHelper.escape_path`: escape each segment, keep `/`.
pub fn escape_path(p: &str) -> String {
    p.split('/').map(u).collect::<Vec<_>>().join("/")
}

// ------------------------------------------------------------- shared parts

#[derive(Serialize)]
pub struct ActorBody {
    pub name: String,
    pub email: String,
    pub date: String,
}

impl ActorBody {
    pub fn from(a: &GitActor) -> Self {
        Self { name: a.name.clone(), email: a.email.clone(), date: time(a.time) }
    }
}

/// `verification_hash`. Signatures are not checked yet, so a signed object is
/// reported unverified with the signature and payload filled in.
#[derive(Serialize)]
pub struct Verification {
    pub verified: bool,
    pub reason: &'static str,
    pub signature: Option<String>,
    pub payload: Option<String>,
    pub verified_at: Option<String>,
}

/// Reason given for signed objects until signature verification is ported.
pub const UNVERIFIED_REASON: &str = "unknown_key";

pub fn verification(signature: &Option<String>, payload: &Option<String>) -> Verification {
    Verification {
        verified: false,
        reason: if signature.is_some() { UNVERIFIED_REASON } else { "unsigned" },
        signature: signature.clone(),
        payload: payload.clone(),
        verified_at: None,
    }
}

#[derive(Serialize)]
pub struct ShaUrl {
    pub sha: String,
    pub url: String,
}

#[derive(Serialize)]
pub struct ParentBody {
    pub sha: String,
    pub url: String,
    pub html_url: String,
}

/// `Commit#message` is `rstrip`ped on load.
fn commit_message(c: &Commit) -> String {
    c.message.trim_end().to_owned()
}

// ------------------------------------------------------------- git/commits

/// `commit_hash` (git/get-commit).
#[derive(Serialize)]
pub struct GitCommitBody {
    pub sha: String,
    pub node_id: String,
    pub url: String,
    pub html_url: String,
    pub author: ActorBody,
    pub committer: ActorBody,
    pub tree: ShaUrl,
    pub message: String,
    pub parents: Vec<ParentBody>,
    pub verification: Verification,
}

pub fn git_commit(u: &Urls, c: &Commit) -> GitCommitBody {
    let p = &u.repo_path;
    let permalink = u.permalink();
    GitCommitBody {
        sha: c.oid.as_str().to_owned(),
        node_id: object_node_id("C", u.repo_id, c.oid.as_str()),
        url: u.url(&format!("/repos/{p}/git/commits/{}", c.oid.as_str())),
        html_url: format!("{permalink}/commit/{}", c.oid.as_str()),
        author: ActorBody::from(&c.author),
        committer: ActorBody::from(&c.committer),
        tree: ShaUrl {
            sha: c.tree.as_str().to_owned(),
            url: u.url(&format!("/repos/{p}/git/trees/{}", c.tree.as_str())),
        },
        message: commit_message(c),
        parents: c
            .parents
            .iter()
            .map(|x| ParentBody {
                sha: x.as_str().to_owned(),
                url: u.url(&format!("/repos/{p}/git/commits/{}", x.as_str())),
                html_url: format!("{permalink}/commit/{}", x.as_str()),
            })
            .collect(),
        verification: verification(&c.signature, &c.payload),
    }
}

// ------------------------------------------------------------- repos commits

#[derive(Serialize)]
pub struct InnerCommit {
    pub author: ActorBody,
    pub committer: ActorBody,
    pub message: String,
    pub tree: ShaUrl,
    pub url: String,
    pub comment_count: u64,
    pub verification: Verification,
}

#[derive(Serialize)]
pub struct Stats {
    pub total: u64,
    pub additions: u64,
    pub deletions: u64,
}

#[derive(Serialize)]
pub struct FileBody {
    pub sha: Option<String>,
    pub filename: String,
    pub status: &'static str,
    pub additions: u64,
    pub deletions: u64,
    pub changes: u64,
    pub blob_url: Option<String>,
    pub raw_url: Option<String>,
    pub contents_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_filename: Option<String>,
}

/// `git_commit_hash` (repos/list-commits, repos/get-commit).
#[derive(Serialize)]
pub struct RepoCommitBody {
    pub sha: String,
    pub node_id: String,
    pub commit: InnerCommit,
    pub url: String,
    pub html_url: String,
    pub comments_url: String,
    /// `user_hash_by_email`: users are not looked up yet, so `null`.
    pub author: Option<()>,
    pub committer: Option<()>,
    pub parents: Vec<ParentBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<Stats>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<FileBody>>,
}

pub fn repo_commit(u: &Urls, c: &Commit) -> RepoCommitBody {
    let p = &u.repo_path;
    let sha = c.oid.as_str();
    RepoCommitBody {
        sha: sha.to_owned(),
        node_id: object_node_id("C", u.repo_id, sha),
        commit: InnerCommit {
            author: ActorBody::from(&c.author),
            committer: ActorBody::from(&c.committer),
            message: commit_message(c),
            tree: ShaUrl {
                sha: c.tree.as_str().to_owned(),
                url: u.url(&format!("/repos/{p}/git/trees/{}", c.tree.as_str())),
            },
            url: u.url(&format!("/repos/{p}/git/commits/{sha}")),
            comment_count: 0,
            verification: verification(&c.signature, &c.payload),
        },
        url: u.url(&format!("/repos/{p}/commits/{sha}")),
        html_url: u.html(&format!("/{p}/commit/{sha}")),
        comments_url: u.url(&format!("/repos/{p}/commits/{sha}/comments")),
        author: None,
        committer: None,
        parents: c
            .parents
            .iter()
            .map(|x| ParentBody {
                sha: x.as_str().to_owned(),
                url: u.url(&format!("/repos/{p}/commits/{}", x.as_str())),
                html_url: u.html(&format!("/{p}/commit/{}", x.as_str())),
            })
            .collect(),
        stats: None,
        files: None,
    }
}

/// `condensed_diff_entry_hash`. The sha in the blob/raw/contents URLs is the
/// commit (or the parent for removed files), as in `diff_sha_and_path`.
pub fn file(urls: &Urls, commit: &Commit, d: &DiffEntry) -> FileBody {
    let p = &urls.repo_path;
    let removed = d.status == DiffStatus::Removed;
    let parent = commit.parents.first().map(|o| o.as_str().to_owned()).unwrap_or_default();
    let (ref_sha, path) = if removed {
        (parent, d.old_path.clone().unwrap_or_else(|| d.path.clone()))
    } else {
        (commit.oid.as_str().to_owned(), d.path.clone())
    };
    let link = |kind: &str| {
        (!d.is_submodule()).then(|| format!("{}/{}", addressable(&format!("{}/{p}/{kind}/{ref_sha}", urls.web)), escape_path(&path)))
    };
    let blob_sha = if removed { &d.old_oid } else { &d.new_oid };
    FileBody {
        sha: Some(blob_sha.clone()),
        filename: d.path.clone(),
        status: d.status.label(),
        additions: d.additions,
        deletions: d.deletions,
        changes: d.additions + d.deletions,
        blob_url: link("blob"),
        raw_url: link("raw"),
        contents_url: format!(
            "{}/{}?{}",
            addressable(&urls.url(&format!("/repos/{p}/contents"))),
            escape_path(&path),
            addressable(&format!("ref={}", u(&ref_sha)))
        ),
        patch: d.patch.clone().filter(|s| !s.is_empty()),
        previous_filename: if d.status == DiffStatus::Renamed { d.old_path.clone() } else { None },
    }
}

// ------------------------------------------------------------- tags

#[derive(Serialize)]
pub struct TagObject {
    pub sha: String,
    #[serde(rename = "type")]
    pub object_type: &'static str,
    pub url: String,
}

/// `tag_hash`. Note `node_id` comes first here.
#[derive(Serialize)]
pub struct TagBody {
    pub node_id: String,
    pub sha: String,
    pub url: String,
    pub tagger: ActorBody,
    pub object: TagObject,
    pub tag: String,
    pub message: String,
    pub verification: Verification,
}

pub fn tag(u: &Urls, t: &Tag) -> TagBody {
    let p = &u.repo_path;
    let tagger = match &t.tagger {
        Some(a) if !a.name.trim().is_empty() => ActorBody::from(a),
        _ => ActorBody { name: String::new(), email: String::new(), date: String::new() },
    };
    let ty = t.target_type.as_str();
    TagBody {
        node_id: object_node_id("TA", u.repo_id, t.oid.as_str()),
        sha: t.oid.as_str().to_owned(),
        url: u.url(&format!("/repos/{p}/git/tags/{}", t.oid.as_str())),
        tagger,
        object: TagObject {
            sha: t.target.as_str().to_owned(),
            object_type: ty,
            url: u.url(&format!("/repos/{p}/git/{ty}s/{}", t.target.as_str())),
        },
        tag: t.name.clone(),
        message: match &t.signature {
            Some(s) => format!("{}{s}", t.message),
            None => t.message.clone(),
        },
        verification: verification(&t.signature, &t.payload),
    }
}

// ------------------------------------------------------------- trees and blobs

#[derive(Serialize)]
pub struct TreeEntryBody {
    pub path: String,
    pub mode: String,
    #[serde(rename = "type")]
    pub object_type: &'static str,
    pub sha: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// `api_git_trees_tree_hash`.
#[derive(Serialize)]
pub struct TreeBody {
    pub sha: String,
    pub url: String,
    pub tree: Vec<TreeEntryBody>,
    pub truncated: bool,
}

pub fn tree(u: &Urls, sha: &str, entries: &[TreeEntry], truncated: bool) -> TreeBody {
    let p = &u.repo_path;
    TreeBody {
        sha: sha.to_owned(),
        url: u.url(&format!("/repos/{p}/git/trees/{sha}")),
        tree: entries
            .iter()
            .map(|e| {
                let ty = e.object_type.as_str();
                TreeEntryBody {
                    path: e.path.clone(),
                    mode: format!("{:0>6}", e.mode),
                    object_type: ty,
                    sha: e.oid.as_str().to_owned(),
                    size: if e.object_type == gitvault_core::refs::ObjectType::Blob { Some(e.size.unwrap_or(0)) } else { None },
                    url: (!e.is_submodule()).then(|| u.url(&format!("/repos/{p}/git/{ty}s/{}", e.oid.as_str()))),
                }
            })
            .collect(),
        truncated,
    }
}

/// `grit_blob_hash`.
#[derive(Serialize)]
pub struct BlobBody {
    pub sha: String,
    pub node_id: String,
    pub size: u64,
    pub url: String,
    pub content: String,
    pub encoding: &'static str,
}

pub fn blob(u: &Urls, sha: &str, size: u64, data: &[u8]) -> BlobBody {
    BlobBody {
        sha: sha.to_owned(),
        node_id: object_node_id("B", u.repo_id, sha),
        size,
        url: u.url(&format!("/repos/{}/git/blobs/{sha}", u.repo_path)),
        content: encode64(data),
        encoding: "base64",
    }
}

// ------------------------------------------------------------- contents

#[derive(Serialize)]
pub struct Links {
    #[serde(rename = "self")]
    pub self_: String,
    pub git: Option<String>,
    pub html: Option<String>,
}

/// `content_hash` (common keys, then type-specific ones, then `_links`).
#[derive(Serialize)]
pub struct ContentBody {
    pub name: String,
    pub path: String,
    pub sha: String,
    pub size: u64,
    pub url: String,
    pub html_url: Option<String>,
    pub git_url: Option<String>,
    pub download_url: Option<String>,
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submodule_git_url: Option<Option<String>>,
    pub _links: Links,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<ContentBody>>,
}

/// Legacy `RAW_OBJECT_ONLY_BLOB_SIZE`: inline content only below 1 MB.
pub const RAW_OBJECT_ONLY_BLOB_SIZE: u64 = 1024 * 1024;

pub struct ContentCtx<'a> {
    pub urls: &'a Urls,
    pub git_ref: &'a str,
}

impl ContentCtx<'_> {
    fn common(&self, e: &TreeEntry, size: u64, kind: &'static str) -> ContentBody {
        let p = &self.urls.repo_path;
        let url = format!(
            "{}{}?ref={}",
            addressable(&self.urls.url(&format!("/repos/{p}/contents/"))),
            u(&e.path),
            u(self.git_ref)
        );
        ContentBody {
            name: e.name().to_owned(),
            path: e.path.clone(),
            sha: e.oid.as_str().to_owned(),
            size,
            url,
            html_url: None,
            git_url: None,
            download_url: None,
            kind,
            target: None,
            content: None,
            encoding: None,
            submodule_git_url: None,
            _links: Links { self_: String::new(), git: None, html: None },
            entries: None,
        }
    }

    fn finish(mut b: ContentBody) -> ContentBody {
        b._links = Links { self_: b.url.clone(), git: b.git_url.clone(), html: b.html_url.clone() };
        b
    }

    pub fn dir(&self, e: &TreeEntry) -> ContentBody {
        let mut b = self.common(e, 0, "dir");
        b.html_url = Some(format!(
            "{}{}",
            addressable(&format!("{}/tree/{}/", self.urls.permalink(), self.git_ref)),
            u(&e.path)
        ));
        b.git_url = Some(self.urls.url(&format!("/repos/{}/git/trees/{}", self.urls.repo_path, e.oid.as_str())));
        Self::finish(b)
    }

    /// `blob_content_hash`. `data` is `Some` for the full form. Symlinks are
    /// reported as unresolvable (`type: "symlink"`, `target`).
    pub fn file(&self, e: &TreeEntry, data: Option<&[u8]>) -> ContentBody {
        let size = e.size.unwrap_or(0);
        let mut b = self.common(e, size, if e.is_symlink() { "symlink" } else { "file" });
        let p = &self.urls.repo_path;
        b.html_url = Some(format!(
            "{}{}",
            addressable(&format!("{}/blob/{}/", self.urls.permalink(), self.git_ref)),
            u(&e.path)
        ));
        b.download_url = Some(self.download_url(&e.path));
        b.git_url = Some(self.urls.url(&format!("/repos/{p}/git/blobs/{}", e.oid.as_str())));
        if let Some(data) = data {
            if e.is_symlink() {
                b.target = Some(String::from_utf8_lossy(data).into_owned());
            } else {
                let has_content = size < RAW_OBJECT_ONLY_BLOB_SIZE;
                b.content = Some(if has_content { encode64(data) } else { String::new() });
                b.size = size;
                b.encoding = Some(if has_content { "base64" } else { "none" });
            }
        }
        Self::finish(b)
    }

    /// `submodule_content_hash`. `full` adds `submodule_git_url`. Links to
    /// submodules hosted here are not resolved, so `html_url`/`git_url` are
    /// null. Directory listings use the pre-changeset type `file`.
    pub fn submodule(&self, e: &TreeEntry, full: Option<Option<String>>) -> ContentBody {
        let kind = if full.is_some() { "submodule" } else { "file" };
        let mut b = self.common(e, 0, kind);
        b.submodule_git_url = full;
        Self::finish(b)
    }

    /// `TreeEntryRenderHelper.raw_blob_url` without tokens (no private flag yet).
    fn download_url(&self, path: &str) -> String {
        let refpart = self.git_ref.split('/').map(escape_path).collect::<Vec<_>>().join("/");
        let pathpart = path.split('/').map(escape_path).collect::<Vec<_>>().join("/");
        format!("{}/{}/{}/{}", self.urls.raw, self.urls.repo_path, refpart, pathpart)
    }

    /// One entry of a directory listing (not full).
    pub fn entry(&self, e: &TreeEntry) -> ContentBody {
        match e.object_type {
            gitvault_core::refs::ObjectType::Tree => self.dir(e),
            gitvault_core::refs::ObjectType::Commit => self.submodule(e, None),
            _ => self.file(e, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xmlschema_utc() {
        assert_eq!(time(0), "1970-01-01T00:00:00Z");
        assert_eq!(time(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(time(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn ruby_encode64_wraps_at_60() {
        assert_eq!(encode64(b""), "");
        assert_eq!(encode64(b"hello\n"), "aGVsbG8K\n");
        let long = encode64(&[0u8; 50]);
        assert_eq!(long.lines().next().unwrap().len(), 60);
        assert!(long.ends_with('\n'));
    }

    #[test]
    fn node_id_template() {
        let oid = "0123456789012345678901234567890123456789";
        let mut expected = vec![0x93, 0x00, 0x2a, 0xd9, 40];
        expected.extend_from_slice(oid.as_bytes());
        assert_eq!(object_node_id("C", RepoId::new(42).unwrap(), oid), format!("C_{}", URL_SAFE_NO_PAD.encode(expected)));
    }

    #[test]
    fn u_escapes_plus_and_question_mark() {
        assert_eq!(u("a b+c?d/é"), "a%20b%2Bc%3Fd/%C3%A9");
    }
}
