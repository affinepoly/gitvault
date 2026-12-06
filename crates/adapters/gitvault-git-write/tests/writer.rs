//! Object writes against real bare repositories.

use std::process::Command;

use gitvault_core::ids::RepoId;
use gitvault_core::refs::{ObjectType, Oid};
use gitvault_git::merge::{MergeRequest, MergeResult, Method};
use gitvault_git::FlatLocator;
use gitvault_git_write::{GitWriter, Ident, NewCommit, NewTag, ObjectWriter, TreeChange};

struct Repo {
    _tmp: tempfile::TempDir,
    dir: std::path::PathBuf,
    writer: GitWriter<FlatLocator>,
}

const ID: u64 = 7;

fn repo() -> Repo {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    let dir = locator.path_for(RepoId::new(ID).unwrap());
    assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&dir).status().unwrap().success());
    Repo { _tmp: tmp, dir, writer: GitWriter::new(locator) }
}

impl Repo {
    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("--git-dir")
            .arg(&self.dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }
}

fn id() -> RepoId {
    RepoId::new(ID).unwrap()
}

fn ident(time: i64) -> Ident {
    Ident { name: "Ann".into(), email: "ann@example.invalid".into(), time, tz: "+0000".into() }
}

fn content(path: &str, data: &str) -> TreeChange {
    TreeChange::Content { path: path.into(), mode: "100644".into(), data: data.as_bytes().to_vec() }
}

async fn commit(r: &Repo, tree: &Oid, parents: Vec<Oid>, message: &str) -> Oid {
    let c = NewCommit {
        tree: tree.clone(),
        parents,
        author: ident(1),
        committer: ident(2),
        message: message.into(),
        signature: None,
    };
    r.writer.write_commit(id(), &c).await.unwrap()
}

#[tokio::test]
async fn blobs_hash_and_write() {
    let r = repo();
    let hashed = r.writer.hash_blob(id(), b"hi\n").await.unwrap();
    assert_eq!(hashed.as_str(), "45b983be36b73c0788dc9cbcb76cbb80fc7bb057");
    assert!(Command::new("git").arg("--git-dir").arg(&r.dir).args(["cat-file", "-e", hashed.as_str()]).status().unwrap().code() != Some(0));
    let written = r.writer.write_blob(id(), b"hi\n").await.unwrap();
    assert_eq!(written, hashed);
    assert_eq!(r.git(&["cat-file", "-p", written.as_str()]), "hi");
}

#[tokio::test]
async fn trees_apply_changes_in_order() {
    let r = repo();
    let base = r
        .writer
        .write_tree(id(), None, &[content("a.txt", "a"), content("dir/x", "x"), content("dir/y", "y")])
        .await
        .unwrap();
    assert_eq!(r.git(&["ls-tree", "-r", "--name-only", base.as_str()]), "a.txt\ndir/x\ndir/y");

    let sub = r.writer.write_tree(id(), None, &[content("inner", "i")]).await.unwrap();
    let gitlink = Oid::new("1234567890123456789012345678901234567890").unwrap();
    let next = r
        .writer
        .write_tree(
            id(),
            Some(&base),
            &[
                TreeChange::Delete { path: "dir".into() },
                TreeChange::Object { path: "copied".into(), mode: "040000".into(), oid: sub },
                TreeChange::Object { path: "lib".into(), mode: "160000".into(), oid: gitlink },
                content("a.txt", "changed"),
            ],
        )
        .await
        .unwrap();
    assert_eq!(r.git(&["ls-tree", "-r", "--name-only", next.as_str()]), "a.txt\ncopied/inner\nlib");
    assert_eq!(r.git(&["cat-file", "-p", &format!("{}:a.txt", next.as_str())]), "changed");
    // A file replaces a directory.
    let replaced = r.writer.write_tree(id(), Some(&base), &[content("dir", "file now")]).await.unwrap();
    assert_eq!(r.git(&["ls-tree", "-r", "--name-only", replaced.as_str()]), "a.txt\ndir");
}

#[tokio::test]
async fn commits_and_tags() {
    let r = repo();
    let tree = r.writer.write_tree(id(), None, &[content("a", "a")]).await.unwrap();
    let c0 = commit(&r, &tree, vec![], "first\n").await;
    let c1 = NewCommit {
        tree: tree.clone(),
        parents: vec![c0.clone()],
        author: ident(10),
        committer: ident(20),
        message: "second\n".into(),
        signature: Some("-----BEGIN PGP SIGNATURE-----\n\nabc\n-----END PGP SIGNATURE-----".into()),
    };
    let c1 = r.writer.write_commit(id(), &c1).await.unwrap();
    let raw = r.git(&["cat-file", "commit", c1.as_str()]);
    assert!(raw.contains(&format!("parent {}", c0.as_str())));
    assert!(raw.contains("gpgsig -----BEGIN PGP SIGNATURE-----\n \n abc\n"));

    let tag = NewTag {
        name: "v1".into(),
        target: c1.clone(),
        target_type: ObjectType::Commit,
        tagger: ident(30),
        message: "release\n".into(),
    };
    let t = r.writer.write_tag(id(), &tag).await.unwrap();
    assert_eq!(r.git(&["cat-file", "-t", t.as_str()]), "tag");
    // A wrong type is refused by mktag.
    let bad = NewTag { target_type: ObjectType::Tree, ..tag };
    assert!(r.writer.write_tag(id(), &bad).await.is_err());
}

#[tokio::test]
async fn merge_reports_conflicts() {
    let r = repo();
    let t0 = r.writer.write_tree(id(), None, &[content("a", "base\n")]).await.unwrap();
    let c0 = commit(&r, &t0, vec![], "c0").await;
    let ta = r.writer.write_tree(id(), Some(&t0), &[content("a", "ours\n")]).await.unwrap();
    let tb = r.writer.write_tree(id(), Some(&t0), &[content("a", "theirs\n")]).await.unwrap();
    let tc = r.writer.write_tree(id(), Some(&t0), &[content("b", "new\n")]).await.unwrap();
    let ca = commit(&r, &ta, vec![c0.clone()], "a").await;
    let cb = commit(&r, &tb, vec![c0.clone()], "b").await;
    let cc = commit(&r, &tc, vec![c0.clone()], "c").await;
    let req = |base: &Oid, head: &Oid| MergeRequest {
        repo: id(),
        method: Method::Merge,
        base: base.clone(),
        head: head.clone(),
        message: "merge".into(),
        author: ident(5),
        committer: ident(6),
    };
    assert!(matches!(r.writer.merge(&req(&ca, &cb)).await.unwrap(), MergeResult::Conflict { paths } if paths == ["a"]));
    let MergeResult::Created(m) = r.writer.merge(&req(&ca, &cc)).await.unwrap() else { panic!("conflict") };
    assert_eq!(r.git(&["rev-parse", &format!("{}^@", m.as_str())]), format!("{}\n{}", ca.as_str(), cc.as_str()));
}
