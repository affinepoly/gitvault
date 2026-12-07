//! Repository and organization Actions settings, caches, OIDC subject
//! templates, organization secrets and variables, runner groups and
//! runners, through the assembled application.

mod common;

use axum::http::StatusCode;
use serde_json::{json, Value};

use common::*;
use gitvault_actions::runners::{GroupVisibility, RunnerGroup, RunnerOwner};
use gitvault_actions_engine::crypto::Guid;
use gitvault_actions_engine::model::RunnerRecord;
use gitvault_actions_engine::store::EngineStore;
use gitvault_app::state::Full;
use gitvault_actions::storage::CacheEntry;
use gitvault_auth::token::PermissionLevel::{Read, Write};
use gitvault_auth::token::Target;
use gitvault_core::ids::RepoId;
use gitvault_orgs::{MemberRole, OrgId, OrgStore, Organization, UserId};
use gitvault_repos::model::{Account, NetworkId, Repository, Visibility};

const ACME: u64 = 2;
const HUBOT: u64 = 3;
const WIDGETS: u64 = 2;
const GADGETS: u64 = 3;

const PAT: &str = "Resource not accessible by personal access token";
const ADMIN: &str = "Must have admin rights to Repository.";
const SECRETS_FORBID: &str = "You must be an org admin or have the actions secrets fine-grained permission.";
const VARS_FORBID: &str = "You must be an org admin or have the actions variables fine-grained permission.";
const POLICIES_FORBID: &str = "You must be an org admin or have the actions policies fine-grained permission.";
const RUNNERS_FORBID: &str = "You must be an org admin or have the runners and runner groups fine-grained permission.";

fn now_ready<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(f).as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("in-memory stores are always ready"),
    }
}

fn repo(id: u64, owner: &Account, name: &str, visibility: Visibility) -> Repository {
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
        created_at: 1_600_000_000,
        updated_at: 1_600_000_000,
        pushed_at: None,
    }
}

/// `acme` (owned by octo, hubot a member) with the private `acme/widgets`
/// and the public `acme/gadgets`.
fn seed(full: &gitvault_app::Full) {
    use gitvault_authz::OrgRole;
    let acme = Account::org(ACME, "acme");
    full.core.accounts.insert(acme.clone());
    full.core.accounts.insert(Account::user(HUBOT, "hubot"));
    full.core.abilities.set_org_role(OCTO, ACME, OrgRole::Owner);
    full.core.abilities.set_org_role(HUBOT, ACME, OrgRole::Member);
    let mut org = Organization::new(OrgId(ACME), "acme", UserId(OCTO));
    org.add_member(UserId(HUBOT), MemberRole::Member).unwrap();
    now_ready(full.core.orgs.create_org(&org)).unwrap();
    full.core.repos.put(repo(WIDGETS, &acme, "widgets", Visibility::Private));
    full.core.repos.put(repo(GADGETS, &acme, "gadgets", Visibility::Public));
}

fn group(id: u64, name: &str, inherited: bool) -> RunnerGroup {
    RunnerGroup {
        id,
        name: name.into(),
        visibility: GroupVisibility::All,
        allow_public: false,
        inherited,
        inherited_allow_public: inherited,
        selected_repository_ids: Vec::new(),
        selected_workflow_refs: Vec::new(),
        restricted_to_workflows: false,
        hosted: false,
        precreated: false,
        owner: RunnerOwner::Organization(ACME),
    }
}

/// A runner of acme in the engine's store. The engine has no enterprise
/// level, so no runner is ever inherited.
fn runner(id: u64, name: &str, group: u64) -> RunnerRecord {
    RunnerRecord {
        id,
        name: name.into(),
        owner: RunnerOwner::Organization(ACME),
        group_id: group,
        labels: Vec::new(),
        os: "linux".into(),
        arch: None,
        version: "2.338.2".into(),
        ephemeral: false,
        disable_update: false,
        public_key: String::new(),
        client_id: Guid::random().unwrap(),
        created_at: 1_600_000_000,
        last_seen: None,
        busy_job: None,
        retired: false,
        version_row: 0,
    }
}

