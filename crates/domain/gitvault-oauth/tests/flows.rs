//! End-to-end flows over the in-memory adapters.

use gitvault_auth::{FixedClock, MemTokenStore, TokenStore};
use gitvault_oauth::memory::{MemOAuthStore, MemRateLimits, MemUsers};
use gitvault_oauth::*;

type Svc = OAuthService<MemOAuthStore, MemTokenStore, MemRateLimits, MemUsers, FixedClock>;

const CID: &str = "0123456789abcdef0123";
const T0: u64 = 1_700_000_000;

fn svc() -> (Svc, String) {
    let s = OAuthService {
        store: MemOAuthStore::new(),
        tokens: MemTokenStore::new(),
        limits: MemRateLimits::new(),
        users: MemUsers::with(&[(7, "octocat"), (8, "hubot")]),
        clock: FixedClock::at(T0),
        config: OAuthConfig {
            web_base: "https://gitvault.com".into(),
            developer_help_url: "https://docs.gitvault.com".into(),
            contact_url: "https://support.gitvault.com".into(),
            policy: OAuthPolicy::default(),
        },
    };
    let mut c = OAuthClient {
        client: ClientRef { kind: ClientKind::OAuthApp, id: 1 },
        client_id: CID.into(),
        name: "App".into(),
        url: "https://app.example".into(),
        owner_id: 1,
        callback_urls: CallbackUrl::with_legacy_defaults(&["https://app.example/cb"]),
        secrets: vec![],
        suspended: false,
        spammy: false,
        device_flow_enabled: true,
        user_token_expiration_enabled: false,
        gitvault_owned: false,
        auto_approve: false,
        registered_scopes: vec![],
        fragment_exempt: false,
        domain: None,
    };
    let secret = c.generate_secret(1, 1, T0).unwrap().plaintext;
    s.store.save_client(c).unwrap();
    (s, secret)
}

fn approve(s: &Svc, extra: impl FnOnce(&mut AuthorizeParams)) -> String {
    let mut p = AuthorizeParams {
        client_id: Some(CID.into()),
        scope: Some("repo".into()),
        state: Some("xyz".into()),
        authorize: Some("1".into()),
        ..Default::default()
    };
    extra(&mut p);
    match s.authorize(&p, Some(7), AuthorizeMethod::Post).unwrap() {
        AuthorizeDecision::Redirect { location, code_issued: true } => {
            let q = location.split_once('?').unwrap().1;
            assert!(q.ends_with("&state=xyz"), "{location}");
            q.split('&').find_map(|kv| kv.strip_prefix("code=")).unwrap().to_owned()
        }
        other => panic!("{other:?}"),
    }
}

fn exchange(s: &Svc, p: TokenParams) -> (u16, Body) {
    match s.exchange(&p, "1.2.3.4").unwrap() {
        TokenOutcome::Body { status, body } => (status, body),
        other => panic!("{other:?}"),
    }
}

fn field<'a>(b: &'a Body, k: &str) -> Option<&'a Field> {
    b.iter().find(|(n, _)| *n == k).map(|(_, v)| v)
}

fn fs(b: &Body, k: &str) -> String {
    match field(b, k) {
        Some(Field::S(v)) => v.clone(),
        other => panic!("{k}: {other:?} in {b:?}"),
    }
}

fn code_params(code: &str, secret: &str) -> TokenParams {
    TokenParams {
        client_id: Some(CID.into()),
        client_secret: Some(secret.into()),
        code: Some(code.into()),
        ..Default::default()
    }
}

#[test]
fn code_flow_issues_token_once() {
    let (s, secret) = svc();
    let code = approve(&s, |_| {});
    let (st, b) = exchange(&s, code_params(&code, &secret));
    assert_eq!(st, 200);
    let keys: Vec<&str> = b.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys, ["access_token", "token_type", "scope"]);
    let token = fs(&b, "access_token");
    assert!(token.starts_with("gho_"));
    assert_eq!(fs(&b, "scope"), "repo");
    // The token authenticates through gitvault-auth.
    let stored = s.tokens.find_by_hash(&gitvault_auth::hash_token(&token)).unwrap().unwrap();
    assert_eq!(stored.actor_id, 7);
    // Replay.
    let (st, b) = exchange(&s, code_params(&code, &secret));
    assert_eq!(st, 200);
    assert_eq!(fs(&b, "error"), "bad_verification_code");
    assert_eq!(fs(&b, "error_description"), "The code passed is incorrect or expired.");
    // No plaintext code or token is stored.
    for a in s.store.all_accesses() {
        assert_ne!(a.code_hash.as_deref(), Some(code.as_str()));
        assert_ne!(a.hashed_token.as_deref(), Some(token.as_str()));
    }
}

