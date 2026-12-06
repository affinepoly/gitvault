//! Steps shared by the write endpoints: errors in the legacy shape, request
//! bodies, git actors, path rules, the workflow-file pre-check and the ref
//! write service.

use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::Serialize;
use serde_json::{Map, Value};

use gitvault_api::git_objects::serial::Urls;
use gitvault_api::response::{default_message, json_response, ApiError};
use gitvault_api::shared::request::{self, Authed};
use gitvault_api::{ApiConfig, Backend};
use gitvault_core::auth::{Action, Authorizer, Decision, Principal};
use gitvault_core::error::GitError;
use gitvault_core::memory::FailClosedStatusChecks;
use gitvault_core::ports::{RefReader, RepoInfo};
use gitvault_core::refs::Oid;
use gitvault_core::service::{UpdateRefService, WORKFLOW_DIRS};
use gitvault_git_write::Ident;

use crate::{ContentsBackend, GitIdentity};

// ---------------------------------------------------------------- errors

/// `deliver_error!`: `message`, optional `errors`, `documentation_url`,
/// `status` (`error_dependency.rb:62`), in that order.
#[derive(Debug, Clone)]
pub struct Fail {
    pub status: u16,
    pub message: String,
    pub errors: Option<Value>,
    pub doc: Option<String>,
}

pub type Result<T> = std::result::Result<T, Fail>;

impl Fail {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self { status, message: message.into(), errors: None, doc: None }
    }
    pub fn status(status: u16) -> Self {
        Self::new(status, default_message(status))
    }
    pub fn not_found() -> Self {
        Self::status(404)
    }
    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(422, message)
    }
    pub fn doc(mut self, d: impl Into<String>) -> Self {
        self.doc = Some(d.into());
        self
    }
    pub fn errors(mut self, e: Value) -> Self {
        self.errors = Some(e);
        self
    }
    pub fn git(e: GitError) -> Self {
        match e {
            GitError::RepoNotFound => Self::not_found(),
            GitError::Unreachable | GitError::Locked => Self::status(503),
            _ => Self::status(500),
        }
    }
    pub fn render(&self, cfg: &ApiConfig) -> Response {
        #[derive(Serialize)]
        struct Body<'a> {
            message: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            errors: Option<&'a Value>,
            documentation_url: String,
            status: String,
        }
        let doc = self.doc.as_deref().unwrap_or("/rest");
        let documentation_url = if doc.starts_with("http") { doc.to_owned() } else { format!("{}{doc}", cfg.docs_base) };
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        json_response(
            status,
            &Body { message: &self.message, errors: self.errors.as_ref(), documentation_url, status: self.status.to_string() },
        )
    }
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Self { status: e.status.as_u16(), message: e.message, errors: None, doc: e.documentation_path.map(str::to_owned) }
    }
}

impl From<GitError> for Fail {
    fn from(e: GitError) -> Self {
        Fail::git(e)
    }
}

pub async fn respond(cfg: &ApiConfig, work: impl std::future::Future<Output = Result<Response>>) -> Response {
    match work.await {
        Ok(r) => r,
        Err(e) => e.render(cfg),
    }
}

/// One `api_error(resource, field, code)` entry.
pub fn api_error(resource: &str, field: &str, code: &str) -> Value {
    serde_json::json!({ "resource": resource, "field": field, "code": code })
}

// ---------------------------------------------------------------- request steps

pub fn principal<B: Backend>(b: &B, auth: &Authed, headers: &HeaderMap) -> Result<Principal> {
    Ok(request::principal(auth, b.authn(), headers)?)
}

/// `find_repo!` + `control_access` for a write action. The legacy actions
/// (`:update_file`, `:delete_file`, `:create_blob`, `:create_tree`,
/// `:create_commit`, `:create_tag`, `:merge_branch`) map to `WriteRef`
/// until the core has finer actions. Hidden or denied is a 404.
pub async fn writable_repo<B: Backend>(b: &B, p: &Principal, id: &str) -> Result<RepoInfo> {
    Ok(request::repo_for(b, p, id, Action::WriteRef).await?)
}

