use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::IntoResponse;
use axum::Router;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use gitvault_api::{ApiConfig, Deps};
use gitvault_api_sso::memory::MemSsoApi;
use gitvault_api_sso::{partial_results, routes, sso_forbidden};
use gitvault_core::auth::{Action, CredentialGrant, CredentialKind, Principal, RepoFacts};
use gitvault_core::memory::{MemDb, MemDirectory, MemGrants, MemHooks, MemProtections, MemReconcile, MemRefs, MemTokens};
use gitvault_orgs::{Business, BusinessId, MemberRole, OrgId, OrgStore, Organization, UserId};
use gitvault_sso::access::{Account, AccountPermission, Holder};
use gitvault_sso::credential::{CredentialAuthorization, CredentialFacts, CredentialRef};
use gitvault_sso::store::SsoStore;
use gitvault_sso::CredentialAuthorizationId;

type Api = Deps<MemRefs, MemDb, MemReconcile, MemGrants, MemTokens, MemDirectory, MemProtections, MemHooks>;
type B = MemSsoApi<Api>;

const OWNER: u64 = 10;
const MEMBER: u64 = 11;

#[derive(Debug)]
struct App;
impl CredentialGrant for App {
    fn kind(&self) -> CredentialKind {
        CredentialKind::App
    }
    fn permits(&self, _: Action, _: &RepoFacts) -> bool {
        false
    }
}

fn cfg() -> ApiConfig {
    ApiConfig { api_base: "https://api.test".into(), docs_base: "https://docs.test".into() }
}

async fn setup() -> (Arc<B>, Router) {
    let authn = MemTokens::default();
    authn.insert("owner", OWNER);
    authn.insert("member", MEMBER);
    authn.insert_principal("app", Principal::Installation { installation_id: 7, bot_id: 99, grant: gitvault_core::auth::Grant::new(App) });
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
        config: cfg(),
    };
    let b = Arc::new(MemSsoApi::new(api));
    let mut org = Organization::new(OrgId(100), "acme", UserId(OWNER));
    org.add_member(UserId(MEMBER), MemberRole::Member).unwrap();
    b.orgs.create_org(&org).await.unwrap();
    b.orgs.create_business(&Business::new(BusinessId(5), "Big Co", "big-co", UserId(OWNER)).unwrap()).await.unwrap();
    b.directory.add(UserId(OWNER), "owner", None);
    b.directory.add(UserId(MEMBER), "mona", None);
    let app = routes::<B>().with_state(b.clone());
    (b, app)
}

async fn call(app: &Router, method: &str, uri: &str, token: Option<&str>) -> (StatusCode, HeaderMap, String) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        req = req.header("authorization", format!("token {t}"));
    }
    let res = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

fn auth(credential: CredentialRef, actor: u64) -> CredentialAuthorization {
    CredentialAuthorization {
        id: CredentialAuthorizationId(0),
        org: OrgId(100),
        credential,
        actor: UserId(actor),
        is_application: false,
        token_last_eight: None,
        fingerprint_sha256: Some("abc".into()),
        expires_at: None,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
        revoked_at: None,
        revoked_by: None,
    }
}

const LIST: &str = "/organizations/100/credential-authorizations";