#[test]
fn wrong_secret_leaves_the_code() {
    let (s, secret) = svc();
    let code = approve(&s, |_| {});
    let (_, b) = exchange(&s, code_params(&code, "wrong"));
    assert_eq!(fs(&b, "error"), "incorrect_client_credentials");
    assert_eq!(fs(&b, "error_description"), "The client_id and/or client_secret passed are incorrect.");
    // The client authenticates before the code is looked up, so the code
    // still works for the real client, once.
    let (_, b) = exchange(&s, code_params(&code, &secret));
    assert!(field(&b, "access_token").is_some(), "{b:?}");
    let (_, b) = exchange(&s, code_params(&code, &secret));
    assert_eq!(fs(&b, "error"), "bad_verification_code");
}

#[test]
fn code_expires_after_ten_minutes() {
    let (s, secret) = svc();
    let code = approve(&s, |_| {});
    s.clock.set(T0 + 601);
    let (_, b) = exchange(&s, code_params(&code, &secret));
    assert_eq!(fs(&b, "error"), "bad_verification_code");
}

#[test]
fn redirect_uri_rules_at_exchange() {
    let (s, secret) = svc();
    let code = approve(&s, |p| {
        p.redirect_uri = Some("https://app.example/cb/sub".into());
        p.redirect_uri_specified = true;
    });
    let mut p = code_params(&code, &secret);
    p.redirect_uri = Some("https://evil.example/cb".into());
    let (_, b) = exchange(&s, p);
    assert_eq!(fs(&b, "error"), "redirect_uri_mismatch");
    // As in legacy `process` (:70-78), the comparison with the redirect URI
    // given at authorization runs last and replaces the earlier error.
    assert_eq!(fs(&b, "error_description"), "The redirect_uri MUST match the callback URL provided during authorization.");
    let mut p = code_params("0000", &secret);
    p.redirect_uri = Some("https://evil.example/cb".into());
    let (_, b) = exchange(&s, p);
    assert_eq!(fs(&b, "error_description"), "The redirect_uri MUST match the registered callback URL for this application.");

    let code = approve(&s, |p| {
        p.redirect_uri = Some("https://app.example/cb/sub".into());
        p.redirect_uri_specified = true;
    });
    let mut p = code_params(&code, &secret);
    p.redirect_uri = Some("https://app.example/cb".into());
    let (_, b) = exchange(&s, p);
    assert_eq!(fs(&b, "error_description"), "The redirect_uri MUST match the callback URL provided during authorization.");

    let code = approve(&s, |p| {
        p.redirect_uri = Some("https://app.example/cb/sub".into());
        p.redirect_uri_specified = true;
    });
    let mut p = code_params(&code, &secret);
    p.redirect_uri = Some("https://app.example/cb/sub".into());
    assert!(field(&exchange(&s, p).1, "access_token").is_some());

    let mut p = code_params("0000", &secret);
    p.redirect_uri = Some("https://exa mple/".into());
    assert_eq!(fs(&exchange(&s, p).1, "error"), "redirect_uri_invalid");
}

#[test]
fn refresh_token_param_without_grant_type() {
    let (s, secret) = svc();
    let mut p = code_params("abc", &secret);
    p.refresh_token = Some("x".into());
    let (_, b) = exchange(&s, p);
    assert_eq!(fs(&b, "error"), "unsupported_grant_type");
}

