//! Commit and tag signature verification (`GitSigning`, `lib/git_signing.rb`,
//! `lib/git_signing/{gpg,ssh,smime,verifiable}.rb`) and the `verification`
//! object (`app/api/serializer/verifiable_dependency.rb`).
//!
//! Other crates call [`verify_signatures`] with one [`SigningRequest`] per
//! commit or tag (signature and signed payload as parsed from the object,
//! the committer/tagger email, the repository network) and turn each
//! [`SigningResult`] into a [`Verification`].

use std::collections::{HashMap, HashSet};
use std::future::Future;

use gitvault_core::StorageError;

use crate::gpg::{allowed_email, EmailFacts, GpgKey, EXPIRED_GITVAULT_SIGNING_KEY_ID};
use crate::gpgverify::{GpgVerify, GpgVerifyError, VerifyRequest, VerifyResult};
use crate::ports::{Account, AuthenticCommit, AuthenticCommits, GpgKeyStore, SigningKeyStore, UserDirectory};
use crate::ssh::sig::{SignerKey, SshSignature};
use crate::UnixTime;

/// `GitSigning::REASONS` plus `bad_cert`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    Valid,
    Invalid,
    MalformedSignature,
    UnknownKey,
    BadEmail,
    UnverifiedEmail,
    NoUser,
    UnknownSignatureType,
    Unsigned,
    GpgverifyUnavailable,
    GpgverifyError,
    NotSigningKey,
    ExpiredKey,
    OcspPending,
    OcspError,
    OcspRevoked,
    BadCert,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Valid => "valid",
            Reason::Invalid => "invalid",
            Reason::MalformedSignature => "malformed_signature",
            Reason::UnknownKey => "unknown_key",
            Reason::BadEmail => "bad_email",
            Reason::UnverifiedEmail => "unverified_email",
            Reason::NoUser => "no_user",
            Reason::UnknownSignatureType => "unknown_signature_type",
            Reason::Unsigned => "unsigned",
            Reason::GpgverifyUnavailable => "gpgverify_unavailable",
            Reason::GpgverifyError => "gpgverify_error",
            Reason::NotSigningKey => "not_signing_key",
            Reason::ExpiredKey => "expired_key",
            Reason::OcspPending => "ocsp_pending",
            Reason::OcspError => "ocsp_error",
            Reason::OcspRevoked => "ocsp_revoked",
            Reason::BadCert => "bad_cert",
        }
    }
}

/// Which verifier handled a signature (`req[:class]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SignatureKind {
    Smime,
    Gpg,
    Ssh,
}

/// `GitSigning::GPG.signature?`: armored PGP signature.
pub fn is_gpg_signature(sig: &str) -> bool {
    let s = sig.trim();
    s.starts_with("-----BEGIN PGP SIGNATURE-----") && s.contains("-----END PGP SIGNATURE-----")
}

/// `GitSigning::SSH.signature?`: a parsable `SSHSIG` PEM.
pub fn is_ssh_signature(sig: &str) -> bool {
    SshSignature::parse_pem(sig).is_ok()
}

/// One commit or tag (`VerificationRequest`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SigningRequest {
    /// The object id.
    pub id: String,
    pub signature: Option<String>,
    /// The signed payload.
    pub message: Option<Vec<u8>>,
    /// The committer or tagger email.
    pub email: Option<String>,
    pub network_id: Option<u64>,
    /// The repository's EMU enterprise.
    pub business: Option<u64>,
}

/// A request after verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SigningResult {
    pub request: SigningRequest,
    pub valid: bool,
    pub reason: Reason,
    pub kind: Option<SignatureKind>,
    /// The signer's user id.
    pub signer: Option<u64>,
    /// GPG issuer key id.
    pub key_id: Option<Vec<u8>>,
    /// SSH signer key fingerprint (`SHA256:` form), when verified.
    pub ssh_fingerprint: Option<String>,
    pub verified_at: Option<UnixTime>,
    pub already_verified: bool,
}

impl SigningResult {
    fn new(request: SigningRequest) -> Self {
        Self {
            request,
            valid: false,
            reason: Reason::Unsigned,
            kind: None,
            signer: None,
            key_id: None,
            ssh_fingerprint: None,
            verified_at: None,
            already_verified: false,
        }
    }

    fn fail(&mut self, reason: Reason) {
        self.reason = reason;
        self.valid = false;
    }

