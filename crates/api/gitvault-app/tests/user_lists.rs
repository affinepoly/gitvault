//! The signed-in user's lists: `GET /user/repos` and `GET /user/orgs`.

mod common;

use axum::http::StatusCode;
use serde_json::{json, Value};

use common::*;
use gitvault_app::Full;
use gitvault_authz::{OrgRole, RepoRole, RoleRef};
use gitvault_core::ids::RepoId;
use gitvault_repos::model::{Account, NetworkId, Repository, Visibility};

const ACME: u64 = 2;
const HUBOT: u64 = 3;

fn repo(id: u64, owner: &Account, name: &str, visibility: Visibility, created_at: i64) -> Repository {
    Repository {
        id: RepoId::new(id).unwrap(),
        owner_id: owner.id,
        owner_login: owner.login.clone(),
        owner_kind: owner.kind,
        name: name.into(),
        description: None,
        homepage: None,
        visibility,
        archived: false,
        locked: false,
        default_branch: "main".into(),
        parent_id: None,
        network_id: NetworkId(id),
        active: true,
        is_template: false,
        has_issues: true,
        has_projects: true,
        has_wiki: true,
        created_at,
        updated_at: created_at,
        pushed_at: None,
    }
}

/// octo owns octo/hello (public, the common seed) and octo/secret
/// (private), is a member of acme (acme/tools public, acme/vault private,
/// both reachable through the base permission; acme/closed private and out
/// of reach), and collaborates on hubot/side (private). hubot/open is public
/// with no grant: never listed.
fn seed(full: &Full) {
    use gitvault_orgs::{OrgId, OrgStore, Organization, UserId};
    let octo = Account::user(OCTO, "octo");
    let acme = Account::org(ACME, "acme");
    let hubot = Account::user(HUBOT, "hubot");
    full.core.accounts.insert(acme.clone());
    full.core.accounts.insert(hubot.clone());
    let mut org = Organization::new(OrgId(ACME), "acme", UserId(HUBOT));
    org.add_member(UserId(OCTO), gitvault_orgs::MemberRole::Member).unwrap();
    now_or_never(full.core.orgs.create_org(&org)).unwrap();
    full.core.abilities.set_org_role(HUBOT, ACME, OrgRole::Owner);
    full.core.abilities.set_org_role(OCTO, ACME, OrgRole::Member);
    for r in [
        repo(10, &octo, "secret", Visibility::Private, 1_600_000_100),
        repo(20, &acme, "tools", Visibility::Public, 1_600_000_200),
        repo(21, &acme, "vault", Visibility::Private, 1_600_000_300),
        repo(30, &hubot, "side", Visibility::Private, 1_600_000_400),
        repo(31, &hubot, "open", Visibility::Public, 1_600_000_500),
    ] {
        full.core.repos.put(r);
    }
    full.core.abilities.set_org_base_permission(ACME, Some(RepoRole::Read));
    full.core.abilities.grant_user(OCTO, RepoId::new(30).unwrap(), RoleRef::Preset(RepoRole::Write));
}

fn names(body: &Value) -> Vec<String> {
    body.as_array().unwrap().iter().map(|r| r["full_name"].as_str().unwrap().to_owned()).collect()
}

/// Polls an in-memory (always ready) future.
fn now_or_never<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(f).as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("in-memory stores are always ready"),
    }
}

#[tokio::test]
async fn user_repos_lists_owned_collaborator_and_org_repositories() {
    let w = world_with(seed);
    // Default: every affiliation, full_name ascending.
    let r = w.send("GET", "/user/repos", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(names(&r.body), ["acme/tools", "acme/vault", "hubot/side", "octo/hello", "octo/secret"]);
    assert_eq!(r.body[0]["permissions"]["pull"], json!(true), "{}", r.raw);

    let get = |q: &'static str| {
        let w = &w;
        async move {
            let r = w.send("GET", &format!("/user/repos?{q}"), None).await;
            assert_eq!(r.status, StatusCode::OK, "{q}: {}", r.raw);
            names(&r.body)
        }
    };
    // type=owner: own repositories by name.
    assert_eq!(get("type=owner").await, ["octo/hello", "octo/secret"]);
    assert_eq!(get("type=member").await, ["hubot/side"]);
    assert_eq!(get("type=public").await, ["acme/tools", "octo/hello"]);
    // type=private sorts by name.
    assert_eq!(get("type=private").await, ["octo/secret", "hubot/side", "acme/vault"]);
    assert_eq!(get("affiliation=organization_member").await, ["acme/tools", "acme/vault"]);
    assert_eq!(get("affiliation=owner,collaborator&visibility=private").await, ["hubot/side", "octo/secret"]);
    // Unknown visibility is `all`; unknown affiliations are dropped.
    assert_eq!(get("affiliation=owner,bogus&visibility=internal").await, ["octo/hello", "octo/secret"]);
    // sort=created defaults to descending.
    assert_eq!(
        get("sort=created").await,
        ["hubot/side", "acme/vault", "acme/tools", "octo/secret", "octo/hello"]
    );
    assert_eq!(get("sort=id&direction=desc&per_page=2").await, ["hubot/side", "acme/vault"]);

    let r = w.send("GET", "/user/repos?type=all&visibility=public", None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["message"], "If you specify visibility or affiliation, you cannot specify type.");
    let r = w.send_as("GET", "/user/repos", None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
}

#[tokio::test]
async fn user_repos_follows_the_classic_scopes() {
    let w = world_with(seed);
    // `public_repo`: organization repositories are listed, private ones
    // are not (`list_private_repos` needs `repo`).
    let t = classic_token(&w, 2, OCTO, &["public_repo"]);
    let r = w.send_as("GET", "/user/repos", Some(&t), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(names(&r.body), ["acme/tools", "octo/hello"]);
    // No scope: user-owned public repositories only.
    let t = classic_token(&w, 3, OCTO, &["gist"]);
    let r = w.send_as("GET", "/user/repos", Some(&t), None).await;
    assert_eq!(names(&r.body), ["octo/hello"]);
    // `read:org` alone: organization repositories, still public only.
    let t = classic_token(&w, 4, OCTO, &["read:org"]);
    let r = w.send_as("GET", "/user/repos", Some(&t), None).await;
    assert_eq!(names(&r.body), ["acme/tools", "octo/hello"]);
}

#[tokio::test]
async fn user_orgs_lists_memberships_by_scope() {
    let w = world_with(seed);
    let r = w.send("GET", "/user/orgs", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body.as_array().unwrap().len(), 1, "{}", r.raw);
    assert_eq!(r.body[0]["login"], "acme");
    assert_eq!(r.body[0]["url"], format!("{API}/orgs/acme"));
    assert!(r.body[0].get("type").is_none(), "simple hash: {}", r.raw);
    // `repo` is one of the accepted scopes.
    let t = classic_token(&w, 2, OCTO, &["repo"]);
    let r = w.send_as("GET", "/user/orgs", Some(&t), None).await;
    assert_eq!(r.body[0]["login"], "acme", "{}", r.raw);
    let t = classic_token(&w, 3, OCTO, &["public_repo"]);
    let r = w.send_as("GET", "/user/orgs", Some(&t), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    assert_eq!(r.body["message"], "You need at least read:org scope or user scope to list your organizations.");
    // hubot owns acme.
    let t = classic_token(&w, 4, HUBOT, &["read:org"]);
    let r = w.send_as("GET", "/user/orgs", Some(&t), None).await;
    assert_eq!(r.body[0]["login"], "acme", "{}", r.raw);
    let r = w.send_as("GET", "/user/orgs", None, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{}", r.raw);
}