#[test]
fn pkce() {
    let (s, secret) = svc();
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let with = |p: &mut AuthorizeParams| {
        p.code_challenge = Some(challenge.into());
        p.code_challenge_method = Some("S256".into());
    };
    // Mismatch.
    let code = approve(&s, with);
    let mut p = code_params(&code, &secret);
    p.code_verifier = Some("a".repeat(43));
    let (st, b) = exchange(&s, p);
    assert_eq!(st, 400);
    assert_eq!(fs(&b, "error"), "invalid_grant");
    assert!(fs(&b, "error_description").starts_with("The code_verifier did not match"));
    // Missing.
    let code = approve(&s, with);
    let (st, b) = exchange(&s, code_params(&code, &secret));
    assert_eq!((st, fs(&b, "error")), (400, "invalid_grant".into()));
    // Match.
    let code = approve(&s, with);
    let mut p = code_params(&code, &secret);
    p.code_verifier = Some(verifier.into());
    assert!(field(&exchange(&s, p).1, "access_token").is_some());
    // plain is refused at authorize.
    let p = AuthorizeParams {
        client_id: Some(CID.into()),
        code_challenge: Some(challenge.into()),
        code_challenge_method: Some("plain".into()),
        ..Default::default()
    };
    assert_eq!(s.authorize(&p, Some(7), AuthorizeMethod::Get).unwrap(), AuthorizeDecision::BadRequest(pkce::CHALLENGE_ERROR));
}

#[test]
fn authorize_decisions() {
    let (s, _) = svc();
    let base = AuthorizeParams { client_id: Some(CID.into()), scope: Some("repo".into()), ..Default::default() };
    assert_eq!(s.authorize(&base, None, AuthorizeMethod::Get).unwrap(), AuthorizeDecision::LoginRequired);
    let mut p = base.clone();
    p.client_id = Some("ffffffffffffffffffff".into());
    assert_eq!(s.authorize(&p, Some(7), AuthorizeMethod::Get).unwrap(), AuthorizeDecision::NotFound);
    let mut p = base.clone();
    p.redirect_uri = Some("https://evil.example/".into());
    assert_eq!(s.authorize(&p, Some(7), AuthorizeMethod::Get).unwrap(), AuthorizeDecision::InvalidRedirectUri { fragment: false });
    // First visit: consent.
    match s.authorize(&base, Some(7), AuthorizeMethod::Get).unwrap() {
        AuthorizeDecision::Consent(c) => {
            assert_eq!(c.scopes, vec!["repo"]);
            assert_eq!(c.redirect_uri, "https://app.example/cb");
            assert_eq!(c.authorized_scopes, None);
        }
        other => panic!("{other:?}"),
    }
    // Deny goes to the callback URL with access_denied.
    let mut p = base.clone();
    p.state = Some("s1".into());
    p.authorize = Some("0".into());
    assert_eq!(
        s.authorize(&p, Some(7), AuthorizeMethod::Post).unwrap(),
        AuthorizeDecision::Redirect {
            location: "https://app.example/cb?error=access_denied&error_description=The+user+has+denied+your+application+access.&error_uri=https%3A%2F%2Fdocs.gitvault.com%2Fapps%2Fmanaging-oauth-apps%2Ftroubleshooting-authorization-request-errors%2F%23access-denied&state=s1".into(),
            code_issued: false
        }
    );
    approve(&s, |_| {});
    // Already authorized with repo: public_repo or no scope redirects at once.
    let mut p = base.clone();
    p.scope = Some("public_repo".into());
    assert!(matches!(s.authorize(&p, Some(7), AuthorizeMethod::Get).unwrap(), AuthorizeDecision::Redirect { code_issued: true, .. }));
    let mut p = base.clone();
    p.scope = None;
    assert!(matches!(s.authorize(&p, Some(7), AuthorizeMethod::Get).unwrap(), AuthorizeDecision::Redirect { code_issued: true, .. }));
    // More scopes, prompt=consent or another login: consent.
    let mut p = base.clone();
    p.scope = Some("repo gist".into());
    assert!(matches!(s.authorize(&p, Some(7), AuthorizeMethod::Get).unwrap(), AuthorizeDecision::Consent(_)));
    let mut p = base.clone();
    p.prompt = Some("consent".into());
    assert!(matches!(s.authorize(&p, Some(7), AuthorizeMethod::Get).unwrap(), AuthorizeDecision::Consent(_)));
    let mut p = base.clone();
    p.login = Some("hubot".into());
    assert!(matches!(s.authorize(&p, Some(7), AuthorizeMethod::Get).unwrap(), AuthorizeDecision::Consent(_)));
    // The shortcut is rate limited to 10 an hour (three tries counted above:
    // two shortcuts and the login mismatch).
    for _ in 0..7 {
        assert!(matches!(s.authorize(&base, Some(7), AuthorizeMethod::Get).unwrap(), AuthorizeDecision::Redirect { .. }));
    }
    match s.authorize(&base, Some(7), AuthorizeMethod::Get).unwrap() {
        AuthorizeDecision::Consent(c) => assert!(c.rate_limited),
        other => panic!("{other:?}"),
    }
}

