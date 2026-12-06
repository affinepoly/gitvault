//! App JWT authentication and installation tokens, end to end over the
//! in-memory adapters.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use gitvault_apps::jwt::{self, JwtError};
use gitvault_apps::memory::{MemAppStore, MemRepositoryDirectory, MemTokenStore};
use gitvault_apps::ports::RepoInfo;
use gitvault_apps::service::{InstallDenied, TokenRequestBody};
use gitvault_apps::token::{self, ScopeDenied};
use gitvault_apps::*;
use gitvault_core::auth::{Action, Decision};
use gitvault_core::RepoId;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{json, Value};

const PRIV: &str = include_str!("fixtures/app_key.pem");
const PUB: &str = include_str!("fixtures/app_key.pub.pem");
const OTHER_PRIV: &str = include_str!("fixtures/other_key.pem");
const NOW: i64 = 1_700_000_000;
const CLIENT_ID: &str = "Iv1.0123456789abcdef";

fn key() -> EncodingKey {
    EncodingKey::from_rsa_pem(PRIV.as_bytes()).unwrap()
}

fn sign(claims: &Value) -> String {
    jsonwebtoken::encode(&Header::new(Algorithm::RS256), claims, &key()).unwrap()
}

fn sign_with(claims: &Value, pem: &str) -> String {
    let k = EncodingKey::from_rsa_pem(pem.as_bytes()).unwrap();
    jsonwebtoken::encode(&Header::new(Algorithm::RS256), claims, &k).unwrap()
}

