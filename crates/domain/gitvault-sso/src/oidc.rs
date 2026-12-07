//! OpenID Connect sign-in for enterprises (legacy `lib/oidc/*` and
//! `Business::OIDCProvider`, which support Entra ID only, with a client
//! certificate; here any OpenID provider with discovery, a client id and a
//! client secret).
//!
//! - [`OidcProvider`]: the enterprise's settings; the client secret is
//!   stored sealed by the deployment's keyring ([`OidcSecrets`]).
//! - [`Discovery`]: the provider's `.well-known/openid-configuration`; its
//!   `issuer` must equal the configured one.
//! - [`Jwks`]: signing keys, cached per issuer for an hour and refetched
//!   (at most every five minutes) when a token names an unknown key.
//! - [`IdTokenVerifier`]: the ID token checks: signature with an
//!   allow-listed asymmetric algorithm (RS256/384/512, PS256/384/512,
//!   ES256/384; never `none` or an HMAC algorithm), a key whose type and
//!   curve match the algorithm, `iss`, `aud` (and `azp` with several
//!   audiences), `exp`, `iat`, `nbf` with a minute of skew, and a subject.
//!   The `nonce` is checked by [`crate::login::SsoLogin::finish_oidc`].
//! - [`OidcClient`]: discovery, the authorization URL (code flow with PKCE
//!   S256, `form_post`), and the code exchange, over the [`IdpHttp`] port.
//!
//! The crate is `jsonwebtoken` (pure Rust over `ring`, maintained, already
//! used for app JWTs); it refuses `alg: none` by construction and keys
//! carry their algorithm family, so an RSA key never verifies an HMAC.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use gitvault_core::StorageError;
use gitvault_secrets::{SecretCodec, SecretField};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde_json::{Map, Value};

use crate::ids::BusinessId;
use crate::login::OidcStart;

/// An enterprise's OpenID Connect settings.
#[derive(Clone, PartialEq, Eq)]
pub struct OidcProvider {
    /// The enterprise.
    pub business: BusinessId,
    /// The issuer URL; discovery is `<issuer>/.well-known/openid-configuration`.
    pub issuer: String,
    /// The client id (the ID token's audience).
    pub client_id: String,
    /// The client secret, sealed by [`OidcSecrets`]; `None` for a public
    /// client (PKCE only).
    pub client_secret: Option<Vec<u8>>,
    /// The claim identities are linked by (legacy `oid`; `sub` by default).
    pub subject_claim: String,
    /// Unix seconds.
    pub created_at: i64,
    /// Unix seconds.
    pub updated_at: i64,
}

impl std::fmt::Debug for OidcProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OidcProvider")
            .field("business", &self.business)
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "[SEALED]"))
            .field("subject_claim", &self.subject_claim)
            .finish_non_exhaustive()
    }
}

/// Seals and opens OIDC client secrets with the deployment's keyring.
pub struct OidcSecrets;

impl OidcSecrets {
    /// The stored column.
    pub const COLUMN: &'static str = "business_oidc_providers.client_secret";

    /// Seals a client secret for an enterprise.
    ///
    /// # Parameters:
    /// - `codec`: the keyring codec.
    /// - `business`: the enterprise (bound to the ciphertext).
    /// - `secret`: the plaintext.
    ///
    /// # Returns
    /// The bytes to store.
    ///
    /// # Errors
    /// When the codec fails.
    pub fn seal<C: SecretCodec + ?Sized>(codec: &C, business: BusinessId, secret: &str) -> Result<Vec<u8>, StorageError> {
        codec.encode(SecretField::new(Self::COLUMN, &business.0.to_string()), secret)
    }

    /// Opens a sealed client secret.
    ///
    /// # Parameters:
    /// - `codec`: the keyring codec.
    /// - `business`: the enterprise.
    /// - `sealed`: the stored bytes.
    ///
    /// # Returns
    /// The plaintext.
    ///
    /// # Errors
    /// When the bytes do not decrypt for this enterprise.
    pub fn open<C: SecretCodec + ?Sized>(codec: &C, business: BusinessId, sealed: &[u8]) -> Result<String, StorageError> {
        codec.decode(SecretField::new(Self::COLUMN, &business.0.to_string()), sealed)
    }
}

