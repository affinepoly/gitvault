mod common;

use axum::http::{Method, StatusCode};
use common::*;
use serde_json::json;

async fn add(w: &World, body: &str) -> Res {
    call(w, Method::POST, "/user/emails", Some("octo"), Some(body)).await
}

#[tokio::test]
async fn add_list_and_paginate() {
    let w = world().await;
    let r = add(&w, r#"["octo@example.com","second@example.com"]"#).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(
        r.json,
        json!([
            {"email": "octo@example.com", "primary": true, "verified": false, "visibility": "public"},
            {"email": "second@example.com", "primary": false, "verified": false, "visibility": null},
        ])
    );
    assert!(r.raw.starts_with(r#"[{"email":"octo@example.com","primary":true,"verified":false,"visibility":"public"}"#));

    // a bare string and the {"emails": [...]} form are accepted too
    assert_eq!(add(&w, r#""third@example.com""#).await.status, StatusCode::CREATED);
    assert_eq!(add(&w, r#"{"emails":["fourth@example.com"]}"#).await.status, StatusCode::CREATED);

    let r = get(&w, "/user/emails?per_page=2", Some("octo")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json.as_array().unwrap().len(), 2);
    assert_eq!(
        link(&r),
        format!(
            "<{API}/user/emails?per_page=2&page=2>; rel=\"next\", <{API}/user/emails?per_page=2&page=2>; rel=\"last\""
        )
    );
    let r = get(&w, "/user/emails?per_page=2&page=2", Some("octo")).await;
    assert_eq!(r.json[1]["email"], "fourth@example.com");
    assert!(link(&r).contains("rel=\"prev\""));
}

#[tokio::test]
async fn add_validation() {
    let w = world().await;
    for body in ["", "[]", r#"{"emails":"x@example.com"}"#, "{}"] {
        let r = add(&w, body).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(r.json["message"], "Emails must be an Array of String values.");
    }
    let r = add(&w, r#"["ok@example.com", 5]"#).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json["errors"], json!([{"value": 5, "resource": "User", "field": "email", "code": "invalid"}]));
    let r = add(&w, r#"["not-an-email"]"#).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json["message"], "Validation Failed");
    let r = add(&w, "[").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(r.json["message"], "Problems parsing JSON");
}

#[tokio::test]
async fn delete_rules() {
    let w = world().await;
    add(&w, r#"["octo@example.com"]"#).await;
    let del = |body: &'static str| call(&w, Method::DELETE, "/user/emails", Some("octo"), Some(body));
    let r = del(r#"["octo@example.com"]"#).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json["message"], "Cannot delete last email address");
    assert_eq!(r.json["errors"][0]["value"], "octo@example.com");

    add(&w, r#"["other@example.com"]"#).await;
    let r = del(r#"["missing@example.com"]"#).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = del(r#"["other@example.com"]"#).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert!(r.raw.is_empty());
    let r = get(&w, "/user/emails", Some("octo")).await;
    assert_eq!(r.json.as_array().unwrap().len(), 1);
    let r = del("[]").await;
    assert_eq!(r.json["message"], "Emails must be an Array of String values.");
}

#[tokio::test]
async fn visibility_toggle() {
    let w = world().await;
    add(&w, r#"["octo@example.com"]"#).await;
    let set = |body: &'static str| call(&w, Method::PATCH, "/user/email/visibility", Some("octo"), Some(body));
    let r = set(r#"{"visibility":"public"}"#).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json["message"], "Email visibility is unchanged.");
    let r = set(r#"{"visibility":"private"}"#).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json, json!([{"email": "octo@example.com", "primary": true, "verified": false, "visibility": "private"}]));
    let r = set("{}").await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json["message"], "Invalid request.\n\n\"visibility\" wasn't supplied.");
    let r = set(r#"{"visibility":"secret"}"#).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn visibility_disabled_environment() {
    let w = world_with(|c| c.stealth_email_enabled = false).await;
    // Checked before authentication (user_emails.rb:159-162).
    let r = call(&w, Method::PATCH, "/user/email/visibility", None, Some("{}")).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json["message"], "Email visibility cannot be toggled in this environment.");
}

#[tokio::test]
async fn email_endpoints_refuse_anonymous_tokens_and_apps() {
    let w = world().await;
    assert_eq!(get(&w, "/user/emails", None).await.status, StatusCode::UNAUTHORIZED);
    // A classic token without `user:email` (scopes never set a forbidden
    // message: UserWithScopesAuthorizer).
    let r = get(&w, "/user/emails", Some("pat")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&w, Method::POST, "/user/emails", Some("inst"), Some("[]")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Resource not accessible by integration");
}

#[tokio::test]
async fn email_scopes_follow_the_scope_hierarchy() {
    let w = world().await;
    // `user:email` and its parent `user` list emails; `read:user` does not.
    for t in ["pat_email", "pat_user"] {
        assert_eq!(get(&w, "/user/emails", Some(t)).await.status, StatusCode::OK, "{t}");
    }
    assert_eq!(get(&w, "/user/emails", Some("pat_read_user")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&w, "/user/emails", Some("pat_repo")).await.status, StatusCode::NOT_FOUND);
    // Adding needs `user` (user_editor).
    let add = |t: &'static str| call(&w, Method::POST, "/user/emails", Some(t), Some(r#"["new@example.com"]"#));
    assert_eq!(add("pat_email").await.status, StatusCode::NOT_FOUND);
    assert_eq!(add("pat_user").await.status, StatusCode::CREATED);
}

#[tokio::test]
async fn fine_grained_tokens_need_the_emails_permission_on_the_user() {
    let w = world().await;
    assert_eq!(get(&w, "/user/emails", Some("fg_emails")).await.status, StatusCode::OK);
    let r = call(&w, Method::POST, "/user/emails", Some("fg_emails"), Some(r#"["fg@example.com"]"#)).await;
    assert_eq!(r.status, StatusCode::CREATED);
    // A grant for another account cannot see the user: 404.
    assert_eq!(get(&w, "/user/emails", Some("fg_members")).await.status, StatusCode::NOT_FOUND);
}
