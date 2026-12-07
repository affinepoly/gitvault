//! SAML assertion verification (legacy `lib/saml/message/response.rb` and
//! the `ruby-saml` candidate in `app/platform/authentication/saml.rb`:
//! XML-DSig signature check against the provider's IdP certificate,
//! audience, recipient, destination and validity checks).
//!
//! This is a port. `gitvault-saml` implements it with libxmlsec1 (its
//! `xmlsec` feature); [`FailClosedVerifier`] rejects every assertion, for
//! builds without it.

use crate::provider::SamlProvider;
use crate::user_data::UserData;

/// A verified assertion: the subject and its attributes, read only from
/// the signed bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct VerifiedAssertion {
    /// The subject's `NameID`, whole (every text node, comments ignored).
    pub name_id: String,
    /// The `NameID` `Format`, when sent.
    pub name_id_format: Option<String>,
    /// The attribute statement.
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
    /// The end of the assertion's validity (the earliest
    /// `NotOnOrAfter` of Conditions and SubjectConfirmationData), Unix
    /// seconds.
    pub not_on_or_after: i64,
}

/// This deployment's side of a SAML exchange with one provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceProvider {
    /// The SP entity id, which assertions must name as their audience
    /// (legacy: `https://<host>/orgs/<org>` or `/enterprises/<slug>`).
    pub entity_id: String,
    /// The assertion consumer service URL (`<entity id>/saml/consume`):
    /// the required `Recipient` and, when sent, `Destination`.
    pub acs_url: String,
}

impl ServiceProvider {
    /// The legacy SP for an organization or enterprise.
    ///
    /// # Parameters:
    /// - `web_base`: the deployment's web URL, without a trailing slash.
    /// - `kind`: `orgs` or `enterprises`.
    /// - `name`: the organization login or enterprise slug.
    ///
    /// # Returns
    /// The entity id and ACS URL.
    pub fn for_owner(web_base: &str, kind: &str, name: &str) -> Self {
        let entity_id = format!("{}/{kind}/{name}", web_base.trim_end_matches('/'));
        Self { acs_url: format!("{entity_id}/saml/consume"), entity_id }
    }
}

/// Why an assertion was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssertionError {
    /// No verifier is configured.
    Unsupported,
    /// The IdP answered with a non-success status (legacy "Unsuccessful
    /// SAML authentication.").
    Unsuccessful,
    /// The signature, audience, recipient or validity window did not check
    /// out; the text is for administrators and logs.
    Invalid(String),
}

/// Verifies SAML responses.
pub trait AssertionVerifier: Send + Sync {
    /// Verifies a base64 `SAMLResponse` for the provider at `now`.
    ///
    /// # Parameters:
    /// - `provider`: the configured provider (certificate, issuer,
    ///   algorithms).
    /// - `sp`: this deployment's entity id and ACS URL for the provider.
    /// - `saml_response`: the posted `SAMLResponse` (base64).
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The verified assertion.
    ///
    /// # Errors
    /// When anything does not check out.
    fn verify(
        &self,
        provider: &SamlProvider,
        sp: &ServiceProvider,
        saml_response: &str,
        now: i64,
    ) -> Result<VerifiedAssertion, AssertionError>;
}

/// Rejects everything (fundamental 07: a missing answer is a deny).
#[derive(Clone, Copy, Debug, Default)]
pub struct FailClosedVerifier;

impl AssertionVerifier for FailClosedVerifier {
    fn verify(&self, _: &SamlProvider, _: &ServiceProvider, _: &str, _: i64) -> Result<VerifiedAssertion, AssertionError> {
        Err(AssertionError::Unsupported)
    }
}
