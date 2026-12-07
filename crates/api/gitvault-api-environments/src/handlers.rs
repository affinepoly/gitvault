//! The handlers, one type per legacy file.

use std::sync::Arc;

use axum::extract::State;
use axum::http::{header, HeaderValue};
use axum::response::Response;
use serde::Serialize;

use gitvault_api::response::ApiError;
use gitvault_core::auth::Action;
use gitvault_core::ports::RepoInfo;
use gitvault_environments::{
    BranchPolicy, CandidateReviewer, Environment, EnvironmentName, EnvironmentStore, EnvironmentUpdate, PolicyName,
    ReviewersChange, Rule,
};

use crate::body::Schema;
use crate::request::{Fail, Reply, Req};
use crate::serial::{AppBody, PolicyBody, RuleBody, Serial};
use crate::EnvironmentsBackend;

/// `app/api/environments.rb`.
pub struct Environments;

impl Environments {
    /// repos/get-all-environments (`environments.rb:8`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// `{total_count, environments}`, 30 per page.
    pub async fn list<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, repo) = r.enter(&*b, Action::ReadActions).await?;
            let all = b.store().list(repo.id.get()).await.map_err(Fail::storage)?;
            let url = format!("{}/repositories/{}/environments", b.config().api_base, repo.id.get());
            let (page, link) = r.paginate(&all, url);
            #[derive(Serialize)]
            struct Body {
                total_count: usize,
                environments: Vec<crate::serial::EnvironmentBody>,
            }
            let body = Body { total_count: all.len(), environments: page.iter().map(|e| Serial::environment(&*b, &repo, e)).collect() };
            Ok(Reply::with_link(Reply::json(200, &body), link))
        };
        Reply::of(b.config(), res.await)
    }

    /// repos/get-environment (`environments.rb:25`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The environment with its built-in rules.
    pub async fn get_one<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, repo) = r.enter(&*b, Action::ReadActions).await?;
            let env = r.environment(&*b, &repo).await?;
            Ok(Reply::json(200, &Serial::environment(&*b, &repo, &env)))
        };
        Reply::of(b.config(), res.await)
    }

    /// repos/create-or-update-environment (`environments.rb:43`,
    /// `Environment.create_or_update_environment`): creates the
    /// environment when the stripped name is new, then applies the body
    /// step by step. A refused step answers 422 with its message; the
    /// steps before it stay saved, as in legacy.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// 200 with the environment.
    pub async fn put<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, repo) = r.enter(&*b, Action::EditRepo).await?;
            let body = Schema::environment(&r.body)?;
            let stripped = EnvironmentName::strip(r.p("environment")).to_owned();
            let store = b.store();
            let mut env = match store.find(repo.id.get(), stripped.clone()).await.map_err(Fail::storage)? {
                Some(e) => e,
                None => {
                    let name = EnvironmentName::parse(&stripped).map_err(|e| ApiError::validation(e.message()))?;
                    store.create(repo.id.get(), name.into_string(), b.now()).await.map_err(Fail::storage)?.0
                }
            };
            let update = EnvironmentUpdate {
                reviewers: body.reviewers.map(|requested| Self::reviewers(&*b, &repo, requested)),
                prevent_self_review: body.prevent_self_review,
                wait_timer: body.wait_timer,
                can_admins_bypass: body.can_admins_bypass,
                deployment_branch_policy: body.deployment_branch_policy,
            };
            let applied = update.apply(&mut env, b.now());
            let env = store.save(env).await.map_err(Fail::storage)?;
            applied.map_err(|e| ApiError::validation(e.message()))?;
            Ok(Reply::json(200, &Serial::environment(&*b, &repo, &env)))
        };
        Reply::of(b.config(), res.await)
    }

    /// `resolve_reviewers`: the entries that name a user or team, with
    /// whether each may approve.
    fn reviewers<B: EnvironmentsBackend>(
        b: &B,
        repo: &RepoInfo,
        requested: Vec<Option<gitvault_environments::Reviewer>>,
    ) -> ReviewersChange {
        if requested.is_empty() {
            return ReviewersChange::Remove;
        }
        ReviewersChange::Set(
            requested
                .into_iter()
                .flatten()
                .filter_map(|reviewer| b.reviewer(repo, reviewer).map(|can_approve| CandidateReviewer { reviewer, can_approve }))
                .collect(),
        )
    }

    /// repos/delete-an-environment (`environments.rb:63`). Its secrets and
    /// variables go with it.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// 204.
    pub async fn delete<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, repo) = r.enter(&*b, Action::EditRepo).await?;
            Schema::empty(&r.body)?;
            let env = r.environment(&*b, &repo).await?;
            if b.store().delete(repo.id.get(), env.id).await.map_err(Fail::storage)? {
                b.environment_deleted(repo.id.get(), env.id).await;
            }
            Ok(Reply::empty(204))
        };
        Reply::of(b.config(), res.await)
    }
}

