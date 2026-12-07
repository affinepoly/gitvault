//! The job side of the runner protocol: offering queued jobs to runners,
//! acquiring (the job message with its tokens and secrets), lock renewal,
//! completion, step updates and log uploads (the results service).

use std::collections::BTreeMap;

use gitvault_actions::run::{Conclusion, Status};
use serde_json::{json, Value};

use crate::crypto::Guid;
use crate::engine::Engine;
use crate::error::EngineError;
use crate::message::{GithubContext, JobMessage, MessageParts};
use crate::model::{Assignment, JobRecord, LogKey, RunnerRecord, RunnerRef, StepRecord};
use crate::ports::{EngineHost, JobTokenRequest, LogStore};
use crate::store::EngineStore;

/// What `completejob` reports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Completion {
    /// The runner's plan id.
    pub plan_id: String,
    /// The runner's job id.
    pub job_id: String,
    /// The runner's result (`succeeded`, `failed`, `canceled`, ...).
    pub conclusion: String,
    /// Job outputs: name → value (secret outputs are dropped).
    pub outputs: BTreeMap<String, String>,
    /// Step results.
    pub steps: Vec<StepUpdate>,
}

/// A step as the runner reports it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepUpdate {
    /// The runner's step id.
    pub external_id: String,
    /// The step number (1-based).
    pub number: u32,
    /// The display name.
    pub name: String,
    /// `pending`, `in_progress` or `completed` (a `STATUS_` prefix is
    /// ignored).
    pub status: String,
    /// `success`, `failure`, `cancelled`, `skipped` (or the runner's
    /// `succeeded`, `failed`, `canceled`; a `CONCLUSION_` prefix is
    /// ignored), or empty.
    pub conclusion: String,
    /// Start time.
    pub started_at: Option<i64>,
    /// End time.
    pub completed_at: Option<i64>,
}

/// A signed upload or download URL for a log blob.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlobUrl {
    /// The URL.
    pub url: String,
}

/// The longest job output value kept, in bytes (GitHub keeps 1 MB per job).
const MAX_OUTPUTS_BYTES: usize = 1024 * 1024;

impl<S: EngineStore, L: LogStore> Engine<S, L> {
    /// Offers a queued job to a runner: the first job whose labels the
    /// runner has, from a repository the runner may serve.
    pub(crate) async fn offer_job<H: EngineHost>(&self, host: &H, runner: &RunnerRecord) -> Result<Option<JobRecord>, EngineError> {
        let now = self.now();
        let labels: Vec<String> = runner.labels.iter().map(|l| l.name.to_ascii_lowercase()).collect();
        for mut job in self.store.open_jobs().await? {
            if job.status != Status::Queued || job.cancel_requested {
                continue;
            }
            if job.assignment.as_ref().is_some_and(|a| a.reserved_until >= now) {
                continue;
            }
            if job.labels.is_empty() || !job.labels.iter().all(|l| labels.contains(&l.to_ascii_lowercase())) {
                continue;
            }
            let Some(repo) = host.repo_facts(job.repository_id).await else { continue };
            let settings = host.settings(&repo).await;
            if !settings.enabled || !self.runner_serves(runner, &repo, &settings).await? {
                continue;
            }
            job.assignment = Some(Assignment {
                runner_id: runner.id,
                request_id: Guid::random()?.as_str().to_owned(),
                reserved_until: now + self.config.reservation_secs,
            });
            if self.store.save_job(job.clone()).await? {
                job.version += 1;
                return Ok(Some(job));
            }
        }
        Ok(None)
    }

