//! Repository behaviours a live end-to-end pass found wrong, through the
//! assembled application: renames (301 from the old name, the old name
//! reusable), PATCH fields that were accepted but not kept, the account
//! repository counters, `pushed_at`, and the caching headers every GET
//! carries (ETag revalidation).

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::*;

/// The old name answers 301 to `/repositories/{id}` (legacy
/// `follow_repo_redirect`, app.rb:1500-1567); clients follow it.
#[tokio::test]
async fn a_renamed_repository_redirects_from_its_old_name() {
    let w = world();
    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"name": "hello2"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["full_name"], "octo/hello2");

    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(r.status, StatusCode::MOVED_PERMANENTLY, "{}", r.raw);
    let location = format!("{API}/repositories/{REPO}");
    assert_eq!(r.headers["location"], location.as_str());
    assert_eq!(r.body["url"], location.as_str());
    // Sub-resources keep their suffix.
    let r = w.send("GET", "/repos/octo/hello/branches/main?x=1", None).await;
    assert_eq!(r.status, StatusCode::MOVED_PERMANENTLY, "{}", r.raw);
    assert_eq!(r.headers["location"], format!("{location}/branches/main?x=1").as_str());
    // Writes get 307 (the method is kept).
    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"description": "x"}))).await;
    assert_eq!(r.status, StatusCode::TEMPORARY_REDIRECT, "{}", r.raw);
    // The redirect target serves the renamed repository.
    let r = w.send("GET", &format!("/repositories/{REPO}"), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["full_name"], "octo/hello2");
    // Anonymous callers of a public repository are redirected too.
    let r = w.send_as("GET", "/repos/octo/hello", None, None).await;
    assert_eq!(r.status, StatusCode::MOVED_PERMANENTLY, "{}", r.raw);
}

