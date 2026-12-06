mod common;

use axum::http::{Method, StatusCode};
use common::*;
use gitvault_orgs::{OrgId, OrgStore};
use serde_json::{json, Value};

#[tokio::test]
async fn org_body_by_viewer() {
    let w = world().await;
    let r = get(&w, "/orgs/acme", None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        keys(&r.raw),
        [
            "login", "id", "node_id", "url", "repos_url", "events_url", "hooks_url", "issues_url", "members_url",
            "public_members_url", "avatar_url", "description", "name", "company", "blog", "location", "email",
            "twitter_username", "is_verified", "has_organization_projects", "has_repository_projects",
            "public_repos", "public_gists", "followers", "following", "html_url", "created_at", "updated_at",
            "archived_at", "type",
        ]
    );
    assert_eq!(r.json["url"], format!("{API}/orgs/acme"));
    assert_eq!(r.json["members_url"], format!("{API}/orgs/acme/members{{/member}}"));
    assert_eq!(r.json["description"], "Rockets");
    assert_eq!(r.json["name"], "Acme Corp");
    assert_eq!(r.json["type"], "Organization");
    assert!(r.json.get("plan").is_none());

    // members: private block and plan with seats
    let r = get(&w, "/orgs/acme", Some("member")).await;
    assert_eq!(r.json["total_private_repos"], 2);
    assert_eq!(r.json["billing_email"], Value::Null);
    assert_eq!(r.json["plan"], json!({"name": "team", "space": 1, "private_repos": 10, "filled_seats": 2, "seats": 5}));

    // owners: owner_private values
    let r = get(&w, "/orgs/acme", Some("octo")).await;
    assert_eq!(r.json["billing_email"], "billing@acme.test");
    assert_eq!(r.json["default_repository_permission"], "none");

    // a token without an org scope: public view
    let r = get(&w, "/orgs/acme", Some("pat")).await;
    assert!(r.json.get("total_private_repos").is_none());
    // `read:org` reads the member view and the plan; settings need
    // `admin:org` (or `repo`)
    let r = get(&w, "/orgs/acme", Some("pat_read_org")).await;
    assert_eq!(r.json["total_private_repos"], 2);
    assert_eq!(r.json["billing_email"], Value::Null);
    assert_eq!(r.json["plan"]["seats"], 5);
    for t in ["pat_admin_org", "pat_repo"] {
        let r = get(&w, "/orgs/acme", Some(t)).await;
        assert_eq!(r.json["billing_email"], "billing@acme.test", "{t}");
    }
    // the plan comes with the private views (organizations_dependency.rb:109)
    assert_eq!(get(&w, "/orgs/acme", Some("pat_repo")).await.json["plan"]["seats"], 5);
}

