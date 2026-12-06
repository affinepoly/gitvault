//! Request steps shared by the handlers: principal and repository (through
//! `gitvault_api::shared::request`), issue lookup, the legacy
//! `control_access` outcomes (401 challenge, 403 forbid, 404), feature
//! checks, pagination and request bodies.

use std::collections::HashMap;

use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::Response;
use serde::Serialize;
use serde_json::{Map, Value};

use gitvault_api::platform::pagination::{LinkCollection, Paginator};
use gitvault_api::response::{json_response, ApiError};
use gitvault_api::shared::request::{find_repo, principal, Authed};
use gitvault_api::{ApiConfig, Backend};
use gitvault_core::auth::Principal;
use gitvault_core::ports::RepoInfo;
use gitvault_issues::ids::IssueNumber;
use gitvault_issues::Issue;
use gitvault_timeline::error::{FieldError, TimelineError};

use crate::{IssueAccess, RepoSettings, TimelineBackend};

pub type Result<T> = std::result::Result<T, Failure>;

/// A handler failure: a plain error, or a 422 with model errors.
pub enum Failure {
    Api(ApiError),
    Invalid { resource: &'static str, errors: Vec<FieldError> },
}

impl From<ApiError> for Failure {
    fn from(e: ApiError) -> Self {
        Failure::Api(e)
    }
}

/// `ISSUES_PULL_REQUESTS_PAGINATION_LIMIT` (issues.rb:536).
pub const PAGINATION_LIMIT: u64 = 30_000;

pub async fn respond<B: TimelineBackend>(
    b: &B,
    work: impl std::future::Future<Output = Result<Response>>,
) -> Response {
    let cfg = b.api().config();
    match work.await {
        Ok(r) => r,
        Err(Failure::Api(e)) => e.render(cfg),
        Err(Failure::Invalid { resource, errors }) => validation_failed(cfg, resource, &errors),
    }
}

/// One entry of `Api::Serializer.validation_errors` (`app/api/serializer.rb`).
#[derive(Serialize)]
struct ErrorEntry {
    resource: &'static str,
    code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

fn entry(resource: &'static str, e: &FieldError) -> ErrorEntry {
    let code = match e.message.as_str() {
        "has already been taken" => Some("already_exists"),
        "is invalid" => Some("invalid"),
        "can't be blank" => Some("missing_field"),
        _ => None,
    };
    match code {
        Some(code) => ErrorEntry { resource, code, field: Some(e.attribute), message: None },
        None if e.attribute == "base" => ErrorEntry { resource, code: "custom", field: None, message: Some(e.message.clone()) },
        None => ErrorEntry {
            resource,
            code: "custom",
            field: Some(e.attribute),
            message: Some(format!("{} {}", e.attribute, e.message)),
        },
    }
}

#[derive(Serialize)]
struct ErrorsBody<'a> {
    message: &'a str,
    errors: Vec<ErrorEntry>,
    documentation_url: String,
    status: &'a str,
}

/// `deliver_error 422, errors: record.errors` (error_dependency.rb:62-80).
fn validation_failed(cfg: &ApiConfig, resource: &'static str, errors: &[FieldError]) -> Response {
    json_response(
        StatusCode::UNPROCESSABLE_ENTITY,
        &ErrorsBody {
            message: "Validation Failed",
            errors: errors.iter().map(|e| entry(resource, e)).collect(),
            documentation_url: format!("{}/rest", cfg.docs_base),
            status: "422",
        },
    )
}

/// Maps a domain error that the handler does not translate itself.
pub fn domain(resource: &'static str, e: TimelineError) -> Failure {
    match e {
        TimelineError::Invalid(errors) => Failure::Invalid { resource, errors },
        // A locked subject makes `Reaction.react` return an invalid record
        // with no errors (reaction/common.rb:76-77).
        TimelineError::Locked => Failure::Invalid { resource, errors: Vec::new() },
        TimelineError::NotFound => ApiError::not_found().into(),
        TimelineError::BadCursor => ApiError::status(422).into(),
        TimelineError::Storage(_) => match e.kind() {
            gitvault_core::error::ErrorKind::Conflict => ApiError::status(409).into(),
            gitvault_core::error::ErrorKind::Retryable => ApiError::status(503).into(),
            _ => ApiError::status(500).into(),
        },
    }
}

pub fn issues_error(_e: gitvault_issues::IssueError) -> Failure {
    ApiError::status(500).into()
}

/// Ruby `String#to_i` on a path id (`int_id_param!`, input_dependency.rb:364):
/// leading digits, anything else is 0.
pub fn int_id(s: &str) -> u64 {
    let digits: String = s.trim_start().chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

/// The caller and the repository (`find_repo!`).
pub struct Ctx {
    pub p: Principal,
    pub repo: RepoInfo,
    pub settings: RepoSettings,
}

pub async fn ctx<B: TimelineBackend>(b: &B, auth: &Authed, headers: &HeaderMap, id: &str) -> Result<Ctx> {
    let p = principal(auth, b.api().authn(), headers)?;
    let repo = find_repo(b.api(), id).await?;
    let settings = b.repo_settings(repo.id);
    Ok(Ctx { p, repo, settings })
}

/// `Issues.domain.by_number(...)` + `record_or_404`.
pub async fn issue_by_number<B: TimelineBackend>(b: &B, c: &Ctx, number: &str) -> Result<Issue> {
    gitvault_issues::IssueStore::issue(b.issues(), c.repo.id, IssueNumber(int_id(number)))
        .await
        .map_err(issues_error)?
        .ok_or_else(|| ApiError::not_found().into())
}

/// `control_access` without `challenge`/`forbid`: denied is a 404.
pub fn read_access<B: TimelineBackend>(b: &B, c: &Ctx, pull_request: bool) -> Result<()> {
    if b.permits(&c.p, IssueAccess::Read, &c.repo, pull_request) {
        Ok(())
    } else {
        Err(ApiError::not_found().into())
    }
}

/// `control_access(challenge:, forbid:)` (app/platform/authorization.rb:1889-1906):
/// an anonymous caller is challenged (401) when `challenge`; a denied caller
/// gets 403 when `forbid`, else 404.
pub fn write_access(c: &Ctx, ok: bool, challenge: bool, forbid: bool) -> Result<()> {
    if challenge && c.p == Principal::Anonymous {
        return Err(ApiError::new(401, "Requires authentication").into());
    }
    if ok {
        return Ok(());
    }
    if forbid {
        let msg = match c.p.grant() {
            Some(g) => g.kind().forbidden_message(),
            None => "Must have admin rights to Repository.",
        };
        return Err(ApiError::new(403, msg).into());
    }
    Err(ApiError::not_found().into())
}

/// `ensure_issues_enabled_or_pr!` (issues.rb:30-48).
pub fn ensure_enabled(c: &Ctx, issue: &Issue) -> Result<()> {
    if issue.is_pull_request() {
        if !c.settings.has_pull_requests {
            let mut e = ApiError::new(410, "Pull requests are disabled for this repo");
            e.documentation_path = Some("/v3/pulls/");
            return Err(e.into());
        }
    } else if !c.settings.has_issues {
        let mut e = ApiError::new(410, "Issues are disabled for this repo");
        e.documentation_path = Some("/v3/issues/");
        return Err(e.into());
    }
    Ok(())
}

/// Page-number pagination with the `Link` header.
pub struct Pager {
    pub p: Paginator,
}

impl Pager {
    pub fn new(q: &HashMap<String, String>) -> Self {
        Self { p: Paginator::new(q.get("page").map(String::as_str), q.get("per_page").map(String::as_str)) }
    }

    /// `cap_paginated_entries!` (app.rb:1365-1369).
    pub fn cap(&self, count: u64) -> Result<()> {
        if count < self.p.page.saturating_mul(self.p.per_page) {
            let mut e = ApiError::new(
                422,
                "In order to keep the API fast for everyone, pagination is limited for this resource.",
            );
            e.documentation_path = Some("/v3/#pagination");
            return Err(e.into());
        }
        Ok(())
    }

    /// The current page of `items`, recording the collection size.
    pub fn slice<T>(&mut self, items: Vec<T>) -> Vec<T> {
        self.p.collection_size = Some(items.len() as u64);
        items.into_iter().skip(self.p.offset() as usize).take(self.p.per_page as usize).collect()
    }

    pub fn respond<T: Serialize>(&self, cfg: &ApiConfig, uri: &Uri, body: &T) -> Response {
        let mut res = json_response(StatusCode::OK, body);
        let mut links = LinkCollection::new(format!("{}{}", cfg.api_base, uri.path()), uri.query());
        self.p.add_links(&mut links, false);
        if let Some(v) = links.to_header() {
            res.headers_mut().insert(header::LINK, v);
        }
        res
    }
}

/// Parses a JSON object body; an empty body is `{}` as Rack reads it.
pub fn parse_object(body: &[u8]) -> Result<Map<String, Value>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    let v: Value = serde_json::from_slice(body).map_err(|_| ApiError::new(400, "Problems parsing JSON"))?;
    match v {
        Value::Object(m) => Ok(m),
        other => Err(invalid(&format!("For 'links/0/schema', {other} is not an object.")).into()),
    }
}

/// `deliver_schema_validation_error!` (error_dependency.rb:176-182).
pub fn invalid(detail: &str) -> ApiError {
    ApiError::validation(format!("Invalid request.\n\n{detail}"))
}

/// A required string property.
pub fn required_string(data: &Map<String, Value>, key: &str) -> Result<String> {
    match data.get(key) {
        None => Err(invalid(&format!("\"{key}\" wasn't supplied.")).into()),
        Some(Value::String(s)) => Ok(s.clone()),
        Some(other) => Err(invalid(&format!("For 'properties/{key}', {other} is not a string.")).into()),
    }
}

/// `time_param!(key)` (input_dependency.rb:380-401): blank is absent;
/// otherwise ISO 8601, or a 422.
pub fn time_param(q: &HashMap<String, String>, key: &str) -> Result<Option<i64>> {
    let Some(v) = q.get(key).filter(|v| !v.trim().is_empty()) else { return Ok(None) };
    match parse_iso8601(v.trim()) {
        Some(t) if (-30_610_224_000..=253_402_300_799).contains(&t) => Ok(Some(t)),
        Some(_) => Err(ApiError::validation("Time values must be in the range 1000-01-01T00:00:00Z to 9999-12-31T23:59:59Z").into()),
        None => {
            let mut e = ApiError::validation(format!(
                "The {key} parameter needs to be in ISO 8601 format: YYYY-MM-DDTHH:MM:SSZ"
            ));
            e.documentation_path = Some("/v3/#schema");
            Err(e.into())
        }
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `YYYY-MM-DD[THH:MM[:SS[.frac]]][Z|±HH:MM]` to Unix seconds. A missing
/// zone is UTC (the server runs in UTC).
pub fn parse_iso8601(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let t = s.get(r)?;
        if t.bytes().all(|c| c.is_ascii_digit()) { t.parse().ok() } else { None }
    };
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let mut secs = days_from_civil(y, mo, d) * 86_400;
    let mut i = 10;
    if i < b.len() && (b[i] == b'T' || b[i] == b't' || b[i] == b' ') {
        let h = num(i + 1..i + 3)?;
        if b.get(i + 3) != Some(&b':') {
            return None;
        }
        let mi = num(i + 4..i + 6)?;
        i += 6;
        let mut sec = 0;
        if b.get(i) == Some(&b':') {
            sec = num(i + 1..i + 3)?;
            i += 3;
            if b.get(i) == Some(&b'.') {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
        }
        if h > 23 || mi > 59 || sec > 60 {
            return None;
        }
        secs += h * 3600 + mi * 60 + sec;
    }
    match b.get(i) {
        None => {}
        Some(b'Z') | Some(b'z') if i + 1 == b.len() => {}
        Some(&c) if c == b'+' || c == b'-' => {
            let oh = num(i + 1..i + 3)?;
            let om = match b.get(i + 3) {
                Some(b':') => num(i + 4..i + 6)?,
                None => 0,
                _ => num(i + 3..i + 5)?,
            };
            let off = oh * 3600 + om * 60;
            secs += if c == b'+' { -off } else { off };
        }
        _ => return None,
    }
    Some(secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601() {
        assert_eq!(parse_iso8601("2023-11-14T22:13:20Z"), Some(1_700_000_000));
        assert_eq!(parse_iso8601("2023-11-14T23:13:20+01:00"), Some(1_700_000_000));
        assert_eq!(parse_iso8601("2023-11-14"), Some(1_699_920_000));
        assert_eq!(parse_iso8601("yesterday"), None);
        assert_eq!(parse_iso8601("2023-13-01"), None);
    }

    #[test]
    fn ruby_to_i() {
        assert_eq!(int_id("12"), 12);
        assert_eq!(int_id("12abc"), 12);
        assert_eq!(int_id("abc"), 0);
    }
}
