//! SSH signatures (`SSHSIG`, the format `git` uses for SSH commit signing).
//!
//! Ports `SSHData::Signature` (`ssh_data-2.0.0/lib/ssh_data/signature.rb`),
//! the PEM helpers (`encoding.rb:143-180`), the per-key `verify` methods and
//! the security-key signing blob (`public_key/security_key.rb`).
//!
//! Verification uses `ring`. It covers Ed25519, ECDSA P-256 and P-384,
//! RSA (`rsa-sha2-256`, `rsa-sha2-512`, 2048 to 8192 bits) and both
//! security-key types. ECDSA P-521 and RSA moduli under 2048 bits are not
//! supported by `ring` and report [`SigError::Unsupported`].

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ring::signature::{self as rs, UnparsedPublicKey};
use sha2::{Digest, Sha256, Sha512};

use super::curve::Curve;
use super::wire::{put_string, Reader};
use super::{Algo, DecodeError, Material, SshPublicKey};

pub const PEM_TYPE: &str = "SSH SIGNATURE";
const PREAMBLE: &[u8] = b"SSHSIG";

/// Why a signature could not be checked. All are `SSHData::Error`s in legacy
/// (`GitSigning::SSH` turns them into `malformed_signature`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigError {
    Decode(DecodeError),
    /// Bad PEM header, footer or base64.
    BadPem,
    /// Version, hash algorithm, empty namespace, RSA SHA-1, unknown key type.
    Unsupported,
    /// The signature algorithm does not belong to the key.
    BadSignatureAlgorithm,
}

impl From<DecodeError> for SigError {
    fn from(e: DecodeError) -> Self {
        SigError::Decode(e)
    }
}

/// The key inside a signature: a plain key or a certificate's key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignerKey {
    Key(SshPublicKey),
    /// An OpenSSH certificate; holds the certified key.
    Certificate(SshPublicKey),
}

impl SignerKey {
    pub fn key(&self) -> &SshPublicKey {
        match self {
            SignerKey::Key(k) | SignerKey::Certificate(k) => k,
        }
    }
}

/// A parsed `SSHSIG` blob.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshSignature {
    pub version: u32,
    pub publickey: Vec<u8>,
    pub namespace: Vec<u8>,
    pub reserved: Vec<u8>,
    pub hash_algorithm: String,
    pub signature: Vec<u8>,
}

/// `Encoding.pem_type`: the type from the first line.
fn pem_type(pem: &str) -> Option<&str> {
    let head = pem.split('\n').next()?.trim();
    head.strip_prefix("-----BEGIN ")?.strip_suffix("-----")
}

/// `Encoding.decode_pem`.
fn decode_pem(pem: &str, ty: &str) -> Result<Vec<u8>, SigError> {
    let mut lines: Vec<&str> = pem.split('\n').map(str::trim).collect();
    // Ruby's String#split drops trailing empty strings.
    while lines.last() == Some(&"") {
        lines.pop();
    }
    if lines.is_empty() || lines.remove(0) != format!("-----BEGIN {ty}-----") {
        return Err(SigError::BadPem);
    }
    if lines.pop() != Some(&format!("-----END {ty}-----")) {
        return Err(SigError::BadPem);
    }
    STANDARD.decode(lines.concat()).map_err(|_| SigError::BadPem)
}

impl SshSignature {
    /// `Signature.parse_pem`.
    pub fn parse_pem(pem: &str) -> Result<Self, SigError> {
        if pem_type(pem) != Some(PEM_TYPE) {
            return Err(SigError::BadPem);
        }
        Self::parse_blob(&decode_pem(pem, PEM_TYPE)?)
    }

    /// `Signature.parse_blob` and `initialize` checks.
    pub fn parse_blob(blob: &[u8]) -> Result<Self, SigError> {
        let mut r = Reader::new(blob);
        if r.bytes(PREAMBLE.len()).map_err(SigError::from)? != PREAMBLE {
            return Err(DecodeError::BadFormat.into());
        }
        let version = r.u32()?;
        let publickey = r.string()?.to_vec();
        let namespace = r.string()?.to_vec();
        let reserved = r.string()?.to_vec();
        let hash_algorithm = String::from_utf8_lossy(r.string()?).into_owned();
        let signature = r.string()?.to_vec();
        if !r.is_empty() {
            return Err(DecodeError::TrailingData.into());
        }
        if version != 1 {
            return Err(SigError::Unsupported);
        }
        if hash_algorithm != "sha256" && hash_algorithm != "sha512" {
            return Err(SigError::Unsupported);
        }
        if namespace.is_empty() {
            return Err(SigError::Unsupported);
        }
        Ok(Self { version, publickey, namespace, reserved, hash_algorithm, signature })
    }