    /// `signature_issuer_key_id_hex`.
    pub fn key_id_hex(&self) -> Option<String> {
        self.key_id.as_deref().map(crate::gpg::hex_key_id)
    }

    /// The `verification` object.
    pub fn verification(&self) -> Verification {
        Verification {
            verified: self.valid,
            reason: self.reason,
            signature: self.request.signature.clone().filter(|s| !s.trim().is_empty()),
            payload: self
                .request
                .message
                .as_deref()
                .map(|m| String::from_utf8_lossy(m).into_owned())
                .filter(|m| !m.trim().is_empty()),
            verified_at: self.verified_at,
        }
    }
}

/// `verification_hash`: fields in this order; `verified_at` is rendered with
/// `time()` (xmlschema, UTC).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verification {
    pub verified: bool,
    pub reason: Reason,
    pub signature: Option<String>,
    pub payload: Option<String>,
    pub verified_at: Option<UnixTime>,
}

impl Verification {
    /// An unsigned object (`nil_signing_data!`).
    pub fn unsigned() -> Self {
        Self { verified: false, reason: Reason::Unsigned, signature: None, payload: None, verified_at: None }
    }
}

/// S/MIME verification (`GitSigning::SMIME`: PKCS#7, certificate chains,
/// OCSP). Not ported; [`NoSmime`] recognizes nothing.
pub trait SmimeVerifier: Send + Sync {
    fn is_signature(&self, sig: &str) -> bool;
    /// Sets `valid`, `reason` (`valid`, `invalid`, `bad_cert`, `bad_email`,
    /// `ocsp_*`) on each result.
    fn verify<'a>(&'a self, results: &'a mut [SigningResult]) -> impl Future<Output = ()> + Send + 'a;
}

pub struct NoSmime;

impl SmimeVerifier for NoSmime {
    fn is_signature(&self, _: &str) -> bool {
        false
    }
    async fn verify(&self, _: &mut [SigningResult]) {}
}

/// Everything the verifier needs.
pub trait SigningPorts: Send + Sync {
    type Users: UserDirectory;
    type GpgKeys: GpgKeyStore;
    type SigningKeys: SigningKeyStore;
    type Gpg: GpgVerify;
    type Commits: AuthenticCommits;
    type Smime: SmimeVerifier;

    fn users(&self) -> &Self::Users;
    fn gpg_keys(&self) -> &Self::GpgKeys;
    fn signing_keys(&self) -> &Self::SigningKeys;
    fn gpg(&self) -> &Self::Gpg;
    fn commits(&self) -> &Self::Commits;
    fn smime(&self) -> &Self::Smime;
}

/// Deployment settings and push context.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VerifyOptions {
    pub now: UnixTime,
    /// `GitVault.email_verification_enabled?`.
    pub email_verification_enabled: bool,
    /// `GitVault.persistent_commit_signature_verification_enabled?`.
    pub persistent: bool,
    /// `save_to_db`.
    pub save_to_db: bool,
    pub push_id: Option<u64>,
    pub pusher_id: Option<u64>,
    pub pushed_at: Option<UnixTime>,
}

