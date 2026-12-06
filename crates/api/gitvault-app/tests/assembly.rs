//! The full router: it builds (axum panics at build time on overlapping
//! routes and conflicting parameter names), and the shared paths reach the
//! right crate.

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::*;

#[tokio::test]
async fn the_full_router_builds_and_answers() {
    let w = world();
    let r = w.send("GET", "/nope", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(
        r.body,
        json!({"message": "Not Found", "documentation_url": format!("{DOCS}/rest"), "status": "404"})
    );
    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
}

/// `commits/*`: get-commit for a plain ref (also one with a slash-free
/// suffix that only looks like an endpoint), 404 for the suffixes no crate
/// serves.
#[tokio::test]
async fn the_commit_splat_reaches_get_commit() {
    let w = world();
    let r = w.send("GET", "/repos/octo/hello/commits/main", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["sha"], w.main_sha);
    let r = w.send("GET", &format!("/repos/octo/hello/commits/{}", w.feature_sha), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/commits/main/branches-where-head", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

/// One protection store: what the protection API writes is what get-branch
/// reports and what ref writes enforce.
#[tokio::test]
async fn api_configured_protection_is_enforced_on_ref_writes() {
    let w = world();
    let r = w
        .send(
            "PUT",
            "/repos/octo/hello/branches/main/protection",
            Some(json!({
                "required_status_checks": null,
                "enforce_admins": true,
                "required_pull_request_reviews": {"required_approving_review_count": 1},
                "restrictions": null
            })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    // The branch splat: protection suffix, then get-branch with the rest.
    let r = w
        .send("GET", "/repos/octo/hello/branches/main/protection", None)
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/branches/main", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["protected"], true);
    let r = w
        .send("GET", "/repos/octo/hello/branches/feature", None)
        .await;
    assert_eq!(r.body["protected"], false);
    // A method no route defines under the splat.
    let r = w
        .send("POST", "/repos/octo/hello/branches/main", Some(json!({})))
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // A fast-forward of the protected branch through the refs API is refused.
    let r = w
        .send(
            "PATCH",
            "/repos/octo/hello/git/refs/heads/main",
            Some(json!({"sha": w.feature_sha})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(
        r.body["message"],
        "Changes must be made through a pull request."
    );
    assert_eq!(
        r.body["documentation_url"],
        format!("{DOCS}/articles/about-protected-branches")
    );
    // The unprotected branch moves.
    let r = w
        .send(
            "PATCH",
            "/repos/octo/hello/git/refs/heads/feature",
            Some(json!({"sha": w.main_sha, "force": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
}

/// Contents writes create objects in the repository's git and move the
/// ref through the core: a branch protected through the API refuses the
/// commit, an unprotected one takes it, and the new file reads back.
#[tokio::test]
async fn contents_writes_go_through_api_configured_protection() {
    let w = world();
    let r = w
        .send(
            "PUT",
            "/repos/octo/hello/branches/main/protection",
            Some(json!({
                "required_status_checks": null,
                "enforce_admins": true,
                "required_pull_request_reviews": {"required_approving_review_count": 1},
                "restrictions": null
            })),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    // "aGVsbG8=" is "hello".
    let put = |branch: &str| json!({"message": "add a file", "content": "aGVsbG8=", "branch": branch});
    // 409 with the protection message (repository_contents.rb:221).
    let r = w.send("PUT", "/repos/octo/hello/contents/new.txt", Some(put("main"))).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);
    assert_eq!(r.body["message"], "Could not create file: Changes must be made through a pull request.");
    let r = w.send("GET", "/repos/octo/hello/branches/main", None).await;
    assert_eq!(r.body["commit"]["sha"], w.main_sha.as_str(), "{}", r.raw);

    let r = w.send("PUT", "/repos/octo/hello/contents/new.txt", Some(put("feature"))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let commit = r.body["commit"]["sha"].as_str().unwrap().to_owned();
    assert_eq!(r.body["commit"]["author"]["name"], "octo", "{}", r.raw);
    assert!(r.body["commit"]["author"]["email"].as_str().unwrap().contains("+octo@users.noreply."), "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/branches/feature", None).await;
    assert_eq!(r.body["commit"]["sha"], commit.as_str(), "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/contents/new.txt?ref=feature", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["content"].as_str().unwrap().replace('\n', ""), "aGVsbG8=", "{}", r.raw);
}
