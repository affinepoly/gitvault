//! `gitvault-api-security`, code scanning routes only: SARIF uploads and
//! their status, alerts, instances, analyses (JSON, SARIF download,
//! deletion) and default setup, over the `gitvault-code-scanning` engine.
//!
//! - `Full` is the engine's environment ([`CodeScanningEnv`]): uploads,
//!   analyses, alerts and the processing queue are in memory
//!   ([`MemCodeScanning`]); raw uploads are blobs under
//!   `GITVAULT_CODE_SCANNING_ROOT` when it is set, else in memory
//!   ([`CodeScanningBlobs`]).
//! - Commits and refs come from the core git adapter and pull requests
//!   from the pull request store ([`RepoGit`] for `Full`); an upload for a
//!   commit or ref the repository does not have is refused.
//! - Pull request uploads create and complete check runs of the code
//!   scanning check suite ([`CheckRunPublisher`] for `Full`). The suite's
//!   app id is [`CODE_SCANNING_APP_ID`], which no installed app has, so no
//!   app can edit these runs through the checks API. Annotations are not
//!   stored (the checks store has no annotation table yet); the new alerts
//!   are listed in the output text.
//! - Callers: the user's role from the ability store, the credential layer
//!   over the `security_events` actions
//!   (`gitvault_api_security::memory::credential_permits_via_core`).
//!   Organization security roles are not modelled here, so security
//!   managers act by their repository role.
//! - Uploads are processed by [`Full::code_scanning_worker`], which the
//!   server runs in process while the engine's store is in memory.
//!
//! Held back: the secret scanning, Dependabot and security settings routes
//! of the same crate (their credential mapping is still the interim one).

use std::path::PathBuf;
use std::sync::Arc;

use gitvault_api::app::RepoAbilities;
use gitvault_api::platform::SystemClock;
use gitvault_api::ApiConfig;
use gitvault_api_pulls::PullQueries;
use gitvault_api_security::memory::credential_permits_via_core;
use gitvault_api_security::model::{CodeScanningSetup, RepoSettings, SecurityOrg, SecurityRepo, SimpleUser};
use gitvault_api_security::ports::{OrgActor, SecurityAuthz, SecurityDirectory};
use gitvault_api_security::access::Perm;
use gitvault_api_security::SecurityBase;
use gitvault_authz::{AbilityStore, OrgRole};
use gitvault_blobs::{
    BlobError, BlobRead, BlobStore, ByteSource, DownloadHints, LocalFsBlobStore, MemBlobStore, Namespace, PutOptions,
    StoredBlob,
};
use gitvault_checks::check::{CheckOutput, CheckRun, CheckStatus, CheckSuite, Conclusion, SuiteContext};
use gitvault_checks::ports::CheckStore;
use gitvault_code_scanning::limits::SarifLimits;
use gitvault_code_scanning::memory::MemCodeScanning;
use gitvault_code_scanning::ports::{
    CheckConclusion, CheckOutcome, CheckRunPublisher, CodeScanningEnv, CommitFacts, PullFacts, RepoGit,
};
use gitvault_code_scanning::worker::{SarifWorker, SarifWorkerConfig};
use gitvault_core::auth::{CredentialGrant, RepoFacts};
use gitvault_core::error::{GitError, StorageError};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RefStore;
use gitvault_core::refs::{Oid, RefName};
use gitvault_git::objects::ObjectReader;
use gitvault_issues::ids::IssueNumber;
use gitvault_pulls::ports::PullStore;
use gitvault_repos::model::{AccountKind, Repository, Visibility};
use gitvault_repos::store::{AccountLookup, RepoStore};
use gitvault_security::enablement::RepoSecurityFacts;
use gitvault_security::permissions::SecurityActor;
use gitvault_security::SecurityError;
use gitvault_users::user::AccountType;

use crate::state::Full;

/// The app id of the code scanning check suites. App ids start at 1, so
/// no installed app owns these suites.
pub const CODE_SCANNING_APP_ID: u64 = 0;

