//! The internal wiki audit endpoint (`app/api/internal/wikis.rb`).
//!
//! Legacy exposes no public wiki REST API; wiki pages are edited through the
//! web UI and git. The one route is `POST /internal/wikis/audits`, which
//! requires a valid `Request-HMAC` (`Api::App::HmacDependency`,
//! `GitVault::RequestHmacValidator`).

pub mod hmac;
pub mod memory;

use std::future::Future;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::post;
use axum::Router;
use serde::Serialize;
use serde_json::Value;

use gitvault_api::response::{default_message, json_response};
use gitvault_api::ApiConfig;
use gitvault_wikis::audit::{audit_results, unique_ids, MAX_AUDIT_IDS};
use gitvault_wikis::ports::WikiStore;

/// `Api::App::HmacDependency::REQUEST_HMAC_INVALID`
pub const REQUEST_HMAC_INVALID: &str = "Request-HMAC is not valid.";

/// Verifies a `Request-HMAC` header value.
pub trait RequestHmacVerifier: Send + Sync {
    fn verify(&self, header: &str, now: i64) -> bool;
}

pub trait WikisBackend: Send + Sync + 'static {
    type Store: WikiStore;
    type Hmac: RequestHmacVerifier;

    fn store(&self) -> &Self::Store;
    fn hmac(&self) -> &Self::Hmac;
    fn config(&self) -> &ApiConfig;
    /// Unix seconds.
    fn now(&self) -> i64;
}

pub fn routes<B: WikisBackend>() -> Router<Arc<B>> {
    // operation_id: internal
    Router::new().route("/internal/wikis/audits", post(audit::<B>))
}

/// `deliver_error!`: message, documentation_url, status.
#[derive(Serialize)]
struct ErrorBody<'a> {
    message: &'a str,
    documentation_url: String,
    status: String,
}

fn error(cfg: &ApiConfig, status: u16, message: &str) -> Response {
    let body = ErrorBody { message, documentation_url: format!("{}/rest", cfg.docs_base), status: status.to_string() };
    json_response(StatusCode::from_u16(status).expect("valid status"), &body)
}

#[derive(Serialize)]
struct AuditResult {
    repository_id: u64,
    result: &'static str,
}

#[derive(Serialize)]
struct AuditBody {
    results: Vec<AuditResult>,
}

fn inspect(v: &Value) -> String {
    match v {
        Value::Null => "nil".into(),
        other => other.to_string(),
    }
}

/// `receive_with_schema("wiki-audit", "create")`: the `json_schema` gem's
/// messages for the link schema (`required: [repository_ids]`, an array of
/// integers through `#/definitions/repository_ids`).
fn repository_ids(raw: &[u8]) -> Result<Vec<u64>, (u16, String)> {
    let invalid = |m: String| (422, format!("Invalid request.\n\n{m}"));
    let v: Value = if raw.iter().all(u8::is_ascii_whitespace) {
        Value::Null
    } else {
        serde_json::from_slice(raw).map_err(|_| (400, "Problems parsing JSON".to_string()))?
    };
    let Value::Object(m) = &v else {
        return Err(invalid(format!("For 'links/0/schema', {} is not an object.", inspect(&v))));
    };
    let Some(ids) = m.get("repository_ids") else {
        return Err(invalid("\"repository_ids\" wasn't supplied.".into()));
    };
    let Value::Array(items) = ids else {
        return Err(invalid(format!("For 'properties/repository_ids', {} is not an array.", inspect(ids))));
    };
    let mut errs = Vec::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item.as_u64() {
            Some(n) => out.push(n),
            // Negative integers are integers to the schema; no repository has one.
            None if item.as_i64().is_some() => {}
            None => errs.push(format!("For 'definitions/repository_ids/items', {} is not an integer.", inspect(item))),
        }
    }
    if errs.is_empty() {
        Ok(out)
    } else {
        Err(invalid(errs.join("\n")))
    }
}

async fn run<B: WikisBackend>(b: &B, f: impl Future<Output = Result<Response, (u16, String)>>) -> Response {
    match f.await {
        Ok(r) => r,
        Err((status, message)) => error(b.config(), status, &message),
    }
}

/// `POST /internal/wikis/audits`
pub async fn audit<B: WikisBackend>(State(b): State<Arc<B>>, h: HeaderMap, raw: Bytes) -> Response {
    run(&*b, async {
        // verify_request_hmac: required for this API, so a missing header fails too.
        let header = h.get("request-hmac").and_then(|v| v.to_str().ok()).unwrap_or("");
        if header.trim().is_empty() || !b.hmac().verify(header, b.now()) {
            return Err((403, REQUEST_HMAC_INVALID.to_string()));
        }
        let ids = repository_ids(&raw)?;
        let ids = unique_ids(&ids);
        if ids.len() > MAX_AUDIT_IDS {
            return Err((422, gitvault_wikis::audit::too_many_ids_message()));
        }
        let rows = b.store().audit(&ids).await.map_err(|_| (500, default_message(500).to_string()))?;
        let results = audit_results(&ids, &rows)
            .into_iter()
            .map(|(repository_id, s)| AuditResult { repository_id, result: s.as_str() })
            .collect();
        Ok(json_response(StatusCode::OK, &AuditBody { results }))
    })
    .await
}
