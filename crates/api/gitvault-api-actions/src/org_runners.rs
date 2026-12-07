//! Organization self-hosted runners (`app/api/organization_runners.rb`,
//! "N") and runner groups (`app/api/organization_runner_groups.rb`, "G").
//! JSON from `app/api/serializer/actions_runners_dependency.rb`.
//!
//! Groups and runners an organization inherits from its enterprise are
//! listed and readable here, but only the enterprise changes them: every
//! write on an inherited group or runner is refused with a 403.

use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;

use gitvault_actions::ports::RunnerService;
use gitvault_actions::runners::{sanitize_labels, GroupVisibility, Runner, RunnerGroup, RunnerOwner, RunnerTokenKind, DEFAULT_GROUP_ID};
use gitvault_actions::service;
use gitvault_api::response::ApiError;
use gitvault_api::shared::request::parse_repo_id;
use gitvault_core::auth::account;
use gitvault_core::ports::RepoDirectory;

use crate::access::{domain, empty, json, paginate, time_ms, with_link, Req};
use crate::body::{self, Json};
use crate::reply::{Fail, Reply};
use crate::runners::{custom_ids, labels_response, runner_body, upstream, RunnerBody};
use crate::scope::{OrgNeed, OrgScope};
use crate::ActionsBackend;

/// `ORG_RUNNERS_AND_RUNNER_GROUPS_FORBIDDEN_MESSAGE` (actions_ci_cd_errors.rb:5).
const RUNNERS_FORBIDDEN: &str = "You must be an org admin or have the runners and runner groups fine-grained permission.";
const READ: OrgNeed = OrgNeed { scope: &account::READ_ORG_RUNNERS, forbid_message: RUNNERS_FORBIDDEN };
const WRITE: OrgNeed = OrgNeed { scope: &account::WRITE_ORG_RUNNERS, forbid_message: RUNNERS_FORBIDDEN };

/// The `errors` text of a write on an inherited group or runner.
const INHERITED: &str = "Runner groups and runners inherited from the enterprise can only be changed by the enterprise.";

/// `actions_org_runner_group_hash`.
#[derive(Serialize, Clone)]
struct GroupBody {
    id: u64,
    name: String,
    visibility: &'static str,
    allows_public_repositories: bool,
    default: bool,
    workflow_restrictions_read_only: bool,
    restricted_to_workflows: bool,
    selected_workflows: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_repositories_url: Option<String>,
    runners_url: String,
    hosted_runners_url: String,
    inherited: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    inherited_allows_public_repositories: Option<bool>,
}

/// The organization runner and runner group endpoints.
pub struct OrgRunnersApi;

impl OrgRunnersApi {
    fn owner(s: &OrgScope) -> RunnerOwner {
        RunnerOwner::Organization(s.org.id.0)
    }

    fn group_body<B: ActionsBackend>(b: &B, s: &OrgScope, g: &RunnerGroup) -> GroupBody {
        let path = format!("{}/orgs/{}/actions/runner-groups/{}", b.config().api_base, s.org.login, g.id);
        GroupBody {
            id: g.id,
            name: g.name.clone(),
            visibility: g.visibility.as_api(),
            allows_public_repositories: g.allow_public,
            default: g.is_default(),
            workflow_restrictions_read_only: false,
            restricted_to_workflows: g.restricted_to_workflows,
            selected_workflows: g.selected_workflow_refs.clone(),
            selected_repositories_url: (g.visibility == GroupVisibility::Selected).then(|| format!("{path}/repositories")),
            runners_url: format!("{path}/runners"),
            hosted_runners_url: format!("{path}/hosted-runners"),
            inherited: g.inherited,
            inherited_allows_public_repositories: g.inherited.then_some(g.inherited_allow_public),
        }
    }

    fn id(r: &Req, key: &str) -> u64 {
        r.p(key).parse::<u64>().unwrap_or(0)
    }

    /// A group of the organization (inherited ones included); 404 otherwise.
    async fn group<B: ActionsBackend>(b: &B, s: &OrgScope, id: u64) -> Result<RunnerGroup, Fail> {
        Ok(b.runners().get_group(Self::owner(s), id).await.map_err(upstream)?.ok_or_else(ApiError::not_found)?)
    }

    /// A group the organization owns: inherited groups are refused.
    async fn own_group<B: ActionsBackend>(b: &B, s: &OrgScope, id: u64) -> Result<RunnerGroup, Fail> {
        let g = Self::group(b, s, id).await?;
        if g.inherited {
            return Err(Fail::errors(403, INHERITED));
        }
        Ok(g)
    }

