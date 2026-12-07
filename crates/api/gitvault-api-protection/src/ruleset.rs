//! The ruleset record the API reads and writes, the patch logic of
//! `RepositoryRulesets::HashParser.patch_repository_ruleset!`
//! (`packages/branch_protections/app/models/repository_rulesets/hash_parser.rb:52-96`),
//! and the projection onto `gitvault_core::rulesets::Ruleset`.

use serde_json::Value;

use gitvault_core::ids::RepoId;
use gitvault_core::protection::RequiredStatusCheck;
use gitvault_core::rulesets::{
    BypassActor, BypassActorKind, BypassMode, NamePattern, PatternOperator, RefNameCondition, RepoRole, Rule,
    Ruleset, RulesetEnforcement, Source, Target,
};

use crate::schema;
use crate::serial::{Json, Obj};

/// Where a ruleset is defined (`source_type`, `source_id`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RulesetSource {
    Repository(RepoId),
    Organization(u64),
}

impl RulesetSource {
    pub fn type_name(self) -> &'static str {
        match self {
            RulesetSource::Repository(_) => "Repository",
            RulesetSource::Organization(_) => "Organization",
        }
    }
    pub fn id(self) -> u64 {
        match self {
            RulesetSource::Repository(r) => r.get(),
            RulesetSource::Organization(o) => o,
        }
    }
}

/// `RepositoryRuleset` `enforcement` enum (`repository_ruleset.rb:41`), shown
/// through `ENFORCEMENT_DISPLAY_VALUES` (`ruleset_base.rb:15`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Enforcement {
    #[default]
    Disabled,
    Active,
    Evaluate,
}

impl Enforcement {
    pub fn display(self) -> &'static str {
        match self {
            Enforcement::Disabled => "disabled",
            Enforcement::Active => "active",
            Enforcement::Evaluate => "evaluate",
        }
    }
    pub fn from_display(s: &str) -> Option<Self> {
        match s {
            "disabled" => Some(Enforcement::Disabled),
            "active" => Some(Enforcement::Active),
            "evaluate" => Some(Enforcement::Evaluate),
            _ => None,
        }
    }
}

/// One condition (`repository_rule_conditions`): its target and parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub target: String,
    pub parameters: Json,
}

/// One rule configuration (`repository_rule_configurations`).
#[derive(Clone, Debug, PartialEq)]
pub struct RuleConfig {
    pub rule_type: String,
    /// With defaults applied, in stored order.
    pub parameters: Json,
}

impl RuleConfig {
    fn param(&self, name: &str) -> Option<Value> {
        match &self.parameters {
            Json::O(o) => o.get(name).map(Json::to_value),
            _ => None,
        }
    }
}

/// `RepositoryRulesetBypassActor` (`repository_ruleset_bypass_actors`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BypassActorRecord {
    pub actor_id: Option<u64>,
    pub actor_type: String,
    /// `always`, `pull_request` or `exempt` (the API names).
    pub bypass_mode: String,
}

/// A `repository_rulesets` row with its conditions, rules and bypass actors.
#[derive(Clone, Debug, PartialEq)]
pub struct RulesetRecord {
    /// 0 until stored.
    pub id: u64,
    pub source: RulesetSource,
    pub name: String,
    /// `branch`, `tag` or `push` (column default `branch`).
    pub target: String,
    pub enforcement: Enforcement,
    pub conditions: Vec<Condition>,
    pub rules: Vec<RuleConfig>,
    pub bypass_actors: Vec<BypassActorRecord>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl RulesetRecord {
    /// `source.rulesets.build`: the column defaults.
    pub fn new(source: RulesetSource) -> Self {
        Self {
            id: 0,
            source,
            name: String::new(),
            target: "branch".into(),
            enforcement: Enforcement::Disabled,
            conditions: Vec::new(),
            rules: Vec::new(),
            bypass_actors: Vec::new(),
            created_at: 0,
            updated_at: 0,
        }
    }

    pub fn condition(&self, target: &str) -> Option<&Condition> {
        self.conditions.iter().find(|c| c.target == target)
    }

    /// Whether an organization ruleset applies to a repository
    /// (`applies_to_source?`): its `repository_id` condition, or its
    /// `repository_name` condition (fnmatch on the name, `~ALL`, include then
    /// exclude). Without either condition it applies to nothing. Repository
    /// rulesets apply only to their own repository.
    pub fn applies_to_repo(&self, repo: RepoId, name: &str) -> bool {
        if let RulesetSource::Repository(r) = self.source {
            return r == repo;
        }
        if let Some(c) = self.condition("repository_id") {
            let v = c.parameters.to_value();
            return v
                .get("repository_ids")
                .and_then(Value::as_array)
                .is_some_and(|a| a.iter().any(|x| x.as_u64() == Some(repo.get())));
        }
        if let Some(c) = self.condition("repository_name") {
            let v = c.parameters.to_value();
            let list = |k: &str| -> Vec<String> {
                v.get(k)
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect())
                    .unwrap_or_default()
            };
            let m = |p: &str| {
                p == "~ALL" || gitvault_core::protection::fnmatch_pathname(&p.to_lowercase(), &name.to_lowercase())
            };
            let (inc, exc) = (list("include"), list("exclude"));
            if inc.is_empty() && exc.is_empty() {
                return false;
            }
            return (inc.is_empty() || inc.iter().any(|p| m(p))) && !exc.iter().any(|p| m(p));
        }
        false
    }

