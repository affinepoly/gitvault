//! `gitvault_core::ports::RulesetStore` over the legacy ruleset tables
//! (`schemas/rulesets`).
//!
//! # What is loaded
//!
//! `RefRulesetRuleProvider#load_rulesets`
//! (packages/branch_protections/app/models/rule_engine/rule_providers/ref_ruleset_rule_provider.rb:17-20):
//! the branch and tag rulesets of the repository and of its inherited sources,
//! `inherited_sources` (packages/repositories/app/public/repositories/domain/rulesets.rb:78-106):
//! the owner if it is an organization, and that organization's business.
//! Loaded in `order(source_type: :desc)`
//! (packages/rule_engine/app/public/rule_engine/ruleset_accessor_base.rb:105-111), then `id`.
//!
//! Inherited rulesets only apply if their conditions match the repository
//! (`applies_to_source?`): organization rulesets need a repository condition
//! that matches (packages/branch_protections/app/models/ruleset_definitions/source_organization.rb:82-89),
//! business rulesets need a matching repository **and** organization condition
//! (ruleset_definitions/source_business.rb:66-79). `satisfies_conditions?`
//! (packages/rule_engine/app/public/rule_engine/ruleset_base.rb:260-270) uses
//! the first condition of the target object; none means no match.
//! Conditions this adapter cannot evaluate (custom/system properties) count
//! as matching, and so does a `repository_ids`/`organization_ids` list with
//! an id it cannot decode: the ruleset applies (fail closed).
//!
//! # Mappings
//!
//! | Legacy | Core |
//! |---|---|
//! | `source_type` `Repository` | `Source::Repository` |
//! | `source_type` `User`/`Organization`, `Business` | `Source::Organization` (core has no business source; it only orders repository rulesets first) |
//! | `target` 0/1/2 | `Target::Branch`/`Tag`/`Push` ([`legacy::ruleset_target`]); 3, 4 are never loaded |
//! | `enforcement` 0/1/2 | `Disabled`/`Active`/`Evaluate` |
//! | `ref_name` condition `{include, exclude}` | `RefNameCondition` (no condition: `None`) |
//! | bypass `UserBypassActor` | `User(actor_id)` |
//! | bypass `RepositoryRoleBypassActor` | `roles` row: system `write`/`maintain`/`admin` -> `RepositoryRole(..)`, org-owned -> `Custom(id)`, missing or other system role -> `Unsupported` |
//! | bypass `OrganizationAdminBypassActor` | `OrganizationAdmin` |
//! | other known bypass types (team, integration, deploy key, enterprise, org role, migration) | `Unsupported` (never matches) |
//! | `bypass_mode` 0/1/2 | `Always`/`PullRequest`/`Exempt` |
//!
//! Rule types and parameters: see [`rule_from_config`].
//!
//! # Atomicity
//!
//! All `repositories`-keyspace reads (repository row, rulesets, rules,
//! conditions, bypass actors) run in one transaction, so a ruleset edited
//! concurrently is seen wholly before or wholly after (InnoDB consistent
//! snapshot at REPEATABLE READ). The business id (`usersd`) and role names
//! (`iam_abilities`) are separate reads.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;

use gitvault_core::ports::RulesetStore;
use gitvault_core::protection::RequiredStatusCheck;
use gitvault_core::rulesets::{
    BypassActor, BypassActorKind, NamePattern, PatternOperator, RefNameCondition, RepoRole, RepositoryRulesets, Rule,
    Ruleset, Source,
};
use gitvault_core::{RepoId, StorageError};
use serde_json::Value;
use sqlx::{MySql, Row, Transaction};

use crate::repos::account::business_of;
use crate::repos::legacy::{self, bypass_type as bt, condition_target as ct, source_type as st};
use crate::repos::repo::{read_row, DefaultBranchSource, NoDefaultBranch, RepoRow, REPO_COLUMNS};
use crate::repos::{bad_data, map_error, Pools};

