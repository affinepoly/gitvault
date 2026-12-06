//! Check runs (`app/api/check_runs.rb`) and check suites
//! (`app/api/check_suites.rb`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::{Map, Value};

use gitvault_api::shared::request::Authed;
use gitvault_checks::check::{
    latest_runs_for_sha, latest_runs_in_suite, CheckOutput, CheckRun, CheckStatus, CheckSuite, Conclusion,
    SuiteContext, MAX_CHECK_RUNS_PER_SUITE,
};
use gitvault_checks::ports::CheckStore;
use gitvault_checks::service::save_check_run;
use gitvault_core::auth::{Action, Principal};
use gitvault_core::ports::RepoInfo;
use gitvault_core::Oid;
use gitvault_git::compare::CompareReader;

use crate::common::{
    app_id, can_access_repo, caller, check_access, domain, find_commit, internal, invalid_request, ok, opt_string,
    page, parse_id, parse_object, public_forbid, required_string, respond, with_link, Fail, Result,
};
use crate::{serial, ChecksBackend};

const APP_ONLY: &str = "You must authenticate via a GitVault App.";

/// Routes `commits/*/check-runs` and `commits/*/check-suites`; anything else
/// is a 404. The ref is everything before the suffix, as Sinatra's lazy
/// splat reads it.
pub async fn commit_suffix<B: ChecksBackend>(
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
        if let Some(r) = rest.strip_suffix("/check-runs").filter(|r| !r.is_empty()) {
            list_runs_for_ref(&*b, &p, &id, r, &query, raw.as_deref()).await
        } else if let Some(r) = rest.strip_suffix("/check-suites").filter(|r| !r.is_empty()) {
            list_suites_for_ref(&*b, &p, &id, r, &query, raw.as_deref()).await
        } else {
            Err(Fail::not_found())
        }
    })
    .await
}

fn param<'a>(q: &'a HashMap<String, String>, k: &str) -> Option<&'a str> {
    q.get(k).map(String::as_str).filter(|v| !v.is_empty())
}

/// `filter` is `latest` unless it is `all`.
fn filter_all(q: &HashMap<String, String>) -> bool {
    q.get("filter").map(String::as_str) == Some("all")
}

/// `check_name` (name or display name) and `status` filters.
fn run_filters(runs: &mut Vec<CheckRun>, q: &HashMap<String, String>) {
    if let Some(name) = param(q, "check_name") {
        runs.retain(|r| r.name == name || r.display_name.as_deref() == Some(name));
    }
    if let Some(status) = param(q, "status") {
        runs.retain(|r| r.status.as_str() == status);
    }
}

async fn read_repo<B: ChecksBackend>(b: &B, p: &Principal, id: &str) -> Result<RepoInfo> {
    let repo = gitvault_api::shared::request::find_repo(b, id).await?;
    check_access(b, p, &repo, Action::ReadChecks, public_forbid(b, &repo))?;
    Ok(repo)
}

fn runs_response<B: ChecksBackend>(
    b: &B,
    repo: &RepoInfo,
    suites: &[CheckSuite],
    mut runs: Vec<CheckRun>,
    q: &HashMap<String, String>,
    raw: Option<&str>,
    path: &str,
) -> Response {
    runs.sort_by_key(|x| std::cmp::Reverse(x.id));
    let (rows, link) = page(b.config(), &runs, q, raw, path);
    let body = serial::RunsBody {
        total_count: runs.len(),
        check_runs: rows
            .iter()
            .filter_map(|r| suites.iter().find(|s| s.id == r.check_suite_id).map(|s| serial::run(b, repo, r, s)))
            .collect(),
    };
    with_link(ok(200, &body), link)
}