/// Raw SARIF uploads: files under a root, or memory.
pub enum CodeScanningBlobs {
    /// In memory (development without `GITVAULT_CODE_SCANNING_ROOT`).
    Memory(MemBlobStore),
    /// Files under `GITVAULT_CODE_SCANNING_ROOT`.
    Local(LocalFsBlobStore),
}

impl BlobStore for CodeScanningBlobs {
    async fn put<S: ByteSource>(&self, ns: Namespace, src: S, opts: PutOptions) -> Result<StoredBlob, BlobError> {
        match self {
            CodeScanningBlobs::Memory(m) => m.put(ns, src, opts).await,
            CodeScanningBlobs::Local(l) => l.put(ns, src, opts).await,
        }
    }

    async fn stat<'a>(&'a self, ns: Namespace, oid: &'a str) -> Result<Option<u64>, BlobError> {
        match self {
            CodeScanningBlobs::Memory(m) => m.stat(ns, oid).await,
            CodeScanningBlobs::Local(l) => l.stat(ns, oid).await,
        }
    }

    async fn open<'a>(&'a self, ns: Namespace, oid: &'a str) -> Result<Option<BlobRead>, BlobError> {
        match self {
            CodeScanningBlobs::Memory(m) => m.open(ns, oid).await,
            CodeScanningBlobs::Local(l) => l.open(ns, oid).await,
        }
    }

    async fn delete<'a>(&'a self, ns: Namespace, oid: &'a str) -> Result<bool, BlobError> {
        match self {
            CodeScanningBlobs::Memory(m) => m.delete(ns, oid).await,
            CodeScanningBlobs::Local(l) => l.delete(ns, oid).await,
        }
    }

    fn presigned_url(&self, _ns: Namespace, _oid: &str, _hints: &DownloadHints) -> Option<String> {
        None
    }
}

/// The engine's state.
pub struct Stores {
    /// Uploads, analyses, alerts, dismissal requests and the queue.
    pub store: MemCodeScanning,
    /// Raw uploads.
    pub blobs: CodeScanningBlobs,
    /// Upload limits (the legacy ones).
    pub limits: SarifLimits,
}

impl Default for Stores {
    fn default() -> Self {
        Self { store: MemCodeScanning::default(), blobs: CodeScanningBlobs::Memory(MemBlobStore::default()), limits: SarifLimits::default() }
    }
}

impl Full {
    /// `self` storing raw SARIF uploads under a directory.
    ///
    /// # Parameters:
    /// - `root`: `GITVAULT_CODE_SCANNING_ROOT`, or `None` for memory.
    ///
    /// # Returns
    /// The application.
    pub fn with_code_scanning(mut self, root: Option<PathBuf>) -> Self {
        if let Some(root) = root {
            self.repo.code_scanning.blobs = CodeScanningBlobs::Local(LocalFsBlobStore::new(root));
        }
        self
    }

    /// The SARIF processing worker over this application.
    ///
    /// # Parameters:
    /// - `owner`: the lease owner id.
    ///
    /// # Returns
    /// The worker; run it with `SarifWorker::run`.
    pub fn code_scanning_worker(self: &Arc<Self>, owner: &str) -> Arc<SarifWorker<Full, gitvault_jobs::SystemClock>> {
        Arc::new(SarifWorker::new(self.clone(), gitvault_jobs::SystemClock, SarifWorkerConfig::new(owner)))
    }

    /// The repository as the security endpoints see it; `default_ref` is
    /// `None` while the default branch does not exist (an empty repository).
    async fn code_scanning_repo(&self, row: Repository) -> SecurityRepo {
        let public = row.visibility == Visibility::Public;
        let has_head = match RefName::new(&format!("refs/heads/{}", row.default_branch)) {
            Ok(head) => matches!(self.core.git.current(row.id, &head).await, Ok(Some(_))),
            Err(_) => false,
        };
        SecurityRepo {
            id: row.id,
            owner_id: row.owner_id,
            owner_login: row.owner_login.clone(),
            name: row.name.clone(),
            owner_is_org: row.owner_kind == AccountKind::Organization,
            public,
            archived: row.archived,
            default_ref: has_head.then(|| format!("refs/heads/{}", row.default_branch)),
            facts: RepoSecurityFacts { public, archived: row.archived, ..RepoSecurityFacts::default() },
            // Plans and Advanced Security are not modelled: code scanning
            // is available on every repository.
            code_scanning: CodeScanningSetup { usable: true, ..CodeScanningSetup::default() },
            settings: RepoSettings::default(),
            delegated_secret_closures: false,
            innersource: false,
        }
    }