    /// Acquires an offered job and builds its message: issues the runtime
    /// token and the job token, and reads the secrets the run may receive.
    ///
    /// # Parameters:
    /// - `host`: the application.
    /// - `runner`: the authenticated runner.
    /// - `request_id`: the `runner_request_id` of the offer.
    ///
    /// # Returns
    /// The job message.
    ///
    /// # Errors
    /// [`EngineError::NotFound`] when the offer is unknown, lapsed or for
    /// another runner; [`EngineError::Conflict`] when it was acquired.
    pub async fn acquire_job<H: EngineHost>(&self, host: &H, runner: &RunnerRecord, request_id: &str) -> Result<Value, EngineError> {
        let now = self.now();
        let job = self
            .store
            .open_jobs()
            .await?
            .into_iter()
            .find(|j| j.assignment.as_ref().is_some_and(|a| a.request_id == request_id && a.runner_id == runner.id))
            .ok_or(EngineError::NotFound)?;
        if job.status != Status::Queued {
            return Err(EngineError::conflict("The job was already acquired"));
        }
        if job.assignment.as_ref().is_some_and(|a| a.reserved_until < now) || job.cancel_requested {
            return Err(EngineError::NotFound);
        }
        let run = self.store.run(job.run_id).await?.ok_or(EngineError::NotFound)?;
        let repo = host.repo_facts(run.repository_id).await.ok_or(EngineError::NotFound)?;
        let group = self.groups_of(runner.owner).await?.into_iter().find(|g| g.id == runner.group_id);

        // Claim the job and the runner first, so a second acquire loses.
        let deadline = self.job_deadline(&job, now);
        let mut claimed = job.clone();
        claimed.status = Status::InProgress;
        claimed.started_at = Some(now);
        claimed.locked_until = Some(now + self.config.lock_secs);
        claimed.runner = Some(RunnerRef {
            id: runner.id,
            name: runner.name.clone(),
            group_id: runner.group_id,
            group_name: group.map(|g| g.name).unwrap_or_default(),
        });
        if !self.store.save_job(claimed.clone()).await? {
            return Err(EngineError::conflict("The job was already acquired"));
        }
        claimed.version += 1;
        let mut r = self.store.runner(runner.id).await?.ok_or(EngineError::Unauthorized)?;
        r.busy_job = Some(job.id);
        r.last_seen = Some(now);
        self.store.save_runner(r).await?;

        match self.job_message(host, &run, &repo, claimed.clone(), deadline).await {
            Ok(msg) => {
                self.advance_run(host, run.id).await?;
                Ok(msg)
            }
            Err(e) => {
                let latest = self.store.job(claimed.id).await?.unwrap_or(claimed);
                self.finish_job(host, latest, Conclusion::Failure, Some("The job could not be prepared.".into())).await?;
                self.advance_run(host, run.id).await?;
                Err(e)
            }
        }
    }

    async fn job_message<H: EngineHost>(
        &self,
        host: &H,
        run: &crate::model::RunRecord,
        repo: &crate::ports::RepoFacts,
        mut job: JobRecord,
        deadline: i64,
    ) -> Result<Value, EngineError> {
        let env_id = match &job.plan.environment {
            Some(name) => Some(host.environment(repo.id, name.clone()).await?.id),
            None => None,
        };
        let secrets = if run.trust.secrets { host.job_secrets(repo, env_id).await? } else { BTreeMap::new() };
        // Configuration variables follow secrets: runs that may not read
        // secrets (fork pull requests) get none.
        let vars = if run.trust.secrets { host.job_variables(repo, env_id).await? } else { BTreeMap::new() };
        let mut permissions = job.plan.permissions.clone();
        if !run.trust.write_token {
            permissions.retain(|k, _| k != "id-token");
            for v in permissions.values_mut() {
                *v = "read".into();
            }
        }
        let issued = host
            .issue_job_token(JobTokenRequest {
                repository_id: repo.id,
                owner_id: repo.owner_id,
                owner_is_org: repo.owner_is_org,
                actor_id: run.triggering_actor_id,
                permissions: permissions.clone(),
                expires_at: deadline,
            })
            .await?;
        let orchestration_id = format!("{}.{}", run.plan_id.as_str(), job.key);
        let runtime = self.issue_runtime_credential(job.id, &orchestration_id, deadline).await?;
        job.job_token = Some(issued.handle);
        job.plan.permissions = permissions;
        let locked_until = job.locked_until.unwrap_or(self.now());
        if !self.store.save_job(job.clone()).await? {
            host.revoke_job_token(issued.handle).await;
            return Err(EngineError::conflict("The job changed"));
        }
        let actor = host.user_login(run.actor_id).unwrap_or_default();
        let triggering = host.user_login(run.triggering_actor_id).unwrap_or_else(|| actor.clone());
        let jobs = self.current_jobs(run).await?;
        let needs: Vec<&JobRecord> = jobs.iter().filter(|n| job.needs.contains(&n.key)).collect();
        let id_tokens = job.plan.permissions.get("id-token").is_some_and(|v| v == "write");
        Ok(JobMessage::build(MessageParts {
            config: &self.config,
            run,
            job: &job,
            github: GithubContext::build(&self.config, run, repo, &actor, &triggering, &job.key),
            needs: Self::needs_context(&needs),
            vars,
            secrets,
            job_token: issued.token,
            runtime_token: runtime,
            locked_until,
            id_tokens,
        }))
    }

