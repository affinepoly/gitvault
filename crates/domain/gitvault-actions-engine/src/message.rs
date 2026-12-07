//! The job message a runner acquires: plan and timeline references, the
//! system connection (run service URL and runtime token), expression
//! contexts, steps, and variables (job token and secrets, marked secret
//! so the runner masks them).

use std::collections::BTreeMap;

use gitvault_actions::Timestamp;
use serde_json::{json, Map, Value};

use crate::engine::EngineConfig;
use crate::model::{JobRecord, RunRecord};
use crate::ports::RepoFacts;

/// Converts JSON to the runner's `PipelineContextData` encoding: strings,
/// booleans and numbers as themselves, arrays as `{"t":1,"a":[..]}`,
/// objects as `{"t":2,"d":[{"k":..,"v":..}]}`.
pub struct ContextData;

impl ContextData {
    /// Encodes a value.
    ///
    /// # Parameters:
    /// - `v`: the JSON value.
    ///
    /// # Returns
    /// The encoded value; `null` stays `null`.
    pub fn encode(v: &Value) -> Value {
        match v {
            Value::Array(a) => json!({ "t": 1, "a": a.iter().map(Self::encode).collect::<Vec<_>>() }),
            Value::Object(o) => {
                json!({ "t": 2, "d": o.iter().map(|(k, v)| json!({ "k": k, "v": Self::encode(v) })).collect::<Vec<_>>() })
            }
            other => other.clone(),
        }
    }
}

/// The `github` context of a run and job.
pub struct GithubContext;

impl GithubContext {
    /// Builds the context (plain JSON).
    ///
    /// # Parameters:
    /// - `config`: the engine settings (the server URL).
    /// - `run`: the run.
    /// - `repo`: its repository.
    /// - `actor`: the actor's login.
    /// - `triggering_actor`: the triggering actor's login.
    /// - `job_key`: the job id in the workflow.
    ///
    /// # Returns
    /// The context object.
    pub fn build(config: &EngineConfig, run: &RunRecord, repo: &RepoFacts, actor: &str, triggering_actor: &str, job_key: &str) -> Value {
        let (ref_name, ref_type) = match run.git_ref.strip_prefix("refs/tags/") {
            Some(t) => (t.to_owned(), "tag"),
            None => (run.git_ref.strip_prefix("refs/heads/").unwrap_or(&run.git_ref).to_owned(), "branch"),
        };
        let pr = run.pull_request.as_ref();
        let full = repo.full_name();
        json!({
            "server_url": config.service_url,
            "api_url": format!("{}/api/v3", config.service_url),
            "graphql_url": format!("{}/api/graphql", config.service_url),
            "repository": full,
            "repository_id": repo.id.to_string(),
            "repository_owner": repo.owner_login,
            "repository_owner_id": repo.owner_id.to_string(),
            "repositoryUrl": format!("{}/{}.git", config.service_url, full),
            "event_name": run.event,
            "event": run.event_payload,
            "sha": run.head_sha,
            "ref": run.git_ref,
            "ref_name": ref_name,
            "ref_type": ref_type,
            "ref_protected": false,
            "head_ref": pr.map(|p| p.head_ref.clone()).unwrap_or_default(),
            "base_ref": pr.map(|p| p.base_ref.clone()).unwrap_or_default(),
            "actor": actor,
            "actor_id": run.actor_id.to_string(),
            "triggering_actor": triggering_actor,
            "run_id": run.id.to_string(),
            "run_number": run.run_number.to_string(),
            "run_attempt": run.attempt.to_string(),
            "workflow": run.name,
            "workflow_ref": format!("{full}/{}@{}", run.workflow_path, run.git_ref),
            "workflow_sha": run.workflow_sha,
            "job": job_key,
            "retention_days": "90",
            "secret_source": if run.trust.secrets { "Actions" } else { "None" },
        })
    }
}

/// What the message needs besides the run and job rows.
pub struct MessageParts<'a> {
    /// The engine settings.
    pub config: &'a EngineConfig,
    /// The run.
    pub run: &'a RunRecord,
    /// The job.
    pub job: &'a JobRecord,
    /// The `github` context (plain JSON).
    pub github: Value,
    /// The `needs` context (plain JSON).
    pub needs: Value,
    /// Configuration variables.
    pub vars: BTreeMap<String, String>,
    /// Secrets; empty for runs that may not receive them.
    pub secrets: BTreeMap<String, String>,
    /// The job token.
    pub job_token: String,
    /// The runtime token (run service, results, OIDC).
    pub runtime_token: String,
    /// The job lock's end.
    pub locked_until: Timestamp,
    /// The runner may request OIDC ID tokens.
    pub id_tokens: bool,
}

/// Builds the job message.
pub struct JobMessage;

