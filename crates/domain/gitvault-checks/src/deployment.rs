//! Deployments, deployment statuses, and environments.
//!
//! Legacy: `packages/checks/app/models/deployment.rb`, `deployment_status.rb`,
//! `packages/actions/app/models/environment.rb`, `app/api/deployments.rb`,
//! `app/api/deployment_statuses.rb`, and
//! `app/jobs/create_auto_inactive_deployment_statuses.rb`.

use gitvault_core::{Oid, RepoId};

use crate::error::{ChecksError, Invalid};
use crate::state::State;
use crate::text::unicode3;

/// `Deployment::ABANDONMENT_THRESHOLD` (deployment.rb:16), in seconds.
pub const ABANDONMENT_THRESHOLD_SECS: u64 = 30 * 60;
/// `DeploymentStatus.max_per_deployment` (deployment_status.rb).
pub const MAX_STATUSES_PER_DEPLOYMENT: u64 = 100;
/// `DeploymentStatus::RETENTION_PERIOD` (deployment_status.rb), in seconds.
pub const STATUS_RETENTION_SECS: u64 = 90 * 24 * 60 * 60;
/// Auto-inactive touches at most this many deployments per run (deployment.rb:362).
pub const AUTO_INACTIVE_BATCH: usize = 1000;
/// `CreateAutoInactiveDeploymentStatuses::ENQUEUE_INTERVAL` (create_auto_inactive_deployment_statuses.rb:8).
pub const AUTO_INACTIVE_ENQUEUE_INTERVAL_SECS: u64 = 10 * 60;
/// Database default for an environment name (environment.rb:360).
pub const DEFAULT_ENVIRONMENT: &str = "production";
pub const STATUS_LIMIT_MESSAGE: &str = "This deployment has reached the maximum number of statuses.";
const MYSQL_TEXT_FIELD_LIMIT: usize = 65_535;

/// `DeploymentStatus::STATES` (deployment_status.rb).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeploymentState {
    InProgress,
    Queued,
    Pending,
    Success,
    Failure,
    Inactive,
    Error,
    Waiting,
}

impl DeploymentState {
    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw {
            "in_progress" => Self::InProgress,
            "queued" => Self::Queued,
            "pending" => Self::Pending,
            "success" => Self::Success,
            "failure" => Self::Failure,
            "inactive" => Self::Inactive,
            "error" => Self::Error,
            "waiting" => Self::Waiting,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::InProgress => "in_progress",
            Self::Queued => "queued",
            Self::Pending => "pending",
            Self::Success => "success",
            Self::Failure => "failure",
            Self::Inactive => "inactive",
            Self::Error => "error",
            Self::Waiting => "waiting",
        }
    }

    /// `terminal_status` scope (deployment.rb): success, failure, error.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Success | Self::Failure | Self::Error)
    }
}

/// `Deployment#state` (deployment.rb:133-144): what the API shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeploymentDisplayState {
    /// No statuses and older than 30 minutes.
    Abandoned,
    /// No statuses yet.
    Pending,
    /// Latest status is `success`.
    Active,
    /// Transient environment whose latest status is `inactive`.
    Destroyed,
    /// Any other latest status state.
    Status(DeploymentState),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deployment {
    pub id: u64,
    pub repo: RepoId,
    pub sha: Oid,
    pub git_ref: Option<String>,
    pub task: String,
    /// The environment at creation.
    pub environment: Option<String>,
    /// Follows the latest status's environment (deployment_status.rb `update_deployments_latest_status_and_environment`).
    pub latest_environment: Option<String>,
    pub transient_environment: bool,
    pub production_environment: bool,
    pub description: Option<String>,
    pub payload: Option<String>,
    pub creator_id: u64,
    pub integration_id: Option<u64>,
    pub created_at: u64,
    pub latest_status_state: Option<DeploymentState>,
    pub latest_deployment_status_id: Option<u64>,
}

impl Deployment {
    pub fn display_state(&self, now: u64) -> DeploymentDisplayState {
        match self.latest_status_state {
            None if self.created_at + ABANDONMENT_THRESHOLD_SECS < now => DeploymentDisplayState::Abandoned,
            None => DeploymentDisplayState::Pending,
            Some(DeploymentState::Success) => DeploymentDisplayState::Active,
            Some(DeploymentState::Inactive) if self.transient_environment => DeploymentDisplayState::Destroyed,
            Some(s) => DeploymentDisplayState::Status(s),
        }
    }
}

