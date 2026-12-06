//! Deploy keys: `PublicKey` rows that belong to a repository.
//!
//! Legacy: `packages/authentication/app/models/public_key.rb` and
//! `public_key/shared_validations.rb`; created through
//! `PublicKey::CreationExtension#create_with_verification` (public_key.rb:41).

use std::future::Future;

use gitvault_core::error::StorageError;
use gitvault_core::RepoId;
use gitvault_repos::FieldError;

use crate::events::{AdminEvent, AdminEvents};
use crate::ssh_key::{self, ParsedKey, ALGO_DSA, ALGO_RSA};

/// `PUBLIC_KEY_RECOMMENDATION` (shared_validations.rb:9).
pub const PUBLIC_KEY_RECOMMENDATION: &str = "GitVault recommends using ssh-keygen to generate a RSA key of at least 3072 bits.";
/// `PublicKey::MIN_KEY_BIT_LENGTH` (public_key.rb:73).
pub const MIN_KEY_BIT_LENGTH: u32 = 1023;
/// `PublicKey::MIN_KEY_BIT_LENGTH_NEW`, behind `ssh_longer_rsa_keys` (public_key.rb:77).
pub const MIN_KEY_BIT_LENGTH_NEW: u32 = 3071;
/// `validates :title, length: { maximum: 255 }` (shared_validations.rb:28).
pub const TITLE_MAX_LENGTH: usize = 255;

/// A deploy key row (`public_keys` with `repository_id` set).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeployKey {
    pub id: u64,
    pub repository_id: RepoId,
    /// Normalised: algorithm and base64 only.
    pub key: String,
    /// The stored title; may be blank (see [`DeployKey::title`]).
    pub stored_title: Option<String>,
    /// `fingerprint_sha256`: base64, no `SHA256:` prefix.
    pub fingerprint_sha256: String,
    pub read_only: bool,
    /// `verified_at` is set. Keys created through the API are verified.
    pub verified: bool,
    /// The user who added the key (`creator`, or the OAuth authorization's user).
    pub creator_id: Option<u64>,
    /// Unix seconds.
    pub created_at: i64,
    pub accessed_at: Option<i64>,
}

impl DeployKey {
    /// `PublicKey#title` (public_key.rb:274): a blank title reads as the
    /// first 26 characters of the key.
    pub fn title(&self) -> String {
        match self.stored_title.as_deref() {
            Some(t) if !t.trim().is_empty() => t.to_owned(),
            _ => self.key.chars().take(26).collect(),
        }
    }

    /// `PublicKey#fingerprint` (shared_validations.rb:34).
    pub fn fingerprint(&self) -> String {
        format!("SHA256:{}", self.fingerprint_sha256)
    }
}

/// The create request (`repos/create-deploy-key` body).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewDeployKey {
    pub key: Option<String>,
    pub title: Option<String>,
    pub read_only: bool,
    pub creator_id: Option<u64>,
}

/// Deployment and repository settings the validations read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySettings {
    /// `GitVault.fips_mode?`: no ed25519 keys.
    pub fips_mode: bool,
    /// [`MIN_KEY_BIT_LENGTH`], or [`MIN_KEY_BIT_LENGTH_NEW`] with `ssh_longer_rsa_keys`.
    pub min_rsa_bits: u32,
}

impl Default for KeySettings {
    fn default() -> Self {
        Self { fips_mode: false, min_rsa_bits: MIN_KEY_BIT_LENGTH }
    }
}

