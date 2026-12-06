//! In-memory adapters for every port in this crate.

use std::collections::{HashMap, HashSet};
use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_core::error::StorageError;
use gitvault_core::RepoId;
use gitvault_repos::{Account, Repository};

use crate::autolink::{Autolink, AutolinkStore};
use crate::deploy_key::{DeployKey, DeployKeyStore, KeyScreen};
use crate::events::{AdminEvent, AdminEvents};
use crate::fork::ForkCloner;
use crate::invitation::{Collaborators, Invitation, InvitationStore, InvitePermission};
use crate::star::{Star, StarStore};
use crate::topic::TopicStore;
use crate::transfer::TransferExecutor;

/// Records events.
#[derive(Default)]
pub struct RecordingEvents {
    events: Mutex<Vec<AdminEvent>>,
}

impl RecordingEvents {
    /// Returns and clears the recorded events.
    pub fn take(&self) -> Vec<AdminEvent> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

impl AdminEvents for RecordingEvents {
    fn emit(&self, event: AdminEvent) {
        self.events.lock().unwrap().push(event);
    }
}

/// Deploy keys plus the fingerprints of user keys (which share the index).
#[derive(Default)]
pub struct MemDeployKeys {
    state: Mutex<(u64, Vec<DeployKey>, HashSet<String>)>,
}

impl MemDeployKeys {
    /// Registers a user key fingerprint (base64, no prefix).
    pub fn add_user_key_fingerprint(&self, fp: &str) {
        self.state.lock().unwrap().2.insert(fp.to_owned());
    }

    /// Seeds a row as is (tests).
    pub fn put(&self, key: DeployKey) {
        let mut s = self.state.lock().unwrap();
        s.0 = s.0.max(key.id);
        s.1.push(key);
    }
}

impl DeployKeyStore for MemDeployKeys {
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<DeployKey>, StorageError>> + Send + '_ {
        let mut v: Vec<DeployKey> = self.state.lock().unwrap().1.iter().filter(|k| k.repository_id == repo).cloned().collect();
        v.sort_by_key(|k| k.id);
        ready(Ok(v))
    }

    fn get(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<DeployKey>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().1.iter().find(|k| k.repository_id == repo && k.id == id).cloned()))
    }

    fn find_by_fingerprint<'a>(&'a self, fp: &'a str) -> impl Future<Output = Result<Option<DeployKey>, StorageError>> + Send + 'a {
        ready(Ok(self.state.lock().unwrap().1.iter().find(|k| k.fingerprint_sha256 == fp).cloned()))
    }

    fn find(&self, id: u64) -> impl Future<Output = Result<Option<DeployKey>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().1.iter().find(|k| k.id == id).cloned()))
    }

    fn fingerprint_in_use<'a>(&'a self, fp: &'a str) -> impl Future<Output = Result<bool, StorageError>> + Send + 'a {
        let s = self.state.lock().unwrap();
        ready(Ok(s.2.contains(fp) || s.1.iter().any(|k| k.fingerprint_sha256 == fp)))
    }

    fn insert(&self, mut key: DeployKey) -> impl Future<Output = Result<DeployKey, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        if s.2.contains(&key.fingerprint_sha256) || s.1.iter().any(|k| k.fingerprint_sha256 == key.fingerprint_sha256) {
            return ready(Err(StorageError::Conflict { table: "public_keys" }));
        }
        s.0 += 1;
        key.id = s.0;
        s.1.push(key.clone());
        ready(Ok(key))
    }

    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let before = s.1.len();
        s.1.retain(|k| !(k.repository_id == repo && k.id == id));
        ready(Ok(s.1.len() != before))
    }
}

/// Configurable key screening.
#[derive(Default)]
pub struct MemKeyScreen {
    blocklisted: Mutex<HashSet<String>>,
    signing: Mutex<HashSet<String>>,
    disabled: Mutex<HashSet<RepoId>>,
}

impl MemKeyScreen {
    pub fn blocklist(&self, fp: &str) {
        self.blocklisted.lock().unwrap().insert(fp.to_owned());
    }
    pub fn add_signing_key(&self, fp: &str) {
        self.signing.lock().unwrap().insert(fp.to_owned());
    }
    pub fn disable_deploy_keys(&self, repo: RepoId) {
        self.disabled.lock().unwrap().insert(repo);
    }
}

