//! Real git (and git-lfs, when installed) against the assembled application
//! over HTTP and SSH: clone, fetch and push, access rules, branch
//! protection reported per ref, deploy keys, and LFS objects.
//!
//! Needs `git` and `ssh`/`ssh-keygen` on PATH; the LFS test is skipped
//! with a message when `git-lfs` is missing.

mod common;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Output;

use axum::http::StatusCode;
use serde_json::json;

use common::*;
use gitvault_app::mount::git::GitConfig;
use gitvault_authz::{RepoRole, RoleRef};
use gitvault_core::ids::RepoId;
use gitvault_git_ssh::host_key::HostKey;
use gitvault_git_ssh::{SshServer, SshSettings};
use gitvault_repos::model::{Account, NetworkId, Repository, Visibility};

const READER: u64 = 2;
const STRANGER: u64 = 3;
const SECRET: u64 = 2;

/// The application on real sockets: HTTP at `http`, SSH on `ssh_port`.
struct Host {
    w: World,
    http: String,
    ssh_port: u16,
    scratch: tempfile::TempDir,
    reader_token: String,
    stranger_token: String,
    keys_token: String,
}

impl Host {
    /// `octo/hello` (public) and `octo/secret` (private, `reader` may
    /// read), LFS under a scratch directory.
    async fn start() -> Host {
        let http_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ssh_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http = format!("http://{}", http_listener.local_addr().unwrap());
        let ssh_port = ssh_listener.local_addr().unwrap().port();
        let scratch = tempfile::tempdir().unwrap();
        let lfs_root = scratch.path().join("lfs");
        std::fs::create_dir(&lfs_root).unwrap();
        let w = world_at(
            &http,
            |full| {
                full.core.accounts.insert(Account::user(READER, "reader"));
                full.core.accounts.insert(Account::user(STRANGER, "stranger"));
                let locator = full.core.git.locator();
                let public = locator.path_for(RepoId::new(REPO).unwrap());
                let secret = locator.path_for(RepoId::new(SECRET).unwrap());
                let ok = std::process::Command::new("git")
                    .args(["clone", "-q", "--bare"])
                    .arg(&public)
                    .arg(&secret)
                    .status()
                    .unwrap()
                    .success();
                assert!(ok);
                full.core.repos.put(Repository {
                    id: RepoId::new(SECRET).unwrap(),
                    owner_id: OCTO,
                    owner_login: "octo".into(),
                    owner_kind: gitvault_repos::model::AccountKind::User,
                    name: "secret".into(),
                    description: None,
                    homepage: None,
                    visibility: Visibility::Private,
                    archived: false,
                    locked: false,
                    default_branch: "main".into(),
                    parent_id: None,
                    network_id: NetworkId(SECRET),
                    active: true,
                    is_template: false,
                    has_issues: true,
                    has_projects: true,
                    has_wiki: true,
                    created_at: 1_600_000_000,
                    updated_at: 1_600_000_000,
                    pushed_at: None,
                });
                full.core.abilities.grant_user(READER, RepoId::new(SECRET).unwrap(), RoleRef::Preset(RepoRole::Read));
            },
            |full| {
                full.with_git(GitConfig { lfs_root: Some(lfs_root), lfs_token_secret: vec![7; 32], ..GitConfig::default() })
            },
        );
        let reader_token = classic_token(&w, 2, READER, &["repo"]);
        let stranger_token = classic_token(&w, 3, STRANGER, &["repo"]);
        let keys_token = classic_token(&w, 4, OCTO, &["repo", "admin:public_key"]);
        let app = w.app.clone();
        tokio::spawn(async move {
            axum::serve(http_listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
        });
        let host_key = HostKey::load(&scratch.path().join("host_key"), true).unwrap();
        let ssh = SshServer::new(w.full.clone(), SshSettings::new(host_key));
        tokio::spawn(async move { ssh.run(ssh_listener).await.unwrap() });
        // Keys need an email on the account.
        let r = w.send("POST", "/user/emails", Some(json!({"emails": ["octo@example.invalid"]}))).await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
        Host { w, http, ssh_port, scratch, reader_token, stranger_token, keys_token }
    }

    fn dir(&self, name: &str) -> PathBuf {
        self.scratch.path().join(name)
    }

    /// `http://[user:token@]host/owner/name.git`.
    fn url(&self, token: Option<&str>, repo: &str) -> String {
        let authority = self.http.trim_start_matches("http://");
        match token {
            Some(t) => format!("http://x:{t}@{authority}/octo/{repo}.git"),
            None => format!("http://{authority}/octo/{repo}.git"),
        }
    }

    fn ssh_url(&self, repo: &str) -> String {
        format!("ssh://git@127.0.0.1:{}/octo/{repo}.git", self.ssh_port)
    }

    /// Runs git in `cwd` with an isolated configuration; `key` is the SSH
    /// identity to use.
    async fn git(&self, cwd: &Path, args: &[&str], key: Option<&Path>) -> Output {
        let home = self.dir("home");
        std::fs::create_dir_all(&home).unwrap();
        let mut cmd = tokio::process::Command::new("git");
        cmd.args(args)
            .current_dir(cwd)
            .env("HOME", &home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "/bin/false")
            .env("GIT_AUTHOR_NAME", "Octo")
            .env("GIT_AUTHOR_EMAIL", "octo@example.invalid")
            .env("GIT_COMMITTER_NAME", "Octo")
            .env("GIT_COMMITTER_EMAIL", "octo@example.invalid");
        if let Some(k) = key {
            cmd.env(
                "GIT_SSH_COMMAND",
                format!(
                    "ssh -i {} -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o BatchMode=yes",
                    k.display()
                ),
            );
        }
        cmd.output().await.unwrap()
    }

    async fn git_ok(&self, cwd: &Path, args: &[&str], key: Option<&Path>) -> String {
        let out = self.git(cwd, args, key).await;
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "git {args:?} failed:\n{text}");
        text
    }

