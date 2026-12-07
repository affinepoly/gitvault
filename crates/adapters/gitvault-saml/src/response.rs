//! SAML `Response` checks.
//!
//! - [`Envelope`] reads the posted document's shape: a `samlp:Response`
//!   root, its status, exactly one `saml:Assertion` (a direct child of the
//!   root; encrypted assertions are refused), and which of the two carries
//!   a signature. It never supplies identity values.
//! - [`AssertionReader`] reads the assertion from the bytes the signature
//!   covered (the canonical form returned by the verifier) and checks
//!   issuer, audience, recipient, bearer confirmation and the validity
//!   window.
//! - `XmlSecVerifier` (feature `xmlsec`) ties them to libxmlsec1 and
//!   implements `gitvault_sso::assertion::AssertionVerifier`.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use roxmltree::{Document, Node};

use gitvault_sso::assertion::{AssertionError, ServiceProvider, VerifiedAssertion};
use gitvault_sso::provider::SamlProvider;
use gitvault_sso::user_data::UserData;

use crate::time::SamlTime;

/// SAML 2.0 protocol namespace.
pub const PROTOCOL_NS: &str = "urn:oasis:names:tc:SAML:2.0:protocol";
/// SAML 2.0 assertion namespace.
pub const ASSERTION_NS: &str = "urn:oasis:names:tc:SAML:2.0:assertion";
/// XML-DSig namespace.
pub const DSIG_NS: &str = "http://www.w3.org/2000/09/xmldsig#";
/// The success status code.
pub const STATUS_SUCCESS: &str = "urn:oasis:names:tc:SAML:2.0:status:Success";
/// The bearer subject confirmation method.
pub const BEARER: &str = "urn:oasis:names:tc:SAML:2.0:cm:bearer";

/// The most bytes of a decoded `SAMLResponse`.
pub const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
/// The most attribute values kept from one assertion.
pub const MAX_ATTRIBUTE_VALUES: usize = 200;

/// Shared helpers over roxmltree nodes.
struct Xml;

impl Xml {
    fn is(n: &Node<'_, '_>, name: &str, ns: &str) -> bool {
        n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(ns)
    }

    fn child<'a, 'i>(n: &Node<'a, 'i>, name: &str, ns: &str) -> Option<Node<'a, 'i>> {
        n.children().find(|c| Self::is(c, name, ns))
    }

    fn children<'a, 'i: 'a>(n: &Node<'a, 'i>, name: &'a str, ns: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
        n.children().filter(move |c| Self::is(c, name, ns))
    }

    /// Every descendant text node, in order (a comment cannot cut a value
    /// short).
    fn text(n: &Node<'_, '_>) -> String {
        n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>().trim().to_owned()
    }

    fn invalid(msg: impl Into<String>) -> AssertionError {
        AssertionError::Invalid(msg.into())
    }

    fn parse(bytes: &[u8]) -> Result<Document<'_>, AssertionError> {
        let text = std::str::from_utf8(bytes).map_err(|_| Self::invalid("SAML Response is not UTF-8."))?;
        // roxmltree refuses DTDs by default.
        Document::parse(text).map_err(|_| Self::invalid("SAML Response is not well-formed XML."))
    }
}

/// The posted document's shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    /// The decoded document.
    pub xml: Vec<u8>,
    /// The Response carries a `ds:Signature` child.
    pub response_signed: bool,
    /// The Assertion carries a `ds:Signature` child.
    pub assertion_signed: bool,
}

impl Envelope {
    /// Decodes and checks a posted `SAMLResponse`.
    ///
    /// # Parameters:
    /// - `saml_response`: the base64 form value (line breaks allowed).
    ///
    /// # Returns
    /// The document and its signature layout.
    ///
    /// # Errors
    /// `Unsuccessful` for a non-success status; `Invalid` for bad base64,
    /// size, XML, a DTD, a non-Response root, zero or several assertions,
    /// an encrypted assertion, or an assertion that is not a child of the
    /// root.
    pub fn open(saml_response: &str) -> Result<Self, AssertionError> {
        let compact: String = saml_response.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        if compact.len() > MAX_RESPONSE_BYTES * 4 / 3 + 4 {
            return Err(Xml::invalid("SAML Response is too large."));
        }
        let xml = STANDARD.decode(compact.as_bytes()).map_err(|_| Xml::invalid("SAML Response is not base64."))?;
        let (response_signed, assertion_signed) = Self::shape(&xml)?;
        Ok(Self { xml, response_signed, assertion_signed })
    }

