//! Web sign-in through the assembled application: passwords, two-factor
//! authentication, sessions, sudo mode, password reset, the browser
//! session on API calls, and the OAuth web flow.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use common::*;
use gitvault_app::mount::signin::SignInSettings;
use gitvault_auth::FixedClock;
use gitvault_signin::totp::Totp;
use gitvault_signin::HashCost;
use gitvault_users::{EmailId, EmailRole, EmailState, UserEmail, UserId, UserStore};

const T0: u64 = 1_700_000_000;
const PW: &str = "correct horse battery staple";
const EMAIL: &str = "octo@example.com";

struct Site {
    w: World,
    clock: Arc<FixedClock>,
}

/// The seeded world with web sign-in: test clock, cheap hashing, client
/// address from `X-Client-IP`; octo has a password and a verified email.
async fn site() -> Site {
    let clock = Arc::new(FixedClock::at(T0));
    let c = clock.clone();
    let w = world_prepared(move |full| {
        let mut s = SignInSettings::for_web_base("https://gitvault.test");
        s.trust_client_ip_header = true;
        s.hash_cost = HashCost::insecure_for_tests();
        s.clock = c;
        full.with_signin(s).unwrap()
    });
    w.full.signin.set_password(OCTO, PW).await.unwrap();
    let mut e = UserEmail::new(EmailId(0), UserId(OCTO), EMAIL);
    e.state = EmailState::Verified;
    e.roles.insert(EmailRole::Primary);
    w.full.people.accounts.users.store.add_email(&e).await.unwrap();
    Site { w, clock }
}

impl Site {
    fn browser(&self, ip: &str) -> Browser {
        Browser { app: self.w.app.clone(), jar: BTreeMap::new(), csrf: String::new(), ip: ip.into() }
    }

    fn advance(&self, secs: u64) {
        self.clock.set(self.clock.0.load(std::sync::atomic::Ordering::SeqCst) + secs);
    }