/// `ensure_repo_content!`.
pub async fn ensure_content<B: Backend>(b: &B, repo: &RepoInfo) -> Result<()> {
    if b.refs().list_refs(repo.id, "").await?.is_empty() {
        return Err(Fail::new(409, "Git Repository is empty."));
    }
    Ok(())
}

/// `ensure_repo_writable!` (archived, then locked). Migration locks and size
/// quotas are not modelled.
pub fn ensure_writable(repo: &RepoInfo) -> Result<()> {
    if repo.archived {
        return Err(Fail::new(403, "Repository was archived so is read-only."));
    }
    if repo.locked {
        return Err(Fail::new(403, "Repository has been locked."));
    }
    Ok(())
}

pub fn urls<B: ContentsBackend>(b: &B, repo: &RepoInfo) -> Urls {
    Urls {
        api: b.config().api_base.clone(),
        web: b.web_base(),
        raw: b.raw_base(),
        repo_path: format!("{}/{}", repo.owner_login, repo.name),
        repo_id: repo.id,
    }
}

// ---------------------------------------------------------------- bodies

/// `receive(Hash)`: unparsable JSON is a 400; anything but an object is a 422.
/// An empty body is `{}` when `required` is false.
pub fn parse_object(body: &Bytes, required: bool) -> Result<Map<String, Value>> {
    if body.iter().all(u8::is_ascii_whitespace) && !required {
        return Ok(Map::new());
    }
    let value: Value = serde_json::from_slice(body).map_err(|_| Fail::new(400, "Problems parsing JSON"))?;
    match value {
        Value::Object(m) => Ok(m),
        _ => Err(invalid_request("Request body must be a JSON object.")),
    }
}

/// `deliver_schema_validation_error!`.
pub fn invalid_request(detail: &str) -> Fail {
    Fail::validation(format!("Invalid request.\n\n{detail}"))
}

/// A required string member, in the schema validator's words.
pub fn required_string(data: &Map<String, Value>, key: &str) -> Result<String> {
    match data.get(key) {
        Some(Value::String(s)) => Ok(s.clone()),
        None | Some(Value::Null) => Err(invalid_request(&format!("\"{key}\" wasn't supplied."))),
        Some(_) => Err(invalid_request(&format!("\"{key}\" must be a string."))),
    }
}

/// An optional string member; a present non-string is a schema error.
pub fn optional_string(data: &Map<String, Value>, key: &str) -> Result<Option<String>> {
    match data.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(invalid_request(&format!("\"{key}\" must be a string."))),
    }
}

/// `sha_param!(key, data)`: a full object id.
pub fn sha_param(data: &Map<String, Value>, key: &str) -> Result<Oid> {
    let message = format!("The {key} parameter must be exactly 40 characters and contain only [0-9a-f].");
    let raw = data.get(key).and_then(Value::as_str).unwrap_or_default();
    if raw.len() != 40 {
        return Err(Fail::validation(message));
    }
    Oid::new(raw).ok_or_else(|| Fail::validation(message))
}

// ---------------------------------------------------------------- paths

/// `GitVault::GitFile.validate_path` (`lib/github/git_file.rb:54`).
pub fn validate_path(path: &str) -> Option<&'static str> {
    if path.trim().is_empty() {
        return Some("cannot be blank");
    }
    if path.starts_with('/') {
        return Some("cannot start with a slash");
    }
    if path.ends_with('/') {
        return Some("cannot end with a slash");
    }
    if !path.split('/').all(valid_component) {
        return Some("contains a malformed path component");
    }
    None
}

