//! Response bodies (`app/api/serializer/user_dependency.rb:429-540`).

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::Serialize;

use gitvault_api::shared::time::xmlschema;
use gitvault_keys::gpg::GpgKey;
use gitvault_keys::public_key::PublicKey;
use gitvault_keys::signing_key::SigningKey;

/// `time(t)`: xmlschema in UTC.
pub fn time(t: Option<i64>) -> Option<String> {
    t.map(xmlschema)
}

/// A raw `Time` encoded by ActiveSupport (`xmlschema(3)`), as the signing
/// and GPG serializers do.
pub fn as_json_time(t: i64) -> String {
    let s = xmlschema(t);
    format!("{}.000Z", s.trim_end_matches('Z'))
}

/// `public_key_hash(key, simple: true)`.
#[derive(Serialize)]
pub struct SimplePublicKey {
    pub id: u64,
    pub key: String,
    pub created_at: Option<String>,
    pub last_used: Option<String>,
}

/// `public_key_hash(key)` for a user key.
#[derive(Serialize)]
pub struct FullPublicKey {
    pub id: u64,
    pub key: String,
    pub created_at: Option<String>,
    pub last_used: Option<String>,
    pub url: String,
    pub title: String,
    pub verified: bool,
    pub read_only: bool,
}

pub fn simple_public_key(k: &PublicKey) -> SimplePublicKey {
    SimplePublicKey { id: k.id, key: k.key.clone(), created_at: time(Some(k.created_at)), last_used: time(k.accessed_at) }
}

pub fn public_key(api_base: &str, k: &PublicKey) -> FullPublicKey {
    FullPublicKey {
        id: k.id,
        key: k.key.clone(),
        created_at: time(Some(k.created_at)),
        last_used: time(k.accessed_at),
        url: format!("{api_base}/user/keys/{}", k.id),
        title: k.title(),
        verified: k.verified(),
        read_only: k.read_only,
    }
}

/// `signing_key_hash`.
#[derive(Serialize)]
pub struct SigningKeyBody {
    pub id: u64,
    pub key: String,
    pub title: String,
    pub created_at: String,
}

pub fn signing_key(k: &SigningKey) -> SigningKeyBody {
    SigningKeyBody { id: k.id, key: k.key.clone(), title: k.title(), created_at: as_json_time(k.created_at) }
}

#[derive(Serialize)]
pub struct EmailBody {
    pub email: String,
    pub verified: bool,
}

/// `gpg_key_hash`; `name` only when present.
#[derive(Serialize)]
pub struct GpgKeyBody {
    pub id: u64,
    pub primary_key_id: Option<u64>,
    pub key_id: String,
    pub raw_key: Option<String>,
    pub public_key: String,
    pub emails: Vec<EmailBody>,
    pub subkeys: Vec<GpgKeyBody>,
    pub can_sign: bool,
    pub can_encrypt_comms: bool,
    pub can_encrypt_storage: bool,
    pub can_certify: bool,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub revoked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// `verified(email)` decides each email's `verified`.
pub fn gpg_key(k: &GpgKey, subkeys: &[GpgKey], verified: &dyn Fn(&str) -> bool) -> GpgKeyBody {
    GpgKeyBody {
        id: k.id,
        primary_key_id: k.primary_key_id,
        key_id: k.hex_key_id(),
        raw_key: k.raw_key.clone(),
        public_key: STANDARD.encode(&k.public_key),
        emails: k.emails.iter().map(|e| EmailBody { email: e.email.clone(), verified: verified(&e.email) }).collect(),
        subkeys: subkeys.iter().map(|s| gpg_key(s, &[], verified)).collect(),
        can_sign: k.can_sign,
        can_encrypt_comms: k.can_encrypt_comms,
        can_encrypt_storage: k.can_encrypt_storage,
        can_certify: k.can_certify,
        created_at: as_json_time(k.created_at),
        expires_at: k.expires_at.map(as_json_time),
        revoked: k.revoked,
        name: k.name.clone().filter(|n| !gitvault_keys::validate::is_blank(n)),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn times() {
        assert_eq!(super::as_json_time(1_700_000_000), "2023-11-14T22:13:20.000Z");
        assert_eq!(super::time(Some(1_700_000_000)).as_deref(), Some("2023-11-14T22:13:20Z"));
    }
}
