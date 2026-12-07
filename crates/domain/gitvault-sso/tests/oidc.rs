//! OIDC against a test provider: discovery, JWKS (with rotation), the
//! token endpoint, and ID tokens signed with ES256 and RS256 keys made
//! here.

use std::sync::Mutex;

use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{json, Value};

use gitvault_sso::ids::{BusinessId, ProviderTarget};
use gitvault_sso::login::{MemLoginStateStore, SsoLogin, SsoLoginError};
use gitvault_sso::oidc::{B64Url, IdTokenVerifier, IdpHttp, IdpResponse, Jwks, OidcClient, OidcError, OidcProvider};

const ISSUER: &str = "https://idp.test";
const CLIENT: &str = "gitvault-client";
const NOW: i64 = 1_796_637_600;
const BIZ: BusinessId = BusinessId(3);

/// A signing key and its JWK.
struct Key {
    kid: String,
    alg: Algorithm,
    encoding: EncodingKey,
    jwk: Value,
    public_pem: String,
}

impl Key {
    fn es256(kid: &str) -> Self {
        use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng).unwrap();
        let raw = pair.public_key().as_ref().to_vec();
        let jwk = json!({"kty": "EC", "crv": "P-256", "kid": kid, "use": "sig",
            "x": B64Url::encode(&raw[1..33]), "y": B64Url::encode(&raw[33..65])});
        Self {
            kid: kid.into(),
            alg: Algorithm::ES256,
            encoding: EncodingKey::from_ec_der(pkcs8.as_ref()),
            jwk,
            public_pem: B64Url::encode(&raw),
        }
    }

    fn rs256(kid: &str) -> Self {
        use rsa::pkcs1::EncodeRsaPrivateKey;
        use rsa::pkcs8::EncodePublicKey;
        use rsa::Generate;
        let private = rsa::PrivateKey::generate();
        let spki = private.to_public_key().to_public_key_der().unwrap();
        let (n, e) = Self::rsa_components(spki.as_bytes());
        let der = private.to_pkcs1_der().unwrap();
        let jwk = json!({"kty": "RSA", "kid": kid, "alg": "RS256", "n": B64Url::encode(&n), "e": B64Url::encode(&e)});
        Self {
            kid: kid.into(),
            alg: Algorithm::RS256,
            encoding: EncodingKey::from_rsa_der(der.as_bytes()),
            jwk,
            public_pem: pem::encode(&pem::Pem::new("PUBLIC KEY", spki.as_bytes().to_vec())),
        }
    }

    /// `n` and `e` from an RSA SubjectPublicKeyInfo.
    fn rsa_components(spki: &[u8]) -> (Vec<u8>, Vec<u8>) {
        use simple_asn1::ASN1Block;
        let blocks = simple_asn1::from_der(spki).unwrap();
        let ASN1Block::Sequence(_, parts) = &blocks[0] else { panic!("spki") };
        let ASN1Block::BitString(_, _, bits) = &parts[1] else { panic!("bits") };
        let inner = simple_asn1::from_der(bits).unwrap();
        let ASN1Block::Sequence(_, ne) = &inner[0] else { panic!("rsa key") };
        let int = |b: &ASN1Block| match b {
            ASN1Block::Integer(_, i) => {
                let bytes = i.to_signed_bytes_be();
                bytes.iter().skip_while(|b| **b == 0).copied().collect::<Vec<u8>>()
            }
            _ => panic!("integer"),
        };
        (int(&ne[0]), int(&ne[1]))
    }

    fn token(&self, claims: &Value) -> String {
        let mut header = Header::new(self.alg);
        header.kid = Some(self.kid.clone());
        jsonwebtoken::encode(&header, claims, &self.encoding).unwrap()
    }
}

/// The test provider's endpoints, answered in process.
struct TestProvider {
    keys: Mutex<Vec<Value>>,
    id_token: Mutex<String>,
    jwks_fetches: Mutex<u32>,
    forms: Mutex<Vec<Vec<(String, String)>>>,
}

impl TestProvider {
    fn new(keys: &[&Key]) -> Self {
        Self {
            keys: Mutex::new(keys.iter().map(|k| k.jwk.clone()).collect()),
            id_token: Mutex::default(),
            jwks_fetches: Mutex::new(0),
            forms: Mutex::default(),
        }
    }

    fn ok(v: Value) -> IdpResponse {
        IdpResponse { status: 200, body: v.to_string().into_bytes() }
    }
}