    async fn git_fails(&self, cwd: &Path, args: &[&str], key: Option<&Path>) -> String {
        let out = self.git(cwd, args, key).await;
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(!out.status.success(), "git {args:?} succeeded:\n{text}");
        text
    }

    /// Clones `url` into `name` and returns the work tree.
    async fn clone(&self, url: &str, name: &str, key: Option<&Path>) -> PathBuf {
        let dest = self.dir(name);
        self.git_ok(self.scratch.path(), &["clone", "-q", url, dest.to_str().unwrap()], key).await;
        dest
    }

    /// Commits a file in `repo` and returns the new commit.
    async fn commit(&self, repo: &Path, file: &str, content: &str) -> String {
        std::fs::write(repo.join(file), content).unwrap();
        self.git_ok(repo, &["add", file], None).await;
        self.git_ok(repo, &["commit", "-q", "-m", file], None).await;
        self.git_ok(repo, &["rev-parse", "HEAD"], None).await.trim().to_owned()
    }

    /// A new Ed25519 key pair; returns the private key path and the public key.
    fn keypair(&self, name: &str) -> (PathBuf, String) {
        let path = self.dir(name);
        let ok = std::process::Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", name, "-f"])
            .arg(&path)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let public = std::fs::read_to_string(path.with_extension("pub")).unwrap();
        (path, public.trim().to_owned())
    }