/// `app/api/deployment_branch_policies.rb`. Every endpoint answers 404
/// unless the environment has a branch policy gate with custom policies.
pub struct Policies;

impl Policies {
    /// The environment and its custom policies.
    async fn enter<B: EnvironmentsBackend>(b: &B, r: &Req, action: Action) -> Result<(RepoInfo, Environment), Fail> {
        let (_, repo) = r.enter(b, action).await?;
        let env = r.environment(b, &repo).await?;
        if env.custom_policies().is_none() {
            return Err(ApiError::not_found().into());
        }
        Ok((repo, env))
    }

    /// The policy named by `branch_policy_id`.
    fn find<'a>(env: &'a Environment, r: &Req) -> Result<&'a BranchPolicy, Fail> {
        let id: Option<u64> = r.p("branch_policy_id").parse().ok();
        env.custom_policies()
            .and_then(|ps| ps.iter().find(|p| Some(p.id) == id))
            .ok_or_else(|| ApiError::not_found().into())
    }

    /// repos/list-deployment-branch-policies
    /// (`deployment_branch_policies.rb:6`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// `{total_count, branch_policies}`, 30 per page.
    pub async fn list<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (repo, env) = Self::enter(&*b, &r, Action::ReadActions).await?;
            let all: Vec<PolicyBody> = env.custom_policies().into_iter().flatten().map(Serial::policy).collect();
            let url = format!(
                "{}/repositories/{}/environments/{}/deployment-branch-policies",
                b.config().api_base,
                repo.id.get(),
                r.p("environment")
            );
            let (page, link) = r.paginate(&all, url);
            #[derive(Serialize)]
            struct Body {
                total_count: usize,
                branch_policies: Vec<PolicyBody>,
            }
            Ok(Reply::with_link(Reply::json(200, &Body { total_count: all.len(), branch_policies: page }), link))
        };
        Reply::of(b.config(), res.await)
    }

    /// repos/create-deployment-branch-policy
    /// (`deployment_branch_policies.rb:26`). An existing pattern of the
    /// same kind redirects (303) to the list.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// 200 with the new policy.
    pub async fn create<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (repo, mut env) = Self::enter(&*b, &r, Action::EditRepo).await?;
            let (name, is_tag) = Schema::branch_policy(&r.body, true)?;
            let wanted = PolicyName::new(&name, is_tag);
            let stored = wanted.stored();
            let policies = env.custom_policies_mut().ok_or_else(ApiError::not_found)?;
            if policies.iter().any(|p| p.stored_name == stored) {
                let url = format!(
                    "{}/repositories/{}/environments/{}/deployment-branch-policies",
                    b.config().api_base,
                    repo.id.get(),
                    r.p("environment")
                );
                let mut res = Reply::empty(303);
                if let Ok(v) = HeaderValue::from_str(&url) {
                    res.headers_mut().insert(header::LOCATION, v);
                }
                return Ok(res);
            }
            wanted.validate(policies).map_err(|e| ApiError::validation(e.message()))?;
            let now = b.now();
            policies.push(BranchPolicy { id: 0, stored_name: stored.clone(), created_at: now, updated_at: now });
            let env = b.store().save(env).await.map_err(Fail::storage)?;
            let created = env.custom_policies().and_then(|ps| ps.iter().find(|p| p.stored_name == stored)).ok_or_else(ApiError::not_found)?;
            Ok(Reply::json(200, &Serial::policy(created)))
        };
        Reply::of(b.config(), res.await)
    }

    /// repos/get-deployment-branch-policy
    /// (`deployment_branch_policies.rb:55`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The policy.
    pub async fn get_one<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, env) = Self::enter(&*b, &r, Action::ReadActions).await?;
            Ok(Reply::json(200, &Serial::policy(Self::find(&env, &r)?)))
        };
        Reply::of(b.config(), res.await)
    }

    /// repos/update-deployment-branch-policy
    /// (`deployment_branch_policies.rb:75`): renames the pattern; its kind
    /// stays.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// 200 with the policy.
    pub async fn update<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, mut env) = Self::enter(&*b, &r, Action::EditRepo).await?;
            let id = Self::find(&env, &r)?.id;
            let (name, _) = Schema::branch_policy(&r.body, false)?;
            let policies = env.custom_policies_mut().ok_or_else(ApiError::not_found)?;
            let is_tag = policies.iter().find(|p| p.id == id).is_some_and(BranchPolicy::is_tag);
            let wanted = PolicyName::new(&name, is_tag);
            let others: Vec<BranchPolicy> = policies.iter().filter(|p| p.id != id).cloned().collect();
            wanted.validate(&others).map_err(|e| ApiError::validation(e.message()))?;
            let now = b.now();
            if let Some(p) = policies.iter_mut().find(|p| p.id == id) {
                if p.stored_name != wanted.stored() {
                    p.stored_name = wanted.stored();
                    p.updated_at = now;
                }
            }
            let env = b.store().save(env).await.map_err(Fail::storage)?;
            let p = env.custom_policies().and_then(|ps| ps.iter().find(|p| p.id == id)).ok_or_else(ApiError::not_found)?;
            Ok(Reply::json(200, &Serial::policy(p)))
        };
        Reply::of(b.config(), res.await)
    }

    /// repos/delete-deployment-branch-policy
    /// (`deployment_branch_policies.rb:101`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// 204.
    pub async fn delete<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, mut env) = Self::enter(&*b, &r, Action::EditRepo).await?;
            let id = Self::find(&env, &r)?.id;
            if let Some(ps) = env.custom_policies_mut() {
                ps.retain(|p| p.id != id);
            }
            b.store().save(env).await.map_err(Fail::storage)?;
            Ok(Reply::empty(204))
        };
        Reply::of(b.config(), res.await)
    }
}

