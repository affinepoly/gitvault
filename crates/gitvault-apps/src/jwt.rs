//! App authentication with a JSON Web Token signed by one of the app's
//! private keys.
//!
//! Ported from `Api::IntegrationAssertion` (app/api/integration_assertion.rb)
//! and the vendored ruby-jwt 3.2.0 it calls. Legacy behaviour, reproduced
//! here, has two steps:
//!
//! 1. `validate_payload` (integration_assertion.rb:50-108) decodes the token
//!    **without verifying anything** (`JWT.decode(value, nil, false, ...)`:
//!    with `verify = false` ruby-jwt skips every claim check, so the
//!    `verify_iat`/`verify_iss` options there are inert). It then checks, in
//!    order: `iat` present, `iss` present, `iss` an integer or client id,
//!    `exp` present, `exp` "numberish", `exp` at most
//!    `MAX_EXPIRATION_WINDOW` (10 minutes) from now. Then it loads the app.
//! 2. `verify_payload` (integration_assertion.rb:110-141): the app has a
//!    public key, is not suspended and is not an attribution-only identity;
//!    then the token is decoded with each public key, RS256 only, with
//!    `CLOCK_SKEW_LEEWAY` (60 s) on `exp` and `nbf`. A wrong algorithm is
//!    `bad_algorithm`; `exp <= now - 60` is `exp_invalid`; every other
//!    failure (bad signature, `nbf` in the future, malformed header) moves to
//!    the next key, and when none verifies the result is `cannot_decode`.
//!
//! Consequences kept for parity: `iat` is never type- or time-checked (any
//! non-blank value passes, including a future time); a float `exp` is
//! `exp_invalid`; `signature_invalid`, `signature_immature`, `iat_invalid`
//! and the `aud`/`sub`/`jti` errors are unreachable.
//!
//! RS256 verification uses `jsonwebtoken::crypto::verify` over the signing
//! input; claim semantics are implemented here because they differ from
//! that crate's validator.

use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::DecodePaddingMode;
use base64::Engine;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header};
use serde_json::{Map, Value};

/// `CLOCK_SKEW_LEEWAY = 60.seconds` (integration_assertion.rb:5).
pub const CLOCK_SKEW_LEEWAY: i64 = 60;
/// `MAX_EXPIRATION_WINDOW = 10.minutes` (integration_assertion.rb:6).
pub const MAX_EXPIRATION_WINDOW: i64 = 600;

/// `ERROR_MESSAGES` keys (integration_assertion.rb:8-29).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JwtError {
    CannotDecode,
    BadAlgorithm,
    IatBlank,
    /// Unreachable in legacy (see module docs); kept for the message table.
    IatInvalid,
    IssBlank,
    IssInvalid,
    ExpBlank,
    ExpTooFarOut,
    ExpInvalid,
    NoKey,
    NotFound,
    /// Unreachable in legacy.
    SignatureInvalid,
    /// Unreachable in legacy.
    SignatureImmature,
    /// Unreachable in legacy.
    AudienceInvalid,
    /// Unreachable in legacy.
    SubjectInvalid,
    /// Unreachable in legacy.
    JtiInvalid,
    IntegrationSuspended,
    AttributionOnlySystemIdentityFailure,
}

impl JwtError {
    /// The legacy message, sent as the 401 body's `message`.
    pub fn message(self) -> &'static str {
        match self {
            JwtError::CannotDecode => "A JSON web token could not be decoded",
            JwtError::BadAlgorithm => "Assertion must be signed using RS256",
            JwtError::IatBlank => "Missing 'issued at' claim ('iat') in assertion",
            JwtError::IatInvalid => "'Issued at' claim ('iat') must be an Integer representing the time that the assertion was issued",
            JwtError::IssBlank => "Missing 'issuer' claim ('iss') in assertion",
            JwtError::IssInvalid => "'Issuer' claim ('iss') must be an Integer",
            JwtError::ExpBlank => "Missing 'expiration time' claim ('exp') in assertion",
            JwtError::ExpTooFarOut => "'Expiration time' claim ('exp') is too far in the future",
            JwtError::ExpInvalid => "'Expiration time' claim ('exp') must be a numeric value representing the future time at which the assertion expires",
            JwtError::NoKey => "Integration must generate a public key",
            JwtError::NotFound => "Integration not found",
            JwtError::SignatureInvalid => "Invalid signature",
            JwtError::SignatureImmature => "Not before time 'nbf' has not been reached",
            JwtError::AudienceInvalid => "Invalid audience 'aud'",
            JwtError::SubjectInvalid => "Invalid subject 'sub'",
            JwtError::JtiInvalid => "Invalid jti or missing 'iat'",
            JwtError::IntegrationSuspended => "Integration suspended",
            JwtError::AttributionOnlySystemIdentityFailure => {
                "Attribution-only system identities are not permitted."
            }
        }
    }
}