/// A create request (`POST /repositories/:id/deployments`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewDeployment {
    pub repo: RepoId,
    pub sha: String,
    pub git_ref: Option<String>,
    pub task: String,
    pub environment: Option<String>,
    pub transient_environment: Option<bool>,
    pub production_environment: Option<bool>,
    pub description: Option<String>,
    pub payload: Option<String>,
    pub creator_id: u64,
    pub integration_id: Option<u64>,
    /// `None` means "every context reported on the sha" (deployment.rb `required_contexts=`).
    pub required_contexts: Option<Vec<String>>,
}

/// `production_environment` defaults to true for an environment literally
/// named `production` (app/api/deployments.rb:59-61).
pub fn default_production(environment: Option<&str>, production: Option<bool>) -> bool {
    production.unwrap_or(environment == Some("production"))
}

/// The required contexts gate (deployment.rb `valid_commit_statuses?` and
/// `failed_commit_statuses?`). `reported` is every (context, state) of the
/// sha's combined status, statuses then check runs. When `required` is `None`,
/// every reported context is required, so any non-success context fails.
/// On failure, legacy answers 409 with
/// `"Conflict: Commit status checks failed for <ref>."`.
pub fn commit_statuses_failed(required: Option<&[String]>, reported: &[(String, State)]) -> bool {
    let mut defaults = Vec::new();
    let required = match required {
        Some(r) => r,
        None => {
            for (c, _) in reported {
                if !defaults.contains(c) {
                    defaults.push(c.clone());
                }
            }
            &defaults
        }
    };
    if required.is_empty() {
        return false;
    }
    // Only the literal `success` state counts (`DeploymentStatus::SUCCESS`).
    let ok: Vec<&str> = reported.iter().filter(|(_, s)| *s == State::Success).map(|(c, _)| c.as_str()).collect();
    ok.is_empty() || !required.iter().all(|c| ok.contains(&c.as_str()))
}

/// `Deployment` validations (deployment.rb:28-34, validate_sha,
/// validate_environment_encoding). Returns the deployment fields to insert.
pub fn validate_deployment(new: &NewDeployment) -> Result<(Oid, bool, bool), Vec<Invalid>> {
    let mut errs = Vec::new();
    let sha = Oid::new(&new.sha.to_ascii_lowercase());
    if new.sha.is_empty() {
        errs.push(Invalid::new("sha", "can't be blank"));
    }
    if sha.is_none() {
        errs.push(Invalid::new("sha", "must be a valid hex object ID"));
    }
    if let Some(env) = &new.environment {
        if !unicode3(env) {
            errs.push(Invalid::new("environment", "contains unicode characters above 0xffff"));
        }
        if env.chars().count() > 255 {
            errs.push(Invalid::new("environment", "is too long (maximum is 255 characters)"));
        }
    }
    let task_len = new.task.chars().count();
    if task_len < 1 {
        errs.push(Invalid::new("task", "is too short (minimum is 1 character)"));
    } else if task_len > 128 {
        errs.push(Invalid::new("task", "is too long (maximum is 128 characters)"));
    }
    for (field, v) in [("description", &new.description), ("payload", &new.payload)] {
        if v.as_ref().is_some_and(|v| v.len() > MYSQL_TEXT_FIELD_LIMIT) {
            errs.push(Invalid::new(field, format!("is too long (maximum is {} characters)", MYSQL_TEXT_FIELD_LIMIT / 4)));
        }
    }
    match sha {
        Some(sha) if errs.is_empty() => Ok((
            sha,
            new.transient_environment.unwrap_or(false),
            default_production(new.environment.as_deref(), new.production_environment),
        )),
        _ => Err(errs),
    }
}

/// `Environment.create_for_repository` name handling (environment.rb:359-361):
/// missing means `production`; surrounding whitespace is stripped.
pub fn environment_name(raw: Option<&str>) -> String {
    raw.unwrap_or(DEFAULT_ENVIRONMENT).trim().to_owned()
}

