//! Local TLS material and receivers for the integration tests.

#![allow(dead_code)]

use std::sync::Arc;

use rustls::ServerConfig;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

/// A self-signed certificate for some names, its PEM (to trust it) and a
/// rustls server config presenting it.
pub struct TestCert {
    pub pem: String,
    pub server: Arc<ServerConfig>,
}

impl TestCert {
    pub fn new(names: &[&str]) -> Self {
        let ck = rcgen::generate_simple_self_signed(names.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        let der = CertificateDer::from(ck.cert.der().to_vec());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der()));
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let server = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![der], key)
            .unwrap();
        Self { pem: ck.cert.pem(), server: Arc::new(server) }
    }
}
