//! The Pages build engine in the full application: pushes and build
//! requests queue builds, the build worker builds the site from git and
//! activates it, and the development route serves it. Site generation
//! rules (`.nojekyll`, Jekyll exclusions, symlinks, bad names), limits,
//! concurrent builds and permissions on the build and deployment routes.

mod common;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use axum::http::StatusCode;
use serde_json::json;

use common::*;
use gitvault_auth::token::{PermissionLevel, Target};
use gitvault_core::ids::RepoId;
use gitvault_git::FlatLocator;
use gitvault_jobs::Shutdown;
use gitvault_app::mount::repo::pages_engine::{PagesDevRoute, PagesEngineSettings};
use gitvault_pages::engine::limits::BuildLimits;

/// One tree entry: `(mode, name, content)`. A `040000` entry's content is
/// a tree oid; any other entry's content is the blob's bytes.
type Entry<'a> = (&'a str, &'a [u8], &'a [u8]);

struct Repo {
    dir: PathBuf,
}

impl Repo {
    fn of(w: &World) -> Self {
        Repo { dir: FlatLocator::new(w.tmp.path()).path_for(RepoId::new(REPO).unwrap()) }
    }

    fn run(&self, args: &[&str], stdin: &[u8]) -> String {
        let mut child = Command::new("git")
            .arg("--git-dir")
            .arg(&self.dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "Octo")
            .env("GIT_AUTHOR_EMAIL", "octo@example.invalid")
            .env("GIT_COMMITTER_NAME", "Octo")
            .env("GIT_COMMITTER_EMAIL", "octo@example.invalid")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn blob(&self, content: &[u8]) -> String {
        self.run(&["hash-object", "-w", "--stdin"], content)
    }

    /// A tree written byte for byte (`--literally`: names git itself would
    /// refuse, such as `..`, get through), entries sorted by name.
    fn tree(&self, entries: &[Entry]) -> String {
        let mut sorted: Vec<_> = entries.to_vec();
        sorted.sort_by(|a, b| a.1.cmp(b.1));
        let mut raw = Vec::new();
        for (mode, name, content) in sorted {
            let oid = if mode == "040000" { std::str::from_utf8(content).unwrap().to_owned() } else { self.blob(content) };
            raw.extend_from_slice(mode.trim_start_matches('0').as_bytes());
            raw.push(b' ');
            raw.extend_from_slice(name);
            raw.push(0);
            raw.extend_from_slice(&hex::decode(oid).unwrap());
        }
        self.run(&["hash-object", "-t", "tree", "--literally", "-w", "--stdin"], &raw)
    }

    fn commit(&self, tree: &str, parent: Option<&str>) -> String {
        match parent {
            Some(p) => self.run(&["commit-tree", tree, "-p", p, "-m", "site"], b""),
            None => self.run(&["commit-tree", tree, "-m", "site"], b""),
        }
    }
}

fn settings(root: &Path, limits: BuildLimits) -> PagesEngineSettings {
    PagesEngineSettings { root: Some(root.to_owned()), in_process: true, dev_serve: true, limits }
}

/// A world with the engine on: sites stored under a fresh directory.
fn engine_world(limits: BuildLimits) -> (World, tempfile::TempDir) {
    let sites = tempfile::tempdir().unwrap();
    let s = settings(sites.path(), limits);
    (world_prepared(move |full| full.with_pages(s)), sites)
}

/// Pushes `sha` to `gh-pages` through the git refs API (`UpdateRefService`,
/// the outbox and the in-process relay).
async fn push(w: &World, sha: &str) {
    let r = w.send("PATCH", "/repos/octo/hello/git/refs/heads/gh-pages", Some(json!({"sha": sha, "force": true}))).await;
    if r.status == StatusCode::UNPROCESSABLE_ENTITY {
        let r = w.send("POST", "/repos/octo/hello/git/refs", Some(json!({"ref": "refs/heads/gh-pages", "sha": sha}))).await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    } else {
        assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    }
}

async fn create_site(w: &World) {
    let r = w.send("POST", "/repos/octo/hello/pages", Some(json!({"source": {"branch": "gh-pages"}}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
}

async fn drain(w: &World) -> usize {
    w.full.pages_build_worker("test").drain(&Shutdown::new()).await.unwrap().outcomes.len()
}

async fn get_site(w: &World, path: &str) -> Res {
    w.send_as("GET", &format!("/_pages/octo.gitvault.io/hello{path}"), None, None).await
}

async fn latest_build(w: &World) -> serde_json::Value {
    let r = w.send("GET", "/repos/octo/hello/pages/builds/latest", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    r.body
}

/// A push to the source branch builds and publishes; the next push
/// replaces the site; another branch does nothing.
#[tokio::test]
async fn push_build_deploy_serve() {
    let (w, _sites) = engine_world(BuildLimits::default());
    let repo = Repo::of(&w);
    let css = repo.tree(&[("100644", b"site.css", b"body{}")]);
    let t1 = repo.tree(&[
        ("100644", b"index.html", b"<h1>v1</h1>"),
        ("100644", b"about.html", b"about"),
        ("040000", b"css", css.as_bytes()),
        ("100644", b"_config.yml", b"title: x"),
        ("100644", b"404.html", b"lost"),
    ]);
    let c1 = repo.commit(&t1, None);
    push(&w, &c1).await;
    // No site yet: the push queues nothing.
    assert_eq!(drain(&w).await, 0);
    create_site(&w).await;
    assert_eq!(drain(&w).await, 1);

    let b = latest_build(&w).await;
    assert_eq!((b["status"].as_str(), b["commit"].as_str()), (Some("built"), Some(c1.as_str())), "{b}");
    assert!(b["duration"].as_u64().is_some(), "{b}");
    assert_eq!(b["pusher"]["login"], "octo", "{b}");

    let r = get_site(&w, "/").await;
    assert_eq!((r.status, r.raw.as_str()), (StatusCode::OK, "<h1>v1</h1>"));
    assert_eq!(r.headers["content-type"], "text/html; charset=utf-8");
    assert_eq!(r.headers["x-content-type-options"], "nosniff");
    assert_eq!(r.headers["content-security-policy"], PagesDevRoute::CSP);
    let r = get_site(&w, "/about").await;
    assert_eq!(r.raw, "about");
    let r = get_site(&w, "/css/site.css").await;
    assert_eq!((r.status, &r.headers["content-type"]), (StatusCode::OK, &"text/css; charset=utf-8".parse().unwrap()));
    // Jekyll's own files are not published; unknown paths get the 404 page.
    let r = get_site(&w, "/_config.yml").await;
    assert_eq!((r.status, r.raw.as_str()), (StatusCode::NOT_FOUND, "lost"));

    // The deployment is recorded; its status is served.
    let r = w.send("GET", &format!("/repos/octo/hello/pages/deployments/{c1}"), None).await;
    assert_eq!((r.status, r.body.clone()), (StatusCode::OK, json!({"status": "succeed"})), "{}", r.raw);

    // The next push replaces the site.
    let t2 = repo.tree(&[("100644", b"index.html", b"<h1>v2</h1>")]);
    let c2 = repo.commit(&t2, Some(&c1));
    push(&w, &c2).await;
    assert_eq!(get_site(&w, "/").await.raw, "<h1>v1</h1>", "the old site stays until the new one is complete");
    assert_eq!(drain(&w).await, 1);
    assert_eq!(get_site(&w, "/").await.raw, "<h1>v2</h1>");
    assert_eq!(get_site(&w, "/about").await.status, StatusCode::NOT_FOUND);
    let r = w.send("GET", "/repos/octo/hello/pages", None).await;
    assert_eq!(r.body["status"], "built", "{}", r.raw);

    // Another branch does not build.
    let r = w.send("PATCH", "/repos/octo/hello/git/refs/heads/feature", Some(json!({"sha": c1, "force": true}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(drain(&w).await, 0);
}

/// `.nojekyll` publishes everything; without it Jekyll's exclusions apply.
#[tokio::test]
async fn nojekyll() {
    let (w, _sites) = engine_world(BuildLimits::default());
    let repo = Repo::of(&w);
    let layouts = repo.tree(&[("100644", b"page.html", b"layout")]);
    let well_known = repo.tree(&[("100644", b"security.txt", b"contact")]);
    let files: Vec<Entry> = vec![
        ("100644", b"index.html", b"---\ntitle: x\n---\nhome"),
        ("040000", b"_layouts", layouts.as_bytes()),
        ("040000", b".well-known", well_known.as_bytes()),
        ("100644", b"Gemfile", b"gem"),
    ];
    let c1 = repo.commit(&repo.tree(&files), None);
    push(&w, &c1).await;
    create_site(&w).await;
    drain(&w).await;
    assert_eq!(get_site(&w, "/").await.raw, "---\ntitle: x\n---\nhome", "Jekyll is not run");
    for p in ["/_layouts/page.html", "/.well-known/security.txt", "/Gemfile"] {
        assert_eq!(get_site(&w, p).await.status, StatusCode::NOT_FOUND, "{p}");
    }

    let mut with = files.clone();
    with.push(("100644", b".nojekyll", b""));
    let c2 = repo.commit(&repo.tree(&with), Some(&c1));
    push(&w, &c2).await;
    drain(&w).await;
    assert_eq!(get_site(&w, "/_layouts/page.html").await.raw, "layout");
    assert_eq!(get_site(&w, "/.well-known/security.txt").await.raw, "contact");
    assert_eq!(get_site(&w, "/Gemfile").await.raw, "gem");
    assert_eq!(latest_build(&w).await["status"], "built");
}

/// Each limit fails the build with its message; the published site stays.
#[tokio::test]
async fn limits() {
    let limits = BuildLimits { max_site_bytes: 100, max_files: 3, max_file_bytes: 40, timeout: Duration::from_secs(60) };
    let (w, _sites) = engine_world(limits);
    let repo = Repo::of(&w);
    let ok = repo.commit(&repo.tree(&[("100644", b"index.html", b"ok")]), None);
    push(&w, &ok).await;
    create_site(&w).await;
    drain(&w).await;
    assert_eq!(get_site(&w, "/").await.raw, "ok");

    let big = [b'x'; 41];
    let thirty = [b'y'; 30];
    let cases: Vec<(Vec<Entry>, &str)> = vec![
        (
            vec![("100644", b"index.html", b"a"), ("100644", b"b", b"b"), ("100644", b"c", b"c"), ("100644", b"d", b"d")],
            "The site has more than the maximum of 3 files.",
        ),
        (vec![("100644", b"index.html", &big)], "The file \"index.html\" is larger than the maximum file size of 40 bytes."),
        (
            vec![("100644", b"index.html", &thirty), ("100644", b"b", b"0123456789012345678901234567890123456789"), ("100644", b"c", &big[..39])],
            "The site is larger than the maximum published site size of 100 bytes.",
        ),
    ];
    let mut parent = ok.clone();
    for (entries, message) in cases {
        let c = repo.commit(&repo.tree(&entries), Some(&parent));
        push(&w, &c).await;
        drain(&w).await;
        let b = latest_build(&w).await;
        assert_eq!((b["status"].as_str(), b["error"]["message"].as_str()), (Some("errored"), Some(message)), "{b}");
        let r = w.send("GET", "/repos/octo/hello/pages", None).await;
        assert_eq!(r.body["status"], "errored", "{}", r.raw);
        assert_eq!(get_site(&w, "/").await.raw, "ok", "{message}: the published site stays");
        parent = c;
    }
}

/// Symlinks resolve inside the site only; names that would escape or that
/// carry control characters are not published.
#[tokio::test]
async fn symlinks_and_traversal() {
    let (w, _sites) = engine_world(BuildLimits::default());
    let repo = Repo::of(&w);
    let docs = repo.tree(&[("120000", b"home.html", b"../index.html")]);
    let evil = repo.tree(&[("100644", b"passwd.html", b"pwned")]);
    let good: Vec<Entry> = vec![
        ("100644", b"index.html", b"home"),
        ("120000", b"alias.html", b"index.html"),
        ("040000", b"docs", docs.as_bytes()),
        ("040000", b"..", evil.as_bytes()),
        ("100644", b"bad\x01name.html", b"control"),
        ("100644", b"back\\slash.html", b"backslash"),
    ];
    let c1 = repo.commit(&repo.tree(&good), None);
    push(&w, &c1).await;
    create_site(&w).await;
    drain(&w).await;
    let b = latest_build(&w).await;
    assert_eq!(b["status"], "built", "{b}");
    assert_eq!(get_site(&w, "/alias.html").await.raw, "home");
    assert_eq!(get_site(&w, "/docs/home.html").await.raw, "home");
    for p in ["/../passwd.html", "/%2e%2e/passwd.html", "/..%2fpasswd.html", "/bad%01name.html", "/back%5cslash.html"] {
        let r = get_site(&w, p).await;
        assert_ne!(r.raw, "pwned", "{p}");
        assert_ne!(r.status, StatusCode::OK, "{p}");
    }

    // A link that leaves the site fails the build.
    for target in [&b"../../etc/passwd"[..], b"/etc/passwd", b"docs/../../x"] {
        let mut bad = good.clone();
        bad.push(("120000", b"evil.html", target));
        let c = repo.commit(&repo.tree(&bad), Some(&c1));
        push(&w, &c).await;
        drain(&w).await;
        let b = latest_build(&w).await;
        assert_eq!(b["status"], "errored", "{b}");
        assert_eq!(
            b["error"]["message"],
            "The symbolic link \"evil.html\" targets a file which does not exist within your site source.",
            "{b}"
        );
    }
    assert_eq!(get_site(&w, "/").await.raw, "home");
}

/// Builds of one site run one at a time across workers, and the last push
/// is the published one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_builds_last_push_wins() {
    let (w, _sites) = engine_world(BuildLimits::default());
    let repo = Repo::of(&w);
    let first = repo.commit(&repo.tree(&[("100644", b"index.html", b"v0")]), None);
    push(&w, &first).await;
    create_site(&w).await;
    let workers: Vec<_> = (0..3).map(|n| w.full.pages_build_worker(&format!("w{n}"))).collect();
    let mut parent = first;
    let mut tasks = Vec::new();
    for i in 1..=6 {
        let body = format!("v{i}");
        parent = repo.commit(&repo.tree(&[("100644", b"index.html", body.as_bytes())]), Some(&parent));
        push(&w, &parent).await;
        for wk in &workers {
            let wk = wk.clone();
            tasks.push(tokio::spawn(async move { wk.drain(&Shutdown::new()).await.unwrap() }));
        }
    }
    for t in tasks {
        t.await.unwrap();
    }
    drain(&w).await;
    assert_eq!(get_site(&w, "/").await.raw, "v6");
    let r = w.send("GET", "/repos/octo/hello/pages/builds?per_page=100", None).await;
    let builds = r.body.as_array().unwrap();
    assert!(!builds.is_empty());
    assert_eq!(builds[0]["commit"], parent.as_str(), "{}", r.raw);
    for b in builds {
        assert!(b["status"] == "built" || b["error"]["message"] == "Page build was superseded by a newer build.", "{b}");
    }
    let r = w.send("GET", "/repos/octo/hello/pages", None).await;
    assert_eq!(r.body["status"], "built", "{}", r.raw);
}

/// The development route is off unless configured, and never serves
/// private sites.
#[tokio::test]
async fn dev_route_is_opt_in_and_public_only() {
    let sites = tempfile::tempdir().unwrap();
    let mut s = settings(sites.path(), BuildLimits::default());
    s.dev_serve = false;
    let w = world_prepared(move |full| full.with_pages(s));
    let repo = Repo::of(&w);
    let c1 = repo.commit(&repo.tree(&[("100644", b"index.html", b"home")]), None);
    push(&w, &c1).await;
    create_site(&w).await;
    drain(&w).await;
    assert_eq!(latest_build(&w).await["status"], "built");
    assert_eq!(get_site(&w, "/").await.status, StatusCode::NOT_FOUND);

    let (w, _sites) = engine_world(BuildLimits::default());
    let repo = Repo::of(&w);
    let c1 = repo.commit(&repo.tree(&[("100644", b"index.html", b"home")]), None);
    push(&w, &c1).await;
    create_site(&w).await;
    drain(&w).await;
    assert_eq!(get_site(&w, "/").await.raw, "home");
    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"private": true}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(get_site(&w, "/").await.status, StatusCode::NOT_FOUND);
}

/// Who may request builds, read them, and read or cancel deployments.
#[tokio::test]
async fn build_and_deployment_permissions() {
    const HUBOT: u64 = 2;
    let sites = tempfile::tempdir().unwrap();
    let s = settings(sites.path(), BuildLimits::default());
    let w = world_at(
        "https://gitvault.test",
        |full| full.core.accounts.insert(gitvault_repos::model::Account::user(HUBOT, "hubot")),
        move |full| full.with_pages(s),
    );
    let repo = Repo::of(&w);
    let c1 = repo.commit(&repo.tree(&[("100644", b"index.html", b"home")]), None);
    push(&w, &c1).await;

    use PermissionLevel::{Read, Write};
    let fg = |id, perms: &[(&str, PermissionLevel)]| fine_grained_token(&w, id, OCTO, Target::User(OCTO), None, perms);
    let writer = fg(22, &[("pages", Write)]);
    // Before the site exists, a writer's build request creates nothing.
    let r = w.send_as("POST", "/repos/octo/hello/pages/builds", Some(&writer), None).await;
    assert_eq!((r.status, r.body["status"].as_str()), (StatusCode::CREATED, Some("queued")), "{}", r.raw);
    assert_eq!(w.send("GET", "/repos/octo/hello/pages", None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(drain(&w).await, 0);
    // An admin's does: the site is created on the pages branch and built.
    let r = w.send("POST", "/repos/octo/hello/pages/builds", None).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(w.send("GET", "/repos/octo/hello/pages", None).await.body["source"]["branch"], "gh-pages");
    assert_eq!(drain(&w).await, 1);

    let tokens: Vec<(&str, Option<String>)> = vec![
        ("anonymous", None),
        ("classic repo", Some(w.token.clone())),
        ("hubot classic repo", Some(classic_token(&w, 12, HUBOT, &["repo"]))),
        ("fg pages:read", Some(fg(21, &[("pages", Read)]))),
        ("fg pages:write", Some(writer.clone())),
        ("fg contents:write", Some(fg(20, &[("contents", Write)]))),
    ];
    // (request build, list builds, deployment status, cancel deployment).
    // Cancelling the published deployment is refused: it is finished (400).
    let want: &[(u16, u16, u16, u16)] = &[
        (404, 404, 404, 404),
        (201, 200, 200, 400),
        (404, 200, 200, 404),
        (403, 200, 200, 403),
        (201, 200, 200, 400),
        (403, 403, 403, 403),
    ];
    let mut failures = Vec::new();
    for ((name, token), want) in tokens.iter().zip(want) {
        let t = token.as_deref();
        let build = w.send_as("POST", "/repos/octo/hello/pages/builds", t, None).await.status.as_u16();
        let list = w.send_as("GET", "/repos/octo/hello/pages/builds", t, None).await.status.as_u16();
        let status = w.send_as("GET", &format!("/repos/octo/hello/pages/deployments/{c1}"), t, None).await.status.as_u16();
        let cancel =
            w.send_as("POST", &format!("/repos/octo/hello/pages/deployments/{c1}/cancel"), t, None).await.status.as_u16();
        if (build, list, status, cancel) != *want {
            failures.push(format!("{name}: got {:?}, want {want:?}", (build, list, status, cancel)));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
