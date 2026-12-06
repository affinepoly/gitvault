//! PKCE (RFC 7636).
//!
//! Legacy sources:
//! - Authorize side: `OauthController::VALID_PKCE_S256_CODE_CHALLENGE_REGEX = /^[\w-]{43}$/`,
//!   `VALID_PKCE_CODE_CHALLENGE_METHOD_REGEX = /^S256$/i` (only S256;
//!   "code_challenge_method 'plain' is not supported"),
//!   `validate_pkce_challenge` and `store_pkce_code_challenge`
//!   (`app/controllers/oauth_controller.rb:14-15,579-612`).
//! - Token side: `VALID_PKCE_CODE_VERIFIER_REGEX = /^[\w.~-]{43,128}$/` and
//!   the three `invalid_grant` errors (`packages/app_security/app/models/oauth_access_token_request.rb:10,304-339`).

use base64::Engine;
use sha2::{Digest, Sha256};

/// The 400 body of `validate_pkce_challenge`.
pub const CHALLENGE_ERROR: &str = "When utilizing PKCE (RFC 7636), supply both a code_challenge_method and a code_challenge. The code_challenge_method is expected to be 'S256'. (code_challenge_method 'plain' is not supported.) The code_challenge is expected to be 43 characters in length (typical of the S256 method).";

fn word_or_dash(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `/^[\w-]{43}$/`.
pub fn valid_challenge(c: &str) -> bool {
    c.len() == 43 && word_or_dash(c)
}

/// `/^S256$/i`.
pub fn valid_method(m: &str) -> bool {
    m.eq_ignore_ascii_case("S256")
}

/// `validate_pkce_challenge`: if any of the four requirements holds, all
/// must hold. Returns false when the request is malformed.
pub fn challenge_request_ok(challenge: Option<&str>, method: Option<&str>) -> bool {
    let present = |v: Option<&str>| v.is_some_and(|s| !s.trim().is_empty());
    let reqs = [
        present(challenge),
        present(method),
        challenge.is_some_and(valid_challenge),
        method.is_some_and(valid_method),
    ];
    !reqs.iter().any(|r| *r) || reqs.iter().all(|r| *r)
}

/// `store_pkce_code_challenge`: kept only if it matches the S256 pattern.
pub fn challenge_to_store(challenge: Option<&str>) -> Option<String> {
    challenge.filter(|c| valid_challenge(c)).map(str::to_owned)
}

/// `/^[\w.~-]{43,128}$/`.
pub fn valid_verifier(v: &str) -> bool {
    (43..=128).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'~' | b'-'))
}

/// `Base64.urlsafe_encode64(Digest::SHA256.digest(verifier)).delete("=")`.
pub fn s256(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Why a verifier was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifierError {
    Missing,
    Malformed,
    Mismatch,
}

impl VerifierError {
    pub fn description(self) -> &'static str {
        match self {
            VerifierError::Missing => "A code_verifier was not included, but the authorization request included a code_challenge. Codes requested with a code_challenge MUST be redeemed with a code_verifier.",
            VerifierError::Malformed => "Per RFC 7636, PKCE code_verifiers must be between 43 and 128 characters long (inclusive) and must contain only the following characters: [a-zA-Z0-9_.~-].",
            VerifierError::Mismatch => "The code_verifier did not match the code_challenge used to request the authorization code. Ensure the challenge method was SHA256.",
        }
    }
}

/// The token-side check, for a code that was issued with `challenge`.
pub fn verify(challenge: &str, verifier: Option<&str>) -> Result<(), VerifierError> {
    let v = verifier.ok_or(VerifierError::Missing)?;
    if !valid_verifier(v) {
        return Err(VerifierError::Malformed);
    }
    if gitvault_auth::ct_eq(s256(v).as_bytes(), challenge.as_bytes()) {
        Ok(())
    } else {
        Err(VerifierError::Mismatch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc7636_appendix_b() {
        assert_eq!(s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn challenge_rules() {
        let c = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(challenge_request_ok(None, None));
        assert!(challenge_request_ok(Some(c), Some("S256")));
        assert!(challenge_request_ok(Some(c), Some("s256")));
        assert!(!challenge_request_ok(Some(c), None));
        assert!(!challenge_request_ok(Some(c), Some("plain")));
        assert!(!challenge_request_ok(Some("short"), Some("S256")));
        assert!(!challenge_request_ok(None, Some("S256")));
        assert_eq!(challenge_to_store(Some("short")), None);
        assert_eq!(challenge_to_store(Some(c)).as_deref(), Some(c));
    }

    #[test]
    fn verifier_rules() {
        let c = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(verify(c, Some("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk")), Ok(()));
        assert_eq!(verify(c, None), Err(VerifierError::Missing));
        assert_eq!(verify(c, Some("short")), Err(VerifierError::Malformed));
        assert_eq!(verify(c, Some(&"a".repeat(43))), Err(VerifierError::Mismatch));
    }
}
