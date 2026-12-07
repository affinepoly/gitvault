//! Runner registration, OAuth, broker sessions and messages, and the
//! [`RunnerService`] the REST API lists and edits runners through.
//!
//! The flow is the runner's "runner admin" one: `config.sh` trades a
//! registration token for a registration (and its RSA public key), then
//! signs OAuth client assertions with its private key to get short-lived
//! access tokens for the broker and the run service.

use gitvault_actions::ports::{RunnerService, Upstream};
use gitvault_actions::runners::{GroupVisibility, Label, LabelType, Runner, RunnerGroup, RunnerOwner, RunnerStatus, DEFAULT_GROUP_ID};
use serde_json::{json, Value};

use crate::crypto::{Guid, Jws, RunnerPublicKey};
use crate::engine::Engine;
use crate::error::EngineError;
use crate::model::{CredentialKind, LabelRecord, RunnerRecord, SessionRecord};
use crate::ports::{EngineHost, LogStore};
use crate::store::{EngineStore, Sequence};

/// What `config.sh` sends to register a runner.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegisterRequest {
    /// The runner name.
    pub name: String,
    /// The runner group; the default group when `None`.
    pub group_id: Option<u64>,
    /// Labels: name and whether the runner marks it as a system label.
    pub labels: Vec<(String, bool)>,
    /// The runner's RSA public key (`RSAKeyValue` XML).
    pub public_key: String,
    /// The runner takes one job, then unregisters.
    pub ephemeral: bool,
    /// The runner does not self-update.
    pub disable_update: bool,
    /// The runner version.
    pub version: String,
    /// Replace a runner with the same name.
    pub replace: bool,
}

/// An OAuth access token for a runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessToken {
    /// The bearer token.
    pub access_token: String,
    /// Its lifetime in seconds.
    pub expires_in: i64,
}

/// A broker message for a runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokerMessage {
    /// The message id.
    pub message_id: u64,
    /// `RunnerJobRequest` or `JobCancel`.
    pub message_type: &'static str,
    /// The JSON body (a string, as the protocol carries it).
    pub body: String,
}

/// Runner limits.
struct Limits;

impl Limits {
    const NAME: usize = 64;
    const LABEL: usize = 256;
    const LABELS: usize = 100;
    /// Clock skew allowed on client assertions, in seconds.
    const SKEW: i64 = 300;
    /// The longest client assertion lifetime accepted, in seconds.
    const ASSERTION_LIFETIME: i64 = 15 * 60;
}

impl<S: EngineStore, L: LogStore> Engine<S, L> {
    /// The default runner group of an owner (stored settings win).
    ///
    /// # Parameters:
    /// - `owner`: the owner.
    ///
    /// # Returns
    /// The group.
    pub fn default_group(owner: RunnerOwner) -> RunnerGroup {
        RunnerGroup {
            id: DEFAULT_GROUP_ID,
            name: "Default".into(),
            visibility: GroupVisibility::All,
            allow_public: false,
            inherited: false,
            inherited_allow_public: false,
            selected_repository_ids: vec![],
            selected_workflow_refs: vec![],
            restricted_to_workflows: false,
            hosted: false,
            precreated: false,
            owner,
        }
    }

