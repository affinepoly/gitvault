//! Pull request endpoints end to end over a real bare repository: compare
//! and merge through the git CLI, refs moved by `UpdateRefService`.
//! Expected bodies and messages come from `app/api/pulls.rb`,
//! `pull_request_review*.rb` and the serializers.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use gitvault_api::platform::clock::ManualClock;
use gitvault_api::{ApiConfig, Deps};
use gitvault_api_pulls::memory::{GitMergeCommits, MemPeople, MemPulls, PullSettings, WithPulls};
use gitvault_api_pulls::ReviewPolicyLookup;
use gitvault_api_pulls::{Person, PersonKind};
use gitvault_core::auth::{Action, CredentialAuthorizer, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::ids::RepoId;
use gitvault_core::memory::{
    MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRepoFacts, MemRulesets, MemTokens,
};
use gitvault_core::ports::RepoInfo;
use gitvault_core::protection::{BranchProtection, Enforcement, PullRequestRule};
use gitvault_git::merge::GitMerger;
use gitvault_git::{FlatLocator, GitCli};
use gitvault_pulls::memory::MemIssueBacking;
use gitvault_pulls::reviews::ReviewPolicy;

type Base = Deps<
    GitCli<FlatLocator>,
    MemDb,
    MemReconcile,
    CredentialAuthorizer<MemGrants, MemRepoFacts>,
    MemTokens,
    MemDirectory,
    MemProtections,
    MemHooks,
    MemRulesets,
>;
type TestDeps = WithPulls<Base, MemPulls, MemIssueBacking, GitMergeCommits<FlatLocator>, ManualClock, MemPeople>;

const API: &str = "https://api.gitvault.test";
const DOCS: &str = "https://docs.gitvault.test";
const REPO: u64 = 42;
const SECRET: u64 = 44;
const NOW: u64 = 1_800_000_000;

#[derive(Debug)]
struct ReadOnlyToken;

impl CredentialGrant for ReadOnlyToken {
    fn kind(&self) -> CredentialKind {
        CredentialKind::FineGrainedToken
    }
    fn permits(&self, action: Action, _: &RepoFacts) -> bool {
        action == Action::ReadRefs
    }
}

fn git(dir: &Path, args: &[&str], stdin: Option<&str>) -> String {
    use std::io::Write;
    let mut child = Command::new("git")
        .arg("--git-dir")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "A")
        .env("GIT_AUTHOR_EMAIL", "a@example.invalid")
        .env("GIT_AUTHOR_DATE", "1700000000 +0000")
        .env("GIT_COMMITTER_NAME", "C")
        .env("GIT_COMMITTER_EMAIL", "c@example.invalid")
        .env("GIT_COMMITTER_DATE", "1700000100 +0000")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.unwrap_or("").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

struct World {
    _tmp: tempfile::TempDir,
    app: axum::Router,
    deps: Arc<TestDeps>,
    dir: std::path::PathBuf,
    c2: String,
}

fn person(id: u64, login: &str) -> Person {
    Person {
        id,
        login: login.into(),
        kind: PersonKind::User,
        name: login.into(),
        email: format!("{login}@example.invalid"),
        site_admin: false,
    }
}

/// Branches: main = c1 (adds b.txt); feature = c2 (edits a.txt, adds c.txt);
/// other = c3 (adds d.txt); clash = c4 (rewrites a.txt). All from c0.
/// Users: octo (1, owner, write), rita (2, read), wes (3, write), nina (6, read).
fn world(protections: MemProtections, settings: PullSettings) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let locator = FlatLocator::new(tmp.path());
    let dir = locator.path_for(RepoId::new(REPO).unwrap());
    for id in [REPO, SECRET] {
        let d = locator.path_for(RepoId::new(id).unwrap());
        assert!(Command::new("git").args(["init", "--bare", "-q"]).arg(&d).status().unwrap().success());
    }
    let a1 = git(&dir, &["hash-object", "-w", "--stdin"], Some("one\n"));
    let a2 = git(&dir, &["hash-object", "-w", "--stdin"], Some("one\ntwo\n"));
    let a3 = git(&dir, &["hash-object", "-w", "--stdin"], Some("zzz\n"));
    let t0 = git(&dir, &["mktree"], Some(&format!("100644 blob {a1}\ta.txt\n")));
    let t1 = git(&dir, &["mktree"], Some(&format!("100644 blob {a1}\ta.txt\n100644 blob {a1}\tb.txt\n")));
    let t2 = git(&dir, &["mktree"], Some(&format!("100644 blob {a2}\ta.txt\n100644 blob {a1}\tc.txt\n")));
    let t3 = git(&dir, &["mktree"], Some(&format!("100644 blob {a1}\ta.txt\n100644 blob {a1}\td.txt\n")));
    let t4 = git(&dir, &["mktree"], Some(&format!("100644 blob {a3}\ta.txt\n")));
    let c0 = git(&dir, &["commit-tree", &t0, "-m", "c0"], None);
    let c1 = git(&dir, &["commit-tree", &t1, "-p", &c0, "-m", "c1"], None);
    let c2 = git(&dir, &["commit-tree", &t2, "-p", &c0, "-m", "c2\n\nbody"], None);
    let c3 = git(&dir, &["commit-tree", &t3, "-p", &c0, "-m", "c3"], None);
    let c4 = git(&dir, &["commit-tree", &t4, "-p", &c0, "-m", "c4"], None);
    git(&dir, &["update-ref", "refs/heads/main", &c1], None);
    git(&dir, &["update-ref", "refs/heads/feature", &c2], None);
    git(&dir, &["update-ref", "refs/heads/other", &c3], None);
    git(&dir, &["update-ref", "refs/heads/clash", &c4], None);

    let directory = MemDirectory::default();
    let facts = MemRepoFacts::default();
    for (id, name, public) in [(REPO, "hello", true), (SECRET, "secret", false)] {
        let rid = RepoId::new(id).unwrap();
        directory.insert(RepoInfo {
            id: rid,
            owner_login: "octo".into(),
            name: name.into(),
            default_branch: "main".into(),
            archived: false,
            locked: false,
            merge_queue_enabled: false,
        });
        facts.insert(RepoFacts { id: rid, public, owner_id: 1, owner_is_org: false });
    }
    let r = RepoId::new(REPO).unwrap();
    let grants = MemGrants::default();
    grants.make_public(r);
    grants.grant(1, Action::AdminRepo, r);
    grants.grant(1, Action::WriteRef, r);
    grants.grant(2, Action::ReadRefs, r);
    grants.grant(3, Action::WriteRef, r);
    grants.grant(1, Action::WriteRef, RepoId::new(SECRET).unwrap());
    let tokens = MemTokens::default();
    tokens.insert("octo", 1);
    tokens.insert("rita", 2);
    tokens.insert("wes", 3);
    tokens.insert("nina", 6);
    tokens.insert_principal("ro-token", Principal::with_grant(1, Arc::new(ReadOnlyToken)));
    let people = MemPeople::default();
    for (id, login) in [(1, "octo"), (2, "rita"), (3, "wes"), (6, "nina")] {
        people.insert(person(id, login));
    }

    let deps = Arc::new(WithPulls {
        base: Deps {
            refs: GitCli::new(locator),
            tx: MemDb::default(),
            reconcile: MemReconcile::default(),
            authz: CredentialAuthorizer::new(grants, facts),
            authn: tokens,
            directory,
            protections,
            hooks: MemHooks::default(),
            rulesets: MemRulesets::default(),
            config: ApiConfig { api_base: API.into(), docs_base: DOCS.into() },
        },
        pulls: MemPulls::default(),
        issues: MemIssueBacking::default(),
        merger: GitMergeCommits(GitMerger::new(FlatLocator::new(tmp.path()))),
        clock: ManualClock::new(NOW),
        people,
        settings,
    });
    let app = gitvault_api_pulls::routes::<TestDeps>().with_state(Arc::clone(&deps));
    World { _tmp: tmp, app, deps, dir, c2 }
}

