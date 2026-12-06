//! Archive links, the local codeload, readme and license, end to end on
//! real bare repositories. Legacy: `app/api/repository_contents.rb`.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, Response, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_archives::git::GitArchiver;
use gitvault_api_archives::memory::MemArchives;
use gitvault_api_archives::{codeload_routes, routes, License};
use gitvault_core::auth::Action;
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemTokens};
use gitvault_core::ports::RepoInfo;
use gitvault_git::{FlatLocator, GitCli};

type Api = Deps<GitCli<FlatLocator>, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemArchives<Api, GitArchiver<FlatLocator>>;

const API: &str = "https://api.gitvault.test";
const DOCS: &str = "https://docs.gitvault.test";
const CODELOAD: &str = "https://codeload.gitvault.test";
const HELLO: u64 = 42;
const SECRET: u64 = 43;
const EMPTY: u64 = 44;
const NOW: i64 = 1_700_000_000;

fn rid(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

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

struct World {
    _tmp: tempfile::TempDir,
    b: Arc<B>,
    api: Router,
    codeload: Router,
    c1: String,
    readme: String,
    link: String,
    license: String,
}

fn info(id: u64, name: &str) -> RepoInfo {
    RepoInfo {
        id: rid(id),
        owner_login: "octo".into(),
        name: name.into(),
        default_branch: "main".into(),
        archived: false,
        locked: false,
        merge_queue_enabled: false,
    }
}

/// Builds `tree` content for a commit in `dir`. Repositories 42 (public,
/// `octo/hello`) and 43 (private, `octo/secret`) get:
///   README.md, README.txt, LICENSE, a.bin (binary), docs/README,
///   sub/README -> ../README.md (symlink)
///   refs/heads/main = c1, refs/heads/v1 = c0, refs/tags/v1 = c0,
///   refs/tags/v2 = annotated tag of c1, refs/heads/dev = c0 (no LICENSE)
/// Repository 44 has no refs.
fn populate(dir: &Path) -> (String, String, String, String) {
    let readme = git(dir, &["hash-object", "-w", "--stdin"], b"# Hello\n");
    let readme_txt = git(dir, &["hash-object", "-w", "--stdin"], b"plain\n");
    let license = git(dir, &["hash-object", "-w", "--stdin"], b"MIT License\n");
    let bin = git(dir, &["hash-object", "-w", "--stdin"], b"\0\x01\x02");
    let docs_readme = git(dir, &["hash-object", "-w", "--stdin"], b"docs\n");
    let link = git(dir, &["hash-object", "-w", "--stdin"], b"../README.md");
    let docs = git(dir, &["mktree"], format!("100644 blob {docs_readme}\tREADME\n").as_bytes());
    let sub = git(dir, &["mktree"], format!("120000 blob {link}\tREADME\n").as_bytes());
    let tree = git(
        dir,
        &["mktree"],
        format!(
            "100644 blob {license}\tLICENSE\n100644 blob {readme}\tREADME.md\n100644 blob {readme_txt}\tREADME.txt\n\
             100644 blob {bin}\ta.bin\n040000 tree {docs}\tdocs\n040000 tree {sub}\tsub\n"
        )
        .as_bytes(),
    );
    let tree0 = git(dir, &["mktree"], format!("100644 blob {readme_txt}\tREADME.txt\n").as_bytes());
    let c0 = git(dir, &["commit-tree", &tree0, "-m", "first"], b"");
    let c1 = git(dir, &["commit-tree", &tree, "-p", &c0, "-m", "second"], b"");
    git(dir, &["update-ref", "refs/heads/main", &c1], b"");
    git(dir, &["update-ref", "refs/heads/v1", &c0], b"");
    git(dir, &["update-ref", "refs/tags/v1", &c0], b"");
    git(dir, &["update-ref", "refs/heads/dev", &c0], b"");
    git(dir, &["tag", "-a", "v2", "-m", "release", &c1], b"");
    (c1, readme, link, license)
}

fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    for id in [HELLO, SECRET, EMPTY] {
        let d = locator.path_for(rid(id));
        assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&d).status().unwrap().success());
    }
    let (c1, readme, link, license) = populate(&locator.path_for(rid(HELLO)));
    populate(&locator.path_for(rid(SECRET)));

    let directory = MemDirectory::default();
    for (id, name) in [(HELLO, "hello"), (SECRET, "secret"), (EMPTY, "empty")] {
        directory.insert(info(id, name));
    }
    let grants = MemGrants::default();
    grants.make_public(rid(HELLO));
    grants.make_public(rid(EMPTY));
    grants.grant(2, Action::ReadRefs, rid(SECRET));
    let tokens = MemTokens::default();
    tokens.insert("reader", 2);
    tokens.insert("stranger", 9);
    let api = Arc::new(Api {
        refs: GitCli::new(locator.clone()),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: grants,
        authn: tokens,
        directory,
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: Default::default(),
        config: ApiConfig { api_base: API.into(), docs_base: DOCS.into() },
    });
    let mut b = MemArchives::new(api, GitArchiver::new(locator), NOW);
    b.settings.codeload_base = CODELOAD.into();
    b.repos.add(info(HELLO, "hello"), true);
    b.repos.add(info(SECRET, "secret"), false);
    b.repos.add(info(EMPTY, "empty"), true);
    b.repos.rename(rid(HELLO), "master", "main");
    let mit = License {
        key: "mit".into(),
        name: "MIT License".into(),
        spdx_id: "MIT".into(),
        pseudo_license: false,
        node_id: "MDc6TGljZW5zZTEz".into(),
    };
    b.licenses.repository.lock().unwrap().insert(rid(HELLO), mit);
    let b = Arc::new(b);
    World {
        _tmp: tmp,
        api: routes::<B>().with_state(b.clone()),
        codeload: codeload_routes::<B>().with_state(b.clone()),
        b,
        c1,
        readme,
        link,
        license,
    }
}

