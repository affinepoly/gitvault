//! The libxmlsec1 wrapper (`csrc/gv_xmlsec.c`): the only unsafe code of
//! the crate. See the C file for the exact checks.

use std::ffi::{c_char, c_int, c_uchar, CString};

extern "C" {
    fn gv_xmlsec_init() -> c_int;
    #[allow(clippy::too_many_arguments)]
    fn gv_xmlsec_verify(
        xml: *const c_char,
        xml_len: c_int,
        child_name: *const c_char,
        child_ns: *const c_char,
        cert_der: *const c_uchar,
        cert_len: c_int,
        allow_sha1: c_int,
        out: *mut *mut c_uchar,
        out_len: *mut c_int,
    ) -> c_int;
    #[allow(clippy::too_many_arguments)]
    fn gv_xmlsec_sign(
        xml: *const c_char,
        xml_len: c_int,
        id: *const c_char,
        algorithm: c_int,
        key_pem: *const c_uchar,
        key_len: c_int,
        cert_pem: *const c_uchar,
        cert_len: c_int,
        out: *mut *mut c_uchar,
        out_len: *mut c_int,
    ) -> c_int;
    fn gv_xmlsec_free(p: *mut c_uchar);
}

/// Why libxmlsec1 refused a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XmlSecError {
    /// The library could not be initialised.
    Init,
    /// Not well-formed XML.
    Parse,
    /// The document has a DOCTYPE.
    Dtd,
    /// The node to verify is missing or not unique.
    Structure,
    /// The node's `ID` is missing, empty or not unique in the document.
    Id,
    /// The certificate or key could not be loaded.
    Key,
    /// No single Signature child, or the signature does not verify (with
    /// the enabled algorithms).
    Signature,
    /// Not exactly one Reference, or it does not point at the node.
    Reference,
    /// Out of memory.
    Alloc,
    /// An unknown signing algorithm.
    Algorithm,
    /// The input is too large for the C interface.
    TooLarge,
}

impl XmlSecError {
    fn from_code(code: c_int) -> Self {
        match code {
            1 => Self::Init,
            2 => Self::Parse,
            3 => Self::Dtd,
            4 => Self::Structure,
            5 => Self::Id,
            6 => Self::Key,
            7 => Self::Signature,
            8 => Self::Reference,
            10 => Self::Algorithm,
            _ => Self::Alloc,
        }
    }
}

/// Which node a signature must cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignedNode<'a> {
    /// The document element.
    Root,
    /// The document element's only child with this local name and
    /// namespace.
    Child {
        /// The local name.
        name: &'a str,
        /// The namespace URI.
        namespace: &'a str,
    },
}

/// A signing algorithm for [`XmlSec::sign`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignAlgorithm {
    /// RSA with SHA-256 (SHA-256 digest).
    RsaSha256,
    /// RSA with SHA-1 (SHA-1 digest); verification refuses it by default.
    RsaSha1,
    /// ECDSA with SHA-256 (SHA-256 digest).
    EcdsaSha256,
}

/// Owns a buffer allocated by the C side.
struct CBuffer(*mut c_uchar, c_int);

impl CBuffer {
    fn to_vec(&self) -> Vec<u8> {
        if self.0.is_null() || self.1 <= 0 {
            return Vec::new();
        }
        // SAFETY: the C side returned `self.1` readable bytes at `self.0`.
        unsafe { std::slice::from_raw_parts(self.0, self.1 as usize) }.to_vec()
    }
}

impl Drop for CBuffer {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by the C side with malloc, freed once here.
            unsafe { gv_xmlsec_free(self.0) }
        }
    }
}

/// libxmlsec1 entry points.
pub struct XmlSec;

impl XmlSec {
    /// The most bytes handed to the C side.
    const MAX_INPUT: usize = 4 * 1024 * 1024;

