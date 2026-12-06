//! `RemoteAuth` transfer tokens.
//!
//! Legacy signs batch actions with `GitAuth::SignedAuthToken`s scoped by
//! `Media.auth_scope(repo_id, operation)` and `Media::Blob.verify_scope`
//! (`lfs.rb:332-360`), sent as `Authorization: RemoteAuth <token>`. Here a
//! token is `base64url(actor|repo|operation|oid|expires_at)` + `.` + the hex
//! HMAC-SHA256 of that payload under [`crate::LfsSettings::token_secret`].
//! It authorizes exactly one operation on one object of one repository
//! until it expires; access was checked when the batch request minted it.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use sha2::{Digest, Sha256};

use gitvault_auth::ct_eq;
use gitvault_core::ids::RepoId;

/// What a token allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Upload,
    Download,
    Verify,
}

impl Operation {
    fn as_str(self) -> &'static str {
        match self {
            Operation::Upload => "upload",
            Operation::Download => "download",
            Operation::Verify => "verify",
        }
    }
}

/// A verified token's subject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferGrant {
    pub actor_id: Option<u64>,
}

fn hmac(key: &[u8], msg: &[u8]) -> Vec<u8> {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        let h = Sha256::digest(key);
        k[..h.len()].copy_from_slice(&h);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.map(|b| b ^ 0x36));
    inner.update(msg);
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner);
    outer.finalize().to_vec()
}

fn payload(actor: Option<u64>, repo: RepoId, op: Operation, oid: &str, expires_at: i64) -> String {
    format!("{}|{}|{}|{}|{expires_at}", actor.unwrap_or(0), repo.get(), op.as_str(), oid.to_ascii_lowercase())
}

/// Mints a token. An empty secret mints nothing: transfer tokens are off.
pub fn issue(secret: &[u8], actor: Option<u64>, repo: RepoId, op: Operation, oid: &str, expires_at: i64) -> Option<String> {
    if secret.is_empty() {
        return None;
    }
    let p = payload(actor, repo, op, oid, expires_at);
    Some(format!("{}.{}", URL_SAFE_NO_PAD.encode(&p), hex::encode(hmac(secret, p.as_bytes()))))
}

/// Checks a token for this repository, operation and object.
pub fn verify(secret: &[u8], token: &str, repo: RepoId, op: Operation, oid: &str, now: i64) -> Option<TransferGrant> {
    if secret.is_empty() {
        return None;
    }
    let (p64, mac) = token.split_once('.')?;
    let p = String::from_utf8(URL_SAFE_NO_PAD.decode(p64).ok()?).ok()?;
    let expected = hex::encode(hmac(secret, p.as_bytes()));
    if !ct_eq(expected.as_bytes(), mac.as_bytes()) {
        return None;
    }
    let mut parts = p.split('|');
    let actor: u64 = parts.next()?.parse().ok()?;
    let token_repo: u64 = parts.next()?.parse().ok()?;
    let token_op = parts.next()?;
    let token_oid = parts.next()?;
    let expires_at: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some()
        || token_repo != repo.get()
        || token_op != op.as_str()
        || !token_oid.eq_ignore_ascii_case(oid)
        || expires_at < now
    {
        return None;
    }
    Some(TransferGrant { actor_id: (actor != 0).then_some(actor) })
}

/// Who an SSH key belongs to, as an [`SshBatchToken`] records it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshSubject {
    /// A user's key: the token acts as the user.
    User(u64),
    /// A deploy key (`public_keys.id`): the token acts as the key, which is
    /// looked up again on every batch request.
    DeployKey(u64),
}

/// The `RemoteAuth` token `git-lfs-authenticate` hands to an SSH client:
/// it authorizes batch requests (not transfers) on one repository for one
/// key, until it expires. Access is checked again on every batch request.
pub struct SshBatchToken;

