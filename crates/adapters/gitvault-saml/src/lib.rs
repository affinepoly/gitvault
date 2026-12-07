//! SAML 2.0 service provider pieces for organization and enterprise
//! single sign-on.
//!
//! - [`request`]: the AuthnRequest (HTTP-Redirect binding) and SP
//!   metadata.
//! - [`response`]: Response shape checks and the assertion reader; with
//!   the `xmlsec` feature, `XmlSecVerifier`, the
//!   `gitvault_sso::assertion::AssertionVerifier` over libxmlsec1.
//! - `xmlsec` (feature `xmlsec`): the libxmlsec1 wrapper.
//! - [`time`] converts `xs:dateTime` values.
//!
//! The verifier's rules:
//! - the document must parse without a DTD, have a `Response` root with a
//!   success status and exactly one `Assertion`, a direct child of the
//!   root (encrypted assertions are refused);
//! - every signature present (on the Response, the Assertion, or both)
//!   must verify against the provider's configured certificate, never a
//!   key from the message; each must sit directly in the node it signs,
//!   with one same-document reference to that node's unique `ID`;
//! - algorithms: RSA and ECDSA with SHA-256/384/512 and exclusive or
//!   inclusive c14n; RSA-SHA1/SHA-1 only for a provider configured with
//!   them;
//! - identity values are read only from the bytes the signature covered
//!   (an unsigned Assertion is accepted only inside a signed Response);
//! - issuer (when configured), audience, bearer recipient, destination
//!   (when sent) and the validity window are checked with a small skew.
//!
//! Browser binding, `InResponseTo` and the replay cache are
//! `gitvault_sso::login`.

pub mod request;
pub mod response;
pub mod time;
#[cfg(feature = "xmlsec")]
pub mod xmlsec;

pub use request::{AuthnRequest, SpMetadata};
pub use response::{AssertionReader, Envelope, Expectations, IdpCertificate};
#[cfg(feature = "xmlsec")]
pub use response::XmlSecVerifier;
