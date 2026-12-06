//! [`GistGit`] over `gitvault-git`'s public `GitRunner` and `RepoLocator`.
//! Only object commands run here (`hash-object`, `mktree`, `commit-tree`,
//! `ls-tree`, `cat-file`, `log`, `rev-parse`, `fetch` without a ref
//! destination); refs move only through [`crate::ports::GistRefs`].

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use gitvault_git::runner::GitRunner;
use gitvault_git::{FlatLocator, RepoLocator};

use crate::model::{ChangeStats, HistoryEntry};
use crate::ports::{Author, GistGit, GitStoreError, Stage, StoredFile};

/// Largest output read from one command.
const MAX_OUTPUT: usize = 256 * 1024 * 1024;

/// Where a new gist repository goes. `RepoLocator` only finds existing ones.
pub trait GistRepoPlacement: RepoLocator {
    fn place(&self, repo: RepoId) -> std::path::PathBuf;
}

impl GistRepoPlacement for FlatLocator {
    fn place(&self, repo: RepoId) -> std::path::PathBuf {
        self.path_for(repo)
    }
}

pub struct CliGistGit<L> {
    pub runner: GitRunner,
    pub locator: L,
}

impl<L: GistRepoPlacement> CliGistGit<L> {
    pub fn new(locator: L) -> Self {
        Self { runner: GitRunner::new("git"), locator }
    }

    fn path(&self, repo: RepoId) -> Result<std::path::PathBuf, GitStoreError> {
        self.locator.locate(repo).ok_or(GitStoreError::RepoNotFound)
    }

    async fn tree_entries(&self, repo: RepoId, commit: &Oid) -> Result<Vec<(String, Oid)>, GitStoreError> {
        let dir = self.path(repo)?;
        let out = self
            .runner
            .cmd(&dir)
            .args(["ls-tree", "-z", "--end-of-options"])
            .arg(format!("{}^{{tree}}", commit.as_str()))
            .max_output(MAX_OUTPUT)
            .run()
            .await
            .and_then(|o| o.ok())
            .map_err(other)?;
        let mut entries = Vec::new();
        for rec in out.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let rec = String::from_utf8_lossy(rec);
            let (meta, name) = rec.split_once('\t').ok_or_else(|| GitStoreError::Other("bad ls-tree".into()))?;
            let mut parts = meta.split(' ');
            let (_mode, kind, oid) = (parts.next(), parts.next(), parts.next());
            if kind != Some("blob") {
                continue;
            }
            let oid = oid.and_then(Oid::new).ok_or_else(|| GitStoreError::Other("bad oid".into()))?;
            entries.push((name.to_string(), oid));
        }
        Ok(entries)
    }

    async fn hash_blob(&self, dir: &std::path::Path, data: &[u8]) -> Result<Oid, GitStoreError> {
        let out = self
            .runner
            .cmd(dir)
            .args(["hash-object", "-w", "--stdin"])
            .stdin(data.to_vec())
            .run()
            .await
            .and_then(|o| o.ok())
            .map_err(other)?;
        Oid::new(out.text().trim()).ok_or_else(|| GitStoreError::Other("bad blob oid".into()))
    }
}

fn other(e: GitError) -> GitStoreError {
    match e {
        GitError::RepoNotFound => GitStoreError::RepoNotFound,
        e => GitStoreError::Other(format!("{e:?}")),
    }
}

fn hex_rev(rev: &str) -> bool {
    (4..=64).contains(&rev.len()) && rev.bytes().all(|b| b.is_ascii_hexdigit())
}

impl<L: GistRepoPlacement> GistGit for CliGistGit<L> {
    async fn init(&self, repo: RepoId) -> Result<(), GitStoreError> {
        let dir = self.locator.place(repo);
        self.runner.global().args(["init", "--bare", "-q"]).arg(&dir).run().await.and_then(|o| o.ok()).map_err(other)?;
        Ok(())
    }

    async fn import(&self, repo: RepoId, from: RepoId, oid: &Oid) -> Result<(), GitStoreError> {
        let dir = self.path(repo)?;
        let src = self.path(from)?;
        // No refspec destination: only FETCH_HEAD is written.
        self.runner
            .cmd(&dir)
            .args(["fetch", "-q", "--no-tags", "--no-write-fetch-head"])
            .arg(&src)
            .arg(oid.as_str())
            .run()
            .await
            .and_then(|o| o.ok())
            .map_err(other)?;
        Ok(())
    }

