//! Git object writes for the API write endpoints: blobs (`hash-object -w`),
//! trees (a throwaway index: `read-tree`, `update-index --index-info`,
//! `write-tree`), commits (`hash-object -t commit`, so a `gpgsig` header can
//! be stored as given), annotated tags (`mktag`) and merge commits
//! (`gitvault_git::merge::GitMerger`).
//!
//! Only objects are written; they are harmless when orphaned. Moving a ref is
//! the caller's job and goes through `gitvault_core::service::UpdateRefService`
//! (fundamental 01). Built on `gitvault_git::runner::GitRunner`, so every
//! command gets the same scrubbed environment as the rest of the git adapter.

use std::future::Future;
use std::path::{Path, PathBuf};

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::{ObjectType, Oid};
use gitvault_git::merge::{GitMerger, MergeRequest, MergeResult};
use gitvault_git::runner::{GitRunner, Output};
use gitvault_git::RepoLocator;

pub use gitvault_git::merge::Ident;

/// One change to a tree, applied in order on top of the base tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeChange {
    /// Removes the entry at `path`, and everything under it for a directory.
    Delete { path: String },
    /// Puts an existing object at `path`. Mode `040000` copies a tree,
    /// `160000` records a submodule commit (which need not exist here).
    Object { path: String, mode: String, oid: Oid },
    /// Writes `data` as a blob and puts it at `path`.
    Content { path: String, mode: String, data: Vec<u8> },
}

/// A commit object to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCommit {
    pub tree: Oid,
    pub parents: Vec<Oid>,
    pub author: Ident,
    pub committer: Ident,
    pub message: String,
    /// Stored verbatim as the `gpgsig` header. Not verified.
    pub signature: Option<String>,
}

/// An annotated tag object to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewTag {
    pub name: String,
    pub target: Oid,
    pub target_type: ObjectType,
    pub tagger: Ident,
    pub message: String,
}

/// Writes git objects. Nothing here touches refs.
pub trait ObjectWriter: Send + Sync {
    /// The blob id of `data` without writing it.
    fn hash_blob<'a>(&'a self, repo: RepoId, data: &'a [u8]) -> impl Future<Output = Result<Oid, GitError>> + Send + 'a;

    fn write_blob<'a>(&'a self, repo: RepoId, data: &'a [u8]) -> impl Future<Output = Result<Oid, GitError>> + Send + 'a;

    /// Applies `changes` to `base` (a tree id; `None` for the empty tree) and
    /// writes the result. Returns the new tree id.
    fn write_tree<'a>(
        &'a self,
        repo: RepoId,
        base: Option<&'a Oid>,
        changes: &'a [TreeChange],
    ) -> impl Future<Output = Result<Oid, GitError>> + Send + 'a;

    fn write_commit<'a>(&'a self, repo: RepoId, c: &'a NewCommit) -> impl Future<Output = Result<Oid, GitError>> + Send + 'a;

    fn write_tag<'a>(&'a self, repo: RepoId, t: &'a NewTag) -> impl Future<Output = Result<Oid, GitError>> + Send + 'a;

    /// A merge commit of `req.head` into `req.base` (`GitMerger::create`).
    fn merge<'a>(&'a self, req: &'a MergeRequest) -> impl Future<Output = Result<MergeResult, GitError>> + Send + 'a;
}

/// [`ObjectWriter`] over the git CLI.
pub struct GitWriter<L> {
    runner: GitRunner,
    locator: L,
    merger: GitMerger<L>,
}

impl<L: RepoLocator + Clone> GitWriter<L> {
    /// Uses `git` from `PATH`.
    pub fn new(locator: L) -> Self {
        Self::with_binary("git", locator)
    }

    pub fn with_binary(git: impl Into<PathBuf>, locator: L) -> Self {
        let git = git.into();
        Self { runner: GitRunner::new(git.clone()), merger: GitMerger::with_binary(git, locator.clone()), locator }
    }
}

impl<L: RepoLocator> GitWriter<L> {
    fn dir(&self, repo: RepoId) -> Result<PathBuf, GitError> {
        self.locator.locate(repo).ok_or(GitError::RepoNotFound)
    }