fn unsigned(header: &Value, claims: &Value) -> String {
    format!(
        "{}.{}.sig",
        URL_SAFE_NO_PAD.encode(header.to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    )
}

fn app(state: AppState) -> Integration {
    Integration {
        id: IntegrationId(42),
        client_id: CLIENT_ID.into(),
        name: "Ship It".into(),
        slug: "ship-it".into(),
        owner: Account::org(10),
        visibility: Visibility::Public,
        state,
        gitvault_owned: false,
        connect_app: false,
        attribution_only: false,
        latest_version: 1,
    }
}

fn r(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

type Svc = AppService<MemAppStore, MemRepositoryDirectory, MemTokenStore>;

fn service(with_key: bool, state: AppState) -> Svc {
    let store = MemAppStore::new();
    store.put_integration(app(state));
    if with_key {
        store.add_public_key(IntegrationId(42), PUB);
    }
    store.put_version(IntegrationVersion {
        integration_id: IntegrationId(42),
        number: 1,
        permissions: [
            ("contents".to_string(), Level::Write),
            ("metadata".to_string(), Level::Read),
            ("issues".to_string(), Level::Read),
            ("members".to_string(), Level::Read),
        ]
        .into(),
        events: vec!["push".into()],
    });
    let repos = MemRepositoryDirectory::new();
    for (id, owner, name) in [(1, 10, "api"), (2, 10, "web"), (3, 99, "elsewhere")] {
        repos.put(RepoInfo { id: r(id), owner: Account::org(owner), name: name.into(), public: false });
    }
    AppService::new(store, repos, MemTokenStore::new())
}

async fn auth_err(svc: &Svc, t: &str) -> JwtError {
    match svc.authenticate_app(t, NOW).await {
        Err(TokenError::Unauthenticated(e)) => e,
        other => panic!("expected auth error, got {other:?}"),
    }
}

#[tokio::test]
async fn valid_jwts() {
    let svc = service(true, AppState::Active);
    let t = jwt::encode_app_jwt("42", &key(), NOW, 600).unwrap();
    assert_eq!(svc.authenticate_app(&t, NOW).await.unwrap().id, IntegrationId(42));
    // Integer iss, client-id iss (case-insensitive lookup), numeric-string exp.
    for claims in [
        json!({"iat": NOW - 60, "exp": NOW + 600, "iss": 42}),
        json!({"iat": NOW, "exp": (NOW + 60).to_string(), "iss": "iv1.0123456789ABCDEF"}),
        // iat is never checked beyond presence, even in the future or as text.
        json!({"iat": "whenever", "exp": NOW + 60, "iss": 42}),
        // exp may be up to 60 s in the past (clock skew).
        json!({"iat": NOW - 300, "exp": NOW - 59, "iss": 42}),
    ] {
        assert!(svc.authenticate_app(&sign(&claims), NOW).await.is_ok(), "{claims}");
    }
}

#[tokio::test]
async fn claim_errors_in_legacy_order() {
    let svc = service(true, AppState::Active);
    let cases = [
        (json!({"exp": NOW + 60, "iss": 42}), JwtError::IatBlank),
        (json!({"iat": "", "exp": NOW + 60, "iss": 42}), JwtError::IatBlank),
        (json!({"iat": NOW}), JwtError::IssBlank),
        (json!({"iat": NOW, "iss": "abc"}), JwtError::IssInvalid),
        (json!({"iat": NOW, "iss": 1.5}), JwtError::IssInvalid),
        (json!({"iat": NOW, "iss": 42}), JwtError::ExpBlank),
        (json!({"iat": NOW, "iss": 42, "exp": "soon"}), JwtError::ExpInvalid),
        (json!({"iat": NOW, "iss": 42, "exp": (NOW + 60) as f64 + 0.5}), JwtError::ExpInvalid),
        (json!({"iat": NOW, "iss": 42, "exp": NOW + 601}), JwtError::ExpTooFarOut),
        (json!({"iat": NOW, "iss": 7, "exp": NOW + 60}), JwtError::NotFound),
        (json!({"iat": NOW, "iss": "Iv1.ffffffffffffffff", "exp": NOW + 60}), JwtError::NotFound),
        // Expired beyond the 60 s leeway.
        (json!({"iat": NOW - 300, "iss": 42, "exp": NOW - 60}), JwtError::ExpInvalid),
        // nbf in the future is swallowed per key, ending as cannot_decode.
        (json!({"iat": NOW, "iss": 42, "exp": NOW + 60, "nbf": NOW + 61}), JwtError::CannotDecode),
    ];
    for (claims, want) in cases {
        assert_eq!(auth_err(&svc, &sign(&claims)).await, want, "{claims}");
    }
    // Claim errors win over a missing signature.
    assert_eq!(auth_err(&svc, &unsigned(&json!({"alg": "RS256"}), &json!({"iss": 42}))).await, JwtError::IatBlank);
    assert_eq!(auth_err(&svc, "not-a-jwt").await, JwtError::CannotDecode);
    assert_eq!(auth_err(&svc, "a.b.c.d").await, JwtError::CannotDecode);
}

#[tokio::test]
async fn signature_and_algorithm() {
    let svc = service(true, AppState::Active);
    let good = json!({"iat": NOW, "iss": 42, "exp": NOW + 60});
    assert_eq!(auth_err(&svc, &sign_with(&good, OTHER_PRIV)).await, JwtError::CannotDecode);
    let hs = jsonwebtoken::encode(&Header::new(Algorithm::HS256), &good, &EncodingKey::from_secret(b"s")).unwrap();
    assert_eq!(auth_err(&svc, &hs).await, JwtError::BadAlgorithm);
    assert_eq!(auth_err(&svc, &unsigned(&json!({"typ": "JWT"}), &good)).await, JwtError::BadAlgorithm);
    assert_eq!(auth_err(&svc, &unsigned(&json!({"alg": "none"}), &good)).await, JwtError::BadAlgorithm);
    // Payload tampering breaks the signature.
    let t = sign(&good);
    let parts: Vec<&str> = t.split('.').collect();
    let forged = format!("{}.{}.{}", parts[0], URL_SAFE_NO_PAD.encode(json!({"iat": NOW, "iss": 42, "exp": NOW + 61}).to_string()), parts[2]);
    assert_eq!(auth_err(&svc, &forged).await, JwtError::CannotDecode);
}

#[tokio::test]
async fn app_state_errors() {
    let good = sign(&json!({"iat": NOW, "iss": 42, "exp": NOW + 60}));
    assert_eq!(auth_err(&service(false, AppState::Active), &good).await, JwtError::NoKey);
    let suspended = service(true, AppState::Suspended { reason: "abuse".into() });
    assert_eq!(auth_err(&suspended, &good).await, JwtError::IntegrationSuspended);
    assert_eq!(JwtError::IntegrationSuspended.message(), "Integration suspended");
    assert_eq!(JwtError::ExpTooFarOut.message(), "'Expiration time' claim ('exp') is too far in the future");
}

async fn installed(svc: &Svc, selection: RepositorySelection) -> Installation {
    let a = app(AppState::Active);
    svc.install(&a, InstallationId(5), Account::org(10), None, selection).await.unwrap().unwrap()
}

#[tokio::test]
async fn install_rules() {
    let svc = service(true, AppState::Active);
    installed(&svc, RepositorySelection::All).await;
    let again = svc
        .install(&app(AppState::Active), InstallationId(6), Account::org(10), None, RepositorySelection::All)
        .await
        .unwrap();
    assert_eq!(again, Err(InstallDenied::AlreadyInstalled));
    let mut private = app(AppState::Active);
    private.visibility = Visibility::Private;
    let res = svc.install(&private, InstallationId(7), Account::org(11), None, RepositorySelection::All).await.unwrap();
    assert_eq!(res, Err(InstallDenied::NotInstallableOn));
}

#[tokio::test]
async fn full_installation_token() {
    let svc = service(true, AppState::Active);
    installed(&svc, RepositorySelection::All).await;
    let a = app(AppState::Active);
    let (plain, rec) = svc
        .create_installation_token(&a, InstallationId(5), &TokenRequestBody::default(), NOW)
        .await
        .unwrap();
    assert!(plain.starts_with("ghs_") && plain.len() == 40);
    assert_eq!(rec.expires_at, NOW + 3600);
    assert!(!rec.grant.scoped);
    assert_eq!(rec.grant.repository_selection(), "all");
    // Organization target: repository and organization resources.
    assert_eq!(rec.grant.permissions.len(), 4);

    let grant = svc.authenticate_installation_token(&plain, NOW + 10).await.unwrap().unwrap();
    assert_eq!(grant, rec.grant);
    assert_eq!(svc.authenticate_installation_token(&plain, NOW + 3600).await.unwrap(), None);
    assert_eq!(gitvault_apps::authz::decide(&grant, Action::WriteRef, r(1), Account::org(10), false), Decision::Allow);
    assert_eq!(gitvault_apps::authz::decide(&grant, Action::WriteRef, r(3), Account::org(99), false), Decision::Deny);

    // Another app cannot mint tokens for this installation.
    let mut other = app(AppState::Active);
    other.id = IntegrationId(43);
    let err = svc.create_installation_token(&other, InstallationId(5), &TokenRequestBody::default(), NOW).await.unwrap_err();
    assert_eq!(err.status(), 404);
}

#[tokio::test]
async fn downscoped_tokens() {
    let svc = service(true, AppState::Active);
    installed(&svc, RepositorySelection::All).await;
    let a = app(AppState::Active);
    let body = TokenRequestBody {
        permissions: Some(token::raw(&[("contents", Level::Read)])),
        repositories: vec!["API".into()],
        ..Default::default()
    };
    let (_, rec) = svc.create_installation_token(&a, InstallationId(5), &body, NOW).await.unwrap();
    assert!(rec.grant.scoped);
    assert_eq!(rec.grant.repositories, RepositorySelection::Selected([r(1)].into()));
    assert_eq!(rec.grant.permissions, [("contents".to_string(), Level::Read)].into());
    assert_eq!(gitvault_apps::authz::decide(&rec.grant, Action::WriteRef, r(1), Account::org(10), false), Decision::Deny);
    assert_eq!(gitvault_apps::authz::decide(&rec.grant, Action::ReadRefs, r(2), Account::org(10), false), Decision::Deny);

    let cases: Vec<(TokenRequestBody, TokenError)> = vec![
        (
            TokenRequestBody { permissions: Some(token::raw(&[("contents", Level::Admin)])), ..Default::default() },
            TokenError::Scope(ScopeDenied::PermissionsUpgraded),
        ),
        (
            TokenRequestBody { permissions: Some(token::raw(&[("checks", Level::Read)])), ..Default::default() },
            TokenError::Scope(ScopeDenied::PermissionsAdded),
        ),
        (
            TokenRequestBody { permissions: Some(vec![("contents".into(), "owner".into())]), ..Default::default() },
            TokenError::InvalidPermissionActions,
        ),
        (
            TokenRequestBody { repository_ids: vec![3], ..Default::default() },
            TokenError::Scope(ScopeDenied::RepositoriesNotAvailableToTarget),
        ),
        (
            TokenRequestBody { repositories: vec!["api".into(), "missing".into()], ..Default::default() },
            TokenError::RepositoryNamesNotFound,
        ),
    ];
    for (body, want) in cases {
        assert_eq!(svc.create_installation_token(&a, InstallationId(5), &body, NOW).await.unwrap_err(), want, "{body:?}");
    }
    assert_eq!(
        TokenError::Scope(ScopeDenied::PermissionsUpgraded).message(),
        "The level of access for permissions requested are not granted to this installation."
    );

    // Same permissions and no repositories: not scoped.
    let same = TokenRequestBody {
        permissions: Some(token::raw(&[
            ("contents", Level::Write), ("metadata", Level::Read), ("issues", Level::Read), ("members", Level::Read),
        ])),
        ..Default::default()
    };
    let (_, rec) = svc.create_installation_token(&a, InstallationId(5), &same, NOW).await.unwrap();
    assert!(!rec.grant.scoped);
}

#[tokio::test]
async fn selected_installation_and_suspension() {
    let svc = service(true, AppState::Active);
    let mut inst = installed(&svc, RepositorySelection::Selected([r(1)].into())).await;
    let a = app(AppState::Active);
    // Downscoping permissions only keeps the installation's selected repos.
    let body = TokenRequestBody { permissions: Some(token::raw(&[("issues", Level::Read)])), ..Default::default() };
    let (_, rec) = svc.create_installation_token(&a, InstallationId(5), &body, NOW).await.unwrap();
    assert_eq!(rec.grant.repositories, RepositorySelection::Selected([r(1)].into()));
    let outside = TokenRequestBody { repository_ids: vec![2], ..Default::default() };
    assert_eq!(
        svc.create_installation_token(&a, InstallationId(5), &outside, NOW).await.unwrap_err(),
        TokenError::Scope(ScopeDenied::RepositoriesNotAvailableToTarget)
    );

    let (plain, _) = svc.create_installation_token(&a, InstallationId(5), &TokenRequestBody::default(), NOW).await.unwrap();
    inst.suspend(Suspender::User(77), NOW);
    use gitvault_apps::ports::AppStore;
    svc.apps.save_installation(&inst).await.unwrap();
    let err = svc.create_installation_token(&a, InstallationId(5), &TokenRequestBody::default(), NOW).await.unwrap_err();
    assert_eq!((err.status(), err.message()), (403, "This installation has been suspended".to_string()));
    assert_eq!(svc.authenticate_installation_token(&plain, NOW).await.unwrap(), None);
}