    /// The runner groups of an owner, the default group first.
    ///
    /// # Parameters:
    /// - `owner`: the owner.
    ///
    /// # Returns
    /// The groups.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn groups_of(&self, owner: RunnerOwner) -> Result<Vec<RunnerGroup>, EngineError> {
        let stored = self.store.groups(owner).await?;
        let mut out = vec![stored.iter().find(|g| g.id == DEFAULT_GROUP_ID).cloned().unwrap_or_else(|| Self::default_group(owner))];
        out.extend(stored.into_iter().filter(|g| g.id != DEFAULT_GROUP_ID));
        Ok(out)
    }

    /// Registers a runner.
    ///
    /// # Parameters:
    /// - `owner`: the owner the registration token was for.
    /// - `req`: the registration.
    ///
    /// # Returns
    /// The runner.
    ///
    /// # Errors
    /// [`EngineError::Invalid`] for a bad name, label, key or group,
    /// [`EngineError::Conflict`] when the name is taken and `replace` is not set.
    pub async fn register_runner(&self, owner: RunnerOwner, req: RegisterRequest) -> Result<RunnerRecord, EngineError> {
        let name = req.name.trim().to_owned();
        if name.is_empty() || name.chars().count() > Limits::NAME || name.chars().any(|c| c.is_control()) {
            return Err(EngineError::invalid("Invalid runner name"));
        }
        let key = RunnerPublicKey::from_xml(&req.public_key)?;
        let group_id = req.group_id.unwrap_or(DEFAULT_GROUP_ID);
        if !self.groups_of(owner).await?.iter().any(|g| g.id == group_id) {
            return Err(EngineError::invalid("Runner group not found"));
        }
        if req.labels.len() > Limits::LABELS {
            return Err(EngineError::invalid("Too many labels"));
        }
        let mut labels: Vec<LabelRecord> = Vec::new();
        for (label, system) in &req.labels {
            let label = label.trim();
            if label.is_empty() || label.len() > Limits::LABEL || label.contains(',') || label.chars().any(|c| c.is_control()) {
                return Err(EngineError::invalid("Invalid label"));
            }
            if labels.iter().any(|l| l.name.eq_ignore_ascii_case(label)) {
                continue;
            }
            labels.push(LabelRecord { id: self.store.next_id(Sequence::Label).await?, name: label.to_owned(), system: *system });
        }
        if !labels.iter().any(|l| l.name.eq_ignore_ascii_case("self-hosted")) {
            labels.insert(0, LabelRecord { id: self.store.next_id(Sequence::Label).await?, name: "self-hosted".into(), system: true });
        }
        let os = labels.iter().find(|l| l.system && ["linux", "windows", "macos"].contains(&l.name.to_ascii_lowercase().as_str()));
        let arch = labels.iter().find(|l| l.system && ["x64", "x86", "arm", "arm64"].contains(&l.name.to_ascii_lowercase().as_str()));
        let existing = self.store.runners(owner).await?.into_iter().find(|r| r.name.eq_ignore_ascii_case(&name));
        if let Some(old) = existing {
            if !req.replace {
                return Err(EngineError::conflict("A runner exists with the same name"));
            }
            self.remove_runner(owner, old.id).await?;
        }
        let runner = RunnerRecord {
            id: self.store.next_id(Sequence::Runner).await?,
            name,
            owner,
            group_id,
            os: os.map(|l| l.name.clone()).unwrap_or_else(|| "Linux".into()),
            arch: arch.map(|l| l.name.clone()),
            labels,
            version: req.version.chars().take(32).collect(),
            ephemeral: req.ephemeral,
            disable_update: req.disable_update,
            public_key: key.to_xml(),
            client_id: Guid::random()?,
            created_at: self.now(),
            last_seen: None,
            busy_job: None,
            retired: false,
            version_row: 0,
        };
        self.store.insert_runner(runner.clone()).await.map_err(|e| match e {
            gitvault_core::StorageError::Conflict { .. } => EngineError::conflict("A runner exists with the same name"),
            e => e.into(),
        })?;
        Ok(runner)
    }

    /// Deletes a runner and revokes its tokens. A job it runs is
    /// cancelled.
    ///
    /// # Parameters:
    /// - `owner`: the owner the caller acts for.
    /// - `id`: the runner.
    ///
    /// # Returns
    /// Whether it existed under that owner.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn remove_runner(&self, owner: RunnerOwner, id: u64) -> Result<bool, EngineError> {
        let Some(r) = self.store.runner(id).await?.filter(|r| r.owner == owner) else { return Ok(false) };
        self.store.revoke_credentials(CredentialKind::RunnerAccess { runner_id: id }).await?;
        if let Some(job) = r.busy_job {
            self.request_cancel_job(job, true).await?;
        }
        Ok(self.store.delete_runner(id).await?)
    }

    /// The connection data the runner's service client reads before it
    /// talks to the broker (`GET <tenant>/_apis/connectionData`): the
    /// runner's identity and one public access mapping, no services.
    ///
    /// # Parameters:
    /// - `runner`: the authenticated runner.
    ///
    /// # Returns
    /// The JSON body.
    pub fn connection_data(&self, runner: &RunnerRecord) -> Value {
        // Stable identifiers: the protocol needs GUIDs, nothing reads them back.
        let instance = "6d5b3f2a-8c1e-4f7a-9b0d-2e4c6a8f1b3d";
        let identity = json!({
            "id": format!("00000000-0000-4000-8000-{:012x}", runner.id & 0xffff_ffff_ffff),
            "descriptor": format!("System:ServiceIdentity;runner-{}", runner.id),
            "providerDisplayName": runner.name,
            "isActive": true,
            "properties": {},
        });
        json!({
            "authenticatedUser": identity,
            "authorizedUser": identity,
            "instanceId": instance,
            "deploymentId": instance,
            "locationServiceData": {
                "serviceOwner": "00000000-0000-0000-0000-000000000000",
                "defaultAccessMappingMoniker": "PublicAccessMapping",
                "lastChangeId": 1,
                "lastChangeId64": 1,
                "clientCacheFresh": false,
                "accessMappings": [{
                    "displayName": "Public Access Mapping",
                    "moniker": "PublicAccessMapping",
                    "accessPoint": self.config().tenant_url(),
                }],
                "serviceDefinitions": [],
            },
        })
    }

    /// Trades a signed client assertion for an access token.
    ///
    /// # Parameters:
    /// - `assertion`: the JWT the runner signed with its private key.
    ///
    /// # Returns
    /// The access token.
    ///
    /// # Errors
    /// [`EngineError::Unauthorized`] when the assertion is malformed,
    /// expired, for another audience, or not signed by the runner's key.
    pub async fn oauth_token(&self, assertion: &str) -> Result<AccessToken, EngineError> {
        let now = self.now();
        let jws = Jws::decode(assertion)?;
        let alg = jws.header.get("alg").and_then(Value::as_str).unwrap_or_default().to_owned();
        let claim = |k: &str| jws.claims.get(k);
        let sub = claim("sub").and_then(Value::as_str).ok_or(EngineError::Unauthorized)?;
        if claim("iss").and_then(Value::as_str) != Some(sub) {
            return Err(EngineError::Unauthorized);
        }
        let aud_ok = match claim("aud") {
            Some(Value::String(a)) => *a == self.config.authorization_url(),
            Some(Value::Array(a)) => a.iter().any(|v| v.as_str() == Some(&self.config.authorization_url())),
            _ => false,
        };
        let exp = claim("exp").and_then(Value::as_i64).ok_or(EngineError::Unauthorized)?;
        let nbf = claim("nbf").and_then(Value::as_i64).or_else(|| claim("iat").and_then(Value::as_i64)).unwrap_or(now);
        if !aud_ok || exp <= now - Limits::SKEW || nbf > now + Limits::SKEW || exp - nbf > Limits::ASSERTION_LIFETIME {
            return Err(EngineError::Unauthorized);
        }
        let client = Guid::parse(sub).ok_or(EngineError::Unauthorized)?;
        let runner = self.store.runner_by_client(&client).await?.filter(|r| !r.retired).ok_or(EngineError::Unauthorized)?;
        let key = RunnerPublicKey::from_xml(&runner.public_key).map_err(|_| EngineError::Unauthorized)?;
        if !key.verify(&alg, jws.signed.as_bytes(), &jws.signature) {
            return Err(EngineError::Unauthorized);
        }
        let ttl = self.config.runner_token_secs;
        let token = self.issue_credential("R", CredentialKind::RunnerAccess { runner_id: runner.id }, 0, now + ttl).await?;
        Ok(AccessToken { access_token: token, expires_in: ttl })
    }

    /// Opens a broker session, replacing the runner's earlier one.
    ///
    /// # Parameters:
    /// - `runner`: the authenticated runner.
    /// - `owner_name`: the session owner the runner reports (its host name).
    ///
    /// # Returns
    /// The session.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn create_session(&self, runner: &RunnerRecord, owner_name: &str) -> Result<SessionRecord, EngineError> {
        let s = SessionRecord {
            id: Guid::random()?,
            runner_id: runner.id,
            owner_name: owner_name.chars().take(256).collect(),
            created_at: self.now(),
        };
        self.store.put_session(s.clone()).await?;
        self.touch_runner(runner.id).await?;
        Ok(s)
    }

    /// Closes a broker session.
    ///
    /// # Parameters:
    /// - `runner`: the authenticated runner.
    /// - `session`: the session id.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn delete_session(&self, runner: &RunnerRecord, session: &str) -> Result<(), EngineError> {
        if let Some(id) = Guid::parse(session) {
            if self.store.session(&id).await?.is_some_and(|s| s.runner_id == runner.id) {
                self.store.delete_session(&id).await?;
            }
        }
        Ok(())
    }

    /// Checks that a session belongs to the runner.
    ///
    /// # Parameters:
    /// - `runner`: the authenticated runner.
    /// - `session`: the session id.
    ///
    /// # Errors
    /// [`EngineError::NotFound`] when it is not the runner's session.
    pub async fn check_session(&self, runner: &RunnerRecord, session: &str) -> Result<(), EngineError> {
        let id = Guid::parse(session).ok_or(EngineError::NotFound)?;
        match self.store.session(&id).await? {
            Some(s) if s.runner_id == runner.id => Ok(()),
            _ => Err(EngineError::NotFound),
        }
    }

    /// Records that a runner is alive.
    pub(crate) async fn touch_runner(&self, id: u64) -> Result<(), EngineError> {
        for _ in 0..4 {
            let Some(mut r) = self.store.runner(id).await? else { return Ok(()) };
            r.last_seen = Some(self.now());
            if self.store.save_runner(r).await? {
                return Ok(());
            }
        }
        Ok(())
    }

    /// The next message for a runner: a cancellation of the job it runs,
    /// or a job it may take.
    ///
    /// # Parameters:
    /// - `host`: the application.
    /// - `runner`: the authenticated runner.
    /// - `session`: its session id.
    ///
    /// # Returns
    /// A message, or `None` when there is nothing yet.
    ///
    /// # Errors
    /// [`EngineError::NotFound`] when the session is not the runner's.
    pub async fn poll_message<H: EngineHost>(&self, host: &H, runner: &RunnerRecord, session: &str) -> Result<Option<BrokerMessage>, EngineError> {
        self.check_session(runner, session).await?;
        self.touch_runner(runner.id).await?;
        let runner = self.store.runner(runner.id).await?.ok_or(EngineError::Unauthorized)?;
        if runner.retired {
            return Ok(None);
        }
        if let Some(job_id) = runner.busy_job {
            if let Some(job) = self.store.job(job_id).await? {
                if job.cancel_requested && !job.completed() {
                    let body = json!({ "jobId": job.external_id.as_str(), "timeout": "00:05:00" });
                    return Ok(Some(BrokerMessage { message_id: job.request_id, message_type: "JobCancel", body: body.to_string() }));
                }
                if !job.completed() {
                    return Ok(None);
                }
            }
        }
        let Some(job) = self.offer_job(host, &runner).await? else { return Ok(None) };
        let a = job.assignment.as_ref().ok_or_else(|| EngineError::Internal("offer without assignment".into()))?;
        let body = json!({
            "runner_request_id": a.request_id,
            "run_service_url": self.config.run_service_url(),
            "billing_owner_id": "",
            "should_acknowledge": false,
        });
        Ok(Some(BrokerMessage { message_id: job.request_id, message_type: "RunnerJobRequest", body: body.to_string() }))
    }

    /// Whether a runner may run a job of a repository: the runner belongs
    /// to the repository, or to its organization through a group visible
    /// to it.
    ///
    /// # Parameters:
    /// - `runner`: the runner.
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// `true` when allowed.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn runner_serves(&self, runner: &RunnerRecord, repo: &crate::ports::RepoFacts, settings: &crate::ports::ActionsSettings) -> Result<bool, EngineError> {
        match runner.owner {
            RunnerOwner::Repository(id) => Ok(id == repo.id && !settings.repo_runners_disabled),
            RunnerOwner::Organization(org) if repo.owner_is_org && org == repo.owner_id => {
                let groups = self.groups_of(runner.owner).await?;
                Ok(groups.iter().find(|g| g.id == runner.group_id).is_some_and(|g| g.visible_to_repo(repo.id, repo.public())))
            }
            _ => Ok(false),
        }
    }

    /// The API form of a runner.
    ///
    /// # Parameters:
    /// - `r`: the row.
    ///
    /// # Returns
    /// The runner as the REST API shows it.
    pub fn api_runner(&self, r: &RunnerRecord) -> Runner {
        let online = r.last_seen.is_some_and(|t| self.now() - t <= self.config.offline_after_secs) && !r.retired;
        Runner {
            id: r.id,
            name: r.name.clone(),
            os: r.os.clone(),
            arch: r.arch.clone(),
            raw_status: if online { RunnerStatus::Online } else { RunnerStatus::Offline },
            current_parallelism: u32::from(r.busy_job.is_some()),
            labels: r
                .labels
                .iter()
                .map(|l| Label { id: l.id, name: l.name.clone(), label_type: if l.system { LabelType::System } else { LabelType::Custom } })
                .collect(),
            runner_group_id: Some(r.group_id),
            inherited: false,
            version: Some(r.version.clone()),
            owner: r.owner,
        }
    }

    async fn edit_runner(&self, owner: RunnerOwner, id: u64, f: impl Fn(&mut RunnerRecord)) -> Result<Option<RunnerRecord>, EngineError> {
        for _ in 0..8 {
            let Some(mut r) = self.store.runner(id).await?.filter(|r| r.owner == owner) else { return Ok(None) };
            f(&mut r);
            if self.store.save_runner(r.clone()).await? {
                r.version_row += 1;
                return Ok(Some(r));
            }
        }
        Err(EngineError::conflict("The runner changed; try again"))
    }
}

