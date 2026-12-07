//! [`Engine`]: the state and the services' URLs, credentials (runner
//! registration and removal tokens, runner OAuth tokens, job runtime
//! tokens) and the runner token signer the REST API uses.

use std::sync::Arc;

use gitvault_actions::ports::{TokenSigner, Upstream};
use gitvault_actions::runners::RunnerOwner;
use gitvault_actions::Timestamp;
use gitvault_secrets::{SecretCodec, SecretField};
use tokio::sync::{Notify, OnceCell};

use crate::crypto::{Es256Key, Random, TokenDigest, UrlSigner};
use crate::error::EngineError;
use crate::model::{CredentialKind, CredentialRecord, JobRecord, RunnerRecord};
use crate::ports::LogStore;
use crate::store::EngineStore;

/// Deployment settings of the engine.
#[derive(Clone, Debug)]
pub struct EngineConfig {
    /// The base URL runners reach the server at (`GITVAULT_ACTIONS_SERVICE_URL`,
    /// by default the web base), without a trailing slash. Every URL the
    /// engine hands to a runner is built from it, never from a request.
    pub service_url: String,
    /// The OIDC issuer (`iss`), by default `<service_url>/_services/token`.
    pub oidc_issuer: String,
    /// How long a runner may take to acquire an offered job, in seconds.
    pub reservation_secs: i64,
    /// How long a job lock lasts without a renewal, in seconds.
    pub lock_secs: i64,
    /// How long a runner OAuth token lives, in seconds.
    pub runner_token_secs: i64,
    /// The longest a job (and its tokens) may live, in seconds.
    pub max_job_secs: i64,
    /// The largest log blob, in bytes.
    pub max_log_bytes: u64,
    /// A runner that has not polled for this long is offline, in seconds.
    pub offline_after_secs: i64,
}

impl EngineConfig {
    /// Defaults for a service URL.
    ///
    /// # Parameters:
    /// - `service_url`: the base URL runners use.
    ///
    /// # Returns
    /// The configuration: 60 s reservations, 10 min locks, 1 h runner
    /// tokens, 24 h jobs (GitHub's limit for self-hosted runners), 64 MiB
    /// log blobs, offline after 90 s.
    pub fn new(service_url: &str) -> Self {
        let service_url = service_url.trim_end_matches('/').to_owned();
        Self {
            oidc_issuer: format!("{service_url}/_services/token"),
            service_url,
            reservation_secs: 60,
            lock_secs: 600,
            runner_token_secs: 3_600,
            max_job_secs: 24 * 3_600,
            max_log_bytes: 64 * 1024 * 1024,
            offline_after_secs: 90,
        }
    }

    /// The runner OAuth token endpoint (the `authorization_url`).
    ///
    /// # Returns
    /// The URL.
    pub fn authorization_url(&self) -> String {
        format!("{}/_services/actions/oauth2/token", self.service_url)
    }

    /// The broker base (`server_url`); ends with `/`.
    ///
    /// # Returns
    /// The URL.
    pub fn broker_url(&self) -> String {
        format!("{}/_services/actions/broker/", self.service_url)
    }

    /// The run service base; ends with `/`.
    ///
    /// # Returns
    /// The URL.
    pub fn run_service_url(&self) -> String {
        format!("{}/_services/actions/run/", self.service_url)
    }

    /// The results service base; ends with `/`.
    ///
    /// # Returns
    /// The URL.
    pub fn results_url(&self) -> String {
        format!("{}/_services/actions/results/", self.service_url)
    }

    /// The base of signed log blob URLs; ends with `/`.
    ///
    /// # Returns
    /// The URL.
    pub fn blobs_url(&self) -> String {
        format!("{}/_services/actions/blobs/", self.service_url)
    }

    /// The "tenant" URL of the registration answer (the pipelines service
    /// of legacy; unused by runners on the runner admin flow).
    ///
    /// # Returns
    /// The URL.
    pub fn tenant_url(&self) -> String {
        format!("{}/_services/actions/pipelines", self.service_url)
    }

    /// The OIDC token request URL of a job (`ACTIONS_ID_TOKEN_REQUEST_URL`).
    ///
    /// # Returns
    /// The URL, with a query string the toolkit appends `&audience=` to.
    pub fn id_token_url(&self) -> String {
        format!("{}/_services/actions/oidc/token?api-version=2.0", self.service_url)
    }
}