    fn abilities_store(&self) -> RepoAbilities<gitvault_api::stores::AnyRepos> {
        RepoAbilities { repos: self.core.repos.clone(), abilities: self.core.abilities.clone() }
    }
}

/// Adapter failures as the ports report them.
struct PortError;

impl PortError {
    /// Any store failure, for the security ports.
    fn unavailable<E>(_: E) -> SecurityError {
        SecurityError::Unavailable
    }

    /// A git failure, for the engine's ports.
    fn git(e: GitError) -> StorageError {
        match e {
            GitError::RepoNotFound => StorageError::Other("repository not found".into()),
            _ => StorageError::Unavailable,
        }
    }
}

// ------------------------------------------------------------- security backend

impl SecurityBase for Full {
    type Authn = <Full as gitvault_api::Backend>::Authn;
    type Directory = Full;
    type Authz = Full;
    type CodeScanning = Full;
    type Clock = SystemClock;

    fn config(&self) -> &ApiConfig {
        self.api_config()
    }
    fn authn(&self) -> &Self::Authn {
        gitvault_api::Backend::authn(self)
    }
    fn directory(&self) -> &Full {
        self
    }
    fn authz(&self) -> &Full {
        self
    }
    fn code_scanning(&self) -> &Full {
        self
    }
    fn clock(&self) -> &SystemClock {
        &SystemClock
    }
}

impl SecurityDirectory for Full {
    async fn repo(&self, id: RepoId) -> Result<Option<SecurityRepo>, SecurityError> {
        let row = self.core.repos.get(id).await.map_err(PortError::unavailable)?.filter(|r| r.active);
        match row {
            Some(r) => Ok(Some(self.code_scanning_repo(r).await)),
            None => Ok(None),
        }
    }

    async fn org(&self, id: u64) -> Result<Option<SecurityOrg>, SecurityError> {
        Ok(self.core.accounts.by_id(id).filter(|a| a.kind == AccountKind::Organization).map(|a| SecurityOrg {
            id: a.id,
            login: a.login,
            code_scanning_api_enabled: true,
            secret_scanning_available: false,
        }))
    }

    async fn org_repos(&self, org: u64) -> Result<Vec<SecurityRepo>, SecurityError> {
        let rows = self.core.repos.list_by_owner(org).await.map_err(PortError::unavailable)?;
        let mut repos = Vec::new();
        for r in rows.into_iter().filter(|r| r.active) {
            repos.push(self.code_scanning_repo(r).await);
        }
        repos.sort_by_key(|r| r.id);
        Ok(repos)
    }

    async fn user(&self, id: u64) -> Result<Option<SimpleUser>, SecurityError> {
        Ok(self.people.accounts.users.store.user_now(id).map(|u| SimpleUser {
            id,
            login: u.login.clone(),
            bot: u.account_type == AccountType::Bot,
            site_admin: u.site_admin,
        }))
    }

    /// Security settings routes are not mounted.
    async fn update_settings(&self, _repo: RepoId, _settings: RepoSettings, _actor: u64) -> Result<Result<(), String>, SecurityError> {
        Ok(Err("Security settings cannot be changed on this server.".into()))
    }
}