impl<S: EngineStore, L: LogStore> RunnerService for Engine<S, L> {
    async fn list_runners(&self, owner: RunnerOwner) -> Result<Vec<Runner>, Upstream> {
        let rows = self.store.runners(owner).await.map_err(|e| EngineError::from(e).into_upstream())?;
        Ok(rows.iter().filter(|r| !r.retired).map(|r| self.api_runner(r)).collect())
    }

    async fn get_runner(&self, owner: RunnerOwner, id: u64) -> Result<Option<Runner>, Upstream> {
        let r = self.store.runner(id).await.map_err(|e| EngineError::from(e).into_upstream())?;
        Ok(r.filter(|r| r.owner == owner && !r.retired).map(|r| self.api_runner(&r)))
    }

    async fn update_labels(&self, owner: RunnerOwner, runner_id: u64, add: Vec<String>, remove_ids: Vec<u64>) -> Result<Runner, Upstream> {
        let mut ids = Vec::new();
        for _ in &add {
            ids.push(self.store.next_id(Sequence::Label).await.map_err(|e| EngineError::from(e).into_upstream())?);
        }
        let r = self
            .edit_runner(owner, runner_id, |r| {
                r.labels.retain(|l| l.system || !remove_ids.contains(&l.id));
                for (name, id) in add.iter().zip(&ids) {
                    if r.labels.len() < Limits::LABELS && !r.labels.iter().any(|l| l.name.eq_ignore_ascii_case(name)) {
                        r.labels.push(LabelRecord { id: *id, name: name.clone(), system: false });
                    }
                }
            })
            .await
            .map_err(EngineError::into_upstream)?
            .ok_or(Upstream { status: 404, message: Some("Not Found".into()) })?;
        self.wake_runners();
        Ok(self.api_runner(&r))
    }