    fn now(&self) -> u64 {
        self.clock.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

struct Browser {
    app: axum::Router,
    jar: BTreeMap<String, String>,
    csrf: String,
    ip: String,
}

struct Reply {
    status: StatusCode,
    body: Value,
    set_cookies: Vec<String>,
    headers: axum::http::HeaderMap,
}

impl Browser {
    async fn send(&mut self, method: &str, uri: &str, body: Option<Value>, extra: &[(&str, &str)]) -> Reply {
        let mut req = Request::builder().method(method).uri(uri).header("x-client-ip", self.ip.clone());
        if !self.jar.is_empty() {
            let c: Vec<String> = self.jar.iter().map(|(k, v)| format!("{k}={v}")).collect();
            req = req.header(header::COOKIE, c.join("; "));
        }
        for (k, v) in extra {
            req = req.header(*k, *v);
        }
        let req = match body {
            Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let set_cookies: Vec<String> =
            headers.get_all(header::SET_COOKIE).iter().map(|v| v.to_str().unwrap().to_owned()).collect();
        for c in &set_cookies {
            let (pair, attrs) = c.split_once(';').unwrap_or((c, ""));
            let (k, v) = pair.split_once('=').unwrap();
            if attrs.contains("Max-Age=0") {
                self.jar.remove(k);
            } else {
                self.jar.insert(k.into(), v.into());
            }
        }
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if let Some(t) = body.get("csrf_token").and_then(Value::as_str) {
            self.csrf = t.to_owned();
        }
        Reply { status, body, set_cookies, headers }
    }

    /// A state-changing request with the CSRF header.
    async fn write(&mut self, method: &str, uri: &str, body: Value) -> Reply {
        let t = self.csrf.clone();
        self.send(method, uri, Some(body), &[("scoped-csrf-token", &t)]).await
    }

    async fn bootstrap(&mut self) -> Reply {
        self.send("GET", "/session", None, &[]).await
    }

    async fn sign_in(&mut self, login: &str, password: &str) -> Reply {
        if self.session_key().is_none() {
            self.bootstrap().await;
        }
        self.write("POST", "/session", json!({"login": login, "password": password})).await
    }

    fn session_key(&self) -> Option<String> {
        self.jar.get("__Host-user_session").cloned()
    }

    async fn signed_in(&mut self) -> bool {
        self.bootstrap().await.body["signed_in"] == json!(true)
    }

    async fn sudo(&mut self, password: &str) -> Reply {
        self.write("POST", "/sessions/sudo", json!({"sudo_password": password})).await
    }
}

fn totp_now(secret: &str, now: u64) -> String {
    Totp::from_base32(secret).unwrap().code_at_step(now / Totp::PERIOD)
}

/// Turns on 2FA for a signed-in browser; returns the secret and recovery
/// codes.
async fn enable_two_factor(s: &Site, b: &mut Browser) -> (String, Vec<String>) {
    assert_eq!(b.sudo(PW).await.status, StatusCode::OK);
    let r = b.write("POST", "/settings/two_factor_authentication/setup", json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let secret = r.body["secret"].as_str().unwrap().to_owned();
    let r = b.write("POST", "/settings/two_factor_authentication/enable", json!({"otp": totp_now(&secret, s.now())})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let codes = r.body["recovery_codes"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_owned()).collect();
    (secret, codes)
}

#[tokio::test]
async fn password_sign_in_sets_host_cookies_and_bootstraps() {
    let s = site().await;
    let mut b = s.browser("10.1.0.1");
    let r = b.bootstrap().await;
    assert_eq!(r.body["signed_in"], json!(false));
    assert!(r.set_cookies.iter().any(|c| c.starts_with("__Host-gv_csrf=") && c.contains("HttpOnly") && c.contains("Secure")));
    let r = b.sign_in("octo", PW).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["status"], "signed_in");
    assert_eq!(r.body["user"]["login"], "octo");
    let session = r.set_cookies.iter().find(|c| c.starts_with("__Host-user_session=")).unwrap();
    for attr in ["Path=/", "HttpOnly", "SameSite=Lax", "Secure", "Max-Age="] {
        assert!(session.contains(attr), "{session}");
    }
    let companion = r.set_cookies.iter().find(|c| c.starts_with("__Host-user_session_same_site=")).unwrap();
    assert!(companion.contains("SameSite=Strict"), "{companion}");
    assert!(!session.contains("Domain"), "{session}");
    let r = b.bootstrap().await;
    assert_eq!(r.body["signed_in"], json!(true));
    assert_eq!(r.body["user"]["login"], "octo");
    assert_eq!(r.body["sudo"], json!(false));
    // A verified email also signs in.
    let mut b2 = s.browser("10.1.0.2");
    assert_eq!(b2.sign_in(EMAIL, PW).await.status, StatusCode::OK);
}

#[tokio::test]
async fn sign_in_failures_are_uniform() {
    let s = site().await;
    let mut b = s.browser("10.2.0.1");
    let wrong = b.sign_in("octo", "not the password").await;
    let unknown = b.sign_in("ghost", "not the password").await;
    let unverified_email = b.sign_in("nobody@example.com", PW).await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    for r in [&wrong, &unknown, &unverified_email] {
        assert_eq!(r.status, wrong.status);
        assert_eq!(r.body, json!({"error": "Incorrect username or password."}));
        assert!(r.set_cookies.iter().all(|c| !c.starts_with("__Host-user_session=")));
    }
}

#[tokio::test]
async fn sign_in_needs_csrf_and_refuses_cross_site() {
    let s = site().await;
    let mut b = s.browser("10.3.0.1");
    b.bootstrap().await;
    let r = b.send("POST", "/session", Some(json!({"login": "octo", "password": PW})), &[]).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = b.send("POST", "/session", Some(json!({"login": "octo", "password": PW})), &[("scoped-csrf-token", "forged")]).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // X-CSRF-Token is not the legacy header.
    let t = b.csrf.clone();
    let r = b.send("POST", "/session", Some(json!({"login": "octo", "password": PW})), &[("x-csrf-token", &t)]).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = b
        .send("POST", "/session", Some(json!({"login": "octo", "password": PW})), &[("scoped-csrf-token", &t), ("sec-fetch-site", "cross-site")])
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    // The form field works too.
    let r = b.send("POST", "/session", Some(json!({"login": "octo", "password": PW, "authenticity_token": t})), &[]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    // Signed in, sign-out needs the session's token.
    let r = b.send("POST", "/logout", Some(json!({})), &[]).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(b.signed_in().await);
}

#[tokio::test]
async fn return_to_is_local_only() {
    let s = site().await;
    let mut b = s.browser("10.4.0.1");
    b.bootstrap().await;
    let r = b.write("POST", "/session", json!({"login": "octo", "password": PW, "return_to": "//evil.example/x"})).await;
    assert_eq!(r.body["return_to"], "/");
    let mut b = s.browser("10.4.0.2");
    b.bootstrap().await;
    let r = b.write("POST", "/session", json!({"login": "octo", "password": PW, "return_to": "/octo/hello/issues"})).await;
    assert_eq!(r.body["return_to"], "/octo/hello/issues");
}

#[tokio::test]
async fn sign_in_locks_out_by_login_and_by_address() {
    let s = site().await;
    let mut b = s.browser("10.5.0.1");
    for _ in 0..5 {
        assert_eq!(b.sign_in("octo", "wrong-password-1").await.status, StatusCode::UNAUTHORIZED);
    }
    // Locked: even the right password is refused, with the lockout message.
    let mut other_ip = s.browser("10.5.0.2");
    let r = other_ip.sign_in("octo", PW).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        r.body["error"],
        "There have been several failed attempts to sign in from this account or IP address. Please wait a while and try again later."
    );
    // After the ban the account signs in again.
    s.advance(601);
    assert_eq!(other_ip.sign_in("octo", PW).await.status, StatusCode::OK);

    // One address guessing many logins.
    let mut sprayer = s.browser("10.5.0.3");
    for i in 0..10 {
        sprayer.sign_in(&format!("user{i}"), "guess-password-1").await;
    }
    assert_eq!(sprayer.sign_in("octo", PW).await.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn sign_in_rotates_the_session_and_sign_out_ends_it() {
    let s = site().await;
    let mut b = s.browser("10.6.0.1");
    b.sign_in("octo", PW).await;
    let first = b.session_key().unwrap();
    // Signing in again replaces (and ends) the previous session.
    b.sign_in("octo", PW).await;
    let second = b.session_key().unwrap();
    assert_ne!(first, second);
    let mut stale = s.browser("10.6.0.2");
    stale.jar.insert("__Host-user_session".into(), first.clone());
    stale.jar.insert("__Host-user_session_same_site".into(), first);
    assert!(!stale.signed_in().await);
    // A cookie planted before sign-in is never adopted.
    let mut planted = s.browser("10.6.0.3");
    planted.jar.insert("__Host-user_session".into(), "attacker-chosen".into());
    planted.bootstrap().await;
    planted.sign_in("octo", PW).await;
    assert_ne!(planted.session_key().as_deref(), Some("attacker-chosen"));
    // Sign-out ends the server session, not only the cookie.
    let key = b.session_key().unwrap();
    let r = b.write("POST", "/logout", json!({})).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(b.session_key().is_none());
    let mut replay = s.browser("10.6.0.4");
    replay.jar.insert("__Host-user_session".into(), key.clone());
    replay.jar.insert("__Host-user_session_same_site".into(), key);
    assert!(!replay.signed_in().await);
}

#[tokio::test]
async fn sessions_end_after_idle_time_and_absolute_lifetime() {
    let s = site().await;
    let mut idle = s.browser("10.7.0.1");
    idle.sign_in("octo", PW).await;
    s.advance(14 * 86_400 + 1);
    assert!(!idle.signed_in().await);

    let mut busy = s.browser("10.7.0.2");
    busy.sign_in("octo", PW).await;
    // Used every day, the session still ends 30 days after sign-in.
    for _ in 0..29 {
        s.advance(86_400);
        assert!(busy.signed_in().await);
    }
    s.advance(86_400 + 1);
    assert!(!busy.signed_in().await);
}

#[tokio::test]
async fn browser_session_authenticates_api_calls_with_csrf_on_writes() {
    let s = site().await;
    let mut b = s.browser("10.8.0.1");
    // Signed out: anonymous.
    let r = b.send("GET", "/user", None, &[]).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    b.sign_in("octo", PW).await;
    let r = b.send("GET", "/user", None, &[]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["login"], "octo");
    // Writes need the CSRF header and the same-site companion cookie.
    let star = "/user/starred/octo/hello";
    let r = b.send("PUT", star, Some(json!({})), &[]).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    let r = b.write("PUT", star, json!({})).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    let companion = b.jar.remove("__Host-user_session_same_site").unwrap();
    let r = b.write("DELETE", star, json!({})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.body);
    b.jar.insert("__Host-user_session_same_site".into(), companion);
    // Another site's page gets no session, even for reads.
    let r = b.send("GET", "/user", None, &[("sec-fetch-site", "cross-site")]).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // Tokens keep working.
    let r = s.w.send("GET", "/user", None).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn sudo_needs_a_positive_verification() {
    let s = site().await;
    let mut b = s.browser("10.9.0.1");
    b.sign_in("octo", PW).await;
    // No sudo window right after sign-in.
    let r = b.send("GET", "/sessions/in_sudo", None, &[]).await;
    assert_eq!(r.body, json!(false));
    let r = b.write("DELETE", "/settings/sessions", json!({})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(r.body["sudo_required"], json!(true));
    // Wrong or empty factors grant nothing.
    let r = b.sudo("wrong password").await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::UNAUTHORIZED, Some("Incorrect password.")));
    let r = b.sudo("").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = b.write("POST", "/sessions/sudo", json!({"sudo_app_otp": "123456"})).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::UNAUTHORIZED, Some("Sudo authentication failed.")));
    assert_eq!(b.send("GET", "/sessions/in_sudo", None, &[]).await.body, json!(false));
    // Sudo needs CSRF.
    let r = b.send("POST", "/sessions/sudo", Some(json!({"sudo_password": PW})), &[]).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // The right password grants sudo and re-keys the session.
    let before = b.session_key().unwrap();
    let r = b.sudo(PW).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_ne!(b.session_key().unwrap(), before);
    let mut old = s.browser("10.9.0.2");
    old.jar.insert("__Host-user_session".into(), before.clone());
    old.jar.insert("__Host-user_session_same_site".into(), before);
    assert!(!old.signed_in().await);
    assert_eq!(b.send("GET", "/sessions/in_sudo", None, &[]).await.body, json!(true));
    assert_eq!(b.write("DELETE", "/settings/sessions", json!({})).await.status, StatusCode::OK);
    // Two hours later (unused), sudo has ended.
    s.advance(2 * 3600 + 1);
    assert_eq!(b.send("GET", "/sessions/in_sudo", None, &[]).await.body, json!(false));
}

#[tokio::test]
async fn sudo_attempts_are_limited() {
    let s = site().await;
    let mut b = s.browser("10.10.0.1");
    b.sign_in("octo", PW).await;
    for _ in 0..5 {
        assert_eq!(b.sudo("wrong password").await.status, StatusCode::UNAUTHORIZED);
    }
    let r = b.sudo(PW).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("Too many attempts.")));
    assert_eq!(b.send("GET", "/sessions/in_sudo", None, &[]).await.body, json!(false));
}

#[tokio::test]
async fn session_settings_list_and_revoke() {
    let s = site().await;
    let mut a = s.browser("10.11.0.1");
    let mut other = s.browser("10.11.0.2");
    a.sign_in("octo", PW).await;
    other.sign_in("octo", PW).await;
    let r = a.send("GET", "/settings/sessions", None, &[]).await;
    let list = r.body["sessions"].as_array().unwrap().clone();
    assert_eq!(list.len(), 2, "{}", r.body);
    let mine = list.iter().find(|x| x["current"] == json!(true)).unwrap()["id"].as_u64().unwrap();
    let theirs = list.iter().find(|x| x["current"] == json!(false)).unwrap()["id"].as_u64().unwrap();
    assert_eq!(a.send("GET", &format!("/settings/sessions/{theirs}"), None, &[]).await.body["ip"], "10.11.0.2");
    // Revoking needs sudo.
    let r = a.write("DELETE", &format!("/sessions/{theirs}/revoke"), json!({})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    a.sudo(PW).await;
    // Not the current session.
    let r = a.write("DELETE", &format!("/sessions/{mine}/revoke"), json!({})).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = a.write("DELETE", &format!("/sessions/{theirs}/revoke"), json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(!other.signed_in().await);
    assert!(a.signed_in().await);
    // Other users' sessions are invisible.
    let r = a.send("GET", &format!("/settings/sessions/{}", theirs + 1000), None, &[]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn two_factor_sign_in_and_recovery_codes() {
    let s = site().await;
    let mut a = s.browser("10.12.0.1");
    let mut bystander = s.browser("10.12.0.2");
    a.sign_in("octo", PW).await;
    bystander.sign_in("octo", PW).await;
    let (secret, codes) = enable_two_factor(&s, &mut a).await;
    assert_eq!(codes.len(), 16);
    // Turning 2FA on ends the other sessions.
    assert!(!bystander.signed_in().await);
    assert!(a.signed_in().await);
    a.write("POST", "/logout", json!({})).await;

    // The password alone no longer signs in; no session yet.
    s.advance(30);
    let r = a.sign_in("octo", PW).await;
    assert_eq!(r.body["status"], "two_factor_required", "{}", r.body);
    assert!(a.session_key().is_none());
    assert!(!a.signed_in().await);
    let r = a.write("POST", "/sessions/two-factor", json!({"app_otp": "000000"})).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::UNAUTHORIZED, Some("Two-factor authentication failed.")));
    let code = totp_now(&secret, s.now());
    let r = a.write("POST", "/sessions/two-factor", json!({"app_otp": code})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(a.signed_in().await);
    a.write("POST", "/logout", json!({})).await;

    // A code is accepted once.
    a.sign_in("octo", PW).await;
    let r = a.write("POST", "/sessions/two-factor", json!({"app_otp": code})).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // A recovery code works once.
    let r = a.write("POST", "/sessions/two-factor/recovery", json!({"recovery_code": codes[0]})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    a.write("POST", "/logout", json!({})).await;
    a.sign_in("octo", PW).await;
    let r = a.write("POST", "/sessions/two-factor/recovery", json!({"recovery_code": codes[0]})).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::UNAUTHORIZED, Some("Recovery code authentication failed.")));

    // The pending sign-in expires.
    s.advance(901);
    let r = a.write("POST", "/sessions/two-factor/recovery", json!({"recovery_code": codes[1]})).await;
    assert_eq!(r.body["restart"], json!(true), "{}", r.body);
}

#[tokio::test]
async fn two_factor_attempts_are_limited() {
    let s = site().await;
    let mut a = s.browser("10.13.0.1");
    a.sign_in("octo", PW).await;
    let (secret, _) = enable_two_factor(&s, &mut a).await;
    a.write("POST", "/logout", json!({})).await;
    s.advance(30);
    let mut statuses = Vec::new();
    for _ in 0..6 {
        if a.session_key().is_none() && a.bootstrap().await.body["two_factor_pending"] != json!(true) {
            a.sign_in("octo", PW).await;
        }
        statuses.push(a.write("POST", "/sessions/two-factor", json!({"app_otp": "000000"})).await.status);
    }
    assert!(statuses.contains(&StatusCode::TOO_MANY_REQUESTS), "{statuses:?}");
    // Even the right code is refused while limited.
    if a.bootstrap().await.body["two_factor_pending"] != json!(true) {
        a.sign_in("octo", PW).await;
    }
    let r = a.write("POST", "/sessions/two-factor", json!({"app_otp": totp_now(&secret, s.now())})).await;
    assert_ne!(r.status, StatusCode::OK, "{}", r.body);
    assert!(!a.signed_in().await);
}

/// The reset link mailed to an address, if any.
fn reset_link(s: &Site, to: &str) -> Option<String> {
    s.w.full.signin.sent_mail().iter().rev().filter(|m| m.to == to).find_map(|m| {
        m.body.split_whitespace().find(|w| w.contains("/password_reset/")).map(|w| w.rsplit('/').next().unwrap().to_owned())
    })
}

#[tokio::test]
async fn password_reset_is_uniform_and_single_use() {
    let s = site().await;
    let mut b = s.browser("10.14.0.1");
    b.bootstrap().await;
    let known = b.write("POST", "/password_reset", json!({"email": EMAIL})).await;
    let unknown = b.write("POST", "/password_reset", json!({"email": "ghost@example.com"})).await;
    assert_eq!(known.status, StatusCode::OK);
    assert_eq!((known.status, &known.body), (unknown.status, &unknown.body));
    assert_eq!(s.w.full.signin.sent_mail().len(), 1);
    let first = reset_link(&s, EMAIL).unwrap();
    // A newer link replaces the older one.
    b.write("POST", "/password_reset", json!({"email": EMAIL})).await;
    let token = reset_link(&s, EMAIL).unwrap();
    assert_ne!(first, token);
    assert_eq!(b.send("GET", &format!("/password_reset/{first}"), None, &[]).await.status, StatusCode::NOT_FOUND);
    let r = b.send("GET", &format!("/password_reset/{token}"), None, &[]).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["login"], "octo");
    // Weak passwords are refused, with legacy messages.
    let r = b.write("PUT", &format!("/password_reset/{token}"), json!({"password": "password123", "password_confirmation": "password123"})).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.body["errors"].to_string().contains("commonly used"), "{}", r.body);
    let r = b.write("PUT", &format!("/password_reset/{token}"), json!({"password": "a fresh passphrase", "password_confirmation": "different"})).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let new_pw = "a fresh passphrase 2";
    let r = b.write("PUT", &format!("/password_reset/{token}"), json!({"password": new_pw, "password_confirmation": new_pw})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["message"], "New password set successfully.");
    // Single use.
    let r = b.write("PUT", &format!("/password_reset/{token}"), json!({"password": new_pw, "password_confirmation": new_pw})).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(b.sign_in("octo", PW).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(b.sign_in("octo", new_pw).await.status, StatusCode::OK);
}

#[tokio::test]
async fn password_reset_links_expire() {
    let s = site().await;
    let mut b = s.browser("10.15.0.1");
    b.bootstrap().await;
    b.write("POST", "/password_reset", json!({"email": EMAIL})).await;
    let token = reset_link(&s, EMAIL).unwrap();
    s.advance(3601);
    assert_eq!(b.send("GET", &format!("/password_reset/{token}"), None, &[]).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn password_reset_requests_are_limited() {
    let s = site().await;
    let mut b = s.browser("10.16.0.1");
    b.bootstrap().await;
    let mut last = StatusCode::OK;
    for _ in 0..5 {
        last = b.write("POST", "/password_reset", json!({"email": EMAIL})).await.status;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    // Unknown addresses count the same.
    let mut c = s.browser("10.16.0.2");
    c.bootstrap().await;
    for _ in 0..5 {
        last = c.write("POST", "/password_reset", json!({"email": "ghost@example.com"})).await.status;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn password_reset_revokes_every_credential() {
    let s = site().await;
    // An API token, an SSH key, a browser session and an OAuth grant.
    let t = classic_token(&s.w, 2, OCTO, &["admin:public_key", "user"]);
    let r = s.w.send_as("POST", "/user/keys", Some(&t), Some(json!({"title": "laptop", "key": ED25519}))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.raw);
    let mut session = s.browser("10.17.0.1");
    session.sign_in("octo", PW).await;
    let (cid, secret) = oauth_app(&s);
    let token = oauth_token(&s, &mut session, &cid, &secret).await;
    assert_eq!(s.w.send_as("GET", "/user", Some(&token), None).await.status, StatusCode::OK);

    let mut b = s.browser("10.17.0.2");
    b.bootstrap().await;
    b.write("POST", "/password_reset", json!({"email": EMAIL})).await;
    let link = reset_link(&s, EMAIL).unwrap();
    let new_pw = "another fresh passphrase";
    let r = b.write("PUT", &format!("/password_reset/{link}"), json!({"password": new_pw, "password_confirmation": new_pw})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    assert!(!session.signed_in().await);
    assert_eq!(s.w.send("GET", "/user", None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(s.w.send_as("GET", "/user", Some(&t), None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(s.w.send_as("GET", "/user", Some(&token), None).await.status, StatusCode::UNAUTHORIZED);
    let r = s.w.send_as("GET", "/users/octo/keys", None, None).await;
    assert_eq!(r.body, json!([]), "{}", r.raw);
    // A notice goes to the account.
    assert!(s.w.full.signin.sent_mail().last().unwrap().subject.to_lowercase().contains("password"));
}

#[tokio::test]
async fn password_reset_with_two_factor_needs_the_second_factor() {
    let s = site().await;
    let mut a = s.browser("10.18.0.1");
    a.sign_in("octo", PW).await;
    let (secret, _) = enable_two_factor(&s, &mut a).await;
    let mut b = s.browser("10.18.0.2");
    b.bootstrap().await;
    b.write("POST", "/password_reset", json!({"email": EMAIL})).await;
    let link = reset_link(&s, EMAIL).unwrap();
    let r = b.send("GET", &format!("/password_reset/{link}"), None, &[]).await;
    assert_eq!(r.body["two_factor_required"], json!(true));
    let new_pw = "yet another passphrase";
    let r = b.write("PUT", &format!("/password_reset/{link}"), json!({"password": new_pw, "password_confirmation": new_pw})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = b.write("POST", &format!("/password_reset/{link}/2fa"), json!({"otp": "000000"})).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::UNAUTHORIZED, Some("Invalid two-factor code")));
    s.advance(30);
    let r = b.write("POST", &format!("/password_reset/{link}/2fa"), json!({"otp": totp_now(&secret, s.now())})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = b.write("PUT", &format!("/password_reset/{link}"), json!({"password": new_pw, "password_confirmation": new_pw})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

const ED25519: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
const CALLBACK: &str = "https://app.example/cb";

/// Registers an OAuth app owned by octo; returns its client id and secret.
fn oauth_app(s: &Site) -> (String, String) {
    use gitvault_oauth::{CallbackUrl, ClientKind, ClientRef, OAuthClient, OAuthStore};
    let mut c = OAuthClient {
        client: ClientRef { kind: ClientKind::OAuthApp, id: 77 },
        client_id: "0123456789abcdef0a0b".into(),
        name: "Example App".into(),
        url: "https://app.example".into(),
        owner_id: OCTO,
        callback_urls: CallbackUrl::with_legacy_defaults(&[CALLBACK]),
        secrets: vec![],
        suspended: false,
        spammy: false,
        device_flow_enabled: false,
        user_token_expiration_enabled: false,
        gitvault_owned: false,
        auto_approve: false,
        registered_scopes: vec![],
        fragment_exempt: false,
        domain: None,
    };
    let secret = c.generate_secret(1, OCTO, T0).unwrap().plaintext;
    s.w.full.people.oauth.service.store.save_client(c.clone()).unwrap();
    (c.client_id, secret)
}

fn query_param(location: &str, name: &str) -> Option<String> {
    let q = location.split_once('?')?.1;
    form_pairs(q).into_iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn form_pairs(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_owned(), percent_decode(v)))
        .collect()
}

fn percent_decode(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            out.push(u8::from_str_radix(&v[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(if b[i] == b'+' { b' ' } else { b[i] });
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// Approves the app in the browser with PKCE and exchanges the code.
async fn oauth_token(s: &Site, b: &mut Browser, cid: &str, secret: &str) -> String {
    let verifier = "a-verifier-that-is-long-enough-for-pkce-0123456789";
    let challenge = gitvault_oauth::pkce::s256(verifier);
    let r = b
        .send(
            "POST",
            "/login/oauth/authorize",
            Some(json!({"client_id": cid, "scope": "user", "state": "st", "authorize": "1", "code_challenge": challenge,
                        "code_challenge_method": "S256", "authenticity_token": b.csrf.clone()})),
            &[],
        )
        .await;
    assert_eq!(r.status, StatusCode::FOUND, "{}", r.body);
    let location = r.headers[header::LOCATION].to_str().unwrap().to_owned();
    let code = query_param(&location, "code").unwrap();
    let _ = s;
    let r = b
        .send(
            "POST",
            "/login/oauth/access_token",
            Some(json!({"client_id": cid, "client_secret": secret, "code": code, "code_verifier": verifier})),
            &[("accept", "application/json")],
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.body["access_token"].as_str().unwrap_or_else(|| panic!("{}", r.body)).to_owned()
}

#[tokio::test]
async fn oauth_web_flow_with_session_csrf_and_pkce() {
    let s = site().await;
    let (cid, secret) = oauth_app(&s);
    let mut b = s.browser("10.19.0.1");
    // Signed out: to the sign-in page, returning to the request.
    let r = b.send("GET", &format!("/login/oauth/authorize?client_id={cid}&scope=user"), None, &[]).await;
    assert_eq!(r.status, StatusCode::FOUND);
    assert!(r.headers[header::LOCATION].to_str().unwrap().starts_with("/login?"));
    b.sign_in("octo", PW).await;
    // Signed in: the consent decision.
    let r = b.send("GET", &format!("/login/oauth/authorize?client_id={cid}&scope=user&state=st"), None, &[]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["decision"], "consent");
    assert_eq!(r.body["app_name"], "Example App");
    assert_eq!(r.body["owner_login"], "octo");
    assert_eq!(r.body["user_login"], "octo");
    // The consent form without the session's token is treated as signed out.
    let r = b.send("POST", "/login/oauth/authorize", Some(json!({"client_id": cid, "authorize": "1"})), &[]).await;
    assert_eq!(r.status, StatusCode::FOUND);
    assert!(r.headers[header::LOCATION].to_str().unwrap().starts_with("/login?"), "{:?}", r.headers);
    let r = b
        .send(
            "POST",
            "/login/oauth/authorize",
            Some(json!({"client_id": cid, "authorize": "1", "authenticity_token": b.csrf.clone()})),
            &[("sec-fetch-site", "cross-site")],
        )
        .await;
    assert!(r.headers[header::LOCATION].to_str().unwrap().starts_with("/login?"), "{:?}", r.headers);

    // PKCE: a code issued with a challenge needs its verifier.
    let challenge = gitvault_oauth::pkce::s256("the-right-verifier-0123456789-0123456789-abcdef");
    let r = b
        .send(
            "POST",
            "/login/oauth/authorize",
            Some(json!({"client_id": cid, "scope": "user", "authorize": "1", "code_challenge": challenge,
                        "code_challenge_method": "S256", "authenticity_token": b.csrf.clone()})),
            &[],
        )
        .await;
    let location = r.headers[header::LOCATION].to_str().unwrap().to_owned();
    assert!(location.starts_with(CALLBACK), "{location}");
    let code = query_param(&location, "code").unwrap();
    let exchange = |code: &str, verifier: Option<&str>, redirect: Option<&str>| {
        let mut body = json!({"client_id": cid, "client_secret": secret, "code": code});
        if let Some(v) = verifier {
            body["code_verifier"] = json!(v);
        }
        if let Some(r) = redirect {
            body["redirect_uri"] = json!(r);
        }
        body
    };
    let r = b.send("POST", "/login/oauth/access_token", Some(exchange(&code, None, None)), &[("accept", "application/json")]).await;
    assert_eq!(r.body["error"], "invalid_grant", "{}", r.body);

    // Redirect URI rules: an unregistered URI is refused at authorize; a
    // URI given at authorize must be repeated exactly at the exchange.
    let r = b
        .send("GET", &format!("/login/oauth/authorize?client_id={cid}&redirect_uri=https%3A%2F%2Fevil.example%2Fcb"), None, &[])
        .await;
    assert_eq!(r.body["decision"], "invalid_redirect_uri", "{}", r.body);
    let r = b
        .send(
            "POST",
            "/login/oauth/authorize",
            Some(json!({"client_id": cid, "scope": "user", "authorize": "1", "redirect_uri": format!("{CALLBACK}/sub"),
                        "redirect_uri_specified": "true", "code_challenge": challenge, "code_challenge_method": "S256",
                        "authenticity_token": b.csrf.clone()})),
            &[],
        )
        .await;
    let location = r.headers[header::LOCATION].to_str().unwrap().to_owned();
    let code = query_param(&location, "code").unwrap_or_else(|| panic!("{location}"));
    let verifier = "the-right-verifier-0123456789-0123456789-abcdef";
    let r = b.send("POST", "/login/oauth/access_token", Some(exchange(&code, Some(verifier), Some(CALLBACK))), &[("accept", "application/json")]).await;
    assert_eq!(r.body["error"], "redirect_uri_mismatch", "{}", r.body);

    // The full flow issues a working token.
    let token = oauth_token(&s, &mut b, &cid, &secret).await;
    let r = s.w.send_as("GET", "/user", Some(&token), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.raw);
}