impl KeyScreen for MemKeyScreen {
    fn blocklisted(&self, fp: &str) -> bool {
        self.blocklisted.lock().unwrap().contains(fp)
    }
    fn infineon(&self, _: &[u8]) -> bool {
        false
    }
    fn signing_key_in_use(&self, fp: &str) -> bool {
        self.signing.lock().unwrap().contains(fp)
    }
    fn deploy_keys_disabled(&self, repo: RepoId) -> bool {
        self.disabled.lock().unwrap().contains(&repo)
    }
}

#[derive(Default)]
pub struct MemAutolinks {
    state: Mutex<(u64, Vec<Autolink>)>,
}

impl AutolinkStore for MemAutolinks {
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Autolink>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().1.iter().filter(|l| l.repository_id == repo).cloned().collect()))
    }

    fn get(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<Option<Autolink>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().1.iter().find(|l| l.repository_id == repo && l.id == id).cloned()))
    }

    fn insert(&self, mut link: Autolink) -> impl Future<Output = Result<Autolink, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let dup = s.1.iter().any(|l| l.repository_id == link.repository_id && l.key_prefix.eq_ignore_ascii_case(&link.key_prefix));
        if dup {
            return ready(Err(StorageError::Conflict { table: "key_links" }));
        }
        s.0 += 1;
        link.id = s.0;
        s.1.push(link.clone());
        ready(Ok(link))
    }

    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let before = s.1.len();
        s.1.retain(|l| !(l.repository_id == repo && l.id == id));
        ready(Ok(s.1.len() != before))
    }
}

#[derive(Default)]
pub struct MemTopics {
    topics: Mutex<HashMap<RepoId, Vec<String>>>,
}

impl TopicStore for MemTopics {
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<String>, StorageError>> + Send + '_ {
        ready(Ok(self.topics.lock().unwrap().get(&repo).cloned().unwrap_or_default()))
    }

    fn set<'a>(&'a self, repo: RepoId, names: &'a [String]) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.topics.lock().unwrap().insert(repo, names.to_vec());
        ready(Ok(()))
    }
}

#[derive(Default)]
pub struct MemInvitations {
    state: Mutex<(u64, Vec<Invitation>)>,
}

impl MemInvitations {
    /// Seeds a row as is (tests).
    pub fn put(&self, inv: Invitation) {
        let mut s = self.state.lock().unwrap();
        s.0 = s.0.max(inv.id);
        s.1.push(inv);
    }
}

impl InvitationStore for MemInvitations {
    fn list_for_repo(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Invitation>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().1.iter().filter(|i| i.repository_id == repo).cloned().collect()))
    }

    fn list_for_invitee(&self, user: u64) -> impl Future<Output = Result<Vec<Invitation>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().1.iter().filter(|i| i.invitee_id == user).cloned().collect()))
    }

    fn get(&self, id: u64) -> impl Future<Output = Result<Option<Invitation>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().1.iter().find(|i| i.id == id).cloned()))
    }

    fn find(&self, repo: RepoId, invitee: u64) -> impl Future<Output = Result<Option<Invitation>, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().1.iter().find(|i| i.repository_id == repo && i.invitee_id == invitee).cloned()))
    }

    fn count_since(&self, repo: RepoId, since: i64) -> impl Future<Output = Result<usize, StorageError>> + Send + '_ {
        ready(Ok(self.state.lock().unwrap().1.iter().filter(|i| i.repository_id == repo && i.created_at >= since).count()))
    }

    fn insert(&self, mut inv: Invitation) -> impl Future<Output = Result<Invitation, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        if s.1.iter().any(|i| i.repository_id == inv.repository_id && i.invitee_id == inv.invitee_id) {
            return ready(Err(StorageError::Conflict { table: "repository_invitations" }));
        }
        s.0 += 1;
        inv.id = s.0;
        s.1.push(inv.clone());
        ready(Ok(inv))
    }

    fn update(&self, inv: Invitation) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let res = match s.1.iter_mut().find(|i| i.id == inv.id) {
            Some(row) => {
                *row = inv;
                Ok(())
            }
            None => Err(StorageError::Other("invitation not found".into())),
        };
        ready(res)
    }

    fn delete(&self, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let before = s.1.len();
        s.1.retain(|i| i.id != id);
        ready(Ok(s.1.len() != before))
    }
}

#[derive(Default)]
pub struct MemCollaborators {
    members: Mutex<HashMap<(RepoId, u64), InvitePermission>>,
    org_members: Mutex<HashSet<(u64, u64)>>,
}

impl MemCollaborators {
    pub fn add_org_member(&self, org: u64, user: u64) {
        self.org_members.lock().unwrap().insert((org, user));
    }
}

