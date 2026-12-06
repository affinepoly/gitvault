//! Port to the gpgverify service (`lib/gpg_verify.rb`,
//! `lib/gpg_verify/errors.rb`).
//!
//! Legacy parses and verifies OpenPGP data in a separate service over
//! msgpack/HTTP: `decode_public_keys`, `signature_issuer_key_ids` and
//! `batch_verify`. No OpenPGP crate is available offline, so the rewrite keeps
//! that boundary as a port; an HTTP adapter belongs in `crates/adapters`.
//! [`MemGpgVerify`] is a scripted adapter for tests.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;

/// `[epoch, utc_offset]` as gpgverify returns times.
pub type GpgTime = (i64, i32);

/// `usage` in a decoded key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyUsage {
    pub signing: bool,
    pub encrypt_communications: bool,
    pub encrypt_storage: bool,
    pub certification: bool,
}

/// A decoded primary key or subkey.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedKey {
    /// The binary public key packet (`raw_data`).
    pub raw_data: Vec<u8>,
    /// The binary fingerprint; the key id is its last 8 bytes.
    pub fingerprint: Vec<u8>,
    pub created_at: Option<GpgTime>,
    pub expiration_at: Option<GpgTime>,
    pub usage: KeyUsage,
    pub revoked: bool,
    /// Revoked with reason "key compromised".
    pub compromised: bool,
}

/// A subkey gpgverify could not validate (`bad_subkeys`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadSubkey {
    pub subkey_id: Vec<u8>,
    pub error: String,
}

/// One element of `decode_public_keys`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DecodedPublicKey {
    pub primary_key: Option<DecodedKey>,
    pub subkeys: Vec<DecodedKey>,
    pub bad_subkeys: Vec<BadSubkey>,
    /// Emails of the user ids (`user_ids[*]["email"]`).
    pub user_id_emails: Vec<String>,
}

/// gpgverify `errors.go` codes, in `iota` order (errors.rb:85-101).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerErrorCode {
    Unknown,
    MsgPack,
    OpenPgp,
    BadContentType,
    BadBody,
    NoPgpPackets,
    MultipleKeys,
    NoPrimaryKey,
    NoIdentities,
    NoUserId,
    RawPublicKeyDecode,
    RawSignatureDecode,
    Hash,
    Earthsmoke,
    RevokedKey,
    PrivateKey,
    UnsupportedAlgorithm,
    /// A code legacy does not know (`subclass_for_code` falls back to
    /// `ServerError`, whose message is not shown).
    Other(i64),
}

impl ServerErrorCode {
    pub fn from_code(code: i64) -> Self {
        use ServerErrorCode::*;
        const ALL: [ServerErrorCode; 17] = [
            Unknown,
            MsgPack,
            OpenPgp,
            BadContentType,
            BadBody,
            NoPgpPackets,
            MultipleKeys,
            NoPrimaryKey,
            NoIdentities,
            NoUserId,
            RawPublicKeyDecode,
            RawSignatureDecode,
            Hash,
            Earthsmoke,
            RevokedKey,
            PrivateKey,
            UnsupportedAlgorithm,
        ];
        usize::try_from(code).ok().and_then(|i| ALL.get(i).copied()).unwrap_or(Other(code))
    }

    /// `message_is_user_safe`.
    pub fn message_is_user_safe(self) -> bool {
        !matches!(self, Self::Unknown | Self::MsgPack | Self::OpenPgp | Self::Other(_))
    }
}

/// `GpgVerify::Error` and subclasses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GpgVerifyError {
    /// `Unavailable`: 502/404, transport errors, open circuit breaker.
    Unavailable,
    /// `BadResponse`: an unexpected content type.
    BadResponse,
    /// `ServerError`: an application error from gpgverify.
    Server { code: ServerErrorCode, message: String },
}

/// `Error#user_message`.
pub const GENERIC_USER_MESSAGE: &str = "We got an error adding your GPG key. Please verify the input is a valid GPG key.";

impl GpgVerifyError {
    /// The message shown to the user (`user_message`).
    pub fn user_message(&self) -> String {
        match self {
            GpgVerifyError::Unavailable => "Our GPG service is currently offline. Try again later.".into(),
            GpgVerifyError::BadResponse => "We're having trouble talking to your GPG service. Try again later.".into(),
            GpgVerifyError::Server { code, message } if code.message_is_user_safe() => message.clone(),
            GpgVerifyError::Server { .. } => GENERIC_USER_MESSAGE.into(),
        }
    }
}

