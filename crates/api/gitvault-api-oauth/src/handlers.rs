//! Request handlers. Each cites its legacy route.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use serde_json::{Map, Value};

use gitvault_api::response::ApiError;
use gitvault_oauth::redirect::to_query;
use gitvault_oauth::{
    AuthorizeDecision, AuthorizeMethod, AuthorizeParams, OAuthAccess, OAuthClient, ScopedTokenError, TokenOutcome,
    TokenParams,
};

use crate::body::{json_text, negotiate, oauth_access_hash, token_response, Obj};
use crate::OAuthBackend;

type Params = HashMap<String, Value>;

fn parse_query(raw: Option<&str>) -> Params {
    form_urlencoded::parse(raw.unwrap_or("").as_bytes()).map(|(k, v)| (k.into_owned(), Value::from(v.into_owned()))).collect()
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| c.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json"))
}

fn is_form(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|c| c.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/x-www-form-urlencoded"))
}

/// Rails `params`: query merged with a form body (body wins), then
/// `parse_json_params` adds JSON keys that are not already present
/// (application_controller/json_dependency.rb:28-33). `Err` is the
/// `head :bad_request` of `try_parse_json_params`.
fn request_params(headers: &HeaderMap, raw_q: Option<&str>, body: &[u8]) -> Result<Params, ()> {
    let mut p = parse_query(raw_q);
    if is_form(headers) {
        for (k, v) in form_urlencoded::parse(body) {
            p.insert(k.into_owned(), Value::from(v.into_owned()));
        }
    } else if is_json(headers) && !body.is_empty() {
        let data: Value = serde_json::from_slice(body).map_err(|_| ())?;
        if let Value::Object(m) = data {
            for (k, v) in m {
                p.entry(k).or_insert(v);
            }
        }
    }
    Ok(p)
}

/// `params[k].to_s`-like string view; `None` if absent.
fn get(p: &Params, k: &str) -> Option<String> {
    p.get(k).map(|v| match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    })
}

/// `Rack::Auth::Basic::Request#credentials`, when the header is Basic.
fn basic(headers: &HeaderMap) -> Option<(String, String)> {
    let auth = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, rest) = auth.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let decoded = base64::engine::general_purpose::STANDARD.decode(rest.trim()).ok()?;
    let s = String::from_utf8_lossy(&decoded).into_owned();
    let (l, pw) = s.split_once(':').unwrap_or((&s, ""));
    Some((l.to_owned(), pw.to_owned()))
}

fn plain(status: StatusCode, text: &'static str) -> Response {
    let mut r = (status, text).into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
    r
}

fn redirect(location: &str) -> Response {
    let mut r = StatusCode::FOUND.into_response();
    if let Ok(v) = HeaderValue::from_str(location) {
        r.headers_mut().insert(header::LOCATION, v);
    }
    r
}

fn server_error() -> Response {
    StatusCode::SERVICE_UNAVAILABLE.into_response()
}

// ----- /login/oauth/authorize ------------------------------------------

fn authorize_params(p: &Params) -> AuthorizeParams {
    AuthorizeParams {
        client_id: get(p, "client_id"),
        redirect_uri: get(p, "redirect_uri"),
        scope: get(p, "scope"),
        state: get(p, "state"),
        code_challenge: get(p, "code_challenge"),
        code_challenge_method: get(p, "code_challenge_method"),
        login: get(p, "login"),
        prompt: get(p, "prompt"),
        authorize: get(p, "authorize"),
        redirect_uri_specified: get(p, "redirect_uri_specified").is_some_and(|v| !v.is_empty()),
    }
}