impl Collaborators for MemCollaborators {
    fn permission(&self, repo: RepoId, user: u64) -> impl Future<Output = Result<Option<InvitePermission>, StorageError>> + Send + '_ {
        ready(Ok(self.members.lock().unwrap().get(&(repo, user)).copied()))
    }
    fn add(&self, repo: RepoId, user: u64, p: InvitePermission) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.members.lock().unwrap().insert((repo, user), p);
        ready(Ok(()))
    }
    fn update(&self, repo: RepoId, user: u64, p: InvitePermission) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.members.lock().unwrap().insert((repo, user), p);
        ready(Ok(()))
    }
    fn is_org_member(&self, org: u64, user: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        ready(Ok(self.org_members.lock().unwrap().contains(&(org, user))))
    }
}

#[derive(Default)]
pub struct MemStars {
    stars: Mutex<Vec<Star>>,
}

impl StarStore for MemStars {
    fn for_repo(&self, repo: RepoId) -> impl Future<Output = Result<Vec<Star>, StorageError>> + Send + '_ {
        let mut v: Vec<Star> = self.stars.lock().unwrap().iter().filter(|s| s.repository_id == repo).cloned().collect();
        v.sort_by_key(|s| s.created_at);
        ready(Ok(v))
    }
    fn for_user(&self, user: u64) -> impl Future<Output = Result<Vec<Star>, StorageError>> + Send + '_ {
        let mut v: Vec<Star> = self.stars.lock().unwrap().iter().filter(|s| s.user_id == user).cloned().collect();
        v.sort_by_key(|s| s.created_at);
        v.truncate(crate::star::STARRED_REPOSITORY_LIMIT);
        ready(Ok(v))
    }
    fn get(&self, repo: RepoId, user: u64) -> impl Future<Output = Result<Option<Star>, StorageError>> + Send + '_ {
        ready(Ok(self.stars.lock().unwrap().iter().find(|s| s.repository_id == repo && s.user_id == user).cloned()))
    }
    fn add(&self, star: Star) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut v = self.stars.lock().unwrap();
        if v.iter().any(|s| s.repository_id == star.repository_id && s.user_id == star.user_id) {
            return ready(Ok(false));
        }
        v.push(star);
        ready(Ok(true))
    }
    fn remove(&self, repo: RepoId, user: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut v = self.stars.lock().unwrap();
        let before = v.len();
        v.retain(|s| !(s.repository_id == repo && s.user_id == user));
        ready(Ok(v.len() != before))
    }
    fn count(&self, repo: RepoId) -> impl Future<Output = Result<u64, StorageError>> + Send + '_ {
        ready(Ok(self.stars.lock().unwrap().iter().filter(|s| s.repository_id == repo).count() as u64))
    }
}

/// Records clone requests as `(parent, fork, default_branch_only)`.
#[derive(Default)]
pub struct RecordingCloner {
    clones: Mutex<Vec<(RepoId, RepoId, bool)>>,
}

impl RecordingCloner {
    pub fn clones(&self) -> Vec<(RepoId, RepoId, bool)> {
        self.clones.lock().unwrap().clone()
    }
}

impl ForkCloner for RecordingCloner {
    fn enqueue_clone<'a>(&'a self, parent: &'a Repository, fork: &'a Repository, one: bool) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.clones.lock().unwrap().push((parent.id, fork.id, one));
        ready(Ok(()))
    }
}

/// What a [`RecordingTransfers`] was asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferCall {
    Request { repo: RepoId, target: u64 },
    Now { repo: RepoId, target: u64, team_ids: Vec<u64>, new_name: String },
}

#[derive(Default)]
pub struct RecordingTransfers {
    calls: Mutex<Vec<TransferCall>>,
}

impl RecordingTransfers {
    pub fn calls(&self) -> Vec<TransferCall> {
        self.calls.lock().unwrap().clone()
    }
}

impl TransferExecutor for RecordingTransfers {
    fn start_request<'a>(&'a self, repo: &'a Repository, target: &'a Account, _: &'a Account) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.calls.lock().unwrap().push(TransferCall::Request { repo: repo.id, target: target.id });
        ready(Ok(()))
    }
    fn transfer_now<'a>(
        &'a self,
        repo: &'a Repository,
        target: &'a Account,
        _: &'a Account,
        team_ids: &'a [u64],
        new_name: &'a str,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        self.calls.lock().unwrap().push(TransferCall::Now { repo: repo.id, target: target.id, team_ids: team_ids.to_vec(), new_name: new_name.to_owned() });
        ready(Ok(()))
    }
}