/// Decides a job's `if:` on the server (see the `gitvault-workflows`
/// crate docs for what is evaluated here and what on the runner).
pub trait ConditionEvaluator: Send + Sync {
    /// Evaluates a job condition.
    ///
    /// # Parameters:
    /// - `condition`: the job's `if:` as written; `None` is `success()`.
    /// - `contexts`: `github`, `needs`, `inputs`, `vars` (a JSON object).
    /// - `status`: the needs' outcome for the status functions.
    ///
    /// # Returns
    /// Whether the job runs.
    ///
    /// # Errors
    /// A message when the expression is invalid (the job fails).
    fn evaluate(&self, condition: Option<&str>, contexts: &serde_json::Value, status: NeedsStatus) -> Result<bool, String>;
}

/// What the status functions see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeedsStatus {
    /// Every needed job succeeded (or was skipped... no: skipped counts
    /// as not succeeded, as on GitHub).
    pub all_succeeded: bool,
    /// A needed job failed.
    pub any_failed: bool,
    /// The run was cancelled.
    pub cancelled: bool,
}

/// The status functions only: `success()`, `failure()`, `always()`,
/// `cancelled()` and no condition. Anything else fails the job; the
/// application installs the full evaluator.
pub struct StatusOnlyConditions;

impl ConditionEvaluator for StatusOnlyConditions {
    fn evaluate(&self, condition: Option<&str>, _contexts: &serde_json::Value, s: NeedsStatus) -> Result<bool, String> {
        let c = condition.map(|c| c.trim().trim_start_matches("${{").trim_end_matches("}}").trim().to_owned());
        match c.as_deref() {
            None | Some("") | Some("success()") => Ok(s.all_succeeded && !s.cancelled),
            Some("failure()") => Ok(s.any_failed),
            Some("always()") => Ok(true),
            Some("cancelled()") => Ok(s.cancelled),
            Some(_) => Err("This condition cannot be evaluated by the server".into()),
        }
    }
}

/// The Actions engine. Generic over its store and its log store; the
/// application's other services come in through [`crate::ports::EngineHost`]
/// on each call.
pub struct Engine<S, L> {
    pub(crate) store: S,
    pub(crate) logs: L,
    pub(crate) config: EngineConfig,
    pub(crate) urls: UrlSigner,
    pub(crate) conditions: Box<dyn ConditionEvaluator>,
    pub(crate) codec: Arc<dyn SecretCodec>,
    pub(crate) oidc_key: OnceCell<Es256Key>,
    /// Woken when a job may have become available.
    pub(crate) wake: Notify,
    pub(crate) clock: Box<dyn Fn() -> Timestamp + Send + Sync>,
}

impl<S: EngineStore, L: LogStore> Engine<S, L> {
    /// A new engine.
    ///
    /// # Parameters:
    /// - `store`: where rows live.
    /// - `logs`: where logs live.
    /// - `config`: the settings.
    /// - `codec`: seals the OIDC signing key (the secrets keyring).
    /// - `conditions`: the job condition evaluator.
    ///
    /// # Returns
    /// The engine.
    ///
    /// # Errors
    /// When the system has no randomness.
    pub fn new(
        store: S,
        logs: L,
        config: EngineConfig,
        codec: Arc<dyn SecretCodec>,
        conditions: Box<dyn ConditionEvaluator>,
    ) -> Result<Self, EngineError> {
        Ok(Self {
            store,
            logs,
            config,
            urls: UrlSigner::random()?,
            conditions,
            codec,
            oidc_key: OnceCell::new(),
            wake: Notify::new(),
            clock: Box::new(|| {
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
            }),
        })
    }

    /// Replaces the clock (tests).
    ///
    /// # Parameters:
    /// - `clock`: returns the current time in seconds.
    ///
    /// # Returns
    /// The engine.
    pub fn with_clock(mut self, clock: impl Fn() -> Timestamp + Send + Sync + 'static) -> Self {
        self.clock = Box::new(clock);
        self
    }

    /// The current time.
    ///
    /// # Returns
    /// Seconds since the epoch.
    pub fn now(&self) -> Timestamp {
        (self.clock)()
    }

    /// The settings.
    ///
    /// # Returns
    /// The configuration.
    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// The store.
    ///
    /// # Returns
    /// The store.
    pub fn store(&self) -> &S {
        &self.store
    }

    /// The log store.
    ///
    /// # Returns
    /// The log store.
    pub fn logs(&self) -> &L {
        &self.logs
    }

    /// Waits until a job may have become available (or the caller's
    /// timeout passes).
    pub async fn wait_for_work(&self) {
        self.wake.notified().await;
    }

