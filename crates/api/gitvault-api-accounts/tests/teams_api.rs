mod common;

use axum::http::{Method, StatusCode};
use common::*;
use serde_json::Value;

async fn create(w: &World, token: &str, body: &str) -> Res {
    call(w, Method::POST, "/orgs/acme/teams", Some(token), Some(body)).await
}

#[tokio::test]
async fn create_and_get() {
    let w = world().await;
    let r = create(&w, "octo", r#"{"name":"Rocket Science","description":"Up","privacy":"closed"}"#).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(
        keys(&r.raw),
        [
            "name", "id", "node_id", "slug", "description", "privacy", "notification_setting", "url", "html_url",
            "members_url", "repositories_url", "type", "organization_id", "permission", "created_at", "updated_at",
            "members_count", "repos_count", "organization", "parent",
        ]
    );
    let id = r.json["id"].as_u64().unwrap();
    let org = w.acme.id.0;
    assert_eq!(r.json["slug"], "rocket-science");
    assert_eq!(r.json["node_id"], gitvault_api_accounts::team_node_id(org, id));
    assert_eq!(r.json["url"], format!("{API}/organizations/{org}/team/{id}"));
    assert_eq!(r.json["html_url"], format!("{WEB}/orgs/acme/teams/rocket-science"));
    assert_eq!(r.json["notification_setting"], "notifications_enabled");
    assert_eq!(r.json["permission"], "pull");
    assert_eq!(r.json["organization"]["login"], "acme");
    assert_eq!(r.json["organization"]["type"], "Organization");
    assert_eq!(r.json["parent"], Value::Null);

    let r = get(&w, "/orgs/acme/teams/rocket-science", Some("member")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json["description"], "Up");

    // child team: privacy defaults to closed, parent embedded
    let r = create(&w, "octo", &format!(r#"{{"name":"Boosters","parent_team_id":{id}}}"#)).await;
    assert_eq!(r.status, StatusCode::CREATED);
    assert_eq!(r.json["privacy"], "closed");
    assert_eq!(r.json["parent"]["slug"], "rocket-science");
    assert!(r.json["parent"].get("parent").is_none());

    let r = get(&w, "/orgs/acme/teams/rocket-science/teams", Some("member")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json.as_array().unwrap().len(), 1);
    assert_eq!(r.json[0]["slug"], "boosters");
}

#[tokio::test]
async fn create_validation_and_access() {
    let w = world().await;
    let r = create(&w, "octo", "{}").await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json["message"], "Invalid request.\n\n\"name\" wasn't supplied.");
    let r = create(&w, "octo", r#"{"name":"a","permission":"admin"}"#).await;
    assert_eq!(r.json["message"], "Setting team permission to admin is no longer supported");
    let r = create(&w, "octo", r#"{"name":"a","permission":"triage"}"#).await;
    assert_eq!(r.json["message"], "Validation Failed");
    assert_eq!(r.json["errors"][0]["message"], "triage is not a valid team permission.");
    let r = create(&w, "octo", r#"{"name":"a","parent_team_id":999}"#).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Invalid parent team id");

    assert_eq!(create(&w, "octo", r#"{"name":"Ops"}"#).await.status, StatusCode::CREATED);
    let r = create(&w, "octo", r#"{"name":"ops"}"#).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.json["errors"][0],
        serde_json::json!({"resource": "Team", "code": "unprocessable", "field": "data",
            "message": "Name must be unique for this org"})
    );

    let r = create(&w, "stranger", r#"{"name":"x"}"#).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Must have admin rights to Repository.");
    let r = call(&w, Method::POST, "/orgs/acme/teams", None, Some(r#"{"name":"x"}"#)).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // a classic token without `admin:org`/`repo` acts as a non-owner
    let r = create(&w, "pat", r#"{"name":"x"}"#).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Must have admin rights to Repository.");
    let r = create(&w, "fg_acme_contents", r#"{"name":"x"}"#).await;
    assert_eq!(r.json["message"], "Resource not accessible by personal access token");
    for (t, name) in [("pat_admin_org", "a1"), ("pat_repo", "a2"), ("fg_members", "a3")] {
        let r = create(&w, t, &format!(r#"{{"name":"{name}"}}"#)).await;
        assert_eq!(r.status, StatusCode::CREATED, "{t}");
    }
}

#[tokio::test]
async fn list_visibility_and_pagination() {
    let w = world().await;
    // secret by default (no parent)
    create(&w, "octo", r#"{"name":"Zeta"}"#).await;
    create(&w, "octo", r#"{"name":"Alpha","privacy":"closed"}"#).await;
    create(&w, "octo", r#"{"name":"Beta","privacy":"closed"}"#).await;

    let r = get(&w, "/orgs/acme/teams", Some("octo")).await;
    let slugs: Vec<&str> = r.json.as_array().unwrap().iter().map(|t| t["slug"].as_str().unwrap()).collect();
    assert_eq!(slugs, ["alpha", "beta", "zeta"]);

    let r = get(&w, "/orgs/acme/teams", Some("member")).await;
    assert_eq!(r.json.as_array().unwrap().len(), 2);
    assert_eq!(get(&w, "/orgs/acme/teams/zeta", Some("member")).await.status, StatusCode::NOT_FOUND);

    // membership in the secret team makes it visible
    let zeta = get(&w, "/orgs/acme/teams/zeta", Some("octo")).await.json["id"].as_u64().unwrap();
    w.b.abilities.0.add_team_member(zeta, w.member.id.0);
    assert_eq!(get(&w, "/orgs/acme/teams/zeta", Some("member")).await.status, StatusCode::OK);

    let r = get(&w, "/orgs/acme/teams?per_page=1&page=2", Some("octo")).await;
    assert_eq!(r.json[0]["slug"], "beta");
    assert_eq!(
        link(&r),
        format!(
            "<{API}/organizations/{0}/teams?per_page=1&page=1>; rel=\"prev\", <{API}/organizations/{0}/teams?per_page=1&page=3>; rel=\"next\", <{API}/organizations/{0}/teams?per_page=1&page=3>; rel=\"last\", <{API}/organizations/{0}/teams?per_page=1&page=1>; rel=\"first\"",
            w.acme.id.0
        )
    );

    let r = get(&w, "/orgs/acme/teams", Some("stranger")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(get(&w, "/orgs/acme/teams", None).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn update_and_delete() {
    let w = world().await;
    create(&w, "octo", r#"{"name":"Ops","privacy":"closed"}"#).await;
    let patch = |token: &'static str, body: &'static str| {
        call(&w, Method::PATCH, "/orgs/acme/teams/ops", Some(token), Some(body))
    };
    // admin_team sets no forbidden message
    assert_eq!(patch("member", r#"{"name":"x"}"#).await.status, StatusCode::NOT_FOUND);
    let r = patch("octo", r#"{"permission":"admin"}"#).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.json["documentation_url"], format!("{DOCS}/rest/reference/teams#update-a-team"));
    let r = patch("octo", r#"{"name":"Site Ops","description":"pager","notification_setting":"notifications_disabled","permission":"push"}"#).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json["slug"], "site-ops");
    assert_eq!(r.json["description"], "pager");
    assert_eq!(r.json["notification_setting"], "notifications_disabled");
    assert_eq!(r.json["permission"], "push");
    assert_eq!(get(&w, "/orgs/acme/teams/ops", Some("octo")).await.status, StatusCode::NOT_FOUND);

    let r = call(&w, Method::DELETE, "/orgs/acme/teams/site-ops", Some("member"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(&w, Method::DELETE, "/orgs/acme/teams/site-ops", Some("octo"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(get(&w, "/orgs/acme/teams/site-ops", Some("octo")).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn team_repository_check() {
    let w = world().await;
    let parent = create(&w, "octo", r#"{"name":"Core","privacy":"closed"}"#).await.json["id"].as_u64().unwrap();
    create(&w, "octo", &format!(r#"{{"name":"Child","parent_team_id":{parent}}}"#)).await;
    let repo = w.private_repo;
    let uri = format!("/orgs/acme/teams/child/repositories/{}", repo.get());
    assert_eq!(get(&w, &uri, Some("octo")).await.status, StatusCode::NOT_FOUND);
    // inherited from the parent team
    w.b.abilities.0.grant_team(parent, repo, gitvault_authz::RoleRef::Preset(gitvault_authz::RepoRole::Read));
    let r = get(&w, &uri, Some("octo")).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    // the caller must be able to read the repository
    assert_eq!(get(&w, &uri, Some("stranger")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&w, "/orgs/acme/teams/child/repositories/0", Some("octo")).await.status, StatusCode::NOT_FOUND);
}

/// The live report: `GET /orgs/{org}/teams/{slug}/members` answered 404.
#[tokio::test]
async fn list_team_members() {
    let w = world().await;
    let r = create(&w, "octo", r#"{"name":"Core","privacy":"closed"}"#).await;
    let core = r.json["id"].as_u64().unwrap();
    let r = create(&w, "octo", &format!(r#"{{"name":"Child","parent_team_id":{core}}}"#)).await;
    let child = r.json["id"].as_u64().unwrap_or_else(|| panic!("{}", r.raw));
    let r = create(&w, "octo", r#"{"name":"Secret","privacy":"secret"}"#).await;
    assert_eq!(r.status, StatusCode::CREATED);
    w.b.abilities.0.add_team_member(core, w.octo.id.0);
    w.b.abilities.0.add_team_member(child, w.member.id.0);

    // Members of child teams are members too, ordered by id.
    let r = get(&w, "/orgs/acme/teams/core/members", Some("member")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let logins: Vec<&str> = r.json.as_array().unwrap().iter().map(|u| u["login"].as_str().unwrap()).collect();
    assert_eq!(logins, [w.octo.login.as_str(), w.member.login.as_str()]);
    assert_eq!(r.json[0]["type"], "User");
    assert!(r.json[0].get("email").is_none(), "simple_user_hash: {}", r.raw);
    let r = get(&w, "/orgs/acme/teams/child/members", Some("member")).await;
    assert_eq!(r.json.as_array().unwrap().len(), 1, "{}", r.raw);

    // role: org owners count as maintainers.
    let r = get(&w, "/orgs/acme/teams/core/members?role=maintainer", Some("member")).await;
    assert_eq!(r.json[0]["login"], w.octo.login.as_str(), "{}", r.raw);
    assert_eq!(r.json.as_array().unwrap().len(), 1);
    let r = get(&w, "/orgs/acme/teams/core/members?role=member", Some("member")).await;
    assert_eq!(r.json[0]["login"], w.member.login.as_str(), "{}", r.raw);
    assert_eq!(r.json.as_array().unwrap().len(), 1);

    // `get_team`: outsiders and secret teams of others are 404.
    assert_eq!(get(&w, "/orgs/acme/teams/core/members", Some("stranger")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&w, "/orgs/acme/teams/secret/members", Some("member")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&w, "/orgs/acme/teams/secret/members", Some("octo")).await.status, StatusCode::OK);
    assert_eq!(get(&w, "/orgs/acme/teams/nope/members", Some("octo")).await.status, StatusCode::NOT_FOUND);
}