    /// A runner of the organization; 404 otherwise.
    async fn runner<B: ActionsBackend>(b: &B, s: &OrgScope, id: &str) -> Result<Runner, Fail> {
        let id = id.parse::<u64>().map_err(|_| ApiError::not_found())?;
        Ok(b.runners().get_runner(Self::owner(s), id).await.map_err(upstream)?.ok_or_else(ApiError::not_found)?)
    }

    /// A runner the organization owns: inherited runners are refused.
    async fn own_runner<B: ActionsBackend>(b: &B, s: &OrgScope, id: &str) -> Result<Runner, Fail> {
        let x = Self::runner(b, s, id).await?;
        if x.inherited {
            return Err(Fail::errors(403, INHERITED));
        }
        Ok(x)
    }

    /// The group a runner is in (`None` is the default group).
    fn group_of(x: &Runner) -> u64 {
        x.runner_group_id.unwrap_or(DEFAULT_GROUP_ID)
    }

    /// The `selected_workflows` of a group write: each must name a
    /// workflow file of one of the organization's repositories, pinned to
    /// a ref (`Actions::WorkflowPattern`, workflow_pattern.rb). 400 with
    /// the legacy message otherwise.
    fn workflows<B: ActionsBackend>(b: &B, s: &OrgScope, raw: Option<Vec<String>>) -> Result<Option<Vec<String>>, Fail> {
        let Some(raw) = raw else { return Ok(None) };
        let repos = s.repositories(b);
        for p in &raw {
            let fail = |m: String| Fail::from(ApiError::new(400, m));
            if p.starts_with(".gitvault/workflows/") || p.starts_with(".gitvault/workflows-lab/") {
                return Err(fail(format!(
                    "Workflow \"{p}\" must be scoped to an owner/repo. Format should be: owner/repo/path/to/workflow.yaml@ref"
                )));
            }
            let parts: Vec<&str> = p.splitn(3, '/').collect();
            if parts.len() < 3 || parts.iter().any(|x| x.trim().is_empty()) {
                return Err(fail(format!("Workflow \"{p}\" is malformed. Format should be: owner/repo/path/to/workflow.yaml@ref")));
            }
            let pinned = parts[2].rsplit_once('@').is_some_and(|(path, r)| !path.is_empty() && !r.trim().is_empty() && !r.contains('@'));
            if !pinned {
                return Err(fail(format!("Workflow \"{p}\" must be pinned to a ref, tag, or full SHA.")));
            }
            let full = format!("{}/{}", parts[0], parts[1]).to_lowercase();
            if !parts[0].eq_ignore_ascii_case(&s.org.login) || !repos.iter().any(|x| x.full_name.to_lowercase() == full) {
                return Err(fail(format!(
                    "Workflow \"{p}\" is well-formed but does not resolve to a file in any repository you can access."
                )));
            }
        }
        Ok(Some(raw))
    }