// ---------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RulesetRow {
    pub id: u64,
    pub name: String,
    pub source_id: u64,
    pub source_type: String,
    pub enforcement: u8,
    pub target: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleRow {
    pub ruleset_id: u64,
    pub rule_type: String,
    pub parameters: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConditionRow {
    pub ruleset_id: u64,
    pub target: u8,
    pub parameters: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BypassRow {
    pub ruleset_id: u64,
    pub actor_id: Option<u64>,
    pub bypass_mode: u8,
    /// STI `type`.
    pub kind: String,
}

/// A `roles` row named by a `RepositoryRoleBypassActor`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleRow {
    pub name: Vec<u8>,
    pub owner_id: Option<u64>,
}

/// What the conditions are matched against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoTarget {
    pub id: u64,
    pub name: String,
    /// The owning organization (`id`, `login`), if the owner is one.
    pub org: Option<(u64, String)>,
}

// ---------------------------------------------------------------------------
// Pure mappings
// ---------------------------------------------------------------------------

fn parse_json(s: &str, what: &str) -> Result<Value, StorageError> {
    serde_json::from_str(s).map_err(|e| bad_data(format!("{what}: invalid JSON: {e}")))
}

/// Ruby truthiness: everything but `nil` and `false`.
fn truthy(v: Option<&Value>) -> bool {
    !matches!(v, None | Some(Value::Null) | Some(Value::Bool(false)))
}

/// A string array parameter. `nil` is empty; other shapes are bad data.
fn string_list(v: Option<&Value>, what: &str) -> Result<Vec<String>, StorageError> {
    match v {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| x.as_str().map(str::to_owned).ok_or_else(|| bad_data(format!("{what}: expected strings"))))
            .collect(),
        Some(_) => Err(bad_data(format!("{what}: expected an array"))),
    }
}

/// `MetadataPatternRule#evaluate_candidate`
/// (packages/branch_protections/app/models/rule_engine/metadata_pattern_rule.rb:80-105):
/// `starts_with`, `ends_with`, `contains`; any other operator uses the pattern
/// as a regex (`else regex = pattern`). `negate` goes through
/// `ActiveModel::Type::Boolean` (:147-149). A missing pattern with a
/// regex operator passes in legacy (`regex.nil?` -> success) and raises for
/// the others (`Regexp.escape(nil)`); neither is representable, so it is `None`.
pub fn name_pattern(p: &Value) -> Option<NamePattern> {
    let pattern = p.get("pattern").and_then(Value::as_str)?.to_owned();
    let operator = match p.get("operator").and_then(Value::as_str) {
        Some("starts_with") => PatternOperator::StartsWith,
        Some("ends_with") => PatternOperator::EndsWith,
        Some("contains") => PatternOperator::Contains,
        _ => PatternOperator::Regex,
    };
    Some(NamePattern { operator, pattern, negate: legacy::active_model_bool(p.get("negate")) })
}