/// `app/api/deployment_protection_rules.rb`: custom rules (apps).
pub struct ProtectionRules;

impl ProtectionRules {
    /// repos/get-all-deployment-protection-rules
    /// (`deployment_protection_rules.rb:8`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// `{total_count, custom_deployment_protection_rules}`, unpaginated.
    pub async fn list<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, repo) = r.enter(&*b, Action::ReadActions).await?;
            let env = r.environment(&*b, &repo).await?;
            let rules: Vec<RuleBody> = env
                .custom_gates()
                .filter_map(|g| match g.rule {
                    Rule::Custom { integration_id } => Some(Serial::rule(&*b, repo.id, g.id, integration_id)),
                    _ => None,
                })
                .collect();
            #[derive(Serialize)]
            struct Body {
                total_count: usize,
                custom_deployment_protection_rules: Vec<RuleBody>,
            }
            Ok(Reply::json(200, &Body { total_count: rules.len(), custom_deployment_protection_rules: rules }))
        };
        Reply::of(b.config(), res.await)
    }

    /// repos/list-custom-deployment-rule-integrations
    /// (`deployment_protection_rules.rb:33`): the apps that could be
    /// enabled and are not (`available_disabled_custom_gate_apps`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// `{total_count, available_custom_deployment_protection_rule_integrations}`,
    /// 30 per page.
    pub async fn apps<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, repo) = r.enter(&*b, Action::ReadAdministration).await?;
            let env = r.environment(&*b, &repo).await?;
            let enabled = env.custom_integration_ids();
            let api = b.config().api_base.clone();
            let available: Vec<AppBody> =
                b.rule_apps(&repo).iter().filter(|a| !enabled.contains(&a.id)).map(|a| Serial::app(&api, Some(a))).collect();
            let url = format!(
                "{api}/repositories/{}/environments/{}/deployment_protection_rules/apps",
                repo.id.get(),
                r.p("environment")
            );
            let (page, link) = r.paginate(&available, url);
            #[derive(Serialize)]
            struct Body {
                total_count: usize,
                available_custom_deployment_protection_rule_integrations: Vec<AppBody>,
            }
            let body = Body { total_count: available.len(), available_custom_deployment_protection_rule_integrations: page };
            Ok(Reply::with_link(Reply::json(200, &body), link))
        };
        Reply::of(b.config(), res.await)
    }

    /// The custom gate named by `protection_rule_id`: its id and app.
    fn find(env: &Environment, r: &Req) -> Result<(u64, u64), Fail> {
        let id: Option<u64> = r.p("protection_rule_id").parse().ok();
        env.custom_gates()
            .find_map(|g| match g.rule {
                Rule::Custom { integration_id } if Some(g.id) == id => Some((g.id, integration_id)),
                _ => None,
            })
            .ok_or_else(|| ApiError::not_found().into())
    }

    /// repos/get-custom-deployment-protection-rule
    /// (`deployment_protection_rules.rb:58`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// The rule.
    pub async fn get_one<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, repo) = r.enter(&*b, Action::ReadActions).await?;
            let env = r.environment(&*b, &repo).await?;
            let (gate, app) = Self::find(&env, &r)?;
            Ok(Reply::json(200, &Serial::rule(&*b, repo.id, gate, app)))
        };
        Reply::of(b.config(), res.await)
    }

    /// repos/create-deployment-protection-rule
    /// (`deployment_protection_rules.rb:85`): enables an app installed on
    /// the repository that subscribes to `deployment_protection_rule`.
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// 201 with the rule.
    pub async fn create<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, repo) = r.enter(&*b, Action::EditRepo).await?;
            let mut env = r.environment(&*b, &repo).await?;
            let integration_id = Schema::protection_rule(&r.body)?;
            let unprocessable = |message: &str, code: &'static str| Fail::Errors {
                status: 422,
                message: message.to_owned(),
                errors: vec![("DeploymentProtectionRule", "integration_id", code)],
            };
            if integration_id.is_some_and(|id| env.custom_integration_ids().contains(&id)) {
                return Err(unprocessable("Custom deployment protection rule for this app already exists on this environment", "already_exists"));
            }
            let installation = integration_id.and_then(|id| b.rule_app_installation(&repo, id));
            let Some(installation) = installation else {
                return Err(unprocessable("App not installed on organization", "unprocessable"));
            };
            if !installation.on_repository {
                return Err(unprocessable("App not enabled for repository", "unprocessable"));
            }
            let app_id = installation.app.id;
            // Only apps that subscribe to the event become rules.
            if !b.rule_apps(&repo).iter().any(|a| a.id == app_id) || !env.add_custom_gate(app_id) {
                return Err(ApiError::not_found().into());
            }
            let env = b.store().save(env).await.map_err(Fail::storage)?;
            let gate = env
                .custom_gates()
                .find(|g| g.rule == Rule::Custom { integration_id: app_id })
                .map(|g| g.id)
                .ok_or_else(ApiError::not_found)?;
            Ok(Reply::json(201, &Serial::rule(&*b, repo.id, gate, app_id)))
        };
        Reply::of(b.config(), res.await)
    }

    /// repos/disable-deployment-protection-rule
    /// (`deployment_protection_rules.rb:152`).
    ///
    /// # Parameters:
    /// - `b`: the backend.
    /// - `r`: the request.
    ///
    /// # Returns
    /// 204.
    pub async fn delete<B: EnvironmentsBackend>(State(b): State<Arc<B>>, r: Req) -> Response {
        let res = async {
            let (_, repo) = r.enter(&*b, Action::EditRepo).await?;
            let mut env = r.environment(&*b, &repo).await?;
            let (gate, _) = Self::find(&env, &r)?;
            env.remove_gate(gate);
            b.store().save(env).await.map_err(Fail::storage)?;
            Ok(Reply::empty(204))
        };
        Reply::of(b.config(), res.await)
    }
}
