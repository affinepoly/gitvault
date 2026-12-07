//! Branch protection and ruleset REST endpoints.
//!
//! Ported from `app/api/repository_branches.rb:232-1051` (classic branch
//! protection: the protection itself, required status checks and their
//! contexts, push restrictions for users, teams and apps, pull request
//! review enforcement, required signatures, admin enforcement, and the
//! unreleased `push_control`) and `app/api/repository_rules.rb` (repository
//! and organization rulesets, rule suites, and the rules that apply to a
//! branch). JSON comes from `app/api/serializer/git_data_dependency.rb:413-645`,
//! `repositories_dependency.rb:1602-1660` and
//! `packages/branch_protections/app/models/repository_rulesets/hash_builder.rb`.
//!
//! Writes go through the [`ProtectionWriter`] and [`RulesetWriter`] ports.
//! Their records ([`model::ProtectionRecord`], [`ruleset::RulesetRecord`])
//! keep everything the API shows and project onto the core enforcement
//! models (`to_core`), so the in-memory adapters in [`memory`] also implement
//! `gitvault_core::ports::{ProtectionStore, RulesetStore}`: what this API
//! writes is what ref updates enforce.
//!
//! Paths are the legacy internal ones (`/repositories/{id}/...`,
//! `/organizations/{id}/...`). Two routers:
//!
//! - [`routes`]: rulesets, rule suites and `rules/branches/*`. These paths do
//!   not overlap with `gitvault-api`; mount with
//!   `.merge(gitvault_api_protection::routes::<B>().with_state(backend))`.
//! - [`branch_routes`]: one catch-all `/repositories/{id}/branches/{*rest}`
//!   for the protection suffixes, for running this crate on its own. It
//!   overlaps `gitvault-api`'s get-branch route, so a combined app must not
//!   merge it; it calls [`dispatch_branch_suffix`] instead (see its docs).

mod body;
mod handlers;
pub mod memory;
pub mod model;
mod rules_api;
pub mod ruleset;
pub mod schema;
mod serial;
mod views;

use std::future::Future;
use std::sync::Arc;

use axum::routing::get;
use axum::Router;

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::RepoInfo;
use gitvault_orgs::OrgStore;

pub use handlers::{dispatch_branch_suffix, BranchEndpoint};
pub use serial::Json;
use model::ProtectionRecord;
use ruleset::{RulesetRecord, RulesetSource};

