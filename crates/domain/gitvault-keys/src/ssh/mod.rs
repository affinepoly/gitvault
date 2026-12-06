//! OpenSSH public keys: parsing, fingerprints and key sizes.
//!
//! Ports `SSHData::PublicKey.parse_openssh` and the key classes in
//! `vendor/gems/.../ssh_data-2.0.0/lib/ssh_data/public_key/*.rb`, plus
//! `key_bit_length` from
//! `packages/authentication/app/models/public_key/shared_validations.rb:100-120`.

pub mod curve;
pub mod sig;
pub mod wire;

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;
use num_bigint::{BigInt, BigUint, Sign};
use sha2::{Digest, Sha256};

use self::curve::Curve;
use self::wire::{put_mpint, put_string, Reader};
use crate::md5::md5;

/// `SSHData::Error` subclasses raised while decoding. Every variant maps to
/// the same validation message; the variant is for logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// `key_parts`: fewer than two fields, or bad base64 (`ssh_data.rb:13-26`).
    BadFormat,
    /// The algorithm in the text differs from the one in the blob.
    AlgoMismatch,
    /// `AlgorithmError` / "unkown algo".
    UnknownAlgo,
    /// "unexpected trailing data".
    TrailingData,
    /// "data too short".
    TooShort,
    /// Bad key material: wrong curve, point not on the curve, bad Ed25519
    /// length, negative RSA/DSA integers.
    BadKey,
}

/// `SSHData::PublicKey::ALGO_*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Algo {
    Rsa,
    Dsa,
    EcdsaP256,
    EcdsaP384,
    EcdsaP521,
    Ed25519,
    SkEcdsaP256,
    SkEd25519,
}

impl Algo {
    pub const ALL: [Algo; 8] = [
        Algo::Rsa,
        Algo::Dsa,
        Algo::EcdsaP256,
        Algo::EcdsaP384,
        Algo::EcdsaP521,
        Algo::Ed25519,
        Algo::SkEcdsaP256,
        Algo::SkEd25519,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Algo::Rsa => "ssh-rsa",
            Algo::Dsa => "ssh-dss",
            Algo::EcdsaP256 => "ecdsa-sha2-nistp256",
            Algo::EcdsaP384 => "ecdsa-sha2-nistp384",
            Algo::EcdsaP521 => "ecdsa-sha2-nistp521",
            Algo::Ed25519 => "ssh-ed25519",
            Algo::SkEcdsaP256 => "sk-ecdsa-sha2-nistp256@openssh.com",
            Algo::SkEd25519 => "sk-ssh-ed25519@openssh.com",
        }
    }

    pub fn from_id(id: &[u8]) -> Option<Self> {
        Algo::ALL.into_iter().find(|a| a.id().as_bytes() == id)
    }

    fn curve(self) -> Option<Curve> {
        match self {
            Algo::EcdsaP256 | Algo::SkEcdsaP256 => Some(Curve::P256),
            Algo::EcdsaP384 => Some(Curve::P384),
            Algo::EcdsaP521 => Some(Curve::P521),
            _ => None,
        }
    }
}

/// The key material per algorithm (`*_KEY_FIELDS`, encoding.rb:58-94).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Material {
    Rsa { e: BigUint, n: BigUint },
    Dsa { p: BigUint, q: BigUint, g: BigUint, y: BigUint },
    Ecdsa { curve: Curve, point: Vec<u8> },
    Ed25519 { pk: Vec<u8> },
    SkEcdsa { curve: Curve, point: Vec<u8>, application: Vec<u8> },
    SkEd25519 { pk: Vec<u8>, application: Vec<u8> },
}

/// A parsed public key (`SSHData::PublicKey::Base`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshPublicKey {
    pub algo: Algo,
    pub material: Material,
}

fn unsigned(n: BigInt) -> Result<BigUint, DecodeError> {
    match n.sign() {
        Sign::Minus => Err(DecodeError::BadKey),
        _ => Ok(n.magnitude().clone()),
    }
}

