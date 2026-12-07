//! Repository and environment secrets (`app/api/actions_secrets.rb`,
//! `app/api/environment_secrets.rb`) and variables
//! (`app/api/actions_variables.rb`, `app/api/environment_actions_variables.rb`).
//! Secret values are write-only: no response carries one.

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde::Serialize;

use gitvault_actions::ports::{Credential, CredentialKind, CredentialStore, SecretKeys, StoreOutcome, Upstream};
use gitvault_actions::secrets::{base64_strict_decode, base64_strict_encode, SecretOwner, Visibility};
use gitvault_actions::service;
use gitvault_actions::variables::{validate_update, DEFAULT_VARIABLES_PER_PAGE, MAX_VARIABLES_PER_PAGE};
use gitvault_api::response::ApiError;
use gitvault_core::ports::RepoInfo;

use gitvault_core::auth::Action;

use crate::access::{
    domain, empty, enter, json, paginate, respond, storage, time, with_link, Need, Req, READ_ENVIRONMENT_CREDENTIALS, READ_SECRETS,
    READ_VARIABLES, WRITE_ENVIRONMENT_CREDENTIALS, WRITE_SECRETS, WRITE_VARIABLES,
};
use crate::body;
use crate::ActionsBackend;

/// `rescue_from_secrets_errors` / `rescue_from_variables_errors`: Kredz
/// failures. 404 is not found, 503 is retryable, anything else a 500.
pub(crate) fn kredz(u: Upstream) -> ApiError {
    match u.status {
        404 => ApiError::not_found(),
        422 => ApiError::validation(u.message.unwrap_or_else(|| "Validation Failed".into())),
        503 => ApiError::new(503, "Secrets unavailable. Please try again later."),
        _ => ApiError::status(500),
    }
}

/// The owner of the credentials at this path: the repository, or the named
/// environment (`find_environment!`, 404 when unknown).
async fn owner<B: ActionsBackend>(b: &B, r: &Req, repo: &RepoInfo) -> Result<SecretOwner, ApiError> {
    match r.path.get("environment") {
        None => Ok(SecretOwner::Repository(repo.id.get())),
        Some(name) => {
            let env = b.environment_id(repo.id.get(), name.clone()).await.map_err(storage)?.ok_or_else(ApiError::not_found)?;
            Ok(SecretOwner::Environment { repository_id: repo.id.get(), environment_id: env })
        }
    }
}

/// The caller and the repository for a credential endpoint. Environment
/// credentials need the `environments` permission instead of `secrets` or
/// `actions_variables`.
async fn enter_owner<B: ActionsBackend>(b: &B, r: &Req, need: Need) -> Result<(u64, RepoInfo, SecretOwner), ApiError> {
    let need = match (r.path.contains_key("environment"), need.action) {
        (false, _) => need,
        (true, Action::ReadSecrets | Action::ReadVariables) => READ_ENVIRONMENT_CREDENTIALS,
        (true, _) => WRITE_ENVIRONMENT_CREDENTIALS,
    };
    let (p, repo) = enter(b, r, need).await?;
    let o = owner(b, r, &repo).await?;
    Ok((p.actor_id().unwrap_or(0), repo, o))
}

fn list_url<B: ActionsBackend>(b: &B, r: &Req, repo: &RepoInfo, kind: &str) -> String {
    match r.path.get("environment") {
        Some(env) => format!("{}/repositories/{}/environments/{env}/{kind}", b.config().api_base, repo.id.get()),
        None => format!("{}/repositories/{}/actions/{kind}", b.config().api_base, repo.id.get()),
    }
}

// --------------------------------------------------------------- secrets

/// `actions_secret_hash` (actions_secrets_dependency.rb:22-39): a missing
/// `updated_at` falls back to `created_at`.
#[derive(Serialize, Clone)]
pub(crate) struct SecretBody {
    name: String,
    created_at: String,
    updated_at: String,
}

pub(crate) fn secret_body(c: &Credential) -> SecretBody {
    SecretBody { name: c.name.clone(), created_at: time(c.created_at), updated_at: time(c.updated_at) }
}

/// actions/get-repo-public-key (actions_secrets.rb:17-37),
/// actions/get-environment-public-key (environment_secrets.rb:17).
pub async fn public_key<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, _, o) = enter_owner(&*b, &r, READ_SECRETS).await?;
        let (_, pk) = b.keys().current_key(o).await.map_err(|_| ApiError::status(500))?;
        #[derive(Serialize)]
        struct Body {
            key_id: String,
            key: String,
        }
        Ok(json(200, &Body { key_id: pk.key_id, key: pk.key }))
    })
    .await
}

/// actions/list-repo-secrets (actions_secrets.rb:40-65), actions/list-environment-secrets.
pub async fn list_secrets<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo, o) = enter_owner(&*b, &r, READ_SECRETS).await?;
        let all = b.credentials().list(CredentialKind::Secret, o).await.map_err(kredz)?;
        let (page, link) = paginate(&all, &r, list_url(&*b, &r, &repo, "secrets"), 30, 100);
        #[derive(Serialize)]
        struct Body {
            total_count: usize,
            secrets: Vec<SecretBody>,
        }
        Ok(with_link(json(200, &Body { total_count: all.len(), secrets: page.iter().map(secret_body).collect() }), link))
    })
    .await
}

/// actions/get-repo-secret (actions_secrets.rb:93-116), actions/get-environment-secret.
pub async fn get_secret<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, _, o) = enter_owner(&*b, &r, READ_SECRETS).await?;
        let c = b.credentials().fetch(CredentialKind::Secret, o, r.p("name")).await.map_err(kredz)?.ok_or_else(ApiError::not_found)?;
        Ok(json(200, &secret_body(&c)))
    })
    .await
}