/// Classic protection persistence (legacy `protected_branches` and its
/// children: `required_status_checks`, `review_dismissal_allowances`,
/// `branch_actor_allowances`, `required_deployments`, and the abilities that
/// hold push restrictions).
pub trait ProtectionWriter: Send + Sync {
    /// Every protection of the repository, ordered by id.
    fn list(&self, repo: RepoId) -> impl Future<Output = Result<Vec<ProtectionRecord>, StorageError>> + Send + '_;
    /// Inserts (`id == 0`, assigns the id) or replaces the row and all its
    /// children in one transaction. Returns the stored record. A second row
    /// with the same `(repo, name)` is `StorageError::Conflict`.
    fn save(&self, rec: ProtectionRecord) -> impl Future<Output = Result<ProtectionRecord, StorageError>> + Send + '_;
    /// Deletes the row and its children. `true` when a row was removed.
    fn delete(&self, repo: RepoId, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

/// Ruleset persistence (legacy `repository_rulesets`,
/// `repository_rule_conditions`, `repository_rule_configurations`,
/// `repository_ruleset_bypass_actors`, plus a `repository_ruleset_histories`
/// row per write).
pub trait RulesetWriter: Send + Sync {
    /// The rulesets defined on `source`, ordered by id.
    fn list(&self, source: RulesetSource) -> impl Future<Output = Result<Vec<RulesetRecord>, StorageError>> + Send + '_;
    /// Inserts (`id == 0`) or replaces, children included. Names are unique
    /// per source, case-insensitively: a clash is `StorageError::Conflict`.
    fn save(&self, rec: RulesetRecord) -> impl Future<Output = Result<RulesetRecord, StorageError>> + Send + '_;
    fn delete(&self, source: RulesetSource, id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_;
}

/// A user as `simple_user_hash` needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserSummary {
    pub id: u64,
    pub login: String,
    /// `User`, `Bot` or `Organization`.
    pub kind: String,
    pub site_admin: bool,
}

/// A team as `team_hash` needs it (`app/api/serializer/teams_dependency.rb:15-62`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamSummary {
    pub id: u64,
    pub node_id: String,
    pub organization_id: u64,
    pub org_login: String,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    /// `closed` or `secret`.
    pub privacy: String,
    /// `notifications_enabled` or `notifications_disabled`.
    pub notification_setting: String,
    /// `pull` when blank.
    pub permission: String,
    pub parent: Option<Box<TeamSummary>>,
}

/// A GitVault App as `integration_hash` needs it
/// (`app/api/serializer/integrations_dependency.rb:143-180`).
#[derive(Clone, Debug, PartialEq)]
pub struct AppSummary {
    pub id: u64,
    pub client_id: String,
    pub slug: String,
    pub node_id: String,
    pub owner: UserSummary,
    pub name: String,
    pub description: String,
    pub external_url: String,
    pub html_url: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// `default_permissions`, e.g. `{"contents": "read"}`, in order.
    pub permissions: Vec<(String, String)>,
    pub events: Vec<String>,
}

/// Users, teams and apps by name, for restrictions and allowances
/// (`User.where(login:)`, `repository.teams(immediate_only: false).where(slug:)`,
/// `Integration.where(slug:)`) and back by id for responses. Unknown names
/// are dropped, as legacy's `where` drops them.
pub trait ActorDirectory: Send + Sync {
    fn users_by_login<'a>(&'a self, logins: &'a [String]) -> impl Future<Output = Result<Vec<UserSummary>, StorageError>> + Send + 'a;
    fn users<'a>(&'a self, ids: &'a [u64]) -> impl Future<Output = Result<Vec<UserSummary>, StorageError>> + Send + 'a;
    /// Teams with access to the repository whose slug is listed.
    fn repo_teams_by_slug<'a>(&'a self, repo: RepoId, slugs: &'a [String]) -> impl Future<Output = Result<Vec<TeamSummary>, StorageError>> + Send + 'a;
    fn teams<'a>(&'a self, ids: &'a [u64]) -> impl Future<Output = Result<Vec<TeamSummary>, StorageError>> + Send + 'a;
    fn apps_by_slug<'a>(&'a self, slugs: &'a [String]) -> impl Future<Output = Result<Vec<AppSummary>, StorageError>> + Send + 'a;
    fn apps<'a>(&'a self, ids: &'a [u64]) -> impl Future<Output = Result<Vec<AppSummary>, StorageError>> + Send + 'a;
    /// `org.repositories.find_by(name:)`, for the rule suite filter.
    fn org_repository<'a>(&'a self, org: u64, name: &'a str) -> impl Future<Output = Result<Option<RepoId>, StorageError>> + Send + 'a;
}

/// Repository facts the endpoints check besides permissions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoPolicy {
    /// The owning organization (`in_organization?`), if any.
    pub owner_org: Option<u64>,
    /// `plan_supports?(:protected_branches)`.
    pub plan_supports_protected_branches: bool,
    /// `BranchProtectionsConfig#branch_protection_disabled?`.
    pub branch_protection_disabled: bool,
    /// `can_update_protected_branches?(current_user)` (the enterprise and
    /// organization "members can update protected branches" policy).
    pub can_update_protected_branches: bool,
    /// `squash_merge_allowed? || rebase_merge_allowed?`, for linear history.
    pub non_merge_strategy_allowed: bool,
    /// `plan_supports?(:codeowners)`: otherwise `require_code_owner_reviews`
    /// reads false.
    pub plan_supports_codeowners: bool,
    /// Evaluate-mode rulesets (`supports_evaluate_mode?`).
    pub supports_evaluate: bool,
}