async fn send(app: &Router, path: &str, headers: &[(&str, &str)]) -> Response<Body> {
    let mut req = Request::builder().uri(path);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap()
}

fn header<'a>(res: &'a Response<Body>, name: &str) -> &'a str {
    res.headers().get(name).map(|v| v.to_str().unwrap()).unwrap_or("")
}

async fn bytes(res: Response<Body>) -> Vec<u8> {
    res.into_body().collect().await.unwrap().to_bytes().to_vec()
}

async fn json(res: Response<Body>) -> Value {
    serde_json::from_slice(&bytes(res).await).unwrap()
}

fn not_found() -> Value {
    json!({"message": "Not Found", "documentation_url": format!("{DOCS}/rest"), "status": "404"})
}

// ------------------------------------------------------------- archive links

#[tokio::test]
async fn tarball_redirects_to_codeload_for_the_default_branch() {
    let w = world();
    for path in ["/repositories/42/tarball", "/repositories/42/tarball/"] {
        let res = send(&w.api, path, &[]).await;
        assert_eq!(res.status(), StatusCode::FOUND);
        assert_eq!(header(&res, "location"), format!("{CODELOAD}/octo/hello/legacy.tar.gz/refs/heads/main"));
        assert_eq!(header(&res, "cache-control"), "public, must-revalidate, max-age=0");
        assert_eq!(header(&res, "expires"), "Tue, 14 Nov 2023 22:13:20 GMT");
        assert!(bytes(res).await.is_empty());
    }
}

