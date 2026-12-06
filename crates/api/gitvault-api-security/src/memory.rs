//! In-memory adapters and backend for tests and local runs.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use gitvault_api::platform::clock::ManualClock;
use gitvault_api::ApiConfig;
use gitvault_core::auth::{Action, CredentialGrant, RepoFacts};
use gitvault_core::memory::MemTokens;
use gitvault_core::RepoId;
use gitvault_security::code_scanning::DismissedReason;
use gitvault_security::code_scanning::pending_request_exists;
use gitvault_security::memory::{MemCodeScanningEngine, MemSecretDetector};
use gitvault_security::permissions::SecurityActor;
use gitvault_security::SecurityError;

use crate::access::Perm;
use crate::model::{
    Analysis, BypassPlaceholder, CodeScanningAlertMeta, DependabotRecord, RepoSettings, SecretAlertMeta,
    SecurityOrg, SecurityRepo, SimpleUser,
};
use crate::ports::{
    CodeScanningStore, DependabotStore, OrgActor, SecretScanningStore, SecurityAuthz, SecurityDirectory,
};
use crate::SecurityBackend;

/// A recorded code scanning dismissal request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DismissalRequest {
    pub repo: RepoId,
    pub number: u64,
    pub requester: u64,
    pub reason: DismissedReason,
    pub comment: String,
}

/// Every port of this crate over maps.
#[derive(Default)]
pub struct MemSecurity {
    pub repos: Mutex<HashMap<RepoId, SecurityRepo>>,
    pub orgs: Mutex<HashMap<u64, SecurityOrg>>,
    pub users: Mutex<HashMap<u64, SimpleUser>>,
    pub actors: Mutex<HashMap<(u64, RepoId), SecurityActor>>,
    pub org_actors: Mutex<HashMap<(u64, u64), OrgActor>>,
    /// When set, settings changes are refused with this message.
    pub refuse_settings: Mutex<Option<String>>,
    pub code_meta: Mutex<HashMap<(RepoId, u64), CodeScanningAlertMeta>>,
    pub analyses: Mutex<HashMap<RepoId, Vec<Analysis>>>,
    pub dismissal_requests: Mutex<Vec<DismissalRequest>>,
    pub secret_meta: Mutex<HashMap<(RepoId, u64), SecretAlertMeta>>,
    pub placeholders: Mutex<HashMap<(RepoId, String), BypassPlaceholder>>,
    pub dependabot: Mutex<Vec<DependabotRecord>>,
    pub closure_reviewers: Mutex<HashSet<(u64, RepoId)>>,
    pub bypass_reviewers: Mutex<HashSet<(u64, RepoId)>>,
    pub dependabot_request_required: Mutex<HashSet<(u64, RepoId)>>,
}

impl MemSecurity {
    pub fn add_repo(&self, repo: SecurityRepo) {
        self.repos.lock().unwrap().insert(repo.id, repo);
    }
    pub fn add_org(&self, org: SecurityOrg) {
        self.orgs.lock().unwrap().insert(org.id, org);
    }
    pub fn add_user(&self, user: SimpleUser) {
        self.users.lock().unwrap().insert(user.id, user);
    }
    pub fn set_actor(&self, repo: RepoId, actor: SecurityActor) {
        self.actors.lock().unwrap().insert((actor.user, repo), actor);
    }
    pub fn set_org_actor(&self, org: u64, actor: OrgActor) {
        self.org_actors.lock().unwrap().insert((actor.user, org), actor);
    }
    pub fn repo_settings(&self, repo: RepoId) -> RepoSettings {
        self.repos.lock().unwrap()[&repo].settings.clone()
    }
}

impl SecurityDirectory for MemSecurity {
    async fn repo(&self, id: RepoId) -> Result<Option<SecurityRepo>, SecurityError> {
        Ok(self.repos.lock().unwrap().get(&id).cloned())
    }

    async fn org(&self, id: u64) -> Result<Option<SecurityOrg>, SecurityError> {
        Ok(self.orgs.lock().unwrap().get(&id).cloned())
    }

    async fn org_repos(&self, org: u64) -> Result<Vec<SecurityRepo>, SecurityError> {
        let mut v: Vec<_> =
            self.repos.lock().unwrap().values().filter(|r| r.owner_is_org && r.owner_id == org).cloned().collect();
        v.sort_by_key(|r| r.id);
        Ok(v)
    }

