//! Tests against real bare repositories created with the git CLI.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use gitvault_core::auth::Principal;
use gitvault_core::error::{ErrorKind, GitError, ServiceError};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{AllowAll, MemDb, MemHooks, MemProtections, MemReconcile, MemRulesets};
use gitvault_core::ports::{RefReader, RefStore};
use gitvault_core::refs::ObjectType;
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_core::service::UpdateRefService;
use gitvault_git::{FlatLocator, GitCli};

const ZERO: &str = "0000000000000000000000000000000000000000";

fn git(dir: &Path, args: &[&str], stdin: Option<&str>) -> String {
    use std::io::Write;
    let mut child = Command::new("git")
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn git");
    child.stdin.take().unwrap().write_all(stdin.unwrap_or("").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?} failed");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

struct Fixture {
    _tmp: tempfile::TempDir,
    store: GitCli<FlatLocator>,
    repo: RepoId,
    dir: std::path::PathBuf,
    commits: Vec<Oid>,
}

/// A bare repository `<tmp>/42.git` with `n` distinct commits (none referenced).
fn fixture(n: usize) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let repo = RepoId::new(42).unwrap();
    let locator = FlatLocator::new(tmp.path());
    let dir = locator.path_for(repo);
    let init = Command::new("git").args(["init", "--bare", "-q"]).arg(&dir).status().unwrap();
    assert!(init.success());
    let tree = git(&dir, &["mktree"], Some(""));
    let commits = (0..n)
        .map(|i| Oid::new(&git(&dir, &["commit-tree", &tree, "-m", &format!("c{i}")], None)).unwrap())
        .collect();
    Fixture { _tmp: tmp, store: GitCli::new(locator), repo, dir, commits }
}

fn main_ref() -> RefName {
    RefName::new("refs/heads/main").unwrap()
}

fn zero() -> Oid {
    Oid::new(ZERO).unwrap()
}

fn cmd(f: &Fixture, old: &Oid, new: &Oid) -> UpdateRef {
    UpdateRef::new(f.repo, main_ref(), old.clone(), new.clone()).unwrap()
}

#[tokio::test]
async fn missing_ref_reads_as_none() {
    let f = fixture(1);
    assert_eq!(f.store.current(f.repo, &main_ref()).await.unwrap(), None);
}

#[tokio::test]
async fn missing_parent_ref_does_not_match_children() {
    // `refs/heads/main` absent, `refs/heads/main2` present: an exact match is required.
    let f = fixture(1);
    git(&f.dir, &["update-ref", "refs/heads/main2", f.commits[0].as_str()], None);
    assert_eq!(f.store.current(f.repo, &main_ref()).await.unwrap(), None);
}

#[tokio::test]
async fn create_update_delete_round_trip() {
    let f = fixture(2);
    let (a, b) = (&f.commits[0], &f.commits[1]);

    f.store.compare_and_swap(&cmd(&f, &zero(), a)).await.unwrap();
    assert_eq!(f.store.current(f.repo, &main_ref()).await.unwrap().as_ref(), Some(a));

    f.store.compare_and_swap(&cmd(&f, a, b)).await.unwrap();
    assert_eq!(f.store.current(f.repo, &main_ref()).await.unwrap().as_ref(), Some(b));

    f.store.compare_and_swap(&cmd(&f, b, &zero())).await.unwrap();
    assert_eq!(f.store.current(f.repo, &main_ref()).await.unwrap(), None);
}

#[tokio::test]
async fn stale_expected_old_is_ref_moved_and_changes_nothing() {
    let f = fixture(3);
    let (a, b, c) = (&f.commits[0], &f.commits[1], &f.commits[2]);
    f.store.compare_and_swap(&cmd(&f, &zero(), b)).await.unwrap();

    let err = f.store.compare_and_swap(&cmd(&f, a, c)).await.unwrap_err();

    assert_eq!(err, GitError::RefMoved { actual: Some(b.clone()) });
    assert_eq!(f.store.current(f.repo, &main_ref()).await.unwrap().as_ref(), Some(b));
}