impl SecurityAuthz for Full {
    async fn actor<'a>(&'a self, user: u64, repo: &'a SecurityRepo) -> Result<SecurityActor, SecurityError> {
        let role = gitvault_authz::effective_permission(&self.abilities_store(), user, repo.id).map_err(PortError::unavailable)?.role;
        let account = self.people.accounts.users.store.user_now(user);
        Ok(SecurityActor {
            user,
            site_admin: account.as_ref().is_some_and(|u| u.site_admin),
            is_bot: account.as_ref().is_some_and(|u| u.account_type == AccountType::Bot),
            repo_role: role,
            org_role: None,
            vulnerability_manager: false,
            org_owned: repo.owner_is_org,
            advisory_workspace: false,
        })
    }

    async fn org_actor<'a>(&'a self, user: u64, org: &'a SecurityOrg) -> Result<OrgActor, SecurityError> {
        let role = self.abilities_store().org_role(user, org.id).map_err(PortError::unavailable)?;
        Ok(OrgActor { user, admin: role == Some(OrgRole::Owner), role: None })
    }

    fn credential_permits(&self, grant: &dyn CredentialGrant, perm: Perm, repo: Option<&RepoFacts>) -> bool {
        credential_permits_via_core(grant, perm, repo)
    }

    /// Secret scanning routes are not mounted.
    async fn secret_closure_reviewer<'a>(&'a self, _user: u64, _repo: &'a SecurityRepo) -> Result<bool, SecurityError> {
        Ok(false)
    }

    /// Secret scanning routes are not mounted.
    async fn bypass_reviewer<'a>(&'a self, _user: u64, _repo: &'a SecurityRepo) -> Result<bool, SecurityError> {
        Ok(false)
    }

    /// Dependabot routes are not mounted.
    async fn dependabot_requires_dismissal_request<'a>(&'a self, _user: u64, _repo: &'a SecurityRepo) -> Result<bool, SecurityError> {
        Ok(false)
    }
}

// ------------------------------------------------------------- engine environment

impl CodeScanningEnv for Full {
    type Store = MemCodeScanning;
    type Queue = MemCodeScanning;
    type Blobs = CodeScanningBlobs;
    type Git = Full;
    type Checks = Full;

    fn store(&self) -> &MemCodeScanning {
        &self.repo.code_scanning.store
    }
    fn queue(&self) -> &MemCodeScanning {
        &self.repo.code_scanning.store
    }
    fn blobs(&self) -> &CodeScanningBlobs {
        &self.repo.code_scanning.blobs
    }
    fn git(&self) -> &Full {
        self
    }
    fn checks(&self) -> &Full {
        self
    }
    fn limits(&self) -> &SarifLimits {
        &self.repo.code_scanning.limits
    }
}

impl RepoGit for Full {
    async fn commit<'a>(&'a self, repo: RepoId, oid: &'a str) -> Result<Option<CommitFacts>, StorageError> {
        let Some(id) = Oid::new(oid) else { return Ok(None) };
        let found = match self.core.git.read_commit(repo, &id).await {
            Ok(l) => l.found(),
            Err(GitError::RepoNotFound) => None,
            Err(e) => return Err(PortError::git(e)),
        };
        Ok(found.map(|c| CommitFacts { oid: id.as_str().to_owned(), parents: c.parents.iter().map(|p| p.as_str().to_owned()).collect() }))
    }

    /// `repo.refs.find(name)`: the name as given when qualified, else the
    /// branch, else the tag.
    async fn qualify_ref<'a>(&'a self, repo: RepoId, name: &'a str) -> Result<Option<String>, StorageError> {
        let candidates = if name.starts_with("refs/") {
            vec![name.to_owned()]
        } else {
            vec![format!("refs/heads/{name}"), format!("refs/tags/{name}")]
        };
        for c in candidates {
            let Ok(r) = RefName::new(&c) else { continue };
            match self.core.git.current(repo, &r).await {
                Ok(Some(_)) => return Ok(Some(c)),
                Ok(None) | Err(GitError::RepoNotFound) => {}
                Err(e) => return Err(PortError::git(e)),
            }
        }
        Ok(None)
    }

    async fn pull_request(&self, repo: RepoId, number: u64) -> Result<Option<PullFacts>, StorageError> {
        let pr = PullStore::get(&self.collab.pulls, repo, IssueNumber(number)).await?;
        Ok(pr.map(|p| PullFacts {
            number,
            head_repo: p.head.repo,
            head_ref: p.head.ref_short().to_owned(),
            head_sha: p.head.sha.as_str().to_owned(),
            base_ref: p.base.ref_short().to_owned(),
            base_sha: p.base.sha.as_str().to_owned(),
            open: p.is_open(),
        }))
    }

    async fn open_pull_for_head<'a>(&'a self, repo: RepoId, ref_name: &'a str) -> Result<Option<PullFacts>, StorageError> {
        let branch = ref_name.strip_prefix("refs/heads/").unwrap_or(ref_name);
        let pulls = PullQueries::list(&self.collab.pulls, repo).await?;
        Ok(pulls.into_iter().filter(|p| p.is_open() && p.head.repo == Some(repo) && p.head.ref_short() == branch).min_by_key(|p| p.number.0).map(|p| {
            PullFacts {
                number: p.number.0,
                head_repo: p.head.repo,
                head_ref: p.head.ref_short().to_owned(),
                head_sha: p.head.sha.as_str().to_owned(),
                base_ref: p.base.ref_short().to_owned(),
                base_sha: p.base.sha.as_str().to_owned(),
                open: true,
            }
        }))
    }

    async fn default_ref(&self, repo: RepoId) -> Result<Option<String>, StorageError> {
        let row = self.core.repos.get(repo).await.map_err(|_| StorageError::Unavailable)?;
        Ok(row.filter(|r| r.active).map(|r| format!("refs/heads/{}", r.default_branch)))
    }
}

