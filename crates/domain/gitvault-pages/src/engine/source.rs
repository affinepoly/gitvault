//! Reading a site's source tree from git.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;

use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::refs::{ObjectType, Oid};
use gitvault_git::objects::{Lookup, ObjectReader};

/// What a tree entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular or executable file.
    File,
    /// A symbolic link (mode `120000`); its blob holds the target.
    Symlink,
    /// A directory.
    Directory,
    /// A submodule (a commit entry).
    Submodule,
}

/// One entry of a recursive listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceEntry {
    /// The path relative to the listed directory, as git reports it (not
    /// validated yet).
    pub path: String,
    pub kind: EntryKind,
    pub oid: Oid,
    /// Blob size; `None` for directories and submodules.
    pub size: Option<u64>,
}

/// A recursive listing of the source directory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceListing {
    pub entries: Vec<SourceEntry>,
    /// The listing stopped at the reader's limit.
    pub truncated: bool,
}

/// Read access to the repository a site is built from. Objects are read
/// through the git layer; nothing is checked out on disk.
pub trait SourceTree: Send + Sync {
    /// The commit at the tip of a branch.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `branch`: the branch name, without `refs/heads/`.
    ///
    /// # Returns
    /// The commit, or `None` when the branch does not exist.
    ///
    /// # Errors
    /// On git failures.
    fn branch_tip<'a>(&'a self, repo: RepoId, branch: &'a str) -> impl Future<Output = Result<Option<Oid>, StorageError>> + Send + 'a;

    /// Lists a directory of a commit recursively.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `commit`: the commit.
    /// - `dir`: the directory, without leading or trailing `/` (`""` for
    ///   the root).
    ///
    /// # Returns
    /// The listing, or `None` when `dir` is not a directory of the commit.
    ///
    /// # Errors
    /// On git failures.
    fn list<'a>(
        &'a self,
        repo: RepoId,
        commit: &'a Oid,
        dir: &'a str,
    ) -> impl Future<Output = Result<Option<SourceListing>, StorageError>> + Send + 'a;

    /// Reads a blob of at most `max` bytes.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `blob`: the blob id.
    /// - `max`: the largest size read.
    ///
    /// # Returns
    /// The bytes, or `None` when the blob is missing or larger than `max`
    /// (its size is checked before it is inflated).
    ///
    /// # Errors
    /// On git failures.
    fn read<'a>(&'a self, repo: RepoId, blob: &'a Oid, max: u64) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a;
}

impl<T: SourceTree> SourceTree for std::sync::Arc<T> {
    fn branch_tip<'a>(&'a self, repo: RepoId, branch: &'a str) -> impl Future<Output = Result<Option<Oid>, StorageError>> + Send + 'a {
        (**self).branch_tip(repo, branch)
    }
    fn list<'a>(
        &'a self,
        repo: RepoId,
        commit: &'a Oid,
        dir: &'a str,
    ) -> impl Future<Output = Result<Option<SourceListing>, StorageError>> + Send + 'a {
        (**self).list(repo, commit, dir)
    }
    fn read<'a>(&'a self, repo: RepoId, blob: &'a Oid, max: u64) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a {
        (**self).read(repo, blob, max)
    }
}

/// [`SourceTree`] over `gitvault-git`'s object reader (`git ls-tree`,
/// `git cat-file`, argument vectors only, no shell).
pub struct GitSourceTree<O> {
    pub objects: O,
}

impl<O: ObjectReader> GitSourceTree<O> {
    fn storage(e: GitError) -> StorageError {
        StorageError::Other(format!("git: {e:?}"))
    }

    async fn tip(&self, repo: RepoId, branch: &str) -> Result<Option<Oid>, StorageError> {
        if branch.is_empty() || branch.starts_with('-') {
            return Ok(None);
        }
        match self.objects.resolve(repo, &format!("refs/heads/{branch}")).await {
            Ok(o) => Ok(o),
            Err(GitError::RepoNotFound) => Ok(None),
            Err(e) => Err(Self::storage(e)),
        }
    }

    async fn listing(&self, repo: RepoId, commit: &Oid, dir: &str) -> Result<Option<SourceListing>, StorageError> {
        let tree = if dir.is_empty() {
            commit.clone()
        } else {
            match self.objects.entry_at(repo, commit, dir).await.map_err(Self::storage)? {
                Some(e) if e.object_type == ObjectType::Tree => e.oid,
                _ => return Ok(None),
            }
        };
        let listing = match self.objects.list_tree(repo, &tree, true).await.map_err(Self::storage)? {
            Lookup::Found(l) => l,
            _ => return Ok(None),
        };
        let entries = listing
            .entries
            .into_iter()
            .map(|e| SourceEntry {
                kind: if e.is_symlink() {
                    EntryKind::Symlink
                } else {
                    match e.object_type {
                        ObjectType::Tree => EntryKind::Directory,
                        ObjectType::Commit => EntryKind::Submodule,
                        _ => EntryKind::File,
                    }
                },
                path: e.path,
                oid: e.oid,
                size: e.size,
            })
            .collect();
        Ok(Some(SourceListing { entries, truncated: listing.truncated }))
    }

