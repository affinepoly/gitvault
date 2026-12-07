//! OIDC ID tokens for jobs: ES256 JWTs with GitHub's claims, the subject
//! built from the repository's claim template, and the discovery and
//! JWKS documents relying parties verify them with.

use gitvault_actions::run::Status;
use serde_json::{json, Map, Value};

use crate::crypto::Random;
use crate::engine::Engine;
use crate::error::EngineError;
use crate::model::JobRecord;
use crate::ports::{EngineHost, LogStore};
use crate::store::EngineStore;

/// How long an ID token lives, in seconds.
const ID_TOKEN_SECS: i64 = 300;
/// The longest audience accepted.
const MAX_AUDIENCE: usize = 512;

impl<S: EngineStore, L: LogStore> Engine<S, L> {
    /// Issues an ID token for a running job.
    ///
    /// # Parameters:
    /// - `host`: the application.
    /// - `job`: the job the runtime token belongs to.
    /// - `audience`: the requested `aud`; the owner URL when `None`.
    ///
    /// # Returns
    /// The signed JWT.
    ///
    /// # Errors
    /// [`EngineError::Forbidden`] when the job lacks `id-token: write`,
    /// [`EngineError::Invalid`] for an oversized audience.
    pub async fn id_token<H: EngineHost>(&self, host: &H, job: &JobRecord, audience: Option<&str>) -> Result<String, EngineError> {
        if job.status != Status::InProgress || job.plan.permissions.get("id-token").map(String::as_str) != Some("write") {
            return Err(EngineError::forbidden("The job may not request ID tokens"));
        }
        let run = self.store.run(job.run_id).await?.ok_or(EngineError::NotFound)?;
        let repo = host.repo_facts(run.repository_id).await.ok_or(EngineError::NotFound)?;
        let settings = host.settings(&repo).await;
        let aud = match audience.map(str::trim).filter(|a| !a.is_empty()) {
            Some(a) if a.len() > MAX_AUDIENCE || a.chars().any(char::is_control) => return Err(EngineError::invalid("Invalid audience")),
            Some(a) => a.to_owned(),
            None => format!("{}/{}", self.config.service_url, repo.owner_login),
        };
        let now = self.now();
        let full = repo.full_name();
        let (ref_type, ref_name) = match run.git_ref.strip_prefix("refs/tags/") {
            Some(_) => ("tag", run.git_ref.clone()),
            None => ("branch", run.git_ref.clone()),
        };
        let actor = host.user_login(run.actor_id).unwrap_or_default();
        let workflow_ref = format!("{full}/{}@{}", run.workflow_path, run.git_ref);
        let mut claims = Map::new();
        let mut put = |k: &str, v: Value| {
            claims.insert(k.to_owned(), v);
        };
        put("jti", json!(Random::token("")?));
        put("aud", json!(aud));
        put("ref", json!(ref_name));
        put("sha", json!(run.head_sha));
        put("repository", json!(full));
        put("repository_owner", json!(repo.owner_login));
        put("repository_owner_id", json!(repo.owner_id.to_string()));
        put("repository_id", json!(repo.id.to_string()));
        put("repository_visibility", json!(repo.visibility));
        put("run_id", json!(run.id.to_string()));
        put("run_number", json!(run.run_number.to_string()));
        put("run_attempt", json!(run.attempt.to_string()));
        put("actor", json!(actor));
        put("actor_id", json!(run.actor_id.to_string()));
        put("workflow", json!(run.name));
        put("workflow_ref", json!(workflow_ref));
        put("workflow_sha", json!(run.workflow_sha));
        put("job_workflow_ref", json!(workflow_ref));
        put("job_workflow_sha", json!(run.workflow_sha));
        put("head_ref", json!(run.pull_request.as_ref().map(|p| p.head_ref.clone()).unwrap_or_default()));
        put("base_ref", json!(run.pull_request.as_ref().map(|p| p.base_ref.clone()).unwrap_or_default()));
        put("event_name", json!(run.event));
        put("ref_type", json!(ref_type));
        put("ref_protected", json!("false"));
        put("runner_environment", json!("self-hosted"));
        if let Some(env) = &job.plan.environment {
            put("environment", json!(env));
        }
        let context = match (&job.plan.environment, run.event.as_str()) {
            (Some(env), _) => format!("environment:{env}"),
            (None, "pull_request") => "pull_request".to_owned(),
            (None, _) => format!("ref:{}", run.git_ref),
        };
        let mut parts = Vec::new();
        for key in &settings.oidc_claim_keys {
            match key.as_str() {
                "repo" => parts.push(format!("repo:{full}")),
                "context" => parts.push(context.clone()),
                k => {
                    let v = claims.get(k).map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string())).unwrap_or_default();
                    parts.push(format!("{k}:{v}"));
                }
            }
        }
        if parts.is_empty() {
            parts = vec![format!("repo:{full}"), context];
        }
        claims.insert("sub".into(), json!(parts.join(":")));
        claims.insert("iss".into(), json!(self.config.oidc_issuer));
        claims.insert("nbf".into(), json!(now - 5));
        claims.insert("iat".into(), json!(now));
        claims.insert("exp".into(), json!(now + ID_TOKEN_SECS));
        self.oidc_key().await?.sign(&Value::Object(claims))
    }

    /// The OIDC discovery document.
    ///
    /// # Returns
    /// The `.well-known/openid-configuration` JSON.
    pub fn openid_configuration(&self) -> Value {
        let iss = &self.config.oidc_issuer;
        json!({
            "issuer": iss,
            "jwks_uri": format!("{iss}/.well-known/jwks"),
            "subject_types_supported": ["public", "pairwise"],
            "response_types_supported": ["id_token"],
            "claims_supported": ["sub", "aud", "exp", "iat", "iss", "jti", "nbf", "ref", "sha", "repository", "repository_id",
                "repository_owner", "repository_owner_id", "run_id", "run_number", "run_attempt", "actor", "actor_id", "workflow",
                "workflow_ref", "workflow_sha", "head_ref", "base_ref", "event_name", "ref_type", "environment", "job_workflow_ref",
                "job_workflow_sha", "repository_visibility", "runner_environment"],
            "id_token_signing_alg_values_supported": ["ES256"],
            "scopes_supported": ["openid"],
        })
    }

    /// The JWKS document.
    ///
    /// # Returns
    /// `{"keys": [..]}`.
    ///
    /// # Errors
    /// When the signing key cannot be loaded.
    pub async fn jwks(&self) -> Result<Value, EngineError> {
        Ok(json!({ "keys": [self.oidc_key().await?.jwk()] }))
    }
}
