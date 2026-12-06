//! `GitWikiReader` against a real bare repository through `gitvault_git`.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use gitvault_git::{FlatLocator, GitCli};
use gitvault_wikis::git::GitWikiReader;
use gitvault_wikis::ports::WikiReader;

fn git(dir: &Path, args: &[&str], stdin: &[u8]) -> String {
    let mut child = Command::new("git")
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Ann")
        .env("GIT_AUTHOR_EMAIL", "ann@example.invalid")
        .env("GIT_COMMITTER_NAME", "Ann")
        .env("GIT_COMMITTER_EMAIL", "ann@example.invalid")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[tokio::test]
async fn reads_files_blobs_and_history() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("7.git");
    assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&dir).status().unwrap().success());

    let home1 = git(&dir, &["hash-object", "-w", "--stdin"], b"v1");
    let tree1 = git(&dir, &["mktree"], format!("100644 blob {home1}\tHome.md\n").as_bytes());
    let c1 = git(&dir, &["commit-tree", &tree1, "-m", "Created Home (markdown)"], b"");
    let home2 = git(&dir, &["hash-object", "-w", "--stdin"], b"v2");
    let side = git(&dir, &["hash-object", "-w", "--stdin"], b"nav");
    let tree2 =
        git(&dir, &["mktree"], format!("100644 blob {home2}\tHome.md\n100644 blob {side}\t_Sidebar.md\n").as_bytes());
    let c2 = git(&dir, &["commit-tree", &tree2, "-p", &c1, "-m", "Updated Home (markdown)"], b"");

    let reader = GitWikiReader(GitCli::new(FlatLocator::new(tmp.path())));
    let wiki = RepoId::new(7).unwrap();
    let head = Oid::new(&c2).unwrap();

    let files = reader.files(wiki, &head, 5_000).await.unwrap();
    let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["Home.md", "_Sidebar.md"]);
    assert_eq!(reader.read(wiki, &files[0].oid).await.unwrap(), Some(b"v2".to_vec()));

    let history = reader.history(wiki, &head, "Home.md", 0, 10).await.unwrap();
    let messages: Vec<&str> = history.iter().map(|c| c.message.as_str()).collect();
    assert_eq!(messages, ["Updated Home (markdown)", "Created Home (markdown)"]);
    assert_eq!(history[0].author_name, "Ann");
    let sidebar = reader.history(wiki, &head, "_Sidebar.md", 0, 10).await.unwrap();
    assert_eq!(sidebar.len(), 1);
}
