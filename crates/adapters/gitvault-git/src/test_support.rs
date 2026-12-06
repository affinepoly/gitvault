//! Test fixtures: throwaway bare repositories built with the git CLI.
//!
//! Compiled into the crate under `cfg(test)` for inline tests, and included
//! by `tests/common/mod.rs` for the integration tests, so it uses only `std`
//! and `tempfile`.

#![allow(dead_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A bare repository at `<tmp>/<subdir>/<id>.git` (the `FlatLocator` layout
/// under [`TestRepo::root`]). Removed when dropped.
pub struct TestRepo {
    tmp: tempfile::TempDir,
    root: PathBuf,
    pub dir: PathBuf,
    identity: Vec<(String, String)>,
}

impl TestRepo {
    /// `<tmp>/<id>.git`.
    pub fn bare(id: u64) -> Self {
        Self::bare_in("", id)
    }

    /// `<tmp>/<subdir>/<id>.git`.
    pub fn bare_in(subdir: &str, id: u64) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join(subdir);
        let dir = root.join(format!("{id}.git"));
        let ok = Command::new("git")
            .args(["init", "--bare", "-q"])
            .arg(&dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git init --bare failed");
        let identity = [
            ("GIT_AUTHOR_NAME", "t"),
            ("GIT_AUTHOR_EMAIL", "t@example.invalid"),
            ("GIT_COMMITTER_NAME", "t"),
            ("GIT_COMMITTER_EMAIL", "t@example.invalid"),
        ];
        Self { tmp, root, dir, identity: Vec::new() }.with_env(&identity)
    }

    /// Sets (or overrides) variables for every command, such as
    /// `GIT_AUTHOR_NAME` or `GIT_COMMITTER_DATE`.
    pub fn with_env(mut self, vars: &[(&str, &str)]) -> Self {
        for (k, v) in vars {
            self.identity.retain(|(name, _)| name != k);
            self.identity.push(((*k).to_owned(), (*v).to_owned()));
        }
        self
    }

    /// The locator root: the directory holding `<id>.git`.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The temporary directory everything lives in.
    pub fn tmp(&self) -> &Path {
        self.tmp.path()
    }

    /// Runs git in this repository; panics on failure. Returns trimmed stdout.
    pub fn git(&self, args: &[&str], stdin: &[u8]) -> String {
        let env: Vec<(&str, &str)> = self.identity.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        git_in(&self.dir, &env, args, stdin)
    }

    pub fn blob(&self, content: &str) -> String {
        self.git(&["hash-object", "-w", "--stdin"], content.as_bytes())
    }

    /// `mktree` from `ls-tree` style lines.
    pub fn tree(&self, entries: &str) -> String {
        self.git(&["mktree"], entries.as_bytes())
    }

    /// A commit of `tree` with the given parents.
    pub fn commit_tree(&self, tree: &str, parents: &[&str], message: &str) -> String {
        let mut args = vec!["commit-tree", tree];
        for p in parents {
            args.extend(["-p", p]);
        }
        args.extend(["-m", message]);
        self.git(&args, b"")
    }

    /// A commit whose tree holds exactly `files` (`(name, content)`).
    pub fn commit(&self, files: &[(&str, &str)], parent: Option<&str>, message: &str) -> String {
        let entries: String =
            files.iter().map(|(name, content)| format!("100644 blob {}\t{name}\n", self.blob(content))).collect();
        let tree = self.tree(&entries);
        self.commit_tree(&tree, parent.as_slice(), message)
    }
}

/// Runs git against the repository at `dir` with system and user config
/// ignored and `env` set; panics on failure. Returns trimmed stdout.
pub fn git_in(dir: &Path, env: &[(&str, &str)], args: &[&str], stdin: &[u8]) -> String {
    let mut cmd = Command::new("git");
    cmd.arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn git");
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?} failed");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}
