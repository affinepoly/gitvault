//! In-memory adapters: a `repository_wikis` table and an object database
//! that implements both [`WikiReader`] and [`WikiObjectWriter`].

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::Mutex;

use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;

use crate::ports::*;

/// Wiki rows and repository facts for the audit.
#[derive(Default)]
pub struct MemWikiStore {
    rows: Mutex<BTreeMap<u64, RepositoryWiki>>,
    /// `id -> active` for repositories that exist.
    repos: Mutex<BTreeMap<u64, bool>>,
    /// Wiki repository ids are `parent + offset`.
    pub wiki_id_offset: u64,
}

impl MemWikiStore {
    pub fn new(wiki_id_offset: u64) -> Self {
        Self { wiki_id_offset, ..Default::default() }
    }

    pub fn add_repo(&self, id: u64, active: bool) {
        self.repos.lock().unwrap().insert(id, active);
    }

    pub fn row(&self, parent: RepoId) -> Option<RepositoryWiki> {
        self.rows.lock().unwrap().get(&parent.get()).cloned()
    }

    fn create_now(&self, parent: RepoId) -> Result<RepositoryWiki, StorageError> {
        let wiki = RepoId::new(parent.get() + self.wiki_id_offset).ok_or(StorageError::Other("bad id".into()))?;
        let row = RepositoryWiki { repo: WikiRepo { parent, wiki }, cache_version: 0, pushed_at: None };
        let mut rows = self.rows.lock().unwrap();
        if rows.contains_key(&parent.get()) {
            return Err(StorageError::Conflict { table: "repository_wikis" });
        }
        rows.insert(parent.get(), row.clone());
        Ok(row)
    }
}

impl WikiStore for MemWikiStore {
    fn find(&self, parent: RepoId) -> impl Future<Output = Result<Option<RepositoryWiki>, StorageError>> + Send + '_ {
        std::future::ready(Ok(self.row(parent)))
    }

    fn create(&self, parent: RepoId) -> impl Future<Output = Result<RepositoryWiki, StorageError>> + Send + '_ {
        std::future::ready(self.create_now(parent))
    }

    fn destroy(&self, parent: RepoId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.rows.lock().unwrap().remove(&parent.get());
        std::future::ready(Ok(()))
    }

    fn bump(&self, parent: RepoId, now: i64) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        if let Some(r) = self.rows.lock().unwrap().get_mut(&parent.get()) {
            r.cache_version += 1;
            r.pushed_at = Some(now);
        }
        std::future::ready(Ok(()))
    }

    fn audit<'a>(&'a self, ids: &'a [u64]) -> impl Future<Output = Result<Vec<AuditRow>, StorageError>> + Send + 'a {
        let repos = self.repos.lock().unwrap();
        let rows = self.rows.lock().unwrap();
        let out = repos
            .iter()
            .filter(|(id, _)| ids.contains(id))
            .map(|(id, active)| AuditRow { repository_id: *id, active: *active, has_wiki: rows.contains_key(id) })
            .collect();
        std::future::ready(Ok(out))
    }
}

#[derive(Clone, Debug)]
struct MemCommit {
    parent: Option<Oid>,
    files: BTreeMap<String, Oid>,
    message: String,
    committer: CommitIdentity,
}

/// Objects per wiki repository. Oids are sequential hex.
#[derive(Default)]
pub struct MemWikiObjects {
    blobs: Mutex<HashMap<Oid, Vec<u8>>>,
    commits: Mutex<HashMap<Oid, MemCommit>>,
    repos: Mutex<Vec<RepoId>>,
    next: Mutex<u64>,
    /// Makes `init` fail.
    pub fail_init: Mutex<bool>,
}

impl MemWikiObjects {
    fn oid(&self) -> Oid {
        let mut n = self.next.lock().unwrap();
        *n += 1;
        Oid::new(&format!("{:040x}", *n + 0xa000)).expect("hex oid")
    }

    pub fn initialized(&self, wiki: RepoId) -> bool {
        self.repos.lock().unwrap().contains(&wiki)
    }

