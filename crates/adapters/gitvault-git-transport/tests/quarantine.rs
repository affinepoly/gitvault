//! Quarantine behaviour against real repositories.

use std::path::Path;
use std::process::{Command, Stdio};

use gitvault_core::ids::RepoId;
use gitvault_core::ports::{RefReader, RefStore};
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_git::runner::GitRunner;
use gitvault_git::FlatLocator;
use gitvault_git_transport::GitTransport;

fn git(dir: &Path, args: &[&str], stdin: Option<&[u8]>) -> Vec<u8> {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    if let Some(input) = stdin {
        use std::io::Write;
        child.stdin.take().unwrap().write_all(input).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

fn exists(dir: &Path, oid: &str) -> bool {
    Command::new("git")
        .current_dir(dir)
        .args(["cat-file", "-e", oid])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .unwrap()
        .success()
}

/// A bare repository `<root>/1.git` and a work tree with a commit that the
/// bare repository does not have; returns (bare, commit, pack of it).
fn setup(root: &Path) -> (std::path::PathBuf, String, Vec<u8>) {
    let bare = root.join("1.git");
    git(root, &["init", "-q", "--bare", bare.to_str().unwrap()], None);
    let work = root.join("work");
    git(root, &["init", "-q", work.to_str().unwrap()], None);
    std::fs::create_dir_all(work.join(".gitvault/workflows")).unwrap();
    std::fs::write(work.join(".gitvault/workflows/ci.yml"), "on: push\n").unwrap();
    git(&work, &["add", "."], None);
    git(&work, &["commit", "-q", "-m", "c"], None);
    let oid = String::from_utf8(git(&work, &["rev-parse", "HEAD"], None)).unwrap().trim().to_owned();
    let pack = git(&work, &["pack-objects", "--revs", "--stdout", "-q"], Some(format!("{oid}\n").as_bytes()));
    (bare, oid, pack)
}

#[tokio::test(flavor = "multi_thread")]
async fn objects_stay_invisible_until_migrated() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, oid, pack) = setup(tmp.path());
    let repo = RepoId::new(1).unwrap();
    let t = GitTransport::new(GitRunner::new("git"), FlatLocator::new(tmp.path()));
    let q = t.quarantine(repo).await.unwrap();
    assert!(q.path().starts_with(bare.join("objects")));
    q.unpack(pack).await.unwrap();

    let commit = Oid::new(&oid).unwrap();
    assert!(q.missing(std::slice::from_ref(&commit)).await.unwrap().is_empty());
    assert!(!exists(&bare, &oid), "quarantined objects must not be visible to the repository");
    // The rule inputs see the quarantine.
    let files = q.files_under(repo, &commit, &[".gitvault/workflows/"]).await.unwrap();
    assert_eq!(files.len(), 1);
    assert!(q.commit_info(repo, &commit).await.unwrap().is_some());
    // The dry-run store writes nothing.
    let name = RefName::new("refs/heads/main").unwrap();
    let zero = Oid::new(&"0".repeat(40)).unwrap();
    let cmd = UpdateRef::new(repo, name.clone(), zero, commit.clone()).unwrap();
    q.dry_run().compare_and_swap(&cmd).await.unwrap();
    assert_eq!(q.dry_run().current(repo, &name).await.unwrap(), None);

    q.migrate().await.unwrap();
    assert!(exists(&bare, &oid));
    let leftovers = std::fs::read_dir(bare.join("objects"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("tmp_objdir"))
        .count();
    assert_eq!(leftovers, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn dropped_quarantines_leave_nothing_and_bad_packs_fail() {
    let tmp = tempfile::tempdir().unwrap();
    let (bare, oid, pack) = setup(tmp.path());
    let repo = RepoId::new(1).unwrap();
    let t = GitTransport::new(GitRunner::new("git"), FlatLocator::new(tmp.path()));
    {
        let q = t.quarantine(repo).await.unwrap();
        q.unpack(pack.clone()).await.unwrap();
    }
    assert!(!exists(&bare, &oid));
    assert_eq!(std::fs::read_dir(bare.join("objects/pack")).unwrap().count(), 0);

    let q = t.quarantine(repo).await.unwrap();
    assert_eq!(q.unpack(b"PACKgarbage".to_vec()).await, Err("index-pack abnormal exit".to_string()));
    // Nothing unpacked: the commit is missing.
    let missing = q.missing(&[Oid::new(&oid).unwrap()]).await.unwrap();
    assert_eq!(missing.len(), 1);
    assert!(t.quarantine(RepoId::new(2).unwrap()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn streamed_packs_are_size_limited() {
    let tmp = tempfile::tempdir().unwrap();
    let (_bare, oid, pack) = setup(tmp.path());
    let repo = RepoId::new(1).unwrap();
    let t = GitTransport::new(GitRunner::new("git"), FlatLocator::new(tmp.path()));
    let q = t.quarantine(repo).await.unwrap();
    let too_small = pack.len() as u64 - 1;
    assert_eq!(
        q.unpack_stream(&pack[..], too_small).await,
        Err(gitvault_git_transport::quarantine::PACK_TOO_LARGE.to_string())
    );
    let q = t.quarantine(repo).await.unwrap();
    q.unpack_stream(&pack[..], pack.len() as u64).await.unwrap();
    assert!(q.missing(&[Oid::new(&oid).unwrap()]).await.unwrap().is_empty());
    // An empty stream is a push without objects.
    q.unpack_stream(&b""[..], 0).await.unwrap();
}