/// `GitFile.validate_component`: no empty, `.`, `..` or `.git` (any case,
/// HFS+ ignorable code points removed, NTFS `.git`/`GIT~1` prefixes
/// followed by a backslash or only dots and spaces).
fn valid_component(comp: &str) -> bool {
    const IGNORED: &[u32] =
        &[0x200c, 0x200d, 0x200e, 0x200f, 0x202a, 0x202b, 0x202c, 0x202d, 0x202e, 0x206a, 0x206b, 0x206c, 0x206d, 0x206e, 0x206f, 0xfeff];
    if comp.is_empty() {
        return false;
    }
    let lower = comp.to_lowercase();
    if matches!(lower.as_str(), ".git" | "." | "..") {
        return false;
    }
    if !comp.is_ascii() {
        let folded: String = lower.chars().filter(|c| !IGNORED.contains(&(*c as u32))).collect();
        if folded == ".git" {
            return false;
        }
    }
    let prefixed = |p: &str| comp.get(..p.len()).is_some_and(|head| head.eq_ignore_ascii_case(p));
    let rest = if prefixed(".git") {
        Some(&comp[4..])
    } else if prefixed("git~1") {
        Some(&comp[5..])
    } else {
        None
    };
    if let Some(rest) = rest {
        if rest.starts_with('\\') || rest.chars().all(|c| c == ' ' || c == '.') {
            return false;
        }
    }
    true
}

// ---------------------------------------------------------------- actors

/// `git_actor!(body, key:, default_time:)` (`git_actor_helpers.rb:16`): the
/// `name`, `email` and optional ISO 8601 `date` of `data[key]`. Invalid
/// actors are a 422 with the `GitActor` validation errors.
pub fn git_actor(data: &Map<String, Value>, key: &str, default_time: (i64, String)) -> Result<Ident> {
    let obj = data.get(key).and_then(Value::as_object);
    let field = |f: &str| obj.and_then(|o| o.get(f)).and_then(Value::as_str).unwrap_or("").to_owned();
    let (name, email) = (field("name"), field("email"));
    let mut errors = Vec::new();
    for (attr, value) in [("name", &name), ("email", &email)] {
        if value.trim().is_empty() {
            errors.push(serde_json::json!({ "resource": key, "code": "missing_field", "field": attr }));
        }
    }
    for (attr, value) in [("name", &name), ("email", &email)] {
        if value.contains('\n') {
            errors.push(custom(key, attr, "can't contain a newline character"));
        }
    }
    for (attr, value) in [("name", &name), ("email", &email)] {
        if value.contains('<') || value.contains('>') {
            errors.push(custom(key, attr, "can't contain '<' or '>'"));
        }
    }
    let (time, tz) = match obj.and_then(|o| o.get("date")).and_then(Value::as_str) {
        None => default_time,
        Some(d) => match parse_iso8601(d) {
            Some(t) => t,
            None => {
                errors.push(serde_json::json!({ "resource": key, "code": "invalid", "field": "date" }));
                (0, String::new())
            }
        },
    };
    if !errors.is_empty() {
        return Err(Fail::status(422).errors(Value::Array(errors)));
    }
    Ok(Ident { name, email, time, tz })
}

fn custom(resource: &str, attr: &str, message: &str) -> Value {
    serde_json::json!({ "resource": resource, "code": "custom", "field": attr, "message": format!("{attr} {message}") })
}

pub fn ident(who: GitIdentity, time: (i64, String)) -> Ident {
    Ident { name: who.name, email: who.email, time: time.0, tz: time.1 }
}

pub fn now<B: ContentsBackend>(b: &B) -> (i64, String) {
    (b.now(), "+0000".to_owned())
}

/// ISO 8601 date-time: `YYYY-MM-DDTHH:MM:SS[.frac](Z|+HH:MM|+HHMM)`, or with
/// no zone (UTC). Returns epoch seconds and a git offset such as `+0100`.
pub fn parse_iso8601(s: &str) -> Option<(i64, String)> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let t = s.get(r)?;
        t.bytes().all(|c| c.is_ascii_digit()).then(|| t.parse().ok())?
    };
    let (y, mo, d, h, mi, se) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let mut rest = &s[19..];
    if let Some(r) = rest.strip_prefix('.') {
        let digits = r.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &r[digits..];
    }
    let offset_min: i64 = match rest {
        "" | "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let z = rest[1..].replace(':', "");
            if z.len() != 4 || !z.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let (zh, zm): (i64, i64) = (z[..2].parse().ok()?, z[2..].parse().ok()?);
            if zh > 23 || zm > 59 {
                return None;
            }
            sign * (zh * 60 + zm)
        }
    };
    let days = days_from_civil(y, mo, d);
    let local = days * 86_400 + h * 3600 + mi * 60 + se;
    let secs = local - offset_min * 60;
    let sign = if offset_min < 0 { '-' } else { '+' };
    let a = offset_min.abs();
    Some((secs, format!("{sign}{:02}{:02}", a / 60, a % 60)))
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

