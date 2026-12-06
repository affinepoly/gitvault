//! repos/list-collaborators and repos/list-teams.

mod common;

use axum::http::StatusCode;
use common::*;
use gitvault_authz::{OrgRole, Owner, RepoFacts, RepoRole, RoleRef, Visibility};
use gitvault_core::RepoId;
use gitvault_orgs::{MemberRole, OrgId, OrgStore, Team, TeamId, TeamPrivacy, UserId};
use gitvault_users::{AccountType, NewUser, User, UserStore};
use serde_json::{json, Value};

async fn add_user(w: &World, login: &str) -> User {
    w.b.users
        .store
        .create_user(&NewUser { login: login.into(), account_type: AccountType::User, enterprise_managed: false })
        .await
        .unwrap()
}

async fn add_org_member(w: &World, login: &str) -> User {
    let u = add_user(w, login).await;
    let mut org = w.b.orgs.get_org(OrgId(w.acme.id.0)).await.unwrap();
    org.add_member(UserId(u.id.0), MemberRole::Member).unwrap();
    w.b.orgs.update_org(&org).await.unwrap();
    w.b.abilities.0.set_org_role(u.id.0, w.acme.id.0, OrgRole::Member);
    w.b.authn.insert(login, u.id.0);
    u
}

fn grant(w: &World, user: &User, repo: RepoId, role: RepoRole) {
    w.b.abilities.0.grant_user(user.id.0, repo, RoleRef::Preset(role));
}

fn logins(r: &Res) -> Vec<String> {
    r.json.as_array().unwrap_or_else(|| panic!("not a list: {}", r.raw)).iter().map(|u| {
        u.get("login").or_else(|| u.get("slug")).and_then(Value::as_str).unwrap().to_owned()
    }).collect()
}

async fn collaborators(w: &World, query: &str, token: &str) -> Res {
    get(w, &format!("/repositories/{}/collaborators{query}", w.private_repo.get()), Some(token)).await
}

#[tokio::test]
async fn lists_direct_team_and_owner_collaborators_by_id() {
    let w = world().await;
    // stranger: an outside collaborator; carol: an org member reaching the
    // repository through a child of a granted team; dave: a member with no access.
    grant(&w, &w.outsider, w.private_repo, RepoRole::Read);
    let carol = add_org_member(&w, "carol").await;
    add_org_member(&w, "dave").await;
    let ab = &w.b.abilities.0;
    ab.grant_team(10, w.private_repo, RoleRef::Preset(RepoRole::Maintain));
    ab.set_parent_team(11, 10);
    ab.add_team_member(11, carol.id.0);

    let r = collaborators(&w, "", "octo").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(logins(&r), ["octocat", "hubot", "stranger", "carol"]);
    let first = r.raw.split("},{").next().unwrap().to_owned() + "}}";
    let k = keys(&first[1..]);
    assert_eq!(k.first().map(String::as_str), Some("login"));
    assert_eq!(&k[k.len() - 2..], ["permissions", "role_name"]);
    assert_eq!(r.json[0]["role_name"], "admin");
    assert_eq!(r.json[1]["role_name"], "write");
    assert_eq!(r.json[2]["role_name"], "read");
    assert_eq!(r.json[3]["role_name"], "maintain");
    assert_eq!(
        r.json[3]["permissions"],
        json!({"admin": false, "maintain": true, "push": true, "triage": true, "pull": true})
    );

    // the organization's base permission adds every member
    ab.set_org_base_permission(w.acme.id.0, Some(RepoRole::Read));
    let r = collaborators(&w, "", "octo").await;
    assert_eq!(logins(&r), ["octocat", "hubot", "stranger", "carol", "dave"]);
    assert_eq!(r.json[4]["role_name"], "read");
    // ...but not to a push filter
    let r = collaborators(&w, "?permission=push", "octo").await;
    assert_eq!(logins(&r), ["octocat", "hubot", "carol"]);
}

#[tokio::test]
async fn affiliation_filters() {
    let w = world().await;
    grant(&w, &w.outsider, w.private_repo, RepoRole::Admin);
    let carol = add_org_member(&w, "carol").await;
    w.b.abilities.0.grant_team(10, w.private_repo, RoleRef::Preset(RepoRole::Write));
    w.b.abilities.0.add_team_member(10, carol.id.0);

    assert_eq!(logins(&collaborators(&w, "?affiliation=direct", "octo").await), ["hubot", "stranger"]);
    assert_eq!(logins(&collaborators(&w, "?affiliation=outside", "octo").await), ["stranger"]);
    assert_eq!(logins(&collaborators(&w, "?affiliation=all", "octo").await), ["octocat", "hubot", "stranger", "carol"]);
    // unknown values are `all`
    assert_eq!(logins(&collaborators(&w, "?affiliation=bogus", "octo").await).len(), 4);
    assert_eq!(logins(&collaborators(&w, "?affiliation=outside&permission=admin", "octo").await), ["stranger"]);
    assert!(logins(&collaborators(&w, "?affiliation=outside&permission=push&per_page=1&page=2", "octo").await)
        .is_empty());
    assert_eq!(logins(&collaborators(&w, "?affiliation=direct&permission=admin", "octo").await), ["stranger"]);

    // a viewer outside the organization sees no member through it
    assert_eq!(logins(&collaborators(&w, "", "stranger").await), ["hubot", "stranger"]);
    // with a filter, members with a direct grant stay (hiding where access comes from)
    assert_eq!(logins(&collaborators(&w, "?permission=push", "stranger").await), ["hubot", "stranger"]);
}