    /// The core model enforcement reads. Rules this port cannot evaluate
    /// become `Rule::Unsupported` (they fail closed).
    ///
    /// # Parameters:
    /// - `roles`: the preset repository roles, to read `RepositoryRole`
    ///   bypass actors by their `roles` id.
    pub fn to_core(&self, roles: &RoleNames) -> Ruleset {
        let target = match self.target.as_str() {
            "tag" => Target::Tag,
            "push" => Target::Push,
            _ => Target::Branch,
        };
        let ref_name = self.condition("ref_name").map(|c| {
            let v = c.parameters.to_value();
            let list = |k: &str| -> Vec<String> {
                v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default()
            };
            RefNameCondition { include: list("include"), exclude: list("exclude") }
        });
        Ruleset {
            id: self.id,
            name: self.name.clone(),
            source: match self.source {
                RulesetSource::Repository(_) => Source::Repository,
                RulesetSource::Organization(_) => Source::Organization,
            },
            target,
            enforcement: match self.enforcement {
                Enforcement::Disabled => RulesetEnforcement::Disabled,
                Enforcement::Active => RulesetEnforcement::Active,
                Enforcement::Evaluate => RulesetEnforcement::Evaluate,
            },
            ref_name,
            bypass_actors: self.bypass_actors.iter().map(|a| core_bypass_actor(a, roles)).collect(),
            rules: self.rules.iter().map(core_rule).collect(),
        }
    }
}

/// The preset repository roles by `roles` id, which is what a
/// `RepositoryRole` bypass actor's `actor_id` holds.
///
/// # Note
/// Legacy resolves the id against the `roles` row
/// (`RepositoryRole.find_by(owner_id: nil, id: actor_id)`,
/// repository_role_bypass_actor.rb:46), so the ids are whatever
/// `gitvault-admin setup` inserted: on a fresh database, `system_roles.yml`
/// order ([`RoleNames::system`]). Ids that are not a preset role are
/// custom (organization) roles.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoleNames {
    by_id: Vec<(u64, String)>,
}

impl RoleNames {
    /// Roles from `(id, name)` pairs, as the `roles` table holds them.
    ///
    /// # Parameters:
    /// - `pairs`: the preset roles.
    ///
    /// # Returns
    /// The table.
    pub fn new(pairs: impl IntoIterator<Item = (u64, String)>) -> Self {
        Self { by_id: pairs.into_iter().collect() }
    }

    /// The ids `gitvault-admin setup` gives the preset roles on a fresh
    /// database: `system_roles.yml` order, from 1.
    ///
    /// # Returns
    /// The table (read 1, write 2, admin 3, triage 4, triage_plus 5,
    /// maintain 6, ...).
    pub fn system() -> Self {
        Self::new(
            gitvault_setup::system_roles::SYSTEM_ROLES.iter().enumerate().map(|(i, r)| (i as u64 + 1, r.name.to_owned())),
        )
    }

    /// Whether the table is empty (no preset role is stored).
    ///
    /// # Returns
    /// `true` when there is no role.
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// The id of a preset role.
    ///
    /// # Parameters:
    /// - `name`: the role name, such as `admin`.
    ///
    /// # Returns
    /// The id, or None when the table has no such role.
    pub fn id_of(&self, name: &str) -> Option<u64> {
        self.by_id.iter().find(|(_, n)| n == name).map(|(i, _)| *i)
    }

    /// The role a bypass actor id names.
    ///
    /// # Parameters:
    /// - `id`: the `roles` id.
    ///
    /// # Returns
    /// `Write`, `Maintain` or `Admin` for those preset roles, `Custom(id)`
    /// for anything else (a custom role, or a preset role that cannot
    /// bypass, which then matches nobody).
    pub fn role(&self, id: u64) -> RepoRole {
        match self.by_id.iter().find(|(i, _)| *i == id).map(|(_, n)| n.as_str()) {
            Some("write") => RepoRole::Write,
            Some("maintain") => RepoRole::Maintain,
            Some("admin") => RepoRole::Admin,
            _ => RepoRole::Custom(id),
        }
    }
}