#[test]
fn suspended_app_redirects_with_error() {
    let (s, _) = svc();
    let mut c = s.store.client_by_client_id(CID).unwrap().unwrap();
    c.suspended = true;
    s.store.save_client(c).unwrap();
    let p = AuthorizeParams { client_id: Some(CID.into()), ..Default::default() };
    match s.authorize(&p, Some(7), AuthorizeMethod::Get).unwrap() {
        AuthorizeDecision::Redirect { location, .. } => assert!(location.starts_with("https://app.example/cb?error=application_suspended&")),
        other => panic!("{other:?}"),
    }
}

fn device_code(s: &Svc, scope: Option<&str>) -> (u16, Body) {
    match s.device_code(Some(CID), scope, "1.2.3.4").unwrap() {
        TokenOutcome::Body { status, body } => (status, body),
        other => panic!("{other:?}"),
    }
}

fn poll(s: &Svc, device: &str) -> Body {
    let p = TokenParams {
        grant_type: Some("urn:ietf:params:oauth:grant-type:device_code".into()),
        client_id: Some(CID.into()),
        device_code: Some(device.into()),
        ..Default::default()
    };
    exchange(s, p).1
}

#[test]
fn device_flow() {
    let (s, _) = svc();
    let (st, b) = device_code(&s, Some("repo"));
    assert_eq!(st, 200);
    let keys: Vec<&str> = b.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys, ["device_code", "user_code", "verification_uri", "expires_in", "interval"]);
    assert_eq!(fs(&b, "verification_uri"), "https://gitvault.com/login/device");
    assert_eq!(field(&b, "expires_in"), Some(&Field::N(900)));
    assert_eq!(field(&b, "interval"), Some(&Field::N(5)));
    let device = fs(&b, "device_code");
    let user_code = fs(&b, "user_code");
    assert!(model::valid_user_code(&user_code));

    assert_eq!(fs(&poll(&s, &device), "error"), "authorization_pending");
    // Polling again within the interval: slow_down with a bumped interval.
    let b = poll(&s, &device);
    assert_eq!(fs(&b, "error"), "slow_down");
    assert_eq!(field(&b, "interval"), Some(&Field::N(10)));
    s.clock.set(T0 + 9);
    assert_eq!(field(&poll(&s, &device), "interval"), Some(&Field::N(15)));
    s.clock.set(T0 + 30);
    assert_eq!(fs(&poll(&s, &device), "error"), "authorization_pending");

    match s.device_check(&user_code.to_lowercase(), 7).unwrap() {
        DeviceCheck::Pending { scopes, .. } => assert_eq!(scopes, vec!["repo"]),
        other => panic!("{other:?}"),
    }
    assert_eq!(s.device_decide(&user_code, 7, true).unwrap(), DeviceCheck::Success);
    s.clock.set(T0 + 40);
    let b = poll(&s, &device);
    assert!(fs(&b, "access_token").starts_with("gho_"));
    assert_eq!(fs(&b, "scope"), "repo");
    // The user code is spent.
    assert_eq!(s.device_check(&user_code, 7).unwrap(), DeviceCheck::NotFound);

    s.clock.set(T0 + 50);
    assert_eq!(fs(&poll(&s, "nope"), "error"), "incorrect_device_code");
}

#[test]
fn device_denied_expired_disabled() {
    let (s, _) = svc();
    let b = device_code(&s, None).1;
    let (device, user_code) = (fs(&b, "device_code"), fs(&b, "user_code"));
    s.device_decide(&user_code, 7, false).unwrap();
    assert_eq!(fs(&poll(&s, &device), "error"), "access_denied");

    let b = device_code(&s, None).1;
    s.clock.set(T0 + 900);
    let b = poll(&s, &fs(&b, "device_code"));
    assert_eq!(fs(&b, "error"), "expired_token");
    assert_eq!(fs(&b, "error_description"), "This 'device_code' has expired.");

    let (st, b) = device_code(&s, Some("repo bogus nope"));
    assert_eq!(st, 400);
    assert_eq!(fs(&b, "error_description"), "The scopes requested are invalid: bogus and nope.");

    let mut c = s.store.client_by_client_id(CID).unwrap().unwrap();
    c.device_flow_enabled = false;
    s.store.save_client(c).unwrap();
    let (st, b) = device_code(&s, None);
    assert_eq!((st, fs(&b, "error")), (400, "device_flow_disabled".into()));
    assert_eq!(s.device_code(Some("ffffffffffffffffffff"), None, "x").unwrap(), TokenOutcome::NotFound);
}

