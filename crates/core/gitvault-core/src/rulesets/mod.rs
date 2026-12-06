//! Repository rulesets: the non-legacy rule providers of the legacy rule
//! engine (`ref_ruleset`), evaluated next to classic branch protections.
//!
//! Sources (legacy, `/work/decoded`):
//! - `packages/branch_protections/app/models/rule_engine/rule_providers/ref_ruleset_rule_provider.rb`
//!   (branch and tag rulesets of the repository and its inherited sources)
//! - `.../rule_providers/git_ruleset_rule_provider.rb`, `.../repository_ruleset_rule_provider.rb`,
//!   `.../ruleset_rule_provider.rb` (matching, rule availability, bypass)
//! - `packages/rule_engine/app/public/rule_engine/ruleset_base.rb:287` (`bulk_filter_targetable`:
//!   disabled, required condition targets, target support)
//! - `packages/rule_engine/app/public/rule_engine/ruleset_accessor_base.rb:105` (load order:
//!   `order(source_type: :desc)`, so repository rulesets before organization ones)
//! - `.../rule_engine/conditions/ref_name_target.rb` (`~DEFAULT_BRANCH`, `~ALL`, include/exclude)
//! - `.../rule_engine/conditions/condition_target.rb:66` (`match_include_exclude`)
//! - `.../rule_engine/bypasses.rb`, `packages/branch_protections/app/models/*_bypass_actor.rb`
//! - `.../rule_engine/rules/*.rb` (each rule and its message)
//! - `packages/rule_engine/app/public/rule_engine/rule_run.rb` (evaluate mode results),
//!   `i_rule_run.rb:72` (`allowed?` / `failed?`), `i_rule_suite.rb:118,135` (bypass, `failure_messages`)
//! - `packages/refs/app/models/git/ref.rb:180-210,1299-1337` (`RepositoryRuleViolationError`, `check_rules`)
//!
//! Required status checks and the `pull_request` rule read [`RuleData`]
//! (status check oracle verdicts and the write origin). Rules that need data
//! the rewrite does not have yet (the merge queue, signatures, deployments,
//! commit metadata, regex patterns) **fail closed** with the legacy message
//! for the no-data case. Evaluate-mode rulesets are evaluated but never block.

use crate::protection::{
    self, fnmatch_pathname, ClassicRun, Facts, NeededFacts, Outcome, RequiredStatusCheck, RuleData,
    StatusCheckRequirement, UpdateKind,
};

#[cfg(test)]
mod tests;

/// Legacy `RepositoryRuleset#target`. Push rulesets run in the pre-receive
/// phase (`push_ruleset_rule_provider.rb:15`), which `Git::Ref#check_rules`
/// does not evaluate, so they never apply to API ref writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Branch,
    Tag,
    Push,
}

/// Legacy `RulesetBase` `enforcement` enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulesetEnforcement {
    Active,
    /// Evaluated and recorded, never blocks (`RuleRun.failure` gives `evaluate_failed`).
    Evaluate,
    /// Never matches (`bulk_filter_targetable` returns `[]`).
    Disabled,
}

/// Where the ruleset is defined. Repository rulesets load first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Repository,
    Organization,
}

/// Legacy `RepositoryRulesetBypassActor::BYPASS_MODES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BypassMode {
    /// `always` (`:any`).
    Always,
    /// Only when the update is a pull request merge. A direct ref write never is.
    PullRequest,
    /// The rule is skipped for the actor (`can_skip?`): no run at all.
    Exempt,
}