/// `GitSigning.verify_signatures` (git_signing.rb:94-192).
pub async fn verify_signatures<P: SigningPorts>(
    ports: &P,
    requests: Vec<SigningRequest>,
    opts: &VerifyOptions,
) -> Result<Vec<SigningResult>, StorageError> {
    let mut results: Vec<SigningResult> = requests.into_iter().map(SigningResult::new).collect();
    let mut pending: Vec<usize> = Vec::new();

    for (i, r) in results.iter_mut().enumerate() {
        match r.request.signature.as_deref() {
            None => r.fail(Reason::Unsigned),
            Some(sig) => {
                let kind = if ports.smime().is_signature(sig) {
                    Some(SignatureKind::Smime)
                } else if is_gpg_signature(sig) {
                    Some(SignatureKind::Gpg)
                } else if is_ssh_signature(sig) {
                    Some(SignatureKind::Ssh)
                } else {
                    None
                };
                match kind {
                    Some(k) => {
                        r.kind = Some(k);
                        pending.push(i);
                    }
                    None => r.fail(Reason::UnknownSignatureType),
                }
            }
        }
    }
    if pending.is_empty() {
        return Ok(results);
    }

    process_authentic_commits(ports, &mut results, &pending).await?;

    // Signers by (business, email).
    let mut by_business: HashMap<Option<u64>, Vec<String>> = HashMap::new();
    for &i in &pending {
        let r = &results[i].request;
        if let Some(email) = &r.email {
            let list = by_business.entry(r.business).or_default();
            let e = email.to_lowercase();
            if !list.contains(&e) {
                list.push(e);
            }
        }
    }
    let mut users: HashMap<String, Account> = HashMap::new();
    for (business, emails) in &by_business {
        for (email, account) in ports.users().find_by_emails(*business, emails).await? {
            users.insert(email.to_lowercase(), account);
        }
    }

    pending.retain(|&i| {
        let r = &mut results[i];
        let email = r.request.email.as_deref().unwrap_or("").to_lowercase();
        let user = users.get(&email);
        if r.already_verified {
            r.signer = user.map(|u| u.id);
            return true;
        }
        match user {
            None => {
                r.fail(Reason::NoUser);
                false
            }
            Some(u) if u.spammy => {
                r.fail(Reason::NoUser);
                false
            }
            Some(u) => {
                r.signer = Some(u.id);
                if u.is_bot || u.email_verified || !opts.email_verification_enabled {
                    true
                } else {
                    r.fail(Reason::UnverifiedEmail);
                    false
                }
            }
        }
    });

    let of = |k: SignatureKind| -> Vec<usize> {
        pending.iter().copied().filter(|&i| results[i].kind == Some(k)).collect()
    };
    let (smime, gpg, ssh) = (of(SignatureKind::Smime), of(SignatureKind::Gpg), of(SignatureKind::Ssh));
    if !smime.is_empty() {
        let mut batch: Vec<SigningResult> = smime.iter().map(|&i| results[i].clone()).collect();
        ports.smime().verify(&mut batch).await;
        for (i, r) in smime.iter().zip(batch) {
            results[*i] = r;
        }
    }
    verify_gpg(ports, &mut results, &gpg, opts).await?;
    verify_ssh(ports, &mut results, &ssh).await?;

    for r in &mut results {
        if r.valid && r.reason == Reason::Valid && r.verified_at.is_none() {
            r.verified_at = Some(opts.now);
        }
    }

    if opts.persistent && opts.save_to_db {
        let rows: Vec<AuthenticCommit> = pending
            .iter()
            .map(|&i| &results[i])
            .filter(|r| !r.already_verified && r.valid && r.reason == Reason::Valid)
            .filter_map(|r| {
                Some(AuthenticCommit {
                    network_id: r.request.network_id?,
                    oid: r.request.id.clone(),
                    verified_at: r.verified_at,
                    push_id: opts.push_id,
                    pusher_id: opts.pusher_id,
                    pushed_at: opts.pushed_at,
                })
            })
            .collect();
        // save_authentic_commits fails gracefully (git_signing.rb:335-345).
        if !rows.is_empty() {
            let _ = ports.commits().upsert(rows).await;
        }
    }
    Ok(results)
}

/// `process_authentic_commits`: commits already verified in their network,
/// then in the network family, are valid without re-verification.
async fn process_authentic_commits<P: SigningPorts>(
    ports: &P,
    results: &mut [SigningResult],
    pending: &[usize],
) -> Result<(), StorageError> {
    let oids: Vec<String> = {
        let mut seen = HashSet::new();
        pending.iter().map(|&i| results[i].request.id.clone()).filter(|o| seen.insert(o.clone())).collect()
    };
    let networks: Vec<u64> = {
        let mut seen = HashSet::new();
        pending.iter().filter_map(|&i| results[i].request.network_id).filter(|n| seen.insert(*n)).collect()
    };
    if networks.is_empty() {
        return Ok(());
    }
    let mark = |results: &mut [SigningResult], found: &[AuthenticCommit], candidates: &dyn Fn(&SigningResult) -> Vec<u64>| {
        for &i in pending {
            let r = &mut results[i];
            if r.already_verified {
                continue;
            }
            let nets = candidates(r);
            if let Some(ac) = found.iter().find(|ac| ac.oid == r.request.id && nets.contains(&ac.network_id)) {
                if let Some(at) = ac.verified_at {
                    r.reason = Reason::Valid;
                    r.valid = true;
                    r.verified_at = Some(at);
                    r.already_verified = true;
                }
            }
        }
    };
    let found = ports.commits().find(&networks, &oids).await?;
    mark(results, &found, &|r| r.request.network_id.into_iter().collect());

    let mut families: HashMap<u64, Vec<u64>> = HashMap::new();
    for &i in pending {
        let r = &results[i];
        if r.already_verified {
            continue;
        }
        if let Some(n) = r.request.network_id {
            if let std::collections::hash_map::Entry::Vacant(e) = families.entry(n) {
                e.insert(ports.commits().family_ids(n).await.unwrap_or_else(|| vec![n]));
            }
        }
    }
    let mut family_networks: Vec<u64> = families.values().flatten().copied().collect();
    family_networks.sort_unstable();
    family_networks.dedup();
    if family_networks.iter().all(|n| networks.contains(n)) {
        return Ok(());
    }
    let found = ports.commits().find(&family_networks, &oids).await?;
    mark(results, &found, &|r| r.request.network_id.and_then(|n| families.get(&n).cloned()).unwrap_or_default());
    Ok(())
}

