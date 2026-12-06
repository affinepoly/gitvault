//! The Git LFS file locking API.
//!
//! Legacy GitVault has no locking endpoints (the separate lfs-server served
//! them), so this follows the Git LFS locking API specification
//! (`docs/api/locking.md` in git-lfs): create, list, verify and unlock, with
//! `{"lock": {id, path, locked_at, owner: {name}}}` bodies, `409` with the
//! existing lock for a taken path, and `force` unlocking for
//! administrators. Access uses the batch rules: reading locks needs read
//! access, everything else push access.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use serde::Serialize;
use serde_json::{Map, Value};

use gitvault_api::shared::time::xmlschema;
use gitvault_core::auth::{Action, Authorizer, Decision};

use crate::handlers::{control_access, lfs_json, login, run, Access, LfsError, Rule, R};
use crate::store::{Lock, LockStore};
use crate::LfsBackend;

pub const NEED_PUSH_CREATE: &str = "You must have push access to create a lock";
pub const NEED_PUSH_VERIFY: &str = "You must have push access to verify locks";
pub const NEED_PUSH_DELETE: &str = "You must have push access to delete locks";
pub const NOT_OWNER: &str = "You can only delete your own locks unless you force it";
pub const NEED_ADMIN_FORCE: &str = "You must have admin access to force delete a lock";
pub const ALREADY_LOCKED: &str = "already created lock";
/// Page size default and maximum.
pub const DEFAULT_LIMIT: usize = 100;

#[derive(Serialize)]
pub struct Owner {
    pub name: String,
}

#[derive(Serialize)]
pub struct LockBody {
    pub id: String,
    pub path: String,
    pub locked_at: String,
    pub owner: Owner,
}

async fn lock_body<B: LfsBackend>(b: &B, l: &Lock) -> LockBody {
    LockBody {
        id: l.id.to_string(),
        path: l.path.clone(),
        locked_at: xmlschema(l.locked_at.max(0)),
        owner: Owner { name: b.login(l.owner_id).await.unwrap_or_default() },
    }
}

#[derive(Serialize)]
struct One {
    lock: LockBody,
}

fn storage<E>(_: E) -> LfsError {
    LfsError::status(500)
}

fn object(raw: &[u8]) -> R<Map<String, Value>> {
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(raw) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(Value::Null) => Ok(Map::new()),
        Ok(_) => Err(LfsError::new(400, "Body should be a JSON object")),
        Err(_) => Err(LfsError::new(400, "Problems parsing JSON")),
    }
}

fn ref_name(data: &Map<String, Value>) -> Option<String> {
    data.get("ref").and_then(|r| r.get("name")).and_then(Value::as_str).map(str::to_owned)
}

fn parse_limit(v: Option<&Value>) -> R<usize> {
    match v {
        None | Some(Value::Null) => Ok(DEFAULT_LIMIT),
        Some(v) => {
            let n = match v {
                Value::Number(n) => n.as_u64(),
                Value::String(s) => s.parse().ok(),
                _ => None,
            };
            match n {
                Some(n) if n >= 1 => Ok((n as usize).min(DEFAULT_LIMIT)),
                _ => Err(LfsError::new(422, "Invalid limit")),
            }
        }
    }
}

/// Locks from `cursor` (an id) on, at most `limit`, and the next cursor.
fn page(mut rows: Vec<Lock>, cursor: Option<&str>, limit: usize) -> R<(Vec<Lock>, Option<String>)> {
    rows.sort_by_key(|l| l.id);
    if let Some(c) = cursor.filter(|c| !c.is_empty()) {
        let c: u64 = c.parse().map_err(|_| LfsError::new(422, "Invalid cursor"))?;
        rows.retain(|l| l.id >= c);
    }
    let next = rows.get(limit).map(|l| l.id.to_string());
    rows.truncate(limit);
    Ok((rows, next))
}

/// `POST .../locks`.
pub async fn create<B: LfsBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, async {
        let login = login(&*b, &headers)?;
        let repo =
            control_access(&*b, &headers, &Method::POST, &login, &owner, &name, Rule::new(Access::Create, NEED_PUSH_CREATE))
                .await?;
        let data = object(&body)?;
        let path = match data.get("path") {
            Some(Value::String(p)) if !p.is_empty() => p.clone(),
            _ => return Err(LfsError::new(422, "Path must be provided")),
        };
        let lock = Lock {
            id: 0,
            repo: repo.id(),
            path,
            ref_name: ref_name(&data),
            owner_id: login.principal.actor_id().unwrap_or(0),
            locked_at: b.now(),
        };
        match b.locks().create(lock).await {
            Ok(l) => Ok(lfs_json(StatusCode::CREATED, &One { lock: lock_body(&*b, &l).await })),
            Err(Ok(existing)) => {
                #[derive(Serialize)]
                struct Conflict<'a> {
                    lock: LockBody,
                    message: &'a str,
                    documentation_url: &'a str,
                }
                let body = Conflict {
                    lock: lock_body(&*b, &existing).await,
                    message: ALREADY_LOCKED,
                    documentation_url: &b.settings().documentation_url,
                };
                Ok(lfs_json(StatusCode::CONFLICT, &body))
            }
            Err(Err(e)) => Err(storage(e)),
        }
    })
    .await
}