impl SshBatchToken {
    fn op(upload: bool) -> &'static str {
        if upload {
            "batch-upload"
        } else {
            "batch-download"
        }
    }

    fn subject(subject: SshSubject) -> (u64, String) {
        match subject {
            SshSubject::User(id) => (id, String::new()),
            SshSubject::DeployKey(id) => (0, format!("dk{id}")),
        }
    }

    /// Mints a token.
    ///
    /// # Parameters:
    /// - `secret`: [`crate::LfsSettings::token_secret`].
    /// - `subject`: the key's owner.
    /// - `repo`: the repository.
    /// - `upload`: whether uploads are allowed (downloads always are).
    /// - `expires_at`: unix time after which the token is refused.
    ///
    /// # Returns
    /// The token, or `None` with an empty secret (tokens are off).
    pub fn issue(secret: &[u8], subject: SshSubject, repo: RepoId, upload: bool, expires_at: i64) -> Option<String> {
        if secret.is_empty() {
            return None;
        }
        let (actor, tag) = Self::subject(subject);
        let p = format!("{actor}|{}|{}|{tag}|{expires_at}", repo.get(), Self::op(upload));
        Some(format!("{}.{}", URL_SAFE_NO_PAD.encode(&p), hex::encode(hmac(secret, p.as_bytes()))))
    }

    /// Checks a token for a batch request.
    ///
    /// # Parameters:
    /// - `secret`: [`crate::LfsSettings::token_secret`].
    /// - `token`: the `RemoteAuth` value.
    /// - `repo`: the repository of the request.
    /// - `upload`: whether the batch is an upload.
    /// - `now`: the current unix time.
    ///
    /// # Returns
    /// The subject, or `None` when the token is not valid for this request.
    pub fn verify(secret: &[u8], token: &str, repo: RepoId, upload: bool, now: i64) -> Option<SshSubject> {
        if secret.is_empty() {
            return None;
        }
        let (p64, mac) = token.split_once('.')?;
        let p = String::from_utf8(URL_SAFE_NO_PAD.decode(p64).ok()?).ok()?;
        let expected = hex::encode(hmac(secret, p.as_bytes()));
        if !ct_eq(expected.as_bytes(), mac.as_bytes()) {
            return None;
        }
        let mut parts = p.split('|');
        let actor: u64 = parts.next()?.parse().ok()?;
        let token_repo: u64 = parts.next()?.parse().ok()?;
        let op = parts.next()?;
        let tag = parts.next()?;
        let expires_at: i64 = parts.next()?.parse().ok()?;
        let op_ok = op == Self::op(true) || (!upload && op == Self::op(false));
        if parts.next().is_some() || token_repo != repo.get() || !op_ok || expires_at < now {
            return None;
        }
        match tag.strip_prefix("dk") {
            Some(id) if actor == 0 => Some(SshSubject::DeployKey(id.parse().ok().filter(|&i| i != 0)?)),
            None if tag.is_empty() && actor != 0 => Some(SshSubject::User(actor)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_batch_tokens_are_scoped() {
        let repo = RepoId::new(5).unwrap();
        let t = SshBatchToken::issue(b"k", SshSubject::User(7), repo, false, 100).unwrap();
        assert_eq!(SshBatchToken::verify(b"k", &t, repo, false, 100), Some(SshSubject::User(7)));
        assert_eq!(SshBatchToken::verify(b"k", &t, repo, true, 1), None);
        assert_eq!(SshBatchToken::verify(b"k", &t, repo, false, 101), None);
        assert_eq!(SshBatchToken::verify(b"k", &t, RepoId::new(6).unwrap(), false, 1), None);
        assert_eq!(SshBatchToken::verify(b"x", &t, repo, false, 1), None);
        let u = SshBatchToken::issue(b"k", SshSubject::DeployKey(3), repo, true, 100).unwrap();
        assert_eq!(SshBatchToken::verify(b"k", &u, repo, true, 1), Some(SshSubject::DeployKey(3)));
        assert_eq!(SshBatchToken::verify(b"k", &u, repo, false, 1), Some(SshSubject::DeployKey(3)));
        // Transfer tokens and batch tokens are not interchangeable.
        let oid = "a".repeat(64);
        let x = issue(b"k", Some(7), repo, Operation::Upload, &oid, 100).unwrap();
        assert_eq!(SshBatchToken::verify(b"k", &x, repo, true, 1), None);
        assert_eq!(verify(b"k", &u, repo, Operation::Upload, "", 1), None);
        assert_eq!(SshBatchToken::issue(b"", SshSubject::User(1), repo, true, 1), None);
    }

    #[test]
    fn scoped_and_expiring() {
        let repo = RepoId::new(5).unwrap();
        let oid = "a".repeat(64);
        let t = issue(b"k", Some(7), repo, Operation::Upload, &oid, 100).unwrap();
        assert_eq!(verify(b"k", &t, repo, Operation::Upload, &oid, 100), Some(TransferGrant { actor_id: Some(7) }));
        assert_eq!(verify(b"k", &t, repo, Operation::Upload, &oid.to_uppercase(), 50).map(|g| g.actor_id), Some(Some(7)));
        assert_eq!(verify(b"k", &t, repo, Operation::Upload, &oid, 101), None);
        assert_eq!(verify(b"x", &t, repo, Operation::Upload, &oid, 1), None);
        assert_eq!(verify(b"k", &t, repo, Operation::Download, &oid, 1), None);
        assert_eq!(verify(b"k", &t, RepoId::new(6).unwrap(), Operation::Upload, &oid, 1), None);
        assert_eq!(verify(b"k", &t, repo, Operation::Upload, &"b".repeat(64), 1), None);
        assert_eq!(issue(b"", None, repo, Operation::Upload, &oid, 1), None);
    }
}
