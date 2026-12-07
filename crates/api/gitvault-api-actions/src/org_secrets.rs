//! Organization secrets and variables (`app/api/organization_actions_secrets.rb`,
//! "S"; `organization_actions_variables.rb`, "V") with their selected
//! repositories, and the organization credentials a repository can use
//! (`actions_secrets.rb:68-90`, `actions_variables.rb:45-74`).

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;

use gitvault_actions::ports::{Credential, CredentialKind, CredentialStore, SecretKeys};
use gitvault_actions::secrets::{base64_strict_encode, check_selected_repo_change, SecretOwner, Visibility};
use gitvault_actions::service;
use gitvault_actions::variables::{validate_org_update, DEFAULT_VARIABLES_PER_PAGE, MAX_VARIABLES_PER_PAGE};
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::parse_repo_id;
use gitvault_core::auth::account;
use gitvault_core::ports::RepoDirectory;

use crate::access::{domain, empty, enter, json, paginate, with_link, Req, READ_SECRETS, READ_VARIABLES};
use crate::body::{self, Json};
use crate::reply::{Fail, Reply};
use crate::scope::{OrgNeed, OrgScope};
use crate::secrets::{kredz, secret_body, variable_body, SecretBody, VariableBody};
use crate::ActionsBackend;

/// `ORG_ACTIONS_SECRETS_FORBIDDEN_MESSAGE` (actions_ci_cd_errors.rb:6).
const SECRETS_FORBIDDEN: &str = "You must be an org admin or have the actions secrets fine-grained permission.";
/// `ORG_ACTIONS_VARIABLES_FORBIDDEN_MESSAGE` (actions_ci_cd_errors.rb:7).
const VARIABLES_FORBIDDEN: &str = "You must be an org admin or have the actions variables fine-grained permission.";

const READ_ORG_SECRETS: OrgNeed = OrgNeed { scope: &account::READ_ORG_ACTIONS_SECRETS, forbid_message: SECRETS_FORBIDDEN };
const WRITE_ORG_SECRETS: OrgNeed = OrgNeed { scope: &account::WRITE_ORG_ACTIONS_SECRETS, forbid_message: SECRETS_FORBIDDEN };
const READ_ORG_VARIABLES: OrgNeed = OrgNeed { scope: &account::READ_ORG_ACTIONS_VARIABLES, forbid_message: VARIABLES_FORBIDDEN };
const WRITE_ORG_VARIABLES: OrgNeed = OrgNeed { scope: &account::WRITE_ORG_ACTIONS_VARIABLES, forbid_message: VARIABLES_FORBIDDEN };

/// V:166-167.
const VARIABLE_LIST_CONFLICT: &str = "You can only get selected repositories for a variable when the visibility is not set to 'selected'";
/// V:190-191, V:211-212.
const VARIABLE_SET_CONFLICT: &str = "You cannot update selected repositories for a variable when the visibility is not set to 'selected'";
/// V:240-241.
const VARIABLE_REMOVE_CONFLICT: &str = "You cannot remove selected repositories for a variable when the visibility is not set to 'selected'";

/// `actions_org_secret_hash`.
#[derive(Serialize, Clone)]
struct OrgSecretBody {
    #[serde(flatten)]
    secret: SecretBody,
    visibility: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_repositories_url: Option<String>,
}

/// `actions_org_variable_hash`.
#[derive(Serialize, Clone)]
struct OrgVariableBody {
    #[serde(flatten)]
    variable: VariableBody,
    visibility: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_repositories_url: Option<String>,
}

/// `actions_secret_repositories_hash` / `actions_variable_repositories_hash`.
#[derive(Serialize)]
struct RepositoriesBody {
    total_count: usize,
    repositories: Vec<Value>,
}

/// Which organization credential family an endpoint serves.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Secrets,
    Variables,
}

impl Family {
    fn kind(self) -> CredentialKind {
        match self {
            Self::Secrets => CredentialKind::Secret,
            Self::Variables => CredentialKind::Variable,
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Secrets => "secrets",
            Self::Variables => "variables",
        }
    }