/// `repository_rule_configurations` row -> `Rule`.
///
/// | `rule_type` (legacy `rule_name`, packages/branch_protections/app/models/rule_engine/rules/) | Parameters | Core |
/// |---|---|---|
/// | `creation` (creation_rule.rb:8) | - | `Creation` |
/// | `update` (update_rule.rb:8) | `update_allows_fetch_and_merge` (ignored: fork syncing is not an API ref write) | `Update` |
/// | `deletion` (deletion_rule.rb:8) | - | `Deletion` |
/// | `non_fast_forward` (non_fast_forward_rule.rb:8) | - | `NonFastForward` |
/// | `required_linear_history` (linear_history_rule.rb:8) | - | `RequiredLinearHistory` |
/// | `required_signatures` (required_signatures_rule.rb:11) | - | `RequiredSignatures` |
/// | `pull_request` (pull_request_rule.rb:13) | review settings (ignored: core fails closed on every direct write) | `PullRequest` |
/// | `required_status_checks` (required_status_checks_rule.rb:13) | `required_status_checks: [{context, integration_id}]` (:76, :108), `strict_required_status_checks_policy` (status_check_evaluator.rb:92, :107), `do_not_enforce_on_create` (:35); flags use Ruby truthiness | `RequiredStatusChecks { checks, strict, do_not_enforce_on_create }` |
/// | `required_deployments` (required_deployments_rule.rb:10) | `required_deployment_environments` (:36, :45) | `RequiredDeployments` |
/// | `merge_queue` (merge_queue_rule.rb:9) | queue settings (ignored) | `MergeQueue` |
/// | `branch_name_pattern`, `tag_name_pattern`, `commit_message_pattern`, `commit_author_email_pattern`, `committer_email_pattern` | `operator`, `pattern`, `negate` ([`name_pattern`]) | the matching `*Pattern` |
/// | anything else (`file_path_restriction`, `workflows`, `code_scanning`, ...) or a pattern without `pattern` | - | `Unsupported` (fails closed) |
///
/// `parameters` is nullable JSON; malformed JSON or a wrongly shaped list is a storage error.
pub fn rule_from_config(rule_type: &str, parameters: Option<&str>) -> Result<Rule, StorageError> {
    let what = format!("repository_rule_configurations.parameters ({rule_type})");
    let params = match parameters {
        Some(s) => parse_json(s, &what)?,
        None => Value::Null,
    };
    let unsupported = || Rule::Unsupported { rule_type: rule_type.to_owned() };
    let pattern = |f: fn(NamePattern) -> Rule| Ok(name_pattern(&params).map(f).unwrap_or_else(unsupported));
    match rule_type {
        "creation" => Ok(Rule::Creation),
        "update" => Ok(Rule::Update),
        "deletion" => Ok(Rule::Deletion),
        "non_fast_forward" => Ok(Rule::NonFastForward),
        "required_linear_history" => Ok(Rule::RequiredLinearHistory),
        "required_signatures" => Ok(Rule::RequiredSignatures),
        "pull_request" => Ok(Rule::PullRequest),
        "merge_queue" => Ok(Rule::MergeQueue),
        "required_status_checks" => {
            let checks = match params.get("required_status_checks") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(a)) => a.iter().map(|c| status_check(c, &what)).collect::<Result<_, _>>()?,
                Some(_) => return Err(bad_data(format!("{what}: required_status_checks is not an array"))),
            };
            Ok(Rule::RequiredStatusChecks {
                checks,
                strict: truthy(params.get("strict_required_status_checks_policy")),
                do_not_enforce_on_create: truthy(params.get("do_not_enforce_on_create")),
            })
        }
        "required_deployments" => Ok(Rule::RequiredDeployments {
            environments: string_list(params.get("required_deployment_environments"), &what)?,
        }),
        "branch_name_pattern" => pattern(Rule::BranchNamePattern),
        "tag_name_pattern" => pattern(Rule::TagNamePattern),
        "commit_message_pattern" => pattern(Rule::CommitMessagePattern),
        "commit_author_email_pattern" => pattern(Rule::CommitAuthorEmailPattern),
        "committer_email_pattern" => pattern(Rule::CommitterEmailPattern),
        _ => Ok(unsupported()),
    }
}

/// One `required_status_checks` entry: `{"context", "integration_id"}`
/// (`InMemoryRequiredStatusCheck.normalize_status_checks`,
/// packages/branch_protections/app/models/in_memory_required_status_check.rb:12-19).
fn status_check(c: &Value, what: &str) -> Result<RequiredStatusCheck, StorageError> {
    let context = c
        .get("context")
        .and_then(Value::as_str)
        .ok_or_else(|| bad_data(format!("{what}: status check without context")))?;
    let integration_id = match c.get("integration_id") {
        None | Some(Value::Null) => None,
        Some(Value::Number(n)) => Some(n.as_u64().ok_or_else(|| bad_data(format!("{what}: bad integration_id {n}")))?),
        Some(Value::String(s)) => Some(s.parse().map_err(|_| bad_data(format!("{what}: bad integration_id {s:?}")))?),
        Some(other) => return Err(bad_data(format!("{what}: bad integration_id {other}"))),
    };
    Ok(RequiredStatusCheck::new(context, integration_id))
}