    async fn user(&self, id: u64) -> Result<Option<SimpleUser>, SecurityError> {
        Ok(self.users.lock().unwrap().get(&id).cloned())
    }

    async fn update_settings(&self, repo: RepoId, settings: RepoSettings, _actor: u64) -> Result<Result<(), String>, SecurityError> {
        if let Some(m) = self.refuse_settings.lock().unwrap().clone() {
            return Ok(Err(m));
        }
        let mut repos = self.repos.lock().unwrap();
        let r = repos.get_mut(&repo).ok_or(SecurityError::NotFound)?;
        r.settings = settings;
        Ok(Ok(()))
    }
}

/// Interim credential mapping onto the core actions until the core
/// `Action` set has security abilities: reads need `ReadRefs`, alert writes
/// `WriteRef`, settings `AdminRepo`. Organization lists defer to the
/// per-repository filter.
pub fn credential_permits_via_core(grant: &dyn CredentialGrant, perm: Perm, repo: Option<&RepoFacts>) -> bool {
    let Some(repo) = repo else { return true };
    let action = match perm {
        Perm::ReadRepo
        | Perm::ReadCodeScanning
        | Perm::ReadSecretScanning
        | Perm::ReadDependabot
        | Perm::ListOrgCodeScanning
        | Perm::ListOrgSecretScanning
        | Perm::ListOrgDependabot => Action::ReadRefs,
        Perm::WriteCodeScanning | Perm::WriteSecretScanning | Perm::WriteDependabot | Perm::BypassPushProtection => {
            Action::WriteRef
        }
        Perm::ReadVulnerabilityAlertsConfig
        | Perm::AdminVulnerabilityAlerts
        | Perm::ReadAutomatedSecurityFixes
        | Perm::AdminAutomatedSecurityFixes
        | Perm::TogglePrivateVulnerabilityReporting => Action::AdminRepo,
    };
    grant.permits(action, repo)
}

impl SecurityAuthz for MemSecurity {
    async fn actor<'a>(&'a self, user: u64, repo: &'a SecurityRepo) -> Result<SecurityActor, SecurityError> {
        Ok(self
            .actors
            .lock()
            .unwrap()
            .get(&(user, repo.id))
            .copied()
            .unwrap_or(SecurityActor { user, org_owned: repo.owner_is_org, ..SecurityActor::default() }))
    }

    async fn org_actor<'a>(&'a self, user: u64, org: &'a SecurityOrg) -> Result<OrgActor, SecurityError> {
        Ok(self.org_actors.lock().unwrap().get(&(user, org.id)).copied().unwrap_or(OrgActor { user, ..OrgActor::default() }))
    }

    fn credential_permits(&self, grant: &dyn CredentialGrant, perm: Perm, repo: Option<&RepoFacts>) -> bool {
        credential_permits_via_core(grant, perm, repo)
    }

    async fn secret_closure_reviewer<'a>(&'a self, user: u64, repo: &'a SecurityRepo) -> Result<bool, SecurityError> {
        Ok(self.closure_reviewers.lock().unwrap().contains(&(user, repo.id)))
    }

    async fn bypass_reviewer<'a>(&'a self, user: u64, repo: &'a SecurityRepo) -> Result<bool, SecurityError> {
        Ok(self.bypass_reviewers.lock().unwrap().contains(&(user, repo.id)))
    }

    async fn dependabot_requires_dismissal_request<'a>(&'a self, user: u64, repo: &'a SecurityRepo) -> Result<bool, SecurityError> {
        Ok(self.dependabot_request_required.lock().unwrap().contains(&(user, repo.id)))
    }
}

impl CodeScanningStore for MemSecurity {
    async fn meta(&self, repo: RepoId, number: u64) -> Result<Option<CodeScanningAlertMeta>, SecurityError> {
        Ok(self.code_meta.lock().unwrap().get(&(repo, number)).cloned())
    }

    async fn put_meta(&self, repo: RepoId, number: u64, meta: CodeScanningAlertMeta) -> Result<(), SecurityError> {
        self.code_meta.lock().unwrap().insert((repo, number), meta);
        Ok(())
    }