/// Built-in repository roles; custom roles are not modelled (never match).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepoRole {
    Write,
    Maintain,
    Admin,
    Custom(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BypassActorKind {
    /// `UserBypassActor`: the user, if they can write to the repository.
    User(u64),
    /// `RepositoryRoleBypassActor`.
    RepositoryRole(RepoRole),
    /// `OrganizationAdminBypassActor`. Organization membership is not
    /// modelled, so this never matches (fail closed).
    OrganizationAdmin,
    /// Teams, apps, deploy keys, enterprise and organization roles: not
    /// modelled, never match (fail closed).
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BypassActor {
    pub kind: BypassActorKind,
    pub mode: BypassMode,
}

/// The `ref_name` condition: full ref patterns (`refs/heads/main`), plus
/// `~DEFAULT_BRANCH` and `~ALL`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefNameCondition {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternOperator {
    StartsWith,
    EndsWith,
    Contains,
    Regex,
}

/// Parameters of a metadata pattern rule (`metadata_pattern_rule.rb`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamePattern {
    pub operator: PatternOperator,
    pub pattern: String,
    pub negate: bool,
}

/// One rule configuration of a ruleset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    Creation,
    Update,
    Deletion,
    NonFastForward,
    RequiredLinearHistory,
    RequiredSignatures,
    PullRequest,
    RequiredStatusChecks {
        checks: Vec<RequiredStatusCheck>,
        /// `strict_required_status_checks_policy`.
        strict: bool,
        do_not_enforce_on_create: bool,
    },
    RequiredDeployments { environments: Vec<String> },
    MergeQueue,
    BranchNamePattern(NamePattern),
    TagNamePattern(NamePattern),
    CommitMessagePattern(NamePattern),
    CommitAuthorEmailPattern(NamePattern),
    CommitterEmailPattern(NamePattern),
    /// A rule type this port does not evaluate (file paths, code scanning,
    /// workflows, ...). Fails closed with a non-legacy message.
    Unsupported { rule_type: String },
}

impl Rule {
    pub fn rule_type(&self) -> &str {
        match self {
            Rule::Creation => "creation",
            Rule::Update => "update",
            Rule::Deletion => "deletion",
            Rule::NonFastForward => "non_fast_forward",
            Rule::RequiredLinearHistory => "required_linear_history",
            Rule::RequiredSignatures => "required_signatures",
            Rule::PullRequest => "pull_request",
            Rule::RequiredStatusChecks { .. } => "required_status_checks",
            Rule::RequiredDeployments { .. } => "required_deployments",
            Rule::MergeQueue => "merge_queue",
            Rule::BranchNamePattern(_) => "branch_name_pattern",
            Rule::TagNamePattern(_) => "tag_name_pattern",
            Rule::CommitMessagePattern(_) => "commit_message_pattern",
            Rule::CommitAuthorEmailPattern(_) => "commit_author_email_pattern",
            Rule::CommitterEmailPattern(_) => "committer_email_pattern",
            Rule::Unsupported { rule_type } => rule_type,
        }
    }

    /// `supported_target_types` (`base_rule.rb:177` default `[:branch, :tag]`).
    fn available_for(&self, target: Target) -> bool {
        match self {
            Rule::PullRequest | Rule::MergeQueue | Rule::BranchNamePattern(_) => target == Target::Branch,
            Rule::TagNamePattern(_) => target == Target::Tag,
            _ => matches!(target, Target::Branch | Target::Tag),
        }
    }