    async fn run(&self, dir: &Path, args: &[&str], stdin: Option<&[u8]>, index: Option<&Path>) -> Result<Output, GitError> {
        let mut cmd = self.runner.cmd(dir).literal_pathspecs().args(args);
        if let Some(input) = stdin {
            cmd = cmd.stdin(input);
        }
        if let Some(index) = index {
            cmd = cmd.env("GIT_INDEX_FILE", &index.to_string_lossy());
        }
        cmd.run().await?.ok()
    }

    async fn oid_of(&self, dir: &Path, args: &[&str], stdin: &[u8]) -> Result<Oid, GitError> {
        let out = self.run(dir, args, Some(stdin), None).await?.text();
        parse_oid(&out)
    }

    async fn blob(&self, repo: RepoId, data: &[u8], write: bool) -> Result<Oid, GitError> {
        let dir = self.dir(repo)?;
        let args: &[&str] = if write { &["hash-object", "-w", "--stdin"] } else { &["hash-object", "--stdin"] };
        self.oid_of(&dir, args, data).await
    }

    /// Paths in the index at `path` or under `path/`.
    async fn indexed_under(&self, dir: &Path, index: &Path, path: &str) -> Result<Vec<String>, GitError> {
        let out = self.run(dir, &["ls-files", "-z", "--cached", "--", path], None, Some(index)).await?;
        Ok(split_z(&out.stdout).into_iter().filter(|p| p == path || p.starts_with(&format!("{path}/"))).collect())
    }

    async fn index_info(&self, dir: &Path, index: &Path, lines: &[u8]) -> Result<(), GitError> {
        if lines.is_empty() {
            return Ok(());
        }
        self.run(dir, &["update-index", "-z", "--index-info"], Some(lines), Some(index)).await?;
        Ok(())
    }

    async fn remove_under(&self, dir: &Path, index: &Path, path: &str) -> Result<(), GitError> {
        let mut lines = Vec::new();
        for p in self.indexed_under(dir, index, path).await? {
            push_info(&mut lines, "0", ZERO_OID, &p);
        }
        self.index_info(dir, index, &lines).await
    }

    async fn tree(&self, repo: RepoId, base: Option<&Oid>, changes: &[TreeChange]) -> Result<Oid, GitError> {
        let dir = self.dir(repo)?;
        let tmp = tempfile::tempdir().map_err(|e| GitError::Other(format!("temporary index: {e}")))?;
        let index = tmp.path().join("index");
        match base {
            Some(b) => self.run(&dir, &["read-tree", "--end-of-options", b.as_str()], None, Some(&index)).await?,
            None => self.run(&dir, &["read-tree", "--empty"], None, Some(&index)).await?,
        };
        for change in changes {
            match change {
                TreeChange::Delete { path } => self.remove_under(&dir, &index, path).await?,
                TreeChange::Object { path, mode, oid } if mode == "040000" => {
                    self.remove_under(&dir, &index, path).await?;
                    let out = self.run(&dir, &["ls-tree", "-r", "-z", "--end-of-options", oid.as_str()], None, None).await?;
                    let mut lines = Vec::new();
                    for entry in split_z(&out.stdout) {
                        let (meta, name) = entry.split_once('\t').ok_or_else(|| GitError::Protocol("bad ls-tree output".into()))?;
                        let mut parts = meta.split(' ');
                        let (Some(m), Some(_), Some(o)) = (parts.next(), parts.next(), parts.next()) else {
                            return Err(GitError::Protocol("bad ls-tree output".into()));
                        };
                        push_info(&mut lines, m, o, &format!("{path}/{name}"));
                    }
                    self.index_info(&dir, &index, &lines).await?;
                }
                TreeChange::Object { path, mode, oid } => {
                    let mut lines = Vec::new();
                    push_info(&mut lines, mode, oid.as_str(), path);
                    self.index_info(&dir, &index, &lines).await?;
                }
                TreeChange::Content { path, mode, data } => {
                    let oid = self.oid_of(&dir, &["hash-object", "-w", "--stdin"], data).await?;
                    let mut lines = Vec::new();
                    push_info(&mut lines, mode, oid.as_str(), path);
                    self.index_info(&dir, &index, &lines).await?;
                }
            }
        }
        let out = self.run(&dir, &["write-tree"], None, Some(&index)).await?.text();
        parse_oid(&out)
    }
}