    /// Finds the job a runner refers to by plan and job id.
    async fn runner_job(&self, runner: &RunnerRecord, plan_id: &str, job_id: &str) -> Result<JobRecord, EngineError> {
        let ext = Guid::parse(job_id).ok_or(EngineError::NotFound)?;
        let job = self.store.job_by_external(&ext).await?.ok_or(EngineError::NotFound)?;
        if job.runner.as_ref().map(|r| r.id) != Some(runner.id) {
            return Err(EngineError::NotFound);
        }
        // The job id is a random GUID only this runner was given; the plan
        // id adds nothing (earlier attempts had other plan ids).
        let _ = plan_id;
        Ok(job)
    }

    /// Renews a runner's lock on its job.
    ///
    /// # Parameters:
    /// - `runner`: the authenticated runner.
    /// - `plan_id`: the plan id.
    /// - `job_id`: the job id.
    ///
    /// # Returns
    /// The new lock end.
    ///
    /// # Errors
    /// [`EngineError::NotFound`] when the job is not the runner's or ended.
    pub async fn renew_job(&self, runner: &RunnerRecord, plan_id: &str, job_id: &str) -> Result<i64, EngineError> {
        for _ in 0..8 {
            let mut job = self.runner_job(runner, plan_id, job_id).await?;
            if job.completed() {
                return Err(EngineError::NotFound);
            }
            let until = self.now() + self.config.lock_secs;
            job.locked_until = Some(until);
            if self.store.save_job(job).await? {
                self.touch_runner(runner.id).await?;
                return Ok(until);
            }
        }
        Err(EngineError::conflict("The job changed; try again"))
    }

    /// Completes a job as the runner reports it, ends its tokens and moves
    /// the run along.
    ///
    /// # Parameters:
    /// - `host`: the application.
    /// - `runner`: the authenticated runner.
    /// - `c`: the report.
    ///
    /// # Errors
    /// [`EngineError::NotFound`] when the job is not the runner's.
    pub async fn complete_job<H: EngineHost>(&self, host: &H, runner: &RunnerRecord, c: Completion) -> Result<(), EngineError> {
        for _ in 0..8 {
            let mut job = self.runner_job(runner, &c.plan_id, &c.job_id).await?;
            if job.completed() {
                // Already ended by the server (cancelled, lost): only free the runner.
                self.end_job_credentials(host, job.id, None, Some(runner.id)).await?;
                return Ok(());
            }
            let conclusion = match c.conclusion.to_ascii_lowercase().as_str() {
                "succeeded" | "succeededwithissues" | "success" => Conclusion::Success,
                "canceled" | "cancelled" | "abandoned" => Conclusion::Cancelled,
                "skipped" => Conclusion::Skipped,
                _ => Conclusion::Failure,
            };
            let conclusion = if job.cancel_requested && conclusion != Conclusion::Success { Conclusion::Cancelled } else { conclusion };
            let mut size = 0;
            job.outputs = c
                .outputs
                .iter()
                .filter(|(k, v)| {
                    size += k.len() + v.len();
                    size <= MAX_OUTPUTS_BYTES
                })
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            Self::merge_steps(&mut job, &c.steps);
            let token = job.job_token.take();
            job.status = Status::Completed;
            job.conclusion = Some(conclusion);
            job.completed_at = Some(self.now());
            job.locked_until = None;
            job.assignment = None;
            let (id, run_id) = (job.id, job.run_id);
            if self.store.save_job(job).await? {
                self.end_job_credentials(host, id, token, Some(runner.id)).await?;
                return self.advance_run(host, run_id).await;
            }
        }
        Err(EngineError::conflict("The job changed; try again"))
    }