/// Persistence for deploy keys and the global fingerprint index.
pub trait DeployKeyStore: Send + Sync {
    /// Keys of a repository, in id order (`repo.public_keys`).
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<DeployKey>, StorageError>> + Send + '_;
    fn get(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<DeployKey>, StorageError>> + Send + '_;
    /// The deploy key with this fingerprint, for SSH authentication
    /// (legacy `PublicKey.find_by_fingerprint_sha256`).
    ///
    /// # Parameters:
    /// - `fingerprint_sha256`: base64, without padding or `SHA256:` prefix.
    ///
    /// # Returns
    /// Ok() and the key, or `None`.
    ///
    /// # Errors
    /// `StorageError` when the store cannot answer.
    fn find_by_fingerprint<'a>(
        &'a self,
        fingerprint_sha256: &'a str,
    ) -> impl Future<Output = Result<Option<DeployKey>, StorageError>> + Send + 'a;
    /// The deploy key with this id, in any repository.
    ///
    /// # Parameters:
    /// - `id`: `public_keys.id`.
    ///
    /// # Returns
    /// Ok() and the key, or `None`.
    ///
    /// # Errors
    /// `StorageError` when the store cannot answer.
    fn find(&self, id: u64) -> impl Future<Output = Result<Option<DeployKey>, StorageError>> + Send + '_;
    /// Any public key (user or deploy key) with this fingerprint
    /// (`uniqueness_of_key`, shared_validations.rb:159).
    fn fingerprint_in_use<'a>(&'a self, fingerprint_sha256: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a;
    /// Assigns the id. `Conflict` when the fingerprint was taken meanwhile.
    fn insert(&self, key: DeployKey) -> impl Future<Output = Result<DeployKey, StorageError>> + Send + '_;
    /// `true` when a row was removed.
    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

/// Checks owned by other systems.
pub trait KeyScreen: Send + Sync {
    /// `GitVault::SSH.blocklisted_key?` (lib/github/ssh.rb:39): the
    /// fingerprint appears in a compromised-key list.
    fn blocklisted(&self, fingerprint_sha256: &str) -> bool;
    /// The ROCA check of `GitVault::SSH.infineon?` (lib/github/ssh.rb:65).
    fn infineon(&self, rsa_modulus: &[u8]) -> bool;
    /// A git signing key (`GitSigningSshPublicKey`) with this fingerprint
    /// exists (`auth_key_is_not_someone_elses_signing_key`, public_key.rb:768;
    /// deploy keys have no user, so any owner counts).
    fn signing_key_in_use(&self, fingerprint_sha256: &str) -> bool;
    /// `deploy_keys_disabled_by_policy_with_policy_source` for the repository.
    fn deploy_keys_disabled(&self, repo: RepoId) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// Validation failed: errors in legacy order, resource `PublicKey`.
    Invalid(Vec<FieldError>),
    Storage(StorageError),
}

impl From<StorageError> for KeyError {
    fn from(e: StorageError) -> Self {
        KeyError::Storage(e)
    }
}

/// `weak_key?` (shared_validations.rb:44): RSA only.
fn weak_key<S: KeyScreen>(screen: &S, parsed: &ParsedKey) -> bool {
    if parsed.algo != ALGO_RSA {
        return false;
    }
    let n = parsed.modulus.as_deref().unwrap_or(&[]);
    ssh_key::small_prime_factor(n) || screen.infineon(n)
}

/// The validations of a new deploy key, in declaration order
/// (shared_validations.rb:19-28, then public_key.rb:124-129). Returns the
/// errors and, when the key parsed, its fingerprint.
pub async fn validate_new<D: DeployKeyStore, S: KeyScreen>(
    store: &D,
    screen: &S,
    settings: &KeySettings,
    repo: RepoId,
    key: &str,
    title: &str,
) -> Result<(Vec<FieldError>, Option<String>), StorageError> {
    let mut errs: Vec<FieldError> = Vec::new();
    let key_ok = |errs: &Vec<FieldError>| !errs.iter().any(|e| e.field == "key");
    let parsed = ssh_key::parse_openssh(key);
    // key_type_validity (:125)
    match &parsed {
        Err(_) => errs.push(FieldError::new("key", "is invalid. You must supply a key in OpenSSH public key format")),
        Ok(p) => {
            let allowed = ssh_key::allowed_algos(settings.fips_mode);
            if !allowed.contains(&p.algo) {
                let list = allowed.iter().map(|a| format!("'{a}'")).collect::<Vec<_>>().join(", ");
                errs.push(FieldError::new(
                    "key",
                    format!("is invalid. It must begin with {list}. Check that you're copying the public half of the key"),
                ));
            }
        }
    }
    let fingerprint = parsed.as_ref().ok().map(ParsedKey::fingerprint);
    if let Ok(p) = &parsed {
        // key_validity (:140) cannot fail once the key parsed.
        // uncompromised_key (:206)
        if key_ok(&errs) && !key.is_empty() && screen.blocklisted(&p.fingerprint()) {
            errs.push(FieldError::new("key", "is blocked because its private key has been compromised."));
        }
        // key_length (:178), on create; `key_type` is the first word.
        let key_type = key.split(' ').next().unwrap_or("");
        if key_ok(&errs) && (key_type == ALGO_RSA || key_type == ALGO_DSA) && p.bit_length() < settings.min_rsa_bits {
            errs.push(FieldError::new("key", format!("is too short. {PUBLIC_KEY_RECOMMENDATION}")));
        }
        // not_weak_key (:197), on create
        if key_ok(&errs) && weak_key(screen, p) {
            errs.push(FieldError::new("key", format!("is weak. {PUBLIC_KEY_RECOMMENDATION}")));
        }
        // uniqueness_of_key (:159)
        if key_ok(&errs) && store.fingerprint_in_use(&p.fingerprint()).await? {
            errs.push(FieldError::new("key", "is already in use"));
        }
    }
    // title length (:28); the getter's fallback is never longer than 26.
    if title.chars().count() > TITLE_MAX_LENGTH {
        errs.push(FieldError::new("title", format!("is too long (maximum is {TITLE_MAX_LENGTH} characters)")));
    }
    // auth_key_is_not_someone_elses_signing_key (public_key.rb:768)
    if let (true, Some(fp)) = (key_ok(&errs), fingerprint.as_deref()) {
        if screen.signing_key_in_use(fp) {
            errs.push(FieldError::new("key", "is already in use"));
        }
    }
    // check_deploy_key_policy (public_key.rb:782), on create
    if screen.deploy_keys_disabled(repo) {
        errs.push(FieldError::new("base", "Deploy keys are disabled for this repository"));
    }
    Ok((errs, fingerprint))
}

/// `repo.public_keys.create_with_verification` (public_key.rb:41): normalise,
/// validate, verify (`verified_at = now`, `creator = verifier`) and save.
pub async fn create<D: DeployKeyStore, S: KeyScreen, E: AdminEvents>(
    store: &D,
    screen: &S,
    events: &E,
    settings: &KeySettings,
    repo: RepoId,
    req: NewDeployKey,
    now: i64,
) -> Result<DeployKey, KeyError> {
    let (key, title) = ssh_key::normalize(req.key.as_deref(), req.title.as_deref());
    let shown_title = match title.as_deref() {
        Some(t) if !t.trim().is_empty() => t.to_owned(),
        _ => key.chars().take(26).collect(),
    };
    let (errs, fingerprint) = validate_new(store, screen, settings, repo, &key, &shown_title).await?;
    if !errs.is_empty() {
        return Err(KeyError::Invalid(errs));
    }
    let row = DeployKey {
        id: 0,
        repository_id: repo,
        key,
        stored_title: title,
        fingerprint_sha256: fingerprint.unwrap_or_default(),
        read_only: req.read_only,
        verified: true,
        creator_id: req.creator_id,
        created_at: now,
        accessed_at: None,
    };
    let saved = match store.insert(row).await {
        Ok(k) => k,
        Err(StorageError::Conflict { .. }) => {
            return Err(KeyError::Invalid(vec![FieldError::new("key", "is already in use")]));
        }
        Err(e) => return Err(e.into()),
    };
    events.emit(AdminEvent::DeployKeyCreated { repo, key_id: saved.id });
    Ok(saved)
}

/// `destroy_with_explanation(:removed_by_user)` (public_key.rb:586). The
/// `deploy_key` webhook is queued after commit (public_key.rb:625).
pub async fn delete<D: DeployKeyStore, E: AdminEvents>(
    store: &D,
    events: &E,
    key: &DeployKey,
    actor_id: Option<u64>,
) -> Result<(), StorageError> {
    if store.delete(key.repository_id, key.id).await? {
        events.emit(AdminEvent::DeployKeyDeleted { repo: key.repository_id, key_id: key.id, actor_id });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{MemDeployKeys, MemKeyScreen, RecordingEvents};

    const ED: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";

    fn repo() -> RepoId {
        RepoId::new(1).unwrap()
    }

    fn req(key: &str) -> NewDeployKey {
        NewDeployKey { key: Some(key.into()), title: None, read_only: true, creator_id: Some(7) }
    }

    #[tokio::test]
    async fn creates_verified_key_with_title_from_comment() {
        let (s, k, e) = (MemDeployKeys::default(), MemKeyScreen::default(), RecordingEvents::default());
        let key = create(&s, &k, &e, &KeySettings::default(), repo(), req(&format!("{ED} laptop")), 10).await.unwrap();
        assert_eq!(key.key, ED);
        assert_eq!(key.title(), "laptop");
        assert!(key.verified && key.read_only);
        assert_eq!(e.take(), vec![AdminEvent::DeployKeyCreated { repo: repo(), key_id: key.id }]);
    }

    #[tokio::test]
    async fn duplicate_and_invalid_keys() {
        let (s, k, e) = (MemDeployKeys::default(), MemKeyScreen::default(), RecordingEvents::default());
        let set = KeySettings::default();
        create(&s, &k, &e, &set, repo(), req(ED), 1).await.unwrap();
        let err = create(&s, &k, &e, &set, repo(), req(ED), 2).await.unwrap_err();
        assert_eq!(err, KeyError::Invalid(vec![FieldError::new("key", "is already in use")]));
        let err = create(&s, &k, &e, &set, repo(), req("nope"), 2).await.unwrap_err();
        assert_eq!(
            err,
            KeyError::Invalid(vec![FieldError::new("key", "is invalid. You must supply a key in OpenSSH public key format")])
        );
    }

    #[tokio::test]
    async fn fips_mode_rejects_ed25519_and_policy_blocks() {
        let (s, k, e) = (MemDeployKeys::default(), MemKeyScreen::default(), RecordingEvents::default());
        k.disable_deploy_keys(repo());
        let set = KeySettings { fips_mode: true, ..KeySettings::default() };
        let KeyError::Invalid(errs) = create(&s, &k, &e, &set, repo(), req(ED), 1).await.unwrap_err() else { panic!() };
        assert_eq!(errs[0].message, "is invalid. It must begin with 'ssh-rsa', 'ecdsa-sha2-nistp256', 'ecdsa-sha2-nistp384', 'ecdsa-sha2-nistp521', 'sk-ecdsa-sha2-nistp256@openssh.com'. Check that you're copying the public half of the key");
        assert_eq!(errs[1], FieldError::new("base", "Deploy keys are disabled for this repository"));
    }
}