    /// `public_key`: a key or a certificate (`load_public_key`).
    pub fn public_key(&self) -> Result<SignerKey, SigError> {
        let algo = Reader::new(&self.publickey).string()?;
        if Algo::from_id(algo).is_some() {
            return Ok(SignerKey::Key(SshPublicKey::parse_rfc4253(&self.publickey)?));
        }
        let algo = std::str::from_utf8(algo).map_err(|_| SigError::Unsupported)?;
        match algo.strip_suffix("-cert-v01@openssh.com") {
            Some(base) => Ok(SignerKey::Certificate(parse_certificate_key(&self.publickey, base)?)),
            None => Err(SigError::Unsupported),
        }
    }

    /// The signed blob (`verify`, signature.rb:69-75).
    fn signed_blob(&self, message: &[u8]) -> Vec<u8> {
        let digest: Vec<u8> = match self.hash_algorithm.as_str() {
            "sha512" => Sha512::digest(message).to_vec(),
            _ => Sha256::digest(message).to_vec(),
        };
        let mut blob = PREAMBLE.to_vec();
        put_string(&mut blob, &self.namespace);
        put_string(&mut blob, &self.reserved);
        put_string(&mut blob, self.hash_algorithm.as_bytes());
        put_string(&mut blob, &digest);
        blob
    }

    /// `verify(message, user_presence_required: false)`.
    pub fn verify(&self, message: &[u8]) -> Result<bool, SigError> {
        let signer = self.public_key()?;
        let key = signer.key();
        let blob = self.signed_blob(message);
        verify_key(key, &blob, &self.signature)
    }
}

/// Reads the certified key from an OpenSSH certificate: algorithm, nonce,
/// key fields, then the certificate fields (which must all be present).
fn parse_certificate_key(raw: &[u8], base_algo: &str) -> Result<SshPublicKey, SigError> {
    let algo = match base_algo {
        "ssh-rsa" => Algo::Rsa,
        "ssh-dss" => Algo::Dsa,
        "ecdsa-sha2-nistp256" => Algo::EcdsaP256,
        "ecdsa-sha2-nistp384" => Algo::EcdsaP384,
        "ecdsa-sha2-nistp521" => Algo::EcdsaP521,
        "ssh-ed25519" => Algo::Ed25519,
        "sk-ecdsa-sha2-nistp256@openssh.com" => Algo::SkEcdsaP256,
        "sk-ssh-ed25519@openssh.com" => Algo::SkEd25519,
        _ => return Err(SigError::Unsupported),
    };
    let mut r = Reader::new(raw);
    r.string()?; // algo
    r.string()?; // nonce
    // Re-frame the key fields with the plain algorithm name.
    let start = raw.len() - r.remaining().len();
    let mut framed = Vec::new();
    put_string(&mut framed, algo.id().as_bytes());
    framed.extend_from_slice(&raw[start..]);
    let mut kr = Reader::new(&framed);
    let key = SshPublicKey::read(&mut kr)?;
    let mut rest = Reader::new(kr.remaining());
    rest.bytes(8)?; // serial
    rest.u32()?; // type
    rest.string()?; // key id
    rest.string()?; // valid principals
    rest.bytes(16)?; // valid after, valid before
    for _ in 0..5 {
        rest.string()?; // critical options, extensions, reserved, signature key, signature
    }
    if !rest.is_empty() {
        return Err(DecodeError::TrailingData.into());
    }
    Ok(key)
}