    async fn commit(
        &self,
        repo: RepoId,
        parent: Option<&Oid>,
        stages: &[Stage],
        author: &Author,
    ) -> Result<Oid, GitStoreError> {
        let dir = self.path(repo)?;
        let mut tree = match parent {
            Some(p) => self.tree_entries(repo, p).await?,
            None => Vec::new(),
        };
        for stage in stages {
            match stage {
                Stage::Add { name, data } => {
                    let oid = self.hash_blob(&dir, data).await?;
                    tree.retain(|(n, _)| n != name);
                    tree.push((name.clone(), oid));
                }
                Stage::Remove { name } => {
                    let before = tree.len();
                    tree.retain(|(n, _)| n != name);
                    if tree.len() == before {
                        return Err(GitStoreError::MissingFile(name.clone()));
                    }
                }
                Stage::Move { from, to, data } => {
                    let before = tree.len();
                    tree.retain(|(n, _)| n != from);
                    if tree.len() == before {
                        return Err(GitStoreError::MissingFile(from.clone()));
                    }
                    let oid = self.hash_blob(&dir, data).await?;
                    tree.retain(|(n, _)| n != to);
                    tree.push((to.clone(), oid));
                }
            }
        }
        let mut input = Vec::new();
        for (name, oid) in &tree {
            input.extend_from_slice(format!("100644 blob {}\t{}", oid.as_str(), name).as_bytes());
            input.push(0);
        }
        let out = self
            .runner
            .cmd(&dir)
            .args(["mktree", "-z"])
            .stdin(input)
            .run()
            .await
            .and_then(|o| o.ok())
            .map_err(other)?;
        let tree_oid = out.text().trim().to_string();
        let date = format!("{} +0000", author.time);
        let mut cmd = self.runner.cmd(&dir).args(["commit-tree", "-m", ""]);
        if let Some(p) = parent {
            cmd = cmd.args(["-p", p.as_str()]);
        }
        let out = cmd
            .arg(&tree_oid)
            .env("GIT_AUTHOR_NAME", &author.name)
            .env("GIT_AUTHOR_EMAIL", &author.email)
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_NAME", &author.name)
            .env("GIT_COMMITTER_EMAIL", &author.email)
            .env("GIT_COMMITTER_DATE", &date)
            .run()
            .await
            .and_then(|o| o.ok())
            .map_err(other)?;
        Oid::new(out.text().trim()).ok_or_else(|| GitStoreError::Other("bad commit oid".into()))
    }

    async fn files(&self, repo: RepoId, commit: &Oid) -> Result<Vec<StoredFile>, GitStoreError> {
        let dir = self.path(repo)?;
        let entries = self.tree_entries(repo, commit).await?;
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let mut input = String::new();
        for (_, oid) in &entries {
            input.push_str(oid.as_str());
            input.push('\n');
        }
        let out = self
            .runner
            .cmd(&dir)
            .args(["cat-file", "--batch"])
            .stdin(input.into_bytes())
            .max_output(MAX_OUTPUT)
            .run()
            .await
            .and_then(|o| o.ok())
            .map_err(other)?;
        let mut rest: &[u8] = &out.stdout;
        let mut files = Vec::new();
        for (name, oid) in entries {
            let nl = rest.iter().position(|b| *b == b'\n').ok_or_else(|| GitStoreError::Other("bad cat-file".into()))?;
            let header = String::from_utf8_lossy(&rest[..nl]).into_owned();
            let size: usize = header
                .rsplit(' ')
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| GitStoreError::Other(format!("bad cat-file header {header}")))?;
            let start = nl + 1;
            let data = rest.get(start..start + size).ok_or_else(|| GitStoreError::Other("short cat-file".into()))?;
            files.push(StoredFile { name, oid, data: data.to_vec() });
            rest = rest.get(start + size + 1..).unwrap_or_default();
        }
        Ok(files)
    }

    async fn resolve(&self, repo: RepoId, rev: &str) -> Result<Option<Oid>, GitStoreError> {
        if !hex_rev(rev) {
            return Ok(None);
        }
        let dir = self.path(repo)?;
        let out = self
            .runner
            .cmd(&dir)
            .args(["rev-parse", "--verify", "--quiet", "--end-of-options"])
            .arg(format!("{rev}^{{commit}}"))
            .run()
            .await
            .map_err(other)?;
        if !out.success() {
            return Ok(None);
        }
        Ok(Oid::new(out.text().trim()))
    }

    async fn history(&self, repo: RepoId, from: &Oid, skip: usize, limit: usize) -> Result<Vec<HistoryEntry>, GitStoreError> {
        let dir = self.path(repo)?;
        let out = self
            .runner
            .cmd(&dir)
            .args(["log", "--first-parent", "--numstat", "--no-renames", "--format=%x1e%H%x00%an%x00%ae%x00%at"])
            .arg(format!("--skip={skip}"))
            .arg(format!("--max-count={limit}"))
            .arg("--end-of-options")
            .arg(from.as_str())
            .max_output(MAX_OUTPUT)
            .run()
            .await
            .and_then(|o| o.ok())
            .map_err(other)?;
        let text = out.text();
        let mut entries = Vec::new();
        for rec in text.split('\u{1e}').filter(|r| !r.trim().is_empty()) {
            let mut lines = rec.lines();
            let head = lines.next().unwrap_or_default();
            let f: Vec<&str> = head.split('\0').collect();
            if f.len() != 4 {
                return Err(GitStoreError::Other("bad log record".into()));
            }
            let mut stats = ChangeStats { additions: 0, deletions: 0 };
            for l in lines.filter(|l| !l.is_empty()) {
                let mut p = l.split('\t');
                stats.additions += p.next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
                stats.deletions += p.next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
            }
            entries.push(HistoryEntry {
                oid: Oid::new(f[0]).ok_or_else(|| GitStoreError::Other("bad oid".into()))?,
                author_name: f[1].to_string(),
                author_email: f[2].to_string(),
                authored_at: f[3].parse().unwrap_or(0),
                stats: Some(stats),
            });
        }
        Ok(entries)
    }
}
