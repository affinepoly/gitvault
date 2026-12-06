use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_scim::memory::MemScim;
use gitvault_api_scim::routes;
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_orgs::{Business, BusinessId, MemberRole, OrgId, OrgStore, Organization, UserId};
use gitvault_sso::access::{Account, AccountPermission, Holder};
use gitvault_sso::provider::SamlProvider;
use gitvault_sso::store::{BusinessFacts, OrgFacts, SsoStore};
use gitvault_sso::{ProviderId, ProviderTarget};

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemScim<Api>;

const OWNER: u64 = 10;
const MEMBER: u64 = 11;
const ORG: u64 = 100;
const BIZ: u64 = 5;

const CERT: &str = "-----BEGIN CERTIFICATE-----
MIICEDCCAXmgAwIBAgIUN5WByU/0X6uq65agdzsD4+ze4fkwDQYJKoZIhvcNAQEL
BQAwGjEYMBYGA1UEAwwPaWRwLmV4YW1wbGUuY29tMB4XDTI2MTIwNjE0NTQwMloX
DTM2MTIwMzE0NTQwMlowGjEYMBYGA1UEAwwPaWRwLmV4YW1wbGUuY29tMIGfMA0G
CSqGSIb3DQEBAQUAA4GNADCBiQKBgQDeLs4ZXHgucprsN0HV+M+U84+4RYzCtjbl
YzWf8zsZYah5/TP402/lSOVN8qo4mGzHGWYqQ/BfEyVYvo9Ps2kO8xmHbzuvxj63
9UqTzSW8ZyIjt3mzWhPnUgpdxS3jzjIl0n9uHVSnwUeJnIXj72+0wvJi1diXXxkP
Iu2gedZKOwIDAQABo1MwUTAdBgNVHQ4EFgQUF+miDfpyOuMa+N9DzLdxipq2xNww
HwYDVR0jBBgwFoAUF+miDfpyOuMa+N9DzLdxipq2xNwwDwYDVR0TAQH/BAUwAwEB
/zANBgkqhkiG9w0BAQsFAAOBgQAh01EKQF5c7MTrJ5nP52mHzwKwcwFmr/TTGLW2
izO/ovfV32GgapUSg72+RJ2Lxz1mxmQ23UzbI1DTl0KRE1iFcbCfxxWJtezXRTri
XxP1XGW68oi6P6aZ4pS1SHSZzv5O04zdPY0J0W1dvRPNDUYc9Tr/lGFYC0gMC+tX
U5DigQ==
-----END CERTIFICATE-----";

#[derive(Debug)]
struct NoScopes;
impl CredentialGrant for NoScopes {
    fn kind(&self) -> CredentialKind {
        CredentialKind::PersonalAccessToken
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        false
    }
}

async fn setup() -> (Arc<B>, Router) {
    let authn = MemTokens::default();
    authn.insert("owner", OWNER);
    authn.insert("member", MEMBER);
    authn.insert_principal("pat", Principal::with_grant(OWNER, Arc::new(NoScopes)));
    authn.insert_principal("scimpat", Principal::with_grant(OWNER, Arc::new(NoScopes)));
    let api = Deps {
        refs: MemRefs::default(),
        tx: MemDb::default(),
        reconcile: MemReconcile::default(),
        authz: MemGrants::default(),
        authn,
        directory: MemDirectory::default(),
        protections: MemProtections::default(),
        hooks: MemHooks::default(),
        rulesets: Default::default(),
        config: ApiConfig { api_base: "https://api.test".into(), docs_base: "https://docs.test".into() },
    };
    let b = Arc::new(MemScim::new(api));
    let mut org = Organization::new(OrgId(ORG), "acme", UserId(OWNER));
    org.add_member(UserId(MEMBER), MemberRole::Member).unwrap();
    b.orgs.create_org(&org).await.unwrap();
    b.facts.set_org(OrgId(ORG), OrgFacts { business_plus: true, soft_deleted: false });
    b.directory.add(UserId(OWNER), "owner", None);
    b.directory.add(UserId(MEMBER), "mona", Some("Mona Lisa"));
    b.sso
        .save_provider(SamlProvider::new(ProviderId(1), ProviderTarget::Org(OrgId(ORG)), "https://idp.example.com", CERT, 0))
        .await
        .unwrap();

    let biz = Business::new(BusinessId(BIZ), "Big Co", "big-co", UserId(OWNER)).unwrap();
    b.orgs.create_business(&biz).await.unwrap();
    b.sso
        .save_provider(SamlProvider::new(ProviderId(2), ProviderTarget::Business(BusinessId(BIZ)), "https://idp.example.com", CERT, 0))
        .await
        .unwrap();
    let app = routes::<B>().with_state(b.clone());
    (b, app)
}

