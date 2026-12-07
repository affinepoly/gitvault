//! Organization SAML sign-in through the assembled application: settings,
//! initiate, the cross-site ACS post and its same-origin repost, the SSO
//! session, replays, a certificate that is not the configured one,
//! recovery codes and the metadata. The IdP is a key made here and
//! responses are signed by libxmlsec1.

#![cfg(feature = "saml")]

mod common;

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use common::*;
use gitvault_app::mount::signin::SignInSettings;
use gitvault_auth::FixedClock;
use gitvault_orgs::{OrgId, OrgStore, Organization, UserId};
use gitvault_repos::model::Account;
use gitvault_saml::time::SamlTime;
use gitvault_saml::xmlsec::{SignAlgorithm, XmlSec};
use gitvault_signin::HashCost;
use gitvault_sso::store::OrgFacts;

const T0: u64 = 1_700_000_000;
const PW: &str = "correct horse battery staple";
const ACME: u64 = 2;
const ISSUER: &str = "https://idp.test/entity";
const ACS: &str = "https://gitvault.test/orgs/acme/saml/consume";
const ENTITY: &str = "https://gitvault.test/orgs/acme";

struct Idp {
    key_pem: String,
    cert_pem: String,
}

impl Idp {
    fn new() -> Self {
        let key = rcgen::KeyPair::generate().unwrap();
        let cert = rcgen::CertificateParams::new(vec!["idp.test".to_owned()]).unwrap().self_signed(&key).unwrap();
        Self { key_pem: key.serialize_pem(), cert_pem: cert.pem() }
    }

    /// A signed response for `name_id` answering `in_response_to`.
    fn response(&self, id: &str, name_id: &str, in_response_to: &str, now: i64) -> String {
        let irt = format!(" InResponseTo=\"{in_response_to}\"");
        let t = SamlTime::format(now);
        let end = SamlTime::format(now + 300);
        let xml = format!(
            "<samlp:Response xmlns:samlp=\"urn:oasis:names:tc:SAML:2.0:protocol\" xmlns:saml=\"urn:oasis:names:tc:SAML:2.0:assertion\" \
ID=\"_r{id}\" Version=\"2.0\" IssueInstant=\"{t}\" Destination=\"{ACS}\"{irt}><saml:Issuer>{ISSUER}</saml:Issuer>\
<samlp:Status><samlp:StatusCode Value=\"urn:oasis:names:tc:SAML:2.0:status:Success\"/></samlp:Status>\
<saml:Assertion ID=\"{id}\" Version=\"2.0\" IssueInstant=\"{t}\"><saml:Issuer>{ISSUER}</saml:Issuer>\
<saml:Subject><saml:NameID>{name_id}</saml:NameID><saml:SubjectConfirmation Method=\"urn:oasis:names:tc:SAML:2.0:cm:bearer\">\
<saml:SubjectConfirmationData{irt} NotOnOrAfter=\"{end}\" Recipient=\"{ACS}\"/></saml:SubjectConfirmation></saml:Subject>\
<saml:Conditions NotBefore=\"{t}\" NotOnOrAfter=\"{end}\"><saml:AudienceRestriction><saml:Audience>{ENTITY}</saml:Audience>\
</saml:AudienceRestriction></saml:Conditions><saml:AuthnStatement AuthnInstant=\"{t}\"/></saml:Assertion></samlp:Response>"
        );
        let signed = XmlSec::sign(xml.as_bytes(), id, SignAlgorithm::EcdsaSha256, self.key_pem.as_bytes(), self.cert_pem.as_bytes()).unwrap();
        STANDARD.encode(signed)
    }
}

struct Res {
    status: StatusCode,
    body: Value,
    text: String,
    location: String,
}

/// A browser: cookies, the session's CSRF token.
struct Browser {
    app: axum::Router,
    jar: BTreeMap<String, String>,
    csrf: String,
}

impl Browser {
    fn encode(pairs: &[(&str, &str)]) -> String {
        pairs
            .iter()
            .map(|(k, v)| {
                let enc = |s: &str| {
                    s.bytes()
                        .map(|b| match b {
                            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
                            _ => format!("%{b:02X}"),
                        })
                        .collect::<String>()
                };
                format!("{}={}", enc(k), enc(v))
            })
            .collect::<Vec<_>>()
            .join("&")
    }