/// OIDC provider settings storage.
pub trait OidcProviderStore: Send + Sync {
    /// The enterprise's provider.
    ///
    /// # Parameters:
    /// - `business`: the enterprise.
    ///
    /// # Returns
    /// The provider, if configured.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn oidc_provider(&self, business: BusinessId) -> impl Future<Output = Result<Option<OidcProvider>, StorageError>> + Send + '_;

    /// Inserts or replaces the enterprise's provider.
    ///
    /// # Parameters:
    /// - `provider`: the provider.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn save_oidc_provider(&self, provider: OidcProvider) -> impl Future<Output = Result<(), StorageError>> + Send + '_;

    /// Removes the enterprise's provider.
    ///
    /// # Parameters:
    /// - `business`: the enterprise.
    ///
    /// # Returns
    /// `true` when one was removed.
    ///
    /// # Errors
    /// When the store is unavailable.
    fn delete_oidc_provider(&self, business: BusinessId) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

/// [`OidcProviderStore`] in memory.
#[derive(Default)]
pub struct MemOidcProviders {
    inner: Mutex<HashMap<BusinessId, OidcProvider>>,
}

impl OidcProviderStore for MemOidcProviders {
    async fn oidc_provider(&self, business: BusinessId) -> Result<Option<OidcProvider>, StorageError> {
        Ok(self.inner.lock().map_err(|_| StorageError::Unavailable)?.get(&business).cloned())
    }

    async fn save_oidc_provider(&self, provider: OidcProvider) -> Result<(), StorageError> {
        self.inner.lock().map_err(|_| StorageError::Unavailable)?.insert(provider.business, provider);
        Ok(())
    }

    async fn delete_oidc_provider(&self, business: BusinessId) -> Result<bool, StorageError> {
        Ok(self.inner.lock().map_err(|_| StorageError::Unavailable)?.remove(&business).is_some())
    }
}

/// An HTTP answer from the identity provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdpResponse {
    /// The status code.
    pub status: u16,
    /// The body (capped by the adapter).
    pub body: Vec<u8>,
}

/// Outbound HTTP to identity providers. Adapters refuse private and
/// loopback addresses (except in development) and plain HTTP (except in
/// development), follow no redirects, and cap time and size.
pub trait IdpHttp: Send + Sync {
    /// GETs a JSON document.
    ///
    /// # Parameters:
    /// - `url`: the URL.
    ///
    /// # Returns
    /// The answer.
    ///
    /// # Errors
    /// When the URL is refused or the exchange fails.
    fn get<'a>(&'a self, url: &'a str) -> impl Future<Output = Result<IdpResponse, String>> + Send + 'a;

    /// POSTs a form (`application/x-www-form-urlencoded`).
    ///
    /// # Parameters:
    /// - `url`: the URL.
    /// - `form`: the fields.
    ///
    /// # Returns
    /// The answer.
    ///
    /// # Errors
    /// When the URL is refused or the exchange fails.
    fn post_form<'a>(&'a self, url: &'a str, form: &'a [(String, String)]) -> impl Future<Output = Result<IdpResponse, String>> + Send + 'a;
}

/// Why an OIDC step failed. The user sees one message; these are for logs
/// and administrators.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OidcError {
    /// The provider could not be reached or answered with an error.
    Http(String),
    /// The discovery document or JWKS is unusable.
    Discovery(String),
    /// The code exchange failed.
    Exchange(String),
    /// The ID token did not check out.
    Token(String),
}

/// The fields of a discovery document this client uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    /// `issuer`.
    pub issuer: String,
    /// `authorization_endpoint`.
    pub authorization_endpoint: String,
    /// `token_endpoint`.
    pub token_endpoint: String,
    /// `jwks_uri`.
    pub jwks_uri: String,
}

impl Discovery {
    /// The discovery URL of an issuer.
    ///
    /// # Parameters:
    /// - `issuer`: the issuer URL.
    ///
    /// # Returns
    /// `<issuer>/.well-known/openid-configuration`.
    pub fn url(issuer: &str) -> String {
        format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/'))
    }

