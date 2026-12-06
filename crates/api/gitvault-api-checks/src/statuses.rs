//! Commit statuses (`app/api/statuses.rb`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::Value;

use gitvault_api::shared::request::Authed;
use gitvault_checks::ports::StatusStore;
use gitvault_checks::service::create_status;
use gitvault_checks::state::rollup_state;
use gitvault_checks::status::{NewStatus, PerShaLimit};
use gitvault_checks::{ChecksError, Invalid};
use gitvault_core::auth::Action;

use crate::common::{
    actor_id, app_id, caller, find_commit, internal, ok, page, parse_object, ref_to_sha, repo_access, repo_api,
    respond, with_link, Fail,
};
use crate::{serial, ChecksBackend};

/// `RecordInvalid#message`: "Validation failed: " and the full messages.
fn record_invalid(errs: &[Invalid]) -> String {
    let full: Vec<String> = errs
        .iter()
        .map(|e| {
            if e.field == "base" {
                e.message.clone()
            } else {
                let human = e.field.replace('_', " ");
                let mut c = human.chars();
                let cap = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
                format!("{cap} {}", e.message)
            }
        })
        .collect();
    format!("Validation failed: {}", full.join(", "))
}

/// repos/create-commit-status (statuses.rb:14-64).
pub async fn create<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, sha)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        // `:sha` does not match a slash.
        if sha.contains('/') {
            return Err(Fail::not_found());
        }
        let p = caller(&*b, &auth, &headers)?;
        // control_access :write_status (statuses.rb:16).
        let repo = repo_access(&*b, &p, &id, Action::WriteStatuses, None).await?;
        let data = parse_object(&body)?;
        // validate_string_parameters! (statuses.rb:115-129).
        for key in ["context", "description", "target_url", "state"] {
            if !matches!(data.get(key), None | Some(Value::Null) | Some(Value::String(_))) {
                return Err(Fail::status(422, format!("Invalid value for '{key}'. Must be a string.")));
            }
        }
        let s = |k: &str| data.get(k).and_then(Value::as_str).map(str::to_owned);
        let commit = find_commit(&*b, &repo, Some(&sha)).await?;
        let new = NewStatus {
            repo: repo.id,
            sha: commit.as_str().to_owned(),
            // Column default 'default' when absent (repositories-actions-checks-structure.sql:329).
            context: s("context").unwrap_or_else(|| "default".into()),
            state: s("state").unwrap_or_default(),
            description: s("description"),
            target_url: s("target_url"),
            creator_id: actor_id(&p).unwrap_or(0),
            integration_id: app_id(&*b, &p),
        };
        match create_status(b.statuses(), new, PerShaLimit::Off, b.now()).await {
            Ok(st) => Ok(ok(201, &serial::status(&*b, &repo, &st))),
            // `deliver_error 422, errors: result.message`: the errors are one string.
            Err(ChecksError::Invalid(errs)) => Err(Fail::Errors {
                status: 422,
                message: "Validation Failed".into(),
                errors: Value::from(record_invalid(&errs)).to_string(),
            }),
            Err(e) => Err(crate::common::domain("Status", e)),
        }
    })
    .await
}

/// repos/list-commit-statuses-for-ref (statuses.rb:67-89).
pub async fn list<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, rest)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let repo = repo_access(&*b, &p, &id, Action::ReadStatuses, None).await?;
        let sha = ref_to_sha(&*b, &repo, &rest).await?.ok_or_else(Fail::not_found)?;
        let rows = b.statuses_for_sha(repo.id, &sha).await.map_err(internal)?;
        let (rows, link) = page(&cfg, &rows, &query, raw.as_deref(), &format!("/repositories/{id}/statuses/{rest}"));
        let body: Vec<_> = rows.iter().map(|s| serial::status(&*b, &repo, s)).collect();
        Ok(with_link(ok(200, &body), link))
    })
    .await
}

/// repos/get-combined-status-for-ref (statuses.rb:92-111): current statuses
/// only (`check_runs: []`), paginated within the body.
pub async fn combined<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, rest)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let repo = repo_access(&*b, &p, &id, Action::ReadStatuses, None).await?;
        let sha = ref_to_sha(&*b, &repo, &rest).await?.ok_or_else(|| Fail::status(404, "Ref not found"))?;
        let current = b.statuses().current_for_shas(repo.id, std::slice::from_ref(&sha), None).await.map_err(internal)?;
        let states: Vec<_> = current.iter().map(|s| s.state.state()).collect();
        let state = rollup_state(&states);
        let (rows, _) = page(&cfg, &current, &query, raw.as_deref(), "");
        let api = repo_api(&*b, &repo);
        let body = serial::CombinedBody {
            state: state.as_str(),
            statuses: rows.iter().map(|s| serial::simple_status(&*b, &repo, s)).collect(),
            sha: sha.as_str().to_owned(),
            total_count: current.len() as u64,
            repository: b.repository_json(&repo),
            commit_url: format!("{api}/commits/{}", sha.as_str()),
            url: format!("{api}/commits/{}/status", sha.as_str()),
        };
        Ok(ok(200, &body))
    })
    .await
}