/// checks/list-for-ref (check_runs.rb:46-138).
async fn list_runs_for_ref<B: ChecksBackend>(
    b: &B,
    p: &Principal,
    id: &str,
    r: &str,
    q: &HashMap<String, String>,
    raw: Option<&str>,
) -> Result<Response> {
    let repo = read_repo(b, p, id).await?;
    let sha = find_commit(b, &repo, Some(r)).await?;
    let suites = b.checks().suites_for_shas(repo.id, std::slice::from_ref(&sha)).await.map_err(internal)?;
    let ids: Vec<u64> = suites.iter().map(|s| s.id).collect();
    let all = b.checks().runs_for_suites(repo.id, &ids).await.map_err(internal)?;
    let mut runs: Vec<CheckRun> =
        if filter_all(q) { all.clone() } else { latest_runs_for_sha(&suites, &all).into_iter().cloned().collect() };
    if let Some(app) = param(q, "app_id") {
        let app: u64 = app.parse().unwrap_or(0);
        runs.retain(|r| suites.iter().any(|s| s.id == r.check_suite_id && s.app_id == app));
    }
    run_filters(&mut runs, q);
    Ok(runs_response(b, &repo, &suites, runs, q, raw, &format!("/repositories/{id}/commits/{r}/check-runs")))
}

/// checks/list-suites-for-ref (check_suites.rb:79-105).
async fn list_suites_for_ref<B: ChecksBackend>(
    b: &B,
    p: &Principal,
    id: &str,
    r: &str,
    q: &HashMap<String, String>,
    raw: Option<&str>,
) -> Result<Response> {
    let repo = read_repo(b, p, id).await?;
    let sha = crate::common::ref_to_sha(b, &repo, r).await?.ok_or_else(Fail::not_found)?;
    let mut suites = b.checks().suites_for_shas(repo.id, std::slice::from_ref(&sha)).await.map_err(internal)?;
    suites.sort_by_key(|s| s.id);
    let ids: Vec<u64> = suites.iter().map(|s| s.id).collect();
    let runs = b.checks().runs_for_suites(repo.id, &ids).await.map_err(internal)?;
    if let Some(app) = param(q, "app_id") {
        let app: u64 = app.parse().unwrap_or(0);
        suites.retain(|s| s.app_id == app);
    }
    if let Some(name) = param(q, "check_name") {
        suites.retain(|s| runs.iter().any(|r| r.check_suite_id == s.id && r.name == name));
    }
    let (rows, link) = page(b.config(), &suites, q, raw, &format!("/repositories/{id}/commits/{r}/check-suites"));
    let head = summary(b, &repo, &sha).await?;
    let body = serial::SuitesBody {
        total_count: suites.len(),
        check_suites: rows
            .iter()
            .map(|s| {
                let mine: Vec<&CheckRun> = runs.iter().filter(|r| r.check_suite_id == s.id).collect();
                serial::suite(b, &repo, s, latest_runs_in_suite(mine).len(), head.as_ref())
            })
            .collect(),
    };
    Ok(with_link(ok(200, &body), link))
}

async fn summary<B: ChecksBackend>(
    b: &B,
    repo: &RepoInfo,
    sha: &Oid,
) -> Result<Option<gitvault_git::compare::CommitSummary>> {
    let mut v = b.commits().commit_summaries(repo.id, std::slice::from_ref(sha)).await.map_err(internal)?;
    Ok(v.pop())
}

async fn suite_body<B: ChecksBackend>(b: &B, repo: &RepoInfo, s: &CheckSuite) -> Result<serial::SuiteBody> {
    let runs = b.checks().runs_for_suites(repo.id, &[s.id]).await.map_err(internal)?;
    let head = summary(b, repo, &s.head_sha).await?;
    Ok(serial::suite(b, repo, s, latest_runs_in_suite(&runs).len(), head.as_ref()))
}