#[tokio::test]
async fn list_authorizations() {
    let (b, app) = setup().await;
    b.credentials.facts.lock().unwrap().insert(
        CredentialRef::OauthAccess(55),
        CredentialFacts {
            token_last_eight: Some("12345678".into()),
            scopes: Some(vec!["repo".into()]),
            note: Some("ci".into()),
            personal_access_token: true,
            ..Default::default()
        },
    );
    b.credentials
        .facts
        .lock()
        .unwrap()
        .insert(CredentialRef::PublicKey(3), CredentialFacts { key_title: Some("laptop".into()), ..Default::default() });
    b.sso.insert_credential_authorization(auth(CredentialRef::OauthAccess(55), MEMBER)).await.unwrap();
    b.sso.insert_credential_authorization(auth(CredentialRef::PublicKey(3), MEMBER)).await.unwrap();
    let mut app_token = auth(CredentialRef::OauthAccess(56), MEMBER);
    app_token.is_application = true;
    b.sso.insert_credential_authorization(app_token).await.unwrap();

    let (s, _, body) = call(&app, "GET", LIST, Some("owner")).await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        concat!(
            r#"[{"login":"mona","credential_id":1,"credential_type":"personal access token","#,
            r#""credential_authorized_at":"2023-11-14T22:13:20Z","credential_accessed_at":null,"#,
            r#""authorized_credential_id":55,"token_last_eight":"12345678","scopes":["repo"],"#,
            r#""authorized_credential_note":"ci","authorized_credential_expires_at":null},"#,
            r#"{"login":"mona","credential_id":2,"credential_type":"SSH key","#,
            r#""credential_authorized_at":"2023-11-14T22:13:20Z","credential_accessed_at":null,"#,
            r#""authorized_credential_id":3,"fingerprint":"SHA256:abc","authorized_credential_title":"laptop"}]"#
        )
    );

    let (_, _, body) = call(&app, "GET", &format!("{LIST}?login=nobody"), Some("owner")).await;
    assert_eq!(body, "[]");
    let (_, _, body) = call(&app, "GET", &format!("{LIST}?login=mona&per_page=1"), Some("owner")).await;
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 1);

    let (s, _, _) = call(&app, "GET", LIST, Some("member")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, body) = call(&app, "GET", LIST, Some("app")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(body.contains("Resource not accessible by integration"));
    b.policy.grant(Holder::Installation(7), AccountPermission::OrgAdministrationRead, Account::Org(OrgId(100)));
    let (s, _, _) = call(&app, "GET", LIST, Some("app")).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn revoke_authorization() {
    let (b, app) = setup().await;
    let a = b.sso.insert_credential_authorization(auth(CredentialRef::OauthAccess(55), MEMBER)).await.unwrap();
    let url = format!("{LIST}/{}", a.id.0);

    let (s, _, _) = call(&app, "DELETE", &format!("{LIST}/999"), Some("owner")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = call(&app, "DELETE", &url, Some("member")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, _, body) = call(&app, "DELETE", &url, Some("owner")).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(body, "");
    let stored = b.sso.credential_authorization(a.id).await.unwrap().unwrap();
    assert_eq!(stored.revoked_by, Some(UserId(OWNER)));

    let entries = b.audit.all();
    assert_eq!(entries.len(), 1);
    let e = &entries[0];
    assert_eq!(e.action, "org_credential_authorization.revoke");
    assert_eq!(e.data["credential_type"], "OauthAccess");
    assert_eq!(e.data["owner"], "mona");
    assert_eq!(e.data["oauth_access_id"], 55);
    assert_eq!(e.org.as_ref().unwrap().login, "acme");

    // Already revoked: still 204, nothing recorded.
    let (s, _, _) = call(&app, "DELETE", &url, Some("owner")).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(b.audit.all().len(), 1);

    // JTI rows are hidden without stateless tokens.
    let jti = b
        .sso
        .insert_credential_authorization(auth(CredentialRef::Jti("da613bda-f974-4388-85f0-3adc5636ea5b".into()), MEMBER))
        .await
        .unwrap();
    let (s, _, _) = call(&app, "DELETE", &format!("{LIST}/{}", jti.id.0), Some("owner")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn enterprise_self_removal() {
    let (b, app) = setup().await;
    let url = "/enterprises/5/memberships/mona";
    let (s, _, _) = call(&app, "DELETE", "/enterprises/6/memberships/mona", Some("member")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, body) = call(&app, "DELETE", url, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{body}");
    let (s, _, body) = call(&app, "DELETE", url, Some("owner")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(body.contains("You can only remove yourself from an enterprise."));
    let (s, _, body) = call(&app, "DELETE", url, Some("member")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(body.contains("Only unaffiliated users can remove themselves from the enterprise."));

    b.members.unaffiliated.lock().unwrap().insert((BusinessId(5), UserId(MEMBER)));
    *b.members.fail_next.lock().unwrap() = Some("User mona doesn't belong to Big Co".into());
    let (s, _, body) = call(&app, "DELETE", url, Some("member")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.contains("doesn't belong"));
    let (s, _, _) = call(&app, "DELETE", url, Some("member")).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(b.members.unaffiliated.lock().unwrap().is_empty());
}

#[tokio::test]
async fn enforcement_responses() {
    let res = sso_forbidden(&cfg(), "required; url=https://gitvault.test/orgs/acme/sso?authorization_request=t", "Resource protected by organization SAML enforcement. You must grant your Personal Access token access to this organization.");
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(res.headers()["x-gitvault-sso"], "required; url=https://gitvault.test/orgs/acme/sso?authorization_request=t");
    let body = res.into_response().into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        std::str::from_utf8(&body).unwrap(),
        r#"{"message":"Resource protected by organization SAML enforcement. You must grant your Personal Access token access to this organization.","documentation_url":"https://docs.test/articles/authenticating-to-a-gitvault-organization-with-saml-single-sign-on/","status":"403"}"#
    );
    assert!(partial_results(&[]).is_none());
    let (name, value) = partial_results(&[OrgId(1), OrgId(2)]).unwrap();
    assert_eq!(name, "x-gitvault-sso");
    assert_eq!(value, "partial-results; organizations=1,2");
}