    /// Parses a discovery document for an issuer.
    ///
    /// # Parameters:
    /// - `issuer`: the configured issuer.
    /// - `body`: the document.
    ///
    /// # Returns
    /// The endpoints.
    ///
    /// # Errors
    /// When the JSON lacks an endpoint or names another issuer.
    pub fn parse(issuer: &str, body: &[u8]) -> Result<Self, OidcError> {
        let v: Value = serde_json::from_slice(body).map_err(|_| OidcError::Discovery("discovery is not JSON".into()))?;
        let field = |k: &str| {
            v.get(k).and_then(Value::as_str).map(str::to_owned).ok_or_else(|| OidcError::Discovery(format!("discovery has no {k}")))
        };
        let d = Self {
            issuer: field("issuer")?,
            authorization_endpoint: field("authorization_endpoint")?,
            token_endpoint: field("token_endpoint")?,
            jwks_uri: field("jwks_uri")?,
        };
        if d.issuer != issuer {
            return Err(OidcError::Discovery("discovery names another issuer".into()));
        }
        Ok(d)
    }
}

/// One signing key from a JWKS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jwk {
    /// `kid`.
    pub kid: Option<String>,
    /// `kty`: `RSA` or `EC`.
    pub kty: String,
    /// `alg`, when the provider pins one.
    pub alg: Option<String>,
    /// `crv` for EC keys.
    pub crv: Option<String>,
    /// RSA modulus and exponent, or EC x and y (base64url).
    pub params: (String, String),
}

/// A provider's signing keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Jwks {
    /// Keys usable for signatures (`use` absent or `sig`).
    pub keys: Vec<Jwk>,
}

impl Jwks {
    /// Parses a JWKS, keeping RSA and EC signature keys.
    ///
    /// # Parameters:
    /// - `body`: the JSON.
    ///
    /// # Returns
    /// The keys.
    ///
    /// # Errors
    /// When it is not a JWKS.
    pub fn parse(body: &[u8]) -> Result<Self, OidcError> {
        let v: Value = serde_json::from_slice(body).map_err(|_| OidcError::Discovery("JWKS is not JSON".into()))?;
        let list = v.get("keys").and_then(Value::as_array).ok_or_else(|| OidcError::Discovery("JWKS has no keys".into()))?;
        let s = |k: &Value, f: &str| k.get(f).and_then(Value::as_str).map(str::to_owned);
        let keys = list
            .iter()
            .filter(|k| s(k, "use").is_none_or(|u| u == "sig"))
            .filter_map(|k| {
                let kty = s(k, "kty")?;
                let params = match kty.as_str() {
                    "RSA" => (s(k, "n")?, s(k, "e")?),
                    "EC" => (s(k, "x")?, s(k, "y")?),
                    _ => return None,
                };
                Some(Jwk { kid: s(k, "kid"), kty, alg: s(k, "alg"), crv: s(k, "crv"), params })
            })
            .collect();
        Ok(Self { keys })
    }

    /// The key for a token header: by `kid`, or the only key of the right
    /// type when the token names none.
    fn find(&self, kid: Option<&str>, alg: Algorithm) -> Option<&Jwk> {
        let fits = |k: &&Jwk| IdTokenVerifier::key_fits(k, alg);
        match kid {
            Some(id) => self.keys.iter().filter(fits).find(|k| k.kid.as_deref() == Some(id)),
            None => {
                let mut it = self.keys.iter().filter(fits);
                match (it.next(), it.next()) {
                    (Some(k), None) => Some(k),
                    _ => None,
                }
            }
        }
    }
}

/// The verified claims of an ID token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdTokenClaims {
    /// `sub`.
    pub subject: String,
    /// The provider's linking claim (`subject_claim`), as text.
    pub link_id: String,
    /// `nonce`, for [`crate::login::SsoLogin::finish_oidc`].
    pub nonce: Option<String>,
    /// `exp`, Unix seconds.
    pub expires_at: i64,
    /// `email`, when sent.
    pub email: Option<String>,
    /// `name`, when sent.
    pub name: Option<String>,
}

/// ID token verification.
pub struct IdTokenVerifier {
    /// Allowed clock difference in seconds.
    pub skew: i64,
}

