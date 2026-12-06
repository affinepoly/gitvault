//! Create-fork and transfer in the full application: forks get a row and
//! a copy of the parent's git data, transfers move the repository with a
//! redirect from the old name, and both follow legacy's authorization for
//! every credential kind.

mod common;

use axum::http::StatusCode;
use serde_json::json;

use common::*;
use gitvault_app::Full;
use gitvault_auth::token::{PermissionLevel, Target};
use gitvault_authz::{AbilityStore, OrgRole, RepoRole, RoleRef};
use gitvault_orgs::OrgStore;
use gitvault_core::ids::RepoId;
use gitvault_repos::model::Account;

const ACME: u64 = 2;
const HUBOT: u64 = 3;

/// `acme` (owned by octo) and `hubot`.
fn seed(full: &Full) {
    full.core.accounts.insert(Account::org(ACME, "acme"));
    full.core.accounts.insert(Account::user(HUBOT, "hubot"));
    full.core.abilities.set_org_role(OCTO, ACME, OrgRole::Owner);
    let org = gitvault_orgs::Organization::new(gitvault_orgs::OrgId(ACME), "acme", gitvault_orgs::UserId(OCTO));
    now_ready(full.core.orgs.create_org(&org)).unwrap();
}

fn branches(r: &Res) -> Vec<String> {
    let mut names: Vec<String> = r.body.as_array().unwrap().iter().map(|b| b["name"].as_str().unwrap().to_owned()).collect();
    names.sort();
    names
}

