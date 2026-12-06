//! `ObjectReader` against real bare repositories.

use std::path::Path;
use std::process::Command;

use gitvault_core::ids::RepoId;
use gitvault_core::refs::{ObjectType, Oid};
use gitvault_git::objects::{DiffStatus, LogQuery, Lookup, ObjectReader};
use gitvault_git::{FlatLocator, GitCli};

fn git(dir: &Path, args: &[&str], stdin: &[u8]) -> String {
    use std::io::Write;
    let mut child = Command::new("git")
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Ann")
        .env("GIT_AUTHOR_EMAIL", "ann@example.invalid")
        .env("GIT_AUTHOR_DATE", "1700000000 +0100")
        .env("GIT_COMMITTER_NAME", "Cid")
        .env("GIT_COMMITTER_EMAIL", "cid@example.invalid")
        .env("GIT_COMMITTER_DATE", "1700000100 +0000")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

struct Fx {
    _tmp: tempfile::TempDir,
    cli: GitCli<FlatLocator>,
    repo: RepoId,
    blob: String,
    tree: String,
    c0: String,
    c1: String,
    tag: String,
}

fn fx() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let loc = FlatLocator::new(tmp.path());
    let repo = RepoId::new(1).unwrap();
    let dir = loc.path_for(repo);
    assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&dir).status().unwrap().success());
    let blob = git(&dir, &["hash-object", "-w", "--stdin"], b"hello\n");
    let blob2 = git(&dir, &["hash-object", "-w", "--stdin"], b"bye\n");
    let sub = git(&dir, &["mktree"], format!("100644 blob {blob2}\tinner.txt\n").as_bytes());
    let tree = git(
        &dir,
        &["mktree"],
        format!("100644 blob {blob}\ta.txt\n040000 tree {sub}\tdir\n").as_bytes(),
    );
    let tree0 = git(&dir, &["mktree"], format!("100644 blob {blob2}\ta.txt\n").as_bytes());
    let c0 = git(&dir, &["commit-tree", &tree0, "-m", "first"], b"");
    let c1 = git(&dir, &["commit-tree", &tree, "-p", &c0, "-m", "second\n\nbody"], b"");
    git(&dir, &["update-ref", "refs/heads/main", &c1], b"");
    git(&dir, &["tag", "-a", "v1", "-m", "release", &c1], b"");
    let tag = git(&dir, &["rev-parse", "refs/tags/v1"], b"");
    Fx { _tmp: tmp, cli: GitCli::new(loc), repo, blob, tree, c0, c1, tag }
}

fn oid(s: &str) -> Oid {
    Oid::new(s).unwrap()
}

#[tokio::test]
async fn reads_commits_tags_blobs() {
    let f = fx();
    let c = f.cli.read_commit(f.repo, &oid(&f.c1)).await.unwrap().found().unwrap();
    assert_eq!(c.tree.as_str(), f.tree);
    assert_eq!(c.parents, vec![oid(&f.c0)]);
    assert_eq!((c.author.name.as_str(), c.author.time, c.author.tz.as_str()), ("Ann", 1700000000, "+0100"));
    assert_eq!(c.committer.email, "cid@example.invalid");
    assert_eq!(c.message, "second\n\nbody\n");
    assert!(c.signature.is_none());

    assert_eq!(f.cli.read_commit(f.repo, &oid(&f.blob)).await.unwrap(), Lookup::WrongType(ObjectType::Blob));
    let missing = oid("1111111111111111111111111111111111111111");
    assert_eq!(f.cli.read_commit(f.repo, &missing).await.unwrap(), Lookup::Missing);

    let t = f.cli.read_tag(f.repo, &oid(&f.tag)).await.unwrap().found().unwrap();
    assert_eq!((t.name.as_str(), t.target.as_str(), t.message.as_str()), ("v1", f.c1.as_str(), "release\n"));
    assert_eq!(t.target_type, ObjectType::Commit);

    let b = f.cli.read_blob(f.repo, &oid(&f.blob), 100).await.unwrap().found().unwrap();
    assert_eq!((b.size, b.data.as_slice()), (6, &b"hello\n"[..]));
    let big = f.cli.read_blob(f.repo, &oid(&f.blob), 2).await.unwrap().found().unwrap();
    assert!(big.data.is_empty() && big.size == 6);

    let many = f.cli.read_commits(f.repo, &[oid(&f.c1), missing, oid(&f.c0)]).await.unwrap();
    assert_eq!(many.len(), 2);
}

