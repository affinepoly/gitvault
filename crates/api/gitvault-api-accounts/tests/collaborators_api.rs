mod common;

use axum::http::StatusCode;
use common::*;
use serde_json::json;

#[tokio::test]
async fn check_collaborator() {
    let w = world().await;
    let repo = w.private_repo.get();
    let r = get(&w, &format!("/repositories/{repo}/collaborators/hubot"), Some("octo")).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = get(&w, &format!("/repositories/{repo}/collaborators/stranger"), Some("octo")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = get(&w, &format!("/repositories/{repo}/collaborators/ghost"), Some("octo")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.json["message"], "ghost is not a user");
    assert_eq!(r.json["documentation_url"], format!("{DOCS}/v3/repos/collaborators/#get"));

    // team grants count, including a parent team's
    w.b.abilities.0.add_team_member(77, w.outsider.id.0);
    w.b.abilities.0.set_parent_team(77, 70);
    w.b.abilities.0.grant_team(70, w.private_repo, gitvault_authz::RoleRef::Preset(gitvault_authz::RepoRole::Read));
    let r = get(&w, &format!("/repositories/{repo}/collaborators/stranger"), Some("octo")).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn collaborator_access() {
    let w = world().await;
    let private = w.private_repo.get();
    let public = w.public_repo.get();
    // private repository, no access: hidden
    let r = get(&w, &format!("/repositories/{private}/collaborators/hubot"), Some("stranger")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // public repository without push: 403, and 401 to anonymous callers
    let r = get(&w, &format!("/repositories/{public}/collaborators/hubot"), Some("stranger")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Must have push access to view repository collaborators.");
    let r = get(&w, &format!("/repositories/{public}/collaborators/hubot"), None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // a read-only token narrows the owner
    let r = get(&w, &format!("/repositories/{public}/collaborators/hubot"), Some("pat")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Resource not accessible by personal access token");
    // unknown repository
    assert_eq!(get(&w, "/repositories/999/collaborators/hubot", Some("octo")).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn permission_level() {
    let w = world().await;
    let repo = w.private_repo.get();
    let r = get(&w, &format!("/repositories/{repo}/collaborators/hubot/permission"), Some("octo")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(keys(&r.raw), ["permission", "user", "role_name"]);
    assert_eq!(r.json["permission"], "write");
    assert_eq!(r.json["role_name"], "write");
    assert_eq!(r.json["user"]["login"], "hubot");
    assert_eq!(
        r.json["user"]["permissions"],
        json!({"admin": false, "maintain": false, "push": true, "triage": true, "pull": true})
    );
    assert!(r.raw.contains(r#""permissions":{"admin":false,"maintain":false,"push":true,"triage":true,"pull":true},"role_name":"write"}"#));

    let r = get(&w, &format!("/repositories/{repo}/collaborators/octocat/permission"), Some("member")).await;
    assert_eq!(r.json["permission"], "admin");
    let r = get(&w, &format!("/repositories/{repo}/collaborators/stranger/permission"), Some("octo")).await;
    assert_eq!(r.json["permission"], "none");
    assert_eq!(r.json["role_name"], "");
    let public = w.public_repo.get();
    let r = get(&w, &format!("/repositories/{public}/collaborators/stranger/permission"), Some("octo")).await;
    assert_eq!(r.json["permission"], "read");

    let r = get(&w, &format!("/repositories/{public}/collaborators/hubot/permission"), Some("stranger")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Must have push access to view collaborator permission.");
    let r = get(&w, &format!("/repositories/{repo}/collaborators/ghost/permission"), Some("octo")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.json["message"], "ghost is not a user");
}