impl CheckRunPublisher for Full {
    /// `CheckRun.create_code_scanning_check_suite` and
    /// `create_code_scanning_check_runs`: the suite of the code scanning
    /// app on the commit, and one in-progress run per tool.
    async fn start<'a>(&'a self, repo: RepoId, head_sha: &'a str, names: &'a [String]) -> Result<Vec<u64>, StorageError> {
        let checks = &self.repo.checks.checks;
        let sha = Oid::new(head_sha).ok_or_else(|| StorageError::Other("invalid head sha".into()))?;
        let now = self.now().max(0) as u64;
        let existing = checks.suites_for_shas(repo, std::slice::from_ref(&sha)).await?;
        let suite = match existing.into_iter().filter(|s| s.app_id == CODE_SCANNING_APP_ID).min_by_key(|s| s.id) {
            Some(s) => s,
            None => {
                let new = CheckSuite {
                    id: 0,
                    repo,
                    head_sha: sha.clone(),
                    app_id: CODE_SCANNING_APP_ID,
                    status: CheckStatus::Queued,
                    conclusion: None,
                    rerequestable: false,
                    check_runs_rerunnable: false,
                    explicit_completion: false,
                    workflow_file_path: None,
                    created_at: now,
                    started_at: None,
                    completed_at: None,
                };
                checks.save_suite(&new).await?
            }
        };
        let mut ids = Vec::with_capacity(names.len());
        for name in names {
            let run = CheckRun {
                id: 0,
                repo,
                check_suite_id: suite.id,
                name: name.clone(),
                display_name: None,
                status: CheckStatus::InProgress,
                conclusion: None,
                details_url: None,
                external_id: None,
                output: CheckOutput::default(),
                created_at: now,
                started_at: Some(now),
                completed_at: None,
            };
            let saved = gitvault_checks::service::save_check_run(checks, run, SuiteContext::default(), now)
                .await
                .map_err(|e| StorageError::Other(format!("{e:?}")))?;
            ids.push(saved.id);
        }
        Ok(ids)
    }

    async fn complete<'a>(&'a self, repo: RepoId, run_id: u64, outcome: &'a CheckOutcome) -> Result<(), StorageError> {
        let checks = &self.repo.checks.checks;
        let Some(mut run) = checks.run(repo, run_id).await? else { return Ok(()) };
        let now = self.now().max(0) as u64;
        run.status = CheckStatus::Completed;
        run.conclusion = Some(match outcome.conclusion {
            CheckConclusion::Success => Conclusion::Success,
            CheckConclusion::Failure => Conclusion::Failure,
        });
        run.completed_at = Some(now);
        run.output = CheckOutput {
            title: Some(outcome.title.clone()),
            summary: Some(outcome.summary.clone()),
            text: (!outcome.text.is_empty()).then(|| outcome.text.clone()),
            ..CheckOutput::default()
        };
        gitvault_checks::service::save_check_run(checks, run, SuiteContext::default(), now)
            .await
            .map_err(|e| StorageError::Other(format!("{e:?}")))?;
        Ok(())
    }
}