    /// Initialises libxml2 and libxmlsec1 once per process.
    ///
    /// # Errors
    /// When the library or its OpenSSL backend cannot be initialised.
    pub fn init() -> Result<(), XmlSecError> {
        // SAFETY: idempotent, guarded by pthread_once on the C side.
        match unsafe { gv_xmlsec_init() } {
            0 => Ok(()),
            code => Err(XmlSecError::from_code(code)),
        }
    }

    fn len(n: usize) -> Result<c_int, XmlSecError> {
        if n > Self::MAX_INPUT {
            return Err(XmlSecError::TooLarge);
        }
        c_int::try_from(n).map_err(|_| XmlSecError::TooLarge)
    }

    /// Verifies the enveloped signature of one node against a pinned
    /// certificate.
    ///
    /// # Parameters:
    /// - `xml`: the document.
    /// - `node`: which node the signature must cover.
    /// - `cert_der`: the identity provider's certificate (DER).
    /// - `allow_sha1`: also accept RSA-SHA1 and SHA-1 digests.
    ///
    /// # Returns
    /// The canonical bytes that were digested: the signed node without its
    /// Signature. Read values only from these.
    ///
    /// # Errors
    /// When the document or the signature does not check out.
    pub fn verify(xml: &[u8], node: SignedNode<'_>, cert_der: &[u8], allow_sha1: bool) -> Result<Vec<u8>, XmlSecError> {
        let xml_len = Self::len(xml.len())?;
        let cert_len = Self::len(cert_der.len())?;
        let names = match node {
            SignedNode::Root => None,
            SignedNode::Child { name, namespace } => Some((
                CString::new(name).map_err(|_| XmlSecError::Structure)?,
                CString::new(namespace).map_err(|_| XmlSecError::Structure)?,
            )),
        };
        let (name_ptr, ns_ptr) = match &names {
            Some((n, ns)) => (n.as_ptr(), ns.as_ptr()),
            None => (std::ptr::null(), std::ptr::null()),
        };
        let mut out = CBuffer(std::ptr::null_mut(), 0);
        // SAFETY: every pointer is valid for its length for the call; the
        // C side writes `out` only on success and we free it once.
        let code = unsafe {
            gv_xmlsec_verify(
                xml.as_ptr().cast(),
                xml_len,
                name_ptr,
                ns_ptr,
                cert_der.as_ptr(),
                cert_len,
                c_int::from(allow_sha1),
                &mut out.0,
                &mut out.1,
            )
        };
        if code != 0 {
            return Err(XmlSecError::from_code(code));
        }
        Ok(out.to_vec())
    }

    /// Signs the element with this `ID` (enveloped, exclusive c14n), for
    /// test identity providers.
    ///
    /// # Parameters:
    /// - `xml`: the document.
    /// - `id`: the `ID` of the element to sign.
    /// - `algorithm`: the signature algorithm.
    /// - `key_pem`: the private key (PEM).
    /// - `cert_pem`: its certificate (PEM), added as KeyInfo.
    ///
    /// # Returns
    /// The signed document.
    ///
    /// # Errors
    /// When the element is missing or the key cannot be used.
    pub fn sign(xml: &[u8], id: &str, algorithm: SignAlgorithm, key_pem: &[u8], cert_pem: &[u8]) -> Result<Vec<u8>, XmlSecError> {
        let id = CString::new(id).map_err(|_| XmlSecError::Id)?;
        let alg = match algorithm {
            SignAlgorithm::RsaSha256 => 1,
            SignAlgorithm::RsaSha1 => 2,
            SignAlgorithm::EcdsaSha256 => 3,
        };
        let mut out = CBuffer(std::ptr::null_mut(), 0);
        // SAFETY: as in `verify`.
        let code = unsafe {
            gv_xmlsec_sign(
                xml.as_ptr().cast(),
                Self::len(xml.len())?,
                id.as_ptr(),
                alg,
                key_pem.as_ptr(),
                Self::len(key_pem.len())?,
                cert_pem.as_ptr(),
                Self::len(cert_pem.len())?,
                &mut out.0,
                &mut out.1,
            )
        };
        if code != 0 {
            return Err(XmlSecError::from_code(code));
        }
        Ok(out.to_vec())
    }
}