#[tokio::test]
async fn permission_filters() {
    let w = world().await;
    let tri = add_user(&w, "tri").await;
    grant(&w, &tri, w.private_repo, RepoRole::Triage);
    let keeper = add_user(&w, "keeper").await;
    grant(&w, &keeper, w.private_repo, RepoRole::Maintain);
    let carol = add_org_member(&w, "carol").await;
    w.b.abilities.0.grant_team(10, w.private_repo, RoleRef::Preset(RepoRole::Triage));
    w.b.abilities.0.add_team_member(10, carol.id.0);

    assert_eq!(logins(&collaborators(&w, "?permission=pull", "octo").await), ["octocat", "hubot", "tri", "keeper", "carol"]);
    // triage: write and above, plus triage holders (directly or through a team)
    assert_eq!(logins(&collaborators(&w, "?permission=triage", "octo").await), ["octocat", "hubot", "tri", "keeper", "carol"]);
    assert_eq!(logins(&collaborators(&w, "?permission=push", "octo").await), ["octocat", "hubot", "keeper"]);
    // maintain: admin, plus maintain holders
    assert_eq!(logins(&collaborators(&w, "?permission=maintain", "octo").await), ["octocat", "keeper"]);
    let r = collaborators(&w, "?permission=admin", "octo").await;
    assert_eq!(logins(&r), ["octocat"]);
    assert_eq!(r.json[0]["permissions"]["admin"], true);
    // triage holders by affiliation
    assert_eq!(logins(&collaborators(&w, "?permission=triage&affiliation=outside", "octo").await), ["tri", "keeper"]);
    assert_eq!(logins(&collaborators(&w, "?permission=triage&affiliation=direct", "octo").await), ["hubot", "tri", "keeper"]);

    let r = collaborators(&w, "?permission=write", "octo").await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.json["message"],
        "The permission 'write' is not valid. Supported values are: pull, triage, push, maintain, admin."
    );
    assert_eq!(r.json["documentation_url"], format!("{DOCS}/rest/collaborators/collaborators#list-repository-collaborators"));
}

#[tokio::test]
async fn paginates_with_link_headers() {
    let w = world().await;
    grant(&w, &w.outsider, w.private_repo, RepoRole::Read);
    let r = collaborators(&w, "?per_page=2", "octo").await;
    assert_eq!(logins(&r), ["octocat", "hubot"]);
    let l = link(&r);
    assert!(l.contains(&format!("{API}/repositories/42/collaborators?per_page=2&page=2>; rel=\"next\"")), "{l}");
    let r = collaborators(&w, "?per_page=2&page=2", "octo").await;
    assert_eq!(logins(&r), ["stranger"]);
    assert!(link(&r).contains("rel=\"prev\""));
}

#[tokio::test]
async fn user_owned_repository_lists_its_owner() {
    let w = world().await;
    let repo = RepoId::new(50).unwrap();
    w.b.abilities.0.put_repo(
        repo,
        RepoFacts { owner: Owner::User(w.octo.id.0), visibility: Visibility::Private, archived: false, locked: false },
    );
    grant(&w, &w.member, repo, RepoRole::Write);
    let r = get(&w, "/repositories/50/collaborators", Some("octo")).await;
    assert_eq!(logins(&r), ["octocat", "hubot"]);
    let r = get(&w, "/repositories/50/collaborators?affiliation=outside", Some("octo")).await;
    assert_eq!(logins(&r), ["hubot"]);
    let r = get(&w, "/repositories/50/collaborators?affiliation=direct&permission=admin", Some("member")).await;
    assert_eq!(logins(&r), ["octocat"]);
    // no teams outside organizations
    let r = get(&w, "/repositories/50/teams", Some("octo")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.raw, "[]");
}