    fn refs(&self, repo: u64) -> String {
        let dir = self.w.full.core.git.locator().path_for(RepoId::new(repo).unwrap());
        git(&dir, &["for-each-ref", "--format=%(refname) %(objectname)"], None)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn http_clone_fetch_and_push_follow_visibility_and_access() {
    let h = Host::start().await;
    // Anonymous clones of public repositories only.
    let anon = h.clone(&h.url(None, "hello"), "anon", None).await;
    let out = h.git_fails(h.scratch.path(), &["clone", "-q", &h.url(None, "secret"), "x1"], None).await;
    assert!(out.contains("Authentication failed") || out.contains("could not read Username"), "{out}");
    let out = h.git_fails(h.scratch.path(), &["clone", "-q", &h.url(Some(&h.stranger_token), "secret"), "x2"], None).await;
    assert!(out.contains("Repository not found"), "{out}");
    // Read access clones, but does not push.
    let reader = h.clone(&h.url(Some(&h.reader_token), "secret"), "reader", None).await;
    h.commit(&reader, "r.txt", "reader\n").await;
    let out = h.git_fails(&reader, &["push", "-q", "origin", "HEAD:main"], None).await;
    assert!(out.contains("Write access to repository not granted."), "{out}");
    let out = h.git_fails(&anon, &["push", "-q", "origin", "HEAD:main"], None).await;
    assert!(out.contains("Authentication failed") || out.contains("could not read Username"), "{out}");

    // The owner pushes; the write goes through the API's write path.
    let work = h.clone(&h.url(Some(&h.w.token), "hello"), "work", None).await;
    let sha = h.commit(&work, "new.txt", "new\n").await;
    h.git_ok(&work, &["push", "-q", "origin", "HEAD:main", "HEAD:refs/heads/topic"], None).await;
    assert!(h.refs(REPO).contains(&format!("refs/heads/main {sha}")));
    let r = h.w.send("GET", "/repos/octo/hello", None).await;
    assert!(r.body["pushed_at"].is_string(), "{}", r.raw);
    assert_eq!(r.body["clone_url"], format!("{}/octo/hello.git", h.http));
    let r = h.w.send_as("GET", "/repos/octo/hello/events", None, None).await;
    let events = r.body.as_array().cloned().unwrap_or_default();
    assert!(events.iter().any(|e| e["type"] == "PushEvent" && e["payload"]["head"] == sha.as_str()), "{}", r.raw);

    // Fetch sees it; a deletion-only push works.
    h.git_ok(&anon, &["fetch", "-q", "origin"], None).await;
    assert_eq!(h.git_ok(&anon, &["rev-parse", "origin/main"], None).await.trim(), sha);
    h.git_ok(&work, &["push", "-q", "origin", ":topic"], None).await;
    assert!(!h.refs(REPO).contains("refs/heads/topic"));
    // Protocol v2 fetches work too.
    h.git_ok(&anon, &["-c", "protocol.version=2", "fetch", "-q", "origin"], None).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn protected_branches_reject_per_ref_with_legacy_messages() {
    let h = Host::start().await;
    let body = json!({
        "required_status_checks": null,
        "enforce_admins": true,
        "required_pull_request_reviews": {"required_approving_review_count": 1},
        "restrictions": null
    });
    let r = h.w.send("PUT", "/repos/octo/hello/branches/main/protection", Some(body)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let before = h.refs(REPO);
    let work = h.clone(&h.url(Some(&h.w.token), "hello"), "work", None).await;
    h.commit(&work, "direct.txt", "x\n").await;
    // One push, two refs: main is refused, the new branch is accepted.
    let out = h.git_fails(&work, &["push", "--porcelain", "origin", "HEAD:main", "HEAD:refs/heads/side"], None).await;
    assert!(out.contains("GH006: Protected branch update failed for refs/heads/main."), "{out}");
    assert!(out.contains("Changes must be made through a pull request."), "{out}");
    assert!(out.contains("!\tHEAD:refs/heads/main\t[remote rejected] (protected branch hook declined)"), "{out}");
    assert!(out.contains("*\tHEAD:refs/heads/side\t[new branch]"), "{out}");
    let main_before = before.lines().find(|l| l.starts_with("refs/heads/main ")).unwrap();
    assert!(h.refs(REPO).contains(main_before), "main moved");
    // Deleting the default branch is refused; deletion and force-push of a
    // protected branch are refused even for admins.
    let out = h.git_fails(&work, &["push", "origin", ":main"], None).await;
    assert!(out.contains("refusing to delete the current branch: refs/heads/main"), "{out}");
    let r = h.w.send("PUT", "/repos/octo/hello/branches/feature/protection", Some(json!({
        "required_status_checks": null, "enforce_admins": true,
        "required_pull_request_reviews": null, "restrictions": null
    }))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let out = h.git_fails(&work, &["push", "origin", ":feature"], None).await;
    assert!(out.contains("GH006: Protected branch update failed for refs/heads/feature.") && out.contains("Cannot delete this branch"), "{out}");
    h.git_ok(&work, &["reset", "-q", "--hard", "HEAD~2"], None).await;
    h.commit(&work, "rewrite.txt", "y\n").await;
    let out = h.git_fails(&work, &["push", "--force", "origin", "HEAD:main"], None).await;
    assert!(out.contains("Cannot force-push to this branch"), "{out}");
    assert!(h.refs(REPO).contains(main_before), "main moved");
    // An unprotected branch can be force-pushed and deleted.
    h.git_ok(&work, &["push", "-q", "--force", "origin", "HEAD:side"], None).await;
    h.git_ok(&work, &["push", "-q", "origin", ":side"], None).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ssh_user_keys_and_deploy_keys() {
    let h = Host::start().await;
    let (user_key, user_pub) = h.keypair("user_key");
    let r = h.w.send_as("POST", "/user/keys", Some(&h.keys_token), Some(json!({"title": "laptop", "key": user_pub}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let (stray_key, _) = h.keypair("stray_key");
    let (deploy_key, deploy_pub) = h.keypair("deploy_key");
    let body = json!({"title": "ci", "key": deploy_pub, "read_only": true});
    let r = h.w.send("POST", "/repos/octo/secret/keys", Some(body)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let (writer_key, writer_pub) = h.keypair("writer_key");
    let body = json!({"title": "deployer", "key": writer_pub, "read_only": false});
    let r = h.w.send("POST", "/repos/octo/hello/keys", Some(body)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);

    // A user key clones and pushes as its user.
    let work = h.clone(&h.ssh_url("secret"), "work", Some(&user_key)).await;
    let sha = h.commit(&work, "ssh.txt", "ssh\n").await;
    h.git_ok(&work, &["push", "-q", "origin", "HEAD:main"], Some(&user_key)).await;
    assert!(h.refs(SECRET).contains(&format!("refs/heads/main {sha}")));
    h.git_ok(&work, &["-c", "protocol.version=2", "fetch", "-q", "origin"], Some(&user_key)).await;
    // An unknown key is refused.
    let out = h.git_fails(h.scratch.path(), &["clone", "-q", &h.ssh_url("hello"), "stray"], Some(&stray_key)).await;
    assert!(out.contains("Permission denied"), "{out}");
    // A read-only deploy key reads its repository and never pushes.
    let ro = h.clone(&h.ssh_url("secret"), "ro", Some(&deploy_key)).await;
    h.commit(&ro, "ro.txt", "ro\n").await;
    let out = h.git_fails(&ro, &["push", "-q", "origin", "HEAD:main"], Some(&deploy_key)).await;
    assert!(out.contains("The key you are authenticating with has been marked as read only."), "{out}");
    // A read-write deploy key pushes to its repository only.
    let rw = h.clone(&h.ssh_url("hello"), "rw", Some(&writer_key)).await;
    h.commit(&rw, "rw.txt", "rw\n").await;
    h.git_ok(&rw, &["push", "-q", "origin", "HEAD:refs/heads/deploy"], Some(&writer_key)).await;
    let out = h.git_fails(h.scratch.path(), &["clone", "-q", &h.ssh_url("secret"), "other"], Some(&writer_key)).await;
    assert!(out.contains("Repository not found"), "{out}");
    // Anything but git is refused, without a shell.
    let ssh = std::process::Command::new("ssh")
        .args(["-i", user_key.to_str().unwrap(), "-o", "IdentitiesOnly=yes", "-o", "StrictHostKeyChecking=no"])
        .args(["-o", "UserKnownHostsFile=/dev/null", "-o", "LogLevel=ERROR", "-o", "BatchMode=yes"])
        .args(["-p", &h.ssh_port.to_string(), "git@127.0.0.1", "cat /etc/passwd"])
        .output()
        .unwrap();
    assert!(!ssh.status.success());
    assert!(String::from_utf8_lossy(&ssh.stderr).contains("Invalid command"), "{ssh:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lfs_objects_round_trip_over_http_and_ssh() {
    if std::process::Command::new("git").args(["lfs", "version"]).output().map_or(true, |o| !o.status.success()) {
        eprintln!("SKIPPED lfs_objects_round_trip_over_http_and_ssh: git-lfs is not installed (apt install git-lfs)");
        return;
    }
    let h = Host::start().await;
    h.git_ok(h.scratch.path(), &["lfs", "install"], None).await;
    let work = h.clone(&h.url(Some(&h.w.token), "hello"), "work", None).await;
    h.git_ok(&work, &["lfs", "track", "*.bin"], None).await;
    let payload: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(work.join("data.bin"), &payload).unwrap();
    h.git_ok(&work, &["add", ".gitattributes", "data.bin"], None).await;
    h.git_ok(&work, &["commit", "-q", "-m", "lfs"], None).await;
    h.git_ok(&work, &["push", "-q", "origin", "HEAD:main"], None).await;

    // Over HTTP, anonymously (the repository is public).
    let anon = h.clone(&h.url(None, "hello"), "anon", None).await;
    assert_eq!(std::fs::read(anon.join("data.bin")).unwrap(), payload);

    // Over SSH: git-lfs-authenticate hands out the batch credentials.
    let (key, public) = h.keypair("lfs_key");
    let r = h.w.send_as("POST", "/user/keys", Some(&h.keys_token), Some(json!({"title": "lfs", "key": public}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let ssh = h.clone(&h.ssh_url("hello"), "ssh", Some(&key)).await;
    assert_eq!(std::fs::read(ssh.join("data.bin")).unwrap(), payload);
    std::fs::write(ssh.join("more.bin"), b"more lfs content\n").unwrap();
    h.git_ok(&ssh, &["add", "more.bin"], None).await;
    h.git_ok(&ssh, &["commit", "-q", "-m", "more"], None).await;
    h.git_ok(&ssh, &["push", "-q", "origin", "HEAD:main"], Some(&key)).await;
    let again = h.clone(&h.url(None, "hello"), "again", None).await;
    assert_eq!(std::fs::read(again.join("more.bin")).unwrap(), b"more lfs content\n");
}