    /// `CommitRule`s run in `CommitMetadataStrategy`, before the per-rule
    /// strategy (`generic_evaluator.rb:8`).
    fn is_commit_rule(&self) -> bool {
        matches!(
            self,
            Rule::BranchNamePattern(_)
                | Rule::TagNamePattern(_)
                | Rule::CommitMessagePattern(_)
                | Rule::CommitAuthorEmailPattern(_)
                | Rule::CommitterEmailPattern(_)
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ruleset {
    pub id: u64,
    pub name: String,
    pub source: Source,
    pub target: Target,
    pub enforcement: RulesetEnforcement,
    /// `None` means the ruleset has no `ref_name` condition and matches nothing.
    pub ref_name: Option<RefNameCondition>,
    pub bypass_actors: Vec<BypassActor>,
    pub rules: Vec<Rule>,
}

/// Everything the `RulesetStore` returns for one repository.
///
/// `rulesets` holds the repository's own rulesets and the organization
/// rulesets whose repository conditions already match this repository (legacy
/// `inherited_sources` plus `applies_to_source?`). Empty when the repository
/// does not support protected branches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepositoryRulesets {
    /// Short name of the default branch, for `~DEFAULT_BRANCH`. `None` makes
    /// `~DEFAULT_BRANCH` match in `include` and not in `exclude` (fail closed).
    pub default_branch: Option<String>,
    pub rulesets: Vec<Ruleset>,
}

/// What the actor may bypass with.
#[derive(Clone, Copy, Debug, Default)]
pub struct BypassContext {
    pub actor_id: Option<u64>,
    /// May write to the repository (`repo.writable_by?`, built-in `write` role).
    pub can_write: bool,
    /// Repository admin (built-in `admin`, and `maintain` by inheritance).
    pub is_admin: bool,
    /// Whether the update is a pull request merge (`WriteOrigin::PullRequestMerge`).
    pub is_pull_request: bool,
}

/// Legacy rule run results (`rule_run.rb:9`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunResult {
    Allowed,
    Failed,
    EvaluateAllowed,
    EvaluateFailed,
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub ruleset_id: u64,
    pub rule_type: String,
    pub result: RunResult,
    pub message: Option<String>,
    /// `can_bypass?`: the actor has an `always` bypass on the ruleset.
    pub bypassable: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evaluation {
    pub runs: Vec<Run>,
}

impl Evaluation {
    /// Any run with result `failed` (evaluate mode excluded).
    pub fn any_failed(&self) -> bool {
        self.runs.iter().any(|r| r.result == RunResult::Failed)
    }

    /// A failed run the actor cannot bypass.
    pub fn blocking(&self) -> bool {
        self.runs.iter().any(|r| r.result == RunResult::Failed && !r.bypassable)
    }

    /// `RuleSuite#failure_messages(prefix: nil)`: failed, non-bypassable runs,
    /// stripped, de-duplicated.
    pub fn failure_messages(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for r in &self.runs {
            if r.result != RunResult::Failed || r.bypassable {
                continue;
            }
            let Some(m) = &r.message else { continue };
            let m = m.trim().to_owned();
            if !out.contains(&m) {
                out.push(m);
            }
        }
        out
    }
}

/// `RepositoryRuleViolationError#generate_detailed_message` (`ref.rb:203`).
pub fn violation_message(messages: &[String]) -> String {
    const DEFAULT: &str = "Repository rule violations found";
    if messages.is_empty() {
        return DEFAULT.to_owned();
    }
    format!("{DEFAULT}\n\n{}\n\n", messages.join("\n\n"))
}

/// The combined result of both providers (`Git::Ref#check_rules`, `ref.rb:1326-1336`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Combined {
    Allowed,
    /// Only classic rules failed: `ProtectedBranchUpdateError`, `RuleSuite#message`.
    ProtectedBranch(String),
    /// Some ruleset rule failed (even a bypassable one): `RepositoryRuleViolationError`.
    RulesetViolation(String),
}

/// Every run of one legacy rule suite for a ref update: the ruleset runs and
/// the failed classic runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleSuite {
    pub rulesets: Evaluation,
    /// Failed `protected_branch` runs, in `generate_rules` order.
    pub classic: Vec<ClassicRun>,
}

impl RuleSuite {
    /// Legacy `failed_rule_types`: the rule type of every failed run
    /// (evaluate mode excluded), bypassable ones included, de-duplicated in
    /// suite order (rulesets first). What `mergeability::derive` takes.
    pub fn failed_rule_types(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let rs = self.rulesets.runs.iter().filter(|r| r.result == RunResult::Failed).map(|r| r.rule_type.as_str());
        for t in rs.chain(self.classic.iter().map(|r| r.rule_type)) {
            if !out.iter().any(|o| o == t) {
                out.push(t.to_owned());
            }
        }
        out
    }