#[tokio::test]
async fn list_collaborators_access() {
    let w = world().await;
    let private = w.private_repo.get();
    let public = w.public_repo.get();
    // private repository without access: hidden; read-only: hidden as well
    let r = get(&w, &format!("/repositories/{private}/collaborators"), Some("stranger")).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // public repository without push: 403, and 401 to anonymous callers
    let r = get(&w, &format!("/repositories/{public}/collaborators"), Some("stranger")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Must have push access to view repository collaborators.");
    let r = get(&w, &format!("/repositories/{public}/collaborators"), None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = get(&w, &format!("/repositories/{private}/collaborators"), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    // a read-only token narrows the owner; so does a read-only installation
    let r = get(&w, &format!("/repositories/{public}/collaborators"), Some("pat")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Resource not accessible by personal access token");
    let r = get(&w, &format!("/repositories/{public}/collaborators"), Some("inst")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    // a classic token with `repo` carries the owner
    let r = get(&w, &format!("/repositories/{private}/collaborators"), Some("pat_repo")).await;
    assert_eq!(r.status, StatusCode::OK);
    // the permission is validated after access
    let r = get(&w, &format!("/repositories/{public}/collaborators?permission=x"), Some("stranger")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(get(&w, "/repositories/999/collaborators", Some("octo")).await.status, StatusCode::NOT_FOUND);
}

async fn team(w: &World, id: u64, name: &str, privacy: TeamPrivacy, parent: Option<u64>) -> Team {
    let mut t = Team::new(TeamId(id), OrgId(w.acme.id.0), name);
    t.privacy = privacy;
    t.parent = parent.map(TeamId);
    w.b.orgs.create_team(t).await.unwrap()
}

#[tokio::test]
async fn list_teams_visibility_and_shape() {
    let w = world().await;
    let ab = &w.b.abilities.0;
    let repo = w.private_repo;
    team(&w, 20, "Secret Ops", TeamPrivacy::Secret, None).await;
    team(&w, 10, "Alpha", TeamPrivacy::Closed, None).await;
    team(&w, 11, "Alpha Kids", TeamPrivacy::Closed, Some(10)).await;
    team(&w, 30, "Bystanders", TeamPrivacy::Closed, None).await;
    ab.set_parent_team(11, 10);
    for (t, role) in [(20, RepoRole::Read), (10, RepoRole::Write), (11, RepoRole::Admin)] {
        ab.grant_team(t, repo, RoleRef::Preset(role));
    }
    // a grant on another repository does not list
    ab.grant_team(30, w.public_repo, RoleRef::Preset(RepoRole::Read));

    let r = get(&w, "/repositories/42/teams", Some("octo")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(logins(&r), ["alpha", "alpha-kids", "secret-ops"]);
    let item = r.json[1].clone();
    assert_eq!(item["access_source"], "direct");
    assert_eq!(item["parent"]["slug"], "alpha");
    assert_eq!(item["privacy"], "closed");
    assert_eq!(item["url"], format!("{API}/organizations/{}/team/11", w.acme.id.0));
    assert_eq!(item["html_url"], format!("{WEB}/orgs/acme/teams/alpha-kids"));
    assert_eq!(r.json[0]["parent"], Value::Null);
    let first = r.raw.split("},{").next().unwrap().to_owned() + "}";
    assert_eq!(
        keys(&first[1..]),
        [
            "name", "id", "node_id", "slug", "description", "privacy", "notification_setting", "url", "html_url",
            "members_url", "repositories_url", "type", "organization_id", "permission", "access_source", "parent",
        ]
    );
    let r = get(&w, "/repositories/42/teams?per_page=1", Some("octo")).await;
    assert_eq!(logins(&r), ["alpha"]);
    assert!(link(&r).contains(&format!("{API}/repositories/42/teams?per_page=1&page=2>; rel=\"next\"")));

    // a member with admin sees the closed teams, and the secret ones they are on
    grant(&w, &w.member, repo, RepoRole::Admin);
    assert_eq!(logins(&get(&w, "/repositories/42/teams", Some("member")).await), ["alpha", "alpha-kids"]);
    ab.add_team_member(20, w.member.id.0);
    assert_eq!(logins(&get(&w, "/repositories/42/teams", Some("member")).await), ["alpha", "alpha-kids", "secret-ops"]);
    // an outside admin sees none
    grant(&w, &w.outsider, repo, RepoRole::Admin);
    let r = get(&w, "/repositories/42/teams", Some("stranger")).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.raw, "[]");
}

#[tokio::test]
async fn list_teams_access() {
    let w = world().await;
    // write is not enough; neither repository answers with a forbidden message
    assert_eq!(get(&w, "/repositories/42/teams", Some("member")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&w, "/repositories/43/teams", Some("stranger")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&w, "/repositories/43/teams", None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(&w, "/repositories/42/teams", None).await.status, StatusCode::NOT_FOUND);
    // tokens: a read-only grant is told so, `repo` scope passes, fine-grained fails closed
    let r = get(&w, "/repositories/42/teams", Some("pat")).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.json["message"], "Resource not accessible by personal access token");
    assert_eq!(get(&w, "/repositories/42/teams", Some("pat_repo")).await.status, StatusCode::OK);
    assert_ne!(get(&w, "/repositories/42/teams", Some("fg_acme_contents")).await.status, StatusCode::OK);
    assert_eq!(get(&w, "/repositories/999/teams", Some("octo")).await.status, StatusCode::NOT_FOUND);
}
