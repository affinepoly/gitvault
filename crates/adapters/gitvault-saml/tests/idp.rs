//! A test identity provider: keys and certificates from rcgen (RSA keys
//! from the `rsa` crate), responses signed by libxmlsec1 itself, checked
//! by `XmlSecVerifier` and `gitvault_sso::login`.

#![cfg(feature = "xmlsec")]

use base64::engine::general_purpose::STANDARD;
use base64::Engine;

use gitvault_saml::time::SamlTime;
use gitvault_saml::xmlsec::{SignAlgorithm, XmlSec};
use gitvault_saml::XmlSecVerifier;
use gitvault_sso::assertion::{AssertionError, AssertionVerifier, ServiceProvider, VerifiedAssertion};
use gitvault_sso::ids::{OrgId, ProviderId, ProviderTarget};
use gitvault_sso::login::{MemLoginStateStore, SsoLogin, SsoLoginError};
use gitvault_sso::provider::{DigestMethod, SamlProvider, SignatureMethod};

const NOW: i64 = 1_796_637_600;
const ISSUER: &str = "https://idp.test/entity";
const TARGET: ProviderTarget = ProviderTarget::Org(OrgId(7));
const ONE: &str = "SAML Response must contain exactly one assertion";
const MODIFIED: &str = "SAML Response is not signed or has been modified.";

/// A signing key and its self-signed certificate.
struct TestIdp {
    key_pem: String,
    cert_pem: String,
    algorithm: SignAlgorithm,
}

impl TestIdp {
    fn ecdsa() -> Self {
        let key = rcgen::KeyPair::generate().unwrap();
        Self::with_key(key, SignAlgorithm::EcdsaSha256)
    }

    fn rsa(algorithm: SignAlgorithm) -> Self {
        use rsa::pkcs8::EncodePrivateKey;
        use rsa::Generate;
        let private = rsa::PrivateKey::generate();
        let der = private.to_pkcs8_der().unwrap();
        let pem = pem::encode(&pem::Pem::new("PRIVATE KEY", der.as_bytes().to_vec()));
        let key = rcgen::KeyPair::from_pem_and_sign_algo(&pem, &rcgen::PKCS_RSA_SHA256).unwrap();
        Self::with_key(key, algorithm)
    }

    fn with_key(key: rcgen::KeyPair, algorithm: SignAlgorithm) -> Self {
        let params = rcgen::CertificateParams::new(vec!["idp.test".to_owned()]).unwrap();
        let cert = params.self_signed(&key).unwrap();
        Self { key_pem: key.serialize_pem(), cert_pem: cert.pem(), algorithm }
    }

    fn provider(&self) -> SamlProvider {
        let mut p = SamlProvider::new(ProviderId(1), TARGET, "https://idp.test/sso", self.cert_pem.clone(), 0);
        p.issuer = Some(ISSUER.to_owned());
        p
    }

    fn sign(&self, xml: &str, id: &str) -> String {
        String::from_utf8(XmlSec::sign(xml.as_bytes(), id, self.algorithm, self.key_pem.as_bytes(), self.cert_pem.as_bytes()).unwrap())
            .unwrap()
    }

    /// An assertion-signed response.
    fn signed(&self, a: &Assertion) -> String {
        self.sign(&a.response(), &a.id)
    }
}

/// The values of a test assertion.
#[derive(Clone)]
struct Assertion {
    id: String,
    name_id: String,
    audience: String,
    recipient: String,
    destination: Option<String>,
    in_response_to: Option<String>,
    not_before: i64,
    not_on_or_after: i64,
    status: &'static str,
}

impl Assertion {
    fn new(sp: &ServiceProvider, in_response_to: Option<&str>) -> Self {
        Self {
            id: "_a1".into(),
            name_id: "mona@idp.test".into(),
            audience: sp.entity_id.clone(),
            recipient: sp.acs_url.clone(),
            destination: Some(sp.acs_url.clone()),
            in_response_to: in_response_to.map(str::to_owned),
            not_before: NOW - 60,
            not_on_or_after: NOW + 300,
            status: "urn:oasis:names:tc:SAML:2.0:status:Success",
        }
    }