    async fn delete_runner(&self, owner: RunnerOwner, id: u64) -> Result<(), Upstream> {
        match self.remove_runner(owner, id).await.map_err(EngineError::into_upstream)? {
            true => Ok(()),
            false => Err(Upstream { status: 404, message: Some("Not Found".into()) }),
        }
    }

    async fn list_groups(&self, owner: RunnerOwner) -> Result<Vec<RunnerGroup>, Upstream> {
        self.groups_of(owner).await.map_err(EngineError::into_upstream)
    }

    async fn get_group(&self, owner: RunnerOwner, id: u64) -> Result<Option<RunnerGroup>, Upstream> {
        Ok(self.groups_of(owner).await.map_err(EngineError::into_upstream)?.into_iter().find(|g| g.id == id))
    }

    async fn create_group(&self, owner: RunnerOwner, mut group: RunnerGroup) -> Result<RunnerGroup, Upstream> {
        let groups = self.groups_of(owner).await.map_err(EngineError::into_upstream)?;
        if groups.iter().any(|g| g.name.eq_ignore_ascii_case(&group.name)) {
            return Err(Upstream { status: 409, message: Some("Runner group name already exists".into()) });
        }
        group.id = self.store.next_id(Sequence::Group).await.map_err(|e| EngineError::from(e).into_upstream())?;
        group.owner = owner;
        self.store.save_group(group.clone()).await.map_err(|e| EngineError::from(e).into_upstream())?;
        Ok(group)
    }