/// `Environment` name validations on create (environment.rb:17-23). Uniqueness
/// per repository is case-insensitive; `existing` holds the repo's names.
pub fn validate_environment_name(name: &str, existing: &[String]) -> Result<(), Vec<Invalid>> {
    let mut errs = Vec::new();
    if name.trim().is_empty() {
        errs.push(Invalid::new("name", "can't be blank"));
    }
    if matches!(name, "." | ".." | "~") {
        errs.push(Invalid::new("name", "must be other than \".\", \"..\", or \"~\""));
    }
    if name.chars().count() > 255 {
        errs.push(Invalid::new("name", "is too long (maximum is 255 characters)"));
    }
    if errs.is_empty() && existing.iter().any(|e| e.to_lowercase() == name.to_lowercase()) {
        errs.push(Invalid::new("name", "has already been taken"));
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeploymentStatus {
    pub id: u64,
    pub deployment_id: u64,
    pub repo: RepoId,
    pub state: DeploymentState,
    pub description: Option<String>,
    pub environment: Option<String>,
    pub environment_url: Option<String>,
    pub log_url: Option<String>,
    pub creator_id: u64,
    pub integration_id: Option<u64>,
    pub created_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewDeploymentStatus {
    pub state: String,
    pub description: Option<String>,
    pub environment: Option<String>,
    pub environment_url: Option<String>,
    /// `log_url`, falling back to `target_url` (app/api/deployment_statuses.rb:33-36).
    pub log_url: Option<String>,
    pub creator_id: u64,
    pub integration_id: Option<u64>,
    /// Defaults to true (app/api/deployment_statuses.rb:39-41).
    pub auto_inactive: Option<bool>,
}

/// A validated status, its environment resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidDeploymentStatus {
    pub state: DeploymentState,
    pub description: Option<String>,
    pub environment: Option<String>,
    pub environment_url: Option<String>,
    pub log_url: Option<String>,
    pub creator_id: u64,
    pub integration_id: Option<u64>,
    pub auto_inactive: bool,
    /// `should_create_environment?` (deployment_status.rb): not for `inactive`.
    pub creates_environment: bool,
}

/// `DeploymentStatus` validations and callbacks: `strip_url_whitespace`,
/// validations, `limit_per_deployment`, then `set_environment` (previous
/// status's environment, else the deployment's).
pub fn validate_deployment_status(
    new: NewDeploymentStatus,
    deployment: &Deployment,
    previous: Option<&DeploymentStatus>,
    existing_count: u64,
) -> Result<ValidDeploymentStatus, Vec<Invalid>> {
    let mut errs = Vec::new();
    let environment_url = new.environment_url.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    if new.environment.as_deref().is_some_and(|e| !unicode3(e)) {
        errs.push(Invalid::new("environment", "contains unicode characters above 0xffff"));
    }
    let state = DeploymentState::parse(&new.state);
    if state.is_none() {
        errs.push(Invalid::new("state", "is not included in the list"));
    }
    if let Some(d) = &new.description {
        if d.chars().count() > 140 {
            errs.push(Invalid::new("description", "is too long (maximum is 140 characters)"));
        }
        if !unicode3(d) {
            errs.push(Invalid::new("description", "doesn't accept 4-byte Unicode"));
        }
    }
    if new.environment.as_ref().is_some_and(|e| e.chars().count() > 255) {
        errs.push(Invalid::new("environment", "is too long (maximum is 255 characters)"));
    }
    for (field, v) in [("environment_url", &environment_url), ("log_url", &new.log_url)] {
        if v.as_ref().is_some_and(|u| !u.is_empty() && !u.starts_with("http")) {
            errs.push(Invalid::new(field, "must use http(s) scheme"));
        }
    }
    if existing_count >= MAX_STATUSES_PER_DEPLOYMENT {
        errs.push(Invalid::new("base", STATUS_LIMIT_MESSAGE));
    }
    let Some(state) = state.filter(|_| errs.is_empty()) else { return Err(errs) };
    let environment = new
        .environment
        .or_else(|| previous.and_then(|p| p.environment.clone()))
        .or_else(|| deployment.environment.clone());
    Ok(ValidDeploymentStatus {
        state,
        description: new.description,
        environment,
        environment_url,
        log_url: new.log_url,
        creator_id: new.creator_id,
        integration_id: new.integration_id,
        auto_inactive: new.auto_inactive.unwrap_or(true),
        creates_environment: state != DeploymentState::Inactive,
    })
}

/// `update_deployments_latest_status_and_environment` (deployment_status.rb).
pub fn apply_status(deployment: &mut Deployment, status: &DeploymentStatus) {
    deployment.latest_deployment_status_id = Some(status.id);
    deployment.latest_status_state = Some(status.state);
    deployment.latest_environment = status.environment.clone();
}

/// The `inactive` status auto-inactive writes for one older deployment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InactiveStatus {
    pub deployment_id: u64,
    pub creator_id: u64,
    pub environment: Option<String>,
    pub log_url: Option<String>,
}

/// `set_previous_environment_deployments_inactive!` (deployment.rb:340-420).
///
/// Only when `trigger`'s latest status is `success`. Candidates are the other
/// deployments in the repo with the same `latest_environment`, latest state
/// `success`, not transient, and either not production or production when
/// `include_production` (the API always passes true,
/// app/api/deployment_statuses.rb:58-60). At most 1000 are taken, in the
/// order given (legacy: `created_at DESC`). Their latest statuses are kept
/// when `environment_url` is null, or equal to the given one if any. Each gets
/// an `inactive` status with its creator and log URL and the trigger's
/// environment.
pub fn auto_inactive<'a>(
    trigger: &Deployment,
    trigger_latest: Option<&DeploymentStatus>,
    candidates: impl IntoIterator<Item = (&'a Deployment, &'a DeploymentStatus)>,
    include_production: bool,
    environment_url: Option<&str>,
) -> Vec<InactiveStatus> {
    if trigger_latest.is_none_or(|s| s.state != DeploymentState::Success) {
        return Vec::new();
    }
    candidates
        .into_iter()
        .filter(|(d, _)| {
            d.repo == trigger.repo
                && d.id != trigger.id
                && d.latest_environment == trigger.latest_environment
                && d.latest_status_state == Some(DeploymentState::Success)
                && !d.transient_environment
                && (!d.production_environment || include_production)
        })
        .take(AUTO_INACTIVE_BATCH)
        .filter(|(d, s)| Some(s.id) == d.latest_deployment_status_id)
        .filter(|(_, s)| match (&s.environment_url, environment_url) {
            (None, _) | (_, None) => true,
            (Some(have), Some(want)) => have == want,
        })
        .map(|(_, s)| InactiveStatus {
            deployment_id: s.deployment_id,
            creator_id: s.creator_id,
            environment: trigger.latest_environment.clone(),
            log_url: s.log_url.clone(),
        })
        .collect()
}