impl IdpHttp for TestProvider {
    async fn get<'a>(&'a self, url: &'a str) -> Result<IdpResponse, String> {
        match url {
            "https://idp.test/.well-known/openid-configuration" => Ok(Self::ok(json!({
                "issuer": ISSUER,
                "authorization_endpoint": "https://idp.test/authorize",
                "token_endpoint": "https://idp.test/token",
                "jwks_uri": "https://idp.test/jwks",
            }))),
            "https://idp.test/jwks" => {
                *self.jwks_fetches.lock().unwrap() += 1;
                Ok(Self::ok(json!({ "keys": *self.keys.lock().unwrap() })))
            }
            _ => Ok(IdpResponse { status: 404, body: Vec::new() }),
        }
    }

    async fn post_form<'a>(&'a self, url: &'a str, form: &'a [(String, String)]) -> Result<IdpResponse, String> {
        assert_eq!(url, "https://idp.test/token");
        self.forms.lock().unwrap().push(form.to_vec());
        Ok(Self::ok(json!({ "id_token": *self.id_token.lock().unwrap(), "token_type": "Bearer" })))
    }
}

fn provider() -> OidcProvider {
    OidcProvider {
        business: BIZ,
        issuer: ISSUER.into(),
        client_id: CLIENT.into(),
        client_secret: None,
        subject_claim: "sub".into(),
        created_at: 0,
        updated_at: 0,
    }
}

fn claims(nonce: &str) -> Value {
    json!({ "iss": ISSUER, "aud": CLIENT, "sub": "user-1", "exp": NOW + 600, "iat": NOW, "nonce": nonce,
            "email": "mona@idp.test", "name": "Mona" })
}

async fn check(client: &OidcClient<TestProvider>, token: &str) -> Result<String, OidcError> {
    let d = client.discover(ISSUER, NOW).await?;
    client.verify(&provider(), &d, token, NOW).await.map(|c| c.subject)
}

#[tokio::test]
async fn good_tokens_verify_with_es256_and_rs256() {
    let (ec, rsa) = (Key::es256("ec1"), Key::rs256("rsa1"));
    let client = OidcClient::new(TestProvider::new(&[&ec, &rsa]));
    for key in [&ec, &rsa] {
        let d = client.discover(ISSUER, NOW).await.unwrap();
        let c = client.verify(&provider(), &d, &key.token(&claims("n1")), NOW).await.unwrap();
        assert_eq!(c.subject, "user-1");
        assert_eq!(c.link_id, "user-1");
        assert_eq!(c.nonce.as_deref(), Some("n1"));
        assert_eq!(c.email.as_deref(), Some("mona@idp.test"));
    }
    assert_eq!(*client.http.jwks_fetches.lock().unwrap(), 1, "the key set is cached");
}

#[tokio::test]
async fn claim_checks() {
    let key = Key::es256("ec1");
    let client = OidcClient::new(TestProvider::new(&[&key]));
    let with = |f: &dyn Fn(&mut Value)| {
        let mut c = claims("n1");
        f(&mut c);
        key.token(&c)
    };
    let expired = with(&|c| c["exp"] = json!(NOW - 61));
    assert!(matches!(check(&client, &expired).await, Err(OidcError::Token(m)) if m == "token expired"));
    let within_skew = with(&|c| c["exp"] = json!(NOW - 30));
    assert!(check(&client, &within_skew).await.is_ok());
    let wrong_aud = with(&|c| c["aud"] = json!("someone-else"));
    assert!(check(&client, &wrong_aud).await.is_err());
    let many_aud = with(&|c| c["aud"] = json!([CLIENT, "other"]));
    assert!(check(&client, &many_aud).await.is_err(), "several audiences need azp");
    let many_aud_azp = with(&|c| {
        c["aud"] = json!([CLIENT, "other"]);
        c["azp"] = json!(CLIENT);
    });
    assert!(check(&client, &many_aud_azp).await.is_ok());
    let wrong_iss = with(&|c| c["iss"] = json!("https://evil.test"));
    assert!(check(&client, &wrong_iss).await.is_err());
    let future = with(&|c| c["iat"] = json!(NOW + 600));
    assert!(check(&client, &future).await.is_err());
    let not_yet = with(&|c| c["nbf"] = json!(NOW + 600));
    assert!(check(&client, &not_yet).await.is_err());
    let no_sub = with(&|c| {
        c.as_object_mut().unwrap().remove("sub");
    });
    assert!(check(&client, &no_sub).await.is_err());
    // Signed by a key the provider does not publish.
    let stranger = Key::es256("ec1");
    assert!(check(&client, &stranger.token(&claims("n1"))).await.is_err());
    // A changed payload breaks the signature.
    let token = key.token(&claims("n1"));
    let mut parts: Vec<&str> = token.split('.').collect();
    let forged = B64Url::encode(serde_json::to_string(&with_sub("admin")).unwrap().as_bytes());
    parts[1] = &forged;
    assert!(check(&client, &parts.join(".")).await.is_err());
}

fn with_sub(sub: &str) -> Value {
    let mut c = claims("n1");
    c["sub"] = json!(sub);
    c
}