#[tokio::test]
async fn zipball_qualifies_short_names_and_follows_renames() {
    let w = world();
    let res = send(&w.api, "/repositories/42/zipball/main", &[]).await;
    assert_eq!(header(&res, "location"), format!("{CODELOAD}/octo/hello/legacy.zip/refs/heads/main"));
    let res = send(&w.api, "/repositories/42/zipball/v2", &[]).await;
    assert_eq!(header(&res, "location"), format!("{CODELOAD}/octo/hello/legacy.zip/refs/tags/v2"));
    let res = send(&w.api, &format!("/repositories/42/zipball/{}", w.c1), &[]).await;
    assert_eq!(header(&res, "location"), format!("{CODELOAD}/octo/hello/legacy.zip/{}", w.c1));
    // `branch_rename_for(old_name:)`.
    let res = send(&w.api, "/repositories/42/zipball/master", &[]).await;
    assert_eq!(header(&res, "location"), format!("{CODELOAD}/octo/hello/legacy.zip/main"));
    // Unknown names are passed through, escaped as a branch.
    let res = send(&w.api, "/repositories/42/tarball/feature/a%20b", &[]).await;
    assert_eq!(header(&res, "location"), format!("{CODELOAD}/octo/hello/legacy.tar.gz/feature/a%20b"));
    // A signed-in caller on a public repository gets no token.
    let res = send(&w.api, "/repositories/42/tarball", &[("authorization", "token reader")]).await;
    assert!(!header(&res, "location").contains("token="));
}

#[tokio::test]
async fn ambiguous_short_name_is_300_with_alternate_links() {
    let w = world();
    let res = send(&w.api, "/repositories/42/tarball/v1", &[]).await;
    assert_eq!(res.status(), StatusCode::MULTIPLE_CHOICES);
    assert_eq!(
        header(&res, "link"),
        "<https://gitvault.test/octo/hello/tarball/refs/heads/v1>; rel=\"alternate\", \
         <https://gitvault.test/octo/hello/tarball/refs/tags/v1>; rel=\"alternate\""
    );
    assert_eq!(
        json(res).await,
        json!({
            "message": "'v1' has multiple possibilities: https://gitvault.test/octo/hello/tarball/refs/heads/v1, https://gitvault.test/octo/hello/tarball/refs/tags/v1",
            "documentation_url": format!("{DOCS}/rest"),
            "status": "300",
        })
    );
}