#[test]
fn refresh_token_grant() {
    let (s, secret) = svc();
    let mut c = s.store.client_by_client_id(CID).unwrap().unwrap();
    c.user_token_expiration_enabled = true;
    s.store.save_client(c).unwrap();
    let code = approve(&s, |_| {});
    let b = exchange(&s, code_params(&code, &secret)).1;
    let keys: Vec<&str> = b.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys, ["access_token", "expires_in", "refresh_token", "refresh_token_expires_in", "token_type", "scope"]);
    assert_eq!(field(&b, "expires_in"), Some(&Field::N(28800)));
    assert_eq!(field(&b, "refresh_token_expires_in"), Some(&Field::N(15_778_476)));
    let token1 = fs(&b, "access_token");
    let refresh1 = fs(&b, "refresh_token");
    assert!(refresh1.starts_with("ghr_") && refresh1.len() == 80);

    let rp = |r: &str, sec: &str| TokenParams {
        grant_type: Some("refresh_token".into()),
        client_id: Some(CID.into()),
        client_secret: Some(sec.into()),
        refresh_token: Some(r.into()),
        ..Default::default()
    };
    assert_eq!(fs(&exchange(&s, rp(&refresh1, "bad")).1, "error"), "incorrect_client_credentials");
    s.clock.set(T0 + 100);
    let b = exchange(&s, rp(&refresh1, &secret)).1;
    let keys: Vec<&str> = b.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys, ["access_token", "expires_in", "refresh_token", "refresh_token_expires_in", "scope", "token_type"]);
    let token2 = fs(&b, "access_token");
    assert_ne!(token1, token2);
    // The old access token no longer authenticates; the new one does.
    assert!(s.tokens.find_by_hash(&gitvault_auth::hash_token(&token1)).unwrap().is_none());
    assert_eq!(
        s.tokens.find_by_hash(&gitvault_auth::hash_token(&token2)).unwrap().unwrap().expires_at,
        Some(T0 + 100 + 28800)
    );
    // The old refresh token is spent.
    let b = exchange(&s, rp(&refresh1, &secret)).1;
    assert_eq!(fs(&b, "error"), "bad_refresh_token");
    // A tampered checksum and a refresh without the parameter.
    let mut tampered = fs(&b, "error").clone();
    tampered.clear();
    tampered.push_str("ghr_");
    tampered.push_str(&"a".repeat(76));
    assert_eq!(fs(&exchange(&s, rp(&tampered, &secret)).1, "error"), "bad_refresh_token");
    let mut p = rp("", &secret);
    p.refresh_token = None;
    assert_eq!(fs(&exchange(&s, p).1, "error"), "bad_verification_code");
}

#[test]
fn unknown_client_and_token_exchange_are_404() {
    let (s, secret) = svc();
    let mut p = code_params("x", &secret);
    p.client_id = Some("ffffffffffffffffffff".into());
    assert_eq!(s.exchange(&p, "ip").unwrap(), TokenOutcome::NotFound);
    let mut p = code_params("x", &secret);
    p.grant_type = Some("urn:ietf:params:oauth:grant-type:token-exchange".into());
    assert_eq!(s.exchange(&p, "ip").unwrap(), TokenOutcome::NotFound);
}

#[test]
fn application_token_operations() {
    let (s, secret) = svc();
    let code = approve(&s, |_| {});
    let token = fs(&exchange(&s, code_params(&code, &secret)).1, "access_token");
    assert!(s.authenticate_client(CID, "bad").unwrap().is_none());
    let client = s.authenticate_client(CID, &secret).unwrap().unwrap();
    let access = s.find_active_token(&client, Some(&token)).unwrap().unwrap();
    let (new_token, access) = s.reset_token(&client, access).unwrap();
    assert!(s.find_active_token(&client, Some(&token)).unwrap().is_none());
    assert!(s.find_active_token(&client, Some(&new_token)).unwrap().is_some());
    s.destroy_authorization(access.authorization_id).unwrap();
    assert!(s.find_active_token(&client, Some(&new_token)).unwrap().is_none());
    assert!(s.tokens.find_by_hash(&gitvault_auth::hash_token(&new_token)).unwrap().is_none());
}