/// `DELETE /deployments/:id` (app/api/deployments.rb:127-133): an active
/// deployment can be deleted only if it is the only one in its environment.
pub fn check_deletable(deployment: &Deployment, deployments_in_environment: u64, now: u64) -> Result<(), ChecksError> {
    if deployment.display_state(now) == DeploymentDisplayState::Active && deployments_in_environment > 1 {
        Err(ChecksError::ActiveDeploymentNotDeletable)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dep(id: u64, env: &str, state: Option<DeploymentState>) -> Deployment {
        Deployment {
            id,
            repo: RepoId::new(1).unwrap(),
            sha: Oid::new(&"b".repeat(40)).unwrap(),
            git_ref: Some("main".into()),
            task: "deploy".into(),
            environment: Some(env.into()),
            latest_environment: Some(env.into()),
            transient_environment: false,
            production_environment: false,
            description: None,
            payload: None,
            creator_id: 1,
            integration_id: None,
            created_at: 0,
            latest_status_state: state,
            latest_deployment_status_id: Some(id * 10),
        }
    }

    fn st(id: u64, dep: u64, state: DeploymentState, url: Option<&str>) -> DeploymentStatus {
        DeploymentStatus {
            id,
            deployment_id: dep,
            repo: RepoId::new(1).unwrap(),
            state,
            description: None,
            environment: Some("staging".into()),
            environment_url: url.map(Into::into),
            log_url: Some("https://log".into()),
            creator_id: 5,
            integration_id: None,
            created_at: 0,
        }
    }

    #[test]
    fn display_state() {
        let mut d = dep(1, "staging", None);
        assert_eq!(d.display_state(60), DeploymentDisplayState::Pending);
        assert_eq!(d.display_state(1801), DeploymentDisplayState::Abandoned);
        d.latest_status_state = Some(DeploymentState::Success);
        assert_eq!(d.display_state(0), DeploymentDisplayState::Active);
        d.latest_status_state = Some(DeploymentState::Inactive);
        assert_eq!(d.display_state(0), DeploymentDisplayState::Status(DeploymentState::Inactive));
        d.transient_environment = true;
        assert_eq!(d.display_state(0), DeploymentDisplayState::Destroyed);
        assert!(check_deletable(&dep(2, "s", Some(DeploymentState::Success)), 2, 0).is_err());
        assert!(check_deletable(&dep(2, "s", Some(DeploymentState::Success)), 1, 0).is_ok());
    }

    #[test]
    fn production_default_and_environment_name() {
        assert!(default_production(Some("production"), None));
        assert!(!default_production(Some("production"), Some(false)));
        assert!(!default_production(Some("Production"), None));
        assert_eq!(environment_name(None), "production");
        assert_eq!(environment_name(Some(" qa ")), "qa");
        assert!(validate_environment_name("..", &[]).is_err());
        assert_eq!(
            validate_environment_name("QA", &["qa".into()]).unwrap_err(),
            vec![Invalid::new("name", "has already been taken")]
        );
    }

    #[test]
    fn auto_inactive_selection() {
        let trigger = dep(1, "staging", Some(DeploymentState::Success));
        let ts = st(10, 1, DeploymentState::Success, None);
        let a = dep(2, "staging", Some(DeploymentState::Success));
        let a_s = st(20, 2, DeploymentState::Success, Some("https://a"));
        let mut prod = dep(3, "staging", Some(DeploymentState::Success));
        prod.production_environment = true;
        let p_s = st(30, 3, DeploymentState::Success, None);
        let mut transient = dep(4, "staging", Some(DeploymentState::Success));
        transient.transient_environment = true;
        let t_s = st(40, 4, DeploymentState::Success, None);
        let other_env = dep(5, "qa", Some(DeploymentState::Success));
        let o_s = st(50, 5, DeploymentState::Success, None);
        let cands = [(&a, &a_s), (&prod, &p_s), (&transient, &t_s), (&other_env, &o_s)];
        let ids = |v: Vec<InactiveStatus>| v.into_iter().map(|s| s.deployment_id).collect::<Vec<_>>();
        assert_eq!(ids(auto_inactive(&trigger, Some(&ts), cands, true, None)), [2, 3]);
        assert_eq!(ids(auto_inactive(&trigger, Some(&ts), cands, false, None)), [2]);
        assert_eq!(ids(auto_inactive(&trigger, Some(&ts), cands, true, Some("https://b"))), [3]);
        let failed = st(11, 1, DeploymentState::Failure, None);
        assert!(auto_inactive(&trigger, Some(&failed), cands, true, None).is_empty());
    }

    #[test]
    fn status_validation_and_environment_inheritance() {
        let d = dep(1, "staging", None);
        let new = NewDeploymentStatus {
            state: "inactive".into(),
            description: None,
            environment: None,
            environment_url: Some("  ".into()),
            log_url: None,
            creator_id: 1,
            integration_id: None,
            auto_inactive: None,
        };
        let mut prev = st(9, 1, DeploymentState::Success, None);
        prev.environment = Some("qa".into());
        let v = validate_deployment_status(new.clone(), &d, Some(&prev), 3).unwrap();
        assert_eq!((v.environment.as_deref(), v.environment_url, v.auto_inactive, v.creates_environment), (Some("qa"), None, true, false));
        let e = validate_deployment_status(new, &d, None, 100).unwrap_err();
        assert_eq!(e, vec![Invalid::new("base", STATUS_LIMIT_MESSAGE)]);
    }

    #[test]
    fn required_contexts_gate() {
        let rep = vec![("ci".to_string(), State::Success), ("lint".to_string(), State::Pending)];
        assert!(commit_statuses_failed(None, &rep));
        assert!(!commit_statuses_failed(Some(&["ci".into()]), &rep));
        assert!(!commit_statuses_failed(Some(&[]), &rep));
        assert!(!commit_statuses_failed(None, &[]));
        assert!(commit_statuses_failed(Some(&["ci".into()]), &[("ci".into(), State::Neutral)]));
    }
}
