//! A development identity provider for trying SAML sign-in against a local
//! server. Never use it with a real deployment.
//!
//! - `test_idp keygen <dir>`: writes a fresh ECDSA P-256 key (`key.pem`,
//!   owner-only) and its self-signed certificate (`cert.pem`) to `<dir>`.
//! - `test_idp respond <dir> <in_response_to> <acs_url> <audience> <name_id> <issuer> <now>`:
//!   prints a base64 `SAMLResponse` with an assertion signed by that key.

use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;

use gitvault_saml::time::SamlTime;
use gitvault_saml::xmlsec::{SignAlgorithm, XmlSec};

/// The two commands.
struct TestIdp {
    dir: PathBuf,
}

impl TestIdp {
    fn keygen(&self) -> Result<(), String> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let key = rcgen::KeyPair::generate().map_err(|e| e.to_string())?;
        let cert = rcgen::CertificateParams::new(vec!["idp.test".to_owned()])
            .and_then(|p| p.self_signed(&key))
            .map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.dir.join("key.pem"))
            .map_err(|e| format!("key.pem: {e}"))?;
        f.write_all(key.serialize_pem().as_bytes()).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join("cert.pem"), cert.pem()).map_err(|e| e.to_string())
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        std::fs::read(self.dir.join(name)).map_err(|e| format!("{name}: {e}"))
    }

    fn respond(&self, irt: &str, acs: &str, audience: &str, name_id: &str, issuer: &str, now: i64) -> Result<String, String> {
        let t = SamlTime::format(now);
        let end = SamlTime::format(now + 300);
        let id = format!("_a{now}");
        let xml = format!(
            "<samlp:Response xmlns:samlp=\"urn:oasis:names:tc:SAML:2.0:protocol\" xmlns:saml=\"urn:oasis:names:tc:SAML:2.0:assertion\" \
ID=\"_r{now}\" Version=\"2.0\" IssueInstant=\"{t}\" Destination=\"{acs}\" InResponseTo=\"{irt}\"><saml:Issuer>{issuer}</saml:Issuer>\
<samlp:Status><samlp:StatusCode Value=\"urn:oasis:names:tc:SAML:2.0:status:Success\"/></samlp:Status>\
<saml:Assertion ID=\"{id}\" Version=\"2.0\" IssueInstant=\"{t}\"><saml:Issuer>{issuer}</saml:Issuer>\
<saml:Subject><saml:NameID>{name_id}</saml:NameID><saml:SubjectConfirmation Method=\"urn:oasis:names:tc:SAML:2.0:cm:bearer\">\
<saml:SubjectConfirmationData InResponseTo=\"{irt}\" NotOnOrAfter=\"{end}\" Recipient=\"{acs}\"/></saml:SubjectConfirmation></saml:Subject>\
<saml:Conditions NotBefore=\"{t}\" NotOnOrAfter=\"{end}\"><saml:AudienceRestriction><saml:Audience>{audience}</saml:Audience>\
</saml:AudienceRestriction></saml:Conditions><saml:AuthnStatement AuthnInstant=\"{t}\"/></saml:Assertion></samlp:Response>"
        );
        let signed = XmlSec::sign(xml.as_bytes(), &id, SignAlgorithm::EcdsaSha256, &self.read("key.pem")?, &self.read("cert.pem")?)
            .map_err(|e| format!("{e:?}"))?;
        Ok(STANDARD.encode(signed))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let idp = TestIdp { dir: Path::new(args.get(1).map_or(".", String::as_str)).to_owned() };
    let result = match (args.first().map(String::as_str), args.len()) {
        (Some("keygen"), 2) => idp.keygen(),
        (Some("respond"), 8) => args[7]
            .parse::<i64>()
            .map_err(|_| "now: not a number".to_owned())
            .and_then(|now| idp.respond(&args[2], &args[3], &args[4], &args[5], &args[6], now))
            .map(|r| println!("{r}")),
        _ => Err("usage: test_idp keygen <dir> | respond <dir> <in_response_to> <acs_url> <audience> <name_id> <issuer> <now>".to_owned()),
    };
    if let Err(e) = result {
        eprintln!("test_idp: {e}");
        std::process::exit(1);
    }
}