fn core_bypass_actor(a: &BypassActorRecord, roles: &RoleNames) -> BypassActor {
    let kind = match (a.actor_type.as_str(), a.actor_id) {
        ("User", Some(id)) => BypassActorKind::User(id),
        ("RepositoryRole", Some(id)) => BypassActorKind::RepositoryRole(roles.role(id)),
        ("OrganizationAdmin", _) => BypassActorKind::OrganizationAdmin,
        _ => BypassActorKind::Unsupported,
    };
    let mode = match a.bypass_mode.as_str() {
        "pull_request" => BypassMode::PullRequest,
        "exempt" => BypassMode::Exempt,
        _ => BypassMode::Always,
    };
    BypassActor { kind, mode }
}

fn pattern(r: &RuleConfig) -> NamePattern {
    let operator = match r.param("operator").as_ref().and_then(Value::as_str) {
        Some("starts_with") => PatternOperator::StartsWith,
        Some("ends_with") => PatternOperator::EndsWith,
        Some("contains") => PatternOperator::Contains,
        _ => PatternOperator::Regex,
    };
    NamePattern {
        operator,
        pattern: r.param("pattern").and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(),
        negate: r.param("negate").and_then(|v| v.as_bool()).unwrap_or(false),
    }
}

fn core_rule(r: &RuleConfig) -> Rule {
    match r.rule_type.as_str() {
        "creation" => Rule::Creation,
        "update" => Rule::Update,
        "deletion" => Rule::Deletion,
        "non_fast_forward" => Rule::NonFastForward,
        "required_linear_history" => Rule::RequiredLinearHistory,
        "required_signatures" => Rule::RequiredSignatures,
        "pull_request" => Rule::PullRequest,
        "required_status_checks" => {
            let checks = r
                .param("required_status_checks")
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|c| {
                    let ctx = c.get("context")?.as_str()?;
                    Some(RequiredStatusCheck::new(ctx, c.get("integration_id").and_then(Value::as_u64)))
                })
                .collect();
            Rule::RequiredStatusChecks {
                checks,
                strict: r.param("strict_required_status_checks_policy").and_then(|v| v.as_bool()).unwrap_or(false),
                do_not_enforce_on_create: r.param("do_not_enforce_on_create").and_then(|v| v.as_bool()).unwrap_or(false),
            }
        }
        "required_deployments" => Rule::RequiredDeployments {
            environments: r
                .param("required_deployment_environments")
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|e| e.as_str().map(str::to_owned))
                .collect(),
        },
        "merge_queue" => Rule::MergeQueue,
        "branch_name_pattern" => Rule::BranchNamePattern(pattern(r)),
        "tag_name_pattern" => Rule::TagNamePattern(pattern(r)),
        "commit_message_pattern" => Rule::CommitMessagePattern(pattern(r)),
        "commit_author_email_pattern" => Rule::CommitAuthorEmailPattern(pattern(r)),
        "committer_email_pattern" => Rule::CommitterEmailPattern(pattern(r)),
        other => Rule::Unsupported { rule_type: other.to_owned() },
    }
}

// ------------------------------------------------------------------ patching

/// Why a patch was refused, mapped as `update_repository_ruleset` maps
/// exceptions (`app/api/app/repository_rules_dependency.rb:10-33`).
#[derive(Clone, Debug, PartialEq)]
pub enum PatchError {
    /// `errors: e.message` (a single string): `InvalidTarget` and other
    /// `IRuleset::Error`s.
    Message(String),
    /// `errors: [...]` (strings): condition, rule, bypass actor and record
    /// validation.
    List(Vec<String>),
}

const BYPASS_TYPES: &[&str] = &["Integration", "OrganizationAdmin", "RepositoryRole", "Team", "DeployKey", "User"];