    async fn analyses(&self, repo: RepoId) -> Result<Vec<Analysis>, SecurityError> {
        Ok(self.analyses.lock().unwrap().get(&repo).cloned().unwrap_or_default())
    }

    async fn pending_request(&self, repo: RepoId, number: u64) -> Result<bool, SecurityError> {
        Ok(self.dismissal_requests.lock().unwrap().iter().any(|r| r.repo == repo && r.number == number))
    }

    async fn request_dismissal(
        &self,
        repo: RepoId,
        number: u64,
        requester: u64,
        reason: DismissedReason,
        comment: String,
    ) -> Result<(), SecurityError> {
        let mut v = self.dismissal_requests.lock().unwrap();
        if v.iter().any(|r| r.repo == repo && r.number == number) {
            return Err(pending_request_exists().into());
        }
        v.push(DismissalRequest { repo, number, requester, reason, comment });
        Ok(())
    }
}

impl SecretScanningStore for MemSecurity {
    async fn meta(&self, repo: RepoId, number: u64) -> Result<Option<SecretAlertMeta>, SecurityError> {
        Ok(self.secret_meta.lock().unwrap().get(&(repo, number)).cloned())
    }

    async fn put_meta(&self, repo: RepoId, number: u64, meta: SecretAlertMeta) -> Result<(), SecurityError> {
        self.secret_meta.lock().unwrap().insert((repo, number), meta);
        Ok(())
    }

    async fn placeholder<'a>(&'a self, repo: RepoId, id: &'a str) -> Result<Option<BypassPlaceholder>, SecurityError> {
        Ok(self.placeholders.lock().unwrap().get(&(repo, id.to_owned())).cloned())
    }

    async fn remove_placeholder<'a>(&'a self, repo: RepoId, id: &'a str) -> Result<(), SecurityError> {
        self.placeholders.lock().unwrap().remove(&(repo, id.to_owned()));
        Ok(())
    }
}

impl DependabotStore for MemSecurity {
    async fn alerts(&self, repo: RepoId) -> Result<Vec<DependabotRecord>, SecurityError> {
        Ok(self.dependabot.lock().unwrap().iter().filter(|r| r.repo == repo).cloned().collect())
    }

    async fn save(&self, record: DependabotRecord) -> Result<(), SecurityError> {
        let mut v = self.dependabot.lock().unwrap();
        match v.iter_mut().find(|r| r.repo == record.repo && r.alert.number == record.alert.number) {
            Some(r) => *r = record,
            None => v.push(record),
        }
        Ok(())
    }
}

/// A complete in-memory backend.
pub struct MemSecurityBackend {
    pub config: ApiConfig,
    pub tokens: MemTokens,
    pub store: MemSecurity,
    pub engine: MemCodeScanningEngine,
    pub detector: MemSecretDetector,
    pub clock: ManualClock,
}

impl MemSecurityBackend {
    pub fn new(config: ApiConfig, now: u64) -> Self {
        Self {
            config,
            tokens: MemTokens::default(),
            store: MemSecurity::default(),
            engine: MemCodeScanningEngine::default(),
            detector: MemSecretDetector::default(),
            clock: ManualClock::new(now),
        }
    }
}

impl SecurityBackend for MemSecurityBackend {
    type Authn = MemTokens;
    type Directory = MemSecurity;
    type Authz = MemSecurity;
    type Engine = MemCodeScanningEngine;
    type CodeScanning = MemSecurity;
    type Detector = MemSecretDetector;
    type Secrets = MemSecurity;
    type Dependabot = MemSecurity;
    type Clock = ManualClock;

    fn config(&self) -> &ApiConfig {
        &self.config
    }
    fn authn(&self) -> &MemTokens {
        &self.tokens
    }
    fn directory(&self) -> &MemSecurity {
        &self.store
    }
    fn authz(&self) -> &MemSecurity {
        &self.store
    }
    fn engine(&self) -> &MemCodeScanningEngine {
        &self.engine
    }
    fn code_scanning(&self) -> &MemSecurity {
        &self.store
    }
    fn detector(&self) -> &MemSecretDetector {
        &self.detector
    }
    fn secrets(&self) -> &MemSecurity {
        &self.store
    }
    fn dependabot(&self) -> &MemSecurity {
        &self.store
    }
    fn clock(&self) -> &ManualClock {
        &self.clock
    }
}