/// The decision as an HTTP response. Redirects are 302 (the meta-refresh
/// variant for same-origin referrers is not reproduced); the consent page
/// and the invalid redirect URI page are JSON decision bodies with status
/// 200, as the legacy pages are.
pub async fn authorize<B: OAuthBackend>(b: &B, headers: &HeaderMap, raw_q: Option<&str>, body: &[u8], method: AuthorizeMethod) -> Response {
    let Ok(p) = request_params(headers, raw_q, body) else { return StatusCode::BAD_REQUEST.into_response() };
    // The consent form carries the session's CSRF token (form field, or the
    // header for script submissions); the consent page needs none.
    let csrf = match method {
        AuthorizeMethod::Get => None,
        AuthorizeMethod::Post => Some(
            get(&p, "authenticity_token")
                .or_else(|| headers.get("scoped-csrf-token").and_then(|v| v.to_str().ok()).map(str::to_owned))
                .unwrap_or_default(),
        ),
    };
    let user = b.session_user(headers, csrf.as_deref()).await;
    let decision = match b.service().authorize(&authorize_params(&p), user, method) {
        Ok(d) => d,
        Err(_) => return server_error(),
    };
    match decision {
        AuthorizeDecision::LoginRequired => {
            // access_denied → login_path(return_to:, client_id:) (oauth_controller.rb:409-427).
            let mut return_to = "/login/oauth/authorize".to_owned();
            if let Some(q) = raw_q.filter(|q| !q.is_empty()) {
                return_to.push('?');
                return_to.push_str(q);
            }
            let mut pairs = vec![("return_to", return_to)];
            if let Some(c) = get(&p, "client_id") {
                pairs.push(("client_id", c));
            }
            redirect(&format!("/login?{}", to_query(&pairs)))
        }
        AuthorizeDecision::NotFound => plain(StatusCode::NOT_FOUND, "Not Found"),
        AuthorizeDecision::Forbidden(m) => plain(StatusCode::FORBIDDEN, m),
        AuthorizeDecision::BadRequest(m) => plain(StatusCode::BAD_REQUEST, m),
        AuthorizeDecision::Redirect { location, .. } => redirect(&location),
        AuthorizeDecision::InvalidRedirectUri { fragment } => json_text(
            StatusCode::OK,
            Obj::default()
                .put("decision", "invalid_redirect_uri")
                .put("rejection_reason", if fragment { Value::from("fragment_present") } else { Value::Null })
                .text(),
        ),
        AuthorizeDecision::Consent(c) => json_text(
            StatusCode::OK,
            Obj::default()
                .put("decision", "consent")
                .put("client_id", c.client_id)
                .put("app_name", c.app_name)
                .put("github_app", c.github_app)
                .put("scopes", c.scopes)
                .put("authorized_scopes", c.authorized_scopes.map(Value::from).unwrap_or(Value::Null))
                .put("redirect_uri", c.redirect_uri)
                .put("redirect_uri_specified", c.redirect_uri_specified)
                .put("state", c.state)
                .put("rate_limited", c.rate_limited)
                .put("app_url", c.app_url)
                .put("owner_login", c.owner_login.map(Value::from).unwrap_or(Value::Null))
                .put("user_login", c.user_login.map(Value::from).unwrap_or(Value::Null))
                .text(),
        ),
    }
}

pub async fn authorize_get<B: OAuthBackend>(State(b): State<Arc<B>>, RawQuery(q): RawQuery, headers: HeaderMap) -> Response {
    authorize(&*b, &headers, q.as_deref(), &[], AuthorizeMethod::Get).await
}

pub async fn authorize_post<B: OAuthBackend>(
    State(b): State<Arc<B>>,
    RawQuery(q): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    authorize(&*b, &headers, q.as_deref(), &body, AuthorizeMethod::Post).await
}

// ----- token endpoints --------------------------------------------------

fn outcome(o: Result<TokenOutcome, gitvault_core::StorageError>, headers: &HeaderMap) -> Response {
    match o {
        Ok(TokenOutcome::Body { status, body }) => token_response(status, &body, negotiate(headers)),
        Ok(TokenOutcome::NotFound) => plain(StatusCode::NOT_FOUND, "Not Found"),
        Ok(TokenOutcome::RateLimited) => plain(StatusCode::TOO_MANY_REQUESTS, "Too Many Requests"),
        Err(_) => server_error(),
    }
}

fn client_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

/// `POST|GET /login/oauth/access_token` (access_tokens_controller.rb:55-116).
pub async fn access_token<B: OAuthBackend>(
    State(b): State<Arc<B>>,
    RawQuery(q): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Ok(p) = request_params(&headers, q.as_deref(), &body) else { return StatusCode::BAD_REQUEST.into_response() };
    let creds = basic(&headers);
    let params = TokenParams {
        grant_type: get(&p, "grant_type"),
        // `client_id`: params, else Basic (oauth_application_authentication.rb:34-48).
        client_id: get(&p, "client_id").or_else(|| creds.as_ref().map(|c| c.0.clone())),
        client_secret: get(&p, "client_secret").or_else(|| creds.as_ref().map(|c| c.1.clone())),
        code: get(&p, "code"),
        redirect_uri: get(&p, "redirect_uri"),
        code_verifier: get(&p, "code_verifier"),
        refresh_token: get(&p, "refresh_token"),
        device_code: get(&p, "device_code"),
        subject_token_present: p.contains_key("subject_token") || p.contains_key("subject_token_type"),
    };
    outcome(b.service().exchange(&params, &client_ip(&headers)), &headers)
}