    /// actions/list-self-hosted-runner-groups-for-org (G:17-61):
    /// `visible_to_repository` keeps the groups that repository can use.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list_groups<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let mut all = b.runners().list_groups(Self::owner(&s)).await.map_err(upstream)?;
            if let Some(name) = r.q("visible_to_repository").filter(|n| !n.is_empty()) {
                let suffix = format!("/{}", name.to_lowercase());
                let repo = s.repositories(&*b).into_iter().find(|x| x.full_name.to_lowercase().ends_with(&suffix));
                all.retain(|g| repo.as_ref().is_some_and(|x| g.visible_to_repo(x.id, x.public)));
            }
            let url = format!("{}/organizations/{}/actions/runner-groups", b.config().api_base, s.org.id.0);
            let (page, link) = paginate(&all, &r, url, 30, 100);
            #[derive(Serialize)]
            struct Body {
                total_count: usize,
                runner_groups: Vec<GroupBody>,
            }
            let runner_groups = page.iter().map(|g| Self::group_body(&*b, &s, g)).collect();
            Ok(with_link(json(200, &Body { total_count: all.len(), runner_groups }), link))
        })
        .await
    }

    /// actions/get-self-hosted-runner-group-for-org (G:63-98).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_group<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let g = Self::group(&*b, &s, Self::id(&r, "group_id")).await?;
            Ok(json(200, &Self::group_body(&*b, &s, &g)))
        })
        .await
    }

    /// actions/create-self-hosted-runner-group-for-org (G:100-163). 201
    /// with the group.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn create_group<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let data = body::object(&r.body)?;
            let name = body::req_str(&data, "name")?.to_owned();
            let runner_ids = Json::opt_ids(&data, "runners")?.unwrap_or_default();
            let visibility = Self::visibility(&data)?.unwrap_or(GroupVisibility::All);
            let repos = s.own_ids(&*b, &Json::opt_ids(&data, "selected_repository_ids")?.unwrap_or_default());
            let workflows = Self::workflows(&*b, &s, Json::opt_str_list(&data, "selected_workflows")?)?;
            let group = RunnerGroup {
                id: 0,
                name,
                visibility,
                allow_public: body::opt_bool(&data, "allows_public_repositories")?.unwrap_or(false),
                inherited: false,
                inherited_allow_public: false,
                selected_repository_ids: repos,
                selected_workflow_refs: workflows.unwrap_or_default(),
                restricted_to_workflows: body::opt_bool(&data, "restricted_to_workflows")?.unwrap_or(false),
                hosted: false,
                precreated: false,
                owner: Self::owner(&s),
            };
            let g = b.runners().create_group(Self::owner(&s), group).await.map_err(upstream)?;
            for id in runner_ids {
                if b.runners().get_runner(Self::owner(&s), id).await.map_err(upstream)?.is_some_and(|x| !x.inherited) {
                    b.runners().move_runner(Self::owner(&s), id, g.id).await.map_err(upstream)?;
                }
            }
            Ok(json(201, &Self::group_body(&*b, &s, &g)))
        })
        .await
    }

    /// `FROM_VISIBILITY_MAP[data["visibility"]]`.
    fn visibility(data: &serde_json::Map<String, Value>) -> Result<Option<GroupVisibility>, ApiError> {
        Ok(match body::opt_str(data, "visibility")? {
            None => None,
            Some("all") => Some(GroupVisibility::All),
            Some("selected") => Some(GroupVisibility::Selected),
            Some("private") => Some(GroupVisibility::Private),
            Some(_) => {
                return Err(body::wrong_type("visibility", &data["visibility"], "a member of [\"selected\", \"all\", \"private\"]"))
            }
        })
    }

    /// actions/update-self-hosted-runner-group-for-org (G:200-262).
    /// Absent fields keep their values.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn update_group<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let data = body::object(&r.body)?;
            let name = body::req_str(&data, "name")?.to_owned();
            let mut g = Self::own_group(&*b, &s, Self::id(&r, "group_id")).await?;
            if let Some(v) = Self::visibility(&data)? {
                g.visibility = v;
            }
            if let Some(p) = body::opt_bool(&data, "allows_public_repositories")? {
                g.allow_public = p;
            }
            if let Some(w) = body::opt_bool(&data, "restricted_to_workflows")? {
                g.restricted_to_workflows = w;
            }
            if let Some(w) = Self::workflows(&*b, &s, Json::opt_str_list(&data, "selected_workflows")?)? {
                g.selected_workflow_refs = w;
            }
            g.name = name;
            let g = b.runners().update_group(Self::owner(&s), g).await.map_err(upstream)?.ok_or_else(ApiError::not_found)?;
            Ok(json(200, &Self::group_body(&*b, &s, &g)))
        })
        .await
    }

    /// actions/delete-self-hosted-runner-group-from-org (G:165-198;
    /// `ensure_no_runners_in_group`, actions_runners_helper.rb:72-81).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn delete_group<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let id = Self::id(&r, "group_id");
            let g = b
                .runners()
                .get_group(Self::owner(&s), id)
                .await
                .map_err(upstream)?
                .ok_or_else(|| ApiError::new(404, "Runner group does not exist."))?;
            if g.inherited {
                return Err(Fail::errors(403, INHERITED));
            }
            let runners = b.runners().list_runners(Self::owner(&s)).await.map_err(upstream)?;
            if runners.iter().any(|x| Self::group_of(x) == g.id) {
                return Err(ApiError::validation(
                    "This group cannot be deleted because it contains runners. Please remove or move them to another group before proceeding.",
                )
                .into());
            }
            if !b.runners().delete_group(Self::owner(&s), g.id).await.map_err(upstream)? {
                return Err(ApiError::not_found().into());
            }
            Ok(empty(204))
        })
        .await
    }

    /// actions/list-self-hosted-runners-in-group-for-org (G:300-327).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list_group_runners<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let g = Self::group(&*b, &s, Self::id(&r, "group_id")).await?;
            let mut all = b.runners().list_runners(Self::owner(&s)).await.map_err(upstream)?;
            all.retain(|x| Self::group_of(x) == g.id);
            let url = format!("{}/organizations/{}/actions/runner-groups/{}/runners", b.config().api_base, s.org.id.0, g.id);
            Ok(Self::runners_page(&all, &r, url))
        })
        .await
    }

    fn runners_page(all: &[Runner], r: &Req, url: String) -> Response {
        let (page, link) = paginate(all, r, url, 30, 100);
        #[derive(Serialize)]
        struct Body {
            total_count: usize,
            runners: Vec<RunnerBody>,
        }
        with_link(json(200, &Body { total_count: all.len(), runners: page.iter().map(|x| runner_body(false, x)).collect() }), link)
    }

    /// actions/set-self-hosted-runners-in-group-for-org (G:329-345): the
    /// listed runners join the group; the others in it go back to the
    /// default group.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn set_group_runners<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let ids = Json::req_ids(&body::object(&r.body)?, "runners")?;
            let g = Self::own_group(&*b, &s, Self::id(&r, "group_id")).await?;
            let runners = b.runners().list_runners(Self::owner(&s)).await.map_err(upstream)?;
            if runners.iter().any(|x| x.inherited && ids.contains(&x.id)) {
                return Err(Fail::errors(403, INHERITED));
            }
            for x in runners.iter().filter(|x| !x.inherited) {
                if ids.contains(&x.id) {
                    b.runners().move_runner(Self::owner(&s), x.id, g.id).await.map_err(upstream)?;
                } else if Self::group_of(x) == g.id {
                    b.runners().move_runner(Self::owner(&s), x.id, DEFAULT_GROUP_ID).await.map_err(upstream)?;
                }
            }
            Ok(empty(204))
        })
        .await
    }

    /// actions/add-self-hosted-runner-to-group-for-org (G:347-363).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn add_group_runner<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let g = Self::own_group(&*b, &s, Self::id(&r, "group_id")).await?;
            let x = Self::own_runner(&*b, &s, r.p("runner_id")).await?;
            b.runners().move_runner(Self::owner(&s), x.id, g.id).await.map_err(upstream)?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/remove-self-hosted-runner-from-group-for-org (G:365-381):
    /// the runner goes back to the default group.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn remove_group_runner<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let g = Self::own_group(&*b, &s, Self::id(&r, "group_id")).await?;
            let x = Self::own_runner(&*b, &s, r.p("runner_id")).await?;
            if Self::group_of(&x) != g.id {
                return Err(ApiError::not_found().into());
            }
            b.runners().move_runner(Self::owner(&s), x.id, DEFAULT_GROUP_ID).await.map_err(upstream)?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/list-repo-access-to-self-hosted-runner-group-in-org
    /// (G:383-398): by full name, 30 per page.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list_group_repositories<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let g = Self::group(&*b, &s, Self::id(&r, "group_id")).await?;
            let repos: Vec<Value> =
                s.repositories(&*b).into_iter().filter(|x| g.selected_repository_ids.contains(&x.id)).map(|x| x.json).collect();
            let url = format!("{}/organizations/{}/actions/runner-groups/{}/repositories", b.config().api_base, s.org.id.0, g.id);
            let (page, link) = paginate(&repos, &r, url, 30, 100);
            Ok(with_link(json(200, &serde_json::json!({ "total_count": repos.len(), "repositories": page })), link))
        })
        .await
    }

    /// actions/set-repo-access-to-self-hosted-runner-group-in-org (G:400-417).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn set_group_repositories<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let ids = Json::req_ids(&body::object(&r.body)?, "selected_repository_ids")?;
            let mut g = Self::own_group(&*b, &s, Self::id(&r, "group_id")).await?;
            g.selected_repository_ids = s.own_ids(&*b, &ids);
            b.runners().update_group(Self::owner(&s), g).await.map_err(upstream)?.ok_or_else(ApiError::not_found)?;
            Ok(empty(204))
        })
        .await
    }

    /// One repository (G:419-470): `find_repo!`, then 422 unless the
    /// organization owns it.
    async fn change_repository<B: ActionsBackend>(b: Arc<B>, r: Req, add: bool) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let repo = parse_repo_id(r.p("repository_id"))?;
            b.directory().get(repo).await.ok_or_else(ApiError::not_found)?;
            if b.repo_org(repo) != Some(s.org.id.0) {
                return Err(ApiError::status(422).into());
            }
            let mut g = Self::own_group(&*b, &s, Self::id(&r, "group_id")).await?;
            g.selected_repository_ids.retain(|x| *x != repo.get());
            if add {
                g.selected_repository_ids.push(repo.get());
            }
            b.runners().update_group(Self::owner(&s), g).await.map_err(upstream)?.ok_or_else(ApiError::not_found)?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/add-repo-access-to-self-hosted-runner-group-in-org.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn add_group_repository<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::change_repository(b, r, true).await
    }

    /// actions/remove-repo-access-to-self-hosted-runner-group-in-org.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn remove_group_repository<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::change_repository(b, r, false).await
    }

    async fn token<B: ActionsBackend>(b: Arc<B>, r: Req, kind: RunnerTokenKind) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let user = s.principal.actor_id().ok_or_else(|| ApiError::new(401, "Requires authentication"))?;
            let t = service::issue_runner_token(b.signer(), Self::owner(&s), user, kind, b.now()).await.map_err(domain)?;
            #[derive(Serialize)]
            struct Body {
                token: String,
                expires_at: String,
            }
            Ok(json(201, &Body { token: t.token, expires_at: time_ms(t.expires_at) }))
        })
        .await
    }

    /// actions/create-registration-token-for-org (N:17-40): a one-hour
    /// token that registers a runner for the organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn registration_token<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::token(b, r, RunnerTokenKind::Registration).await
    }

    /// actions/create-remove-token-for-org (N:106-128): a one-hour token
    /// that only removes runners of the organization.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn remove_token<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::token(b, r, RunnerTokenKind::Removal).await
    }

    /// actions/list-self-hosted-runners-for-org (N:185-217): `name`
    /// filters by exact name.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list_runners<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let mut all = b.runners().list_runners(Self::owner(&s)).await.map_err(upstream)?;
            if let Some(name) = r.q("name").filter(|n| !n.is_empty()) {
                all.retain(|x| x.name == name);
            }
            let url = format!("{}/organizations/{}/actions/runners", b.config().api_base, s.org.id.0);
            Ok(Self::runners_page(&all, &r, url))
        })
        .await
    }

    /// actions/get-self-hosted-runner-for-org (N:219-246).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn get_runner<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            let x = Self::runner(&*b, &s, r.p("runner_id")).await?;
            Ok(json(200, &runner_body(false, &x)))
        })
        .await
    }

    /// actions/delete-self-hosted-runner-from-org (N:78-103).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn delete_runner<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let x = Self::own_runner(&*b, &s, r.p("runner_id")).await?;
            b.runners().delete_runner(Self::owner(&s), x.id).await.map_err(upstream)?;
            Ok(empty(204))
        })
        .await
    }

    /// actions/list-labels-for-self-hosted-runner-for-org (N:248-266).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn list_labels<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, READ).await?;
            Ok(labels_response(&Self::runner(&*b, &s, r.p("runner_id")).await?))
        })
        .await
    }

    /// The label writes (N:268-346; actions_runner_labels_helper.rb).
    async fn labels<B: ActionsBackend>(b: Arc<B>, r: Req, op: LabelOp) -> Response {
        Reply::run(b.config(), async {
            let s = OrgScope::enter(&*b, &r, WRITE).await?;
            let x = Self::own_runner(&*b, &s, r.p("runner_id")).await?;
            let (add, remove) = match op {
                LabelOp::Add => (sanitize_labels(&body::req_str_list(&body::object(&r.body)?, "labels")?), Vec::new()),
                LabelOp::Set => (sanitize_labels(&body::req_str_list(&body::object(&r.body)?, "labels")?), custom_ids(&x)),
                LabelOp::RemoveAll => (Vec::new(), custom_ids(&x)),
                LabelOp::Remove => (Vec::new(), vec![x.label_to_remove(r.p("name").trim()).map_err(domain)?]),
            };
            let x = b.runners().update_labels(Self::owner(&s), x.id, add, remove).await.map_err(upstream)?;
            Ok(labels_response(&x))
        })
        .await
    }

    /// actions/add-custom-labels-to-self-hosted-runner-for-org.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn add_labels<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::labels(b, r, LabelOp::Add).await
    }

    /// actions/set-custom-labels-for-self-hosted-runner-for-org.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn set_labels<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::labels(b, r, LabelOp::Set).await
    }

    /// actions/remove-all-custom-labels-from-self-hosted-runner-for-org.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn remove_all_labels<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::labels(b, r, LabelOp::RemoveAll).await
    }

    /// actions/remove-custom-label-from-self-hosted-runner-for-org.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The response.
    pub async fn remove_label<B: ActionsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        Self::labels(b, r, LabelOp::Remove).await
    }
}

/// A runner label write.
#[derive(Clone, Copy)]
enum LabelOp {
    Add,
    Set,
    RemoveAll,
    Remove,
}
