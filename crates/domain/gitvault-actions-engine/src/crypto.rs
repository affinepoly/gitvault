//! Randomness, identifiers, token hashing, URL signatures and the JSON Web
//! Token pieces the runner protocol and OIDC need, on `ring`.

use std::fmt;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{self, EcdsaKeyPair, KeyPair, RsaPublicKeyComponents};
use serde_json::{json, Value};

use crate::error::EngineError;

/// The system's secure random source.
pub struct Random;

impl Random {
    /// Fills a buffer with random bytes.
    ///
    /// # Parameters:
    /// - `buf`: the buffer.
    ///
    /// # Errors
    /// When the system has no randomness.
    pub fn fill(buf: &mut [u8]) -> Result<(), EngineError> {
        SystemRandom::new().fill(buf).map_err(|_| EngineError::Internal("no system randomness".into()))
    }

    /// A random token: `prefix` then 40 characters of base32 (200 bits).
    ///
    /// # Parameters:
    /// - `prefix`: a short fixed prefix naming the token kind.
    ///
    /// # Returns
    /// The token.
    ///
    /// # Errors
    /// When the system has no randomness.
    pub fn token(prefix: &str) -> Result<String, EngineError> {
        const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let mut raw = [0u8; 40];
        Self::fill(&mut raw)?;
        let mut out = String::with_capacity(prefix.len() + 40);
        out.push_str(prefix);
        out.extend(raw.iter().map(|b| ALPHABET[(b & 31) as usize] as char));
        Ok(out)
    }
}

/// A version 4 UUID in its hyphenated lower-case form, the identifier the
/// runner protocol uses for plans, jobs, steps, timelines and sessions.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Guid(String);

impl Guid {
    /// A new random identifier.
    ///
    /// # Returns
    /// The identifier.
    ///
    /// # Errors
    /// When the system has no randomness.
    pub fn random() -> Result<Self, EngineError> {
        let mut b = [0u8; 16];
        Random::fill(&mut b)?;
        b[6] = (b[6] & 0x0f) | 0x40;
        b[8] = (b[8] & 0x3f) | 0x80;
        Ok(Self::from_bytes(&b))
    }

    fn from_bytes(b: &[u8; 16]) -> Self {
        let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
        Guid(format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32]))
    }

    /// Reads an identifier sent by a client: 32 hexadecimal digits with or
    /// without the four hyphens, any case.
    ///
    /// # Parameters:
    /// - `s`: the text.
    ///
    /// # Returns
    /// The normalized identifier, or `None` when `s` is not one.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('{').trim_end_matches('}');
        let hex: String = s.chars().filter(|c| *c != '-').collect();
        if hex.len() != 32 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        if s.len() != 32 && s.len() != 36 {
            return None;
        }
        let mut b = [0u8; 16];
        for (i, chunk) in hex.as_bytes().chunks(2).enumerate() {
            b[i] = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
        }
        Some(Self::from_bytes(&b))
    }

    /// The nil identifier (all zeros).
    ///
    /// # Returns
    /// `00000000-0000-0000-0000-000000000000`.
    pub fn nil() -> Self {
        Self::from_bytes(&[0u8; 16])
    }

    /// The text form.
    ///
    /// # Returns
    /// The hyphenated identifier.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// SHA-256 digests of bearer tokens: only digests are stored.
pub struct TokenDigest;