    /// `cookies`: send the jar (a cross-site POST from the IdP omits it).
    async fn send(&mut self, method: &str, uri: &str, body: Body, ctype: &str, cookies: bool, extra: &[(&str, &str)]) -> Res {
        let mut req = Request::builder().method(method).uri(uri).header("x-client-ip", "10.9.0.1");
        if cookies && !self.jar.is_empty() {
            let c: Vec<String> = self.jar.iter().map(|(k, v)| format!("{k}={v}")).collect();
            req = req.header(header::COOKIE, c.join("; "));
        }
        if !ctype.is_empty() {
            req = req.header(header::CONTENT_TYPE, ctype);
        }
        for (k, v) in extra {
            req = req.header(*k, *v);
        }
        let res = self.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        for c in headers.get_all(header::SET_COOKIE) {
            let c = c.to_str().unwrap();
            let (pair, attrs) = c.split_once(';').unwrap_or((c, ""));
            let (k, v) = pair.split_once('=').unwrap();
            if attrs.contains("Max-Age=0") {
                self.jar.remove(k);
            } else {
                self.jar.insert(k.into(), v.into());
            }
        }
        let location = headers.get(header::LOCATION).map(|v| v.to_str().unwrap().to_owned()).unwrap_or_default();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if let Some(t) = body.get("csrf_token").and_then(Value::as_str) {
            self.csrf = t.to_owned();
        }
        Res { status, body, text, location }
    }

    async fn json(&mut self, method: &str, uri: &str, body: Value) -> Res {
        let t = self.csrf.clone();
        self.send(method, uri, Body::from(body.to_string()), "application/json", true, &[("scoped-csrf-token", &t)]).await
    }

    async fn get(&mut self, uri: &str) -> Res {
        self.send("GET", uri, Body::empty(), "", true, &[]).await
    }

    async fn form(&mut self, uri: &str, pairs: &[(&str, &str)], cookies: bool, extra: &[(&str, &str)]) -> Res {
        self.send("POST", uri, Body::from(Self::encode(pairs)), "application/x-www-form-urlencoded", cookies, extra).await
    }

    async fn sign_in(&mut self) {
        self.get("/session").await;
        let r = self.json("POST", "/session", json!({"login": "octo", "password": PW})).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    }

    /// Initiates; returns the AuthnRequest ID and the relay state.
    async fn initiate(&mut self) -> (String, String) {
        let csrf = self.csrf.clone();
        let r = self.form("/orgs/acme/saml/initiate", &[("authenticity_token", &csrf), ("return_to", "/acme/hello")], true, &[]).await;
        assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.text);
        let url = url::Url::parse(&r.location).unwrap();
        assert_eq!(url.host_str(), Some("idp.test"));
        let q: BTreeMap<String, String> = url.query_pairs().into_owned().collect();
        let raw = STANDARD.decode(&q["SAMLRequest"]).unwrap();
        let mut xml = String::new();
        flate2::read::DeflateDecoder::new(&raw[..]).read_to_string(&mut xml).unwrap();
        let id = xml.split("ID=\"").nth(1).unwrap().split('"').next().unwrap().to_owned();
        assert!(xml.contains(&format!("AssertionConsumerServiceURL=\"{ACS}\"")), "{xml}");
        (id, q["RelayState"].clone())
    }

    /// The IdP's cross-site post, then the page's same-origin repost.
    async fn consume(&mut self, response: &str, relay: &str) -> Res {
        let r = self.form("/orgs/acme/saml/consume", &[("SAMLResponse", response), ("RelayState", relay)], false, &[("sec-fetch-site", "cross-site")]).await;
        assert_eq!(r.status, StatusCode::OK);
        assert!(r.text.contains("name=\"gv_repost\""), "{}", r.text);
        self.form("/orgs/acme/saml/consume", &[("SAMLResponse", response), ("RelayState", relay), ("gv_repost", "1")], true, &[]).await
    }

    async fn active(&mut self) -> bool {
        let r = self.get("/orgs/acme/sso_status").await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        r.body["active"] == json!(true)
    }
}