#[tokio::test]
async fn private_links_carry_a_scoped_token_and_hide_from_strangers() {
    let w = world();
    let res = send(&w.api, "/repositories/43/zipball/main", &[("authorization", "token reader")]).await;
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(
        header(&res, "location"),
        format!("{CODELOAD}/octo/secret/legacy.zip/refs/heads/main?token=ARCHIVE000001")
    );
    assert_eq!(
        w.b.tokens.issued(),
        vec![("ARCHIVE000001".into(), "Repository:Archive:octo/secret".into(), NOW + 300)]
    );
    for auth in [&[][..], &[("authorization", "token stranger")][..]] {
        let res = send(&w.api, "/repositories/43/zipball/main", auth).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert_eq!(json(res).await, not_found());
    }
    assert_eq!(send(&w.api, "/repositories/99/tarball", &[]).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn private_mode_and_spammy_users_sign_public_links() {
    let w = world();
    w.b.repos.spammy.lock().unwrap().insert(2);
    let res = send(&w.api, "/repositories/42/tarball", &[("authorization", "token reader")]).await;
    assert!(header(&res, "location").ends_with("?token=ARCHIVE000001"));
    // Anonymous callers never get one.
    let res = send(&w.api, "/repositories/42/tarball", &[]).await;
    assert!(!header(&res, "location").contains('?'));
}

// ------------------------------------------------------------- codeload

fn tar_list(data: &[u8]) -> String {
    use std::io::Write;
    let mut child = Command::new("tar")
        .args(["-tzf", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(data).unwrap();
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}

#[tokio::test]
async fn codeload_serves_public_tarballs_with_legacy_names() {
    let w = world();
    let res = send(&w.codeload, "/octo/hello/legacy.tar.gz/refs/heads/main", &[]).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header(&res, "content-type"), "application/x-gzip");
    // `git describe --tags` finds v2 on main.
    assert_eq!(header(&res, "content-disposition"), "attachment; filename=octo-hello-v2.tar.gz");
    let data = bytes(res).await;
    assert_eq!(&data[..2], &[0x1f, 0x8b]);
    let listing = tar_list(&data);
    let prefix = format!("octo-hello-{}", &w.c1[..7]);
    assert!(listing.contains(&format!("{prefix}/README.md")), "{listing}");

    // `dev` is the commit tagged `v1`.
    let res = send(&w.codeload, "/octo/hello/legacy.zip/dev", &[]).await;
    assert_eq!(header(&res, "content-type"), "application/zip");
    assert_eq!(header(&res, "content-disposition"), "attachment; filename=octo-hello-v1.zip");
    assert_eq!(&bytes(res).await[..2], b"PK");

    for path in ["/octo/hello/legacy.zip/nope", "/octo/nope/legacy.zip/main", "/octo/hello/legacy.zip/-x"] {
        assert_eq!(send(&w.codeload, path, &[]).await.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn codeload_needs_a_valid_token_for_private_repositories() {
    let w = world();
    let res = send(&w.api, "/repositories/43/tarball/main", &[("authorization", "token reader")]).await;
    let location = header(&res, "location").to_owned();
    let path = location.strip_prefix(CODELOAD).unwrap();
    let res = send(&w.codeload, path, &[]).await;
    assert_eq!(res.status(), StatusCode::OK);
    // Private repositories use the full sha in names.
    let data = bytes(res).await;
    assert!(tar_list(&data).lines().all(|l| l.starts_with("octo-secret-") && l.len() > 52));

    assert_eq!(send(&w.codeload, "/octo/secret/legacy.tar.gz/main", &[]).await.status(), StatusCode::NOT_FOUND);
    let bad = format!("{}x", path);
    assert_eq!(send(&w.codeload, &bad, &[]).await.status(), StatusCode::NOT_FOUND);
    // Tokens expire after `TOKEN_EXPIRATION`.
    w.b.set_now(NOW + 300);
    assert_eq!(send(&w.codeload, path, &[]).await.status(), StatusCode::NOT_FOUND);
    // A reader may also download with their own credential.
    let res = send(&w.codeload, "/octo/secret/legacy.tar.gz/main", &[("authorization", "token reader")]).await;
    assert_eq!(res.status(), StatusCode::OK);
}

// ------------------------------------------------------------- readme

#[tokio::test]
async fn readme_prefers_formatted_files_and_sets_caching_headers() {
    let w = world();
    let res = send(&w.api, "/repositories/42/readme", &[]).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header(&res, "etag"), format!("\"{}\"", w.readme));
    assert_eq!(header(&res, "last-modified"), "Tue, 14 Nov 2023 22:15:00 GMT");
    assert_eq!(header(&res, "cache-control"), "public, max-age=60, s-maxage=60");
    let r = w.readme.clone();
    assert_eq!(
        json(res).await,
        json!({
            "name": "README.md",
            "path": "README.md",
            "sha": r,
            "size": 8,
            "url": format!("{API}/repos/octo/hello/contents/README.md?ref=main"),
            "html_url": "https://gitvault.test/octo/hello/blob/main/README.md",
            "git_url": format!("{API}/repos/octo/hello/git/blobs/{r}"),
            "download_url": "https://gitvault.test/raw/octo/hello/main/README.md",
            "type": "file",
            "content": "IyBIZWxsbwo=\n",
            "encoding": "base64",
            "_links": {
                "self": format!("{API}/repos/octo/hello/contents/README.md?ref=main"),
                "git": format!("{API}/repos/octo/hello/git/blobs/{r}"),
                "html": "https://gitvault.test/octo/hello/blob/main/README.md",
            },
        })
    );
    let res = send(&w.api, "/repositories/42/readme", &[("if-none-match", &format!("\"{}\"", w.readme))]).await;
    assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
}

#[tokio::test]
async fn readme_in_directory_resolves_symlinks() {
    let w = world();
    let v = json(send(&w.api, "/repositories/42/readme/docs", &[]).await).await;
    assert_eq!(v["path"], "docs/README");
    let res = send(&w.api, "/repositories/42/readme/sub/", &[]).await;
    assert_eq!(header(&res, "etag"), format!("\"{}\"", w.readme));
    let v = json(res).await;
    // Content of the target; sha and path of the link (:58-60).
    assert_eq!(v["path"], "sub/README");
    assert_eq!(v["sha"], w.link.as_str());
    assert_eq!(v["content"], "IyBIZWxsbwo=\n");
    assert_eq!(v["type"], "file");
    let res = send(&w.api, "/repositories/42/readme/nope", &[]).await;
    assert_eq!(json(res).await, not_found());
}

#[tokio::test]
async fn readme_media_types() {
    let w = world();
    let raw = "application/vnd.gitvault.raw";
    let res = send(&w.api, "/repositories/42/readme", &[("accept", raw)]).await;
    assert_eq!(header(&res, "content-type"), "application/vnd.gitvault.raw; charset=utf-8");
    assert_eq!(bytes(res).await, b"# Hello\n");
    let html = "application/vnd.gitvault.html";
    let res = send(&w.api, "/repositories/42/readme/sub", &[("accept", html)]).await;
    assert_eq!(
        String::from_utf8(bytes(res).await).unwrap(),
        "<div id=\"readme\" class=\"md\" data-path=\"sub/README\"><pre># Hello\n</pre></div>"
    );
}

#[tokio::test]
async fn readme_errors() {
    let w = world();
    let res = send(&w.api, "/repositories/42/readme?ref=nope", &[]).await;
    assert_eq!(
        json(res).await,
        json!({
            "message": "No commit found for the ref nope",
            "documentation_url": format!("{DOCS}/v3/repos/contents/"),
            "status": "404",
        })
    );
    assert_eq!(json(send(&w.api, "/repositories/42/readme?ref=", &[]).await).await, not_found());
    assert_eq!(json(send(&w.api, "/repositories/44/readme", &[]).await).await, not_found());
    assert_eq!(json(send(&w.api, "/repositories/43/readme", &[]).await).await, not_found());
    // `dev` only has README.txt.
    let v = json(send(&w.api, "/repositories/42/readme?ref=dev", &[]).await).await;
    assert_eq!(v["name"], "README.txt");
    let res = send(&w.api, "/repositories/43/readme", &[("authorization", "token reader")]).await;
    assert_eq!(header(&res, "cache-control"), "private, max-age=60, s-maxage=60");
}

// ------------------------------------------------------------- license

#[tokio::test]
async fn license_content_and_detected_license() {
    let w = world();
    let res = send(&w.api, "/repositories/42/license", &[]).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(header(&res, "last-modified"), "Tue, 14 Nov 2023 22:15:00 GMT");
    let body = String::from_utf8(bytes(res).await).unwrap();
    // `hash[:license]` comes after the content hash.
    assert!(body.starts_with("{\"name\":\"LICENSE\",\"path\":\"LICENSE\""), "{body}");
    assert!(body.contains("},\"license\":{\"key\":\"mit\""), "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    let l = w.license.clone();
    assert_eq!(v["sha"], l.as_str());
    assert_eq!(v["content"], "TUlUIExpY2Vuc2UK\n");
    assert_eq!(
        v["license"],
        json!({
            "key": "mit",
            "name": "MIT License",
            "spdx_id": "MIT",
            "url": format!("{API}/licenses/mit"),
            "node_id": "MDc6TGljZW5zZTEz",
        })
    );
    let raw = send(&w.api, "/repositories/42/license", &[("accept", "application/vnd.gitvault.raw")]).await;
    assert_eq!(bytes(raw).await, b"MIT License\n");
    // Another ref: `detect_license`, here nothing.
    let v = json(send(&w.api, "/repositories/42/license?ref=v2", &[]).await).await;
    assert_eq!(v["license"], Value::Null);
}

#[tokio::test]
async fn license_not_found_cases() {
    let w = world();
    // No detected repository license.
    assert_eq!(
        json(send(&w.api, "/repositories/43/license", &[("authorization", "token reader")]).await).await,
        not_found()
    );
    // No LICENSE file on that ref, or no such ref.
    for q in ["?ref=dev", "?ref=nope", "?ref="] {
        let res = send(&w.api, &format!("/repositories/42/license{q}"), &[]).await;
        assert_eq!(json(res).await, not_found(), "{q}");
    }
    assert_eq!(json(send(&w.api, "/repositories/44/license", &[]).await).await, not_found());
}