#[tokio::test]
async fn alg_none_and_hmac_confusion_are_refused() {
    let rsa = Key::rs256("rsa1");
    let client = OidcClient::new(TestProvider::new(&[&rsa]));
    let payload = B64Url::encode(claims("n1").to_string().as_bytes());
    for header in [json!({"alg": "none", "kid": "rsa1"}), json!({"alg": "None"}), json!({"alg": "nOnE", "typ": "JWT"})] {
        let unsigned = format!("{}.{payload}.", B64Url::encode(header.to_string().as_bytes()));
        assert!(check(&client, &unsigned).await.is_err());
    }
    // HS256 with the provider's public key as the HMAC secret.
    let mut header = Header::new(Algorithm::HS256);
    header.kid = Some("rsa1".into());
    for secret in [rsa.public_pem.as_bytes(), rsa.jwk["n"].as_str().unwrap().as_bytes()] {
        let forged = jsonwebtoken::encode(&header, &claims("n1"), &EncodingKey::from_secret(secret)).unwrap();
        assert!(matches!(IdTokenVerifier::header(&forged), Err(OidcError::Token(_))));
        assert!(check(&client, &forged).await.is_err());
    }
    // An EC token naming the RSA key id: the key type must match.
    let ec = Key::es256("rsa1");
    assert!(check(&client, &ec.token(&claims("n1"))).await.is_err());
}

#[tokio::test]
async fn rotated_keys_are_refetched_but_not_on_every_unknown_kid() {
    let old = Key::es256("k1");
    let client = OidcClient::new(TestProvider::new(&[&old]));
    assert!(check(&client, &old.token(&claims("n1"))).await.is_ok());
    let new = Key::es256("k2");
    *client.http.keys.lock().unwrap() = vec![new.jwk.clone()];
    // Within the refetch interval the cached set is used: refused.
    assert!(check(&client, &new.token(&claims("n1"))).await.is_err());
    assert_eq!(*client.http.jwks_fetches.lock().unwrap(), 1);
    // Later, an unknown kid triggers one refetch.
    let d = client.discover(ISSUER, NOW).await.unwrap();
    assert!(client.verify(&provider(), &d, &new.token(&claims("n1")), NOW + 301).await.is_ok());
    assert_eq!(*client.http.jwks_fetches.lock().unwrap(), 2);
    assert!(Jwks::parse(br#"{"keys":[{"kty":"oct","k":"c2VjcmV0"}]}"#).unwrap().keys.is_empty(), "symmetric keys are ignored");
}

#[tokio::test]
async fn the_code_flow_binds_state_nonce_and_pkce() {
    let key = Key::es256("k1");
    let client = OidcClient::new(TestProvider::new(&[&key]));
    let login = SsoLogin::new(MemLoginStateStore::default());
    let target = ProviderTarget::Business(BIZ);
    let redirect = "https://gitvault.test/auth/oidc/callback";

    let start = login.begin_oidc(target, Some("/enterprises/big".into()), NOW).await.unwrap();
    let d = client.discover(ISSUER, NOW).await.unwrap();
    let url = OidcClient::<TestProvider>::authorize_url(&d, &provider(), &start, redirect);
    assert!(url.starts_with("https://idp.test/authorize?response_type=code&response_mode=form_post"));
    assert!(url.contains(&format!("code_challenge={}", start.code_challenge)));
    assert!(url.contains("code_challenge_method=S256"));

    // The IdP returns state and a code; the browser cookie came along.
    *client.http.id_token.lock().unwrap() = key.token(&claims(&start.nonce));
    let pending = login.take_oidc(&start.state, &start.browser_cookie, NOW).await.unwrap().unwrap();
    assert_eq!(pending.target, target);
    let verifier = pending.code_verifier.clone();
    let claims_ok = client.redeem(&provider(), Some("s3cret"), "code-1", &verifier, redirect, NOW).await.unwrap();
    let done = login.finish_oidc(pending, claims_ok.nonce.as_deref(), claims_ok.expires_at).unwrap();
    assert_eq!(done.return_to.as_deref(), Some("/enterprises/big"));
    let form = client.http.forms.lock().unwrap()[0].clone();
    assert!(form.contains(&("code_verifier".into(), verifier)));
    assert!(form.contains(&("grant_type".into(), "authorization_code".into())));
    assert!(form.contains(&("client_secret".into(), "s3cret".into())));

    // A token minted for another sign-in (wrong nonce).
    let start = login.begin_oidc(target, None, NOW).await.unwrap();
    let other = client.verify(&provider(), &d, &key.token(&claims("someone-elses-nonce")), NOW).await.unwrap();
    let pending = login.take_oidc(&start.state, &start.browser_cookie, NOW).await.unwrap().unwrap();
    assert_eq!(login.finish_oidc(pending, other.nonce.as_deref(), NOW), Err(SsoLoginError::WrongNonce));
}