// ---------------------------------------------------------------- workflow files

/// `ensure_file_writable!` (`repository_contents_dependency.rb:20`):
/// `control_access :write_file` with the file's path and blob id. A
/// credential without `workflow` scope / `workflows: write` may not write a
/// file under the workflow directories unless that exact blob already sits at
/// that path on a branch (`files_missing_from_branches`). Sessions are not
/// checked. Denied is a 403 with the credential's forbidden message.
pub async fn ensure_file_writable<B: Backend>(b: &B, p: &Principal, repo: &RepoInfo, path: &str, oid: &Oid) -> Result<()> {
    let Some(grant) = p.grant() else { return Ok(()) };
    if !is_workflow_file(path) || b.authz().decide(p, Action::WriteWorkflowRef, repo.id) == Decision::Allow {
        return Ok(());
    }
    for branch in b.refs().list_refs(repo.id, "refs/heads/").await? {
        if b.refs().blob_at(repo.id, &branch.oid, path).await?.as_ref() == Some(oid) {
            return Ok(());
        }
    }
    Err(Fail::new(403, grant.kind().forbidden_message()))
}

/// `WorkflowUpdatesPolicy::FileUpdate#workflow_file?`: a path under one of
/// the workflow directories.
pub fn is_workflow_file(path: &str) -> bool {
    WORKFLOW_DIRS.iter().any(|d| path.starts_with(d))
}

// ---------------------------------------------------------------- ref writes

/// The one ref write path. Required status checks fail closed until the API
/// backend has a status check oracle (see the workspace README).
/// [`UpdateRefService`] over a backend's adapters.
pub type Service<'a, B> = UpdateRefService<
    'a,
    <B as Backend>::Refs,
    <B as Backend>::Tx,
    <B as Backend>::Reconcile,
    <B as Backend>::Authz,
    <B as Backend>::Protections,
    <B as Backend>::Hooks,
    <B as Backend>::Rulesets,
    FailClosedStatusChecks,
>;

pub fn service<B: Backend>(b: &B) -> Service<'_, B> {
    UpdateRefService {
        refs: b.refs(),
        tx: b.tx(),
        reconcile: b.reconcile(),
        authz: b.authz(),
        protections: b.protections(),
        hooks: b.hooks(),
        rulesets: b.rulesets(),
        status_checks: &FailClosedStatusChecks,
    }
}

pub const ZERO_OID: &str = "0000000000000000000000000000000000000000";

pub fn zero_oid() -> Oid {
    Oid::new(ZERO_OID).expect("zero oid is valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_follow_git_file_rules() {
        assert_eq!(validate_path(""), Some("cannot be blank"));
        assert_eq!(validate_path("/a"), Some("cannot start with a slash"));
        assert_eq!(validate_path("a/"), Some("cannot end with a slash"));
        for bad in ["a//b", ".git/x", "x/.GIT", "..", "a/./b", ".git\\x", "GIT~1", ".git. ", "\u{200c}.git"] {
            assert_eq!(validate_path(bad), Some("contains a malformed path component"), "{bad}");
        }
        for ok in ["a", "dir/a.txt", ".gitignore", ".github/x", "git~2"] {
            assert_eq!(validate_path(ok), None, "{ok}");
        }
    }

    #[test]
    fn iso8601_dates() {
        assert_eq!(parse_iso8601("2023-11-14T22:13:20Z"), Some((1_700_000_000, "+0000".into())));
        assert_eq!(parse_iso8601("2023-11-14T23:13:20+01:00"), Some((1_700_000_000, "+0100".into())));
        assert_eq!(parse_iso8601("2023-11-14T21:13:20.5-0100"), Some((1_700_000_000, "-0100".into())));
        assert_eq!(parse_iso8601("yesterday"), None);
        assert_eq!(parse_iso8601("2023-13-14T21:13:20Z"), None);
    }
}
