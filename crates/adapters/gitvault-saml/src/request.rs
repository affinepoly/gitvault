//! The SP side of a SAML exchange: the AuthnRequest (HTTP-Redirect
//! binding) and the SP metadata document (legacy
//! `app/platform/authentication/saml.rb:14-31,348-365,391-419`).

use std::io::Write;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use flate2::write::DeflateEncoder;
use flate2::Compression;

use gitvault_sso::assertion::ServiceProvider;

use crate::response::{ASSERTION_NS, PROTOCOL_NS};
use crate::time::SamlTime;

/// `urn:oasis:names:tc:SAML:1.1:nameid-format:unspecified` (legacy).
pub const NAME_ID_UNSPECIFIED: &str = "urn:oasis:names:tc:SAML:1.1:nameid-format:unspecified";
/// The HTTP-POST binding, where the IdP posts the Response.
pub const HTTP_POST: &str = "urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST";
/// The metadata namespace.
pub const METADATA_NS: &str = "urn:oasis:names:tc:SAML:2.0:metadata";

/// XML text escaping.
struct Escape;

impl Escape {
    fn attr(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&apos;"),
                '\r' => out.push_str("&#13;"),
                '\n' => out.push_str("&#10;"),
                '\t' => out.push_str("&#9;"),
                c => out.push(c),
            }
        }
        out
    }
}

/// An AuthnRequest sent with the HTTP-Redirect binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthnRequest<'a> {
    /// The request `ID` (`InResponseTo` must echo it); an XML name.
    pub id: &'a str,
    /// The IdP sign-on URL (`Destination` and the redirect target).
    pub sso_url: &'a str,
    /// This deployment's entity id and ACS URL.
    pub sp: &'a ServiceProvider,
    /// Unix seconds (`IssueInstant`).
    pub now: i64,
    /// Ask the IdP to authenticate again (`ForceAuthn`, legacy
    /// `add_account=1`).
    pub force_authn: bool,
}

impl AuthnRequest<'_> {
    /// The request document.
    ///
    /// # Returns
    /// The XML text.
    pub fn xml(&self) -> String {
        let force = if self.force_authn { " ForceAuthn=\"true\"" } else { "" };
        format!(
            "<samlp:AuthnRequest xmlns:samlp=\"{PROTOCOL_NS}\" xmlns:saml=\"{ASSERTION_NS}\" ID=\"{id}\" Version=\"2.0\" \
             IssueInstant=\"{instant}\" Destination=\"{dest}\" AssertionConsumerServiceURL=\"{acs}\" \
             ProtocolBinding=\"{HTTP_POST}\"{force}><saml:Issuer>{issuer}</saml:Issuer>\
             <samlp:NameIDPolicy AllowCreate=\"true\" Format=\"{NAME_ID_UNSPECIFIED}\"/></samlp:AuthnRequest>",
            id = Escape::attr(self.id),
            instant = SamlTime::format(self.now),
            dest = Escape::attr(self.sso_url),
            acs = Escape::attr(&self.sp.acs_url),
            issuer = Escape::attr(&self.sp.entity_id),
        )
    }

    /// The redirect URL: the sign-on URL with `SAMLRequest` (raw deflate,
    /// base64) and `RelayState`.
    ///
    /// # Parameters:
    /// - `relay_state`: the browser-bound relay state.
    ///
    /// # Returns
    /// The URL.
    pub fn redirect_url(&self, relay_state: &str) -> String {
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        // Writing to a Vec cannot fail.
        let _ = enc.write_all(self.xml().as_bytes());
        let deflated = enc.finish().unwrap_or_default();
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("SAMLRequest", &STANDARD.encode(deflated))
            .append_pair("RelayState", relay_state)
            .finish();
        let sep = if self.sso_url.contains('?') { '&' } else { '?' };
        format!("{}{sep}{query}", self.sso_url)
    }
}

/// The SP metadata document.
pub struct SpMetadata;

impl SpMetadata {
    /// The `EntityDescriptor` legacy publishes: unsigned requests, no SP
    /// key, the unspecified NameID format and one HTTP-POST ACS.
    ///
    /// # Parameters:
    /// - `sp`: entity id and ACS URL.
    /// - `valid_until`: Unix seconds (legacy: five minutes ahead).
    ///
    /// # Returns
    /// The XML text.
    pub fn xml(sp: &ServiceProvider, valid_until: i64) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><md:EntityDescriptor xmlns:md=\"{METADATA_NS}\" ID=\"_{id}\" \
             entityID=\"{entity}\" validUntil=\"{until}\"><md:SPSSODescriptor AuthnRequestsSigned=\"false\" \
             WantAssertionsSigned=\"false\" protocolSupportEnumeration=\"{PROTOCOL_NS}\">\
             <md:NameIDFormat>{NAME_ID_UNSPECIFIED}</md:NameIDFormat><md:AssertionConsumerService Binding=\"{HTTP_POST}\" \
             Location=\"{acs}\" index=\"0\" isDefault=\"true\"/></md:SPSSODescriptor></md:EntityDescriptor>",
            id = valid_until,
            entity = Escape::attr(&sp.entity_id),
            until = SamlTime::format(valid_until),
            acs = Escape::attr(&sp.acs_url),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::DeflateDecoder;
    use std::io::Read;

    #[test]
    fn redirect_carries_a_deflated_request() {
        let sp = ServiceProvider::for_owner("https://gv.example", "orgs", "acme");
        let req = AuthnRequest { id: "_r1", sso_url: "https://idp.example/sso?x=1", sp: &sp, now: 0, force_authn: false };
        let url = req.redirect_url("relay&state");
        assert!(url.starts_with("https://idp.example/sso?x=1&SAMLRequest="));
        let parsed = url::Url::parse(&url).unwrap();
        let pairs: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(pairs["RelayState"], "relay&state");
        let mut xml = String::new();
        DeflateDecoder::new(&STANDARD.decode(&pairs["SAMLRequest"]).unwrap()[..]).read_to_string(&mut xml).unwrap();
        assert!(xml.contains("ID=\"_r1\""));
        assert!(xml.contains("AssertionConsumerServiceURL=\"https://gv.example/orgs/acme/saml/consume\""));
        assert!(xml.contains("<saml:Issuer>https://gv.example/orgs/acme</saml:Issuer>"));
        roxmltree::Document::parse(&xml).unwrap();
    }

    #[test]
    fn metadata_names_the_acs() {
        let sp = ServiceProvider::for_owner("https://gv.example", "enterprises", "big");
        let xml = SpMetadata::xml(&sp, 300);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        assert_eq!(doc.root_element().attribute("entityID"), Some("https://gv.example/enterprises/big"));
        assert!(xml.contains("Location=\"https://gv.example/enterprises/big/saml/consume\""));
    }
}
