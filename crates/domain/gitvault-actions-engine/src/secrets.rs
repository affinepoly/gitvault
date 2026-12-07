//! Actions secrets decryption keys: one X25519 key pair per secret owner.
//! Clients seal secret values to the public key (libsodium sealed boxes,
//! as GitHub's API documents); the engine opens them only to build the
//! message of a job that may receive them.
//!
//! The private keys are kept through [`EngineStore::sealed_key`], sealed
//! with the secrets keyring; they never leave the engine.

use crypto_box::{PublicKey as BoxPublicKey, SecretKey};
use gitvault_actions::ports::{SecretKeys, Upstream};
use gitvault_actions::secrets::{base64_strict_decode, base64_strict_encode, unembed, PublicKey, SecretOwner};
use gitvault_secrets::SecretField;

use crate::crypto::Random;
use crate::engine::Engine;
use crate::error::EngineError;
use crate::ports::LogStore;
use crate::store::EngineStore;

/// The longest stored secret accepted, in bytes (GitHub allows 48 KB).
const MAX_SECRET: usize = 64 * 1024;

impl<S: EngineStore, L: LogStore> Engine<S, L> {
    fn secrets_key_name(owner: SecretOwner) -> String {
        match owner {
            SecretOwner::Repository(id) => format!("secrets:repo:{id}"),
            SecretOwner::Organization(id) => format!("secrets:org:{id}"),
            SecretOwner::User(id) => format!("secrets:user:{id}"),
            SecretOwner::Environment { repository_id, environment_id } => format!("secrets:env:{repository_id}:{environment_id}"),
        }
    }

    /// The key pair of a secret owner, created on first use.
    ///
    /// # Parameters:
    /// - `owner`: the owner.
    ///
    /// # Returns
    /// The key id and the secret key.
    ///
    /// # Errors
    /// When the key cannot be stored or opened.
    pub async fn secrets_key(&self, owner: SecretOwner) -> Result<(u64, SecretKey), EngineError> {
        let name = Self::secrets_key_name(owner);
        let field = SecretField::new("actions_engine_keys.sealed", &name);
        let mut fresh = [0u8; 40];
        Random::fill(&mut fresh)?;
        // A positive, non-zero id (the API shows it as a decimal string).
        fresh[0] &= 0x7f;
        if fresh[..8].iter().all(|b| *b == 0) {
            fresh[7] = 1;
        }
        let sealed = self.codec.encode(field, &base64_strict_encode(&fresh)).map_err(EngineError::Storage)?;
        let stored = self.store.sealed_key(name.clone(), sealed).await?;
        let opened = self.codec.decode(field, &stored).map_err(EngineError::Storage)?;
        let raw = base64_strict_decode(&opened).filter(|r| r.len() == 40).ok_or_else(|| EngineError::Internal("sealed key is malformed".into()))?;
        let mut id = [0u8; 8];
        id.copy_from_slice(&raw[..8]);
        let mut sk = [0u8; 32];
        sk.copy_from_slice(&raw[8..]);
        Ok((u64::from_be_bytes(id), SecretKey::from(sk)))
    }

    /// Opens a stored secret value.
    ///
    /// # Parameters:
    /// - `owner`: the secret's owner.
    /// - `stored`: the stored value (base64 of the key id and the sealed box).
    ///
    /// # Returns
    /// The plaintext.
    ///
    /// # Errors
    /// [`EngineError::Internal`] when the value was sealed to another key or
    /// does not open; the message never includes the value.
    pub async fn open_secret(&self, owner: SecretOwner, stored: &str) -> Result<String, EngineError> {
        if stored.len() > MAX_SECRET * 2 {
            return Err(EngineError::Internal("secret too large".into()));
        }
        let (id, key) = self.secrets_key(owner).await?;
        let packed = base64_strict_decode(stored).ok_or_else(|| EngineError::Internal("secret is malformed".into()))?;
        let sealed = unembed(id, &packed).map_err(|_| EngineError::Internal("secret was sealed to another key".into()))?;
        let plain = key.unseal(sealed).map_err(|_| EngineError::Internal("secret does not open".into()))?;
        String::from_utf8(plain).map_err(|_| EngineError::Internal("secret is not UTF-8".into()))
    }
}

impl<S: EngineStore, L: LogStore> SecretKeys for Engine<S, L> {
    async fn current_key(&self, owner: SecretOwner) -> Result<(u64, PublicKey), Upstream> {
        let (id, sk) = self.secrets_key(owner).await.map_err(EngineError::into_upstream)?;
        let public: BoxPublicKey = sk.public_key();
        Ok((id, PublicKey { key_id: id.to_string(), key: base64_strict_encode(public.as_bytes()) }))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gitvault_actions::secrets::embed;

    use super::*;
    use crate::engine::{EngineConfig, StatusOnlyConditions};
    use crate::logs::MemLogStore;
    use crate::store::MemEngineStore;

    #[tokio::test]
    async fn opens_values_sealed_to_the_public_key() {
        let e = Engine::new(
            MemEngineStore::default(),
            MemLogStore::default(),
            EngineConfig::new("http://x"),
            Arc::new(gitvault_secrets::AeadCodec::ephemeral()),
            Box::new(StatusOnlyConditions),
        )
        .unwrap();
        let owner = SecretOwner::Repository(4);
        let (id, pk) = e.current_key(owner).await.unwrap();
        assert_eq!(e.current_key(owner).await.unwrap(), (id, pk.clone()), "stable");
        assert_ne!(e.current_key(SecretOwner::Repository(5)).await.unwrap().1, pk);
        let raw: [u8; 32] = base64_strict_decode(&pk.key).unwrap().try_into().unwrap();
        let sealed = BoxPublicKey::from(raw).seal(&mut rand_core::OsRng, b"hunter2").unwrap();
        let stored = base64_strict_encode(&embed(id, &sealed));
        assert_eq!(e.open_secret(owner, &stored).await.unwrap(), "hunter2");
        // Another owner's key does not open it, and the error shows no value.
        let err = e.open_secret(SecretOwner::Repository(5), &stored).await.unwrap_err();
        assert!(!format!("{err}").contains("hunter2"));
    }
}