/// `ref_name` condition parameters (`RefNameTarget#run_condition`,
/// packages/branch_protections/app/models/rule_engine/conditions/ref_name_target.rb).
pub fn ref_name_condition(params: &Value) -> Result<RefNameCondition, StorageError> {
    Ok(RefNameCondition {
        include: string_list(params.get("include"), "ref_name condition include")?,
        exclude: string_list(params.get("exclude"), "ref_name condition exclude")?,
    })
}

/// `match_include_exclude` (conditions/condition_target.rb:66-79) with
/// `~ALL` -> `*` and `File.fnmatch?(.., FNM_PATHNAME | FNM_DOTMATCH)`
/// (repository_name_target.rb, organization_name_target.rb).
pub fn name_condition_matches(params: &Value, name: &str) -> Result<bool, StorageError> {
    let tr = |v: Vec<String>| v.into_iter().map(|p| if p == "~ALL" { "*".to_owned() } else { p }).collect::<Vec<_>>();
    let include = tr(string_list(params.get("include"), "name condition include")?);
    let exclude = tr(string_list(params.get("exclude"), "name condition exclude")?);
    if include.is_empty() && exclude.is_empty() {
        return Ok(false);
    }
    let inc = include.is_empty() || include.iter().any(|p| legacy::fnmatch_dotmatch(p, name));
    let exc = exclude.iter().any(|p| legacy::fnmatch_dotmatch(p, name));
    Ok(inc && !exc)
}

/// `repository_ids` / `organization_ids` conditions
/// (repository_id_target.rb `run_condition`, organization_id_target.rb):
/// the list holds global relay ids. An id that cannot be decoded makes the
/// condition match (fail closed).
pub fn id_condition_matches(params: &Value, key: &str, type_name: &str, prefix: &str, id: u64) -> Result<bool, StorageError> {
    let ids = string_list(params.get(key), key)?;
    Ok(ids.iter().any(|g| legacy::decode_global_id(g, type_name, prefix).is_none_or(|v| v == id)))
}

/// Which object a condition target looks at (`ConditionTarget::TargetObject`).
fn target_object(t: u8) -> Result<&'static str, StorageError> {
    match t {
        ct::REF_NAME => Ok("ref"),
        ct::REPOSITORY_NAME | ct::REPOSITORY_ID | ct::REPOSITORY_PROPERTY => Ok("repository"),
        ct::ORGANIZATION_NAME | ct::ORGANIZATION_ID | ct::ORGANIZATION_PROPERTY => Ok("organization"),
        other => Err(bad_data(format!("repository_rule_conditions.target: unknown value {other}"))),
    }
}

/// `satisfies_conditions?` for one target object: the first condition of that
/// object decides; none means no match.
pub fn satisfies(conditions: &[(u8, Value)], object: &str, repo: &RepoTarget) -> Result<bool, StorageError> {
    let mut first = None;
    for (t, p) in conditions {
        if target_object(*t)? == object {
            first = Some((*t, p));
            break;
        }
    }
    let Some((t, p)) = first else { return Ok(false) };
    match t {
        ct::REPOSITORY_NAME => name_condition_matches(p, &repo.name),
        ct::REPOSITORY_ID => id_condition_matches(p, "repository_ids", "Repository", "R", repo.id),
        ct::ORGANIZATION_NAME => match &repo.org {
            Some((_, login)) => name_condition_matches(p, login),
            None => Ok(false),
        },
        ct::ORGANIZATION_ID => match &repo.org {
            Some((id, _)) => id_condition_matches(p, "organization_ids", "Organization", "O", *id),
            None => Ok(false),
        },
        // Custom, system and external properties are not available: fail closed.
        ct::REPOSITORY_PROPERTY | ct::ORGANIZATION_PROPERTY => Ok(true),
        _ => Ok(false),
    }
}