impl JobMessage {
    /// An RFC 3339 time.
    ///
    /// # Parameters:
    /// - `t`: seconds since the epoch.
    ///
    /// # Returns
    /// `YYYY-MM-DDTHH:MM:SSZ`.
    pub fn time(t: Timestamp) -> String {
        let days = t.div_euclid(86_400);
        let secs = t.rem_euclid(86_400);
        // Civil-from-days (Howard Hinnant's algorithm).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3_600, secs / 60 % 60, secs % 60)
    }

    /// Builds the message.
    ///
    /// # Parameters:
    /// - `p`: the parts.
    ///
    /// # Returns
    /// The `AgentJobRequestMessage` JSON.
    pub fn build(p: MessageParts<'_>) -> Value {
        let job = p.job;
        let mut variables = Map::new();
        for (k, v) in &p.secrets {
            variables.insert(k.clone(), json!({ "value": v, "isSecret": true }));
        }
        let perms: Map<String, Value> = job.plan.permissions.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
        variables.insert("GITHUB_TOKEN".into(), json!({ "value": p.job_token, "isSecret": true }));
        variables.insert("system.github.token".into(), json!({ "value": p.job_token, "isSecret": true }));
        variables.insert("system.github.token.permissions".into(), json!({ "value": Value::Object(perms).to_string() }));
        variables.insert("system.github.job".into(), json!({ "value": job.key }));
        variables.insert("system.github.results_endpoint".into(), json!({ "value": p.config.results_url() }));
        variables.insert("system.runner.lowdiskspacethreshold".into(), json!({ "value": "100" }));

        let mut data = Map::new();
        data.insert("ResultsServiceUrl".into(), json!(p.config.results_url()));
        if p.id_tokens {
            data.insert("GenerateIdTokenUrl".into(), json!(p.config.id_token_url()));
        }

        let mut contexts = Map::new();
        contexts.insert("github".into(), ContextData::encode(&p.github));
        contexts.insert("needs".into(), ContextData::encode(&p.needs));
        contexts.insert("inputs".into(), ContextData::encode(if p.run.inputs.is_object() { &p.run.inputs } else { &Value::Null }));
        let vars: Map<String, Value> = p.vars.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
        contexts.insert("vars".into(), ContextData::encode(&Value::Object(vars)));
        contexts.insert("matrix".into(), ContextData::encode(job.plan.matrix.as_ref().unwrap_or(&Value::Null)));
        contexts.insert("strategy".into(), ContextData::encode(job.plan.strategy.as_ref().unwrap_or(&Value::Null)));
        if contexts.get("inputs").is_some_and(Value::is_null) {
            contexts.remove("inputs");
        }

        let mut msg = json!({
            "messageType": "RunnerJobRequest",
            "plan": {
                "scopeIdentifier": "00000000-0000-0000-0000-000000000000",
                "planType": "actions",
                "version": 1,
                "planId": p.run.plan_id.as_str(),
                "definition": { "id": p.run.workflow_id, "name": p.run.name },
                "owner": { "id": p.run.id, "name": p.run.name },
            },
            "timeline": { "id": job.timeline_id.as_str() },
            "jobId": job.external_id.as_str(),
            "jobDisplayName": job.name,
            "jobName": job.key,
            "requestId": job.request_id,
            "lockedUntil": Self::time(p.locked_until),
            "resources": {
                "endpoints": [{
                    "name": "SystemVssConnection",
                    "url": p.config.run_service_url(),
                    "authorization": { "scheme": "OAuth", "parameters": { "AccessToken": p.runtime_token } },
                    "data": data,
                    "isShared": false,
                    "isReady": true,
                }],
                "repositories": [],
            },
            "contextData": contexts,
            "workspace": {},
            "mask": [],
            "environmentVariables": job.plan.environment_variables,
            "defaults": job.plan.defaults,
            "steps": job.plan.steps,
            "variables": variables,
            "fileTable": [p.run.workflow_path],
        });
        if let Some(outputs) = &job.plan.outputs {
            msg["jobOutputs"] = outputs.clone();
        }
        if let Some(env) = &job.plan.environment {
            msg["actionsEnvironment"] = json!({ "name": env });
        }
        msg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_context_data() {
        let v = ContextData::encode(&json!({ "a": [1, "x"], "b": true }));
        assert_eq!(v, json!({ "t": 2, "d": [{ "k": "a", "v": { "t": 1, "a": [1, "x"] } }, { "k": "b", "v": true }] }));
    }

    #[test]
    fn formats_times() {
        assert_eq!(JobMessage::time(0), "1970-01-01T00:00:00Z");
        assert_eq!(JobMessage::time(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(JobMessage::time(951_782_400), "2000-02-29T00:00:00Z");
    }
}