/// `RepositoryRulesetBypassActor.translate_bypass_actors` and the model's
/// validations (`repository_ruleset_bypass_actor.rb:89-117,246-262`). Actor
/// existence (teams, apps, users) is not checked here.
fn translate_bypass_actors(target: &str, items: &[Value]) -> Result<Vec<BypassActorRecord>, PatchError> {
    let mut out: Vec<BypassActorRecord> = Vec::new();
    for item in items {
        let actor_type = item.get("actor_type").and_then(Value::as_str).unwrap_or("").to_owned();
        let actor_id = item.get("actor_id").and_then(Value::as_u64);
        let mode = match item.get("bypass_mode") {
            None | Some(Value::Null) => "always".to_owned(),
            Some(v) => v.as_str().unwrap_or("").to_owned(),
        };
        let mut errs = Vec::new();
        if !BYPASS_TYPES.contains(&actor_type.as_str()) {
            errs.push("Actor type is invalid".to_owned());
        }
        if !["always", "pull_request", "exempt"].contains(&mode.as_str()) {
            errs.push("Bypass mode is invalid".to_owned());
        } else if mode == "pull_request" && target != "branch" {
            errs.push(format!("bypass mode must not be 'PULL_REQUEST' for {target} rulesets"));
        }
        if matches!(actor_type.as_str(), "Integration" | "RepositoryRole" | "Team" | "User") && actor_id.is_none() {
            errs.push(format!("actor_id is required for {actor_type}"));
        }
        if !errs.is_empty() {
            return Err(PatchError::List(errs));
        }
        let rec = BypassActorRecord {
            // `OrganizationAdmin` and `DeployKey` ignore the id.
            actor_id: if matches!(actor_type.as_str(), "OrganizationAdmin" | "DeployKey") { None } else { actor_id },
            actor_type,
            bypass_mode: mode,
        };
        // `upsert_bypass_actors` skips duplicates of an actor already processed.
        if !out.iter().any(|o| o.actor_type == rec.actor_type && o.actor_id == rec.actor_id) {
            out.push(rec);
        }
    }
    Ok(out)
}

/// What the request may change, with the facts validation needs.
pub struct PatchContext {
    /// Organization repositories and organizations support `evaluate`
    /// (`source_repository.rb:36`, the organization definitions).
    pub supports_evaluate: bool,
}