    fn merge_steps(job: &mut JobRecord, steps: &[StepUpdate]) {
        for s in steps.iter().take(1000) {
            let status_name = s.status.to_ascii_lowercase();
            let status = match status_name.trim_start_matches("status_") {
                "completed" => Status::Completed,
                "in_progress" | "inprogress" => Status::InProgress,
                _ => Status::Queued,
            };
            let conclusion_name = s.conclusion.to_ascii_lowercase();
            let conclusion = match conclusion_name.trim_start_matches("conclusion_") {
                "success" | "succeeded" | "succeededwithissues" => Some(Conclusion::Success),
                "failure" | "failed" => Some(Conclusion::Failure),
                "cancelled" | "canceled" | "abandoned" => Some(Conclusion::Cancelled),
                "skipped" => Some(Conclusion::Skipped),
                _ => None,
            };
            let row = StepRecord {
                number: s.number,
                name: s.name.chars().take(512).collect(),
                external_id: s.external_id.chars().take(64).collect(),
                status,
                conclusion,
                started_at: s.started_at,
                completed_at: s.completed_at,
            };
            match job.steps.iter_mut().find(|x| x.external_id == row.external_id) {
                Some(x) => *x = row,
                None => job.steps.push(row),
            }
        }
        job.steps.sort_by_key(|s| s.number);
    }

