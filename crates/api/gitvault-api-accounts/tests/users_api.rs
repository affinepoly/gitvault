mod common;

use axum::http::StatusCode;
use common::*;
use serde_json::json;

#[tokio::test]
async fn authenticated_user_needs_credentials() {
    let w = world().await;
    let r = get(&w, "/user", None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        r.json,
        json!({"message": "Requires authentication", "documentation_url": format!("{DOCS}/rest"), "status": "401"})
    );
    let r = get(&w, "/user", Some("nope")).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.json["message"], "Bad credentials");
    // allow_integrations: false
    let r = get(&w, "/user", Some("inst")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Resource not accessible by integration");
}

#[tokio::test]
async fn authenticated_user_private_body_in_legacy_order() {
    let w = world().await;
    let r = get(&w, "/user", Some("octo")).await;
    assert_eq!(r.status, StatusCode::OK);
    let id = w.octo.id.0;
    assert_eq!(
        keys(&r.raw),
        [
            "login", "id", "node_id", "avatar_url", "gravatar_id", "url", "html_url", "followers_url",
            "following_url", "gists_url", "starred_url", "subscriptions_url", "organizations_url", "repos_url",
            "events_url", "received_events_url", "type", "user_view_type", "site_admin", "name", "company",
            "blog", "location", "email", "hireable", "bio", "twitter_username", "notification_email",
            "public_repos", "public_gists", "followers", "following", "created_at", "updated_at",
            "private_gists", "total_private_repos", "owned_private_repos", "disk_usage", "collaborators",
            "two_factor_authentication", "plan",
        ]
    );
    let j = &r.json;
    assert_eq!(j["login"], "octocat");
    assert_eq!(j["id"], id);
    assert_eq!(j["node_id"], "U_kgAB");
    assert_eq!(j["url"], format!("{API}/users/octocat"));
    assert_eq!(j["html_url"], format!("{WEB}/octocat"));
    assert_eq!(j["following_url"], format!("{API}/users/octocat/following{{/other_user}}"));
    assert_eq!(j["type"], "User");
    assert_eq!(j["user_view_type"], "private");
    assert_eq!(j["name"], "The Octocat");
    assert_eq!(j["blog"], "");
    assert_eq!(j["company"], serde_json::Value::Null);
    assert_eq!(j["email"], "octo@example.com");
    assert_eq!(j["notification_email"], "octo@example.com");
    assert_eq!(j["created_at"], "2023-11-14T22:11:40Z");
    assert_eq!(j["two_factor_authentication"], true);
    assert_eq!(j["total_private_repos"], 3);
    assert_eq!(j["plan"], json!({"name": "pro", "space": 976562499u64, "collaborators": 0, "private_repos": 9999}));
    assert_eq!(keys(&serde_json::to_string(&j["plan"]).unwrap()).len(), 4);
    assert!(r.raw.contains(r#""plan":{"name":"pro","space":976562499,"collaborators":0,"private_repos":9999}"#));
}

#[tokio::test]
async fn token_gets_public_view_of_self() {
    // Without `read:user` (or `user`) a token sees the full (public) view,
    // never private fields.
    let w = world().await;
    let r = get(&w, "/user", Some("pat")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json["user_view_type"], "public");
    assert!(r.json.get("two_factor_authentication").is_none());
    assert!(r.json.get("plan").is_none());
}

#[tokio::test]
async fn user_by_login() {
    let w = world().await;
    let r = get(&w, "/users/OctoCat", Some("member")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json["login"], "octocat");
    assert_eq!(r.json["user_view_type"], "public");
    assert_eq!(r.json["email"], "octo@example.com");
    assert!(r.json.get("notification_email").is_none());
    assert!(r.json.get("total_private_repos").is_none());
    assert!(r.json.get("plan").is_none());

    // exclude_email for anonymous callers
    let r = get(&w, "/users/octocat", None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json["email"], serde_json::Value::Null);

    // self through the public route gets the private view
    let r = get(&w, "/users/octocat", Some("octo")).await;
    assert_eq!(r.json["user_view_type"], "private");

    // organizations are users too
    let r = get(&w, "/users/acme", None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json["type"], "Organization");
    assert_eq!(r.json["node_id"], gitvault_api::shared::node_id::node_id("O", w.acme.id.0));
}

#[tokio::test]
async fn unknown_and_hidden_users_are_404() {
    let w = world().await;
    let r = get(&w, "/users/ghost", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.json["message"], "Not Found");
    let r = get(&w, "/users/spammy", Some("octo")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // a spammy account still sees itself
    let r = get(&w, "/users/spammy", Some("spammy")).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn read_user_scope_shows_the_private_view() {
    let w = world().await;
    let r = get(&w, "/user", Some("pat_read_user")).await;
    assert_eq!(r.json["user_view_type"], "private");
    assert_eq!(r.json["two_factor_authentication"], true);
    // the private view carries the plan (user_dependency.rb:239)
    assert_eq!(r.json["plan"]["name"], "pro");
    let r = get(&w, "/user", Some("pat_user")).await;
    assert_eq!(r.json["user_view_type"], "private");
    assert_eq!(r.json["plan"]["name"], "pro");
    // `user:email` is a child of `user`, not of `read:user`.
    let r = get(&w, "/user", Some("pat_email")).await;
    assert_eq!(r.json["user_view_type"], "public");
    // Granular actors never get the private view (users.rb:422).
    let r = get(&w, "/user", Some("fg_emails")).await;
    assert_eq!(r.json["user_view_type"], "public");
}
