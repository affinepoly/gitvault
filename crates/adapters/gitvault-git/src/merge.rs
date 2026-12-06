//! Merge, squash and rebase commits for pull requests, using git plumbing.
//!
//! This writes objects only. Moving the base branch is the caller's job, and
//! it goes through `gitvault_core::UpdateRefService` (fundamental 01).
//!
//! Legacy builds these through GitRPC (`rewrite_merge_commit` with
//! `squash: false|true`, and `update_committer_info` for rebase merges; see
//! packages/pull_requests/app/models/pull_request/merge.rb). Here:
//!
//! - merge: `git merge-tree --write-tree base head`, then `commit-tree` with
//!   parents `[base, head]`;
//! - squash: the same tree, one parent `base`;
//! - rebase: each non-merge commit of `head ^base`, oldest first, is replayed
//!   onto the new tip with a three-way `merge-tree` whose merge base is the
//!   commit's first parent. git 2.39 has no `merge-tree --merge-base`, so the
//!   base is forced by giving both sides a synthetic parentless parent whose
//!   tree is the original parent's tree. Authors and messages are kept; the
//!   committer is the merging actor.
//!
//! Requires git 2.38 or newer (`merge-tree --write-tree`). Commit signing is
//! not supported. Cross-repository heads must already be readable from the
//! base repository (shared network storage or a fetched `refs/pull/N/head`).

use std::path::{Path, PathBuf};
use std::process::Stdio;

use gitvault_core::error::GitError;
use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use tokio::process::Command;

use crate::RepoLocator;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Merge,
    Squash,
    Rebase,
}