    /// Records step progress (the results service's step updates).
    ///
    /// # Parameters:
    /// - `job`: the job the runtime token belongs to.
    /// - `steps`: the steps.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn update_steps(&self, job: &JobRecord, steps: &[StepUpdate]) -> Result<(), EngineError> {
        for _ in 0..8 {
            let Some(mut j) = self.store.job(job.id).await? else { return Ok(()) };
            if j.completed() {
                return Ok(());
            }
            Self::merge_steps(&mut j, steps);
            if self.store.save_job(j).await? {
                return Ok(());
            }
        }
        Ok(())
    }

    /// A signed URL for a job to upload a log blob to.
    ///
    /// # Parameters:
    /// - `job`: the job the runtime token belongs to.
    /// - `step`: the step id, or `None` for the whole job log.
    ///
    /// # Returns
    /// The URL.
    pub fn log_upload_url(&self, job: &JobRecord, step: Option<&str>) -> BlobUrl {
        let key = match step {
            Some(s) => LogKey::Step { job_id: job.id, step: s.to_owned() },
            None => LogKey::Job { job_id: job.id },
        };
        let path = key.path();
        let expires = self.now() + 3_600;
        let sig = self.urls.sign(&format!("put:{path}:{expires}"));
        BlobUrl { url: format!("{}{path}?se={expires}&sig={sig}", self.config.blobs_url()) }
    }

    /// Writes an upload to a signed log URL.
    ///
    /// # Parameters:
    /// - `path`: the blob path of the URL.
    /// - `expires`: the URL's `se`.
    /// - `sig`: the URL's `sig`.
    /// - `data`: the bytes.
    /// - `append`: append (else replace).
    ///
    /// # Errors
    /// [`EngineError::Unauthorized`] for a bad or expired signature,
    /// [`EngineError::Invalid`] when the blob would exceed the size limit.
    pub async fn write_log(&self, path: &str, expires: i64, sig: &str, data: Vec<u8>, append: bool) -> Result<(), EngineError> {
        if expires < self.now() || !self.urls.verify(&format!("put:{path}:{expires}"), sig) {
            return Err(EngineError::Unauthorized);
        }
        let key = Self::parse_log_path(path).ok_or(EngineError::NotFound)?;
        let current = if append { self.logs.size(&key).await?.unwrap_or(0) } else { 0 };
        if current + data.len() as u64 > self.config.max_log_bytes {
            return Err(EngineError::invalid("The log is too large"));
        }
        self.logs.write(&key, data, append).await?;
        Ok(())
    }

    fn parse_log_path(path: &str) -> Option<LogKey> {
        let rest = path.strip_prefix("jobs/")?;
        let (id, tail) = rest.split_once('/')?;
        let job_id: u64 = id.parse().ok()?;
        let key = if tail == "job.log" {
            LogKey::Job { job_id }
        } else {
            let step = tail.strip_prefix("steps/")?.strip_suffix(".log")?;
            LogKey::Step { job_id, step: step.to_owned() }
        };
        (key.path() == path).then_some(key)
    }

    /// A job's log, as the API serves it: the whole job log when the
    /// runner uploaded one, else the step logs in order.
    ///
    /// # Parameters:
    /// - `job`: the job.
    ///
    /// # Returns
    /// The log text, or `None` when there is none.
    ///
    /// # Errors
    /// The log store's failure.
    pub async fn job_log(&self, job: &JobRecord) -> Result<Option<Vec<u8>>, EngineError> {
        let mut out = self.logs.read(&LogKey::Job { job_id: job.id }).await?.unwrap_or_default();
        if out.is_empty() || job.failure.is_some() {
            for s in &job.steps {
                if let Some(b) = self.logs.read(&LogKey::Step { job_id: job.id, step: s.external_id.clone() }).await? {
                    out.extend_from_slice(&b);
                }
            }
        }
        Ok((!out.is_empty() || job.completed()).then_some(out))
    }

    /// The log archive of a run's latest attempt: one file per job and one
    /// per step, as legacy's download.
    ///
    /// # Parameters:
    /// - `run`: the run.
    ///
    /// # Returns
    /// The ZIP bytes.
    ///
    /// # Errors
    /// The store's failure.
    pub async fn run_logs_zip(&self, run: &crate::model::RunRecord) -> Result<Vec<u8>, EngineError> {
        let mut zip = crate::logs::ZipArchive::default();
        for (i, job) in self.current_jobs(run).await?.iter().enumerate() {
            let safe = |s: &str| s.chars().map(|c| if c.is_alphanumeric() || " -_.()".contains(c) { c } else { '_' }).take(100).collect::<String>();
            if let Some(log) = self.job_log(job).await? {
                zip.add(&format!("{}_{}.txt", i, safe(&job.name)), &log);
            }
            for s in &job.steps {
                if let Some(b) = self.logs.read(&LogKey::Step { job_id: job.id, step: s.external_id.clone() }).await? {
                    zip.add(&format!("{}/{}_{}.txt", safe(&job.name), s.number, safe(&s.name)), &b);
                }
            }
        }
        Ok(zip.finish())
    }

    /// The JSON of a log URL answer of the results service.
    ///
    /// # Parameters:
    /// - `url`: the signed URL.
    /// - `field`: `logs_url`, `summary_url` or `diag_logs_url`.
    ///
    /// # Returns
    /// The answer.
    pub fn blob_answer(&self, url: &BlobUrl, field: &str) -> Value {
        json!({ field: url.url, "blob_storage_type": "BLOB_STORAGE_TYPE_AZURE", "soft_size_limit": self.config.max_log_bytes.to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logs::MemLogStore;
    use crate::store::MemEngineStore;

    #[test]
    fn log_paths_round_trip() {
        type E = Engine<MemEngineStore, MemLogStore>;
        assert_eq!(E::parse_log_path("jobs/4/job.log"), Some(LogKey::Job { job_id: 4 }));
        assert_eq!(E::parse_log_path("jobs/4/steps/ab-12.log"), Some(LogKey::Step { job_id: 4, step: "ab-12".into() }));
        assert_eq!(E::parse_log_path("jobs/4/steps/../x.log"), None);
        assert_eq!(E::parse_log_path("jobs/x/job.log"), None);
    }
}