impl TokenDigest {
    /// The hex SHA-256 of a token.
    ///
    /// # Parameters:
    /// - `token`: the raw token.
    ///
    /// # Returns
    /// 64 lower-case hex characters.
    pub fn of(token: &str) -> String {
        ring::digest::digest(&ring::digest::SHA256, token.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// HMAC-SHA256 signatures for the short-lived URLs the engine hands out
/// (log uploads and downloads).
pub struct UrlSigner {
    key: ring::hmac::Key,
}

impl UrlSigner {
    /// A signer with a random key (signatures do not survive a restart).
    ///
    /// # Returns
    /// The signer.
    ///
    /// # Errors
    /// When the system has no randomness.
    pub fn random() -> Result<Self, EngineError> {
        let mut k = [0u8; 32];
        Random::fill(&mut k)?;
        Ok(Self::with_key(&k))
    }

    /// A signer with a given key.
    ///
    /// # Parameters:
    /// - `key`: at least 32 secret bytes.
    ///
    /// # Returns
    /// The signer.
    pub fn with_key(key: &[u8]) -> Self {
        Self { key: ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key) }
    }

    /// Signs a message.
    ///
    /// # Parameters:
    /// - `message`: what the signature covers.
    ///
    /// # Returns
    /// The base64url signature.
    pub fn sign(&self, message: &str) -> String {
        URL_SAFE_NO_PAD.encode(ring::hmac::sign(&self.key, message.as_bytes()).as_ref())
    }

    /// Checks a signature in constant time.
    ///
    /// # Parameters:
    /// - `message`: what the signature should cover.
    /// - `signature`: the base64url signature from the URL.
    ///
    /// # Returns
    /// Whether it is valid.
    pub fn verify(&self, message: &str, signature: &str) -> bool {
        let Ok(sig) = URL_SAFE_NO_PAD.decode(signature) else { return false };
        ring::hmac::verify(&self.key, message.as_bytes(), &sig).is_ok()
    }
}

/// A runner's RSA public key, as the runner sends it at registration (the
/// .NET `RSAKeyValue` XML: base64 `Modulus` and `Exponent`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerPublicKey {
    n: Vec<u8>,
    e: Vec<u8>,
}

impl RunnerPublicKey {
    /// The largest XML document accepted.
    const MAX_XML: usize = 4096;

    /// Reads the XML key.
    ///
    /// # Parameters:
    /// - `xml`: `<RSAKeyValue><Modulus>..</Modulus><Exponent>..</Exponent></RSAKeyValue>`.
    ///
    /// # Returns
    /// The key.
    ///
    /// # Errors
    /// When the document is malformed or the modulus is shorter than 2048
    /// or longer than 8192 bits.
    pub fn from_xml(xml: &str) -> Result<Self, EngineError> {
        if xml.len() > Self::MAX_XML {
            return Err(EngineError::invalid("public key too large"));
        }
        let field = |name: &str| -> Result<Vec<u8>, EngineError> {
            let open = format!("<{name}>");
            let close = format!("</{name}>");
            let start = xml.find(&open).ok_or_else(|| EngineError::invalid("malformed public key"))? + open.len();
            let end = xml[start..].find(&close).ok_or_else(|| EngineError::invalid("malformed public key"))? + start;
            STANDARD.decode(xml[start..end].trim()).map_err(|_| EngineError::invalid("malformed public key"))
        };
        if !xml.trim_start().starts_with("<RSAKeyValue>") || !xml.trim_end().ends_with("</RSAKeyValue>") {
            return Err(EngineError::invalid("malformed public key"));
        }
        let key = Self { n: field("Modulus")?, e: field("Exponent")? };
        let bits = key.n.iter().skip_while(|b| **b == 0).count() * 8;
        if !(2048..=8192).contains(&bits) || key.e.is_empty() || key.e.len() > 4 {
            return Err(EngineError::invalid("unsupported public key"));
        }
        Ok(key)
    }

    /// The XML form, for storage.
    ///
    /// # Returns
    /// The `RSAKeyValue` document.
    pub fn to_xml(&self) -> String {
        format!("<RSAKeyValue><Modulus>{}</Modulus><Exponent>{}</Exponent></RSAKeyValue>", STANDARD.encode(&self.n), STANDARD.encode(&self.e))
    }