fn plain() -> World {
    world(MemProtections::default(), PullSettings::default())
}

async fn call(w: &World, method: &str, uri: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, HeaderMap, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let body = body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty);
    let res = w.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, headers, v)
}

const PULLS: &str = "/repositories/42/pulls";

async fn open(w: &World, token: &str, head: &str, base: &str) -> Value {
    let (s, _, v) = call(w, "POST", PULLS, Some(token), Some(json!({"title": format!("{head} work"), "head": head, "base": base}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v
}

fn tip(w: &World, branch: &str) -> String {
    git(&w.dir, &["rev-parse", &format!("refs/heads/{branch}")], None)
}

#[tokio::test]
async fn create_and_get_full_body() {
    let w = plain();
    let v = open(&w, "rita", "feature", "main").await;
    assert_eq!(v["url"], format!("{API}/repos/octo/hello/pulls/1"));
    assert_eq!(v["html_url"], "https://gitvault.test/octo/hello/pull/1");
    assert_eq!(v["diff_url"], "https://gitvault.test/octo/hello/pull/1.diff");
    assert_eq!(v["number"], 1);
    assert_eq!(v["state"], "open");
    assert_eq!(v["title"], "feature work");
    assert_eq!(v["user"]["login"], "rita");
    assert_eq!(v["head"]["label"], "octo:feature");
    assert_eq!(v["head"]["sha"], w.c2);
    assert_eq!(v["base"]["ref"], "main");
    assert_eq!(v["created_at"], "2027-01-15T08:00:00Z");
    assert_eq!(v["closed_at"], Value::Null);
    assert_eq!(v["merged"], false);
    assert_eq!(v["mergeable"], true);
    assert_eq!(v["mergeable_state"], "clean");
    assert_eq!(v["commits"], 1);
    assert_eq!(v["changed_files"], 2);
    assert_eq!(v["additions"], 2);
    assert_eq!(v["author_association"], "NONE");
    assert!(v["node_id"].as_str().unwrap().starts_with("PR_"));
    // Key order follows pull_request_hash.
    let res = w
        .app
        .clone()
        .oneshot(Request::get("/repositories/42/pulls/1").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let text = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(text.starts_with(&format!("{{\"url\":\"{API}/repos/octo/hello/pulls/1\",\"id\":1,\"node_id\":")), "{text}");
    assert!(text.contains("\"author_association\":\"NONE\",\"auto_merge\":null,\"assignee\":null,\"active_lock_reason\":null,\"merged\":false,"));
    assert!(text.ends_with("\"changed_files\":2}"), "{text}");

    let (s, _, g) = call(&w, "GET", "/repositories/42/pulls/1", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(g["mergeable_state"], "clean");
    assert_eq!(call(&w, "GET", "/repositories/42/pulls/9", None, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "GET", "/repositories/42/pulls/x1", None, None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn create_validation_and_access() {
    let w = plain();
    let (s, _, v) = call(&w, "POST", PULLS, Some("rita"), Some(json!({"title": "t", "head": "feature"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["message"], "Validation Failed");
    assert_eq!(v["errors"], json!([{"resource": "PullRequest", "field": "base", "code": "missing_field"}]));

    let (s, _, v) = call(&w, "POST", PULLS, Some("rita"), Some(json!({"title": "t", "head": "nope", "base": "main"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["errors"], json!([{"resource": "PullRequest", "field": "head", "code": "invalid"}]));

    let (s, _, v) = call(&w, "POST", PULLS, Some("rita"), Some(json!({"title": "t", "head": "main", "base": "main"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["errors"], json!([{"resource": "PullRequest", "code": "custom", "message": "No commits between main and main"}]));

    let (s, _, v) = call(&w, "POST", PULLS, Some("rita"), Some(json!({"head": "feature", "base": "main"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["errors"], json!([{"resource": "PullRequest", "code": "missing_field", "field": "title"}]));

    open(&w, "rita", "feature", "main").await;
    let (s, _, v) = call(&w, "POST", PULLS, Some("rita"), Some(json!({"title": "t", "head": "feature", "base": "main"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["errors"][0]["message"], "A pull request already exists for octo:feature.");

    let (s, _, v) = call(&w, "POST", PULLS, Some("rita"), Some(json!({"title": "t", "issue": 3}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("You may only provide an issue number or a title string, but not both.")));

    let (s, _, v) = call(&w, "POST", PULLS, None, Some(json!({"title": "t", "head": "other", "base": "main"}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::UNAUTHORIZED, Some("Requires authentication")));
    let (s, _, _) = call(&w, "POST", PULLS, Some("bogus"), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _, v) = call(&w, "POST", PULLS, Some("ro-token"), Some(json!({"title": "t", "head": "other", "base": "main"}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::FORBIDDEN, Some("Resource not accessible by personal access token")));
    let (s, _, _) = call(&w, "POST", "/repositories/44/pulls", Some("rita"), Some(json!({"title": "t", "head": "a", "base": "b"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "GET", "/repositories/44/pulls", Some("rita"), None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn list_filters_sorts_and_paginates() {
    let w = plain();
    open(&w, "rita", "feature", "main").await;
    w.deps.clock.advance(60);
    open(&w, "wes", "other", "main").await;

    let (s, h, v) = call(&w, "GET", PULLS, None, None).await;
    assert_eq!(s, StatusCode::OK);
    let numbers: Vec<u64> = v.as_array().unwrap().iter().map(|p| p["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, [2, 1]);
    assert!(h.get("link").is_none());
    assert!(v[0].get("mergeable").is_none(), "list omits the full fields");

    let (_, _, v) = call(&w, "GET", &format!("{PULLS}?sort=created"), None, None).await;
    assert_eq!(v[0]["number"], 1);

    let (_, h, v) = call(&w, "GET", &format!("{PULLS}?per_page=1"), None, None).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(
        h.get("link").unwrap(),
        "<https://api.gitvault.test/repositories/42/pulls?per_page=1&page=2>; rel=\"next\", \
         <https://api.gitvault.test/repositories/42/pulls?per_page=1&page=2>; rel=\"last\""
    );

    let (_, _, v) = call(&w, "GET", &format!("{PULLS}?head=octo:other"), None, None).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["head"]["ref"], "other");
    let (_, _, v) = call(&w, "GET", &format!("{PULLS}?base=nope"), None, None).await;
    assert_eq!(v, json!([]));
    let (_, _, v) = call(&w, "GET", &format!("{PULLS}?state=closed"), None, None).await;
    assert_eq!(v, json!([]));
}

#[tokio::test]
async fn update_title_state_base() {
    let w = plain();
    open(&w, "rita", "feature", "main").await;
    let url = "/repositories/42/pulls/1";
    let (s, _, v) = call(&w, "PATCH", url, Some("rita"), Some(json!({"title": "renamed", "body": "hi"}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((v["title"].as_str(), v["body"].as_str()), (Some("renamed"), Some("hi")));

    let (s, _, v) = call(&w, "PATCH", url, Some("wes"), Some(json!({"maintainer_can_modify": true}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        v["errors"],
        json!([{"message": "Only the pull request author may change the maintainer_can_modify value", "resource": "PullRequest", "field": "maintainer_can_modify", "code": "invalid"}])
    );
    assert_eq!(call(&w, "PATCH", url, Some("nina"), Some(json!({"title": "x"}))).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "PATCH", url, None, Some(json!({"title": "x"}))).await.0, StatusCode::UNAUTHORIZED);

    let (s, _, v) = call(&w, "PATCH", url, Some("wes"), Some(json!({"base": "ghost"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["errors"][0]["message"], "Proposed base branch 'ghost' was not found");

    let (s, _, v) = call(&w, "PATCH", url, Some("wes"), Some(json!({"title": ""}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["errors"][0]["code"], "missing_field");

    w.deps.clock.advance(10);
    let (s, _, v) = call(&w, "POST", url, Some("wes"), Some(json!({"state": "closed"}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["state"], "closed");
    assert_eq!(v["closed_at"], "2027-01-15T08:00:10Z");
    let (_, _, v) = call(&w, "GET", &format!("{PULLS}?state=closed"), None, None).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    let (_, _, v) = call(&w, "PATCH", url, Some("rita"), Some(json!({"state": "open"}))).await;
    assert_eq!(v["state"], "open");
}

#[tokio::test]
async fn merge_paths() {
    let w = plain();
    open(&w, "rita", "feature", "main").await;
    let url = "/repositories/42/pulls/1/merge";
    assert_eq!(call(&w, "GET", url, None, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&w, "PUT", url, Some("rita"), None).await.0, StatusCode::NOT_FOUND);
    let (s, _, v) = call(&w, "PUT", url, Some("ro-token"), None).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::FORBIDDEN, Some("Resource not accessible by personal access token")));
    assert_eq!(call(&w, "PUT", url, None, None).await.0, StatusCode::UNAUTHORIZED);

    let (s, _, v) = call(&w, "PUT", url, Some("wes"), Some(json!({"sha": "abc"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["message"], "The sha parameter must be exactly 40 characters and contain only [0-9a-f].");

    let (s, _, v) = call(&w, "PUT", url, Some("wes"), Some(json!({"sha": "1".repeat(40)}))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["message"], "Head branch was modified. Review and try the merge again.");
    assert_eq!(v["status"], "409");

    let (s, _, v) = call(&w, "PUT", url, Some("wes"), Some(json!({"merge_method": "fast"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");

    let before = tip(&w, "main");
    let (s, _, v) = call(&w, "PUT", url, Some("wes"), Some(json!({"sha": w.c2, "merge_method": "squash", "commit_title": "Squashed"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["merged"], true);
    assert_eq!(v["message"], "Pull Request successfully merged");
    let sha = v["sha"].as_str().unwrap().to_owned();
    assert_eq!(tip(&w, "main"), sha);
    assert_eq!(git(&w.dir, &["rev-parse", &format!("{sha}^")], None), before);
    assert_eq!(git(&w.dir, &["log", "-1", "--format=%s", &sha], None), "Squashed");

    assert_eq!(call(&w, "GET", url, None, None).await.0, StatusCode::NO_CONTENT);
    let (s, _, again) = call(&w, "PUT", url, Some("wes"), None).await;
    assert_eq!((s, again["sha"].as_str()), (StatusCode::OK, Some(sha.as_str())));
    let (_, _, g) = call(&w, "GET", "/repositories/42/pulls/1", None, None).await;
    assert_eq!((g["state"].as_str(), g["merged"].as_bool()), (Some("closed"), Some(true)));
    assert_eq!(g["merged_by"]["login"], "wes");
    assert_eq!(g["merge_commit_sha"], sha);
    assert_eq!(g["merged_at"], "2027-01-15T08:00:00Z");
}

#[tokio::test]
async fn merge_conflict_is_405() {
    let w = plain();
    open(&w, "octo", "clash", "feature").await;
    let (s, _, v) = call(&w, "GET", "/repositories/42/pulls/1", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((v["mergeable"].as_bool(), v["mergeable_state"].as_str()), (Some(false), Some("dirty")));
    let (s, _, v) = call(&w, "PUT", "/repositories/42/pulls/1/merge", Some("octo"), None).await;
    assert_eq!(s, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(v["message"], "Pull Request has merge conflicts");
}

#[tokio::test]
async fn merge_respects_branch_protection() {
    let protections = MemProtections::default();
    let mut p = BranchProtection::new(1, "main");
    p.pull_request = Some(PullRequestRule { enforcement: Enforcement::Everyone, allowances: Default::default() });
    protections.add(RepoId::new(REPO).unwrap(), p);
    let mut settings = PullSettings::default();
    settings.review_policies.insert(
        (RepoId::new(REPO).unwrap(), "main".into()),
        ReviewPolicyLookup::Required(ReviewPolicy { required_approving_review_count: 1, ..ReviewPolicy::default() }),
    );
    let w = world(protections, settings);
    open(&w, "rita", "feature", "main").await;
    let before = tip(&w, "main");
    let (s, _, v) = call(&w, "PUT", "/repositories/42/pulls/1/merge", Some("octo"), None).await;
    assert_eq!(s, StatusCode::METHOD_NOT_ALLOWED, "{v}");
    assert_eq!(v["documentation_url"], format!("{DOCS}/articles/about-protected-branches"));
    assert_eq!(tip(&w, "main"), before);

    // An approval from a writer fulfils the policy.
    let (s, _, _) = call(&w, "POST", "/repositories/42/pulls/1/reviews", Some("wes"), Some(json!({"event": "APPROVE"}))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _, v) = call(&w, "PUT", "/repositories/42/pulls/1/merge", Some("octo"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(tip(&w, "main"), v["sha"].as_str().unwrap());
}

fn requires_pull_request() -> MemProtections {
    let protections = MemProtections::default();
    let mut p = BranchProtection::new(1, "main");
    p.pull_request = Some(PullRequestRule { enforcement: Enforcement::Everyone, allowances: Default::default() });
    protections.add(RepoId::new(REPO).unwrap(), p);
    protections
}

/// A backend that cannot read the base branch's review policy refuses the
/// merge where protection requires a pull request, even with an approval:
/// a missing policy is not a fulfilled one.
#[tokio::test]
async fn unknown_review_policy_fails_closed() {
    // No review policy entry for main: Unknown.
    let w = world(requires_pull_request(), PullSettings::default());
    open(&w, "rita", "feature", "main").await;
    let (s, _, _) = call(&w, "POST", "/repositories/42/pulls/1/reviews", Some("wes"), Some(json!({"event": "APPROVE"}))).await;
    assert_eq!(s, StatusCode::OK);
    let before = tip(&w, "main");
    let (s, _, v) = call(&w, "PUT", "/repositories/42/pulls/1/merge", Some("octo"), None).await;
    assert_eq!(s, StatusCode::METHOD_NOT_ALLOWED, "{v}");
    assert_eq!(v["message"], gitvault_api_pulls::REVIEW_POLICY_UNKNOWN);
    assert_eq!(tip(&w, "main"), before);

    // Explicitly not required: the merge goes through.
    let mut settings = PullSettings::default();
    settings.review_policies.insert((RepoId::new(REPO).unwrap(), "main".into()), ReviewPolicyLookup::NotRequired);
    let w = world(requires_pull_request(), settings);
    open(&w, "rita", "feature", "main").await;
    let (s, _, v) = call(&w, "PUT", "/repositories/42/pulls/1/merge", Some("octo"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn commits_and_files() {
    let w = plain();
    open(&w, "rita", "feature", "main").await;
    let (s, h, v) = call(&w, "GET", "/repositories/42/pulls/1/commits", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(h.get("link").is_none());
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["sha"], w.c2);
    assert_eq!(v[0]["commit"]["message"], "c2\n\nbody");
    assert_eq!(v[0]["url"], format!("{API}/repos/octo/hello/commits/{}", w.c2));

    let (s, h, v) = call(&w, "GET", "/repositories/42/pulls/1/files?per_page=1", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["filename"], "a.txt");
    assert_eq!(v[0]["status"], "modified");
    assert_eq!(v[0]["blob_url"], format!("https://gitvault.test/octo/hello/blob/{}/a.txt", w.c2));
    assert_eq!(
        h.get("link").unwrap(),
        "<https://api.gitvault.test/repositories/42/pulls/1/files?per_page=1&page=2>; rel=\"next\", \
         <https://api.gitvault.test/repositories/42/pulls/1/files?per_page=1&page=2>; rel=\"last\""
    );
}

#[tokio::test]
async fn reviews_lifecycle() {
    let w = plain();
    open(&w, "rita", "feature", "main").await;
    let reviews = "/repositories/42/pulls/1/reviews";

    let (s, _, v) = call(&w, "POST", reviews, Some("rita"), Some(json!({"event": "APPROVE"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["message"], "Unprocessable Entity");
    assert_eq!(v["errors"], json!(["Can not approve your own pull request"]));

    let (s, _, v) = call(&w, "POST", reviews, Some("wes"), Some(json!({"event": "APPROVE", "body": "ok"}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["state"], "APPROVED");
    assert_eq!(v["user"]["login"], "wes");
    assert_eq!(v["commit_id"], w.c2);
    assert_eq!(v["submitted_at"], "2027-01-15T08:00:00Z");
    assert_eq!(v["author_association"], "COLLABORATOR");
    assert_eq!(v["html_url"], format!("https://gitvault.test/octo/hello/pull/1#pullrequestreview-{}", v["id"]));
    let approved = v["id"].as_u64().unwrap();

    // A pending review is the author's only.
    let (s, _, v) = call(&w, "POST", reviews, Some("octo"), None).await;
    assert_eq!((s, v["state"].as_str()), (StatusCode::OK, Some("PENDING")));
    assert!(v.get("submitted_at").is_none());
    let pending = v["id"].as_u64().unwrap();
    let (s, _, v) = call(&w, "POST", reviews, Some("octo"), None).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["errors"], json!(["User can only have one pending review per pull request"]));
    let (_, _, v) = call(&w, "GET", reviews, Some("rita"), None).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    let (_, h, v) = call(&w, "GET", &format!("{reviews}?per_page=1"), Some("octo"), None).await;
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert!(h.get("link").unwrap().to_str().unwrap().contains("rel=\"next\""));
    assert_eq!(call(&w, "GET", &format!("{reviews}/{pending}"), Some("rita"), None).await.0, StatusCode::NOT_FOUND);

    // Submit.
    let events = format!("{reviews}/{pending}/events");
    let (s, _, v) = call(&w, "POST", &events, Some("octo"), Some(json!({"event": "COMMENT"}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["message"], "Validation Failed");
    assert_eq!(v["errors"], json!(["You need to leave a comment indicating the requested changes."]));
    assert_eq!(call(&w, "POST", &events, Some("wes"), Some(json!({"event": "COMMENT"}))).await.0, StatusCode::NOT_FOUND);
    let (s, _, v) = call(&w, "POST", &events, Some("octo"), Some(json!({"event": "COMMENT", "body": "nit"}))).await;
    assert_eq!((s, v["state"].as_str(), v["body"].as_str()), (StatusCode::OK, Some("COMMENTED"), Some("nit")));
    let (s, _, v) = call(&w, "DELETE", &format!("{reviews}/{pending}"), Some("octo"), None).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("Can not delete a non-pending pull request review")));

    // Update body.
    let (s, _, v) = call(&w, "PUT", &format!("{reviews}/{approved}"), Some("wes"), Some(json!({"body": "edited"}))).await;
    assert_eq!((s, v["body"].as_str()), (StatusCode::OK, Some("edited")));

    // Dismiss.
    let dismissals = format!("{reviews}/{approved}/dismissals");
    assert_eq!(call(&w, "PUT", &dismissals, Some("rita"), Some(json!({"message": "x"}))).await.0, StatusCode::NOT_FOUND);
    let (s, _, v) = call(&w, "PUT", &dismissals, Some("octo"), Some(json!({}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["errors"], json!(["A message is required to dismiss a pull request review."]));
    let (s, _, v) = call(&w, "PUT", &dismissals, Some("octo"), Some(json!({"message": "stale"}))).await;
    assert_eq!((s, v["state"].as_str()), (StatusCode::OK, Some("DISMISSED")));
    assert_eq!(w.deps.pulls.dismissals().len(), 1);

    // Delete a pending review.
    let (_, _, v) = call(&w, "POST", reviews, Some("wes"), None).await;
    let id = v["id"].as_u64().unwrap();
    let (s, _, v) = call(&w, "DELETE", &format!("{reviews}/{id}"), Some("wes"), None).await;
    assert_eq!((s, v["state"].as_str()), (StatusCode::OK, Some("PENDING")));
    assert_eq!(call(&w, "GET", &format!("{reviews}/{id}"), Some("wes"), None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn review_requests() {
    let w = plain();
    open(&w, "rita", "feature", "main").await;
    let url = "/repositories/42/pulls/1/requested_reviewers";
    let (s, _, v) = call(&w, "POST", url, Some("rita"), Some(json!({"reviewers": ["rita"]}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("Review cannot be requested from pull request author.")));
    let (s, _, v) = call(&w, "POST", url, Some("rita"), Some(json!({"reviewers": ["nina"]}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        v["message"],
        "Reviews may only be requested from collaborators. One or more of the users or teams you specified is not a collaborator of the octo/hello repository."
    );
    let (s, _, _) = call(&w, "POST", url, Some("rita"), Some(json!({"team_reviewers": ["core"]}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(call(&w, "POST", url, Some("nina"), Some(json!({"reviewers": ["wes"]}))).await.0, StatusCode::NOT_FOUND);

    let (s, _, v) = call(&w, "POST", url, Some("rita"), Some(json!({"reviewers": ["WES", "ghost"]}))).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["requested_reviewers"][0]["login"], "wes");
    let (_, _, v) = call(&w, "GET", url, None, None).await;
    assert_eq!(v["teams"], json!([]));
    assert_eq!(v["users"].as_array().unwrap().len(), 1);

    // Submitting a review fulfils the request.
    call(&w, "POST", "/repositories/42/pulls/1/reviews", Some("wes"), Some(json!({"event": "COMMENT", "body": "x"}))).await;
    let (_, _, v) = call(&w, "GET", url, None, None).await;
    assert_eq!(v["users"], json!([]));

    call(&w, "POST", url, Some("rita"), Some(json!({"reviewers": ["octo"]}))).await;
    assert_eq!(call(&w, "DELETE", url, Some("rita"), Some(json!({}))).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _, v) = call(&w, "DELETE", url, Some("rita"), Some(json!({"reviewers": ["Octo"]}))).await;
    assert_eq!((s, v["requested_reviewers"].clone()), (StatusCode::OK, json!([])));
}

#[tokio::test]
async fn update_branch() {
    let w = plain();
    open(&w, "rita", "other", "main").await;
    let url = "/repositories/42/pulls/1/update-branch";
    let (s, _, v) = call(&w, "PUT", url, Some("rita"), Some(json!({}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::FORBIDDEN, Some("user doesn't have permission to update head repository")));
    let (s, _, v) = call(&w, "PUT", url, Some("wes"), Some(json!({"expected_head_sha": "1".repeat(40)}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("expected head sha didn\u{2019}t match current head ref.")));

    let main = tip(&w, "main");
    let (s, h, v) = call(&w, "PUT", url, Some("wes"), Some(json!({}))).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    assert_eq!(v, json!({"message": "Updating pull request branch.", "url": format!("{API}/repos/octo/hello/pulls/1")}));
    assert_eq!(h.get("location").unwrap(), &format!("{API}/repos/octo/hello/pulls/1"));
    let head = tip(&w, "other");
    assert_eq!(git(&w.dir, &["rev-parse", &format!("{head}^2")], None), main);
    assert_eq!(git(&w.dir, &["log", "-1", "--format=%s", &head], None), "Merge branch 'main' into other");

    let (s, _, v) = call(&w, "PUT", url, Some("wes"), Some(json!({}))).await;
    assert_eq!((s, v["message"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("There are no new commits on the base branch.")));
    // The pull request follows its head branch.
    let (_, _, v) = call(&w, "GET", "/repositories/42/pulls/1", None, None).await;
    assert_eq!(v["head"]["sha"], head);
}