    /// Legacy `can_bypass_rule_type?`: every failed run of this type is
    /// bypassable by the actor (and at least one failed).
    pub fn can_bypass_rule_type(&self, rule_type: &str) -> bool {
        let rs = self
            .rulesets
            .runs
            .iter()
            .filter(|r| r.result == RunResult::Failed && r.rule_type == rule_type)
            .map(|r| r.bypassable);
        let classic = self.classic.iter().filter(|r| r.rule_type == rule_type).map(|r| r.bypassable);
        let all: Vec<bool> = rs.chain(classic).collect();
        !all.is_empty() && all.into_iter().all(|b| b)
    }

    /// The classic outcome (`RuleSuite#message` of the classic runs).
    pub fn classic_outcome(&self) -> Outcome {
        protection::outcome(&self.classic)
    }

    /// The write decision with the legacy messages ([`combine`]).
    pub fn combined(&self) -> Combined {
        combine(&self.rulesets, self.classic_outcome())
    }
}

/// Combines the ruleset evaluation with the classic outcome. Legacy builds one
/// rule suite with the `ref_ruleset` runs before the `protected_branch` runs
/// (registration order, `rule_engine_accessor.rb:66,74`).
pub fn combine(rulesets: &Evaluation, classic: Outcome) -> Combined {
    let classic_message = match classic {
        Outcome::Allowed => None,
        Outcome::Rejected { message } => Some(message),
    };
    if !rulesets.blocking() && classic_message.is_none() {
        return Combined::Allowed;
    }
    if !rulesets.any_failed() {
        // `classic_message` is set here: nothing in the rulesets blocks.
        return Combined::ProtectedBranch(classic_message.unwrap_or_default());
    }
    let mut messages = rulesets.failure_messages();
    if let Some(m) = classic_message {
        // Deviation: the classic outcome only carries its joined message, which
        // includes its bypassable runs; legacy lists each non-bypassable run.
        let m = m.trim().to_owned();
        if !m.is_empty() && !messages.contains(&m) {
            messages.push(m);
        }
    }
    Combined::RulesetViolation(violation_message(&messages))
}

fn ref_type(ref_name: &str) -> &'static str {
    if ref_name.starts_with("refs/heads/") {
        "branch"
    } else if ref_name.starts_with("refs/tags/") {
        "tag"
    } else {
        "ref"
    }
}

/// `bulk_filter_targetable` for one ref: enforcement, target support, and the
/// `ref_name` condition.
pub fn ruleset_matches(ruleset: &Ruleset, ref_name: &str, default_branch: Option<&str>) -> bool {
    if ruleset.enforcement == RulesetEnforcement::Disabled {
        return false;
    }
    let ref_kind = match ruleset.target {
        Target::Branch if ref_name.starts_with("refs/heads/") => "branch",
        Target::Tag if ref_name.starts_with("refs/tags/") => "tag",
        _ => return false,
    };
    let Some(cond) = &ruleset.ref_name else { return false };
    ref_name_condition(cond, ref_name, ref_kind, default_branch)
}

/// `RefNameTarget#run_condition` and `match_include_exclude`.
fn ref_name_condition(cond: &RefNameCondition, ref_name: &str, ref_kind: &str, default_branch: Option<&str>) -> bool {
    if cond.include.is_empty() && cond.exclude.is_empty() {
        return false;
    }
    // `in_include` decides how an unknown default branch matches (fail closed).
    let matches = |pattern: &str, in_include: bool| -> bool {
        match pattern {
            "~ALL" => {
                let p = if ref_kind == "branch" { "refs/heads/**/*" } else { "refs/tags/**/*" };
                fnmatch_pathname(p, ref_name)
            }
            "~DEFAULT_BRANCH" if ref_kind == "branch" => match default_branch {
                Some(b) => fnmatch_pathname(&format!("refs/heads/{b}"), ref_name),
                None => in_include,
            },
            p => fnmatch_pathname(p, ref_name),
        }
    };
    let included = cond.include.is_empty() || cond.include.iter().any(|p| matches(p, true));
    let excluded = cond.exclude.iter().any(|p| matches(p, false));
    included && !excluded
}