/// `POST /login/device/code` (oauth_controller.rb:251-261).
pub async fn device_code<B: OAuthBackend>(
    State(b): State<Arc<B>>,
    RawQuery(q): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Ok(p) = request_params(&headers, q.as_deref(), &body) else { return StatusCode::BAD_REQUEST.into_response() };
    let client_id = get(&p, "client_id").or_else(|| basic(&headers).map(|c| c.0));
    let scope = get(&p, "scope");
    outcome(b.service().device_code(client_id.as_deref(), scope.as_deref(), &client_ip(&headers)), &headers)
}

// ----- application token API --------------------------------------------

type R = Result<Response, ApiError>;

fn finish<B: OAuthBackend>(b: &B, r: R) -> Response {
    r.unwrap_or_else(|e| e.render(b.api_config()))
}

fn store_err(_: gitvault_core::StorageError) -> ApiError {
    ApiError::status(503)
}

/// `attempt_login` (applications.rb:17-22): Basic credentials are required
/// (404 without), and must be a client id and one of its secrets (401).
fn current_app<B: OAuthBackend>(b: &B, headers: &HeaderMap) -> Result<OAuthClient, ApiError> {
    let Some((login, password)) = basic(headers).filter(|(l, p)| !l.is_empty() && !p.is_empty()) else {
        return Err(ApiError::not_found());
    };
    b.service()
        .authenticate_client(&login, &password)
        .map_err(store_err)?
        .ok_or_else(|| ApiError::new(401, "Bad credentials"))
}

/// `receive_with_schema`: a JSON object with a string `access_token`.
fn receive(body: &[u8]) -> Result<Map<String, Value>, ApiError> {
    let v: Value = serde_json::from_slice(if body.is_empty() { b"{}" } else { body })
        .map_err(|_| ApiError::new(400, "Problems parsing JSON"))?;
    let Value::Object(m) = v else { return Err(ApiError::new(400, "Problems parsing JSON")) };
    match m.get("access_token") {
        None => Err(ApiError::validation("Invalid request.\n\n\"access_token\" wasn't supplied.")),
        Some(Value::String(_)) => Ok(m),
        Some(other) => Err(ApiError::validation(format!("Invalid request.\n\nFor 'properties/access_token', {other} is not a string."))),
    }
}

/// `ensure_oauth_creds_match_request!`: the path client id is the
/// authenticated app's (constant-time, case-sensitive), else 404.
fn ensure_match(client: &OAuthClient, path_client_id: &str) -> Result<(), ApiError> {
    if gitvault_auth::ct_eq(path_client_id.as_bytes(), client.client_id.as_bytes()) {
        Ok(())
    } else {
        Err(ApiError::not_found())
    }
}

/// `find_token_for_oauth_app_from_body`.
fn find_token<B: OAuthBackend>(b: &B, client: &OAuthClient, data: &Map<String, Value>) -> Result<OAuthAccess, ApiError> {
    b.service()
        .find_active_token(client, data.get("access_token").and_then(Value::as_str))
        .map_err(store_err)?
        .ok_or_else(ApiError::not_found)
}

fn access_response<B: OAuthBackend>(b: &B, access: &OAuthAccess, client: &OAuthClient, token: &str, installation: Option<Value>) -> Response {
    json_text(
        StatusCode::OK,
        oauth_access_hash(b.api_config(), access, client, token, b.user_json(access.user_id), installation),
    )
}

/// `POST /applications/{client_id}/token` (applications.rb:43-52).
pub async fn check_token<B: OAuthBackend>(State(b): State<Arc<B>>, Path(cid): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    let r = (|| {
        let client = current_app(&*b, &headers)?;
        let data = receive(&body)?;
        ensure_match(&client, &cid)?;
        let access = find_token(&*b, &client, &data)?;
        let token = data.get("access_token").and_then(Value::as_str).unwrap_or_default();
        Ok(access_response(&*b, &access, &client, token, None))
    })();
    finish(&*b, r)
}