impl Default for IdTokenVerifier {
    fn default() -> Self {
        Self { skew: 60 }
    }
}

impl IdTokenVerifier {
    /// The accepted algorithms: asymmetric only.
    pub const ALGORITHMS: [Algorithm; 8] = [
        Algorithm::RS256,
        Algorithm::RS384,
        Algorithm::RS512,
        Algorithm::PS256,
        Algorithm::PS384,
        Algorithm::PS512,
        Algorithm::ES256,
        Algorithm::ES384,
    ];

    fn key_fits(k: &Jwk, alg: Algorithm) -> bool {
        let name = format!("{alg:?}");
        if k.alg.as_deref().is_some_and(|a| a != name) {
            return false;
        }
        match alg {
            Algorithm::RS256 | Algorithm::RS384 | Algorithm::RS512 | Algorithm::PS256 | Algorithm::PS384 | Algorithm::PS512 => {
                k.kty == "RSA"
            }
            Algorithm::ES256 => k.kty == "EC" && k.crv.as_deref() == Some("P-256"),
            Algorithm::ES384 => k.kty == "EC" && k.crv.as_deref() == Some("P-384"),
            _ => false,
        }
    }

    /// The token's header algorithm and key id, read before choosing keys.
    ///
    /// # Parameters:
    /// - `token`: the compact JWT.
    ///
    /// # Returns
    /// The algorithm and `kid`.
    ///
    /// # Errors
    /// When the header is unreadable or the algorithm is not allowed
    /// (`none` and HMAC algorithms never are).
    pub fn header(token: &str) -> Result<(Algorithm, Option<String>), OidcError> {
        // `none` is not an `Algorithm`, so it fails here.
        let header = jsonwebtoken::decode_header(token).map_err(|_| OidcError::Token("unreadable or unsupported token header".into()))?;
        if !Self::ALGORITHMS.contains(&header.alg) {
            return Err(OidcError::Token(format!("algorithm {:?} is not allowed", header.alg)));
        }
        Ok((header.alg, header.kid))
    }

    /// Whether the JWKS has a key for this token (else refetch it).
    ///
    /// # Parameters:
    /// - `jwks`: the keys.
    /// - `token`: the compact JWT.
    ///
    /// # Returns
    /// `true` when a matching key exists.
    pub fn has_key(jwks: &Jwks, token: &str) -> bool {
        Self::header(token).is_ok_and(|(alg, kid)| jwks.find(kid.as_deref(), alg).is_some())
    }