/// Allowed bypass modes (`Bypasses#allowed_bypass_modes`).
fn allowed_modes(actors: &[BypassActor], ctx: &BypassContext) -> Vec<BypassMode> {
    if ctx.actor_id.is_none() {
        return Vec::new();
    }
    let mut modes = Vec::new();
    for a in actors {
        let ok = match a.kind {
            BypassActorKind::User(id) => ctx.can_write && ctx.actor_id == Some(id),
            BypassActorKind::RepositoryRole(RepoRole::Write) => ctx.can_write || ctx.is_admin,
            BypassActorKind::RepositoryRole(RepoRole::Maintain | RepoRole::Admin) => ctx.is_admin,
            BypassActorKind::RepositoryRole(RepoRole::Custom(_))
            | BypassActorKind::OrganizationAdmin
            | BypassActorKind::Unsupported => false,
        };
        if ok && !modes.contains(&a.mode) {
            modes.push(a.mode);
        }
    }
    modes
}

/// Rulesets that apply to `ref_name`, in legacy load order (repository first, stable).
fn applicable<'a>(set: &'a RepositoryRulesets, ref_name: &str) -> Vec<&'a Ruleset> {
    let mut v: Vec<&Ruleset> =
        set.rulesets.iter().filter(|r| ruleset_matches(r, ref_name, set.default_branch.as_deref())).collect();
    v.sort_by_key(|r| match r.source {
        Source::Repository => 0,
        Source::Organization => 1,
    });
    v
}

/// Whether `ignore_update_types` skips this rule for the update kind.
fn ignored(rule: &Rule, kind: UpdateKind) -> bool {
    use UpdateKind::*;
    match rule {
        Rule::Update | Rule::NonFastForward | Rule::PullRequest => matches!(kind, Creation | Deletion),
        Rule::RequiredStatusChecks { do_not_enforce_on_create: true, .. } => matches!(kind, Creation | Deletion),
        Rule::RequiredLinearHistory
        | Rule::RequiredSignatures
        | Rule::RequiredStatusChecks { .. }
        | Rule::RequiredDeployments { .. }
        | Rule::MergeQueue => kind == Deletion,
        _ => false,
    }
}

/// The `required_status_checks` configurations `evaluate_with` will look up
/// verdicts for, de-duplicated.
pub fn status_check_requirements(set: &RepositoryRulesets, ref_name: &str, kind: UpdateKind) -> Vec<StatusCheckRequirement> {
    let mut out: Vec<StatusCheckRequirement> = Vec::new();
    for rs in applicable(set, ref_name) {
        for rule in rs.rules.iter().filter(|r| r.available_for(rs.target)) {
            if let Rule::RequiredStatusChecks { checks, strict, .. } = rule {
                if checks.is_empty() || ignored(rule, kind) {
                    continue;
                }
                let req = StatusCheckRequirement { checks: checks.clone(), strict: *strict };
                if !out.contains(&req) {
                    out.push(req);
                }
            }
        }
    }
    out
}

/// Whether an applicable ruleset configures a merge queue for the ref (it
/// disables strict status checks, `EvalOptions::has_merge_queue`).
pub fn has_merge_queue(set: &RepositoryRulesets, ref_name: &str) -> bool {
    applicable(set, ref_name)
        .into_iter()
        .any(|rs| rs.rules.iter().any(|r| *r == Rule::MergeQueue && r.available_for(rs.target)))
}

/// Which git facts `evaluate` will read.
pub fn needed_facts(set: &RepositoryRulesets, ref_name: &str, kind: UpdateKind) -> NeededFacts {
    let mut needed = NeededFacts::default();
    for rs in applicable(set, ref_name) {
        for rule in rs.rules.iter().filter(|r| r.available_for(rs.target)) {
            match rule {
                Rule::NonFastForward if kind == UpdateKind::Update => needed.fast_forward = true,
                Rule::RequiredLinearHistory if kind != UpdateKind::Deletion => needed.merge_commits = true,
                _ => {}
            }
        }
    }
    needed
}