/// `patch_repository_ruleset!` on an in-memory copy: name, target and
/// enforcement when present, then conditions, bypass actors and rules
/// (each replaced wholesale when given), then the record validations.
pub fn patch(rec: &mut RulesetRecord, data: &serde_json::Map<String, Value>, ctx: &PatchContext) -> Result<(), PatchError> {
    let present = |k: &str| match data.get(k) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() => None,
        Some(Value::Array(a)) if a.is_empty() => None,
        Some(v) => Some(v),
    };
    // validate_target (hash_parser.rb:150-157)
    if let Some(t) = data.get("target").filter(|v| !v.is_null()) {
        let t = t.as_str().unwrap_or("");
        if !["branch", "tag", "push"].contains(&t) {
            // `InvalidTarget#message` (`i_ruleset.rb:159`).
            return Err(PatchError::Message(format!("'{t}' is not a valid target")));
        }
    }
    if let Some(n) = present("name") {
        rec.name = n.as_str().map(str::to_owned).unwrap_or_else(|| n.to_string());
    }
    if let Some(t) = present("target") {
        rec.target = t.as_str().unwrap_or("branch").to_owned();
    }
    if let Some(e) = present("enforcement") {
        let s = e.as_str().unwrap_or("");
        // An unknown value raises in the enum setter (an `IRuleset::Error`
        // path in legacy); OpenAPI normally refuses it first.
        rec.enforcement = Enforcement::from_display(s)
            .ok_or_else(|| PatchError::Message(format!("'{s}' is not a valid enforcement")))?;
    }
    let org = matches!(rec.source, RulesetSource::Organization(_));

    if let Some(conds) = data.get("conditions").filter(|v| !v.is_null()) {
        let Some(map) = conds.as_object() else {
            return Err(PatchError::Message("conditions must be an object".into()));
        };
        let mut out = Vec::new();
        for (target, params) in map {
            let Some(fields) = schema::condition_schema(target, org) else {
                return Err(PatchError::List(vec![format!("Invalid condition target: {target}")]));
            };
            let params = match params {
                Value::Object(m) => Value::Object(m.iter().filter(|(k, _)| *k != "type").map(|(k, v)| (k.clone(), v.clone())).collect()),
                other => other.clone(),
            };
            let errs = schema::validate_object(fields, &params);
            if !errs.is_empty() {
                return Err(PatchError::List(errs));
            }
            out.push(Condition { target: target.clone(), parameters: schema::with_defaults(fields, &params) });
        }
        rec.conditions = out;
    }

    if let Some(actors) = data.get("bypass_actors").filter(|v| !v.is_null()) {
        let items = actors.as_array().cloned().unwrap_or_default();
        rec.bypass_actors = translate_bypass_actors(&rec.target, &items)?;
    }

    if let Some(rules) = data.get("rules").filter(|v| !v.is_null()) {
        let items = rules.as_array().cloned().unwrap_or_default();
        let mut out: Vec<RuleConfig> = Vec::new();
        for item in &items {
            let rule_type = item.get("type").or_else(|| item.get("rule_type")).and_then(Value::as_str).unwrap_or("").to_owned();
            let Some((fields, targets)) = schema::rule_schema(&rule_type) else {
                return Err(PatchError::List(vec![format!("Invalid rule '{rule_type}': rule type is not supported")]));
            };
            let given = match item.get("parameters") {
                None | Some(Value::Null) => Value::Object(Default::default()),
                Some(v) => v.clone(),
            };
            let params = schema::with_defaults(fields, &given);
            let errs = schema::validate_object(fields, &params.to_value());
            if !errs.is_empty() {
                return Err(PatchError::List(vec![format!("Invalid rule '{rule_type}': {}", errs.join(", "))]));
            }
            if !targets.contains(&rec.target.as_str()) {
                return Err(PatchError::List(vec![format!(
                    "Invalid rule '{rule_type}': rule is not supported for {} rulesets",
                    rec.target
                )]));
            }
            let parameters = if fields.is_empty() { Json::O(Obj::default()) } else { params };
            // upsert_rules keys rules by type: a later entry replaces an earlier one.
            match out.iter_mut().find(|r| r.rule_type == rule_type) {
                Some(existing) => existing.parameters = parameters,
                None => out.push(RuleConfig { rule_type, parameters }),
            }
        }
        rec.rules = out;
    }

    // Record validations (`repository_ruleset.rb:28-30`, `ruleset_base.rb:368`),
    // as `RecordInvalid#full_messages`.
    rec.name = rec.name.trim().to_owned();
    if rec.name.is_empty() {
        return Err(PatchError::List(vec!["Name cannot be empty".into()]));
    }
    if rec.enforcement == Enforcement::Evaluate && !ctx.supports_evaluate {
        return Err(PatchError::List(vec![
            "Enforcement evaluate option is not supported on this plan. Please upgrade to Enterprise to enable it.".into(),
        ]));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn src() -> RulesetSource {
        RulesetSource::Repository(RepoId::new(1).unwrap())
    }

    fn data(v: Value) -> serde_json::Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn patch_builds_rules_with_defaults_and_core_projection() {
        let mut r = RulesetRecord::new(src());
        patch(
            &mut r,
            &data(json!({
                "name": " main ",
                "enforcement": "active",
                "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH"], "exclude": []}},
                "rules": [{"type": "deletion"}, {"type": "pull_request", "parameters": {"required_approving_review_count": 2}}],
                "bypass_actors": [{"actor_id": 3, "actor_type": "RepositoryRole"}]
            })),
            &PatchContext { supports_evaluate: false },
        )
        .unwrap();
        assert_eq!(r.name, "main");
        let core = r.to_core(&RoleNames::system());
        assert_eq!(core.rules, vec![Rule::Deletion, Rule::PullRequest]);
        assert_eq!(core.ref_name.unwrap().include, vec!["~DEFAULT_BRANCH"]);
        assert_eq!(core.bypass_actors[0].kind, BypassActorKind::RepositoryRole(RepoRole::Admin));
        assert_eq!(core.enforcement, RulesetEnforcement::Active);
    }

    #[test]
    fn patch_errors() {
        let ctx = PatchContext { supports_evaluate: false };
        let mut r = RulesetRecord::new(src());
        assert_eq!(
            patch(&mut r, &data(json!({"name": "x", "target": "nope"})), &ctx),
            Err(PatchError::Message("'nope' is not a valid target".into()))
        );
        assert_eq!(
            patch(&mut r, &data(json!({"name": "x", "rules": [{"type": "pull_request", "parameters": {"required_approving_review_count": 20}}]})), &ctx),
            Err(PatchError::List(vec!["Invalid rule 'pull_request': Expected 20 to be between 0 and 10".into()]))
        );
        assert_eq!(
            patch(&mut r, &data(json!({"name": "x", "target": "tag", "bypass_actors": [{"actor_id": 1, "actor_type": "User", "bypass_mode": "pull_request"}]})), &ctx),
            Err(PatchError::List(vec!["bypass mode must not be 'PULL_REQUEST' for tag rulesets".into()]))
        );
        assert_eq!(
            patch(&mut RulesetRecord::new(src()), &data(json!({"enforcement": "evaluate", "name": "x"})), &ctx),
            Err(PatchError::List(vec![
                "Enforcement evaluate option is not supported on this plan. Please upgrade to Enterprise to enable it.".into()
            ]))
        );
    }
}