fn fixed_ecdsa(sig: &[u8], curve: Curve) -> Result<Vec<u8>, SigError> {
    let mut r = Reader::new(sig);
    let n = curve.field_len();
    let mut out = Vec::with_capacity(2 * n);
    for _ in 0..2 {
        let v = r.mpint()?;
        let bytes = v.magnitude().to_bytes_be();
        if bytes.len() > n {
            return Err(DecodeError::BadKey.into());
        }
        out.extend(std::iter::repeat_n(0u8, n - bytes.len()));
        out.extend_from_slice(&bytes);
    }
    if !r.is_empty() {
        return Err(DecodeError::TrailingData.into());
    }
    Ok(out)
}

fn ecdsa_alg(curve: Curve) -> Result<&'static rs::EcdsaVerificationAlgorithm, SigError> {
    match curve {
        Curve::P256 => Ok(&rs::ECDSA_P256_SHA256_FIXED),
        Curve::P384 => Ok(&rs::ECDSA_P384_SHA384_FIXED),
        Curve::P521 => Err(SigError::Unsupported),
    }
}

/// Uncompressed SEC1 point for `ring` (which refuses compressed points).
fn uncompressed(point: &[u8]) -> Result<Vec<u8>, SigError> {
    if point.first() == Some(&4) {
        Ok(point.to_vec())
    } else {
        Err(SigError::Unsupported)
    }
}

/// Signature algorithm, raw signature, signed blob.
type SkParts = (Vec<u8>, Vec<u8>, Vec<u8>);

/// `SecurityKey#build_signing_blob`.
fn sk_blob(application: &[u8], signed: &[u8], signature: &[u8]) -> Result<SkParts, SigError> {
    let mut r = Reader::new(signature);
    let algo = r.string()?.to_vec();
    let raw = r.string()?.to_vec();
    let flags = r.u8()?;
    let counter = r.u32()?;
    if !r.is_empty() {
        return Err(DecodeError::TrailingData.into());
    }
    let mut blob = Sha256::digest(application).to_vec();
    blob.push(flags);
    blob.extend_from_slice(&counter.to_be_bytes());
    blob.extend_from_slice(&Sha256::digest(signed));
    Ok((algo, raw, blob))
}

/// The key's `verify(signed_data, signature)`.
fn verify_key(key: &SshPublicKey, signed: &[u8], signature: &[u8]) -> Result<bool, SigError> {
    match &key.material {
        Material::Ed25519 { pk } => {
            let mut r = Reader::new(signature);
            let algo = r.string()?;
            let raw = r.string()?;
            if algo != Algo::Ed25519.id().as_bytes() {
                return Err(SigError::BadSignatureAlgorithm);
            }
            Ok(UnparsedPublicKey::new(&rs::ED25519, pk).verify(signed, raw).is_ok())
        }
        Material::Ecdsa { curve, point } => {
            let mut r = Reader::new(signature);
            let algo = r.string()?;
            let raw = r.string()?;
            if algo != key.algo.id().as_bytes() {
                return Err(SigError::BadSignatureAlgorithm);
            }
            let fixed = fixed_ecdsa(raw, *curve)?;
            let pk = uncompressed(point)?;
            Ok(UnparsedPublicKey::new(ecdsa_alg(*curve)?, pk).verify(signed, &fixed).is_ok())
        }
        Material::Rsa { e, n } => {
            let mut r = Reader::new(signature);
            let algo = r.string()?;
            let raw = r.string()?;
            // PERMITTED_RSA_SIGNATURE_ALGORITHMS (signature.rb:13-16).
            let params: &rs::RsaParameters = match algo {
                b"rsa-sha2-256" => &rs::RSA_PKCS1_2048_8192_SHA256,
                b"rsa-sha2-512" => &rs::RSA_PKCS1_2048_8192_SHA512,
                _ => return Err(SigError::Unsupported),
            };
            if n.bits() < 2048 {
                return Err(SigError::Unsupported);
            }
            // OpenSSH pads a short signature with leading zeros (rsa.rb:40-44).
            let n_len = n.to_bytes_be().len();
            let mut sig = raw.to_vec();
            if sig.len() < n_len {
                let mut padded = vec![0u8; n_len - sig.len()];
                padded.extend_from_slice(&sig);
                sig = padded;
            }
            let comps = rs::RsaPublicKeyComponents { n: n.to_bytes_be(), e: e.to_bytes_be() };
            Ok(comps.verify(params, signed, &sig).is_ok())
        }
        Material::SkEd25519 { pk, application } => {
            let (algo, raw, blob) = sk_blob(application, signed, signature)?;
            if algo != Algo::SkEd25519.id().as_bytes() {
                return Err(SigError::BadSignatureAlgorithm);
            }
            Ok(UnparsedPublicKey::new(&rs::ED25519, pk).verify(&blob, &raw).is_ok())
        }
        Material::SkEcdsa { curve, point, application } => {
            let (algo, raw, blob) = sk_blob(application, signed, signature)?;
            if algo != Algo::SkEcdsaP256.id().as_bytes() {
                return Err(SigError::BadSignatureAlgorithm);
            }
            let fixed = fixed_ecdsa(&raw, *curve)?;
            let pk = uncompressed(point)?;
            Ok(UnparsedPublicKey::new(ecdsa_alg(*curve)?, pk).verify(&blob, &fixed).is_ok())
        }
        Material::Dsa { .. } => Err(SigError::Unsupported),
    }
}