#[tokio::test]
async fn resolves_names_and_rejects_options() {
    let f = fx();
    assert_eq!(f.cli.resolve(f.repo, "main").await.unwrap(), Some(oid(&f.c1)));
    assert_eq!(f.cli.resolve(f.repo, &f.c1[..8]).await.unwrap(), Some(oid(&f.c1)));
    assert_eq!(f.cli.resolve(f.repo, "v1").await.unwrap(), Some(oid(&f.tag)));
    assert_eq!(f.cli.resolve(f.repo, "--all").await.unwrap(), None);
    assert_eq!(f.cli.resolve(f.repo, "main~1").await.unwrap(), None);
    assert_eq!(f.cli.resolve(f.repo, "nope").await.unwrap(), None);
}

#[tokio::test]
async fn lists_trees() {
    let f = fx();
    let flat = f.cli.list_tree(f.repo, &oid(&f.c1), false).await.unwrap().found().unwrap();
    let paths: Vec<_> = flat.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, ["a.txt", "dir"]);
    assert_eq!(flat.entries[0].size, Some(6));
    assert_eq!(flat.entries[1].mode, "040000");
    let rec = f.cli.list_tree(f.repo, &oid(&f.tree), true).await.unwrap().found().unwrap();
    let paths: Vec<_> = rec.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, ["a.txt", "dir", "dir/inner.txt"]);
    assert!(!rec.truncated);
    assert_eq!(f.cli.list_tree(f.repo, &oid(&f.blob), false).await.unwrap(), Lookup::WrongType(ObjectType::Blob));
}

#[tokio::test]
async fn entry_at_paths() {
    let f = fx();
    let c1 = oid(&f.c1);
    assert_eq!(f.cli.entry_at(f.repo, &c1, "").await.unwrap().unwrap().oid.as_str(), f.tree);
    let e = f.cli.entry_at(f.repo, &c1, "dir/inner.txt").await.unwrap().unwrap();
    assert_eq!((e.path.as_str(), e.size), ("dir/inner.txt", Some(4)));
    assert!(f.cli.entry_at(f.repo, &c1, "dir/missing").await.unwrap().is_none());
    assert!(f.cli.entry_at(f.repo, &c1, "a.txt/x").await.unwrap().is_none());
    assert!(f.cli.entry_at(f.repo, &c1, "-p").await.unwrap().is_none());
}

#[tokio::test]
async fn log_count_and_diff() {
    let f = fx();
    let c1 = oid(&f.c1);
    let all = LogQuery { max_count: 10, ..Default::default() };
    assert_eq!(f.cli.log(f.repo, &c1, &all).await.unwrap(), vec![oid(&f.c1), oid(&f.c0)]);
    assert_eq!(f.cli.count(f.repo, &c1, &all).await.unwrap(), 2);
    let paged = LogQuery { max_count: 1, skip: 1, ..Default::default() };
    assert_eq!(f.cli.log(f.repo, &c1, &paged).await.unwrap(), vec![oid(&f.c0)]);
    let by_path = LogQuery { max_count: 10, path: Some("dir".into()), ..Default::default() };
    assert_eq!(f.cli.log(f.repo, &c1, &by_path).await.unwrap(), vec![oid(&f.c1)]);
    let glob = LogQuery { max_count: 10, path: Some("*.txt".into()), ..Default::default() };
    assert!(f.cli.log(f.repo, &c1, &glob).await.unwrap().is_empty(), "pathspecs are literal");

    let commit = f.cli.read_commit(f.repo, &c1).await.unwrap().found().unwrap();
    let d = f.cli.diff(f.repo, &commit).await.unwrap();
    assert_eq!(d.len(), 2);
    assert_eq!((d[0].path.as_str(), d[0].status, d[0].additions, d[0].deletions), ("a.txt", DiffStatus::Modified, 1, 1));
    assert_eq!(d[0].patch.as_deref(), Some("@@ -1 +1 @@\n-bye\n+hello"));
    assert_eq!((d[1].path.as_str(), d[1].status), ("dir/inner.txt", DiffStatus::Added));

    let root = f.cli.read_commit(f.repo, &oid(&f.c0)).await.unwrap().found().unwrap();
    let d = f.cli.diff(f.repo, &root).await.unwrap();
    assert_eq!(d[0].status, DiffStatus::Added);
}