/// checks/list-for-suite (check_runs.rb:141-185).
pub async fn list_for_suite<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, suite_id)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let repo = read_repo(&*b, &p, &id).await?;
        let suite = b.checks().suite(repo.id, parse_id(&suite_id)?).await.map_err(internal)?.ok_or_else(Fail::not_found)?;
        let all = b.checks().runs_for_suites(repo.id, &[suite.id]).await.map_err(internal)?;
        let mut runs: Vec<CheckRun> =
            if filter_all(&q) { all.clone() } else { latest_runs_in_suite(&all).into_iter().cloned().collect() };
        run_filters(&mut runs, &q);
        let path = format!("/repositories/{id}/check-suites/{suite_id}/check-runs");
        Ok(runs_response(&*b, &repo, std::slice::from_ref(&suite), runs, &q, raw.as_deref(), &path))
    })
    .await
}

/// A run and its suite, or 404 (`record_or_404`, check_runs.rb:190-195).
async fn find_run<B: ChecksBackend>(b: &B, repo: &RepoInfo, run_id: &str) -> Result<(CheckRun, CheckSuite)> {
    let run = b.check_run(repo.id, parse_id(run_id)?).await.map_err(internal)?.ok_or_else(Fail::not_found)?;
    let suite = b.checks().suite(repo.id, run.check_suite_id).await.map_err(internal)?.ok_or_else(Fail::not_found)?;
    Ok((run, suite))
}

/// checks/get (check_runs.rb:188-204): the run is looked up before access.
pub async fn get_run<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, run_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let repo = gitvault_api::shared::request::find_repo(&*b, &id).await?;
        let (run, suite) = find_run(&*b, &repo, &run_id).await?;
        check_access(&*b, &p, &repo, Action::ReadChecks, public_forbid(&*b, &repo))?;
        Ok(ok(200, &serial::run(&*b, &repo, &run, &suite)))
    })
    .await
}

/// `control_access :write_check_run` / `:write_check_suite`: app
/// installations only. `forbid` is the message set when the caller can see
/// the repository (check_runs.rb:210-212, 297-299).
async fn app_repo<B: ChecksBackend>(b: &B, p: &Principal, id: &str, forbid: Option<&str>) -> Result<(RepoInfo, u64)> {
    let repo = gitvault_api::shared::request::find_repo(b, id).await?;
    let forbid = if can_access_repo(b, p, &repo) { forbid } else { None };
    let denied = || match forbid {
        Some(m) => Fail::status(403, m),
        None => Fail::not_found(),
    };
    let app = app_id(b, p).ok_or_else(denied)?;
    check_access(b, p, &repo, Action::WriteChecks, forbid)?;
    Ok((repo, app))
}

/// ISO 8601 timestamps as the schema accepts them: `YYYY-MM-DDTHH:MM:SS`,
/// optional fraction, then `Z` or `±HH:MM`.
fn parse_time(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let mut rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &frac[digits..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ if rest.len() == 6 && (rest.starts_with('+') || rest.starts_with('-')) && &rest[3..4] == ":" => {
            let v = rest[1..3].parse::<i64>().ok()? * 3600 + rest[4..6].parse::<i64>().ok()? * 60;
            if rest.starts_with('-') { -v } else { v }
        }
        _ => return None,
    };
    // days_from_civil (Howard Hinnant).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + h * 3600 + mi * 60 + se - offset).ok()
}

fn opt_time(data: &Map<String, Value>, key: &str) -> Result<Option<u64>> {
    match opt_string(data, key)? {
        None => Ok(None),
        Some(v) => parse_time(&v)
            .map(Some)
            .ok_or_else(|| invalid_request(&format!("Invalid value for '{key}': \"{v}\" is not a valid date-time."))),
    }
}

fn opt_status(data: &Map<String, Value>) -> Result<Option<CheckStatus>> {
    match opt_string(data, "status")? {
        None => Ok(None),
        Some(v) => CheckStatus::parse(&v)
            .filter(|s| s.api_settable())
            .map(Some)
            .ok_or_else(|| invalid_request(&format!("For 'status', \"{v}\" is not a member of [\"queued\", \"in_progress\", \"completed\"]."))),
    }
}