    async fn update_group(&self, owner: RunnerOwner, group: RunnerGroup) -> Result<Option<RunnerGroup>, Upstream> {
        let groups = self.groups_of(owner).await.map_err(EngineError::into_upstream)?;
        if groups.iter().any(|g| g.id != group.id && g.name.eq_ignore_ascii_case(&group.name)) {
            return Err(Upstream { status: 409, message: Some("Runner group name already exists".into()) });
        }
        if !groups.iter().any(|g| g.id == group.id) {
            return Ok(None);
        }
        let group = RunnerGroup { owner, ..group };
        self.store.save_group(group.clone()).await.map_err(|e| EngineError::from(e).into_upstream())?;
        self.wake_runners();
        Ok(Some(group))
    }

    async fn delete_group(&self, owner: RunnerOwner, id: u64) -> Result<bool, Upstream> {
        if id == DEFAULT_GROUP_ID {
            return Ok(false);
        }
        let deleted = self.store.delete_group(owner, id).await.map_err(|e| EngineError::from(e).into_upstream())?;
        if deleted {
            // Runners of a deleted group fall back to the default group.
            for r in self.store.runners(owner).await.map_err(|e| EngineError::from(e).into_upstream())?.into_iter().filter(|r| r.group_id == id) {
                self.edit_runner(owner, r.id, |r| r.group_id = DEFAULT_GROUP_ID).await.map_err(EngineError::into_upstream)?;
            }
        }
        Ok(deleted)
    }

    async fn move_runner(&self, owner: RunnerOwner, runner_id: u64, group_id: u64) -> Result<bool, Upstream> {
        if !self.groups_of(owner).await.map_err(EngineError::into_upstream)?.iter().any(|g| g.id == group_id) {
            return Ok(false);
        }
        Ok(self.edit_runner(owner, runner_id, |r| r.group_id = group_id).await.map_err(EngineError::into_upstream)?.is_some())
    }
}