    /// Verifies an ID token.
    ///
    /// # Parameters:
    /// - `provider`: the enterprise's provider (issuer, client id, linking
    ///   claim).
    /// - `jwks`: the provider's keys.
    /// - `token`: the compact JWT.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The claims.
    ///
    /// # Errors
    /// When any check fails.
    pub fn verify(&self, provider: &OidcProvider, jwks: &Jwks, token: &str, now: i64) -> Result<IdTokenClaims, OidcError> {
        let bad = |m: &str| OidcError::Token(m.to_owned());
        let (alg, kid) = Self::header(token)?;
        let jwk = jwks.find(kid.as_deref(), alg).ok_or_else(|| bad("no matching signing key"))?;
        let key = match jwk.kty.as_str() {
            "RSA" => DecodingKey::from_rsa_components(&jwk.params.0, &jwk.params.1),
            _ => DecodingKey::from_ec_components(&jwk.params.0, &jwk.params.1),
        }
        .map_err(|_| bad("unusable signing key"))?;
        let mut validation = Validation::new(alg);
        validation.algorithms = vec![alg];
        validation.set_issuer(&[provider.issuer.as_str()]);
        validation.set_audience(&[provider.client_id.as_str()]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        // Times are checked below against `now`.
        validation.validate_exp = false;
        validation.validate_nbf = false;
        let data = jsonwebtoken::decode::<Map<String, Value>>(token, &key, &validation)
            .map_err(|e| OidcError::Token(format!("token rejected: {:?}", e.kind())))?;
        let c = data.claims;
        let int = |k: &str| c.get(k).and_then(Value::as_i64);
        let text = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_owned);

        if text("iss").as_deref() != Some(provider.issuer.as_str()) {
            return Err(bad("wrong issuer"));
        }
        let auds: Vec<&str> = match c.get("aud") {
            Some(Value::String(s)) => vec![s.as_str()],
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        if !auds.contains(&provider.client_id.as_str()) {
            return Err(bad("wrong audience"));
        }
        if auds.len() > 1 && text("azp").as_deref() != Some(provider.client_id.as_str()) {
            return Err(bad("wrong authorized party"));
        }
        let exp = int("exp").ok_or_else(|| bad("no expiry"))?;
        if now - self.skew >= exp {
            return Err(bad("token expired"));
        }
        let iat = int("iat").ok_or_else(|| bad("no issue time"))?;
        if iat > now + self.skew {
            return Err(bad("token issued in the future"));
        }
        if int("nbf").is_some_and(|nbf| nbf > now + self.skew) {
            return Err(bad("token not yet valid"));
        }
        let subject = text("sub").filter(|s| !s.is_empty()).ok_or_else(|| bad("no subject"))?;
        let link_id = match c.get(&provider.subject_claim) {
            Some(Value::String(s)) if !s.is_empty() => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => return Err(bad("no linking claim")),
        };
        Ok(IdTokenClaims { subject, link_id, nonce: text("nonce"), expires_at: exp, email: text("email"), name: text("name") })
    }
}

/// Cached discovery documents and key sets, per issuer.
#[derive(Default)]
struct Cache {
    discovery: HashMap<String, (Discovery, i64)>,
    jwks: HashMap<String, (Jwks, i64)>,
}

/// Discovery, authorization URLs, the code exchange and ID token checks.
pub struct OidcClient<H> {
    /// Outbound HTTP.
    pub http: H,
    /// ID token checks.
    pub verifier: IdTokenVerifier,
    /// How long discovery and JWKS answers are kept (seconds).
    pub cache_secs: i64,
    /// The least time between two JWKS fetches for an unknown key.
    pub refetch_secs: i64,
    cache: Mutex<Cache>,
}

impl<H: IdpHttp> OidcClient<H> {
    /// A client with an hour of caching and five minutes between refetches.
    ///
    /// # Parameters:
    /// - `http`: outbound HTTP.
    ///
    /// # Returns
    /// The client.
    pub fn new(http: H) -> Self {
        Self { http, verifier: IdTokenVerifier::default(), cache_secs: 3600, refetch_secs: 300, cache: Mutex::default() }
    }

    async fn get_ok(&self, url: &str) -> Result<Vec<u8>, OidcError> {
        let res = self.http.get(url).await.map_err(OidcError::Http)?;
        if res.status != 200 {
            return Err(OidcError::Http(format!("{url} answered {}", res.status)));
        }
        Ok(res.body)
    }

    /// The issuer's discovery document (cached).
    ///
    /// # Parameters:
    /// - `issuer`: the configured issuer.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The endpoints.
    ///
    /// # Errors
    /// When it cannot be fetched or does not match the issuer.
    pub async fn discover(&self, issuer: &str, now: i64) -> Result<Discovery, OidcError> {
        if let Some((d, at)) = self.cache.lock().ok().and_then(|c| c.discovery.get(issuer).cloned()) {
            if now - at < self.cache_secs {
                return Ok(d);
            }
        }
        let d = Discovery::parse(issuer, &self.get_ok(&Discovery::url(issuer)).await?)?;
        if let Ok(mut c) = self.cache.lock() {
            c.discovery.insert(issuer.to_owned(), (d.clone(), now));
        }
        Ok(d)
    }

    async fn jwks(&self, d: &Discovery, token: &str, now: i64) -> Result<Jwks, OidcError> {
        let cached = self.cache.lock().ok().and_then(|c| c.jwks.get(&d.issuer).cloned());
        if let Some((keys, at)) = &cached {
            let fresh = now - at < self.cache_secs;
            // An unknown key may be a rotation: refetch, but not too often.
            if fresh && (IdTokenVerifier::has_key(keys, token) || now - at < self.refetch_secs) {
                return Ok(keys.clone());
            }
        }
        let keys = Jwks::parse(&self.get_ok(&d.jwks_uri).await?)?;
        if let Ok(mut c) = self.cache.lock() {
            c.jwks.insert(d.issuer.clone(), (keys.clone(), now));
        }
        Ok(keys)
    }