fn opt_conclusion(data: &Map<String, Value>) -> Result<Option<Conclusion>> {
    match opt_string(data, "conclusion")? {
        None => Ok(None),
        Some(v) => Conclusion::parse_for_run(&v)
            .map(Some)
            .ok_or_else(|| invalid_request(&format!("For 'conclusion', \"{v}\" is not a valid conclusion."))),
    }
}

/// The `output` object: title, summary, text, images (counted only) and the
/// top-level `actions` count. Annotations are not stored yet.
fn apply_output(out: &mut CheckOutput, data: &Map<String, Value>) -> Result<()> {
    if let Some(Value::Object(o)) = data.get("output") {
        if let Some(t) = opt_string(o, "title")? {
            out.title = Some(t);
        }
        if let Some(s) = opt_string(o, "summary")? {
            out.summary = Some(s);
        }
        out.text = opt_string(o, "text")?;
        if let Some(Value::Array(images)) = o.get("images") {
            if !images.is_empty() {
                out.images_json_bytes = Value::Array(images.clone()).to_string().len();
                out.images_have_urls = images.iter().all(|i| i.get("image_url").is_some_and(|u| u.is_string()));
            }
        }
    }
    if let Some(Value::Array(actions)) = data.get("actions") {
        out.actions_count = actions.len();
    }
    Ok(())
}

/// checks/create (check_runs.rb:207-292).
pub async fn create_run<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let (repo, app) = app_repo(&*b, &p, &id, Some(APP_ONLY)).await?;
        let data = parse_object(&body)?;
        let name = required_string(&data, "name")?;
        let head = required_string(&data, "head_sha")?;
        let sha = find_commit(&*b, &repo, Some(&head)).await?;
        let conclusion = opt_conclusion(&data)?;
        let mut status = opt_status(&data)?.unwrap_or(CheckStatus::Queued);
        if conclusion.is_some() {
            status = CheckStatus::Completed;
        }
        let mut output = CheckOutput::default();
        apply_output(&mut output, &data)?;
        let now = b.now();
        let (suite, _) = find_or_create_suite(&*b, &repo, &sha, app, now).await?;
        // `suite_check_run_limit_reached?` (check_runs.rb:263-265).
        let count = b.checks().runs_for_suites(repo.id, &[suite.id]).await.map_err(internal)?.len() as u64;
        if count >= MAX_CHECK_RUNS_PER_SUITE {
            return Err(Fail::status(
                422,
                format!("Check suite has reached the maximum of {MAX_CHECK_RUNS_PER_SUITE} check runs"),
            ));
        }
        let run = CheckRun {
            id: 0,
            repo: repo.id,
            check_suite_id: suite.id,
            name,
            display_name: None,
            status,
            conclusion,
            details_url: opt_string(&data, "details_url")?,
            external_id: opt_string(&data, "external_id")?,
            output,
            created_at: now,
            started_at: opt_time(&data, "started_at")?,
            completed_at: opt_time(&data, "completed_at")?,
        };
        let saved = save_check_run(b.checks(), run, SuiteContext::default(), now).await.map_err(|e| domain("CheckRun", e))?;
        Ok(ok(201, &serial::run(&*b, &repo, &saved, &suite)))
    })
    .await
}

/// `Checks.domain.check_suites.find_or_create(repo:, head_sha:, gitvault_app_id:)`.
async fn find_or_create_suite<B: ChecksBackend>(
    b: &B,
    repo: &RepoInfo,
    sha: &Oid,
    app: u64,
    now: u64,
) -> Result<(CheckSuite, bool)> {
    let existing = b.checks().suites_for_shas(repo.id, std::slice::from_ref(sha)).await.map_err(internal)?;
    if let Some(s) = existing.into_iter().filter(|s| s.app_id == app).min_by_key(|s| s.id) {
        return Ok((s, true));
    }
    let new = CheckSuite {
        id: 0,
        repo: repo.id,
        head_sha: sha.clone(),
        app_id: app,
        status: CheckStatus::Queued,
        conclusion: None,
        rerequestable: true,
        check_runs_rerunnable: true,
        explicit_completion: false,
        workflow_file_path: None,
        created_at: now,
        started_at: None,
        completed_at: None,
    };
    Ok((b.checks().save_suite(&new).await.map_err(internal)?, false))
}

