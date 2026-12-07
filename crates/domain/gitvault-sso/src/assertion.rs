//! SAML assertion verification (legacy `lib/github/authentication/saml.rb`
//! with the `saml` gem: XML-DSig signature check against the provider's IdP
//! certificate, audience/recipient/time checks, optional decryption).
//!
//! Not implemented here: verifying an XML signature needs exclusive XML
//! canonicalization, and no offline crate for it is available. This is a
//! port; [`FailClosedVerifier`] rejects every assertion so nothing can sign
//! in until a real verifier is wired.

use crate::provider::SamlProvider;
use crate::user_data::UserData;

/// A verified assertion: the subject and its attributes.
#[derive(Clone, Debug, PartialEq)]
pub struct VerifiedAssertion {
    pub name_id: String,
    pub attributes: UserData,
    /// `SessionNotOnOrAfter`, Unix seconds, when the IdP sent one.
    pub session_expires_at: Option<i64>,
    /// The assertion's `ID` (the replay cache key, with the issuer).
    pub assertion_id: String,
    /// The assertion's `Issuer`.
    pub issuer: String,
    /// `SubjectConfirmationData/@InResponseTo`, the AuthnRequest it
    /// answers; `None` for an IdP-initiated assertion.
    pub in_response_to: Option<String>,
    /// The end of the assertion's validity (`NotOnOrAfter`), Unix seconds.
    pub not_on_or_after: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssertionError {
    /// No verifier is configured.
    Unsupported,
    /// The signature, audience, recipient or validity window did not check out.
    Invalid(String),
}

pub trait AssertionVerifier: Send + Sync {
    /// Verifies a base64 `SAMLResponse` for the provider at `now`.
    fn verify(&self, provider: &SamlProvider, saml_response: &str, now: i64) -> Result<VerifiedAssertion, AssertionError>;
}

/// Rejects everything (fundamental 07: a missing answer is a deny).
#[derive(Clone, Copy, Debug, Default)]
pub struct FailClosedVerifier;

impl AssertionVerifier for FailClosedVerifier {
    fn verify(&self, _: &SamlProvider, _: &str, _: i64) -> Result<VerifiedAssertion, AssertionError> {
        Err(AssertionError::Unsupported)
    }
}