/// Email facts prefetched for one key's user, for [`allowed_email`].
pub struct Prefetched {
    pub user_emails: HashMap<u64, (String, bool)>,
    pub verification: bool,
    pub stealth: String,
    pub emu: HashMap<String, String>,
}

impl EmailFacts for Prefetched {
    fn user_email(&self, id: u64) -> Option<(String, bool)> {
        self.user_emails.get(&id).cloned()
    }
    fn email_verification_enabled(&self) -> bool {
        self.verification
    }
    fn legacy_stealth_email(&self, _: u64) -> String {
        self.stealth.clone()
    }
    fn emu_email(&self, _: u64, email: &str) -> String {
        self.emu.get(email).cloned().unwrap_or_else(|| email.to_owned())
    }
}

/// Loads what `allowed_email?` needs for `key`'s primary key and `emails`.
pub async fn prefetch<U: UserDirectory>(
    users: &U,
    primary: &GpgKey,
    emails: &[&str],
    verification: bool,
) -> Result<Prefetched, StorageError> {
    let mut user_emails = HashMap::new();
    for id in primary.emails.iter().filter_map(|e| e.user_email_id) {
        if let Some(e) = users.user_email(id).await? {
            user_emails.insert(id, (e.email, e.verified));
        }
    }
    let mut emu = HashMap::new();
    for e in emails {
        let lower = e.to_lowercase();
        let mapped = users.emu_email(primary.user_id, &lower).await?;
        emu.insert(lower, mapped);
    }
    Ok(Prefetched { user_emails, verification, stealth: users.legacy_stealth_email(primary.user_id).await?, emu })
}

fn gpgverify_reason(e: &GpgVerifyError) -> Reason {
    match e {
        GpgVerifyError::Unavailable => Reason::GpgverifyUnavailable,
        _ => Reason::GpgverifyError,
    }
}