/// Seeds runner groups and runners into the engine's store.
fn seed_runners(full: &Full, groups: Vec<RunnerGroup>, runners: Vec<RunnerRecord>) {
    let store = full.repo.actions.engine.store();
    for g in groups {
        now_ready(store.save_group(g)).unwrap();
    }
    for r in runners {
        now_ready(store.insert_runner(r)).unwrap();
    }
}

fn outcome(r: &Res) -> Result<u16, (u16, String)> {
    if r.status.is_success() {
        Ok(r.status.as_u16())
    } else {
        Err((r.status.as_u16(), r.body["message"].as_str().unwrap_or("").to_owned()))
    }
}

/// Organization endpoints are `forbid: true`: every denial is a 403,
/// with the endpoint's message unless the caller is an owner whose
/// credential lacks the scope or permission.
#[tokio::test]
async fn organization_actions_access_matrix() {
    #[derive(Clone, Copy, Debug)]
    enum Probe {
        SecretsRead,
        VarsWrite,
        PolicyWrite,
        RunnersRead,
        CacheRead,
    }
    use Probe::*;
    type Want = Result<u16, (u16, &'static str)>;
    let mut fg = Vec::new();
    let w = world_with(|full| {
        seed(full);
        let org = Target::Organization(ACME);
        fg.push(fine_grained_token_in(full, 30, OCTO, org, None, &[("organization_secrets", Read)]));
        fg.push(fine_grained_token_in(full, 31, OCTO, org, None, &[("organization_administration", Write)]));
        fg.push(fine_grained_token_in(full, 32, OCTO, org, None, &[("organization_self_hosted_runners", Read)]));
        fg.push(fine_grained_token_in(full, 33, OCTO, org, None, &[("organization_actions_variables", Write)]));
        fg.push(fine_grained_token_in(full, 34, HUBOT, org, None, &[("organization_secrets", Read)]));
        fg.push(fine_grained_token_in(full, 35, OCTO, org, None, &[("members", Write)]));
    });
    let read_org = classic_token(&w, 20, OCTO, &["read:org"]);
    let repo_only = classic_token(&w, 21, OCTO, &["repo"]);
    let member = classic_token(&w, 22, HUBOT, &["admin:org", "repo"]);
    let cache_forbid = "Must have admin read rights to Organization.";
    #[rustfmt::skip]
    let table: Vec<(&str, Option<String>, [Want; 5])> = vec![
        ("owner admin:org", Some(w.token.clone()), [Ok(200), Ok(201), Ok(204), Ok(200), Ok(200)]),
        // An owner whose token lacks the scope gets the token's message.
        ("owner read:org", Some(read_org), [Err((403, PAT)), Err((403, PAT)), Err((403, PAT)), Err((403, PAT)), Ok(200)]),
        ("owner repo", Some(repo_only), [Err((403, PAT)), Err((403, PAT)), Err((403, PAT)), Err((403, PAT)), Err((403, PAT))]),
        ("member admin:org", Some(member), [Err((403, SECRETS_FORBID)), Err((403, VARS_FORBID)), Err((403, POLICIES_FORBID)), Err((403, RUNNERS_FORBID)), Err((403, cache_forbid))]),
        ("anonymous", None, [Err((403, SECRETS_FORBID)), Err((403, VARS_FORBID)), Err((403, POLICIES_FORBID)), Err((403, RUNNERS_FORBID)), Err((403, cache_forbid))]),
        ("fg secrets:read", Some(fg[0].clone()), [Ok(200), Err((403, PAT)), Err((403, PAT)), Err((403, PAT)), Err((403, PAT))]),
        ("fg administration:write", Some(fg[1].clone()), [Err((403, PAT)), Err((403, PAT)), Ok(204), Err((403, PAT)), Ok(200)]),
        ("fg self_hosted_runners:read", Some(fg[2].clone()), [Err((403, PAT)), Err((403, PAT)), Err((403, PAT)), Ok(200), Err((403, PAT))]),
        ("fg variables:write", Some(fg[3].clone()), [Err((403, PAT)), Ok(201), Err((403, PAT)), Err((403, PAT)), Err((403, PAT))]),
        ("fg member secrets:read", Some(fg[4].clone()), [Err((403, SECRETS_FORBID)), Err((403, VARS_FORBID)), Err((403, POLICIES_FORBID)), Err((403, RUNNERS_FORBID)), Err((403, cache_forbid))]),
        ("fg members:write", Some(fg[5].clone()), [Err((403, PAT)), Err((403, PAT)), Err((403, PAT)), Err((403, PAT)), Err((403, PAT))]),
    ];
    let probes = [SecretsRead, VarsWrite, PolicyWrite, RunnersRead, CacheRead];
    let mut failures = Vec::new();
    for (i, (who, token, wants)) in table.iter().enumerate() {
        for (probe, want) in probes.iter().zip(wants.iter()) {
            let (method, uri, body) = match probe {
                SecretsRead => ("GET", "/orgs/acme/actions/secrets".to_owned(), None),
                VarsWrite => ("POST", "/orgs/acme/actions/variables".to_owned(), Some(json!({"name": format!("V{i}"), "value": "x", "visibility": "all"}))),
                PolicyWrite => ("PUT", "/orgs/acme/actions/permissions".to_owned(), Some(json!({"enabled_repositories": "all"}))),
                RunnersRead => ("GET", "/orgs/acme/actions/runner-groups".to_owned(), None),
                CacheRead => ("GET", "/orgs/acme/actions/cache/usage".to_owned(), None),
            };
            let r = w.send_as(method, &uri, token.as_deref(), body).await;
            let want = want.map_err(|(s, m)| (s, m.to_owned()));
            if outcome(&r) != want {
                failures.push(format!("{who} {probe:?}: got {:?} {}, want {want:?}", outcome(&r), r.raw));
            }
        }
    }
    // An unknown organization is a 404 for everyone.
    let r = w.send("GET", "/organizations/999/actions/secrets", None).await;
    if r.status != StatusCode::NOT_FOUND {
        failures.push(format!("unknown org: {} {}", r.status, r.raw));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Repository settings need administration: users need admin, tokens
/// the `administration` permission; `forbid: repo.public?` hides a
/// private repository behind a 404.
#[tokio::test]
async fn repository_settings_need_administration() {
    let mut fg = Vec::new();
    let w = world_with(|full| {
        seed(full);
        let org = Target::Organization(ACME);
        fg.push(fine_grained_token_in(full, 30, OCTO, org, None, &[("administration", Read)]));
        fg.push(fine_grained_token_in(full, 31, OCTO, org, None, &[("administration", Write)]));
        fg.push(fine_grained_token_in(full, 32, OCTO, org, None, &[("actions", Write)]));
    });
    let member = classic_token(&w, 20, HUBOT, &["repo"]);
    const R: &str = "You must have repository read permissions or have the repository Actions policies fine-grained permission.";
    const W: &str = "You must have repository write permissions or have the repository Actions policies fine-grained permission.";
    type Want = Result<u16, (u16, &'static str)>;
    let nf: Want = Err((404, "Not Found"));
    // (who, token, [GET public, PUT public, GET private, PUT private])
    #[rustfmt::skip]
    let table: Vec<(&str, Option<String>, [Want; 4])> = vec![
        ("owner repo", Some(w.token.clone()), [Ok(200), Ok(204), Ok(200), Ok(204)]),
        ("member repo", Some(member), [Err((403, R)), Err((403, W)), nf, nf]),
        ("anonymous", None, [Err((403, R)), Err((403, W)), nf, nf]),
        ("fg administration:read", Some(fg[0].clone()), [Ok(200), Err((403, PAT)), Ok(200), Err((403, PAT))]),
        ("fg administration:write", Some(fg[1].clone()), [Ok(200), Ok(204), Ok(200), Ok(204)]),
        ("fg actions:write", Some(fg[2].clone()), [Err((403, PAT)), Err((403, PAT)), Err((403, PAT)), Err((403, PAT))]),
    ];
    let mut failures = Vec::new();
    for (who, token, wants) in &table {
        for (k, want) in wants.iter().enumerate() {
            let name = if k < 2 { "gadgets" } else { "widgets" };
            let uri = format!("/repos/acme/{name}/actions/permissions/workflow");
            let (method, body) = if k % 2 == 0 { ("GET", None) } else { ("PUT", Some(json!({"default_workflow_permissions": "read"}))) };
            let r = w.send_as(method, &uri, token.as_deref(), body).await;
            let want = want.map_err(|(s, m)| (s, m.to_owned()));
            if outcome(&r) != want {
                failures.push(format!("{who} {method} {name}: got {:?} {}, want {want:?}", outcome(&r), r.raw));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));

    let r = w.send("GET", "/repos/acme/widgets/actions/permissions/workflow", None).await;
    // Approving pull requests is allowed until someone turns it off.
    assert_eq!(r.body, json!({"default_workflow_permissions": "read", "can_approve_pull_request_reviews": true}), "{}", r.raw);
}

/// An organization's `read` default is final for its repositories.
#[tokio::test]
async fn organization_workflow_defaults_cascade() {
    let w = world_with(seed);
    let r = w.send("PUT", "/orgs/acme/actions/permissions/workflow", Some(json!({"default_workflow_permissions": "read"}))).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/orgs/acme/actions/permissions/workflow", None).await;
    assert_eq!(r.body["default_workflow_permissions"], "read", "{}", r.raw);
    let r = w
        .send("PUT", "/repos/acme/widgets/actions/permissions/workflow", Some(json!({"default_workflow_permissions": "write"})))
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);
    assert_eq!(r.body["message"], "Conflict", "{}", r.raw);
    assert!(r.body["errors"].is_string(), "{}", r.raw);
}

/// Selected repositories: the 409s when the policy is not `selected`,
/// the 422 for other owners' repositories, the list.
#[tokio::test]
async fn organization_selected_repositories() {
    let w = world_with(seed);
    let r = w.send("GET", "/orgs/acme/actions/permissions", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body, json!({"enabled_repositories": "all", "allowed_actions": "all", "sha_pinning_required": false}), "{}", r.raw);

    let r = w.send("GET", "/orgs/acme/actions/permissions/repositories", None).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);
    assert_eq!(r.body["errors"], "GitVault Actions is enabled for all repositories", "{}", r.raw);

    let r = w.send("PUT", "/orgs/acme/actions/permissions", Some(json!({"enabled_repositories": "selected", "allowed_actions": "selected"}))).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/orgs/acme/actions/permissions", None).await;
    assert_eq!(
        r.body,
        json!({
            "enabled_repositories": "selected",
            "selected_repositories_url": format!("{API}/organizations/2/actions/permissions/repositories"),
            "allowed_actions": "selected",
            "selected_actions_url": format!("{API}/organizations/2/actions/permissions/selected-actions"),
            "sha_pinning_required": false,
        }),
        "{}",
        r.raw
    );

    // octo/hello belongs to another owner.
    let r = w.send("PUT", "/orgs/acme/actions/permissions/repositories", Some(json!({"selected_repository_ids": [REPO]}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["errors"], "Some repositories in the given list do not belong to this organization.", "{}", r.raw);
    let r = w.send("PUT", &format!("/orgs/acme/actions/permissions/repositories/{REPO}"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    let r = w.send("PUT", "/orgs/acme/actions/permissions/repositories/999", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);

    let r = w.send("PUT", &format!("/orgs/acme/actions/permissions/repositories/{WIDGETS}"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/orgs/acme/actions/permissions/repositories", None).await;
    assert_eq!(r.body["total_count"], 1, "{}", r.raw);
    assert_eq!(r.body["repositories"][0]["full_name"], "acme/widgets", "{}", r.raw);

    // The repository sees it: enabled, and the organization's choice of actions.
    let r = w.send("GET", "/repos/acme/widgets/actions/permissions", None).await;
    assert_eq!(r.body["enabled"], true, "{}", r.raw);
    let r = w.send("GET", "/repos/acme/gadgets/actions/permissions", None).await;
    assert_eq!(r.body["enabled"], false, "{}", r.raw);

    let r = w.send("GET", "/orgs/acme/actions/permissions/selected-actions", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w
        .send(
            "PUT",
            "/orgs/acme/actions/permissions/selected-actions",
            Some(json!({"gitvault_owned_allowed": false, "verified_allowed": false, "patterns_allowed": []})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);
    let r = w
        .send("PUT", "/orgs/acme/actions/permissions/selected-actions", Some(json!({"patterns_allowed": ["acme/*"]})))
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/orgs/acme/actions/permissions/selected-actions", None).await;
    assert_eq!(r.body["patterns_allowed"], json!(["acme/*"]), "{}", r.raw);
}

/// Changing a subject template needs administration (Actions write is
/// not enough) and is audited.
#[tokio::test]
async fn oidc_subject_templates_need_administration_and_are_audited() {
    let mut fg = Vec::new();
    let w = world_with(|full| {
        seed(full);
        let org = Target::Organization(ACME);
        fg.push(fine_grained_token_in(full, 30, OCTO, org, None, &[("actions", Write)]));
        fg.push(fine_grained_token_in(full, 31, OCTO, org, None, &[("administration", Write)]));
        fg.push(fine_grained_token_in(full, 32, OCTO, org, None, &[("organization_administration", Read)]));
        fg.push(fine_grained_token_in(full, 33, OCTO, org, None, &[("organization_administration", Write)]));
    });
    let body = json!({"use_default": false, "include_claim_keys": ["repo", "context"]});
    let uri = "/repos/acme/widgets/actions/oidc/customization/sub";

    let r = w.send("GET", uri, None).await;
    assert_eq!(r.body, json!({"use_default": true}), "{}", r.raw);
    let r = w.send_as("PUT", uri, Some(&fg[0]), Some(body.clone())).await;
    assert_eq!(outcome(&r), Err((403, PAT.to_owned())), "{}", r.raw);
    let member = classic_token(&w, 20, HUBOT, &["repo"]);
    let r = w.send_as("PUT", "/repos/acme/gadgets/actions/oidc/customization/sub", Some(&member), Some(body.clone())).await;
    assert_eq!(outcome(&r), Err((403, ADMIN.to_owned())), "{}", r.raw);
    let audited = |action: &str| w.full.people.audit_log.all().iter().filter(|e| e.action == action).count();
    assert_eq!(audited("repo.update_actions_oidc_subject"), 0);

    let r = w.send_as("PUT", uri, Some(&fg[1]), Some(body.clone())).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(audited("repo.update_actions_oidc_subject"), 1);
    let r = w.send("GET", uri, None).await;
    assert_eq!(r.body, json!({"use_default": false, "include_claim_keys": ["repo", "context"]}), "{}", r.raw);

    let r = w.send("PUT", uri, Some(json!({"use_default": false, "include_claim_keys": ["nope"]}))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.raw);

    // Organization.
    let org_uri = "/orgs/acme/actions/oidc/customization/sub";
    let r = w.send("GET", org_uri, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    assert_eq!(r.body["message"], "No Actions OIDC custom sub claim template found for the organization acme", "{}", r.raw);
    let r = w.send_as("PUT", org_uri, Some(&fg[2]), Some(json!({"include_claim_keys": ["repo"]}))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    let r = w.send_as("PUT", org_uri, Some(&fg[3]), Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    assert_eq!(r.body["message"], "Required parameter missing: include_claim_keys", "{}", r.raw);
    assert_eq!(audited("org.update_actions_oidc_subject"), 0);
    let r = w.send_as("PUT", org_uri, Some(&fg[3]), Some(json!({"include_claim_keys": ["repo"]}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    assert_eq!(audited("org.update_actions_oidc_subject"), 1);
    let r = w.send_as("GET", org_uri, Some(&fg[2]), None).await;
    assert_eq!(r.body, json!({"include_claim_keys": ["repo"]}), "{}", r.raw);
}

/// Groups inherited from the enterprise are listed and readable, but the
/// organization cannot change them or their membership. (The engine has
/// no enterprise level: no runner is inherited.)
#[tokio::test]
async fn inherited_runner_groups_and_runners_are_read_only() {
    let w = world_with(|full| {
        seed(full);
        seed_runners(
            full,
            vec![group(1, "Default", false), group(5, "Enterprise", true), group(6, "Mine", false)],
            vec![runner(7, "ent-runner", 5), runner(8, "my-runner", 6)],
        );
    });
    let r = w.send("GET", "/orgs/acme/actions/runner-groups", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["total_count"], 3, "{}", r.raw);
    let ent = r.body["runner_groups"].as_array().unwrap().iter().find(|g| g["id"] == 5).unwrap().clone();
    assert_eq!(ent["inherited"], true);
    assert_eq!(ent["inherited_allows_public_repositories"], true);
    let mine = r.body["runner_groups"].as_array().unwrap().iter().find(|g| g["id"] == 6).unwrap().clone();
    assert_eq!(mine["inherited"], false);
    assert!(mine.get("inherited_allows_public_repositories").is_none());
    assert_eq!(mine["runners_url"], format!("{API}/orgs/acme/actions/runner-groups/6/runners"));

    let r = w.send("GET", "/orgs/acme/actions/runners/7", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);

    let refused: Vec<(&str, &str, Option<Value>)> = vec![
        ("PATCH", "/orgs/acme/actions/runner-groups/5", Some(json!({"name": "x"}))),
        ("DELETE", "/orgs/acme/actions/runner-groups/5", None),
        ("PUT", "/orgs/acme/actions/runner-groups/5/repositories", Some(json!({"selected_repository_ids": [WIDGETS]}))),
        ("PUT", "/orgs/acme/actions/runner-groups/5/repositories/2", None),
        ("PUT", "/orgs/acme/actions/runner-groups/5/runners", Some(json!({"runners": []}))),
        ("PUT", "/orgs/acme/actions/runner-groups/5/runners/8", None),
        ("DELETE", "/orgs/acme/actions/runner-groups/5/runners/7", None),
    ];
    for (method, uri, body) in refused {
        let r = w.send(method, uri, body).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{method} {uri}: {}", r.raw);
    }
    // Nothing moved.
    let r = w.send("GET", "/orgs/acme/actions/runner-groups/5/runners", None).await;
    assert_eq!(r.body["total_count"], 1, "{}", r.raw);
    assert_eq!(r.body["runners"][0]["id"], 7, "{}", r.raw);

    // The organization's own group and runner.
    let r = w.send("PATCH", "/orgs/acme/actions/runner-groups/6", Some(json!({"name": "Renamed"}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["name"], "Renamed", "{}", r.raw);
    let r = w.send("DELETE", "/orgs/acme/actions/runner-groups/6", None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);
    let r = w.send("POST", "/orgs/acme/actions/runners/8/labels", Some(json!({"labels": ["gpu"]}))).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("DELETE", "/orgs/acme/actions/runners/8", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("DELETE", "/orgs/acme/actions/runner-groups/6", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("DELETE", "/orgs/acme/actions/runner-groups/6", None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
    assert_eq!(r.body["message"], "Runner group does not exist.", "{}", r.raw);
}

/// Runner group CRUD: 201 on create, the name clash, selected
/// repositories and the `visible_to_repository` filter.
#[tokio::test]
async fn runner_group_crud() {
    let w = world_with(|full| {
        seed(full);
        seed_runners(full, vec![group(1, "Default", false)], Vec::new());
    });
    let r = w
        .send(
            "POST",
            "/orgs/acme/actions/runner-groups",
            Some(json!({"name": "Private", "visibility": "selected", "selected_repository_ids": [WIDGETS, REPO]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let id = r.body["id"].as_u64().unwrap();
    assert_eq!(r.body["visibility"], "selected", "{}", r.raw);
    assert_eq!(r.body["selected_repositories_url"], format!("{API}/orgs/acme/actions/runner-groups/{id}/repositories"));
    let r = w.send("POST", "/orgs/acme/actions/runner-groups", Some(json!({"name": "Private"}))).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);

    // Only the organization's repository was kept.
    let r = w.send("GET", &format!("/orgs/acme/actions/runner-groups/{id}/repositories"), None).await;
    assert_eq!(r.body["total_count"], 1, "{}", r.raw);
    assert_eq!(r.body["repositories"][0]["full_name"], "acme/widgets", "{}", r.raw);
    let r = w.send("PUT", &format!("/orgs/acme/actions/runner-groups/{id}/repositories/{REPO}"), None).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.raw);

    // Neither group allows public repositories.
    let r = w.send("GET", "/orgs/acme/actions/runner-groups?visible_to_repository=gadgets", None).await;
    assert_eq!(r.body["total_count"], 0, "{}", r.raw);
    let r = w.send("GET", "/orgs/acme/actions/runner-groups?visible_to_repository=widgets", None).await;
    assert_eq!(r.body["total_count"], 2, "{}", r.raw);

    let r = w
        .send("POST", "/orgs/acme/actions/runner-groups", Some(json!({"name": "W", "selected_workflows": ["acme/widgets/ci.yml"]})))
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.raw);
}

/// Organization secrets and variables with selected repositories, and
/// what a repository sees.
#[tokio::test]
async fn organization_secrets_and_variables() {
    let w = world_with(seed);
    let key = w.send("GET", "/orgs/acme/actions/secrets/public-key", None).await;
    assert_eq!(key.status, StatusCode::OK, "{}", key.raw);
    let key_id = key.body["key_id"].as_str().unwrap().to_owned();
    let r = w
        .send(
            "PUT",
            "/orgs/acme/actions/secrets/DEPLOY",
            Some(json!({"encrypted_value": "c2VhbGVk", "key_id": key_id, "visibility": "selected", "selected_repository_ids": [WIDGETS]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let r = w.send("GET", "/orgs/acme/actions/secrets/DEPLOY", None).await;
    assert_eq!(r.body["visibility"], "selected", "{}", r.raw);
    assert_eq!(r.body["selected_repositories_url"], format!("{API}/orgs/acme/actions/secrets/DEPLOY/repositories"), "{}", r.raw);
    assert!(r.body.get("encrypted_value").is_none());
    let r = w.send("GET", "/orgs/acme/actions/secrets/DEPLOY/repositories", None).await;
    assert_eq!(r.body["total_count"], 1, "{}", r.raw);

    let r = w.send("GET", "/repos/acme/widgets/actions/organization-secrets", None).await;
    assert_eq!(r.body["total_count"], 1, "{}", r.raw);
    let r = w.send("GET", "/repos/acme/gadgets/actions/organization-secrets", None).await;
    assert_eq!(r.body["total_count"], 0, "{}", r.raw);

    let r = w.send("PUT", &format!("/orgs/acme/actions/secrets/DEPLOY/repositories/{GADGETS}"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/repos/acme/gadgets/actions/organization-secrets", None).await;
    assert_eq!(r.body["total_count"], 1, "{}", r.raw);

    // Variables: 10 per page by default.
    for i in 0..12 {
        let r = w.send("POST", "/orgs/acme/actions/variables", Some(json!({"name": format!("V{i:02}"), "value": "x", "visibility": "all"}))).await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    }
    let r = w.send("POST", "/orgs/acme/actions/variables", Some(json!({"name": "V00", "value": "x", "visibility": "all"}))).await;
    assert_eq!(r.status, StatusCode::CONFLICT, "{}", r.raw);
    let r = w.send("GET", "/orgs/acme/actions/variables", None).await;
    assert_eq!(r.body["total_count"], 12, "{}", r.raw);
    assert_eq!(r.body["variables"].as_array().unwrap().len(), 10, "{}", r.raw);
    assert!(r.headers.get("link").is_some());
    let r = w.send("GET", "/repos/acme/widgets/actions/organization-variables", None).await;
    assert_eq!(r.body["total_count"], 12, "{}", r.raw);
    let r = w.send("PATCH", "/orgs/acme/actions/variables/V00", Some(json!({"value": "y"}))).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("DELETE", "/orgs/acme/actions/variables/V00", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
}

/// Caches: list, usage, delete by key and by id.
#[tokio::test]
async fn repository_caches() {
    let w = world_with(|full| {
        for (id, key, size) in [(1, "npm-a", 100), (2, "npm-b", 50), (3, "cargo", 25)] {
            full.repo.actions.caches.add(
                REPO,
                CacheEntry {
                    id,
                    scope: "refs/heads/main".into(),
                    key: key.into(),
                    version: "v1".into(),
                    size,
                    created_at: None,
                    last_accessed_at: None,
                },
            );
        }
    });
    let r = w.send("GET", "/repos/octo/hello/actions/cache/usage", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    assert_eq!(r.body["active_caches_count"], 3, "{}", r.raw);
    assert_eq!(r.body["active_caches_size_in_bytes"], 175, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/actions/caches", None).await;
    assert_eq!(r.body["total_count"], 3, "{}", r.raw);
    let r = w.send("DELETE", "/repos/octo/hello/actions/caches?key=npm-a", None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
    let r = w.send("DELETE", "/repos/octo/hello/actions/caches/3", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.raw);
    let r = w.send("GET", "/repos/octo/hello/actions/caches", None).await;
    assert_eq!(r.body["total_count"], 1, "{}", r.raw);
    // Anonymous on a public repository: Actions read is not cache admin.
    let r = w.send_as("DELETE", "/repos/octo/hello/actions/caches/2", None, None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
}

/// Required workflows moved to rulesets: the access check, then a 422.
#[tokio::test]
async fn required_workflows_are_deprecated() {
    let w = world_with(seed);
    for (method, uri) in [
        ("GET", "/orgs/acme/actions/required_workflows"),
        ("POST", "/orgs/acme/actions/required_workflows"),
        ("DELETE", "/orgs/acme/actions/required_workflows/1"),
        ("GET", "/repos/octo/hello/actions/required_workflows"),
        ("GET", "/repos/octo/hello/actions/required_workflows/1/timing"),
    ] {
        let r = w.send(method, uri, None).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{method} {uri}: {}", r.raw);
        assert!(r.body["message"].as_str().unwrap().starts_with("As of January 2024, this feature is fully deprecated"), "{}", r.raw);
    }
    let r = w.send_as("GET", "/orgs/acme/actions/required_workflows", None, None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.raw);
    let r = w.send_as("GET", "/repos/acme/widgets/actions/required_workflows", None, None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.raw);
}