    fn read(self) -> OrgNeed {
        match self {
            Self::Secrets => READ_ORG_SECRETS,
            Self::Variables => READ_ORG_VARIABLES,
        }
    }

    fn write(self) -> OrgNeed {
        match self {
            Self::Secrets => WRITE_ORG_SECRETS,
            Self::Variables => WRITE_ORG_VARIABLES,
        }
    }
}

/// The organization credential endpoints.
pub struct OrgSecretsApi;

impl OrgSecretsApi {
    fn owner(s: &OrgScope) -> SecretOwner {
        SecretOwner::Organization(s.org.id.0)
    }

    fn repositories_url<B: ActionsBackend>(b: &B, s: &OrgScope, family: Family, name: &str) -> String {
        format!("{}/orgs/{}/actions/{}/{name}/repositories", b.config().api_base, s.org.login, family.path())
    }

    fn secret<B: ActionsBackend>(b: &B, s: &OrgScope, c: &Credential) -> OrgSecretBody {
        OrgSecretBody {
            secret: secret_body(c),
            visibility: c.visibility.as_api().unwrap_or("private"),
            selected_repositories_url: matches!(c.visibility, Visibility::Selected(_))
                .then(|| Self::repositories_url(b, s, Family::Secrets, &c.name)),
        }
    }

    fn variable<B: ActionsBackend>(b: &B, s: &OrgScope, c: &Credential) -> OrgVariableBody {
        OrgVariableBody {
            variable: variable_body(c),
            visibility: c.visibility.as_api().unwrap_or("private"),
            selected_repositories_url: matches!(c.visibility, Visibility::Selected(_))
                .then(|| Self::repositories_url(b, s, Family::Variables, &c.name)),
        }
    }

    async fn fetch<B: ActionsBackend>(b: &B, s: &OrgScope, family: Family, name: &str) -> Result<Credential, Fail> {
        Ok(b.credentials().fetch(family.kind(), Self::owner(s), name).await.map_err(kredz)?.ok_or_else(ApiError::not_found)?)
    }

    /// `FROM_VISIBILITY_MAP[data["visibility"]]` with the organization's
    /// repositories among `selected_repository_ids`.
    fn visibility_of(data: &serde_json::Map<String, Value>, s: &OrgScope, b: &impl ActionsBackend) -> Result<Option<Visibility>, ApiError> {
        let ids = s.own_ids(b, &Json::opt_ids(data, "selected_repository_ids")?.unwrap_or_default());
        Ok(body::opt_str(data, "visibility")?.and_then(|v| Visibility::from_api(v, ids)))
    }