    fn shape(xml: &[u8]) -> Result<(bool, bool), AssertionError> {
        let doc = Xml::parse(xml)?;
        let root = doc.root_element();
        if !Xml::is(&root, "Response", PROTOCOL_NS) {
            return Err(Xml::invalid("SAML Response root is not a Response."));
        }
        let status = Xml::child(&root, "Status", PROTOCOL_NS)
            .and_then(|s| Xml::child(&s, "StatusCode", PROTOCOL_NS))
            .and_then(|c| c.attribute("Value"));
        if status != Some(STATUS_SUCCESS) {
            return Err(AssertionError::Unsuccessful);
        }
        let all: Vec<Node<'_, '_>> = root.descendants().filter(|n| Xml::is(n, "Assertion", ASSERTION_NS)).collect();
        if root.descendants().any(|n| Xml::is(&n, "EncryptedAssertion", ASSERTION_NS)) {
            return Err(Xml::invalid("Encrypted assertions are not supported."));
        }
        let [assertion] = all.as_slice() else {
            return Err(Xml::invalid(if all.is_empty() {
                "No assertion found"
            } else {
                "SAML Response must contain exactly one assertion"
            }));
        };
        if assertion.parent_element() != Some(root) {
            return Err(Xml::invalid("SAML Response must contain exactly one assertion"));
        }
        let signed = |n: &Node<'_, '_>| Xml::children(n, "Signature", DSIG_NS).count() > 0;
        Ok((signed(&root), signed(assertion)))
    }
}

/// What the reader checks the assertion against.
#[derive(Clone, Copy, Debug)]
pub struct Expectations<'a> {
    /// The configured provider (its issuer, when set).
    pub provider: &'a SamlProvider,
    /// This deployment's entity id and ACS URL.
    pub sp: &'a ServiceProvider,
    /// Unix seconds.
    pub now: i64,
    /// Allowed clock difference, in seconds, on every time check.
    pub skew: i64,
}

/// Reads an assertion from signed bytes.
pub struct AssertionReader;