/// Evaluates every applicable ruleset rule for one ref update, with no
/// looked-up data (data-dependent rules fail closed).
pub fn evaluate(set: &RepositoryRulesets, ref_name: &str, facts: Facts, ctx: &BypassContext) -> Evaluation {
    evaluate_with(set, ref_name, facts, ctx, &RuleData::default())
}

/// Evaluates every applicable ruleset rule for one ref update.
pub fn evaluate_with(
    set: &RepositoryRulesets,
    ref_name: &str,
    facts: Facts,
    ctx: &BypassContext,
    data: &RuleData,
) -> Evaluation {
    let kind = facts.kind;
    struct Item<'a> {
        ruleset: &'a Ruleset,
        rule: &'a Rule,
        exempt: bool,
        bypassable: bool,
    }
    let mut items: Vec<Item> = Vec::new();
    for rs in applicable(set, ref_name) {
        let modes = allowed_modes(&rs.bypass_actors, ctx);
        let bypassable =
            modes.contains(&BypassMode::Always) || (ctx.is_pull_request && modes.contains(&BypassMode::PullRequest));
        let exempt = modes.contains(&BypassMode::Exempt);
        for rule in rs.rules.iter().filter(|r| r.available_for(rs.target)) {
            items.push(Item { ruleset: rs, rule, exempt, bypassable });
        }
    }

    // Runs come out grouped by rule implementation in order of first
    // appearance, commit-metadata rules first (`per_rule_strategy.rb`).
    let mut first_seen: Vec<String> = Vec::new();
    for i in &items {
        let t = i.rule.rule_type().to_owned();
        if !first_seen.contains(&t) {
            first_seen.push(t);
        }
    }
    items.sort_by_key(|i| {
        let t = i.rule.rule_type();
        (!i.rule.is_commit_rule(), first_seen.iter().position(|s| s == t).unwrap_or(usize::MAX))
    });

    // Required deployments are evaluated in bulk: the message names every
    // missing environment of every configuration (`required_deployments_rule.rb:78`).
    let mut missing_envs: Vec<String> = Vec::new();
    for i in &items {
        if let Rule::RequiredDeployments { environments } = i.rule {
            if !i.exempt && !ignored(i.rule, kind) {
                for e in environments {
                    if !missing_envs.contains(e) {
                        missing_envs.push(e.clone());
                    }
                }
            }
        }
    }

    let runs = items
        .into_iter()
        .map(|i| {
            let evaluate_mode = i.ruleset.enforcement == RulesetEnforcement::Evaluate;
            let rule_type = i.rule.rule_type().to_owned();
            if i.exempt {
                return Run { ruleset_id: i.ruleset.id, rule_type, result: RunResult::Skipped, message: None, bypassable: false };
            }
            let message = if ignored(i.rule, kind) { None } else { rule_failure(i.rule, ref_name, facts, data, &missing_envs) };
            let result = match (&message, evaluate_mode) {
                (None, false) => RunResult::Allowed,
                (None, true) => RunResult::EvaluateAllowed,
                (Some(_), false) => RunResult::Failed,
                (Some(_), true) => RunResult::EvaluateFailed,
            };
            Run { ruleset_id: i.ruleset.id, rule_type, result, message, bypassable: i.bypassable }
        })
        .collect();
    Evaluation { runs }
}