async fn call(app: &Router, method: &str, uri: &str, token: Option<&str>, body: Option<&str>) -> (StatusCode, HeaderMap, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let req = req.body(body.map(|b| Body::from(b.to_owned())).unwrap_or_else(Body::empty)).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, headers, v)
}

fn keys(v: &Value) -> Vec<&str> {
    v.as_object().unwrap().keys().map(String::as_str).collect()
}

const USERS: &str = "/scim/v2/organizations/100/Users";

#[tokio::test]
async fn org_provision_list_get() {
    let (b, app) = setup().await;
    let (s, h, v) = call(
        &app,
        "POST",
        USERS,
        Some("owner"),
        Some(r#"{"userName":"m@x.io","externalId":"e1","name":{"givenName":"Mona","familyName":"Lisa"},"emails":[{"value":"m@x.io","primary":true,"type":"work"}]}"#),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(h["content-type"], "application/scim+json; charset=utf-8");
    let guid = v["id"].as_str().unwrap().to_owned();
    assert_eq!(v["schemas"][0], "urn:ietf:params:scim:schemas:core:2.0:User");
    assert_eq!(v["active"], true);
    assert_eq!(v["meta"]["resourceType"], "User");
    assert_eq!(v["meta"]["created"], "2023-11-14T22:13:20.000Z");
    assert_eq!(v["meta"]["location"], format!("https://api.test/scim/v2/organizations/acme/Users/{guid}"));
    assert_eq!(v["userName"], "m@x.io");
    assert_eq!(v["name"]["givenName"], "Mona");
    assert_eq!(b.invitations.sent.lock().unwrap().len(), 1);

    let (s, _, v) = call(&app, "GET", &format!("{USERS}?filter=userName%20eq%20%22M%40x.io%22"), Some("owner"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(keys(&v), ["Resources", "itemsPerPage", "schemas", "startIndex", "totalResults"]);
    assert_eq!(v["totalResults"], 1);
    assert_eq!(v["startIndex"], 1);
    assert_eq!(v["Resources"][0]["id"], guid.as_str());

    let (s, _, v) = call(&app, "GET", &format!("{USERS}?filter=userName%20co%20%22x%22"), Some("owner"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["scimType"], "invalidFilter");
    assert_eq!(v["detail"], "Only single 'eq' operators are supported.");
    assert_eq!(v["status"], 400);

    let (s, _, v) = call(&app, "GET", &format!("{USERS}?startIndex=2&count=abc"), Some("owner"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["itemsPerPage"], 0);
    assert_eq!(v["startIndex"], 2);

    let (s, _, v) = call(&app, "GET", &format!("{USERS}/nope"), Some("owner"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(v["detail"], "Resource nope not found.");
    assert_eq!(v["scimType"], Value::Null);

    // Duplicate user name under another external id: 409 uniqueness.
    let (s, _, v) = call(&app, "POST", USERS, Some("owner"), Some(r#"{"userName":"m@x.io","externalId":"e2"}"#)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["scimType"], "uniqueness");
    assert_eq!(v["detail"], Value::Null);

    let (s, _, v) = call(&app, "POST", USERS, Some("owner"), Some(r#"{"userName":"z","emails":["z@x.io"]}"#)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["scimType"], "invalidSyntax");

    let (s, _, v) = call(&app, "POST", USERS, Some("owner"), Some("{")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["message"], "Problems parsing JSON");
}

#[tokio::test]
async fn org_access_and_enablement() {
    let (b, app) = setup().await;
    let (s, _, v) = call(&app, "GET", USERS, Some("member"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(keys(&v), ["documentation_url", "message", "status"]);
    let (s, _, v) = call(&app, "GET", USERS, Some("pat"), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(v["message"], "Resource not accessible by personal access token");
    b.policy.grant(Holder::User(UserId(OWNER)), AccountPermission::OrgScimRead, Account::Org(OrgId(ORG)));
    let (s, _, _) = call(&app, "GET", USERS, Some("pat"), None).await;
    assert_eq!(s, StatusCode::OK);

    // Without the enterprise plan, organization SAML is off: 404.
    b.facts.set_org(OrgId(ORG), OrgFacts { business_plus: false, soft_deleted: false });
    let (s, _, _) = call(&app, "GET", USERS, Some("owner"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    b.facts.set_org(OrgId(ORG), OrgFacts { business_plus: true, soft_deleted: false });

    // SAML on the enterprise: 403.
    let mut biz = b.orgs.get_business(BusinessId(BIZ)).await.unwrap();
    biz.organizations.insert(OrgId(ORG));
    b.orgs.update_business(&biz).await.unwrap();
    let mut org = b.orgs.get_org(OrgId(ORG)).await.unwrap();
    org.business = Some(BusinessId(BIZ));
    b.orgs.update_org(&org).await.unwrap();
    let (s, _, v) = call(&app, "GET", USERS, Some("owner"), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(v["message"], "SCIM is not enabled for this organization: SAML SSO is configured on the enterprise account.");
}

#[tokio::test]
async fn org_replace_patch_delete() {
    let (b, app) = setup().await;
    let (_, _, v) = call(&app, "POST", USERS, Some("owner"), Some(r#"{"userName":"mona","emails":[{"value":"m@x.io"}]}"#)).await;
    let guid = v["id"].as_str().unwrap().to_owned();
    let url = format!("{USERS}/{guid}");

    let (s, _, v) = call(&app, "PUT", &url, Some("owner"), Some(r#"{"userName":"mona","displayName":"Mona L","emails":[{"value":"m@x.io"}]}"#)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["displayName"], "Mona L");

    let (s, _, v) = call(
        &app,
        "PATCH",
        &url,
        Some("owner"),
        Some(r#"{"schemas":["urn:ietf:params:scim:api:messages:2.0:PatchOp"],"Operations":[{"op":"replace","path":"displayName","value":"M"}]}"#),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["displayName"], "M");

    let (s, _, v) = call(&app, "PATCH", &url, Some("owner"), Some(r#"{"Operations":[{"op":"remove"}]}"#)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["scimType"], "noTarget");

    // Link the identity to a member, then deprovision with PATCH active=false.
    let mut i = b.sso.identity_by_guid(ProviderTarget::Org(OrgId(ORG)), &guid).await.unwrap().unwrap();
    i.user = Some(UserId(MEMBER));
    b.sso.update_identity(i).await.unwrap();
    let (s, _, v) =
        call(&app, "PATCH", &url, Some("owner"), Some(r#"{"Operations":[{"op":"replace","value":{"active":false}}]}"#)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["active"], false);
    assert_eq!(b.orgs.get_org(OrgId(ORG)).await.unwrap().member_role(UserId(MEMBER)), None);

    let (s, _, _) = call(&app, "DELETE", &url, Some("owner"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (_, _, v) = call(&app, "POST", USERS, Some("owner"), Some(r#"{"userName":"x"}"#)).await;
    let (s, _, v) = call(&app, "DELETE", &format!("{USERS}/{}", v["id"].as_str().unwrap()), Some("owner"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(v, Value::Null);
}

fn enable_enterprise_users(b: &B) {
    b.facts.set_business(BusinessId(BIZ), BusinessFacts { idp_provisioning: true, ..Default::default() });
}

const EUSERS: &str = "/scim/v2/enterprises/5/Users";

#[tokio::test]
async fn enterprise_users() {
    let (b, app) = setup().await;
    let (s, _, v) = call(&app, "POST", EUSERS, Some("owner"), Some(r#"{"userName":"a@x.io"}"#)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(v["message"], "This Enterprise account does not support membership provisioning.");
    let (s, _, v) = call(&app, "GET", EUSERS, Some("owner"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(v["message"], "Not Found");

    enable_enterprise_users(&b);
    let (s, _, v) = call(&app, "POST", EUSERS, Some("owner"), Some(r#"{"userName":"nobody"}"#)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        v["detail"],
        "\"emails\" wasn't supplied. If no \"emails\" field is supplied, the \"userName\" field must be a valid email."
    );

    let (s, _, v) = call(&app, "POST", EUSERS, Some("owner"), Some(r#"{"userName":"a@x.io","groups":[{"value":"eng"}]}"#)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let guid = v["id"].as_str().unwrap().to_owned();
    assert_eq!(v["meta"]["location"], format!("https://api.test/scim/v2/enterprises/big-co/Users/{guid}"));
    assert_eq!(v["groups"], serde_json::json!([{"value": "eng"}]));

    let (s, _, v) = call(&app, "GET", EUSERS, Some("owner"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["totalResults"], 1);

    let url = format!("{EUSERS}/{guid}");
    let (s, _, v) =
        call(&app, "PATCH", &url, Some("owner"), Some(r#"{"Operations":[{"op":"replace","path":"active","value":false}]}"#)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["active"], false);

    let (s, _, _) = call(&app, "GET", &url, Some("owner"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let actions: Vec<String> = b.audit.all().into_iter().map(|e| e.action).collect();
    assert!(actions.contains(&"external_identity.scim_api_success".to_owned()), "{actions:?}");
    assert!(actions.contains(&"external_identity.scim_api_failure".to_owned()));
    let failure = b.audit.all().into_iter().find(|e| e.action == "external_identity.scim_api_failure").unwrap();
    assert!(failure.data.contains_key("message"));
}

const GROUPS: &str = "/scim/v2/enterprises/5/Groups";

#[tokio::test]
async fn enterprise_groups() {
    let (b, app) = setup().await;
    let (s, _, v) = call(&app, "POST", GROUPS, Some("owner"), Some(r#"{"displayName":"Eng"}"#)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["message"], "This Enterprise account does not support membership provisioning.");

    b.facts.set_business(BusinessId(BIZ), BusinessFacts { emu: true, scim_groups: true, ..Default::default() });
    let mut member = gitvault_sso::identity::ExternalIdentity::new(ProviderTarget::Business(BusinessId(BIZ)));
    member.user = Some(UserId(MEMBER));
    member.user_name = Some("mona".into());
    let member = b.sso.insert_identity(member).await.unwrap();

    let body = format!(r#"{{"displayName":"Eng","externalId":"g1","members":[{{"value":"{}"}}]}}"#, member.guid);
    let (s, _, v) = call(&app, "POST", GROUPS, Some("owner"), Some(&body)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(keys(&v), ["displayName", "externalId", "id", "members", "meta", "schemas"]);
    assert_eq!(v["members"][0]["display"], "Mona Lisa");
    assert_eq!(v["members"][0]["$ref"], format!("https://api.test/scim/v2/enterprises/big-co/Users/{}", member.guid));
    let guid = v["id"].as_str().unwrap().to_owned();

    let (s, _, v) = call(&app, "POST", GROUPS, Some("owner"), Some(r#"{"displayName":"Eng","externalId":"g1"}"#)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["scimType"], "uniqueness");

    let (s, _, v) = call(&app, "POST", GROUPS, Some("owner"), Some(r#"{"displayName":"Ops","members":[{"value":"missing"}]}"#)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(v["detail"], "Unable to find the submitted identity. Please verify the identity information and submit again.");

    let url = format!("{GROUPS}/{guid}");
    let (s, _, v) = call(&app, "GET", &format!("{url}?excludedAttributes=members"), Some("owner"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v.get("members").is_none());

    let rm = format!(r#"{{"Operations":[{{"op":"remove","path":"members[value eq \"{}\"]"}}]}}"#, member.guid);
    let (s, _, v) = call(&app, "PATCH", &url, Some("owner"), Some(&rm)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v.get("members").is_none());
    let (_, _, v) = call(&app, "GET", &url, Some("owner"), None).await;
    assert_eq!(v["members"], serde_json::json!([]));

    let (s, _, v) = call(&app, "PUT", &url, Some("owner"), Some(r#"{"displayName":"Engineering","externalId":"g1"}"#)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["displayName"], "Engineering");

    let (s, _, _) = call(&app, "DELETE", &url, Some("owner"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _, _) = call(&app, "GET", &url, Some("owner"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let actions: Vec<String> = b.audit.all().into_iter().map(|e| e.action).collect();
    for a in ["external_group.provision", "external_group.update", "external_group.update_display_name", "external_group.delete"] {
        assert!(actions.contains(&a.to_owned()), "{a} in {actions:?}");
    }
    let provision = b.audit.all().into_iter().find(|e| e.action == "external_group.provision").unwrap();
    assert_eq!(provision.data["external_group"], "Eng");
    assert_eq!(provision.data["provider_type"], "Business::SamlProvider");
}