async fn site() -> (World, Arc<FixedClock>) {
    let clock = Arc::new(FixedClock::at(T0));
    let c = clock.clone();
    let w = world_at(
        "https://gitvault.test",
        |full| {
            full.core.accounts.insert(Account::org(ACME, "acme"));
            let org = Organization::new(OrgId(ACME), "acme", UserId(OCTO));
            now_ready(full.core.orgs.create_org(&org)).unwrap();
        },
        move |full| {
            let mut s = SignInSettings::for_web_base("https://gitvault.test");
            s.trust_client_ip_header = true;
            s.hash_cost = HashCost::insecure_for_tests();
            s.clock = c;
            full.with_signin(s).unwrap()
        },
    );
    w.full.signin.set_password(OCTO, PW).await.unwrap();
    (w, clock)
}

fn now_ready<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    match std::pin::pin!(f).as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("in-memory stores are always ready"),
    }
}

async fn configure(b: &mut Browser, idp: &Idp) -> Vec<String> {
    let r = b.json("POST", "/sessions/sudo", json!({"sudo_password": PW})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = b
        .json(
            "PUT",
            "/organizations/acme/settings/saml_provider",
            json!({"sso_url": "https://idp.test/sso", "issuer": ISSUER, "idp_certificate": idp.cert_pem, "enforced": "1"}),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["service_provider"]["acs_url"], ACS);
    r.body["recovery_codes"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn saml_sign_in_links_the_identity_and_starts_an_sso_session() {
    let (w, _clock) = site().await;
    let idp = Idp::new();
    let mut b = Browser { app: w.app.clone(), jar: BTreeMap::new(), csrf: String::new() };
    b.sign_in().await;
    let codes = configure(&mut b, &idp).await;
    assert_eq!(codes.len(), 16);
    assert!(!b.active().await);

    let (id, relay) = b.initiate().await;
    let response = idp.response("_a1", "octo@idp.test", &id, T0 as i64);
    let r = b.consume(&response, &relay).await;
    assert_eq!((r.status, r.location.as_str()), (StatusCode::SEE_OTHER, "/acme/hello"));
    assert!(b.active().await);

    // The same response again: the SSO cookie was cleared and the request
    // it answered is used up.
    let r = b.consume(&response, &relay).await;
    assert_eq!(r.location, "/orgs/acme/sso?error=invalid");

    // A fresh request, answered by an old assertion: refused.
    let (_, relay2) = b.initiate().await;
    let r = b.consume(&response, &relay2).await;
    assert_eq!(r.location, "/orgs/acme/sso?error=invalid");

    // A response signed by another key, for the right request: refused.
    let (id3, relay3) = b.initiate().await;
    let r = b.consume(&Idp::new().response("_a3", "octo@idp.test", &id3, T0 as i64), &relay3).await;
    assert_eq!(r.location, "/orgs/acme/sso?error=invalid");

    // The repost without the browser's SSO cookie is refused.
    let (id4, relay4) = b.initiate().await;
    let fresh = idp.response("_a4", "octo@idp.test", &id4, T0 as i64);
    let sso_cookie = b.jar.remove("__Host-gv_sso").unwrap();
    let r = b.form("/orgs/acme/saml/consume", &[("SAMLResponse", &fresh), ("RelayState", &relay4), ("gv_repost", "1")], true, &[]).await;
    assert_eq!(r.location, "/orgs/acme/sso?error=invalid");
    b.jar.insert("__Host-gv_sso".into(), sso_cookie);

    // Metadata names the SP.
    let r = b.get("/orgs/acme/saml/metadata").await;
    assert!(r.text.contains(&format!("entityID=\"{ENTITY}\"")), "{}", r.text);

    // Recovery: an owner who signed in with SSO; each code once.
    let mut other = Browser { app: w.app.clone(), jar: BTreeMap::new(), csrf: String::new() };
    other.sign_in().await;
    assert!(!other.active().await, "SSO sessions belong to one browser session");
    let r = other.json("POST", "/orgs/acme/saml/recover", json!({"recovery_code": codes[0]})).await;
    assert_eq!(r.body["message"], "Your recovery code was accepted.", "{}", r.body);
    assert!(other.active().await);
    let r = other.json("POST", "/orgs/acme/saml/recover", json!({"recovery_code": codes[0]})).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("Your recovery code was invalid.")));
}

#[tokio::test]
async fn enforced_sso_guards_organization_resources_for_sessions_and_tokens() {
    let (w, _clock) = site().await;
    w.full.people.sso.facts.set_org(OrgId(ACME), OrgFacts { business_plus: true, soft_deleted: false });
    let idp = Idp::new();
    let mut b = Browser { app: w.app.clone(), jar: BTreeMap::new(), csrf: String::new() };
    b.sign_in().await;
    // Before SAML is configured the organization is open.
    assert_eq!(b.get("/orgs/acme").await.status, StatusCode::OK);
    configure(&mut b, &idp).await;

    // A browser session without SSO: 403 pointing at the SSO page.
    let r = b.send("GET", "/orgs/acme", Body::empty(), "", true, &[]).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "{}", r.text);
    assert_eq!(r.body["message"], "Resource protected by organization SAML enforcement.");

    // A classic token: 403 with an authorization request for this user.
    let token = classic_token(&w, 9, OCTO, &["admin:org", "repo"]);
    let auth = format!("token {token}");
    let mut api = Browser { app: w.app.clone(), jar: BTreeMap::new(), csrf: String::new() };
    let res = w
        .app
        .clone()
        .oneshot(Request::builder().uri("/orgs/acme").header(header::AUTHORIZATION, &auth).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let sso = res.headers()["x-gitvault-sso"].to_str().unwrap().to_owned();
    let url = url::Url::parse(sso.strip_prefix("required; url=").unwrap()).unwrap();
    assert_eq!(url.path(), "/orgs/acme/sso");
    let request = url.query_pairs().find(|(k, _)| k == "authorization_request").unwrap().1.into_owned();

    // Sign in with SSO; the session passes, then the token is authorized.
    let (id, relay) = b.initiate().await;
    b.consume(&idp.response("_e1", "octo@idp.test", &id, T0 as i64), &relay).await;
    assert_eq!(b.get("/orgs/acme").await.status, StatusCode::OK);
    let r = b.get(&format!("/orgs/acme/sso_status?authorization_request={request}")).await;
    assert_eq!(r.body["authorization"], json!({"valid": true, "credential_type": "personal access token"}));
    let r = b.json("POST", "/orgs/acme/sso/authorize", json!({"authorization_request": request})).await;
    assert_eq!(r.body["status"], "authorized", "{}", r.body);
    let r = api.send("GET", "/orgs/acme", Body::empty(), "", false, &[("authorization", &auth)]).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
}

#[tokio::test]
async fn settings_and_initiate_need_an_owner_and_csrf() {
    let (w, _clock) = site().await;
    let idp = Idp::new();
    let mut b = Browser { app: w.app.clone(), jar: BTreeMap::new(), csrf: String::new() };
    b.sign_in().await;
    // Writes need sudo mode.
    let r = b.json("PUT", "/organizations/acme/settings/saml_provider", json!({"sso_url": "https://idp.test/sso"})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    configure(&mut b, &idp).await;
    // A certificate that is not one is refused.
    let r = b.json("PUT", "/organizations/acme/settings/saml_provider", json!({"sso_url": "https://idp.test/sso", "idp_certificate": "nope"})).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Initiate without the token goes back to the SSO page.
    let r = b.form("/orgs/acme/saml/initiate", &[], true, &[]).await;
    assert_eq!(r.location, "/orgs/acme/sso?error=expired");
    // Signed out: to sign-in.
    let mut anon = Browser { app: w.app.clone(), jar: BTreeMap::new(), csrf: String::new() };
    let r = anon.form("/orgs/acme/saml/initiate", &[], true, &[]).await;
    assert!(r.location.starts_with("/login?return_to="), "{}", r.location);
    let r = anon.get("/organizations/acme/settings/saml_provider").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}