impl std::fmt::Display for JwtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for JwtError {}

/// Whom the token claims to be (`find_integration!`, integration_assertion.rb:189-200).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issuer {
    /// A numberish `iss`: the integration id, as ActiveRecord casts it
    /// (`"12abc"` finds id 12).
    Id(i128),
    /// A string `iss` in a client id format: look up by `key`.
    ClientId(String),
}

/// What `verify_payload` needs to know about the app.
pub struct AppCredentials<'a> {
    /// RS256 public keys (`integration.public_keys`).
    pub public_keys: &'a [DecodingKey],
    pub suspended: bool,
    pub attribution_only: bool,
}

/// Ruby `String#to_i(10)`: leading whitespace, optional sign, digits with
/// single underscores between them; stops at the first other character.
fn ruby_to_i(s: &str) -> i128 {
    let s = s.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let (neg, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let mut n: i128 = 0;
    let mut prev_digit = false;
    let bytes = rest.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        match b {
            b'0'..=b'9' => {
                n = n.saturating_mul(10).saturating_add(i128::from(b - b'0'));
                prev_digit = true;
            }
            b'_' if prev_digit && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) => {
                prev_digit = false;
            }
            _ => break,
        }
    }
    if neg {
        -n
    } else {
        n
    }
}

/// `numberish?` (integration_assertion.rb:183-187): a JSON integer, or a
/// string whose `to_i` is non-zero.
fn numberish(v: &Value) -> bool {
    match v {
        Value::Number(n) => n.is_i64() || n.is_u64(),
        Value::String(s) => ruby_to_i(s) != 0,
        _ => false,
    }
}

/// Ruby `Object#to_i` for a numberish value.
fn to_i(v: &Value) -> i128 {
    match v {
        Value::Number(n) => n
            .as_i64()
            .map(i128::from)
            .or_else(|| n.as_u64().map(i128::from))
            .unwrap_or_else(|| n.as_f64().unwrap_or(0.0) as i128),
        Value::String(s) => ruby_to_i(s),
        _ => 0,
    }
}

/// ActiveSupport `blank?` for a JSON value.
fn blank(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => true,
        Some(Value::String(s)) => s.chars().all(char::is_whitespace),
        Some(Value::Array(a)) => a.is_empty(),
        Some(Value::Object(o)) => o.is_empty(),
        _ => false,
    }
}