/// `GpgVerify::VALID` / `INVALID`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyResult {
    Valid,
    Invalid,
}

/// One `batch_verify` request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyRequest {
    pub id: String,
    pub signature: String,
    pub message: Vec<u8>,
    pub key_id: Vec<u8>,
    pub public_key: Vec<u8>,
}

/// The gpgverify service.
pub trait GpgVerify: Send + Sync {
    /// `decode_public_keys`: one result per armored key, in order.
    fn decode_public_keys<'a>(
        &'a self,
        armored: &'a [String],
    ) -> impl Future<Output = Result<Vec<DecodedPublicKey>, GpgVerifyError>> + Send + 'a;

    /// `signature_issuer_key_ids`: the binary key id per signature, `None`
    /// when a signature cannot be parsed.
    fn signature_issuer_key_ids<'a>(
        &'a self,
        signatures: &'a [String],
    ) -> impl Future<Output = Result<Vec<Option<Vec<u8>>>, GpgVerifyError>> + Send + 'a;

    /// `batch_verify`: results by request id.
    fn batch_verify<'a>(
        &'a self,
        requests: &'a [VerifyRequest],
    ) -> impl Future<Output = Result<HashMap<String, VerifyResult>, GpgVerifyError>> + Send + 'a;
}

/// Scripted gpgverify for tests: answers by exact input.
#[derive(Default)]
pub struct MemGpgVerify {
    pub keys: Mutex<HashMap<String, DecodedPublicKey>>,
    /// Signature text to issuer key id.
    pub issuers: Mutex<HashMap<String, Vec<u8>>>,
    /// `(signature, message)` pairs that verify.
    pub valid: Mutex<Vec<(String, Vec<u8>)>>,
    /// When set, every call fails with this error.
    pub fail: Mutex<Option<GpgVerifyError>>,
}

impl MemGpgVerify {
    fn failure(&self) -> Result<(), GpgVerifyError> {
        match self.fail.lock().expect("lock").clone() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

impl GpgVerify for MemGpgVerify {
    async fn decode_public_keys(&self, armored: &[String]) -> Result<Vec<DecodedPublicKey>, GpgVerifyError> {
        self.failure()?;
        let keys = self.keys.lock().expect("lock");
        armored
            .iter()
            .map(|a| {
                keys.get(a).cloned().ok_or(GpgVerifyError::Server {
                    code: ServerErrorCode::NoPgpPackets,
                    message: "no PGP packets found".into(),
                })
            })
            .collect()
    }

    async fn signature_issuer_key_ids(&self, signatures: &[String]) -> Result<Vec<Option<Vec<u8>>>, GpgVerifyError> {
        self.failure()?;
        let issuers = self.issuers.lock().expect("lock");
        Ok(signatures.iter().map(|s| issuers.get(s).cloned()).collect())
    }

    async fn batch_verify(&self, requests: &[VerifyRequest]) -> Result<HashMap<String, VerifyResult>, GpgVerifyError> {
        self.failure()?;
        let valid = self.valid.lock().expect("lock");
        Ok(requests
            .iter()
            .map(|r| {
                let ok = valid.iter().any(|(s, m)| *s == r.signature && *m == r.message);
                (r.id.clone(), if ok { VerifyResult::Valid } else { VerifyResult::Invalid })
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_messages() {
        assert_eq!(GpgVerifyError::Unavailable.user_message(), "Our GPG service is currently offline. Try again later.");
        let safe = GpgVerifyError::Server { code: ServerErrorCode::from_code(5), message: "no packets".into() };
        assert_eq!(safe.user_message(), "no packets");
        let unsafe_ = GpgVerifyError::Server { code: ServerErrorCode::from_code(2), message: "openpgp: x".into() };
        assert_eq!(unsafe_.user_message(), GENERIC_USER_MESSAGE);
        assert_eq!(ServerErrorCode::from_code(99), ServerErrorCode::Other(99));
        assert!(!ServerErrorCode::Other(99).message_is_user_safe());
    }
}