    /// The paths in a commit's tree.
    pub fn paths(&self, commit: &Oid) -> Vec<String> {
        self.commits.lock().unwrap().get(commit).map(|c| c.files.keys().cloned().collect()).unwrap_or_default()
    }

    pub fn message(&self, commit: &Oid) -> Option<String> {
        self.commits.lock().unwrap().get(commit).map(|c| c.message.clone())
    }

    fn write_now(&self, parent: Option<&Oid>, message: &str, committer: &CommitIdentity, changes: &[TreeChange]) -> Result<Oid, GitError> {
        let mut files = match parent {
            Some(p) => self.commits.lock().unwrap().get(p).ok_or(GitError::Other("missing parent".into()))?.files.clone(),
            None => BTreeMap::new(),
        };
        for (path, data) in changes {
            match data {
                Some(d) => {
                    let oid = self.oid();
                    self.blobs.lock().unwrap().insert(oid.clone(), d.clone());
                    files.insert(path.clone(), oid);
                }
                None => {
                    files.remove(path);
                }
            }
        }
        let oid = self.oid();
        let c = MemCommit { parent: parent.cloned(), files, message: message.to_owned(), committer: committer.clone() };
        self.commits.lock().unwrap().insert(oid.clone(), c);
        Ok(oid)
    }

    fn history_now(&self, start: &Oid, path: &str, skip: usize, max: usize) -> Vec<WikiCommit> {
        let commits = self.commits.lock().unwrap();
        let mut out = Vec::new();
        let mut cur = Some(start.clone());
        while let Some(oid) = cur {
            let Some(c) = commits.get(&oid) else { break };
            let before = c.parent.as_ref().and_then(|p| commits.get(p)).and_then(|p| p.files.get(path));
            if c.files.get(path) != before {
                out.push(WikiCommit {
                    oid: oid.clone(),
                    message: c.message.clone(),
                    author_name: c.committer.name.clone(),
                    author_email: c.committer.email.clone(),
                    time: c.committer.time,
                });
            }
            cur = c.parent.clone();
        }
        out.into_iter().skip(skip).take(max).collect()
    }
}

impl WikiReader for MemWikiObjects {
    fn files<'a>(
        &'a self,
        _wiki: RepoId,
        commit: &'a Oid,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<WikiFile>, GitError>> + Send + 'a {
        let files = self
            .commits
            .lock()
            .unwrap()
            .get(commit)
            .map(|c| c.files.iter().take(limit).map(|(p, o)| WikiFile { path: p.clone(), oid: o.clone() }).collect())
            .unwrap_or_default();
        std::future::ready(Ok(files))
    }

    fn read<'a>(&'a self, _wiki: RepoId, blob: &'a Oid) -> impl Future<Output = Result<Option<Vec<u8>>, GitError>> + Send + 'a {
        std::future::ready(Ok(self.blobs.lock().unwrap().get(blob).cloned()))
    }

    fn history<'a>(
        &'a self,
        _wiki: RepoId,
        start: &'a Oid,
        path: &'a str,
        skip: usize,
        max: usize,
    ) -> impl Future<Output = Result<Vec<WikiCommit>, GitError>> + Send + 'a {
        std::future::ready(Ok(self.history_now(start, path, skip, max)))
    }
}

impl WikiObjectWriter for MemWikiObjects {
    fn create_tree_changes<'a>(
        &'a self,
        _wiki: RepoId,
        parent: Option<&'a Oid>,
        message: &'a str,
        committer: &'a CommitIdentity,
        changes: &'a [TreeChange],
    ) -> impl Future<Output = Result<Oid, GitError>> + Send + 'a {
        std::future::ready(self.write_now(parent, message, committer, changes))
    }

    fn init<'a>(&'a self, wiki: RepoId) -> impl Future<Output = Result<(), GitError>> + Send + 'a {
        let res = if *self.fail_init.lock().unwrap() {
            Err(GitError::Unreachable)
        } else {
            let mut r = self.repos.lock().unwrap();
            if !r.contains(&wiki) {
                r.push(wiki);
            }
            Ok(())
        };
        std::future::ready(res)
    }
}