#[tokio::test]
async fn unknown_org_or_user_login_is_404() {
    let w = world().await;
    assert_eq!(get(&w, "/orgs/nope", None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&w, "/orgs/octocat", None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn list_members() {
    let w = world().await;
    let r = get(&w, "/orgs/acme/members", Some("member")).await;
    assert_eq!(r.status, StatusCode::OK);
    let logins: Vec<&str> = r.json.as_array().unwrap().iter().map(|u| u["login"].as_str().unwrap()).collect();
    assert_eq!(logins, ["hubot", "octocat"]);
    assert_eq!(keys(&serde_json::to_string(&r.json[0]).unwrap()).len(), 19);

    let r = get(&w, "/orgs/acme/members?role=admin", Some("member")).await;
    assert_eq!(r.json.as_array().unwrap().len(), 1);

    let r = get(&w, "/orgs/acme/members?per_page=1", Some("octo")).await;
    assert_eq!(r.json.as_array().unwrap().len(), 1);
    assert_eq!(
        link(&r),
        format!("<{API}/organizations/{0}/members?per_page=1&page=2>; rel=\"next\", <{API}/organizations/{0}/members?per_page=1&page=2>; rel=\"last\"", w.acme.id.0)
    );

    // public membership is not modelled: outsiders see nobody
    let r = get(&w, "/orgs/acme/members", Some("stranger")).await;
    assert_eq!(r.json, json!([]));

    let r = get(&w, "/orgs/acme/members?filter=2fa_disabled", Some("member")).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json["message"], "Only owners can use this filter.");
    assert_eq!(r.json["documentation_url"], format!("{DOCS}/v3/orgs/members/#audit-two-factor-auth"));
    // octocat has 2FA on, hubot not
    let r = get(&w, "/orgs/acme/members?filter=2fa_disabled", Some("octo")).await;
    assert_eq!(r.json[0]["login"], "hubot");
    assert_eq!(r.json.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn check_membership() {
    let w = world().await;
    let r = get(&w, "/orgs/acme/members/octocat", Some("member")).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = get(&w, "/orgs/acme/members/stranger", Some("member")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.json["message"], "User does not exist or is not a member of the organization");
    let r = get(&w, "/orgs/acme/members/octocat", Some("stranger")).await;
    assert_eq!(r.status, StatusCode::FOUND);
    assert_eq!(r.headers["location"], format!("{API}/organizations/{}/public_members/octocat", w.acme.id.0));
    assert_eq!(get(&w, "/orgs/acme/members/ghost", Some("member")).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn get_membership() {
    let w = world().await;
    let r = get(&w, "/orgs/acme/memberships/hubot", Some("member")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        keys(&r.raw),
        [
            "url", "state", "role", "organization_url", "user", "direct_membership",
            "enterprise_teams_providing_indirect_membership", "organization",
        ]
    );
    assert_eq!(r.json["url"], format!("{API}/orgs/acme/memberships/hubot"));
    assert_eq!(r.json["state"], "active");
    assert_eq!(r.json["role"], "member");
    assert_eq!(r.json["organization"]["login"], "acme");
    assert!(r.json["organization"].get("name").is_none());

    let r = get(&w, "/orgs/acme/memberships/octocat", Some("member")).await;
    assert_eq!(r.json["role"], "admin");

    let r = get(&w, "/orgs/acme/memberships/hubot", Some("stranger")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "You must be a member of acme to see membership information for hubot.");
    assert_eq!(get(&w, "/orgs/acme/memberships/hubot", None).await.status, StatusCode::UNAUTHORIZED);
    // the user themself may look, and a non-member has no membership
    let r = get(&w, "/orgs/acme/memberships/stranger", Some("stranger")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

async fn put(w: &World, user: &str, token: &str, body: &str) -> Res {
    call(w, Method::PUT, &format!("/orgs/acme/memberships/{user}"), Some(token), Some(body)).await
}

#[tokio::test]
async fn set_membership() {
    let w = world().await;
    let r = put(&w, "hubot", "octo", r#"{"role":"admin"}"#).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json["role"], "admin");
    let org = w.b.orgs.get_org(OrgId(w.acme.id.0)).await.unwrap();
    assert!(org.owners().any(|u| u.0 == w.member.id.0));

    let r = put(&w, "hubot", "octo", r#"{"role":"boss"}"#).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json["message"], "User must have a valid role.");
    let r = put(&w, "octocat", "octo", "{}").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "You cannot demote yourself. Admins must be demoted by another admin.");
    let r = put(&w, "acme", "octo", "{}").await;
    assert_eq!(r.json["message"], "Members must be users, not organizations.");

    // invitations are not modelled
    let r = put(&w, "stranger", "octo", "{}").await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    let r = put(&w, "stranger", "stranger", "{}").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "You must be an admin to add or update an organization membership.");
    let r = call(&w, Method::PUT, "/orgs/acme/memberships/stranger", None, Some("{}")).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // a classic token without `admin:org`/`repo` acts as a non-owner
    let r = put(&w, "stranger", "pat", "{}").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "You must be an admin to add or update an organization membership.");
    let r = put(&w, "stranger", "pat_read_org", "{}").await;
    assert_eq!(r.json["message"], "You must be an admin to add or update an organization membership.");
    // a fine-grained token that sees the organization without
    // `members: write` is told what it lacks
    let r = put(&w, "stranger", "fg_acme_contents", "{}").await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Resource not accessible by personal access token");
}

#[tokio::test]
async fn set_membership_adds_with_bypass_and_guards_last_owner() {
    let w = world_with(|c| c.bypass_org_invites = true).await;
    let r = put(&w, "stranger", "octo", "{}").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json["role"], "member");
    // hubot (member) promoted, then octocat demoted by hubot, then hubot is last owner
    put(&w, "hubot", "octo", r#"{"role":"admin"}"#).await;
    assert_eq!(put(&w, "octocat", "member", "{}").await.status, StatusCode::OK);
    let r = call(&w, Method::DELETE, "/orgs/acme/memberships/hubot", Some("member"), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Cannot remove the last owner");
}

#[tokio::test]
async fn remove_member_and_membership() {
    let w = world().await;
    let r = call(&w, Method::DELETE, "/orgs/acme/members/hubot", Some("member"), None).await;
    // v4_manage_org_users sets no forbidden message: hidden
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&w, Method::DELETE, "/orgs/acme/members/stranger", Some("octo"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.json["message"], "Cannot find stranger");
    let r = call(&w, Method::DELETE, "/orgs/acme/members/hubot", Some("octo"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = call(&w, Method::DELETE, "/orgs/acme/memberships/hubot", Some("octo"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.json["message"], "Cannot find hubot");
    let r = call(&w, Method::DELETE, "/orgs/acme/memberships/octocat", Some("stranger"), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "You must be an admin to remove an organization membership.");
}

#[tokio::test]
async fn outside_collaborators() {
    let w = world().await;
    let uri = "/orgs/acme/outside_collaborators/hubot";
    let r = call(&w, Method::PUT, uri, Some("member"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&w, Method::DELETE, uri, Some("octo"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json["message"], "You cannot specify an organization member to remove as an outside collaborator.");
    let r = call(&w, Method::PUT, uri, Some("octo"), Some(r#"{"async":true}"#)).await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    let org = w.b.orgs.get_org(OrgId(w.acme.id.0)).await.unwrap();
    assert!(org.is_outside_collaborator(gitvault_orgs::UserId(w.member.id.0)));
    let r = call(&w, Method::PUT, uri, Some("octo"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.json["message"], "hubot is not a member of the acme organization.");
    let r = call(&w, Method::PUT, "/orgs/acme/outside_collaborators/octocat", Some("octo"), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Cannot convert the last owner to an outside collaborator");

    let r = call(&w, Method::DELETE, uri, Some("stranger"), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "You must be an owner of this organization to remove outside collaborators.");
    let r = call(&w, Method::DELETE, uri, Some("octo"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let org = w.b.orgs.get_org(OrgId(w.acme.id.0)).await.unwrap();
    assert!(!org.is_outside_collaborator(gitvault_orgs::UserId(w.member.id.0)));
}

#[tokio::test]
async fn org_member_scopes() {
    let w = world_with(|c| c.bypass_org_invites = true).await;
    // `org_member_reader` accepts `read:org`, `repo` and `user`.
    for t in ["pat_read_org", "pat_repo", "pat_user", "pat_admin_org", "fg_members"] {
        let r = get(&w, "/orgs/acme/members", Some(t)).await;
        assert_eq!(r.json.as_array().map(Vec::len), Some(2), "{t}");
    }
    // Without it, the caller is a non-member: no private members.
    let r = get(&w, "/orgs/acme/members", Some("pat_email")).await;
    assert_eq!(r.json.as_array().map(Vec::len), Some(0));
    // `admin:org` and `members: write` manage memberships.
    for t in ["pat_admin_org", "fg_members"] {
        let r = put(&w, "stranger", t, "{}").await;
        assert_eq!(r.status, StatusCode::OK, "{t}");
    }
}