    fn assertion(&self) -> String {
        let irt = self.in_response_to.as_ref().map(|r| format!(" InResponseTo=\"{r}\"")).unwrap_or_default();
        format!(
            "<saml:Assertion xmlns:saml=\"urn:oasis:names:tc:SAML:2.0:assertion\" ID=\"{id}\" Version=\"2.0\" IssueInstant=\"{now}\">\
<saml:Issuer>{ISSUER}</saml:Issuer>\
<saml:Subject><saml:NameID Format=\"urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress\">{name}</saml:NameID>\
<saml:SubjectConfirmation Method=\"urn:oasis:names:tc:SAML:2.0:cm:bearer\"><saml:SubjectConfirmationData{irt} NotOnOrAfter=\"{end}\" Recipient=\"{rcpt}\"/></saml:SubjectConfirmation></saml:Subject>\
<saml:Conditions NotBefore=\"{nb}\" NotOnOrAfter=\"{end}\"><saml:AudienceRestriction><saml:Audience>{aud}</saml:Audience></saml:AudienceRestriction></saml:Conditions>\
<saml:AuthnStatement AuthnInstant=\"{now}\" SessionNotOnOrAfter=\"{session}\"><saml:AuthnContext><saml:AuthnContextClassRef>urn:oasis:names:tc:SAML:2.0:ac:classes:Password</saml:AuthnContextClassRef></saml:AuthnContext></saml:AuthnStatement>\
<saml:AttributeStatement><saml:Attribute Name=\"emails\"><saml:AttributeValue>mona@idp.test</saml:AttributeValue></saml:Attribute>\
<saml:Attribute Name=\"full_name\"><saml:AttributeValue>Mona Lisa</saml:AttributeValue></saml:Attribute></saml:AttributeStatement>\
</saml:Assertion>",
            id = self.id,
            now = SamlTime::format(NOW),
            name = self.name_id,
            end = SamlTime::format(self.not_on_or_after),
            rcpt = self.recipient,
            nb = SamlTime::format(self.not_before),
            aud = self.audience,
            session = SamlTime::format(NOW + 8 * 3600),
        )
    }

    fn response_with(&self, assertions: &str) -> String {
        let dest = self.destination.as_ref().map(|d| format!(" Destination=\"{d}\"")).unwrap_or_default();
        let irt = self.in_response_to.as_ref().map(|r| format!(" InResponseTo=\"{r}\"")).unwrap_or_default();
        format!(
            "<samlp:Response xmlns:samlp=\"urn:oasis:names:tc:SAML:2.0:protocol\" xmlns:saml=\"urn:oasis:names:tc:SAML:2.0:assertion\" \
ID=\"_r1\" Version=\"2.0\" IssueInstant=\"{now}\"{dest}{irt}><saml:Issuer>{ISSUER}</saml:Issuer>\
<samlp:Status><samlp:StatusCode Value=\"{status}\"/></samlp:Status>{assertions}</samlp:Response>",
            now = SamlTime::format(NOW),
            status = self.status,
        )
    }

    fn response(&self) -> String {
        self.response_with(&self.assertion())
    }
}

fn sp() -> ServiceProvider {
    ServiceProvider::for_owner("https://gitvault.test", "orgs", "acme")
}

fn verify_at(provider: &SamlProvider, xml: &str, now: i64) -> Result<VerifiedAssertion, AssertionError> {
    XmlSecVerifier::new().unwrap().verify(provider, &sp(), &STANDARD.encode(xml), now)
}

fn verify(provider: &SamlProvider, xml: &str) -> Result<VerifiedAssertion, AssertionError> {
    verify_at(provider, xml, NOW)
}