impl Default for RepoPolicy {
    fn default() -> Self {
        Self {
            owner_org: None,
            plan_supports_protected_branches: true,
            branch_protection_disabled: false,
            can_update_protected_branches: true,
            non_merge_strategy_allowed: true,
            plan_supports_codeowners: true,
            supports_evaluate: false,
        }
    }
}

/// Organization plan facts for rulesets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrgPolicy {
    /// `plan_supports?(:protected_branches, visibility: :private)`.
    pub plan_supports_rulesets: bool,
    /// `plan_supports?(:enterprise_rulesets)` (rule suites, evaluate mode).
    pub plan_supports_enterprise_rulesets: bool,
}

impl Default for OrgPolicy {
    fn default() -> Self {
        Self { plan_supports_rulesets: true, plan_supports_enterprise_rulesets: true }
    }
}

pub trait PolicySource: Send + Sync {
    fn repo<'a>(&'a self, repo: &'a RepoInfo, actor: Option<u64>) -> impl Future<Output = Result<RepoPolicy, StorageError>> + Send + 'a;
    fn org(&self, org: u64) -> impl Future<Output = Result<OrgPolicy, StorageError>> + Send + '_;
}

/// One rule run of a rule suite, already in API terms (`rule_run_hash`,
/// `hash_builder.rb:278-325`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleEvaluation {
    /// `ruleset`, `protected_branch`, ...
    pub source_type: String,
    pub source_id: Option<u64>,
    pub source_name: Option<String>,
    /// `active`, `evaluate`, `deleted ruleset`.
    pub enforcement: String,
    /// `pass`, `fail`, `bypass`.
    pub result: String,
    pub rule_type: String,
    pub details: Option<String>,
}

/// A recorded rule suite (`Repositories::RuleSuite`), in API terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleSuite {
    pub id: u64,
    pub actor_id: Option<u64>,
    pub actor_name: Option<String>,
    pub before_sha: String,
    pub after_sha: String,
    pub ref_name: String,
    pub repository_id: u64,
    pub repository_name: String,
    pub pushed_at: i64,
    pub result: String,
    /// Shown only when the source has evaluate-mode rules.
    pub evaluation_result: Option<String>,
    pub rule_evaluations: Vec<RuleEvaluation>,
}

/// Filters of the rule suite lists (`check_rule_suite_filters`,
/// `repository_rules.rb:465-520`), validated.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleSuiteQuery {
    pub ref_name: Option<String>,
    pub actor_id: Option<u64>,
    /// `hour`, `day`, `week`, `month`.
    pub time_period: String,
    pub ruleset_id: Option<u64>,
    /// `all`, `pass`, `fail`, `bypass`.
    pub rule_suite_result: String,
    /// `all`, `active`, `evaluate`.
    pub evaluate_status: String,
    pub repository_id: Option<u64>,
    /// 1-based.
    pub page: u64,
    pub per_page: u64,
}

/// Recorded rule suites. Recording them (from ref updates) is outside this
/// crate.
pub trait RuleSuiteStore: Send + Sync {
    /// One page, newest first, and whether there is another page.
    fn list<'a>(&'a self, source: RulesetSource, q: &'a RuleSuiteQuery) -> impl Future<Output = Result<(Vec<RuleSuite>, bool), StorageError>> + Send + 'a;
    fn get(&self, source: RulesetSource, id: u64) -> impl Future<Output = Result<Option<RuleSuite>, StorageError>> + Send + '_;
}

/// Deployment settings.
#[derive(Clone, Debug)]
pub struct ProtectionSettings {
    /// `RULESET_LIMIT` (`packages/repositories/app/public/repositories/domain/rulesets.rb:52`).
    pub ruleset_limit: usize,
    /// `GitVault.url`, for `html_url` fields.
    pub web_base: String,
    /// Base of `avatar_url`.
    pub avatars_base: String,
}