/// Builds an armored `SSHSIG` (tests and fixtures).
pub fn armor(sig: &SshSignature) -> String {
    let mut blob = PREAMBLE.to_vec();
    blob.extend_from_slice(&sig.version.to_be_bytes());
    put_string(&mut blob, &sig.publickey);
    put_string(&mut blob, &sig.namespace);
    put_string(&mut blob, &sig.reserved);
    put_string(&mut blob, sig.hash_algorithm.as_bytes());
    put_string(&mut blob, &sig.signature);
    let b64 = STANDARD.encode(blob);
    let lines: Vec<&str> =
        b64.as_bytes().chunks(70).map(|c| std::str::from_utf8(c).expect("base64 is ascii")).collect();
    format!("-----BEGIN {PEM_TYPE}-----\n{}\n-----END {PEM_TYPE}-----\n", lines.join("\n"))
}

/// Signs `message` in `namespace` with an Ed25519 key pair (tests).
pub fn sign_ed25519(pair: &rs::Ed25519KeyPair, namespace: &str, message: &[u8]) -> String {
    use ring::signature::KeyPair;
    let key = SshPublicKey { algo: Algo::Ed25519, material: Material::Ed25519 { pk: pair.public_key().as_ref().to_vec() } };
    let mut sig = SshSignature {
        version: 1,
        publickey: key.rfc4253(),
        namespace: namespace.as_bytes().to_vec(),
        reserved: Vec::new(),
        hash_algorithm: "sha512".into(),
        signature: Vec::new(),
    };
    let blob = sig.signed_blob(message);
    let raw = pair.sign(&blob);
    let mut encoded = Vec::new();
    put_string(&mut encoded, Algo::Ed25519.id().as_bytes());
    put_string(&mut encoded, raw.as_ref());
    sig.signature = encoded;
    armor(&sig)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    fn pair() -> Ed25519KeyPair {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap()
    }

    #[test]
    fn ed25519_round_trip() {
        let kp = pair();
        let pem = sign_ed25519(&kp, "git", b"tree abc\n");
        let sig = SshSignature::parse_pem(&pem).unwrap();
        assert_eq!(sig.namespace, b"git");
        assert_eq!(sig.verify(b"tree abc\n"), Ok(true));
        assert_eq!(sig.verify(b"tree abd\n"), Ok(false));
        let SignerKey::Key(k) = sig.public_key().unwrap() else { panic!() };
        assert_eq!(k.material, Material::Ed25519 { pk: kp.public_key().as_ref().to_vec() });
    }

    #[test]
    fn bad_pem() {
        assert_eq!(SshSignature::parse_pem("-----BEGIN PGP SIGNATURE-----\nabc\n-----END PGP SIGNATURE-----"), Err(SigError::BadPem));
        assert_eq!(SshSignature::parse_pem("-----BEGIN SSH SIGNATURE-----\n!!\n-----END SSH SIGNATURE-----"), Err(SigError::BadPem));
        let kp = pair();
        let pem = sign_ed25519(&kp, "", b"x");
        assert_eq!(SshSignature::parse_pem(&pem), Err(SigError::Unsupported));
    }
}