/// `GET .../locks?path=&id=&cursor=&limit=&refspec=`.
pub async fn list<B: LfsBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    run(&*b, async {
        let login = login(&*b, &headers)?;
        let repo =
            control_access(&*b, &headers, &Method::GET, &login, &owner, &name, Rule::new(Access::Read, NEED_PUSH_CREATE))
                .await?;
        let limit = parse_limit(q.get("limit").map(|s| Value::String(s.clone())).as_ref())?;
        let mut rows = b.locks().list(repo.id()).await.map_err(storage)?;
        if let Some(p) = q.get("path") {
            rows.retain(|l| &l.path == p);
        }
        if let Some(id) = q.get("id") {
            rows.retain(|l| &l.id.to_string() == id);
        }
        if let Some(r) = q.get("refspec") {
            rows.retain(|l| l.ref_name.as_ref().is_none_or(|n| n == r));
        }
        let (rows, next) = page(rows, q.get("cursor").map(String::as_str), limit)?;
        #[derive(Serialize)]
        struct List {
            locks: Vec<LockBody>,
            #[serde(skip_serializing_if = "Option::is_none")]
            next_cursor: Option<String>,
        }
        let mut locks = Vec::with_capacity(rows.len());
        for l in &rows {
            locks.push(lock_body(&*b, l).await);
        }
        Ok(lfs_json(StatusCode::OK, &List { locks, next_cursor: next }))
    })
    .await
}

/// `POST .../locks/verify`: the caller's locks (`ours`) and everyone
/// else's (`theirs`).
pub async fn verify<B: LfsBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, async {
        let login = login(&*b, &headers)?;
        let repo =
            control_access(&*b, &headers, &Method::POST, &login, &owner, &name, Rule::new(Access::Create, NEED_PUSH_VERIFY))
                .await?;
        let data = object(&body)?;
        let limit = parse_limit(data.get("limit"))?;
        let mut rows = b.locks().list(repo.id()).await.map_err(storage)?;
        if let Some(r) = ref_name(&data) {
            rows.retain(|l| l.ref_name.as_ref().is_none_or(|n| *n == r));
        }
        let (rows, next) = page(rows, data.get("cursor").and_then(Value::as_str), limit)?;
        let me = login.principal.actor_id();
        #[derive(Serialize)]
        struct Verify {
            ours: Vec<LockBody>,
            theirs: Vec<LockBody>,
            #[serde(skip_serializing_if = "Option::is_none")]
            next_cursor: Option<String>,
        }
        let (mut ours, mut theirs) = (Vec::new(), Vec::new());
        for l in &rows {
            let body = lock_body(&*b, l).await;
            if Some(l.owner_id) == me {
                ours.push(body);
            } else {
                theirs.push(body);
            }
        }
        Ok(lfs_json(StatusCode::OK, &Verify { ours, theirs, next_cursor: next }))
    })
    .await
}

/// `POST .../locks/{id}/unlock` with `{"force": bool}`. Someone else's lock
/// needs `force` and admin access.
pub async fn unlock<B: LfsBackend>(
    State(b): State<Arc<B>>,
    Path((owner, name, id)): Path<(String, String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    run(&*b, async {
        let login = login(&*b, &headers)?;
        let repo =
            control_access(&*b, &headers, &Method::POST, &login, &owner, &name, Rule::new(Access::Create, NEED_PUSH_DELETE))
                .await?;
        let data = object(&body)?;
        let id: u64 = id.parse().map_err(|_| LfsError::status(404))?;
        let lock = b.locks().get(repo.id(), id).await.map_err(storage)?.ok_or_else(|| LfsError::status(404))?;
        if login.principal.actor_id() != Some(lock.owner_id) {
            if data.get("force").and_then(Value::as_bool) != Some(true) {
                return Err(LfsError::new(403, NOT_OWNER));
            }
            if b.authz().decide(&login.principal, Action::AdminRepo, repo.id()) != Decision::Allow {
                return Err(LfsError::new(403, NEED_ADMIN_FORCE));
            }
        }
        b.locks().delete(repo.id(), id).await.map_err(storage)?;
        Ok(lfs_json(StatusCode::OK, &One { lock: lock_body(&*b, &lock).await }))
    })
    .await
}
