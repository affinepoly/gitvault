#![allow(dead_code)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use gitvault_api::rewrite::{self, KeyAccount, NaturalKeys};
use gitvault_api::ApiConfig;
use gitvault_api_accounts::memory::MemAccounts;
use gitvault_api_accounts::{routes, Plan, Profile};
use gitvault_authz::{OrgRole, Owner, RepoFacts, Visibility};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Grant, Principal, RepoFacts as CoreFacts};
use gitvault_core::RepoId;
use gitvault_auth::token::{FineGrantedAccess, Grant as GrantFor, PermissionLevel, RepositorySelection, Target};
use gitvault_auth::TokenGrant;
use gitvault_orgs::{OrgId, OrgStore, Organization};
use gitvault_users::{AccountType, NewUser, User, UserStore};

pub const API: &str = "https://api.gitvault.test";
pub const WEB: &str = "https://gitvault.test";
pub const DOCS: &str = "https://docs.gitvault.test";
pub const NOW: i64 = 1_700_000_000;

/// A token that may read repositories and nothing else.
#[derive(Debug)]
pub struct ReadOnlyPat;

impl CredentialGrant for ReadOnlyPat {
    fn kind(&self) -> CredentialKind {
        CredentialKind::PersonalAccessToken
    }
    fn permits(&self, action: Action, _: &CoreFacts) -> bool {
        action == Action::ReadRefs
    }
}

pub struct World {
    pub b: Arc<MemAccounts>,
    pub octo: User,
    pub member: User,
    pub outsider: User,
    pub spammer: User,
    pub acme: User,
    pub private_repo: RepoId,
    pub public_repo: RepoId,
}

async fn user(b: &MemAccounts, login: &str, t: AccountType) -> User {
    b.users
        .store
        .create_user(&NewUser { login: login.into(), account_type: t, enterprise_managed: false })
        .await
        .unwrap()
}

pub async fn world() -> World {
    world_with(|_| {}).await
}

pub async fn world_with(tweak: impl FnOnce(&mut gitvault_api_accounts::AccountsConfig)) -> World {
    let mut cfg = MemAccounts::config(API, WEB, DOCS);
    tweak(&mut cfg);
    let b = MemAccounts::new(cfg, NOW);
    let octo = user(&b, "octocat", AccountType::User).await;
    let member = user(&b, "hubot", AccountType::User).await;
    let outsider = user(&b, "stranger", AccountType::User).await;
    let mut spammer = user(&b, "spammy", AccountType::User).await;
    spammer.spammy = true;
    b.users.store.update_user(&spammer).await.unwrap();
    let acme = user(&b, "acme", AccountType::Organization).await;

    let mut org = Organization::new(OrgId(acme.id.0), "acme", gitvault_orgs::UserId(octo.id.0));
    org.add_member(gitvault_orgs::UserId(member.id.0), gitvault_orgs::MemberRole::Member).unwrap();
    b.orgs.create_org(&org).await.unwrap();

    b.details.put_profile(
        octo.id.0,
        Profile {
            name: Some("The Octocat".into()),
            email: Some("octo@example.com".into()),
            created_at: NOW - 100,
            updated_at: NOW,
            total_private_repos: 3,
            two_factor_authentication: true,
            plan: Some(Plan { name: "pro".into(), space: 976_562_499, private_repos: 9999, ..Default::default() }),
            ..Default::default()
        },
    );
    b.details.put_profile(
        acme.id.0,
        Profile {
            name: Some("Acme Corp".into()),
            description: Some("Rockets".into()),
            billing_email: Some("billing@acme.test".into()),
            total_private_repos: 2,
            created_at: NOW - 50,
            updated_at: NOW,
            plan: Some(Plan { name: "team".into(), space: 1, private_repos: 10, filled_seats: Some(2), seats: Some(5) }),
            ..Default::default()
        },
    );

    let ab = &b.abilities.0;
    ab.set_org_role(octo.id.0, acme.id.0, OrgRole::Owner);
    ab.set_org_role(member.id.0, acme.id.0, OrgRole::Member);
    let private_repo = RepoId::new(42).unwrap();
    let public_repo = RepoId::new(43).unwrap();
    for (id, vis) in [(private_repo, Visibility::Private), (public_repo, Visibility::Public)] {
        ab.put_repo(id, RepoFacts { owner: Owner::Org(acme.id.0), visibility: vis, archived: false, locked: false });
    }
    ab.grant_user(member.id.0, private_repo, gitvault_authz::RoleRef::Preset(gitvault_authz::RepoRole::Write));

    b.authn.insert("octo", octo.id.0);
    b.authn.insert("member", member.id.0);
    b.authn.insert("stranger", outsider.id.0);
    b.authn.insert("spammy", spammer.id.0);
    b.authn.insert_principal("pat", Principal::with_grant(octo.id.0, Arc::new(ReadOnlyPat)));
    b.authn.insert_principal(
        "inst",
        Principal::Installation { installation_id: 7, bot_id: 900, grant: Grant::new(ReadOnlyPat) },
    );

    // Classic tokens with account scopes, and fine-grained tokens with
    // account permissions, all for octocat.
    for (name, scopes) in [
        ("pat_user", &["user"][..]),
        ("pat_read_user", &["read:user"][..]),
        ("pat_email", &["user:email"][..]),
        ("pat_read_org", &["read:org"][..]),
        ("pat_admin_org", &["admin:org"][..]),
        ("pat_repo", &["repo"][..]),
    ] {
        b.authn.insert_principal(name, classic(octo.id.0, scopes));
    }
    b.authn.insert_principal("fg_emails", fine_grained(octo.id.0, Target::User(octo.id.0), &[("emails", PermissionLevel::Write)]));
    b.authn.insert_principal(
        "fg_members",
        fine_grained(octo.id.0, Target::Organization(acme.id.0), &[("members", PermissionLevel::Write)]),
    );
    b.authn.insert_principal(
        "fg_acme_contents",
        fine_grained(octo.id.0, Target::Organization(acme.id.0), &[("contents", PermissionLevel::Write)]),
    );

    World { b: Arc::new(b), octo, member, outsider, spammer, acme, private_repo, public_repo }
}