fn invalid(r: Result<VerifiedAssertion, AssertionError>) -> String {
    match r {
        Err(AssertionError::Invalid(m)) => m,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// The signature element of a signed document, as text.
fn signature_of(xml: &str) -> &str {
    let start = xml.find("<Signature").expect("signature");
    let end = xml.find("</Signature>").expect("signature end") + "</Signature>".len();
    &xml[start..end]
}

#[test]
fn good_assertions_verify_with_ecdsa_and_rsa() {
    for idp in [TestIdp::ecdsa(), TestIdp::rsa(SignAlgorithm::RsaSha256)] {
        let a = Assertion::new(&sp(), Some("_req1"));
        let v = verify(&idp.provider(), &idp.signed(&a)).unwrap();
        assert_eq!(v.name_id, "mona@idp.test");
        assert_eq!(v.name_id_format.as_deref(), Some("urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress"));
        assert_eq!(v.issuer, ISSUER);
        assert_eq!(v.assertion_id, "_a1");
        assert_eq!(v.in_response_to.as_deref(), Some("_req1"));
        assert_eq!(v.session_expires_at, Some(NOW + 8 * 3600));
        assert_eq!(v.not_on_or_after, NOW + 300 + 60, "the skew is part of the replay window");
        assert_eq!(v.attributes.value("full_name"), Some("Mona Lisa"));
    }
}

#[test]
fn a_signed_response_covers_an_unsigned_assertion_and_both_may_be_signed() {
    let idp = TestIdp::ecdsa();
    let a = Assertion::new(&sp(), Some("_req1"));
    let response_signed = idp.sign(&a.response(), "_r1");
    assert_eq!(verify(&idp.provider(), &response_signed).unwrap().name_id, "mona@idp.test");
    let both = idp.sign(&idp.signed(&a), "_r1");
    assert_eq!(verify(&idp.provider(), &both).unwrap().name_id, "mona@idp.test");
}

#[test]
fn unsigned_responses_are_refused() {
    let idp = TestIdp::ecdsa();
    let a = Assertion::new(&sp(), Some("_req1"));
    assert_eq!(invalid(verify(&idp.provider(), &a.response())), "SAML Response is not signed or has been modified.");
}

#[test]
fn tampered_values_are_refused() {
    let idp = TestIdp::ecdsa();
    let a = Assertion::new(&sp(), Some("_req1"));
    let signed = idp.signed(&a);
    let forged = signed.replace(">mona@idp.test</saml:NameID>", ">admin@idp.test</saml:NameID>");
    assert_ne!(forged, signed);
    assert_eq!(invalid(verify(&idp.provider(), &forged)), "SAML Response is not signed or has been modified.");
    let forged = signed.replace("Mona Lisa", "Admin");
    assert!(verify(&idp.provider(), &forged).is_err());
    // In a signed Response, the unsigned assertion is covered too.
    let response_signed = idp.sign(&a.response(), "_r1");
    let forged = response_signed.replace(">mona@idp.test</saml:NameID>", ">admin@idp.test</saml:NameID>");
    assert!(verify(&idp.provider(), &forged).is_err());
}

#[test]
fn signature_wrapping_is_refused() {
    let idp = TestIdp::ecdsa();
    let provider = idp.provider();
    let genuine = Assertion::new(&sp(), Some("_req1"));
    let signed_doc = idp.signed(&genuine);
    let start = signed_doc.find("<saml:Assertion").unwrap();
    let end = signed_doc.find("</saml:Assertion>").unwrap() + "</saml:Assertion>".len();
    let signed_assertion = &signed_doc[start..end];

    let mut evil = genuine.clone();
    evil.name_id = "admin@idp.test".into();

    // 1. Moved signature: the genuine signed assertion hidden in an
    //    extension, an unsigned forged assertion in its place.
    let wrapped = genuine.response_with(&format!(
        "<samlp:Extensions>{signed_assertion}</samlp:Extensions>{}",
        evil.assertion()
    ));
    assert_eq!(invalid(verify(&provider, &wrapped)), ONE);

    // 2. The genuine signature moved into the forged assertion (same ID),
    //    the genuine assertion nested inside it.
    let forged = evil.assertion().replacen(
        "</saml:Issuer>",
        &format!("</saml:Issuer>{}", signature_of(&signed_doc)),
        1,
    );
    let wrapped = genuine.response_with(&forged.replacen("</saml:Assertion>", &format!("{signed_assertion}</saml:Assertion>"), 1));
    assert_eq!(invalid(verify(&provider, &wrapped)), ONE);

    // 3. The genuine signature in the forged, only assertion, which has a
    //    different ID: the reference no longer points at the signed node.
    let mut other = evil.clone();
    other.id = "_evil".into();
    let forged = other.assertion().replacen(
        "</saml:Issuer>",
        &format!("</saml:Issuer>{}", signature_of(&signed_doc)),
        1,
    );
    assert_eq!(invalid(verify(&provider, &genuine.response_with(&forged))), MODIFIED);

    // 4. An extra unsigned assertion next to the signed one, either order.
    let extra = genuine.response_with(&format!("{signed_assertion}{}", other.assertion()));
    assert_eq!(invalid(verify(&provider, &extra)), "SAML Response must contain exactly one assertion");
    let extra = genuine.response_with(&format!("{}{signed_assertion}", other.assertion()));
    assert_eq!(invalid(verify(&provider, &extra)), ONE);

    // 5. An extra assertion added to a signed Response.
    let response_signed = idp.sign(&genuine.response(), "_r1");
    let extra = response_signed.replacen("</samlp:Response>", &format!("{}</samlp:Response>", other.assertion()), 1);
    assert_eq!(invalid(verify(&provider, &extra)), ONE);

    // 6. An element elsewhere with the signed ID (xml:id), so a lookup by
    //    ID could resolve to it.
    let dup = signed_doc.replacen(
        "<samlp:Status>",
        "<samlp:Extensions><x xmlns:x=\"urn:x\" xml:id=\"_a1\"/></samlp:Extensions><samlp:Status>",
        1,
    );
    assert_eq!(invalid(verify(&provider, &dup)), MODIFIED);

    // 7. A signed Response whose signature is moved into a forged
    //    assertion: it references the Response, not its new parent.
    let response_signed = idp.sign(&evil.response(), "_r1");
    let sig = signature_of(&response_signed).to_owned();
    let moved = response_signed.replacen(&sig, "", 1).replacen(
        "<saml:Subject>",
        &format!("{sig}<saml:Subject>"),
        1,
    );
    assert_eq!(invalid(verify(&provider, &moved)), MODIFIED);
}

#[test]
fn comment_injection_cannot_truncate_the_name_id() {
    let idp = TestIdp::ecdsa();
    let mut a = Assertion::new(&sp(), Some("_req1"));
    a.name_id = "admin@gitvault.test.evil.test".into();
    let signed = idp.signed(&a);
    // Comments are outside the canonical form, so the signature still
    // verifies; the value must still be the whole text.
    let injected = signed.replace("admin@gitvault.test.evil.test", "admin@gitvault.test<!---->.evil.test");
    let v = verify(&idp.provider(), &injected).unwrap();
    assert_eq!(v.name_id, "admin@gitvault.test.evil.test");
}

#[test]
fn the_certificate_is_pinned() {
    let idp = TestIdp::ecdsa();
    let attacker = TestIdp::ecdsa();
    let a = Assertion::new(&sp(), Some("_req1"));
    // Signed by another key, which the message carries in its KeyInfo.
    let signed = attacker.signed(&a);
    assert_eq!(invalid(verify(&idp.provider(), &signed)), "SAML Response is not signed or has been modified.");
    let mut garbage = idp.provider();
    garbage.idp_certificate = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----".into();
    assert!(verify(&garbage, &idp.signed(&a)).is_err());
}

#[test]
fn validity_window_audience_recipient_and_destination() {
    let idp = TestIdp::ecdsa();
    let p = idp.provider();
    let base = Assertion::new(&sp(), Some("_req1"));

    let mut expired = base.clone();
    expired.not_on_or_after = NOW - 61;
    assert!(verify(&p, &idp.signed(&expired)).is_err());
    // Within the skew still passes; a minute later it does not.
    assert!(verify_at(&p, &idp.signed(&base), NOW + 300 + 59).is_ok());
    assert!(verify_at(&p, &idp.signed(&base), NOW + 300 + 60).is_err());

    let mut early = base.clone();
    early.not_before = NOW + 120;
    assert_eq!(invalid(verify(&p, &idp.signed(&early))), "Current time is earlier than NotBefore condition");

    let mut aud = base.clone();
    aud.audience = "https://gitvault.test/orgs/other".into();
    assert!(invalid(verify(&p, &idp.signed(&aud))).starts_with("Audience is invalid."));

    let mut rcpt = base.clone();
    rcpt.recipient = "https://gitvault.test/orgs/other/saml/consume".into();
    assert_eq!(invalid(verify(&p, &idp.signed(&rcpt))), "Recipient in the SAML response was not valid.");

    let mut dest = base.clone();
    dest.destination = Some("https://elsewhere.test/acs".into());
    assert_eq!(invalid(verify(&p, &idp.signed(&dest))), "Destination in the SAML response was not valid.");

    let mut issuer = idp.provider();
    issuer.issuer = Some("https://other-idp.test".into());
    assert_eq!(invalid(verify(&issuer, &idp.signed(&base))), "Issuer is invalid.");

    let mut failed = base.clone();
    failed.status = "urn:oasis:names:tc:SAML:2.0:status:Requester";
    assert_eq!(verify(&p, &idp.signed(&failed)), Err(AssertionError::Unsuccessful));
}

#[test]
fn sha1_is_refused_unless_configured() {
    let idp = TestIdp::rsa(SignAlgorithm::RsaSha1);
    let a = Assertion::new(&sp(), Some("_req1"));
    let signed = idp.signed(&a);
    assert!(signed.contains("xmldsig#rsa-sha1"));
    assert_eq!(invalid(verify(&idp.provider(), &signed)), "SAML Response is not signed or has been modified.");
    let mut legacy = idp.provider();
    legacy.signature_method = SignatureMethod::RsaSha1;
    legacy.digest_method = DigestMethod::Sha1;
    assert!(verify(&legacy, &signed).is_ok());
}

#[test]
fn doctypes_are_refused() {
    let idp = TestIdp::ecdsa();
    let a = Assertion::new(&sp(), Some("_req1"));
    let signed = idp.signed(&a);
    let body = signed.split_once("?>").map_or(signed.as_str(), |(_, rest)| rest);
    let with_dtd = format!("<!DOCTYPE samlp:Response [<!ENTITY x \"mona\">]>{body}");
    assert!(verify(&idp.provider(), &with_dtd).is_err());
}

#[tokio::test]
async fn login_binds_in_response_to_and_refuses_replays() {
    let idp = TestIdp::ecdsa();
    let p = idp.provider();
    let login = SsoLogin::new(MemLoginStateStore::default());

    let start = login.begin_saml(TARGET, Some("/orgs/acme".into()), NOW).await.unwrap();
    let a = Assertion::new(&sp(), Some(&start.request_id));
    let posted = idp.signed(&a);
    let v = verify(&p, &posted).unwrap();
    let done = login.finish_saml(TARGET, &start.relay_state, &start.browser_cookie, &v, NOW).await.unwrap().unwrap();
    assert_eq!(done.return_to.as_deref(), Some("/orgs/acme"));
    assert_eq!(done.session_expires_at, NOW + 8 * 3600);

    // The same assertion with a fresh request: replayed.
    let again = login.begin_saml(TARGET, None, NOW).await.unwrap();
    let mut replay = verify(&p, &posted).unwrap();
    replay.in_response_to = Some(again.request_id.clone());
    assert_eq!(
        login.finish_saml(TARGET, &again.relay_state, &again.browser_cookie, &replay, NOW + 1).await.unwrap(),
        Err(SsoLoginError::Replayed)
    );

    // Unsolicited (no InResponseTo).
    let start = login.begin_saml(TARGET, None, NOW).await.unwrap();
    let mut unsolicited = Assertion::new(&sp(), None);
    unsolicited.id = "_a2".into();
    let v = verify(&p, &idp.signed(&unsolicited)).unwrap();
    assert_eq!(
        login.finish_saml(TARGET, &start.relay_state, &start.browser_cookie, &v, NOW).await.unwrap(),
        Err(SsoLoginError::WrongRequest)
    );

    // InResponseTo of another request.
    let start = login.begin_saml(TARGET, None, NOW).await.unwrap();
    let mut other = Assertion::new(&sp(), Some("_someone_elses_request"));
    other.id = "_a3".into();
    let v = verify(&p, &idp.signed(&other)).unwrap();
    assert_eq!(
        login.finish_saml(TARGET, &start.relay_state, &start.browser_cookie, &v, NOW).await.unwrap(),
        Err(SsoLoginError::WrongRequest)
    );
}