/// checks/update (check_runs.rb:295-427). Actions-created runs are not
/// distinguished yet.
pub async fn update_run<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, run_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let (repo, app) = app_repo(&*b, &p, &id, Some(APP_ONLY)).await?;
        let (mut run, suite) = find_run(&*b, &repo, &run_id).await?;
        if app != suite.app_id {
            return Err(Fail::status(
                403,
                format!(
                    "Invalid app_id `{}` - check run can only be modified by the GitVault App that created it.",
                    suite.app_id
                ),
            ));
        }
        let data = parse_object(&body)?;
        if let Some(v) = opt_string(&data, "name")? {
            run.name = v;
        }
        if let Some(v) = opt_string(&data, "details_url")? {
            run.details_url = Some(v);
        }
        let conclusion = opt_conclusion(&data)?;
        if let Some(c) = conclusion {
            run.conclusion = Some(c);
        }
        if let Some(t) = opt_time(&data, "started_at")? {
            run.started_at = Some(t);
        }
        if let Some(t) = opt_time(&data, "completed_at")? {
            run.completed_at = Some(t);
        }
        if let Some(v) = opt_string(&data, "external_id")? {
            run.external_id = Some(v);
        }
        let status = opt_status(&data)?;
        if conclusion.is_some() {
            run.status = CheckStatus::Completed;
        } else if let Some(s) = status {
            run.status = s;
        }
        // `check_run.text = truncator.truncate` runs even without output, so
        // an update without `output.text` clears the text (check_runs.rb:378-379).
        apply_output(&mut run.output, &data)?;
        if !matches!(data.get("output"), Some(Value::Object(_))) {
            run.output.text = None;
        }
        let saved =
            save_check_run(b.checks(), run, SuiteContext::default(), b.now()).await.map_err(|e| domain("CheckRun", e))?;
        Ok(ok(200, &serial::run(&*b, &repo, &saved, &suite)))
    })
    .await
}

/// checks/get-suite (check_suites.rb:53-76).
pub async fn get_suite<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path((id, suite_id)): Path<(String, String)>,
    auth: Authed,
    headers: HeaderMap,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let repo = read_repo(&*b, &p, &id).await?;
        let suite = b.checks().suite(repo.id, parse_id(&suite_id)?).await.map_err(internal)?.ok_or_else(Fail::not_found)?;
        Ok(ok(200, &suite_body(&*b, &repo, &suite).await?))
    })
    .await
}

/// checks/create-suite (check_suites.rb:142-187): 201 when created, 200 when
/// the app already has a suite for the sha. No forbidden message is set, so a
/// non-app caller gets 404.
pub async fn create_suite<B: ChecksBackend>(
    State(b): State<Arc<B>>,
    Path(id): Path<String>,
    auth: Authed,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cfg = b.config().clone();
    respond(&cfg, async {
        let p = caller(&*b, &auth, &headers)?;
        let (repo, app) = app_repo(&*b, &p, &id, None).await?;
        let data = parse_object(&body)?;
        let head = opt_string(&data, "head_sha")?.or(opt_string(&data, "sha")?);
        let sha = find_commit(&*b, &repo, head.as_deref()).await?;
        let (suite, existing) = find_or_create_suite(&*b, &repo, &sha, app, b.now()).await?;
        Ok(ok(if existing { 200 } else { 201 }, &suite_body(&*b, &repo, &suite).await?))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::parse_time;

    #[test]
    fn iso8601() {
        assert_eq!(parse_time("2023-11-14T22:13:20Z"), Some(1_700_000_000));
        assert_eq!(parse_time("2023-11-14T23:13:20.5+01:00"), Some(1_700_000_000));
        assert_eq!(parse_time("2023-11-14"), None);
        assert_eq!(parse_time("2023-13-14T22:13:20Z"), None);
    }
}