/// A classic personal access token with `scopes` for user `id`.
pub fn classic(id: u64, scopes: &[&str]) -> Principal {
    let grant = TokenGrant::Classic {
        kind: CredentialKind::PersonalAccessToken,
        scopes: scopes.iter().map(|s| s.to_string()).collect(),
    };
    Principal::with_grant(id, Arc::new(grant))
}

/// A fine-grained token for user `id` with one grant.
pub fn fine_grained(id: u64, target: Target, perms: &[(&str, PermissionLevel)]) -> Principal {
    let grant = TokenGrant::FineGrained(FineGrantedAccess {
        grants: vec![GrantFor {
            target,
            repository_selection: RepositorySelection::None,
            repository_ids: vec![],
            permissions: perms.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        }],
    });
    Principal::with_grant(id, Arc::new(grant))
}

pub struct Res {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub raw: String,
    pub json: Value,
}

/// The router's natural-key lookups over the in-memory accounts, so the
/// tests use the public URLs (`/orgs/acme/teams/ops`) as clients do.
struct Keys(Arc<MemAccounts>);

impl NaturalKeys for Keys {
    async fn account(&self, login: &str) -> Option<KeyAccount> {
        let u = self.0.users.store.find_by_login(login).await.ok()??;
        Some(KeyAccount { id: u.id.0, is_user: !u.account_type.is_organization() })
    }
    async fn organization(&self, login: &str) -> Option<u64> {
        let u = self.0.users.store.find_by_login(login).await.ok()??;
        u.account_type.is_organization().then_some(u.id.0)
    }
    async fn repository(&self, _owner: &str, _name: &str) -> Option<RepoId> {
        None
    }
    async fn repository_exists(&self, _id: RepoId) -> bool {
        false
    }
    async fn branch_sha(&self, _repo: RepoId, _name: &str) -> Option<String> {
        None
    }
    async fn team_by_slug(&self, org: u64, slug: &str) -> Option<u64> {
        let teams = self.0.orgs.list_teams(OrgId(org)).await.ok()?;
        teams.into_iter().find(|t| t.slug.eq_ignore_ascii_case(slug)).map(|t| t.id.0)
    }
}

pub async fn call(w: &World, method: Method, uri: &str, token: Option<&str>, body: Option<&str>) -> Res {
    let api = ApiConfig { api_base: API.into(), docs_base: DOCS.into() };
    let app = rewrite::wrap(routes::<MemAccounts>().with_state(w.b.clone()), Arc::new(Keys(w.b.clone())), api);
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let req = req.body(body.map_or_else(Body::empty, |s| Body::from(s.to_owned()))).unwrap();
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = String::from_utf8(bytes.to_vec()).unwrap();
    let json = serde_json::from_str(&raw).unwrap_or(Value::Null);
    Res { status, headers, raw, json }
}

pub async fn get(w: &World, uri: &str, token: Option<&str>) -> Res {
    call(w, Method::GET, uri, token, None).await
}

/// Top-level keys of a JSON object, in document order.
pub fn keys(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = raw.as_bytes();
    let (mut depth, mut i, mut in_str, mut start) = (0i32, 0usize, false, 0usize);
    let mut expecting_key = false;
    while i < bytes.len() {
        let c = bytes[i];
        if in_str {
            if c == b'\\' {
                i += 1;
            } else if c == b'"' {
                in_str = false;
                if depth == 1 && expecting_key {
                    out.push(raw[start..i].to_owned());
                    expecting_key = false;
                }
            }
        } else {
            match c {
                b'"' => {
                    in_str = true;
                    start = i + 1;
                }
                b'{' | b'[' => {
                    depth += 1;
                    if depth == 1 {
                        expecting_key = true;
                    }
                }
                b'}' | b']' => depth -= 1,
                b',' if depth == 1 => expecting_key = true,
                _ => {}
            }
        }
        i += 1;
    }
    out
}

pub fn link(r: &Res) -> String {
    r.headers.get("link").map(|v| v.to_str().unwrap().to_owned()).unwrap_or_default()
}