/// `applies_to_source?` for the repository.
pub fn applies(source_type: &str, conditions: &[(u8, Value)], repo: &RepoTarget) -> Result<bool, StorageError> {
    match source_type {
        st::REPOSITORY => Ok(true),
        st::USER | st::ORGANIZATION => satisfies(conditions, "repository", repo),
        st::BUSINESS => Ok(satisfies(conditions, "repository", repo)? && satisfies(conditions, "organization", repo)?),
        other => Err(bad_data(format!("repository_rulesets.source_type: unknown value {other:?}"))),
    }
}

fn source(source_type: &str) -> Result<Source, StorageError> {
    match source_type {
        st::REPOSITORY => Ok(Source::Repository),
        st::USER | st::ORGANIZATION | st::BUSINESS => Ok(Source::Organization),
        other => Err(bad_data(format!("repository_rulesets.source_type: unknown value {other:?}"))),
    }
}

/// Bypass actor row -> `BypassActor`. Unknown STI types are storage errors.
pub fn bypass_actor(row: &BypassRow, roles: &HashMap<u64, RoleRow>) -> Result<BypassActor, StorageError> {
    let mode = legacy::bypass_mode(row.bypass_mode)?;
    let kind = match row.kind.as_str() {
        bt::USER => row.actor_id.map(BypassActorKind::User).unwrap_or(BypassActorKind::Unsupported),
        bt::REPOSITORY_ROLE => match row.actor_id.and_then(|id| roles.get(&id).map(|r| (id, r))) {
            Some((id, r)) if r.owner_id.is_some() => BypassActorKind::RepositoryRole(RepoRole::Custom(id)),
            Some((_, r)) => match r.name.as_slice() {
                b"write" => BypassActorKind::RepositoryRole(RepoRole::Write),
                b"maintain" => BypassActorKind::RepositoryRole(RepoRole::Maintain),
                b"admin" => BypassActorKind::RepositoryRole(RepoRole::Admin),
                _ => BypassActorKind::Unsupported,
            },
            None => BypassActorKind::Unsupported,
        },
        bt::ORGANIZATION_ADMIN => BypassActorKind::OrganizationAdmin,
        bt::TEAM
        | bt::INTEGRATION
        | bt::ENTERPRISE_TEAM
        | bt::ENTERPRISE_OWNER
        | bt::DEPLOY_KEY
        | bt::REPOSITORY_MIGRATION
        | bt::ENTERPRISE_ROLE
        | bt::ORGANIZATION_ROLE => BypassActorKind::Unsupported,
        other => return Err(bad_data(format!("repository_ruleset_bypass_actors.type: unknown value {other:?}"))),
    };
    Ok(BypassActor { kind, mode })
}

/// Children of all loaded rulesets.
#[derive(Clone, Debug, Default)]
pub struct Children {
    pub rules: Vec<RuleRow>,
    pub conditions: Vec<ConditionRow>,
    pub bypass: Vec<BypassRow>,
    pub roles: HashMap<u64, RoleRow>,
}