/// A former name is free for the owner: renaming back drops the redirect,
/// and after another rename a new repository may take the old name.
#[tokio::test]
async fn a_former_name_can_be_taken_again() {
    let w = world();
    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"name": "hello2"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("PATCH", "/repos/octo/hello2", Some(json!({"name": "hello"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["full_name"], "octo/hello");
    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello2", None).await;
    assert_eq!(r.status, StatusCode::MOVED_PERMANENTLY, "{}", r.raw);
    // hello2 is only a redirect: renaming to it again works.
    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"name": "hello2"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    // And a new repository may take the freed name.
    let r = w.send("POST", "/user/repos", Some(json!({"name": "hello"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_ne!(r.body["id"], REPO);
}

/// `has_discussions` is kept (legacy `turn_on_discussions`, a
/// configuration entry) and opens the discussions endpoints; turning it
/// off closes them again (410).
#[tokio::test]
async fn has_discussions_is_kept_and_gates_discussions() {
    let w = world();
    let r = w.send("GET", "/repos/octo/hello/discussions", None).await;
    assert_eq!(r.status, StatusCode::GONE, "{}", r.raw);
    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"has_discussions": true}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["has_discussions"], true, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(r.body["has_discussions"], true, "{}", r.raw);
    let r = w.send("GET", "/user/repos", None).await;
    assert_eq!(r.body[0]["has_discussions"], true, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/discussions", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);

    let r = w.send("PATCH", "/repos/octo/hello", Some(json!({"has_discussions": false}))).await;
    assert_eq!(r.body["has_discussions"], false, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/discussions", None).await;
    assert_eq!(r.status, StatusCode::GONE, "{}", r.raw);
}

/// The merge settings `repos/update` accepts are kept and shown to admins
/// (`update_merge_settings`), with legacy's validation errors.
#[tokio::test]
async fn merge_settings_are_kept_and_validated() {
    let w = world();
    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(r.body["allow_merge_commit"], true, "{}", r.raw);
    assert_eq!(r.body["delete_branch_on_merge"], false, "{}", r.raw);
    let r = w
        .send(
            "PATCH",
            "/repos/octo/hello",
            Some(json!({
                "allow_merge_commit": false,
                "delete_branch_on_merge": true,
                "allow_auto_merge": true,
                "allow_update_branch": true,
                "squash_merge_commit_title": "PR_TITLE",
                "squash_merge_commit_message": "PR_BODY"
            })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello", None).await;
    for (k, v) in [
        ("allow_merge_commit", json!(false)),
        ("allow_squash_merge", json!(true)),
        ("delete_branch_on_merge", json!(true)),
        ("allow_auto_merge", json!(true)),
        ("allow_update_branch", json!(true)),
        ("squash_merge_commit_title", json!("PR_TITLE")),
        ("squash_merge_commit_message", json!("PR_BODY")),
    ] {
        assert_eq!(r.body[k], v, "{k}: {}", r.raw);
    }

    let r = w
        .send("PATCH", "/repos/octo/hello", Some(json!({"allow_squash_merge": false, "allow_rebase_merge": false})))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(
        r.body["errors"][0]["message"],
        "Sorry, you need to allow at least one merge strategy. (no_merge_method)",
        "{}",
        r.raw
    );
    assert_eq!(r.body["errors"][0]["field"], "merge_commit_allowed");
    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(r.body["allow_squash_merge"], true, "unchanged: {}", r.raw);
}

fn ready<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(f).as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("in-memory stores are always ready"),
    }
}

/// `acme` (id 2), owned by octo.
fn with_org(full: &gitvault_app::Full) {
    use gitvault_orgs::{OrgId, OrgStore, Organization, UserId};
    full.core.accounts.insert(gitvault_repos::model::Account::org(2, "acme"));
    ready(full.core.orgs.create_org(&Organization::new(OrgId(2), "acme", UserId(OCTO)))).unwrap();
    full.core.abilities.set_org_role(OCTO, 2, gitvault_authz::OrgRole::Owner);
}

/// `public_repos`, `total_private_repos` and `owned_private_repos` count
/// the repositories the account owns (`repository_counts`).
#[tokio::test]
async fn account_repository_counters() {
    let w = world_with(with_org);
    let r = w.send("GET", "/users/octo", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["public_repos"], 1, "{}", r.raw);

    let r = w.send("POST", "/user/repos", Some(json!({"name": "secret", "private": true}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("POST", "/user/repos", Some(json!({"name": "open"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("GET", "/users/octo", None).await;
    assert_eq!(r.body["public_repos"], 2, "{}", r.raw);
    let r = w.send("GET", "/user", None).await;
    assert_eq!(r.body["public_repos"], 2, "{}", r.raw);
    assert_eq!(r.body["total_private_repos"], 1, "{}", r.raw);
    assert_eq!(r.body["owned_private_repos"], 1, "{}", r.raw);
    // Anonymous viewers see the public count only.
    let r = w.send_as("GET", "/users/octo", None, None).await;
    assert_eq!(r.body["public_repos"], 2, "{}", r.raw);
    assert!(r.body.get("total_private_repos").is_none(), "{}", r.raw);

    let r = w.send("POST", "/orgs/acme/repos", Some(json!({"name": "site"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("POST", "/orgs/acme/repos", Some(json!({"name": "infra", "private": true}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("GET", "/orgs/acme", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["public_repos"], 1, "{}", r.raw);
    assert_eq!(r.body["total_private_repos"], 1, "{}", r.raw);
    assert_eq!(r.body["owned_private_repos"], 1, "{}", r.raw);
    // A deleted repository no longer counts.
    let r = w.send("DELETE", "/repos/octo/open", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/users/octo", None).await;
    assert_eq!(r.body["public_repos"], 1, "{}", r.raw);
}

/// Every ref update sets `pushed_at` (contents writes and git refs alike),
/// and never moves it back.
#[tokio::test]
async fn ref_updates_set_pushed_at() {
    use gitvault_repos::store::RepoStore;
    let w = world();
    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(r.body["pushed_at"], serde_json::Value::Null, "{}", r.raw);
    let body = json!({"message": "add", "content": "aGk=", "branch": "main"});
    let r = w.send("PUT", "/repos/octo/hello/contents/x.txt", Some(body)).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello", None).await;
    let pushed = r.body["pushed_at"].as_str().unwrap_or_default().to_owned();
    assert!(pushed.ends_with('Z'), "{}", r.raw);
    let r = w.send("GET", "/user/repos?sort=pushed", None).await;
    assert_eq!(r.body[0]["pushed_at"], pushed.as_str(), "{}", r.raw);

    // A new branch through the git refs API is a ref update too.
    let id = gitvault_core::ids::RepoId::new(REPO).unwrap();
    let mut repo = ready(w.full.core.repos.get(id)).unwrap().unwrap();
    repo.pushed_at = Some(1_600_000_000);
    w.full.core.repos.put(repo);
    let r = w
        .send("POST", "/repos/octo/hello/git/refs", Some(json!({"ref": "refs/heads/topic", "sha": w.main_sha})))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let after = ready(w.full.core.repos.get(id)).unwrap().unwrap().pushed_at.unwrap();
    assert!(after > 1_600_000_000);
}

async fn get_with(w: &World, uri: &str, if_none_match: Option<&str>) -> Res {
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    let mut req = Request::builder()
        .method("GET")
        .uri(uri)
        .header("x-client-ip", "10.0.0.1")
        .header("authorization", format!("token {}", w.token));
    if let Some(tag) = if_none_match {
        req = req.header("if-none-match", tag);
    }
    let res = w.app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let body = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
    Res { status, body, raw, headers }
}

/// Every JSON GET carries legacy's caching headers (`CacheHeaderSetter`):
/// `Cache-Control: private, max-age=60, s-maxage=60`, an ETag and
/// `Vary: Accept, Authorization, Cookie, X-GitVault-OTP`. `If-None-Match`
/// with the current tag is a 304 with the same headers; after a write the
/// old tag no longer matches, so a revalidating client sees the change.
#[tokio::test]
async fn gets_revalidate_with_etags() {
    let w = world();
    let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({"title": "Bug"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let paths = [
        "/repos/octo/hello",
        "/repos/octo/hello/issues",
        "/repos/octo/hello/issues/1",
        "/repos/octo/hello/issues/1/comments",
        "/repos/octo/hello/issues/1/timeline",
        "/repos/octo/hello/issues/1/events",
        "/repos/octo/hello/branches",
        "/repos/octo/hello/commits",
        "/repos/octo/hello/contents/README",
        "/repos/octo/hello/pulls",
        "/repos/octo/hello/labels",
        "/user",
        "/users/octo",
        "/user/repos",
        "/repos/octo/hello/events",
        "/users/octo/events",
    ];
    for p in paths {
        let r = get_with(&w, p, None).await;
        assert_eq!(r.status, StatusCode::OK, "{p}: {}", r.raw);
        let h = |k: &str| r.headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
        assert_eq!(h("cache-control"), "private, max-age=60, s-maxage=60", "{p}");
        assert_eq!(h("vary"), "Accept, Authorization, Cookie, X-GitVault-OTP", "{p}");
        let tag = h("etag");
        assert!(tag.starts_with('"') && tag.len() > 2, "{p}: etag {tag:?}");
        let again = get_with(&w, p, Some(&tag)).await;
        assert_eq!(again.status, StatusCode::NOT_MODIFIED, "{p}: {}", again.raw);
        assert_eq!(again.raw, "", "{p}");
        assert_eq!(again.headers.get("etag").and_then(|v| v.to_str().ok()), Some(tag.as_str()), "{p}");
        let weak = get_with(&w, p, Some(&format!("W/{tag}"))).await;
        assert_eq!(weak.status, StatusCode::NOT_MODIFIED, "{p}");
    }

    // A comment changes the timeline: the old tag is stale.
    let before = get_with(&w, "/repos/octo/hello/issues/1/timeline", None).await;
    let tag = before.headers["etag"].to_str().unwrap().to_owned();
    let r = w.send("POST", "/repos/octo/hello/issues/1/comments", Some(json!({"body": "fresh"}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let after = get_with(&w, "/repos/octo/hello/issues/1/timeline", Some(&tag)).await;
    assert_eq!(after.status, StatusCode::OK, "{}", after.raw);
    assert!(after.raw.contains("fresh"), "{}", after.raw);
    assert_ne!(after.headers["etag"], tag.as_str());
    // Anonymous responses are public and vary on Accept only.
    let anon = w.send_as("GET", "/repos/octo/hello", None, None).await;
    assert_eq!(anon.headers["cache-control"], "public, max-age=60, s-maxage=60");
    assert_eq!(anon.headers["vary"], "Accept");
}

/// `open_issues_count` counts open issues and pull requests (legacy
/// `repository.open_issues_count`), not a constant 0.
#[tokio::test]
async fn open_issues_count_counts_open_issues() {
    let w = world();
    let before = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(before.status, StatusCode::OK, "{}", before.raw);
    let base = before.body["open_issues_count"].as_u64().unwrap();
    for title in ["One", "Two"] {
        let r = w.send("POST", "/repos/octo/hello/issues", Some(json!({ "title": title }))).await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    }
    let two = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(two.body["open_issues_count"].as_u64(), Some(base + 2));
    assert_eq!(two.body["open_issues"], two.body["open_issues_count"]);

    let number = w.send("GET", "/repos/octo/hello/issues?per_page=1", None).await.body[0]["number"].as_u64().unwrap();
    let r = w.send("PATCH", &format!("/repos/octo/hello/issues/{number}"), Some(json!({"state": "closed"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let after = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(after.body["open_issues_count"].as_u64(), Some(base + 1));
}