impl<L: RepoLocator> ObjectWriter for GitWriter<L> {
    fn hash_blob<'a>(&'a self, repo: RepoId, data: &'a [u8]) -> impl Future<Output = Result<Oid, GitError>> + Send + 'a {
        self.blob(repo, data, false)
    }

    fn write_blob<'a>(&'a self, repo: RepoId, data: &'a [u8]) -> impl Future<Output = Result<Oid, GitError>> + Send + 'a {
        self.blob(repo, data, true)
    }

    fn write_tree<'a>(
        &'a self,
        repo: RepoId,
        base: Option<&'a Oid>,
        changes: &'a [TreeChange],
    ) -> impl Future<Output = Result<Oid, GitError>> + Send + 'a {
        self.tree(repo, base, changes)
    }

    async fn write_commit(&self, repo: RepoId, c: &NewCommit) -> Result<Oid, GitError> {
        let dir = self.dir(repo)?;
        self.oid_of(&dir, &["hash-object", "-t", "commit", "-w", "--stdin"], &commit_object(c)).await
    }

    async fn write_tag(&self, repo: RepoId, t: &NewTag) -> Result<Oid, GitError> {
        let dir = self.dir(repo)?;
        self.oid_of(&dir, &["mktag"], &tag_object(t)).await
    }

    fn merge<'a>(&'a self, req: &'a MergeRequest) -> impl Future<Output = Result<MergeResult, GitError>> + Send + 'a {
        self.merger.create(req)
    }
}

const ZERO_OID: &str = "0000000000000000000000000000000000000000";

fn parse_oid(out: &str) -> Result<Oid, GitError> {
    Oid::new(out.trim()).ok_or_else(|| GitError::Protocol(format!("unexpected object id: {:?}", out.trim())))
}

fn split_z(out: &[u8]) -> Vec<String> {
    out.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect()
}

/// One `update-index -z --index-info` record: `<mode> <oid>\t<path>\0`.
fn push_info(buf: &mut Vec<u8>, mode: &str, oid: &str, path: &str) {
    buf.extend_from_slice(format!("{mode} {oid}\t{path}").as_bytes());
    buf.push(0);
}

fn ident_line(kind: &str, i: &Ident) -> String {
    format!("{kind} {} <{}> {} {}\n", i.name, i.email, i.time, i.tz)
}

/// The raw commit object: headers, an optional `gpgsig` (continuation lines
/// indented by one space), a blank line, then the message.
pub fn commit_object(c: &NewCommit) -> Vec<u8> {
    let mut s = format!("tree {}\n", c.tree.as_str());
    for p in &c.parents {
        s.push_str(&format!("parent {}\n", p.as_str()));
    }
    s.push_str(&ident_line("author", &c.author));
    s.push_str(&ident_line("committer", &c.committer));
    if let Some(sig) = &c.signature {
        let sig = sig.trim_end_matches('\n');
        s.push_str("gpgsig ");
        s.push_str(&sig.replace('\n', "\n "));
        s.push('\n');
    }
    s.push('\n');
    s.push_str(&c.message);
    s.into_bytes()
}

/// The raw tag object, as `mktag` reads it.
pub fn tag_object(t: &NewTag) -> Vec<u8> {
    let mut s = format!("object {}\ntype {}\ntag {}\n", t.target.as_str(), t.target_type.as_str(), t.name);
    s.push_str(&ident_line("tagger", &t.tagger));
    s.push('\n');
    s.push_str(&t.message);
    s.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ident() -> Ident {
        Ident { name: "Ann".into(), email: "ann@example.invalid".into(), time: 1_700_000_000, tz: "+0100".into() }
    }

    #[test]
    fn commit_object_indents_the_signature() {
        let c = NewCommit {
            tree: Oid::new("4b825dc642cb6eb9a060e54bf8d69288fbee4904").unwrap(),
            parents: vec![],
            author: ident(),
            committer: ident(),
            message: "m\n".into(),
            signature: Some("-----BEGIN-----\nabc\n-----END-----\n".into()),
        };
        let text = String::from_utf8(commit_object(&c)).unwrap();
        assert_eq!(
            text,
            "tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nauthor Ann <ann@example.invalid> 1700000000 +0100\n\
             committer Ann <ann@example.invalid> 1700000000 +0100\ngpgsig -----BEGIN-----\n abc\n -----END-----\n\nm\n"
        );
    }
}