#[tokio::test]
async fn create_over_existing_ref_is_ref_moved() {
    let f = fixture(2);
    let (a, b) = (&f.commits[0], &f.commits[1]);
    f.store.compare_and_swap(&cmd(&f, &zero(), a)).await.unwrap();

    let err = f.store.compare_and_swap(&cmd(&f, &zero(), b)).await.unwrap_err();

    assert_eq!(err, GitError::RefMoved { actual: Some(a.clone()) });
}

#[tokio::test]
async fn nonexistent_object_is_protocol_error_not_ref_moved() {
    let f = fixture(1);
    let missing = Oid::new("dead000000000000000000000000000000000000").unwrap();

    let err = f.store.compare_and_swap(&cmd(&f, &zero(), &missing)).await.unwrap_err();

    assert!(matches!(err, GitError::Protocol(_)), "got {err:?}");
    assert_eq!(f.store.current(f.repo, &main_ref()).await.unwrap(), None);
}

#[tokio::test]
async fn unknown_repository_is_not_found() {
    let f = fixture(1);
    let other = RepoId::new(7).unwrap();
    let err = f.store.current(other, &main_ref()).await.unwrap_err();
    assert_eq!(err, GitError::RepoNotFound);
    assert_eq!(ServiceError::Git(err).kind(), ErrorKind::NotFound);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_updates_from_same_old_have_exactly_one_winner() {
    let f = Arc::new(fixture(9));
    let base = f.commits[0].clone();
    f.store.compare_and_swap(&cmd(&f, &zero(), &base)).await.unwrap();

    let mut tasks = Vec::new();
    for i in 1..f.commits.len() {
        let f = Arc::clone(&f);
        let base = base.clone();
        tasks.push(tokio::spawn(async move { f.store.compare_and_swap(&cmd(&f, &base, &f.commits[i])).await }));
    }
    let mut wins = 0;
    for t in tasks {
        match t.await.unwrap() {
            Ok(()) => wins += 1,
            // A loser either sees the winner's value, or hits the winner's lock
            // file before the winner finishes. Neither may be reported as Internal.
            Err(GitError::RefMoved { .. }) | Err(GitError::Locked) => {}
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }
    assert_eq!(wins, 1, "exactly one compare-and-swap must win");
    let now = f.store.current(f.repo, &main_ref()).await.unwrap().unwrap();
    assert!(f.commits[1..].contains(&now));
}

#[tokio::test]
async fn held_lock_is_locked_and_retryable() {
    let f = fixture(2);
    let (a, b) = (&f.commits[0], &f.commits[1]);
    f.store.compare_and_swap(&cmd(&f, &zero(), a)).await.unwrap();
    // Simulate a concurrent writer mid-update.
    let lock = f.dir.join("refs/heads/main.lock");
    std::fs::write(&lock, b"").unwrap();

    let err = f.store.compare_and_swap(&cmd(&f, a, b)).await.unwrap_err();

    assert_eq!(err, GitError::Locked);
    assert_eq!(ServiceError::Git(err).kind(), ErrorKind::Retryable);
    std::fs::remove_file(lock).unwrap();
    f.store.compare_and_swap(&cmd(&f, a, b)).await.unwrap();
}

#[tokio::test]
async fn service_end_to_end_with_real_git() {
    let f = fixture(2);
    let (a, b) = (&f.commits[0], &f.commits[1]);
    f.store.compare_and_swap(&cmd(&f, &zero(), a)).await.unwrap();
    let (db, rec) = (MemDb::default(), MemReconcile::default());
    let (prot, hooks) = (MemProtections::default(), MemHooks::default());
    let svc = UpdateRefService { refs: &f.store, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &gitvault_core::memory::FailClosedStatusChecks };

    let out = svc.update_ref(&Principal::Anonymous, cmd(&f, a, b)).await.unwrap();

    assert_eq!(&out.after, b);
    assert_eq!(f.store.current(f.repo, &main_ref()).await.unwrap().as_ref(), Some(b));
    assert_eq!(db.records().len(), 1);
    assert_eq!(db.outbox().len(), 1);

    // A second push from the old value conflicts and writes no history.
    let err = svc.update_ref(&Principal::Anonymous, cmd(&f, a, b)).await.unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Conflict);
    assert_eq!(db.records().len(), 1);
}

#[tokio::test]
async fn commit_info_reads_tree_and_parents() {
    let f = fixture(2);
    let (a, b) = (&f.commits[0], &f.commits[1]);
    let tree = git(&f.dir, &["mktree"], Some(""));
    let merge =
        Oid::new(&git(&f.dir, &["commit-tree", &tree, "-p", a.as_str(), "-p", b.as_str(), "-m", "m"], None)).unwrap();

    let info = f.store.commit_info(f.repo, &merge).await.unwrap().unwrap();
    assert_eq!(info.tree.as_str(), tree);
    assert_eq!(info.parents, vec![a.clone(), b.clone()]);
    assert!(f.store.commit_info(f.repo, a).await.unwrap().unwrap().parents.is_empty());
    let tree_oid = Oid::new(&tree).unwrap();
    assert_eq!(f.store.commit_info(f.repo, &tree_oid).await.unwrap(), None, "a tree is not a commit");
    assert_eq!(f.store.commit_info(f.repo, &Oid::new(&"e".repeat(40)).unwrap()).await.unwrap(), None);
}

#[tokio::test]
async fn list_refs_uses_string_prefix_and_reports_types() {
    let f = fixture(2);
    let (a, b) = (&f.commits[0], &f.commits[1]);
    for (name, oid) in [("refs/heads/main", a), ("refs/heads/main2", b), ("refs/heads/feature/x", a)] {
        git(&f.dir, &["update-ref", name, oid.as_str()], None);
    }
    let tag = git(&f.dir, &["mktag"], Some(&format!("object {a}\ntype commit\ntag v1\ntagger t <t@example.invalid> 0 +0000\n\nv1\n", a = a.as_str())));
    git(&f.dir, &["update-ref", "refs/tags/v1", &tag], None);

    let names = |v: Vec<gitvault_core::ports::RefEntry>| v.into_iter().map(|e| e.name.as_str().to_owned()).collect::<Vec<_>>();

    // A string prefix: `refs/heads/main` also matches `refs/heads/main2`, as the legacy API does.
    assert_eq!(names(f.store.list_refs(f.repo, "refs/heads/main").await.unwrap()), ["refs/heads/main", "refs/heads/main2"]);
    assert_eq!(names(f.store.list_refs(f.repo, "").await.unwrap()).len(), 4);

    let tags = f.store.list_refs(f.repo, "refs/tags/").await.unwrap();
    assert_eq!(tags[0].object_type, ObjectType::Tag);
}

#[tokio::test]
async fn object_type_and_ancestry() {
    let f = fixture(1);
    let a = &f.commits[0];
    // A child commit of `a`.
    let tree = git(&f.dir, &["mktree"], Some(""));
    let child = Oid::new(&git(&f.dir, &["commit-tree", &tree, "-p", a.as_str(), "-m", "child"], None)).unwrap();
    let missing = Oid::new("dead000000000000000000000000000000000000").unwrap();
    let tree_oid = Oid::new(&tree).unwrap();

    assert_eq!(f.store.object_type(f.repo, a).await.unwrap(), Some(ObjectType::Commit));
    assert_eq!(f.store.object_type(f.repo, &tree_oid).await.unwrap(), Some(ObjectType::Tree));
    assert_eq!(f.store.object_type(f.repo, &missing).await.unwrap(), None);

    assert!(f.store.is_ancestor(f.repo, a, &child).await.unwrap());
    assert!(!f.store.is_ancestor(f.repo, &child, a).await.unwrap());
    assert!(!f.store.is_ancestor(f.repo, a, &missing).await.unwrap());
}

#[tokio::test]
async fn merge_commit_detection_respects_the_excluded_base() {
    let f = fixture(1);
    let a = &f.commits[0];
    let tree = git(&f.dir, &["mktree"], Some(""));
    let side = git(&f.dir, &["commit-tree", &tree, "-p", a.as_str(), "-m", "side"], None);
    let merge = Oid::new(&git(&f.dir, &["commit-tree", &tree, "-p", a.as_str(), "-p", &side, "-m", "merge"], None)).unwrap();
    let after = Oid::new(&git(&f.dir, &["commit-tree", &tree, "-p", merge.as_str(), "-m", "after"], None)).unwrap();

    assert!(!f.store.contains_merge_commit(f.repo, a, None).await.unwrap());
    assert!(f.store.contains_merge_commit(f.repo, &after, Some(a)).await.unwrap());
    // Excluding the merge itself leaves only a linear commit.
    assert!(!f.store.contains_merge_commit(f.repo, &after, Some(&merge)).await.unwrap());
}

#[tokio::test]
async fn workflow_files_and_blob_lookup() {
    use gitvault_core::service::WORKFLOW_DIRS;
    let f = fixture(0);
    let d = &f.dir;
    let wf = git(d, &["hash-object", "-w", "--stdin"], Some("on: push\n"));
    let lab = git(d, &["hash-object", "-w", "--stdin"], Some("lab\n"));
    let readme = git(d, &["hash-object", "-w", "--stdin"], Some("hi\n"));
    let workflows = git(d, &["mktree"], Some(&format!("100644 blob {wf}\tci.yml\n")));
    let labs = git(d, &["mktree"], Some(&format!("100644 blob {lab}\tx.yml\n")));
    // `workflowsx` must not match the `workflows/` prefix.
    let dotdir = git(
        d,
        &["mktree"],
        Some(&format!(
            "040000 tree {workflows}\tworkflows\n040000 tree {labs}\tworkflows-lab\n040000 tree {labs}\tworkflowsx\n"
        )),
    );
    let root = git(d, &["mktree"], Some(&format!("040000 tree {dotdir}\t.gitvault\n100644 blob {readme}\tREADME\n")));
    let commit = Oid::new(&git(d, &["commit-tree", &root, "-m", "w"], None)).unwrap();

    let files = f.store.files_under(f.repo, &commit, WORKFLOW_DIRS).await.unwrap();
    assert_eq!(
        files,
        vec![
            (".gitvault/workflows-lab/x.yml".to_owned(), Oid::new(&lab).unwrap()),
            (".gitvault/workflows/ci.yml".to_owned(), Oid::new(&wf).unwrap()),
        ]
    );
    // A tree peels to itself; a blob or a missing object has no files.
    let tree = Oid::new(&root).unwrap();
    assert_eq!(f.store.files_under(f.repo, &tree, WORKFLOW_DIRS).await.unwrap().len(), 2);
    let blob = Oid::new(&readme).unwrap();
    assert!(f.store.files_under(f.repo, &blob, WORKFLOW_DIRS).await.unwrap().is_empty());
    assert!(f.store.files_under(f.repo, &zero(), WORKFLOW_DIRS).await.unwrap().is_empty());

    let ci = ".gitvault/workflows/ci.yml";
    assert_eq!(f.store.blob_at(f.repo, &commit, ci).await.unwrap(), Some(Oid::new(&wf).unwrap()));
    assert_eq!(f.store.blob_at(f.repo, &commit, ".gitvault/workflows/none.yml").await.unwrap(), None);
}

#[tokio::test]
async fn installed_git_meets_the_minimum_version() {
    let f = fixture(0);
    let v = f.store.check_version().await.unwrap();
    assert!(v >= gitvault_git::runner::MIN_GIT_VERSION, "{v}");
}