    /// The authorization request URL (code flow, PKCE S256, `form_post`).
    ///
    /// # Parameters:
    /// - `d`: the discovery document.
    /// - `provider`: the enterprise's provider.
    /// - `start`: the state, nonce and PKCE challenge from
    ///   [`crate::login::SsoLogin::begin_oidc`].
    /// - `redirect_uri`: this deployment's callback (`/auth/oidc/callback`).
    ///
    /// # Returns
    /// The URL to send the browser to.
    pub fn authorize_url(d: &Discovery, provider: &OidcProvider, start: &OidcStart, redirect_uri: &str) -> String {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("response_type", "code")
            .append_pair("response_mode", "form_post")
            .append_pair("client_id", &provider.client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("scope", "openid profile email")
            .append_pair("state", &start.state)
            .append_pair("nonce", &start.nonce)
            .append_pair("code_challenge", &start.code_challenge)
            .append_pair("code_challenge_method", "S256")
            .finish();
        let sep = if d.authorization_endpoint.contains('?') { '&' } else { '?' };
        format!("{}{sep}{query}", d.authorization_endpoint)
    }

    /// Exchanges an authorization code and verifies the ID token.
    ///
    /// # Parameters:
    /// - `provider`: the enterprise's provider.
    /// - `client_secret`: the opened client secret, if any.
    /// - `code`: the returned code.
    /// - `code_verifier`: the PKCE verifier of the request.
    /// - `redirect_uri`: the callback used in the request.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The verified claims.
    ///
    /// # Errors
    /// When the exchange or any token check fails.
    pub async fn redeem(
        &self,
        provider: &OidcProvider,
        client_secret: Option<&str>,
        code: &str,
        code_verifier: &str,
        redirect_uri: &str,
        now: i64,
    ) -> Result<IdTokenClaims, OidcError> {
        let d = self.discover(&provider.issuer, now).await?;
        let mut form = vec![
            ("grant_type".to_owned(), "authorization_code".to_owned()),
            ("code".to_owned(), code.to_owned()),
            ("redirect_uri".to_owned(), redirect_uri.to_owned()),
            ("client_id".to_owned(), provider.client_id.clone()),
            ("code_verifier".to_owned(), code_verifier.to_owned()),
        ];
        if let Some(secret) = client_secret {
            form.push(("client_secret".to_owned(), secret.to_owned()));
        }
        let res = self.http.post_form(&d.token_endpoint, &form).await.map_err(OidcError::Http)?;
        if res.status != 200 {
            return Err(OidcError::Exchange(format!("token endpoint answered {}", res.status)));
        }
        let body: Value = serde_json::from_slice(&res.body).map_err(|_| OidcError::Exchange("token answer is not JSON".into()))?;
        let token = body.get("id_token").and_then(Value::as_str).ok_or_else(|| OidcError::Exchange("no id_token".into()))?;
        self.verify(provider, &d, token, now).await
    }

    /// Verifies an ID token with the provider's (cached) keys.
    ///
    /// # Parameters:
    /// - `provider`: the enterprise's provider.
    /// - `d`: its discovery document.
    /// - `token`: the compact JWT.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The verified claims.
    ///
    /// # Errors
    /// When the keys cannot be fetched or a check fails.
    pub async fn verify(&self, provider: &OidcProvider, d: &Discovery, token: &str, now: i64) -> Result<IdTokenClaims, OidcError> {
        IdTokenVerifier::header(token)?;
        let keys = self.jwks(d, token, now).await?;
        self.verifier.verify(provider, &keys, token, now)
    }
}

/// A base64url helper for callers that build JWKs (tests, the settings
/// page).
pub struct B64Url;

impl B64Url {
    /// Encodes bytes as unpadded base64url.
    ///
    /// # Parameters:
    /// - `bytes`: the input.
    ///
    /// # Returns
    /// The text.
    pub fn encode(bytes: &[u8]) -> String {
        URL_SAFE_NO_PAD.encode(bytes)
    }
}