    /// actions/get-org-public-key (S:9-24).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn public_key<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ_ORG_SECRETS).await?;
            let (_, pk) = b.keys().current_key(Self::owner(&s)).await.map_err(|_| ApiError::status(500))?;
            Ok(json(200, &serde_json::json!({ "key_id": pk.key_id, "key": pk.key })))
        })
        .await
    }

    /// actions/list-org-secrets (S:26-45): 30 per page.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list_secrets<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ_ORG_SECRETS).await?;
            let all = b.credentials().list(CredentialKind::Secret, Self::owner(&s)).await.map_err(kredz)?;
            let url = format!("{}/organizations/{}/actions/secrets", b.config().api_base, s.org.id.0);
            let (page, link) = paginate(&all, &r, url, 30, 100);
            #[derive(Serialize)]
            struct Body {
                total_count: usize,
                secrets: Vec<OrgSecretBody>,
            }
            let secrets = page.iter().map(|c| Self::secret(&*b, &s, c)).collect();
            Ok(with_link(json(200, &Body { total_count: all.len(), secrets }), link))
        })
        .await
    }

    /// actions/get-org-secret (S:47-67).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_secret<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ_ORG_SECRETS).await?;
            let c = Self::fetch(&*b, &s, Family::Secrets, r.p("name")).await?;
            Ok(json(200, &Self::secret(&*b, &s, &c)))
        })
        .await
    }

    /// actions/create-or-update-org-secret (S:96-150): `visibility` is
    /// required; selected repositories outside the organization are
    /// dropped. 201 on create, 204 on update.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn put_secret<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE_ORG_SECRETS).await?;
            let data = body::object(&r.body)?;
            let value = body::req_str(&data, "encrypted_value")?;
            let key_id = body::req_str(&data, "key_id")?;
            let vis = Self::visibility_of(&data, &s, &*b)?;
            let out = service::put_secret(b.keys(), b.credentials(), Self::owner(&s), r.p("name"), value, key_id, Some(vis), b.now())
                .await
                .map_err(domain)?;
            Ok(empty(if out == gitvault_actions::ports::StoreOutcome::Created { 201 } else { 204 }))
        })
        .await
    }

    /// actions/delete-org-secret (S:69-94), actions/delete-org-variable
    /// (V:107-127).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    /// - `family`: secrets or variables.
    ///
    /// # Returns
    /// The response.
    async fn delete<B: ActionsBackend>(b: Arc<B>, r: Req, family: Family) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, family.write()).await?;
            let deleted = b.credentials().delete(family.kind(), Self::owner(&s), r.p("name")).await.map_err(kredz)?;
            Ok(empty(if deleted { 204 } else { 404 }))
        })
        .await
    }

    /// actions/delete-org-secret.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn delete_secret<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::delete(b, r, Family::Secrets).await
    }

    /// actions/delete-org-variable.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn delete_variable<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::delete(b, r, Family::Variables).await
    }

    /// The selected repositories of a credential, by full name, 30 per page
    /// (S:152-176, V:155-176).
    async fn list_repositories<B: ActionsBackend>(b: Arc<B>, r: Req, family: Family) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, family.read()).await?;
            let c = Self::fetch(&*b, &s, family, r.p("name")).await?;
            let ids = match &c.visibility {
                Visibility::Selected(ids) => ids.clone(),
                _ if family == Family::Variables => return Err(Fail::errors(409, VARIABLE_LIST_CONFLICT)),
                _ => Vec::new(),
            };
            let repos: Vec<Value> = s.repositories(&*b).into_iter().filter(|x| ids.contains(&x.id)).map(|x| x.json).collect();
            let url = format!("{}/organizations/{}/actions/{}/{}/repositories", b.config().api_base, s.org.id.0, family.path(), c.name);
            let (page, link) = paginate(&repos, &r, url, 30, 100);
            Ok(with_link(json(200, &RepositoriesBody { total_count: ids.len(), repositories: page }), link))
        })
        .await
    }

    /// actions/list-selected-repos-for-org-secret.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list_secret_repositories<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::list_repositories(b, r, Family::Secrets).await
    }

    /// actions/list-selected-repos-for-org-variable.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list_variable_repositories<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::list_repositories(b, r, Family::Variables).await
    }

    /// The selected-visibility check of the repository writes.
    fn selected(family: Family, v: &Visibility, conflict: &'static str) -> Result<Vec<u64>, Fail> {
        match (family, v) {
            (_, Visibility::Selected(ids)) => Ok(ids.clone()),
            (Family::Secrets, other) => Err(check_selected_repo_change(other).map_err(Fail::in_errors).unwrap_err()),
            (Family::Variables, _) => Err(Fail::errors(409, conflict)),
        }
    }

    /// Replaces the selected repositories (S:236-270, V:180-204).
    async fn set_repositories<B: ActionsBackend>(b: Arc<B>, r: Req, family: Family) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, family.write()).await?;
            let data = body::object(&r.body)?;
            let c = Self::fetch(&*b, &s, family, r.p("name")).await?;
            Self::selected(family, &c.visibility, VARIABLE_SET_CONFLICT)?;
            let ids = s.own_ids(&*b, &Json::req_ids(&data, "selected_repository_ids")?);
            b.credentials().set_visibility(family.kind(), Self::owner(&s), &c.name, Visibility::Selected(ids), b.now()).await.map_err(kredz)?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/set-selected-repos-for-org-secret.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn set_secret_repositories<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::set_repositories(b, r, Family::Secrets).await
    }

    /// actions/set-selected-repos-for-org-variable.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn set_variable_repositories<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::set_repositories(b, r, Family::Variables).await
    }

    /// Adds one repository (S:178-207, V:206-230): `find_repo!`, then 422
    /// unless the organization owns it.
    async fn add_repository<B: ActionsBackend>(b: Arc<B>, r: Req, family: Family) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, family.write()).await?;
            let c = Self::fetch(&*b, &s, family, r.p("name")).await?;
            let ids = Self::selected(family, &c.visibility, VARIABLE_SET_CONFLICT)?;
            let repo_id = parse_repo_id(r.p("repository_id"))?;
            b.directory().get(repo_id).await.ok_or_else(ApiError::not_found)?;
            if b.repo_org(repo_id) != Some(s.org.id.0) {
                return Err(ApiError::status(422).into());
            }
            let mut ids_now = s.own_ids(&*b, &ids);
            if !ids_now.contains(&repo_id.get()) {
                ids_now.push(repo_id.get());
            }
            b.credentials().set_visibility(family.kind(), Self::owner(&s), &c.name, Visibility::Selected(ids_now), b.now()).await.map_err(kredz)?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/add-selected-repo-to-org-secret.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn add_secret_repository<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::add_repository(b, r, Family::Secrets).await
    }

    /// actions/add-selected-repo-to-org-variable.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn add_variable_repository<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::add_repository(b, r, Family::Variables).await
    }

    /// Removes one repository (S:209-234, V:232-256): 404 unless selected.
    async fn remove_repository<B: ActionsBackend>(b: Arc<B>, r: Req, family: Family) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, family.write()).await?;
            let c = Self::fetch(&*b, &s, family, r.p("name")).await?;
            let ids = Self::selected(family, &c.visibility, VARIABLE_REMOVE_CONFLICT)?;
            let id = r.p("repository_id").parse::<u64>().ok().filter(|id| ids.contains(id)).ok_or_else(ApiError::not_found)?;
            let rest: Vec<u64> = ids.into_iter().filter(|x| *x != id).collect();
            let rest = s.own_ids(&*b, &rest);
            b.credentials().set_visibility(family.kind(), Self::owner(&s), &c.name, Visibility::Selected(rest), b.now()).await.map_err(kredz)?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/remove-selected-repo-from-org-secret.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn remove_secret_repository<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::remove_repository(b, r, Family::Secrets).await
    }

    /// actions/remove-selected-repo-from-org-variable.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn remove_variable_repository<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::remove_repository(b, r, Family::Variables).await
    }

    /// actions/list-org-variables (V:6-22): 10 per page, at most 30.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list_variables<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ_ORG_VARIABLES).await?;
            let all = b.credentials().list(CredentialKind::Variable, Self::owner(&s)).await.map_err(kredz)?;
            let url = format!("{}/organizations/{}/actions/variables", b.config().api_base, s.org.id.0);
            let (page, link) = paginate(&all, &r, url, DEFAULT_VARIABLES_PER_PAGE as u64, MAX_VARIABLES_PER_PAGE as u64);
            #[derive(Serialize)]
            struct Body {
                total_count: usize,
                variables: Vec<OrgVariableBody>,
            }
            let variables = page.iter().map(|c| Self::variable(&*b, &s, c)).collect();
            Ok(with_link(json(200, &Body { total_count: all.len(), variables }), link))
        })
        .await
    }

    /// actions/get-org-variable (V:24-34).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_variable<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ_ORG_VARIABLES).await?;
            let c = Self::fetch(&*b, &s, Family::Variables, r.p("name")).await?;
            Ok(json(200, &Self::variable(&*b, &s, &c)))
        })
        .await
    }

    /// actions/create-org-variable (V:36-62). 201 with an empty body.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn create_variable<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE_ORG_VARIABLES).await?;
            let data = body::object(&r.body)?;
            let name = body::opt_str(&data, "name")?.unwrap_or("");
            let value = body::opt_str(&data, "value")?.unwrap_or("");
            let vis = Self::visibility_of(&data, &s, &*b)?;
            service::create_variable(b.credentials(), Self::owner(&s), name, value, Some(vis), b.now()).await.map_err(domain)?;
            Ok(empty(201))
        })
        .await
    }

    /// actions/update-org-variable (V:64-105): absent fields keep their
    /// values; a new `name` renames.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn update_variable<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE_ORG_VARIABLES).await?;
            let data = body::object(&r.body)?;
            let new_name = body::opt_str(&data, "name")?;
            let value = body::opt_str(&data, "value")?;
            let ids = Json::opt_ids(&data, "selected_repository_ids")?;
            let vis_given = data.get("visibility").is_some_and(|v| !v.is_null());
            let vis = Self::visibility_of(&data, &s, &*b)?;
            validate_org_update(new_name, value, vis_given.then_some(vis.as_ref()), ids.is_some()).map_err(domain)?;
            let name = r.p("name");
            let creds = b.credentials();
            let owner = Self::owner(&s);
            let current = creds.fetch(CredentialKind::Variable, owner, name).await.map_err(kredz)?.ok_or_else(ApiError::not_found)?;
            let visibility = match (vis, ids) {
                (Some(Visibility::Selected(_)), None) => match &current.visibility {
                    Visibility::Selected(old) => Visibility::Selected(old.clone()),
                    _ => Visibility::Selected(Vec::new()),
                },
                (Some(v), _) => v,
                (None, Some(ids)) => match current.visibility {
                    Visibility::Selected(_) => Visibility::Selected(s.own_ids(&*b, &ids)),
                    other => other,
                },
                (None, None) => current.visibility.clone(),
            };
            let stored = match value {
                Some(v) => base64_strict_encode(v.as_bytes()),
                None => current.value.clone().unwrap_or_default(),
            };
            let target = new_name.filter(|n| !n.is_empty()).unwrap_or(name);
            if target != name {
                if creds.fetch(CredentialKind::Variable, owner, target).await.map_err(kredz)?.is_some() {
                    return Err(ApiError::new(409, "Already exists").into());
                }
                creds.delete(CredentialKind::Variable, owner, name).await.map_err(kredz)?;
            }
            creds.store(CredentialKind::Variable, owner, target, stored, visibility, b.now()).await.map_err(kredz)?;
            Ok(empty(204))
        })
        .await
    }

    /// The organization credentials a repository can use: the repository
    /// must belong to an organization (422 otherwise).
    async fn for_repository<B: ActionsBackend>(b: &B, r: &Req, family: Family) -> Result<(u64, Vec<Credential>), Fail> {
        let need = if family == Family::Secrets { READ_SECRETS } else { READ_VARIABLES };
        let (_, repo) = enter(b, r, need).await?;
        let org = b.repo_org(repo.id).ok_or_else(|| ApiError::status(422))?;
        let public = b.repo_public(repo.id);
        let all = b.credentials().list(family.kind(), SecretOwner::Organization(org)).await.map_err(kredz)?;
        Ok((repo.id.get(), all.into_iter().filter(|c| c.visibility.includes(repo.id.get(), !public)).collect()))
    }

    /// actions/list-repo-organization-secrets (`actions_secrets.rb:68-90`):
    /// 30 per page.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn repo_secrets<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let (repo, all) = Self::for_repository(&*b, &r, Family::Secrets).await?;
            let url = format!("{}/repositories/{repo}/actions/organization-secrets", b.config().api_base);
            let (page, link) = paginate(&all, &r, url, 30, 100);
            #[derive(Serialize)]
            struct Body {
                total_count: usize,
                secrets: Vec<SecretBody>,
            }
            Ok(with_link(json(200, &Body { total_count: all.len(), secrets: page.iter().map(secret_body).collect() }), link))
        })
        .await
    }

    /// actions/list-repo-organization-variables (`actions_variables.rb:45-74`):
    /// 10 per page, at most 30.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn repo_variables<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let (repo, all) = Self::for_repository(&*b, &r, Family::Variables).await?;
            let url = format!("{}/repositories/{repo}/actions/organization-variables", b.config().api_base);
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
}