/// Builds the rulesets that apply to `repo`, in load order. Pure.
pub fn build(rows: Vec<RulesetRow>, children: &Children, repo: &RepoTarget) -> Result<Vec<Ruleset>, StorageError> {
    let mut conds: BTreeMap<u64, Vec<(u8, Value)>> = BTreeMap::new();
    for c in &children.conditions {
        let v = parse_json(&c.parameters, "repository_rule_conditions.parameters")?;
        conds.entry(c.ruleset_id).or_default().push((c.target, v));
    }
    let mut out = Vec::new();
    for r in rows {
        let cs = conds.get(&r.id).map(Vec::as_slice).unwrap_or(&[]);
        if !applies(&r.source_type, cs, repo)? {
            continue;
        }
        let ref_name = match cs.iter().find(|(t, _)| *t == ct::REF_NAME) {
            Some((_, Value::Null)) => Some(RefNameCondition::default()),
            Some((_, p)) => Some(ref_name_condition(p)?),
            None => None,
        };
        let rules = children
            .rules
            .iter()
            .filter(|x| x.ruleset_id == r.id)
            .map(|x| rule_from_config(&x.rule_type, x.parameters.as_deref()))
            .collect::<Result<_, _>>()?;
        let bypass_actors = children
            .bypass
            .iter()
            .filter(|x| x.ruleset_id == r.id)
            .map(|x| bypass_actor(x, &children.roles))
            .collect::<Result<_, _>>()?;
        out.push(Ruleset {
            id: r.id,
            name: r.name,
            source: source(&r.source_type)?,
            target: legacy::ruleset_target(r.target)?,
            enforcement: legacy::ruleset_enforcement(r.enforcement)?,
            ref_name,
            bypass_actors,
            rules,
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Store
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct MysqlRulesetStore<B = NoDefaultBranch> {
    pools: Pools,
    heads: B,
}

impl MysqlRulesetStore<NoDefaultBranch> {
    pub fn new(pools: Pools) -> Self {
        Self { pools, heads: NoDefaultBranch }
    }
}

fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}

async fn fetch_children(tx: &mut Transaction<'static, MySql>, ids: &[u64]) -> Result<Children, StorageError> {
    let ph = placeholders(ids.len());
    let mut c = Children::default();

    let sql = format!(
        "SELECT repository_ruleset_id, rule_type, CAST(parameters AS CHAR) AS parameters \
         FROM repository_rule_configurations WHERE repository_ruleset_id IN ({ph}) ORDER BY id"
    );
    // Built from constants and placeholders only.
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for id in ids {
        q = q.bind(*id);
    }
    for r in q.fetch_all(&mut **tx).await.map_err(|e| map_error(&e, "repository_rule_configurations"))? {
        c.rules.push(
            (|| {
                Ok::<_, sqlx::Error>(RuleRow {
                    ruleset_id: r.try_get("repository_ruleset_id")?,
                    rule_type: r.try_get("rule_type")?,
                    parameters: r.try_get("parameters")?,
                })
            })()
            .map_err(|e| map_error(&e, "repository_rule_configurations"))?,
        );
    }

    let sql = format!(
        "SELECT repository_ruleset_id, target, CAST(parameters AS CHAR) AS parameters \
         FROM repository_rule_conditions WHERE repository_ruleset_id IN ({ph}) ORDER BY id"
    );
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for id in ids {
        q = q.bind(*id);
    }
    for r in q.fetch_all(&mut **tx).await.map_err(|e| map_error(&e, "repository_rule_conditions"))? {
        c.conditions.push(
            (|| {
                Ok::<_, sqlx::Error>(ConditionRow {
                    ruleset_id: r.try_get("repository_ruleset_id")?,
                    target: r.try_get("target")?,
                    parameters: r.try_get("parameters")?,
                })
            })()
            .map_err(|e| map_error(&e, "repository_rule_conditions"))?,
        );
    }

    let sql = format!(
        "SELECT repository_ruleset_id, actor_id, bypass_mode, type \
         FROM repository_ruleset_bypass_actors WHERE repository_ruleset_id IN ({ph}) ORDER BY id"
    );
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for id in ids {
        q = q.bind(*id);
    }
    for r in q.fetch_all(&mut **tx).await.map_err(|e| map_error(&e, "repository_ruleset_bypass_actors"))? {
        c.bypass.push(
            (|| {
                Ok::<_, sqlx::Error>(BypassRow {
                    ruleset_id: r.try_get("repository_ruleset_id")?,
                    actor_id: r.try_get("actor_id")?,
                    bypass_mode: r.try_get("bypass_mode")?,
                    kind: r.try_get("type")?,
                })
            })()
            .map_err(|e| map_error(&e, "repository_ruleset_bypass_actors"))?,
        );
    }
    Ok(c)
}

impl<B: DefaultBranchSource> MysqlRulesetStore<B> {
    pub fn with_default_branches(pools: Pools, heads: B) -> Self {
        Self { pools, heads }
    }

    async fn roles(&self, ids: &[u64]) -> Result<HashMap<u64, RoleRow>, StorageError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let sql = format!("SELECT id, name, owner_id FROM roles WHERE id IN ({})", placeholders(ids.len()));
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for id in ids {
            q = q.bind(*id);
        }
        let rows = q.fetch_all(&self.pools.abilities).await.map_err(|e| map_error(&e, "roles"))?;
        rows.iter()
            .map(|r| Ok((r.try_get("id")?, RoleRow { name: r.try_get("name")?, owner_id: r.try_get("owner_id")? })))
            .collect::<Result<_, sqlx::Error>>()
            .map_err(|e| map_error(&e, "roles"))
    }

    pub async fn rulesets_async(&self, repo: RepoId) -> Result<RepositoryRulesets, StorageError> {
        let mut tx = self.pools.repositories.begin().await.map_err(|e| map_error(&e, "transaction"))?;
        let sql = format!("SELECT {REPO_COLUMNS} FROM repositories r WHERE r.id = ? AND r.name IS NOT NULL AND r.active = 1");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(repo.get())
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "repositories"))?;
        let Some(row) = row else { return Ok(RepositoryRulesets::default()) };
        let row: RepoRow = read_row(&row)?;
        let org_id = (row.organization_id == Some(row.owner_id)).then_some(row.owner_id);
        let business = match org_id {
            Some(o) => business_of(&self.pools.users, o).await?,
            None => None,
        };
        let target = RepoTarget {
            id: row.id,
            name: row.name.clone(),
            org: org_id.map(|o| (o, row.owner_login.clone().unwrap_or_default())),
        };

        // 0 matches no source: ids start at 1.
        let rows = sqlx::query(
            "SELECT id, name, source_id, source_type, enforcement, target FROM repository_rulesets \
             WHERE target IN (?, ?) AND ( \
               (source_type = ? AND source_id = ?) \
               OR (source_type IN (?, ?) AND source_id = ?) \
               OR (source_type = ? AND source_id = ?)) \
             ORDER BY source_type DESC, id",
        )
        .bind(legacy::ruleset_target::BRANCH)
        .bind(legacy::ruleset_target::TAG)
        .bind(st::REPOSITORY)
        .bind(row.id)
        .bind(st::USER)
        .bind(st::ORGANIZATION)
        .bind(org_id.unwrap_or(0))
        .bind(st::BUSINESS)
        .bind(business.unwrap_or(0))
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| map_error(&e, "repository_rulesets"))?;
        let rows = rows
            .iter()
            .map(|r| {
                Ok(RulesetRow {
                    id: r.try_get("id")?,
                    name: r.try_get("name")?,
                    source_id: r.try_get("source_id")?,
                    source_type: r.try_get("source_type")?,
                    enforcement: r.try_get("enforcement")?,
                    target: r.try_get("target")?,
                })
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()
            .map_err(|e| map_error(&e, "repository_rulesets"))?;

        let mut children = if rows.is_empty() {
            Children::default()
        } else {
            let ids: Vec<u64> = rows.iter().map(|r| r.id).collect();
            fetch_children(&mut tx, &ids).await?
        };
        tx.commit().await.map_err(|e| map_error(&e, "commit"))?;

        let mut role_ids: Vec<u64> =
            children.bypass.iter().filter(|b| b.kind == bt::REPOSITORY_ROLE).filter_map(|b| b.actor_id).collect();
        role_ids.sort_unstable();
        role_ids.dedup();
        children.roles = self.roles(&role_ids).await?;

        let rulesets = build(rows, &children, &target)?;
        let default_branch = self.heads.default_branch(repo).await;
        Ok(RepositoryRulesets { default_branch, rulesets })
    }
}

impl<B: DefaultBranchSource> RulesetStore for MysqlRulesetStore<B> {
    fn rulesets(&self, repo: RepoId) -> impl Future<Output = Result<RepositoryRulesets, StorageError>> + Send + '_ {
        self.rulesets_async(repo)
    }
}

#[cfg(test)]
mod tests;