impl SshPublicKey {
    /// `SSHData::PublicKey.parse_openssh` (`public_key.rb:31-40`).
    pub fn parse_openssh(key: &str) -> Result<Self, DecodeError> {
        let (algo, raw) = key_parts(key)?;
        let parsed = Self::parse_rfc4253(&raw)?;
        if parsed.algo.id() != algo {
            return Err(DecodeError::AlgoMismatch);
        }
        Ok(parsed)
    }

    /// `parse_rfc4253` (`public_key.rb:50-58`): the whole blob must be read.
    pub fn parse_rfc4253(raw: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader::new(raw);
        let key = Self::read(&mut r)?;
        if !r.is_empty() {
            return Err(DecodeError::TrailingData);
        }
        Ok(key)
    }

    /// `decode_public_key` then `from_data`.
    pub fn read(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let algo = Algo::from_id(r.string()?).ok_or(DecodeError::UnknownAlgo)?;
        let material = match algo {
            Algo::Rsa => {
                let e = unsigned(r.mpint()?)?;
                let n = unsigned(r.mpint()?)?;
                Material::Rsa { e, n }
            }
            Algo::Dsa => Material::Dsa {
                p: unsigned(r.mpint()?)?,
                q: unsigned(r.mpint()?)?,
                g: unsigned(r.mpint()?)?,
                y: unsigned(r.mpint()?)?,
            },
            Algo::EcdsaP256 | Algo::EcdsaP384 | Algo::EcdsaP521 | Algo::SkEcdsaP256 => {
                let curve_name = r.string()?;
                let point = r.string()?.to_vec();
                let application = if algo == Algo::SkEcdsaP256 { Some(r.string()?.to_vec()) } else { None };
                // ECDSA.check_algorithm!: the curve must match the algorithm.
                let curve = algo.curve().expect("ecdsa algo");
                if Curve::from_ssh_name(curve_name) != Some(curve) {
                    return Err(DecodeError::BadKey);
                }
                if !curve.valid_point(&point) {
                    return Err(DecodeError::BadKey);
                }
                match application {
                    Some(application) => Material::SkEcdsa { curve, point, application },
                    None => Material::Ecdsa { curve, point },
                }
            }
            Algo::Ed25519 | Algo::SkEd25519 => {
                let pk = r.string()?.to_vec();
                // Ed25519::VerifyKey.new requires 32 bytes.
                if pk.len() != 32 {
                    return Err(DecodeError::BadKey);
                }
                if algo == Algo::SkEd25519 {
                    Material::SkEd25519 { pk, application: r.string()?.to_vec() }
                } else {
                    Material::Ed25519 { pk }
                }
            }
        };
        Ok(Self { algo, material })
    }

    /// `rfc4253`: the canonical binary encoding (mpints re-encoded minimally).
    pub fn rfc4253(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_string(&mut out, self.algo.id().as_bytes());
        let mp = |out: &mut Vec<u8>, n: &BigUint| put_mpint(out, &BigInt::from(n.clone()));
        match &self.material {
            Material::Rsa { e, n } => {
                mp(&mut out, e);
                mp(&mut out, n);
            }
            Material::Dsa { p, q, g, y } => {
                for v in [p, q, g, y] {
                    mp(&mut out, v);
                }
            }
            Material::Ecdsa { curve, point } => {
                put_string(&mut out, curve.ssh_name().as_bytes());
                put_string(&mut out, point);
            }
            Material::SkEcdsa { curve, point, application } => {
                put_string(&mut out, curve.ssh_name().as_bytes());
                put_string(&mut out, point);
                put_string(&mut out, application);
            }
            Material::Ed25519 { pk } => put_string(&mut out, pk),
            Material::SkEd25519 { pk, application } => {
                put_string(&mut out, pk);
                put_string(&mut out, application);
            }
        }
        out
    }

    /// `fingerprint`: base64 SHA-256 of the blob without padding, as stored
    /// in `fingerprint_sha256` (no `SHA256:` prefix).
    pub fn fingerprint_sha256(&self) -> String {
        STANDARD_NO_PAD.encode(Sha256::digest(self.rfc4253()))
    }