    /// Verifies a JWS signature made with this key.
    ///
    /// # Parameters:
    /// - `alg`: the JWS algorithm, `RS256` or `PS256` (the runner signs with
    ///   PS256 by default).
    /// - `signed`: `header.payload`.
    /// - `sig`: the raw signature.
    ///
    /// # Returns
    /// Whether the signature is valid.
    pub fn verify(&self, alg: &str, signed: &[u8], sig: &[u8]) -> bool {
        let params: &signature::RsaParameters = match alg {
            "RS256" => &signature::RSA_PKCS1_2048_8192_SHA256,
            "PS256" => &signature::RSA_PSS_2048_8192_SHA256,
            _ => return false,
        };
        RsaPublicKeyComponents { n: &self.n, e: &self.e }.verify(params, signed, sig).is_ok()
    }
}

/// A compact JWS split into its parts.
pub struct Jws {
    /// The decoded header.
    pub header: Value,
    /// The decoded claims.
    pub claims: Value,
    /// `header.payload` as sent (what the signature covers).
    pub signed: String,
    /// The raw signature.
    pub signature: Vec<u8>,
}

impl Jws {
    /// The longest token accepted.
    const MAX_LEN: usize = 16 * 1024;

    /// Splits and decodes a compact JWS without checking the signature.
    ///
    /// # Parameters:
    /// - `token`: `header.payload.signature`.
    ///
    /// # Returns
    /// The parts.
    ///
    /// # Errors
    /// When the token is not a well-formed JWS with JSON object parts.
    pub fn decode(token: &str) -> Result<Self, EngineError> {
        let bad = || EngineError::Unauthorized;
        if token.len() > Self::MAX_LEN {
            return Err(bad());
        }
        let mut it = token.split('.');
        let (Some(h), Some(p), Some(s), None) = (it.next(), it.next(), it.next(), it.next()) else { return Err(bad()) };
        let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(h).map_err(|_| bad())?).map_err(|_| bad())?;
        let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(p).map_err(|_| bad())?).map_err(|_| bad())?;
        if !header.is_object() || !claims.is_object() {
            return Err(bad());
        }
        let signature = URL_SAFE_NO_PAD.decode(s).map_err(|_| bad())?;
        Ok(Self { header, claims, signed: format!("{h}.{p}"), signature })
    }
}

/// An ECDSA P-256 key that signs JWTs with ES256 (the OIDC ID tokens).
pub struct Es256Key {
    pair: EcdsaKeyPair,
    kid: String,
}

impl Es256Key {
    /// Generates a new key in PKCS#8 form.
    ///
    /// # Returns
    /// The PKCS#8 document.
    ///
    /// # Errors
    /// When the system has no randomness.
    pub fn generate_pkcs8() -> Result<Vec<u8>, EngineError> {
        EcdsaKeyPair::generate_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
            .map(|d| d.as_ref().to_vec())
            .map_err(|_| EngineError::Internal("cannot generate a signing key".into()))
    }