/// actions/create-or-update-repo-secret (actions_secrets.rb:147-195),
/// actions/create-or-update-environment-secret. `encrypted_value` must be
/// strict base64 sealed with the current key (`key_id`); the sealed box is
/// opened by the secret store, not here. 201 on create, 204 on update.
pub async fn put_secret<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, _, o) = enter_owner(&*b, &r, WRITE_SECRETS).await?;
        let data = body::object(&r.body)?;
        let value = body::req_str(&data, "encrypted_value")?;
        let key_id = body::req_str(&data, "key_id")?;
        let out = service::put_secret(b.keys(), b.credentials(), o, r.p("name"), value, key_id, None, b.now()).await.map_err(domain)?;
        Ok(empty(if out == StoreOutcome::Created { 201 } else { 204 }))
    })
    .await
}

/// actions/delete-repo-secret (actions_secrets.rb:119-144), actions/delete-environment-secret.
pub async fn delete_secret<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, _, o) = enter_owner(&*b, &r, WRITE_SECRETS).await?;
        let deleted = b.credentials().delete(CredentialKind::Secret, o, r.p("name")).await.map_err(kredz)?;
        Ok(empty(if deleted { 204 } else { 404 }))
    })
    .await
}

// ------------------------------------------------------------- variables

/// `actions_variable_hash` (actions_variables_dependency.rb:21-39). The
/// stored value is `Base64.strict_encode64(value)`.
#[derive(Serialize, Clone)]
pub(crate) struct VariableBody {
    name: String,
    value: String,
    created_at: String,
    updated_at: String,
}

pub(crate) fn variable_body(c: &Credential) -> VariableBody {
    let raw = c.value.as_deref().unwrap_or("");
    let value = base64_strict_decode(raw).map(|v| String::from_utf8_lossy(&v).into_owned()).unwrap_or_default();
    VariableBody { name: c.name.clone(), value, created_at: time(c.created_at), updated_at: time(c.updated_at) }
}

/// actions/list-repo-variables (actions_variables.rb:14-42),
/// actions/list-environment-variables. Pages of 10, at most 30
/// (`Varz::DEFAULT_VARIABLES_PER_PAGE`, `MAX_VARIABLES_PER_PAGE`).
pub async fn list_variables<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, repo, o) = enter_owner(&*b, &r, READ_VARIABLES).await?;
        let all = b.credentials().list(CredentialKind::Variable, o).await.map_err(kredz)?;
        let url = list_url(&*b, &r, &repo, "variables");
        let (page, link) = paginate(&all, &r, url, DEFAULT_VARIABLES_PER_PAGE as u64, MAX_VARIABLES_PER_PAGE as u64);
        #[derive(Serialize)]
        struct Body {
            variables: Vec<VariableBody>,
            total_count: usize,
        }
        Ok(with_link(json(200, &Body { variables: page.iter().map(variable_body).collect(), total_count: all.len() }), link))
    })
    .await
}

/// actions/get-repo-variable (actions_variables.rb:77), actions/get-environment-variable.
pub async fn get_variable<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, _, o) = enter_owner(&*b, &r, READ_VARIABLES).await?;
        let c = b.credentials().fetch(CredentialKind::Variable, o, r.p("name")).await.map_err(kredz)?.ok_or_else(ApiError::not_found)?;
        Ok(json(200, &variable_body(&c)))
    })
    .await
}

/// actions/create-repo-variable (actions_variables.rb:104-140),
/// actions/create-environment-variable. 201 with an empty body.
pub async fn create_variable<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, _, o) = enter_owner(&*b, &r, WRITE_VARIABLES).await?;
        let data = body::object(&r.body)?;
        let name = body::req_str(&data, "name")?;
        let value = body::req_str(&data, "value")?;
        service::create_variable(b.credentials(), o, name, value, None, b.now()).await.map_err(domain)?;
        Ok(empty(201))
    })
    .await
}

/// actions/update-repo-variable (actions_variables.rb:144-181),
/// actions/update-environment-variable. A new `name` renames; an absent
/// `value` keeps the current one.
pub async fn update_variable<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, _, o) = enter_owner(&*b, &r, WRITE_VARIABLES).await?;
        let data = body::object(&r.body)?;
        let new_name = body::opt_str(&data, "name")?;
        let value = body::opt_str(&data, "value")?;
        validate_update(new_name, value).map_err(domain)?;
        let name = r.p("name");
        let creds = b.credentials();
        let current = creds.fetch(CredentialKind::Variable, o, name).await.map_err(kredz)?.ok_or_else(ApiError::not_found)?;
        let stored = match value {
            Some(v) => base64_strict_encode(v.as_bytes()),
            None => current.value.clone().unwrap_or_default(),
        };
        let target = new_name.filter(|n| !n.is_empty()).unwrap_or(name);
        if target != name {
            if creds.fetch(CredentialKind::Variable, o, target).await.map_err(kredz)?.is_some() {
                return Err(ApiError::new(409, "Already exists"));
            }
            creds.delete(CredentialKind::Variable, o, name).await.map_err(kredz)?;
        }
        creds.store(CredentialKind::Variable, o, target, stored, Visibility::Owner, b.now()).await.map_err(kredz)?;
        Ok(empty(204))
    })
    .await
}

/// actions/delete-repo-variable (actions_variables.rb:185-209), actions/delete-environment-variable.
pub async fn delete_variable<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
    respond(b.config(), async {
        let (_, _, o) = enter_owner(&*b, &r, WRITE_VARIABLES).await?;
        let deleted = b.credentials().delete(CredentialKind::Variable, o, r.p("name")).await.map_err(kredz)?;
        Ok(empty(if deleted { 204 } else { 404 }))
    })
    .await
}