/// The failure message of one rule, or `None` if it passes.
fn rule_failure(rule: &Rule, ref_name: &str, facts: Facts, data: &RuleData, missing_envs: &[String]) -> Option<String> {
    use UpdateKind::*;
    let kind = facts.kind;
    match rule {
        // creation_rule.rb:24
        Rule::Creation => (kind == Creation).then(|| "Cannot create ref due to creations being restricted.".into()),
        // update_rule.rb:46. API writes are never fetch-and-merge (fork sync).
        Rule::Update => Some("Cannot update this protected ref.".into()),
        // deletion_rule.rb:28
        Rule::Deletion => (kind == Deletion).then(|| format!("Cannot delete this {}", ref_type(ref_name))),
        // non_fast_forward_rule.rb:56
        Rule::NonFastForward => (!facts.fast_forward).then(|| format!("Cannot force-push to this {}", ref_type(ref_name))),
        // linear_history_rule.rb:43
        Rule::RequiredLinearHistory => {
            facts.contains_merge_commit.then(|| "This branch must not contain merge commits.".into())
        }
        // required_signatures_rule.rb:91. Fail closed: no verification.
        Rule::RequiredSignatures => Some("Commits must have verified signatures.".into()),
        // pull_request_review_rule.rb:551-733: a merge passes when its review
        // decision is fulfilled; a direct write fails (`:645`).
        Rule::PullRequest => data.pull_request_failure(),
        // required_status_checks_rule.rb:47-73: the oracle's verdict, or every
        // check "expected" without one.
        Rule::RequiredStatusChecks { checks, strict, .. } => {
            data.status_check_failure(&StatusCheckRequirement { checks: checks.clone(), strict: *strict })
        }
        // required_deployments_rule.rb:82. Fail closed: no deployments are known.
        Rule::RequiredDeployments { environments } => (!environments.is_empty()).then(|| {
            let noun = if missing_envs.len() == 1 { "deployment" } else { "deployments" };
            format!("Missing successful active {} {noun}.", to_sentence(missing_envs))
        }),
        // merge_queue_rule.rb:234. Fail closed: no merge queue data.
        Rule::MergeQueue => Some("Changes must be made through the merge queue".into()),
        // branch_name_pattern_rule.rb:52: branch creations only.
        Rule::BranchNamePattern(p) => (kind == Creation && ref_name.starts_with("refs/heads/"))
            .then(|| pattern_failure("Branch name", p, ref_name.trim_start_matches("refs/heads/")))
            .flatten(),
        // tag_name_pattern_rule.rb:52: tag creations only.
        Rule::TagNamePattern(p) => (kind == Creation && ref_name.starts_with("refs/tags/"))
            .then(|| pattern_failure("Tag name", p, ref_name.trim_start_matches("refs/tags/")))
            .flatten(),
        // Commit metadata: no commit data, fail closed except on deletion
        // (metadata_pattern_rule.rb:91).
        Rule::CommitMessagePattern(p) => (kind != Deletion).then(|| pattern_message("Commit message", p)),
        Rule::CommitAuthorEmailPattern(p) => (kind != Deletion).then(|| pattern_message("Author email", p)),
        Rule::CommitterEmailPattern(p) => (kind != Deletion).then(|| pattern_message("Committer email", p)),
        Rule::Unsupported { rule_type } => {
            Some(format!("Rule '{rule_type}' is not supported by this server and fails closed."))
        }
    }
}

/// `MetadataPatternRule#evaluate_candidate` for a known value. A regex cannot
/// be evaluated here (no RE2), so it fails closed.
fn pattern_failure(description: &str, p: &NamePattern, value: &str) -> Option<String> {
    let matched = match p.operator {
        PatternOperator::StartsWith => value.starts_with(p.pattern.as_str()),
        PatternOperator::EndsWith => value.ends_with(p.pattern.as_str()),
        PatternOperator::Contains => value.contains(p.pattern.as_str()),
        PatternOperator::Regex => return Some(pattern_message(description, p)),
    };
    let success = if p.negate { !matched } else { matched };
    (!success).then(|| pattern_message(description, p))
}

/// `MetadataPatternRule#generate_evaluation_result` message.
fn pattern_message(description: &str, p: &NamePattern) -> String {
    let op = match p.operator {
        PatternOperator::StartsWith => "start with a matching pattern",
        PatternOperator::EndsWith => "end with a matching pattern",
        PatternOperator::Contains => "contain a matching pattern",
        PatternOperator::Regex => "match a given regex pattern",
    };
    let prefix = if p.negate { "must not" } else { "must" };
    format!("{description} {prefix} {op}: {}", p.pattern)
}

/// Ruby's `Array#to_sentence` with default connectors.
fn to_sentence(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}