    /// `fingerprint(md5: true)`: colon-separated hex MD5.
    pub fn fingerprint_md5(&self) -> String {
        md5(&self.rfc4253()).iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":")
    }

    /// `openssh`: `<algo> <base64>`.
    pub fn openssh(&self) -> String {
        format!("{} {}", self.algo.id(), STANDARD.encode(self.rfc4253()))
    }

    /// `key_bit_length` (shared_validations.rb:100-120).
    pub fn bit_length(&self) -> u64 {
        match &self.material {
            Material::Rsa { n, .. } => n.bits(),
            Material::Dsa { p, .. } => p.bits(),
            Material::Ecdsa { curve, .. } => u64::from(curve.bits()),
            Material::SkEcdsa { .. } | Material::Ed25519 { .. } | Material::SkEd25519 { .. } => 256,
        }
    }
}

/// `SSHData.key_parts` (`ssh_data.rb:13-26`): `algo base64 [comment]`,
/// split on runs of whitespace after stripping.
pub fn key_parts(key: &str) -> Result<(String, Vec<u8>), DecodeError> {
    let mut parts = key.split_ascii_whitespace();
    let (Some(algo), Some(b64)) = (parts.next(), parts.next()) else {
        return Err(DecodeError::BadFormat);
    };
    let raw = STANDARD.decode(b64).map_err(|_| DecodeError::BadFormat)?;
    Ok((algo.to_owned(), raw))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// `ssh-keygen -t ed25519` public key.
    pub const ED25519: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl user@host";

    pub fn rsa_key(n: &BigUint, e: u32) -> String {
        let mut blob = Vec::new();
        put_string(&mut blob, b"ssh-rsa");
        put_mpint(&mut blob, &BigInt::from(e));
        put_mpint(&mut blob, &BigInt::from(n.clone()));
        format!("ssh-rsa {}", STANDARD.encode(blob))
    }

    #[test]
    fn parses_ed25519() {
        let k = SshPublicKey::parse_openssh(ED25519).unwrap();
        assert_eq!(k.algo, Algo::Ed25519);
        assert_eq!(k.bit_length(), 256);
        assert_eq!(k.openssh(), ED25519.rsplit_once(' ').unwrap().0);
        assert_eq!(k.fingerprint_sha256().len(), 43);
        assert_eq!(k.fingerprint_md5().len(), 47);
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(SshPublicKey::parse_openssh(""), Err(DecodeError::BadFormat));
        assert_eq!(SshPublicKey::parse_openssh("ssh-rsa !!!"), Err(DecodeError::BadFormat));
        let mismatch = ED25519.replace("ssh-ed25519 A", "ssh-rsa A");
        assert_eq!(SshPublicKey::parse_openssh(&mismatch), Err(DecodeError::AlgoMismatch));
        let mut blob = Vec::new();
        put_string(&mut blob, b"ssh-foo");
        assert_eq!(SshPublicKey::parse_rfc4253(&blob), Err(DecodeError::UnknownAlgo));
        let mut blob = Vec::new();
        put_string(&mut blob, b"ssh-ed25519");
        put_string(&mut blob, &[1; 31]);
        assert_eq!(SshPublicKey::parse_rfc4253(&blob), Err(DecodeError::BadKey));
        let mut blob = Vec::new();
        put_string(&mut blob, b"ssh-ed25519");
        put_string(&mut blob, &[1; 32]);
        blob.push(0);
        assert_eq!(SshPublicKey::parse_rfc4253(&blob), Err(DecodeError::TrailingData));
    }

    #[test]
    fn rsa_bits_and_canonical_fingerprint() {
        let n = (BigUint::from(1u32) << 2047u32) + BigUint::from(12345u32);
        let k = SshPublicKey::parse_openssh(&rsa_key(&n, 65537)).unwrap();
        assert_eq!(k.bit_length(), 2048);
        // A non-minimal mpint encodes the same key and fingerprint.
        let mut blob = Vec::new();
        put_string(&mut blob, b"ssh-rsa");
        put_string(&mut blob, &[0, 0, 1, 0, 1]);
        put_mpint(&mut blob, &BigInt::from(n.clone()));
        let k2 = SshPublicKey::parse_rfc4253(&blob).unwrap();
        assert_eq!(k.fingerprint_sha256(), k2.fingerprint_sha256());
    }
}