/// `GitSigning::GPG.verify_signatures` (git_signing/gpg.rb:37-140).
async fn verify_gpg<P: SigningPorts>(
    ports: &P,
    results: &mut [SigningResult],
    idx: &[usize],
    opts: &VerifyOptions,
) -> Result<(), StorageError> {
    if idx.is_empty() {
        return Ok(());
    }
    let signatures: Vec<String> = idx.iter().map(|&i| results[i].request.signature.clone().unwrap_or_default()).collect();
    let key_ids = match ports.gpg().signature_issuer_key_ids(&signatures).await {
        Ok(k) => k,
        Err(e) => {
            for &i in idx {
                results[i].fail(gpgverify_reason(&e));
            }
            return Ok(());
        }
    };
    let mut maybe: Vec<usize> = Vec::new();
    for (&i, key_id) in idx.iter().zip(key_ids) {
        let r = &mut results[i];
        match key_id {
            Some(k) => {
                r.key_id = Some(k);
                if !r.already_verified {
                    maybe.push(i);
                }
            }
            None => r.fail(Reason::MalformedSignature),
        }
    }

    // Load keys per (user, key id).
    let mut keys: HashMap<(u64, Vec<u8>), GpgKey> = HashMap::new();
    let mut per_user: HashMap<u64, Vec<Vec<u8>>> = HashMap::new();
    for &i in &maybe {
        if let (Some(u), Some(k)) = (results[i].signer, results[i].key_id.clone()) {
            per_user.entry(u).or_default().push(k);
        }
    }
    for (user, ids) in &per_user {
        for k in ports.gpg_keys().find_by_key_ids(*user, ids).await? {
            keys.insert((k.user_id, k.key_id.clone()), k);
        }
    }

    let mut to_verify: Vec<(usize, GpgKey)> = Vec::new();
    for &i in &maybe {
        let r = &mut results[i];
        let Some(key) = r.signer.zip(r.key_id.clone()).and_then(|uk| keys.get(&uk)).cloned() else {
            r.fail(Reason::UnknownKey);
            continue;
        };
        let primary = match key.primary_key_id {
            None => key.clone(),
            Some(pid) => match ports.gpg_keys().get(pid).await? {
                Some((p, _)) => p,
                None => key.clone(),
            },
        };
        let email = r.request.email.clone();
        let facts = prefetch(ports.users(), &primary, &email.iter().map(String::as_str).collect::<Vec<_>>(), opts.email_verification_enabled).await?;
        if !allowed_email(&primary, email.as_deref(), &facts) {
            r.fail(Reason::BadEmail);
        } else if !key.can_sign {
            r.fail(Reason::NotSigningKey);
        } else if key.hex_key_id() == EXPIRED_GITVAULT_SIGNING_KEY_ID {
            r.fail(Reason::ExpiredKey);
        } else {
            to_verify.push((i, key));
        }
    }
    if to_verify.is_empty() {
        return Ok(());
    }
    let requests: Vec<VerifyRequest> = to_verify
        .iter()
        .map(|(i, key)| {
            let r = &results[*i];
            VerifyRequest {
                id: r.request.id.clone(),
                signature: r.request.signature.clone().unwrap_or_default(),
                message: r.request.message.clone().unwrap_or_default(),
                key_id: r.key_id.clone().unwrap_or_default(),
                public_key: key.public_key.clone(),
            }
        })
        .collect();
    match ports.gpg().batch_verify(&requests).await {
        Err(e) => {
            for (i, _) in &to_verify {
                results[*i].fail(gpgverify_reason(&e));
            }
        }
        Ok(answers) => {
            for (i, _) in &to_verify {
                let r = &mut results[*i];
                // Expired or revoked keys still verify (gpg.rb:126-133).
                if answers.get(&r.request.id) == Some(&VerifyResult::Valid) {
                    r.reason = Reason::Valid;
                    r.valid = true;
                } else {
                    r.fail(Reason::Invalid);
                }
            }
        }
    }
    Ok(())
}

/// `GitSigning::SSH.verify_signatures` (git_signing/ssh.rb:28-92).
async fn verify_ssh<P: SigningPorts>(ports: &P, results: &mut [SigningResult], idx: &[usize]) -> Result<(), StorageError> {
    for &i in idx {
        let r = &mut results[i];
        let parsed = SshSignature::parse_pem(r.request.signature.as_deref().unwrap_or(""));
        if r.already_verified {
            if let Ok(sig) = &parsed {
                if let Ok(k) = sig.public_key() {
                    r.ssh_fingerprint = Some(format!("SHA256:{}", k.key().fingerprint_sha256()));
                }
            }
            continue;
        }
        let sig = match parsed {
            Ok(s) if s.namespace == b"git" => s,
            _ => {
                r.fail(Reason::MalformedSignature);
                continue;
            }
        };
        match sig.verify(r.request.message.as_deref().unwrap_or(b"")) {
            Err(_) => {
                r.fail(Reason::MalformedSignature);
                continue;
            }
            Ok(false) => {
                r.fail(Reason::Invalid);
                continue;
            }
            Ok(true) => {}
        }
        let signer = match sig.public_key() {
            Ok(SignerKey::Key(k)) => k,
            Ok(SignerKey::Certificate(_)) => {
                r.fail(Reason::UnknownSignatureType);
                continue;
            }
            Err(_) => {
                r.fail(Reason::MalformedSignature);
                continue;
            }
        };
        let fp = signer.fingerprint_sha256();
        let owned = match (r.signer, ports.signing_keys().find_by_fingerprint(&fp).await?) {
            (Some(u), Some(k)) => k.user_id == u,
            _ => false,
        };
        if !owned {
            r.fail(Reason::UnknownKey);
            continue;
        }
        r.reason = Reason::Valid;
        r.valid = true;
        r.ssh_fingerprint = Some(format!("SHA256:{fp}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