impl AssertionReader {
    /// Reads and checks the assertion in canonical, signed bytes.
    ///
    /// # Parameters:
    /// - `signed`: the bytes the signature covered: an `Assertion`, or a
    ///   `Response` with exactly one `Assertion` child.
    /// - `outer_destination`: the Response `Destination` when the Response
    ///   itself was not signed (it may only cause a refusal).
    /// - `expect`: provider, SP, time and skew.
    ///
    /// # Returns
    /// The verified assertion. Its `not_on_or_after` includes the skew,
    /// so the replay cache covers the whole acceptance window.
    ///
    /// # Errors
    /// When any check fails; the message names it (legacy wording).
    pub fn read(signed: &[u8], outer_destination: Option<&str>, expect: &Expectations<'_>) -> Result<VerifiedAssertion, AssertionError> {
        let doc = Xml::parse(signed)?;
        let top = doc.root_element();
        let (assertion, destination) = if Xml::is(&top, "Assertion", ASSERTION_NS) {
            (top, outer_destination.map(str::to_owned))
        } else if Xml::is(&top, "Response", PROTOCOL_NS) {
            let mut found = top.descendants().filter(|n| Xml::is(n, "Assertion", ASSERTION_NS));
            let (Some(a), None) = (found.next(), found.next()) else {
                return Err(Xml::invalid("SAML Response must contain exactly one assertion"));
            };
            (a, top.attribute("Destination").map(str::to_owned))
        } else {
            return Err(Xml::invalid("No assertion found"));
        };
        let sp = expect.sp;
        if let Some(d) = destination {
            if !d.eq_ignore_ascii_case(&sp.acs_url) {
                return Err(Xml::invalid("Destination in the SAML response was not valid."));
            }
        }

        let id = assertion.attribute("ID").filter(|s| !s.is_empty()).ok_or_else(|| Xml::invalid("Assertion has no ID."))?;
        let issuer = Xml::child(&assertion, "Issuer", ASSERTION_NS).map(|n| Xml::text(&n)).unwrap_or_default();
        if let Some(want) = expect.provider.issuer.as_deref().filter(|s| !s.trim().is_empty()) {
            if issuer != want.trim() {
                return Err(Xml::invalid("Issuer is invalid."));
            }
        }

        let (now, skew) = (expect.now, expect.skew);
        let time = |n: &Node<'_, '_>, attr: &str| -> Result<Option<i64>, AssertionError> {
            match n.attribute(attr) {
                None => Ok(None),
                Some(v) => SamlTime::parse(v).map(Some).ok_or_else(|| Xml::invalid(format!("{attr} is not a valid time."))),
            }
        };

        let conditions = Xml::child(&assertion, "Conditions", ASSERTION_NS).ok_or_else(|| Xml::invalid("Conditions are missing."))?;
        if let Some(nb) = time(&conditions, "NotBefore")? {
            if now + skew < nb {
                return Err(Xml::invalid("Current time is earlier than NotBefore condition"));
            }
        }
        let cond_end = time(&conditions, "NotOnOrAfter")?;
        if let Some(end) = cond_end {
            if now - skew >= end {
                return Err(Xml::invalid("Current time is on or after NotOnOrAfter condition"));
            }
        }
        let restrictions: Vec<Node<'_, '_>> = Xml::children(&conditions, "AudienceRestriction", ASSERTION_NS).collect();
        let audience_ok = !restrictions.is_empty()
            && restrictions.iter().all(|r| {
                Xml::children(r, "Audience", ASSERTION_NS).any(|a| Xml::text(&a).eq_ignore_ascii_case(&sp.entity_id))
            });
        if !audience_ok {
            return Err(Xml::invalid(format!("Audience is invalid. Audience attribute does not match {}", sp.entity_id)));
        }

        let subject = Xml::child(&assertion, "Subject", ASSERTION_NS).ok_or_else(|| Xml::invalid("Subject is missing."))?;
        let name_id_node = Xml::child(&subject, "NameID", ASSERTION_NS).ok_or_else(|| Xml::invalid("NameID is missing."))?;
        let name_id = Xml::text(&name_id_node);
        if name_id.is_empty() {
            return Err(Xml::invalid("NameID is missing."));
        }
        // A bearer confirmation for this ACS, still valid.
        let mut confirmation = None;
        for sc in Xml::children(&subject, "SubjectConfirmation", ASSERTION_NS) {
            if sc.attribute("Method") != Some(BEARER) {
                continue;
            }
            let Some(data) = Xml::child(&sc, "SubjectConfirmationData", ASSERTION_NS) else { continue };
            if !data.attribute("Recipient").is_some_and(|r| r.eq_ignore_ascii_case(&sp.acs_url)) {
                continue;
            }
            let Some(end) = time(&data, "NotOnOrAfter")? else { continue };
            if now - skew >= end {
                continue;
            }
            if time(&data, "NotBefore")?.is_some_and(|nb| now + skew < nb) {
                continue;
            }
            confirmation = Some((end, data.attribute("InResponseTo").map(str::to_owned)));
            break;
        }
        let Some((confirm_end, in_response_to)) = confirmation else {
            return Err(Xml::invalid("Recipient in the SAML response was not valid."));
        };

        let session_expires_at = match Xml::child(&assertion, "AuthnStatement", ASSERTION_NS) {
            Some(a) => time(&a, "SessionNotOnOrAfter")?,
            None => None,
        };

        let mut attributes = UserData::default();
        let mut kept = 0;
        for statement in Xml::children(&assertion, "AttributeStatement", ASSERTION_NS) {
            for attr in Xml::children(&statement, "Attribute", ASSERTION_NS) {
                let Some(name) = attr.attribute("Name") else { continue };
                for value in Xml::children(&attr, "AttributeValue", ASSERTION_NS) {
                    if kept >= MAX_ATTRIBUTE_VALUES {
                        break;
                    }
                    attributes.append(name, Xml::text(&value), Vec::new());
                    kept += 1;
                }
            }
        }

        let end = cond_end.map_or(confirm_end, |c| c.min(confirm_end));
        Ok(VerifiedAssertion {
            name_id,
            name_id_format: name_id_node.attribute("Format").map(str::to_owned),
            attributes,
            session_expires_at,
            assertion_id: id.to_owned(),
            issuer,
            in_response_to,
            not_on_or_after: end + skew,
        })
    }

    /// The Response `Destination` of a posted document (unsigned data; it
    /// may only cause a refusal).
    ///
    /// # Parameters:
    /// - `xml`: the posted document, already checked by [`Envelope`].
    ///
    /// # Returns
    /// The attribute, when present.
    pub fn outer_destination(xml: &[u8]) -> Option<String> {
        let doc = Xml::parse(xml).ok()?;
        doc.root_element().attribute("Destination").map(str::to_owned)
    }
}