    /// Loads a key.
    ///
    /// # Parameters:
    /// - `pkcs8`: the PKCS#8 document from [`Self::generate_pkcs8`].
    ///
    /// # Returns
    /// The key, with a key id derived from its public key.
    ///
    /// # Errors
    /// When the document is not a P-256 key.
    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, EngineError> {
        let pair = EcdsaKeyPair::from_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8, &SystemRandom::new())
            .map_err(|_| EngineError::Internal("invalid signing key".into()))?;
        let digest = ring::digest::digest(&ring::digest::SHA256, pair.public_key().as_ref());
        let kid = URL_SAFE_NO_PAD.encode(&digest.as_ref()[..16]);
        Ok(Self { pair, kid })
    }

    /// The key id (`kid`).
    ///
    /// # Returns
    /// The id.
    pub fn kid(&self) -> &str {
        &self.kid
    }

    /// The public key as a JWK.
    ///
    /// # Returns
    /// `{"kty":"EC","crv":"P-256","x":..,"y":..,"kid":..,"use":"sig","alg":"ES256"}`.
    pub fn jwk(&self) -> Value {
        let p = self.pair.public_key().as_ref();
        json!({
            "kty": "EC",
            "crv": "P-256",
            "x": URL_SAFE_NO_PAD.encode(&p[1..33]),
            "y": URL_SAFE_NO_PAD.encode(&p[33..65]),
            "kid": self.kid,
            "use": "sig",
            "alg": "ES256",
        })
    }

    /// Signs claims into a compact JWT.
    ///
    /// # Parameters:
    /// - `claims`: the claims object.
    ///
    /// # Returns
    /// The token.
    ///
    /// # Errors
    /// When signing fails.
    pub fn sign(&self, claims: &Value) -> Result<String, EngineError> {
        let header = json!({"typ": "JWT", "alg": "ES256", "kid": self.kid});
        let signed = format!("{}.{}", URL_SAFE_NO_PAD.encode(header.to_string()), URL_SAFE_NO_PAD.encode(claims.to_string()));
        let sig = self
            .pair
            .sign(&SystemRandom::new(), signed.as_bytes())
            .map_err(|_| EngineError::Internal("signing failed".into()))?;
        Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref())))
    }

    /// Verifies a token this key signed (tests and the token endpoint's
    /// self-check).
    ///
    /// # Parameters:
    /// - `token`: the compact JWT.
    ///
    /// # Returns
    /// The claims when the signature is valid.
    pub fn verify(&self, token: &str) -> Option<Value> {
        let jws = Jws::decode(token).ok()?;
        if jws.header.get("alg").and_then(Value::as_str) != Some("ES256") {
            return None;
        }
        let key = signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, self.pair.public_key().as_ref());
        key.verify(jws.signed.as_bytes(), &jws.signature).ok()?;
        Some(jws.claims)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guids_are_v4_and_parse_back() {
        let g = Guid::random().unwrap();
        assert_eq!(g.as_str().len(), 36);
        assert_eq!(&g.as_str()[14..15], "4");
        assert_eq!(Guid::parse(&g.as_str().to_uppercase()), Some(g.clone()));
        assert_eq!(Guid::parse(&g.as_str().replace('-', "")), Some(g));
        assert!(Guid::parse("not-a-guid").is_none());
        assert!(Guid::parse("0000000000000000000000000000000g").is_none());
    }

    #[test]
    fn tokens_differ_and_digest_is_stable() {
        let a = Random::token("GVR").unwrap();
        let b = Random::token("GVR").unwrap();
        assert_ne!(a, b);
        assert!(a.starts_with("GVR") && a.len() == 43);
        assert_eq!(TokenDigest::of("x"), TokenDigest::of("x"));
        assert_eq!(TokenDigest::of("x").len(), 64);
    }

    #[test]
    fn url_signatures() {
        let s = UrlSigner::random().unwrap();
        let sig = s.sign("a|b");
        assert!(s.verify("a|b", &sig));
        assert!(!s.verify("a|c", &sig));
        assert!(!UrlSigner::random().unwrap().verify("a|b", &sig));
    }

    #[test]
    fn es256_round_trip_and_jwk() {
        let k = Es256Key::from_pkcs8(&Es256Key::generate_pkcs8().unwrap()).unwrap();
        let t = k.sign(&json!({"sub": "x"})).unwrap();
        assert_eq!(k.verify(&t).unwrap()["sub"], "x");
        let mut tampered = t.clone();
        tampered.push('A');
        assert!(k.verify(&tampered).is_none());
        assert_eq!(k.jwk()["crv"], "P-256");
    }

    #[test]
    fn rsa_xml_rejects_small_or_malformed_keys() {
        assert!(RunnerPublicKey::from_xml("<RSAKeyValue><Modulus>AQAB</Modulus><Exponent>AQAB</Exponent></RSAKeyValue>").is_err());
        assert!(RunnerPublicKey::from_xml("<x/>").is_err());
        let n = STANDARD.encode([0xc5u8; 256]);
        let k = RunnerPublicKey::from_xml(&format!("<RSAKeyValue><Modulus>{n}</Modulus><Exponent>AQAB</Exponent></RSAKeyValue>")).unwrap();
        assert_eq!(RunnerPublicKey::from_xml(&k.to_xml()).unwrap(), k);
        assert!(!k.verify("HS256", b"x", b"y"));
    }
}