    /// Wakes the runners' long polls.
    pub(crate) fn wake_runners(&self) {
        self.wake.notify_waiters();
    }

    /// The OIDC signing key, created and sealed on first use.
    ///
    /// # Returns
    /// The key.
    ///
    /// # Errors
    /// When the sealed key cannot be stored or opened.
    pub async fn oidc_key(&self) -> Result<&Es256Key, EngineError> {
        self.oidc_key
            .get_or_try_init(|| async {
                let field = SecretField::new("actions_engine_keys.oidc_signing_key", "1");
                let fresh = Es256Key::generate_pkcs8()?;
                let sealed = self
                    .codec
                    .encode(field, &base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &fresh))
                    .map_err(EngineError::Storage)?;
                let stored = self.store.sealed_key("oidc".into(), sealed).await?;
                let opened = self.codec.decode(field, &stored).map_err(EngineError::Storage)?;
                let pkcs8 = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, opened)
                    .map_err(|_| EngineError::Internal("sealed signing key is malformed".into()))?;
                Es256Key::from_pkcs8(&pkcs8)
            })
            .await
    }

    // ------------------------------------------------------------ credentials

    /// Issues a bearer credential.
    ///
    /// # Parameters:
    /// - `prefix`: the token prefix.
    /// - `kind`: what it grants.
    /// - `user_id`: who it was issued to (0 for machine tokens).
    /// - `expires_at`: its end.
    ///
    /// # Returns
    /// The raw token (shown once).
    ///
    /// # Errors
    /// The store's failure.
    pub(crate) async fn issue_credential(
        &self,
        prefix: &str,
        kind: CredentialKind,
        user_id: u64,
        expires_at: Timestamp,
    ) -> Result<String, EngineError> {
        let token = Random::token(prefix)?;
        self.store
            .insert_credential(CredentialRecord { digest: TokenDigest::of(&token), kind, user_id, expires_at, revoked: false })
            .await?;
        Ok(token)
    }

    /// Issues a job's runtime credential in the shape of a JWT: the runner
    /// reads its claims (the orchestration id) but never checks a
    /// signature, so the third part is the random secret and the whole
    /// string is stored as a digest like every other credential.
    ///
    /// # Parameters:
    /// - `job_id`: the job.
    /// - `orchestration_id`: the `orchid` claim (plan and job).
    /// - `expires_at`: when it stops working.
    ///
    /// # Returns
    /// The token.
    ///
    /// # Errors
    /// The store's failure, or no system randomness.
    pub(crate) async fn issue_runtime_credential(&self, job_id: u64, orchestration_id: &str, expires_at: Timestamp) -> Result<String, EngineError> {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine as _;
        let now = self.now();
        let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"HS256"}"#);
        let claims = serde_json::json!({ "orchid": orchestration_id, "iss": "gitvault", "nbf": now, "iat": now, "exp": expires_at });
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        let mut secret = [0u8; 32];
        Random::fill(&mut secret)?;
        let token = format!("{header}.{payload}.{}", URL_SAFE_NO_PAD.encode(secret));
        let kind = CredentialKind::JobRuntime { job_id };
        self.store.insert_credential(CredentialRecord { digest: TokenDigest::of(&token), kind, user_id: 0, expires_at, revoked: false }).await?;
        Ok(token)
    }

    /// Looks a usable credential up.
    ///
    /// # Parameters:
    /// - `token`: the presented token.
    /// - `now`: the current time.
    ///
    /// # Returns
    /// The credential.
    ///
    /// # Errors
    /// [`EngineError::Unauthorized`] when unknown, revoked or expired.
    pub(crate) async fn credential(&self, token: &str, now: Timestamp) -> Result<CredentialRecord, EngineError> {
        if token.is_empty() || token.len() > 1024 {
            return Err(EngineError::Unauthorized);
        }
        match self.store.credential(&TokenDigest::of(token)).await? {
            Some(c) if c.usable(now) => Ok(c),
            _ => Err(EngineError::Unauthorized),
        }
    }

    /// Checks a runner registration or removal token (`RemoteAuth`).
    ///
    /// # Parameters:
    /// - `token`: the presented token.
    /// - `removal`: a removal token is expected (else a registration one).
    /// - `now`: the current time.
    ///
    /// # Returns
    /// The owner the token is for and the user who created it.
    ///
    /// # Errors
    /// [`EngineError::Unauthorized`] for anything but a usable token of
    /// the expected kind.
    pub async fn verify_runner_token(&self, token: &str, removal: bool, now: Timestamp) -> Result<(RunnerOwner, u64), EngineError> {
        let c = self.credential(token, now).await?;
        match (c.kind, removal) {
            (CredentialKind::Registration { owner }, false) | (CredentialKind::Removal { owner }, true) => Ok((owner, c.user_id)),
            _ => Err(EngineError::Unauthorized),
        }
    }

    /// Authenticates a runner by its OAuth access token.
    ///
    /// # Parameters:
    /// - `token`: the bearer token.
    /// - `now`: the current time.
    ///
    /// # Returns
    /// The runner.
    ///
    /// # Errors
    /// [`EngineError::Unauthorized`] for any other credential, or when the
    /// runner is gone.
    pub async fn authenticate_runner(&self, token: &str, now: Timestamp) -> Result<RunnerRecord, EngineError> {
        match self.credential(token, now).await?.kind {
            CredentialKind::RunnerAccess { runner_id } => {
                self.store.runner(runner_id).await?.filter(|r| !r.retired).ok_or(EngineError::Unauthorized)
            }
            _ => Err(EngineError::Unauthorized),
        }
    }

    /// Authenticates a job by its runtime token.
    ///
    /// # Parameters:
    /// - `token`: the bearer token.
    /// - `now`: the current time.
    ///
    /// # Returns
    /// The job, while it runs.
    ///
    /// # Errors
    /// [`EngineError::Unauthorized`] for any other credential or a job
    /// that finished.
    pub async fn authenticate_job(&self, token: &str, now: Timestamp) -> Result<JobRecord, EngineError> {
        match self.credential(token, now).await?.kind {
            CredentialKind::JobRuntime { job_id } => {
                self.store.job(job_id).await?.filter(|j| !j.completed()).ok_or(EngineError::Unauthorized)
            }
            _ => Err(EngineError::Unauthorized),
        }
    }

    /// Issues a registration or removal token for an owner (the REST
    /// `registration-token` / `remove-token` endpoints go through
    /// [`TokenSigner`]).
    ///
    /// # Parameters:
    /// - `owner`: the runner owner.
    /// - `removal`: a removal token (else a registration token).
    /// - `user_id`: who asks.
    /// - `expires_at`: its end.
    ///
    /// # Returns
    /// The raw token.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn issue_runner_token(&self, owner: RunnerOwner, removal: bool, user_id: u64, expires_at: Timestamp) -> Result<String, EngineError> {
        let kind = if removal { CredentialKind::Removal { owner } } else { CredentialKind::Registration { owner } };
        // Registration tokens look like legacy's: upper-case letters and digits.
        self.issue_credential("A", kind, user_id, expires_at).await
    }

    /// Reads the scope string `gitvault_actions::runners::registration_token_scope`
    /// builds, with the `:remove` suffix removal tokens carry.
    ///
    /// # Parameters:
    /// - `scope`: the scope.
    ///
    /// # Returns
    /// The owner and whether it is a removal token, or `None`.
    pub fn parse_runner_scope(scope: &str) -> Option<(RunnerOwner, bool)> {
        let (scope, removal) = match scope.strip_suffix(":remove") {
            Some(s) => (s, true),
            None => (scope, false),
        };
        let (kind, id) = scope.split_once(':')?;
        let id: u64 = id.parse().ok()?;
        let owner = match kind {
            "RegisterActionsRunner" => RunnerOwner::Repository(id),
            "CreateOrgActionsRunner" => RunnerOwner::Organization(id),
            "CreateBusinessActionsRunner" => RunnerOwner::Enterprise(id),
            _ => return None,
        };
        Some((owner, removal))
    }
}

/// The REST API's runner token signer (`registration-token` and
/// `remove-token`): an engine credential per token, of the kind the scope
/// names.
impl<S: EngineStore, L: LogStore> TokenSigner for Engine<S, L> {
    fn sign(&self, user_id: u64, scope: &str, expires_at: Timestamp) -> impl std::future::Future<Output = Result<String, Upstream>> + Send + '_ {
        // The scope is read before the future so it need not outlive the call.
        let parsed = Self::parse_runner_scope(scope);
        async move {
            let (owner, removal) = parsed.ok_or(Upstream { status: 422, message: Some("Unknown token scope".into()) })?;
            self.issue_runner_token(owner, removal, user_id, expires_at).await.map_err(|_| Upstream { status: 503, message: None })
        }
    }
}