impl Default for ProtectionSettings {
    fn default() -> Self {
        Self {
            ruleset_limit: 75,
            web_base: "https://gitvault.com".into(),
            avatars_base: "https://avatars.gitvaultusercontent.com".into(),
        }
    }
}

/// What the handlers need: the API backend (repositories, refs, authz,
/// authentication, config), organizations, and the ports above.
pub trait ProtectionBackend: Send + Sync + 'static {
    type Api: gitvault_api::Backend;
    type Orgs: OrgStore + Send + Sync;
    type Protections: ProtectionWriter;
    type Rulesets: RulesetWriter;
    type Actors: ActorDirectory;
    type Policy: PolicySource;
    type Suites: RuleSuiteStore;

    fn api(&self) -> &Self::Api;
    fn orgs(&self) -> &Self::Orgs;
    fn protections(&self) -> &Self::Protections;
    fn rulesets(&self) -> &Self::Rulesets;
    fn actors(&self) -> &Self::Actors;
    fn policy(&self) -> &Self::Policy;
    fn suites(&self) -> &Self::Suites;
    fn settings(&self) -> &ProtectionSettings;
    /// Unix seconds.
    fn now(&self) -> i64;

    /// The preset repository roles by id, for `RepositoryRole` bypass
    /// actors.
    ///
    /// # Returns
    /// The roles; by default the ids `gitvault-admin setup` assigns on a
    /// fresh database ([`ruleset::RoleNames::system`]).
    fn repository_roles(&self) -> ruleset::RoleNames {
        ruleset::RoleNames::system()
    }
}

/// Ruleset routes. Legacy operation ids in comments.
pub fn routes<B: ProtectionBackend>() -> Router<Arc<B>> {
    use rules_api::*;
    Router::new()
        // repos/get-repo-rulesets, repos/create-repo-ruleset
        .route("/repositories/{id}/rulesets", get(repo_list::<B>).post(repo_create::<B>))
        // repos/get-repo-rule-suites
        .route("/repositories/{id}/rulesets/rule-suites", get(repo_suites::<B>))
        // repos/get-repo-rule-suite
        .route("/repositories/{id}/rulesets/rule-suites/{suite_id}", get(repo_suite::<B>))
        // repos/get-repo-ruleset, repos/update-repo-ruleset, repos/delete-repo-ruleset
        .route(
            "/repositories/{id}/rulesets/{ruleset_id}",
            get(repo_get::<B>).put(repo_update::<B>).delete(repo_delete::<B>),
        )
        // repos/get-branch-rules
        .route("/repositories/{id}/rules/branches/{*branch}", get(branch_rules::<B>))
        // repos/get-org-rulesets, repos/create-org-ruleset
        .route("/organizations/{id}/rulesets", get(org_list::<B>).post(org_create::<B>))
        // repos/get-org-rule-suites
        .route("/organizations/{id}/rulesets/rule-suites", get(org_suites::<B>))
        // repos/get-org-rule-suite
        .route("/organizations/{id}/rulesets/rule-suites/{suite_id}", get(org_suite::<B>))
        // repos/get-org-ruleset, repos/update-org-ruleset, repos/delete-org-ruleset
        .route(
            "/organizations/{id}/rulesets/{ruleset_id}",
            get(org_get::<B>).put(org_update::<B>).delete(org_delete::<B>),
        )
}

/// The branch protection routes as one catch-all, for this crate on its own
/// (tests, or a deployment without `gitvault-api`'s branch routes). Paths
/// that are not a protection suffix answer 404.
pub fn branch_routes<B: ProtectionBackend>() -> Router<Arc<B>> {
    Router::new().route("/repositories/{id}/branches/{*rest}", axum::routing::any(handlers::branch_catch_all::<B>))
}