fn code_of(d: AuthorizeDecision) -> String {
    match d {
        AuthorizeDecision::Redirect { location, code_issued: true } => {
            let q = location.split_once('?').unwrap().1;
            q.split('&').find_map(|kv| kv.strip_prefix("code=")).unwrap().to_owned()
        }
        other => panic!("{other:?}"),
    }
}

/// Codes issued without the consent form (the "already authorized"
/// shortcut and auto-approve) remember the requested redirect URI, so the
/// exchange must present the same one.
#[test]
fn silent_and_auto_approved_codes_compare_the_redirect_uri() {
    let (s, secret) = svc();
    approve(&s, |_| {});
    let silent = AuthorizeParams {
        client_id: Some(CID.into()),
        scope: Some("repo".into()),
        redirect_uri: Some("https://app.example/cb/sub".into()),
        ..Default::default()
    };
    let code = code_of(s.authorize(&silent, Some(7), AuthorizeMethod::Get).unwrap());
    let mut p = code_params(&code, &secret);
    p.redirect_uri = Some("https://app.example/cb".into());
    assert_eq!(fs(&exchange(&s, p).1, "error"), "redirect_uri_mismatch");
    let code = code_of(s.authorize(&silent, Some(7), AuthorizeMethod::Get).unwrap());
    assert_eq!(fs(&exchange(&s, code_params(&code, &secret)).1, "error"), "redirect_uri_mismatch");
    let code = code_of(s.authorize(&silent, Some(7), AuthorizeMethod::Get).unwrap());
    let mut p = code_params(&code, &secret);
    p.redirect_uri = Some("https://app.example/cb/sub".into());
    assert!(field(&exchange(&s, p).1, "access_token").is_some());

    // Auto-approve.
    let mut c = s.store.client_by_client_id(CID).unwrap().unwrap();
    c.auto_approve = true;
    s.store.save_client(c).unwrap();
    let code = code_of(s.authorize(&silent, Some(8), AuthorizeMethod::Get).unwrap());
    let mut p = code_params(&code, &secret);
    p.redirect_uri = Some("https://app.example/cb".into());
    assert_eq!(fs(&exchange(&s, p).1, "error"), "redirect_uri_mismatch");
    // Without a redirect_uri at authorization there is nothing to compare.
    let bare = AuthorizeParams { redirect_uri: None, ..silent.clone() };
    let code = code_of(s.authorize(&bare, Some(8), AuthorizeMethod::Get).unwrap());
    assert!(field(&exchange(&s, code_params(&code, &secret)).1, "access_token").is_some());
}

/// Fragment rejection is on by default; `fragment_exempt` is the explicit
/// per-app way back to the legacy behaviour.
#[test]
fn fragments_are_rejected_unless_the_app_is_exempt() {
    let (s, _) = svc();
    let p = AuthorizeParams {
        client_id: Some(CID.into()),
        scope: Some("repo".into()),
        redirect_uri: Some("https://app.example/cb#frag".into()),
        ..Default::default()
    };
    assert_eq!(
        s.authorize(&p, Some(7), AuthorizeMethod::Get).unwrap(),
        AuthorizeDecision::InvalidRedirectUri { fragment: true }
    );
    let mut c = s.store.client_by_client_id(CID).unwrap().unwrap();
    c.fragment_exempt = true;
    s.store.save_client(c).unwrap();
    assert!(matches!(s.authorize(&p, Some(7), AuthorizeMethod::Get).unwrap(), AuthorizeDecision::Consent(_)));
}

/// New apps match strictly; the legacy count-based default is opt-in.
#[test]
fn new_apps_match_callback_urls_strictly() {
    use gitvault_oauth::redirect::{valid_redirect_uri, RedirectContext};
    let cbs = CallbackUrl::strict(&["https://app.example/cb"]);
    assert_eq!(cbs[0].strategy, MatchingStrategy::Strict);
    let ctx = RedirectContext { callback_urls: &cbs, success_url: "https://gitvault.com/ok", reject_fragments: true };
    assert!(valid_redirect_uri(ctx, "https://app.example/cb"));
    assert!(!valid_redirect_uri(ctx, "https://app.example/cb/sub"));
    let legacy = CallbackUrl::with_legacy_defaults(&["https://app.example/cb"]);
    assert_eq!(legacy[0].strategy, MatchingStrategy::Permissive);
}