/// `Integration::KEY_PATTERN_V1` / `KEY_PATTERN_V2`, case-insensitive
/// (integration.rb:54-78).
pub fn is_client_id(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("iv1.") {
        return rest.len() == 16 && rest.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if let Some(rest) = lower.strip_prefix("iv2") {
        return rest.len() == 17 && rest.bytes().all(|b| b.is_ascii_alphanumeric());
    }
    false
}

/// `JWT::Base64.url_decode`: `urlsafe_decode64`, padding optional, strict.
fn b64url_decode(s: &str) -> Option<Vec<u8>> {
    const ENGINE: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::URL_SAFE,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    ENGINE.decode(s).ok()
}

fn parse_segment(s: &str) -> Option<Value> {
    serde_json::from_slice(&b64url_decode(s)?).ok()
}

/// Step 1: `validate_payload` up to `find_integration!`. Returns the issuer
/// to look up. `now` is unix seconds.
///
/// A payload that is valid JSON but not an object raises in legacy (a 500
/// or, for a string, an accidental `iat_blank`); here it is `CannotDecode`.
pub fn parse_assertion(token: &str, now: i64) -> Result<Issuer, JwtError> {
    let segments: Vec<&str> = token.split('.').collect();
    // `validate_segment_count!` with verify = false accepts 2 or 3 segments.
    if segments.len() != 2 && segments.len() != 3 {
        return Err(JwtError::CannotDecode);
    }
    let payload = match parse_segment(segments[1]) {
        Some(Value::Object(m)) => m,
        _ => return Err(JwtError::CannotDecode),
    };
    if blank(payload.get("iat")) {
        return Err(JwtError::IatBlank);
    }
    let iss = payload.get("iss");
    if blank(iss) {
        return Err(JwtError::IssBlank);
    }
    let iss = iss.expect("not blank");
    let issuer = if numberish(iss) {
        Issuer::Id(to_i(iss))
    } else if let Value::String(s) = iss {
        if is_client_id(s) {
            Issuer::ClientId(s.clone())
        } else {
            return Err(JwtError::IssInvalid);
        }
    } else {
        return Err(JwtError::IssInvalid);
    };
    let exp = payload.get("exp");
    if blank(exp) {
        return Err(JwtError::ExpBlank);
    }
    let exp = exp.expect("not blank");
    if !numberish(exp) {
        return Err(JwtError::ExpInvalid);
    }
    if to_i(exp) > i128::from(now + MAX_EXPIRATION_WINDOW) {
        return Err(JwtError::ExpTooFarOut);
    }
    Ok(issuer)
}

enum KeyOutcome {
    Verified,
    /// `JWT::DecodeError` swallowed by `decode`: try the next key.
    Next,
}

/// One `JWT.decode(val, pk, true, algorithm: "RS256", leeway: 60)`
/// (integration_assertion.rb:155-162).
fn decode_with_key(token: &str, key: &DecodingKey, now: i64) -> Result<KeyOutcome, JwtError> {
    let segments: Vec<&str> = token.split('.').collect();
    let header = segments.first().and_then(|h| parse_segment(h));
    let alg = header.as_ref().and_then(|h| h.as_object()).map(|h| h.get("alg"));
    // validate_segment_count!: 3 segments, or 2 with alg "none".
    let none_alg = matches!(alg, Some(Some(Value::String(a))) if a == "none");
    if segments.len() != 3 && !(segments.len() == 2 && none_alg) {
        return Ok(KeyOutcome::Next);
    }
    // verify_algo.
    match alg {
        None => return Ok(KeyOutcome::Next), // header not a JSON object: DecodeError
        Some(None) => return Err(JwtError::BadAlgorithm),
        Some(Some(Value::String(a))) if a == "RS256" => {}
        Some(Some(_)) => return Err(JwtError::BadAlgorithm),
    }
    let signing_input = format!("{}.{}", segments[0], segments[1]);
    match jsonwebtoken::crypto::verify(segments[2], signing_input.as_bytes(), key, Algorithm::RS256) {
        Ok(true) => {}
        _ => return Ok(KeyOutcome::Next),
    }
    let payload: Map<String, Value> = match parse_segment(segments[1]) {
        Some(Value::Object(m)) => m,
        _ => return Ok(KeyOutcome::Next),
    };
    // Claims::Expiration then Claims::NotBefore, leeway 60.
    if let Some(exp) = payload.get("exp") {
        if to_i(exp) <= i128::from(now - CLOCK_SKEW_LEEWAY) {
            return Err(JwtError::ExpInvalid);
        }
    }
    if let Some(nbf) = payload.get("nbf") {
        if to_i(nbf) > i128::from(now + CLOCK_SKEW_LEEWAY) {
            return Ok(KeyOutcome::Next);
        }
    }
    Ok(KeyOutcome::Verified)
}

/// Step 2: `verify_payload` for the app found in step 1.
pub fn verify_assertion(token: &str, app: &AppCredentials<'_>, now: i64) -> Result<(), JwtError> {
    if app.public_keys.is_empty() {
        return Err(JwtError::NoKey);
    }
    if app.suspended {
        return Err(JwtError::IntegrationSuspended);
    }
    if app.attribution_only {
        return Err(JwtError::AttributionOnlySystemIdentityFailure);
    }
    for key in app.public_keys {
        if let KeyOutcome::Verified = decode_with_key(token, key, now)? {
            return Ok(());
        }
    }
    Err(JwtError::CannotDecode)
}

/// Claims an app puts in its JWT.
#[derive(serde::Serialize)]
struct AppClaims<'a> {
    iat: i64,
    exp: i64,
    iss: &'a str,
}

/// Builds the JWT an app sends, as the docs recommend: `iat` backdated by
/// the clock-skew allowance and `exp` at most `MAX_EXPIRATION_WINDOW`
/// ahead. `iss` is the app id or client id. For clients and tests; the
/// server never signs app JWTs.
pub fn encode_app_jwt(
    iss: &str,
    private_key: &EncodingKey,
    now: i64,
    lifetime_secs: i64,
) -> Result<String, jsonwebtoken::errors::Error> {
    let claims = AppClaims {
        iat: now - CLOCK_SKEW_LEEWAY,
        exp: now + lifetime_secs.min(MAX_EXPIRATION_WINDOW),
        iss,
    };
    jsonwebtoken::encode(&Header::new(Algorithm::RS256), &claims, private_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruby_to_i_semantics() {
        assert_eq!(ruby_to_i("12abc"), 12);
        assert_eq!(ruby_to_i("  -5"), -5);
        assert_eq!(ruby_to_i("1_000"), 1000);
        assert_eq!(ruby_to_i("1__0"), 1);
        assert_eq!(ruby_to_i("abc"), 0);
        assert!(!numberish(&Value::from(1.5)));
        assert!(!numberish(&Value::from("0x1")));
    }

    #[test]
    fn client_ids() {
        assert!(is_client_id("Iv1.0123456789abcdef"));
        assert!(is_client_id("IV1.0123456789ABCDEF"));
        assert!(!is_client_id("Iv1.0123456789abcdeg"));
        assert!(is_client_id("Iv2abc0123456789abcd"));
        assert!(!is_client_id("Iv2abc"));
    }
}