/// The IdP certificate as DER.
pub struct IdpCertificate;

impl IdpCertificate {
    /// Decodes the provider's stored certificate: a PEM block, bare base64,
    /// or DER bytes.
    ///
    /// # Parameters:
    /// - `stored`: the `idp_certificate` column.
    ///
    /// # Returns
    /// The DER bytes, or `None` when it is not a certificate encoding.
    pub fn der(stored: &str) -> Option<Vec<u8>> {
        if let Ok(block) = pem::parse(stored) {
            return matches!(block.tag(), "CERTIFICATE" | "X509 CERTIFICATE" | "TRUSTED CERTIFICATE").then(|| block.into_contents());
        }
        let compact: String = stored.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        STANDARD.decode(compact).ok().or_else(|| Some(stored.as_bytes().to_vec()))
    }
}

#[cfg(feature = "xmlsec")]
pub use with_xmlsec::XmlSecVerifier;

#[cfg(feature = "xmlsec")]
mod with_xmlsec {
    use super::*;
    use crate::xmlsec::{SignedNode, XmlSec, XmlSecError};
    use gitvault_sso::assertion::AssertionVerifier;
    use gitvault_sso::provider::{DigestMethod, SignatureMethod};

    /// The libxmlsec1 verifier.
    #[derive(Clone, Copy, Debug)]
    pub struct XmlSecVerifier {
        /// Allowed clock difference in seconds (legacy used none; a minute
        /// absorbs ordinary drift between the IdP and this server).
        pub clock_skew_secs: i64,
    }

    impl Default for XmlSecVerifier {
        fn default() -> Self {
            Self { clock_skew_secs: 60 }
        }
    }

    impl XmlSecVerifier {
        /// A verifier with the default skew, after initialising the
        /// library.
        ///
        /// # Returns
        /// The verifier.
        ///
        /// # Errors
        /// When libxmlsec1 cannot be initialised.
        pub fn new() -> Result<Self, XmlSecError> {
            XmlSec::init()?;
            Ok(Self::default())
        }

        fn signature_error(e: XmlSecError) -> AssertionError {
            match e {
                XmlSecError::Dtd => Xml::invalid("SAML Response must not contain a DTD."),
                XmlSecError::Key => Xml::invalid("The configured IdP certificate cannot be used."),
                _ => Xml::invalid("SAML Response is not signed or has been modified."),
            }
        }
    }

    impl AssertionVerifier for XmlSecVerifier {
        fn verify(
            &self,
            provider: &SamlProvider,
            sp: &ServiceProvider,
            saml_response: &str,
            now: i64,
        ) -> Result<VerifiedAssertion, AssertionError> {
            let envelope = Envelope::open(saml_response)?;
            let cert = IdpCertificate::der(&provider.idp_certificate)
                .ok_or_else(|| Xml::invalid("The configured IdP certificate cannot be used."))?;
            // SHA-1 only when the provider is configured for it (legacy
            // settings offer it; it is refused otherwise).
            let allow_sha1 = provider.signature_method == SignatureMethod::RsaSha1 || provider.digest_method == DigestMethod::Sha1;
            if !envelope.response_signed && !envelope.assertion_signed {
                return Err(Xml::invalid("SAML Response is not signed or has been modified."));
            }
            // Every signature present must verify.
            let response_bytes = if envelope.response_signed {
                Some(XmlSec::verify(&envelope.xml, SignedNode::Root, &cert, allow_sha1).map_err(Self::signature_error)?)
            } else {
                None
            };
            let assertion_bytes = if envelope.assertion_signed {
                let node = SignedNode::Child { name: "Assertion", namespace: ASSERTION_NS };
                Some(XmlSec::verify(&envelope.xml, node, &cert, allow_sha1).map_err(Self::signature_error)?)
            } else {
                None
            };
            let expect = Expectations { provider, sp, now, skew: self.clock_skew_secs };
            let outer_destination = AssertionReader::outer_destination(&envelope.xml);
            match (assertion_bytes, response_bytes) {
                (Some(a), signed_response) => {
                    // The Destination is signed data when the Response is.
                    let destination = match &signed_response {
                        Some(r) => AssertionReader::outer_destination(r),
                        None => outer_destination,
                    };
                    AssertionReader::read(&a, destination.as_deref(), &expect)
                }
                (None, Some(r)) => AssertionReader::read(&r, None, &expect),
                (None, None) => Err(Xml::invalid("SAML Response is not signed or has been modified.")),
            }
        }
    }
}