    async fn blob(&self, repo: RepoId, blob: &Oid, max: u64) -> Result<Option<Vec<u8>>, StorageError> {
        match self.objects.read_blob(repo, blob, max).await.map_err(Self::storage)? {
            Lookup::Found(b) if b.size <= max && b.data.len() as u64 == b.size => Ok(Some(b.data)),
            _ => Ok(None),
        }
    }
}

impl<O: ObjectReader> SourceTree for GitSourceTree<O> {
    fn branch_tip<'a>(&'a self, repo: RepoId, branch: &'a str) -> impl Future<Output = Result<Option<Oid>, StorageError>> + Send + 'a {
        self.tip(repo, branch)
    }
    fn list<'a>(
        &'a self,
        repo: RepoId,
        commit: &'a Oid,
        dir: &'a str,
    ) -> impl Future<Output = Result<Option<SourceListing>, StorageError>> + Send + 'a {
        self.listing(repo, commit, dir)
    }
    fn read<'a>(&'a self, repo: RepoId, blob: &'a Oid, max: u64) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a {
        self.blob(repo, blob, max)
    }
}

/// A file of a [`MemSourceTree`] commit.
#[derive(Clone, Debug)]
pub struct MemEntry {
    /// The path from the repository root.
    pub path: String,
    pub kind: EntryKind,
    /// File content or link target.
    pub content: Vec<u8>,
}

/// [`SourceTree`] in memory, for tests: commits are lists of entries,
/// directories are implied by the paths.
#[derive(Default)]
pub struct MemSourceTree {
    branches: Mutex<HashMap<(u64, String), Oid>>,
    commits: Mutex<HashMap<String, Vec<MemEntry>>>,
    blobs: Mutex<HashMap<String, Vec<u8>>>,
}

impl MemSourceTree {
    /// A fake object id for content.
    ///
    /// # Parameters:
    /// - `data`: the content.
    ///
    /// # Returns
    /// 40 hex digits derived from the content.
    pub fn oid_of(data: &[u8]) -> Oid {
        let d = super::manifest::Digest::of(data);
        Oid::new(&d.as_str()[..40]).expect("hex")
    }

    /// Records a commit and moves a branch to it.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `branch`: the branch.
    /// - `entries`: the commit's files, links and submodules.
    ///
    /// # Returns
    /// The commit id.
    pub fn commit(&self, repo: RepoId, branch: &str, entries: Vec<MemEntry>) -> Oid {
        let mut seed = Vec::new();
        for e in &entries {
            seed.extend_from_slice(e.path.as_bytes());
            seed.push(0);
            seed.extend_from_slice(&e.content);
            seed.push(0);
            self.blobs.lock().unwrap().insert(Self::oid_of(&e.content).as_str().to_owned(), e.content.clone());
        }
        seed.extend_from_slice(&repo.get().to_be_bytes());
        seed.extend_from_slice(branch.as_bytes());
        let id = Self::oid_of(&seed);
        self.commits.lock().unwrap().insert(id.as_str().to_owned(), entries);
        self.branches.lock().unwrap().insert((repo.get(), branch.to_owned()), id.clone());
        id
    }

    fn listing(&self, commit: &Oid, dir: &str) -> Option<SourceListing> {
        let commits = self.commits.lock().unwrap();
        let entries = commits.get(commit.as_str())?;
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        if !dir.is_empty() && !entries.iter().any(|e| e.path.starts_with(&prefix)) {
            return None;
        }
        let mut out: Vec<SourceEntry> = Vec::new();
        let mut dirs: std::collections::BTreeSet<String> = Default::default();
        for e in entries.iter().filter(|e| e.path.starts_with(&prefix)) {
            let rel = &e.path[prefix.len()..];
            let mut acc = String::new();
            let parts: Vec<&str> = rel.split('/').collect();
            for p in &parts[..parts.len() - 1] {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(p);
                dirs.insert(acc.clone());
            }
            out.push(SourceEntry {
                path: rel.to_owned(),
                kind: e.kind,
                oid: Self::oid_of(&e.content),
                size: (e.kind != EntryKind::Submodule).then_some(e.content.len() as u64),
            });
        }
        for d in dirs {
            out.push(SourceEntry { path: d.clone(), kind: EntryKind::Directory, oid: Self::oid_of(d.as_bytes()), size: None });
        }
        Some(SourceListing { entries: out, truncated: false })
    }
}

impl SourceTree for MemSourceTree {
    fn branch_tip<'a>(&'a self, repo: RepoId, branch: &'a str) -> impl Future<Output = Result<Option<Oid>, StorageError>> + Send + 'a {
        std::future::ready(Ok(self.branches.lock().unwrap().get(&(repo.get(), branch.to_owned())).cloned()))
    }
    fn list<'a>(
        &'a self,
        _repo: RepoId,
        commit: &'a Oid,
        dir: &'a str,
    ) -> impl Future<Output = Result<Option<SourceListing>, StorageError>> + Send + 'a {
        std::future::ready(Ok(self.listing(commit, dir)))
    }
    fn read<'a>(&'a self, _repo: RepoId, blob: &'a Oid, max: u64) -> impl Future<Output = Result<Option<Vec<u8>>, StorageError>> + Send + 'a {
        let data = self.blobs.lock().unwrap().get(blob.as_str()).filter(|d| d.len() as u64 <= max).cloned();
        std::future::ready(Ok(data))
    }
}