/// A git identity: name, email, epoch seconds and an offset such as `+0000`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ident {
    pub name: String,
    pub email: String,
    pub time: i64,
    pub tz: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRequest {
    pub repo: RepoId,
    pub method: Method,
    pub base: Oid,
    pub head: Oid,
    /// Message for merge and squash commits.
    pub message: String,
    /// Author for merge and squash commits.
    pub author: Ident,
    pub committer: Ident,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeResult {
    Created(Oid),
    Conflict { paths: Vec<String> },
}

pub struct GitMerger<L> {
    git: PathBuf,
    locator: L,
}

struct Out {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

const SCRUBBED_ENV: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_CEILING_DIRECTORIES",
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_AUTHOR_DATE",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
    "GIT_COMMITTER_DATE",
];

impl<L: RepoLocator> GitMerger<L> {
    pub fn new(locator: L) -> Self {
        Self::with_binary("git", locator)
    }

    pub fn with_binary(git: impl Into<PathBuf>, locator: L) -> Self {
        Self {
            git: git.into(),
            locator,
        }
    }

    pub async fn create(&self, req: &MergeRequest) -> Result<MergeResult, GitError> {
        let dir = self
            .locator
            .locate(req.repo)
            .ok_or(GitError::RepoNotFound)?;
        match req.method {
            Method::Merge | Method::Squash => {
                let tree = match self
                    .merge_tree(&dir, req.base.as_str(), req.head.as_str())
                    .await?
                {
                    Ok(tree) => tree,
                    Err(paths) => return Ok(MergeResult::Conflict { paths }),
                };
                let parents: Vec<&str> = if req.method == Method::Merge {
                    vec![req.base.as_str(), req.head.as_str()]
                } else {
                    vec![req.base.as_str()]
                };
                let oid = self
                    .commit_tree(
                        &dir,
                        &tree,
                        &parents,
                        &req.message,
                        &req.author,
                        &req.committer,
                    )
                    .await?;
                Ok(MergeResult::Created(oid))
            }
            Method::Rebase => self.rebase(&dir, req).await,
        }
    }

    async fn rebase(&self, dir: &Path, req: &MergeRequest) -> Result<MergeResult, GitError> {
        let exclude = format!("^{}", req.base.as_str());
        let list = self
            .ok(
                dir,
                &[
                    "rev-list",
                    "--reverse",
                    "--topo-order",
                    "--no-merges",
                    "--end-of-options",
                    req.head.as_str(),
                    &exclude,
                ],
                &[],
            )
            .await?;
        let mut tip = req.base.as_str().to_owned();
        for commit in list.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let parent_tree = match self
                .ok(
                    dir,
                    &[
                        "rev-parse",
                        "--verify",
                        "--end-of-options",
                        &format!("{commit}^^{{tree}}"),
                    ],
                    &[],
                )
                .await
            {
                Ok(t) => t.trim().to_owned(),
                Err(_) => self.empty_tree(dir).await?,
            };
            let commit_tree = self
                .ok(
                    dir,
                    &[
                        "rev-parse",
                        "--verify",
                        "--end-of-options",
                        &format!("{commit}^{{tree}}"),
                    ],
                    &[],
                )
                .await?;
            let tip_tree = self
                .ok(
                    dir,
                    &[
                        "rev-parse",
                        "--verify",
                        "--end-of-options",
                        &format!("{tip}^{{tree}}"),
                    ],
                    &[],
                )
                .await?;
            let fixed = Ident {
                name: "gitvault".into(),
                email: "gitvault@localhost".into(),
                time: 0,
                tz: "+0000".into(),
            };
            let base = self
                .commit_tree(dir, &parent_tree, &[], "base", &fixed, &fixed)
                .await?;
            let ours = self
                .commit_tree(
                    dir,
                    tip_tree.trim(),
                    &[base.as_str()],
                    "ours",
                    &fixed,
                    &fixed,
                )
                .await?;
            let theirs = self
                .commit_tree(
                    dir,
                    commit_tree.trim(),
                    &[base.as_str()],
                    "theirs",
                    &fixed,
                    &fixed,
                )
                .await?;
            let tree = match self.merge_tree(dir, ours.as_str(), theirs.as_str()).await? {
                Ok(tree) => tree,
                Err(paths) => return Ok(MergeResult::Conflict { paths }),
            };
            let meta = self
                .ok(
                    dir,
                    &[
                        "log",
                        "-1",
                        "--format=%an%x00%ae%x00%ad%x00%B",
                        "--date=raw",
                        "--end-of-options",
                        commit,
                    ],
                    &[],
                )
                .await?;
            let mut parts = meta.splitn(4, '\0');
            let (Some(name), Some(email), Some(date), Some(message)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                return Err(GitError::Protocol(format!(
                    "unexpected log output for {commit}"
                )));
            };
            let mut date = date.split_whitespace();
            let author = Ident {
                name: name.to_owned(),
                email: email.to_owned(),
                time: date.next().and_then(|t| t.parse().ok()).unwrap_or(0),
                tz: date.next().unwrap_or("+0000").to_owned(),
            };
            let new = self
                .commit_tree(
                    dir,
                    &tree,
                    &[tip.as_str()],
                    message.trim_end_matches('\n'),
                    &author,
                    &req.committer,
                )
                .await?;
            tip = new.as_str().to_owned();
        }
        Oid::new(&tip)
            .map(MergeResult::Created)
            .ok_or_else(|| GitError::Protocol("bad oid".into()))
    }

    async fn empty_tree(&self, dir: &Path) -> Result<String, GitError> {
        Ok(self.ok(dir, &["mktree"], &[]).await?.trim().to_owned())
    }

    /// `Ok(Ok(tree))` when clean, `Ok(Err(paths))` on conflicts.
    async fn merge_tree(
        &self,
        dir: &Path,
        ours: &str,
        theirs: &str,
    ) -> Result<Result<String, Vec<String>>, GitError> {
        let out = self
            .run(
                dir,
                &[
                    "merge-tree",
                    "--write-tree",
                    "--name-only",
                    "--no-messages",
                    ours,
                    theirs,
                ],
                &[],
            )
            .await?;
        let mut lines = out.stdout.lines();
        match out.code {
            Some(0) => {
                let tree = lines.next().unwrap_or_default().trim().to_owned();
                Ok(Ok(tree))
            }
            Some(1) => {
                lines.next();
                let mut paths: Vec<String> =
                    lines.map(str::to_owned).filter(|l| !l.is_empty()).collect();
                paths.dedup();
                Ok(Err(paths))
            }
            _ => Err(GitError::Protocol(out.stderr)),
        }
    }

    async fn commit_tree(
        &self,
        dir: &Path,
        tree: &str,
        parents: &[&str],
        message: &str,
        author: &Ident,
        committer: &Ident,
    ) -> Result<Oid, GitError> {
        let mut args: Vec<&str> = vec!["commit-tree", tree];
        for p in parents {
            args.push("-p");
            args.push(p);
        }
        args.push("-m");
        args.push(message);
        let a_date = format!("@{} {}", author.time, author.tz);
        let c_date = format!("@{} {}", committer.time, committer.tz);
        let env = [
            ("GIT_AUTHOR_NAME", author.name.as_str()),
            ("GIT_AUTHOR_EMAIL", author.email.as_str()),
            ("GIT_AUTHOR_DATE", a_date.as_str()),
            ("GIT_COMMITTER_NAME", committer.name.as_str()),
            ("GIT_COMMITTER_EMAIL", committer.email.as_str()),
            ("GIT_COMMITTER_DATE", c_date.as_str()),
        ];
        let out = self.ok(dir, &args, &env).await?;
        Oid::new(out.trim())
            .ok_or_else(|| GitError::Protocol(format!("unexpected commit-tree output: {out:?}")))
    }

    async fn ok(
        &self,
        dir: &Path,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Result<String, GitError> {
        let out = self.run(dir, args, env).await?;
        if out.code == Some(0) {
            Ok(out.stdout)
        } else {
            Err(GitError::Protocol(out.stderr))
        }
    }

    async fn run(&self, dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<Out, GitError> {
        let mut cmd = Command::new(&self.git);
        cmd.arg("--git-dir")
            .arg(dir)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C");
        for var in SCRUBBED_ENV {
            cmd.env_remove(var);
        }
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = cmd
            .output()
            .await
            .map_err(|e| GitError::Other(format!("failed to run git: {e}")))?;
        Ok(Out {
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FlatLocator;
    use std::process::Command as StdCommand;

    fn git(dir: &Path, args: &[&str], stdin: Option<&str>) -> String {
        use std::io::Write;
        let mut c = StdCommand::new("git");
        c.arg("--git-dir")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        c.env("GIT_AUTHOR_NAME", "A")
            .env("GIT_AUTHOR_EMAIL", "a@x")
            .env("GIT_COMMITTER_NAME", "A")
            .env("GIT_COMMITTER_EMAIL", "a@x");
        c.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = c.spawn().unwrap();
        if let Some(s) = stdin {
            child.stdin.take().unwrap().write_all(s.as_bytes()).unwrap();
        }
        drop(child.stdin.take());
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// Commit with files `(name, content)` on top of `parent`.
    fn commit(dir: &Path, files: &[(&str, &str)], parent: Option<&str>, msg: &str) -> String {
        let mut entries = String::new();
        for (name, content) in files {
            let blob = git(dir, &["hash-object", "-w", "--stdin"], Some(content));
            entries.push_str(&format!("100644 blob {blob}\t{name}\n"));
        }
        let tree = git(dir, &["mktree"], Some(&entries));
        let mut args = vec!["commit-tree", tree.as_str(), "-m", msg];
        if let Some(p) = parent {
            args.push("-p");
            args.push(p);
        }
        git(dir, &args, None)
    }

    fn ident() -> Ident {
        Ident {
            name: "Mona".into(),
            email: "mona@x".into(),
            time: 1_700_000_000,
            tz: "+0000".into(),
        }
    }

    struct Fx {
        _tmp: tempfile::TempDir,
        dir: PathBuf,
        merger: GitMerger<FlatLocator>,
        repo: RepoId,
    }

    fn fixture() -> Fx {
        let tmp = tempfile::tempdir().unwrap();
        let loc = FlatLocator::new(tmp.path());
        let repo = RepoId::new(1).unwrap();
        let dir = loc.path_for(repo);
        assert!(StdCommand::new("git")
            .args(["init", "--bare", "-q"])
            .arg(&dir)
            .status()
            .unwrap()
            .success());
        Fx {
            _tmp: tmp,
            dir,
            merger: GitMerger::new(loc),
            repo,
        }
    }

    fn req(fx: &Fx, method: Method, base: &str, head: &str) -> MergeRequest {
        MergeRequest {
            repo: fx.repo,
            method,
            base: Oid::new(base).unwrap(),
            head: Oid::new(head).unwrap(),
            message: "Merge pull request #1\n\nbody".into(),
            author: ident(),
            committer: ident(),
        }
    }

    #[tokio::test]
    async fn merge_squash_and_rebase() {
        let fx = fixture();
        let root = commit(&fx.dir, &[("a", "1\n"), ("b", "1\n")], None, "root");
        let base = commit(
            &fx.dir,
            &[("a", "2\n"), ("b", "1\n")],
            Some(&root),
            "base change",
        );
        let h1 = commit(
            &fx.dir,
            &[("a", "1\n"), ("b", "2\n")],
            Some(&root),
            "head one",
        );
        let h2 = commit(
            &fx.dir,
            &[("a", "1\n"), ("b", "2\n"), ("c", "new\n")],
            Some(&h1),
            "head two",
        );

        let MergeResult::Created(m) = fx
            .merger
            .create(&req(&fx, Method::Merge, &base, &h2))
            .await
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(
            git(&fx.dir, &["rev-parse", &format!("{}^1", m.as_str())], None),
            base
        );
        assert_eq!(
            git(&fx.dir, &["rev-parse", &format!("{}^2", m.as_str())], None),
            h2
        );
        assert_eq!(
            git(&fx.dir, &["show", &format!("{}:a", m.as_str())], None),
            "2"
        );
        assert_eq!(
            git(&fx.dir, &["log", "-1", "--format=%B", m.as_str()], None),
            "Merge pull request #1\n\nbody"
        );

        let MergeResult::Created(s) = fx
            .merger
            .create(&req(&fx, Method::Squash, &base, &h2))
            .await
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(
            git(&fx.dir, &["rev-list", "--parents", "-n1", s.as_str()], None),
            format!("{} {base}", s.as_str())
        );
        assert_eq!(
            git(
                &fx.dir,
                &["rev-parse", &format!("{}^{{tree}}", s.as_str())],
                None
            ),
            git(
                &fx.dir,
                &["rev-parse", &format!("{}^{{tree}}", m.as_str())],
                None
            )
        );

        let MergeResult::Created(r) = fx
            .merger
            .create(&req(&fx, Method::Rebase, &base, &h2))
            .await
            .unwrap()
        else {
            panic!()
        };
        let subjects = git(
            &fx.dir,
            &["log", "--format=%s", &format!("{base}..{}", r.as_str())],
            None,
        );
        assert_eq!(subjects, "head two\nhead one");
        assert_eq!(
            git(&fx.dir, &["show", &format!("{}:a", r.as_str())], None),
            "2"
        );
        assert_eq!(
            git(&fx.dir, &["show", &format!("{}:c", r.as_str())], None),
            "new"
        );
        assert_eq!(
            git(
                &fx.dir,
                &["log", "-1", "--format=%cn %an", r.as_str()],
                None
            ),
            "Mona A"
        );
    }

    #[tokio::test]
    async fn conflicts_are_reported() {
        let fx = fixture();
        let root = commit(&fx.dir, &[("a", "1\n")], None, "root");
        let base = commit(&fx.dir, &[("a", "base\n")], Some(&root), "base");
        let head = commit(&fx.dir, &[("a", "head\n")], Some(&root), "head");
        for m in [Method::Merge, Method::Squash, Method::Rebase] {
            let out = fx.merger.create(&req(&fx, m, &base, &head)).await.unwrap();
            assert_eq!(
                out,
                MergeResult::Conflict {
                    paths: vec!["a".into()]
                },
                "{m:?}"
            );
        }
    }
}