#[tokio::test]
async fn fork_copies_the_git_data() {
    let w = world_with(seed);
    let hubot = classic_token(&w, 10, HUBOT, &["repo"]);
    let r = w.send_as("POST", "/repos/octo/hello/forks", Some(&hubot), None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    assert_eq!(r.body["full_name"], "hubot/hello", "{}", r.raw);
    assert_eq!(r.body["fork"], true, "{}", r.raw);
    let fork_id = r.body["id"].as_u64().unwrap();

    let r = w.send_as("GET", "/repos/hubot/hello/branches", Some(&hubot), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(branches(&r), ["feature", "main"]);
    let r = w.send_as("GET", "/repos/hubot/hello/commits/main", Some(&hubot), None).await;
    assert_eq!(r.body["sha"], w.main_sha, "{}", r.raw);

    let r = w.send("GET", "/repos/octo/hello/forks", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body[0]["full_name"], "hubot/hello", "{}", r.raw);

    // Again: the existing fork.
    let r = w.send_as("POST", "/repos/octo/hello/forks", Some(&hubot), None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    assert_eq!(r.body["id"].as_u64(), Some(fork_id), "{}", r.raw);
    // The owner's own repository is its own "fork".
    let r = w.send("POST", "/repos/octo/hello/forks", None).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    assert_eq!(r.body["full_name"], "octo/hello", "{}", r.raw);
}

#[tokio::test]
async fn fork_default_branch_only_with_a_name_into_an_organization() {
    let w = world_with(seed);
    let body = json!({"organization": "acme", "name": "copy", "default_branch_only": true});
    let r = w.send("POST", "/repos/octo/hello/forks", Some(body)).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    assert_eq!(r.body["full_name"], "acme/copy", "{}", r.raw);
    let r = w.send("GET", "/repos/acme/copy/branches", None).await;
    assert_eq!(branches(&r), ["main"]);
}

#[tokio::test]
async fn fork_into_an_organization_needs_can_create_repository() {
    let w = world_with(seed);
    let hubot = classic_token(&w, 10, HUBOT, &["repo"]);
    // Not a member: readable, so 403 (legacy `forbid: org && readable`).
    let r = w.send_as("POST", "/repos/octo/hello/forks", Some(&hubot), Some(json!({"organization": "acme"}))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    assert_eq!(r.body["message"], "Must have admin rights to Repository.", "{}", r.raw);
    // Another user's account is not an organization hubot can create in.
    let r = w.send_as("POST", "/repos/octo/hello/forks", Some(&hubot), Some(json!({"organization": "octo"}))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    // A member may create repositories (the organization default).
    w.full.core.abilities.set_org_role(HUBOT, ACME, OrgRole::Member);
    let r = w.send_as("POST", "/repos/octo/hello/forks", Some(&hubot), Some(json!({"organization": "acme"}))).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    assert_eq!(r.body["full_name"], "acme/hello", "{}", r.raw);
    // An unknown organization.
    let r = w.send("POST", "/repos/octo/hello/forks", Some(json!({"organization": "nobody"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
}

/// `repo_forker` for each credential kind, forking octo/hello into acme:
/// classic tokens `oauth_allows_access?`; fine-grained tokens `contents:
/// read`, `administration: write` and every repository of the target.
#[tokio::test]
async fn fork_authorization_by_credential() {
    let w = world_with(seed);
    use PermissionLevel::{Read, Write};
    let fg = |id, repos: Option<&[u64]>, perms: &[(&str, PermissionLevel)]| {
        fine_grained_token(&w, id, OCTO, Target::User(OCTO), repos, perms)
    };
    let cases: Vec<(&str, Option<String>, u16)> = vec![
        // `forbid: org && repo.readable_by?(current_user)`: public.
        ("anonymous", None, 403),
        ("classic repo", Some(w.token.clone()), 202),
        ("classic public_repo", Some(classic_token(&w, 10, OCTO, &["public_repo"])), 202),
        ("classic read:user", Some(classic_token(&w, 11, OCTO, &["read:user"])), 403),
        ("fg contents:read", Some(fg(20, None, &[("contents", Read)])), 403),
        ("fg administration:write", Some(fg(21, None, &[("administration", Write)])), 403),
        ("fg contents:read administration:write", Some(fg(22, None, &[("contents", Read), ("administration", Write)])), 202),
        (
            "fg contents:read administration:write, selected repositories",
            Some(fg(23, Some(&[1]), &[("contents", Read), ("administration", Write)])),
            403,
        ),
    ];
    let mut failures = Vec::new();
    for (name, token, want) in cases {
        let r = w.send_as("POST", "/repos/octo/hello/forks", token.as_deref(), Some(json!({"organization": "acme"}))).await;
        if r.status.as_u16() != want {
            failures.push(format!("{name}: got {} want {want}: {}", r.status.as_u16(), r.raw));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[tokio::test]
async fn transfer_to_an_organization_and_back() {
    let w = world_with(seed);
    let team = now_ready(w.full.core.orgs.create_team(gitvault_orgs::Team::new(
        gitvault_orgs::TeamId(7),
        gitvault_orgs::OrgId(ACME),
        "core",
    )))
    .unwrap();
    w.full.core.abilities.grant_user(HUBOT, RepoId::new(REPO).unwrap(), RoleRef::Preset(RepoRole::Write));

    let r = w.send("POST", "/repos/octo/hello/transfer", Some(json!({"new_owner": "acme", "team_ids": [team.id.0]}))).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    // Legacy answers with the repository as the request found it.
    assert_eq!(r.body["full_name"], "octo/hello", "{}", r.raw);

    let r = w.send("GET", "/repos/acme/hello", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!((r.body["id"].as_u64(), r.body["owner"]["login"].as_str()), (Some(REPO), Some("acme")), "{}", r.raw);
    // The old name redirects.
    let r = w.send("GET", "/repos/octo/hello/commits/main", None).await;
    assert!(matches!(r.status.as_u16(), 200 | 301), "{}", r.raw);
    let abilities = &w.full.core.abilities;
    let repo = RepoId::new(REPO).unwrap();
    assert_eq!(abilities.team_grant(7, repo).unwrap(), Some(RoleRef::Preset(RepoRole::Read)));
    assert_eq!(abilities.user_grant(HUBOT, repo).unwrap(), Some(RoleRef::Preset(RepoRole::Write)));

    // Back from the organization to the requester, renamed.
    let r = w.send("POST", "/repos/acme/hello/transfer", Some(json!({"new_owner": "octo", "new_name": "renamed"}))).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/renamed/branches", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(branches(&r), ["feature", "main"]);
    // The organization's teams lost their access.
    assert_eq!(abilities.team_grant(7, repo).unwrap(), None);
}

#[tokio::test]
async fn transfer_refusals() {
    let w = world_with(seed);
    // To another user: needs a request the recipient accepts, which does
    // not exist here. Nothing moves.
    let r = w.send("POST", "/repos/octo/hello/transfer", Some(json!({"new_owner": "hubot"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["errors"][0]["message"], "Transfers to hubot need a transfer request, which is not available", "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(r.body["owner"]["login"], "octo", "{}", r.raw);

    let r = w.send("POST", "/repos/octo/hello/transfer", Some(json!({"new_owner": "nobody"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["message"], "Invalid new_owner", "{}", r.raw);
    let r = w.send("POST", "/repos/octo/hello/transfer", Some(json!({"new_owner": "octo"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["errors"][0]["message"], "Repositories cannot be transferred to the original owner", "{}", r.raw);

    // An organization where the requester cannot create repositories.
    w.full.core.accounts.insert(Account::org(4, "other"));
    let r = w.send("POST", "/repos/octo/hello/transfer", Some(json!({"new_owner": "other"}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(
        r.body["errors"][0]["message"],
        "You don\u{2019}t have the permission to create public repositories on other",
        "{}",
        r.raw
    );
}

/// `repo_transferer`: users with admin and classic tokens with
/// `oauth_allows_access?`; never a fine-grained token.
#[tokio::test]
async fn transfer_authorization_by_credential() {
    let w = world_with(seed);
    use PermissionLevel::Write;
    let body = json!({"new_owner": "hubot"});
    let cases: Vec<(&str, Option<String>, u16)> = vec![
        ("anonymous", None, 401),
        // Reaches the transfer, which refuses the user target.
        ("classic repo", Some(w.token.clone()), 422),
        ("classic public_repo", Some(classic_token(&w, 10, OCTO, &["public_repo"])), 422),
        ("classic read:user", Some(classic_token(&w, 11, OCTO, &["read:user"])), 403),
        ("hubot classic repo (no admin)", Some(classic_token(&w, 12, HUBOT, &["repo"])), 403),
        (
            "fg administration:write",
            Some(fine_grained_token(&w, 20, OCTO, Target::User(OCTO), None, &[("administration", Write), ("contents", Write)])),
            403,
        ),
    ];
    let mut failures = Vec::new();
    for (name, token, want) in cases {
        let r = w.send_as("POST", "/repos/octo/hello/transfer", token.as_deref(), Some(body.clone())).await;
        if r.status.as_u16() != want {
            failures.push(format!("{name}: got {} want {want}: {}", r.status.as_u16(), r.raw));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let r = w.send("GET", "/repos/octo/hello", None).await;
    assert_eq!(r.body["owner"]["login"], "octo", "{}", r.raw);
}

fn now_ready<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(f).as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("in-memory stores are always ready"),
    }
}