/// `PATCH /applications/{client_id}/token` (applications.rb:75-87).
pub async fn reset_token<B: OAuthBackend>(State(b): State<Arc<B>>, Path(cid): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    let r = (|| {
        let client = current_app(&*b, &headers)?;
        let data = receive(&body)?;
        ensure_match(&client, &cid)?;
        let access = find_token(&*b, &client, &data)?;
        let (token, access) = b.service().reset_token(&client, access).map_err(store_err)?;
        Ok(access_response(&*b, &access, &client, &token, None))
    })();
    finish(&*b, r)
}

/// `DELETE /applications/{client_id}/token` (applications.rb:99-109).
pub async fn delete_token<B: OAuthBackend>(State(b): State<Arc<B>>, Path(cid): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    let r = (|| {
        let client = current_app(&*b, &headers)?;
        let data = receive(&body)?;
        ensure_match(&client, &cid)?;
        let access = find_token(&*b, &client, &data)?;
        b.service().destroy_access(&access).map_err(store_err)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })();
    finish(&*b, r)
}

/// `DELETE /applications/{client_id}/grant` (applications.rb:121-132).
pub async fn delete_grant<B: OAuthBackend>(State(b): State<Arc<B>>, Path(cid): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    let r = (|| {
        let client = current_app(&*b, &headers)?;
        let data = receive(&body)?;
        ensure_match(&client, &cid)?;
        let access = find_token(&*b, &client, &data)?;
        b.service().destroy_authorization(access.authorization_id).map_err(store_err)?;
        Ok(StatusCode::NO_CONTENT.into_response())
    })();
    finish(&*b, r)
}

fn u64_list(v: Option<&Value>) -> Option<Vec<u64>> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).collect())
}

/// `POST /applications/{client_id}/token/scoped` (applications.rb:134-184).
pub async fn scoped_token<B: OAuthBackend>(State(b): State<Arc<B>>, Path(cid): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    let r = (|| {
        let client = current_app(&*b, &headers)?;
        let data = receive(&body)?;
        if !client.is_github_app() {
            return Err(ApiError::validation("This endpoint is only available for GitVault Apps"));
        }
        ensure_match(&client, &cid)?;
        let access = find_token(&*b, &client, &data)?;
        let target = if data.contains_key("target_id") {
            b.find_target(data.get("target_id").and_then(Value::as_u64), None)
        } else {
            b.find_target(None, data.get("target").and_then(Value::as_str))
        };
        let target = target.ok_or_else(ApiError::not_found)?;
        let repository_ids = if data.contains_key("repository_ids") {
            u64_list(data.get("repository_ids"))
        } else if let Some(names) = data.get("repositories").and_then(Value::as_array) {
            let names: Vec<String> = names.iter().filter_map(|n| n.as_str().map(str::to_owned)).collect();
            Some(b.repository_ids_by_name(target, &names))
        } else {
            None
        };
        // grant_scoped_access_from checks the access first (provider.rb:160-162).
        if access.installation_id.is_some() {
            return Err(ApiError::new(401, ScopedTokenError::InvalidToken.description()));
        }
        let installation = b
            .create_scoped_installation(&client, access.user_id, target, data.get("permissions").and_then(Value::as_object), repository_ids.as_deref())
            .map_err(|m| ApiError::new(403, m))?;
        match b.service().scoped_token(&client, &access, installation.id).map_err(store_err)? {
            Ok(m) => Ok(access_response(&*b, &m.access, &client, &m.token, Some(installation.json))),
            Err(ScopedTokenError::InvalidToken) => Err(ApiError::new(401, ScopedTokenError::InvalidToken.description())),
            Err(e) => Err(ApiError::new(500, e.description())),
        }
    })();
    finish(&*b, r)
}

/// `DELETE /applications/{client_id}/tokens` (applications.rb:55-63).
pub async fn delete_all_tokens<B: OAuthBackend>(State(b): State<Arc<B>>, Path(cid): Path<String>, headers: HeaderMap) -> Response {
    let r = (|| {
        let client = current_app(&*b, &headers)?;
        ensure_match(&client, &cid)?;
        if client.gitvault_owned {
            return Err(ApiError::new(403, "Forbidden"));
        }
        Err(ApiError::new(410, "Gone via the API. You can still revoke all tokens via the settings page for this application."))
    })();
    finish(&*b, r)
}

/// The removed token-in-path endpoints: 404 after client authentication.
pub async fn removed<B: OAuthBackend>(State(b): State<Arc<B>>, headers: HeaderMap) -> Response {
    let r = current_app(&*b, &headers).and_then(|_| Err(ApiError::not_found()));
    finish(&*b, r)
}
