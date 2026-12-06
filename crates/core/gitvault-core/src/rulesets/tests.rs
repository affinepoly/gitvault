use super::*;
use crate::protection::{Facts, Outcome, UpdateKind};

fn rs(id: u64, include: &[&str], exclude: &[&str], rules: Vec<Rule>) -> Ruleset {
    Ruleset {
        id,
        name: format!("rs{id}"),
        source: Source::Repository,
        target: Target::Branch,
        enforcement: RulesetEnforcement::Active,
        ref_name: Some(RefNameCondition {
            include: include.iter().map(|s| s.to_string()).collect(),
            exclude: exclude.iter().map(|s| s.to_string()).collect(),
        }),
        bypass_actors: vec![],
        rules,
    }
}

fn set(rulesets: Vec<Ruleset>) -> RepositoryRulesets {
    RepositoryRulesets { default_branch: Some("main".into()), rulesets }
}

fn facts(kind: UpdateKind) -> Facts {
    Facts { kind, fast_forward: true, contains_merge_commit: false }
}

fn writer(id: u64) -> BypassContext {
    BypassContext { actor_id: Some(id), can_write: true, is_admin: false, is_pull_request: false }
}

fn messages(e: &Evaluation) -> Vec<String> {
    e.failure_messages()
}

#[test]
fn ref_name_condition_follows_legacy_include_exclude() {
    let d = Some("main");
    let r = rs(1, &["~DEFAULT_BRANCH"], &[], vec![]);
    assert!(ruleset_matches(&r, "refs/heads/main", d));
    assert!(!ruleset_matches(&r, "refs/heads/dev", d));
    let all = rs(1, &["~ALL"], &["refs/heads/wip/**/*"], vec![]);
    assert!(ruleset_matches(&all, "refs/heads/a/b", d));
    assert!(!ruleset_matches(&all, "refs/heads/wip/x", d));
    // Exclude only: everything else matches.
    assert!(ruleset_matches(&rs(1, &[], &["refs/heads/main"], vec![]), "refs/heads/dev", d));
    // Both empty, or no condition: nothing matches.
    assert!(!ruleset_matches(&rs(1, &[], &[], vec![]), "refs/heads/main", d));
    let mut none = rs(1, &["~ALL"], &[], vec![]);
    none.ref_name = None;
    assert!(!ruleset_matches(&none, "refs/heads/main", d));
    // Branch rulesets never match tags; tag rulesets never match branches.
    assert!(!ruleset_matches(&all, "refs/tags/v1", d));
    let mut tag = rs(1, &["~ALL"], &[], vec![]);
    tag.target = Target::Tag;
    assert!(ruleset_matches(&tag, "refs/tags/v1", d));
    assert!(!ruleset_matches(&tag, "refs/heads/main", d));
    // Push rulesets and disabled rulesets never apply to ref writes.
    let mut push = all.clone();
    push.target = Target::Push;
    assert!(!ruleset_matches(&push, "refs/heads/main", d));
    let mut off = all.clone();
    off.enforcement = RulesetEnforcement::Disabled;
    assert!(!ruleset_matches(&off, "refs/heads/main", d));
    // Unknown default branch fails closed.
    assert!(ruleset_matches(&r, "refs/heads/anything", None));
    assert!(ruleset_matches(&rs(1, &["~ALL"], &["~DEFAULT_BRANCH"], vec![]), "refs/heads/x", None));
}

#[test]
fn ref_rules_have_legacy_messages() {
    let s = set(vec![rs(1, &["~ALL"], &[], vec![Rule::Creation, Rule::Deletion, Rule::Update, Rule::NonFastForward])]);
    let ctx = writer(1);
    let e = evaluate(&s, "refs/heads/x", facts(UpdateKind::Creation), &ctx);
    assert_eq!(messages(&e), ["Cannot create ref due to creations being restricted."]);
    let e = evaluate(&s, "refs/heads/x", facts(UpdateKind::Deletion), &ctx);
    assert_eq!(messages(&e), ["Cannot delete this branch"]);
    let f = Facts { kind: UpdateKind::Update, fast_forward: false, contains_merge_commit: false };
    let e = evaluate(&s, "refs/heads/x", f, &ctx);
    assert_eq!(messages(&e), ["Cannot update this protected ref.", "Cannot force-push to this branch"]);
}

#[test]
fn data_rules_fail_closed_and_respect_ignored_update_types() {
    let rules = vec![
        Rule::RequiredSignatures,
        Rule::PullRequest,
        Rule::RequiredStatusChecks {
            checks: vec![RequiredStatusCheck::new("ci", None)],
            strict: false,
            do_not_enforce_on_create: true,
        },
        Rule::RequiredDeployments { environments: vec!["staging".into(), "prod".into()] },
        Rule::MergeQueue,
    ];
    let s = set(vec![rs(1, &["~ALL"], &[], rules)]);
    let e = evaluate(&s, "refs/heads/x", facts(UpdateKind::Update), &writer(1));
    assert_eq!(
        messages(&e),
        [
            "Commits must have verified signatures.",
            "Changes must be made through a pull request.",
            "Required status check \"ci\" is expected.",
            "Missing successful active staging and prod deployments.",
            "Changes must be made through the merge queue",
        ]
    );
    let e = evaluate(&s, "refs/heads/x", facts(UpdateKind::Creation), &writer(1));
    assert_eq!(e.failure_messages().len(), 3, "pull_request and do_not_enforce_on_create status checks skip creation");
    let e = evaluate(&s, "refs/heads/x", facts(UpdateKind::Deletion), &writer(1));
    assert!(!e.any_failed());
}

#[test]
fn data_rules_read_status_verdicts_and_the_merge_origin() {
    use crate::protection::{StatusCheckVerdict, PULL_REQUEST_REQUIRED};
    use crate::refs::{Oid, PullRequestMerge, ReviewVerdict, WriteOrigin};
    let checks = vec![RequiredStatusCheck::new("ci", Some(3))];
    let s = set(vec![rs(
        1,
        &["~ALL"],
        &[],
        vec![Rule::PullRequest, Rule::RequiredStatusChecks { checks: checks.clone(), strict: true, do_not_enforce_on_create: false }],
    )]);
    let reqs = status_check_requirements(&s, "refs/heads/x", UpdateKind::Update);
    assert_eq!(reqs, vec![StatusCheckRequirement { checks, strict: true }]);
    assert!(status_check_requirements(&s, "refs/heads/x", UpdateKind::Deletion).is_empty());

    let merge = |review| WriteOrigin::PullRequestMerge(PullRequestMerge {
        number: 3,
        head: Oid::new(&"d".repeat(40)).unwrap(),
        review,
        threads_resolved: false,
    });
    let mut data = RuleData {
        origin: merge(ReviewVerdict::Fulfilled),
        status_checks: vec![(reqs[0].clone(), StatusCheckVerdict::Failed { message: "Required status check \"ci\" is pending.".into() })],
    };
    let ctx = BypassContext { is_pull_request: true, ..writer(1) };
    let e = evaluate_with(&s, "refs/heads/x", facts(UpdateKind::Update), &ctx, &data);
    assert_eq!(messages(&e), ["Required status check \"ci\" is pending."]);
    let suite = RuleSuite { rulesets: e, classic: vec![] };
    assert_eq!(suite.failed_rule_types(), ["required_status_checks"]);
    assert!(!suite.can_bypass_rule_type("required_status_checks"));

    data.status_checks[0].1 = StatusCheckVerdict::Fulfilled;
    assert!(!evaluate_with(&s, "refs/heads/x", facts(UpdateKind::Update), &ctx, &data).any_failed());
    data.origin = WriteOrigin::Direct;
    let e = evaluate_with(&s, "refs/heads/x", facts(UpdateKind::Update), &writer(1), &data);
    assert_eq!(messages(&e), [PULL_REQUEST_REQUIRED]);
}

#[test]
fn rule_suite_lists_failed_types_from_both_providers() {
    use crate::protection::ClassicRun;
    let mut r = rs(1, &["~ALL"], &[], vec![Rule::Deletion]);
    r.bypass_actors = vec![BypassActor { kind: BypassActorKind::User(1), mode: BypassMode::Always }];
    let e = evaluate(&set(vec![r]), "refs/heads/x", facts(UpdateKind::Deletion), &writer(1));
    let classic = vec![
        ClassicRun { rule_type: "deletion", message: "Cannot delete this branch".into(), bypassable: false },
        ClassicRun { rule_type: "lock_branch", message: "Cannot change this locked branch".into(), bypassable: true },
    ];
    let suite = RuleSuite { rulesets: e, classic };
    assert_eq!(suite.failed_rule_types(), ["deletion", "lock_branch"]);
    assert!(suite.can_bypass_rule_type("lock_branch"));
    assert!(!suite.can_bypass_rule_type("deletion"), "the classic deletion run is not bypassable");
    assert!(!suite.can_bypass_rule_type("update"));
    assert_eq!(
        suite.combined(),
        Combined::RulesetViolation(
            "Repository rule violations found\n\nCannot delete this branch Cannot change this locked branch\n\n".into()
        )
    );
}

#[test]
fn name_patterns_apply_to_creations() {
    let p = |op, pat: &str, negate| NamePattern { operator: op, pattern: pat.into(), negate };
    let s = set(vec![rs(
        1,
        &["~ALL"],
        &[],
        vec![Rule::BranchNamePattern(p(PatternOperator::StartsWith, "feature/", false))],
    )]);
    let e = evaluate(&s, "refs/heads/bug/1", facts(UpdateKind::Creation), &writer(1));
    assert_eq!(messages(&e), ["Branch name must start with a matching pattern: feature/"]);
    assert!(!evaluate(&s, "refs/heads/feature/1", facts(UpdateKind::Creation), &writer(1)).any_failed());
    assert!(!evaluate(&s, "refs/heads/bug/1", facts(UpdateKind::Update), &writer(1)).any_failed());

    let s = set(vec![rs(1, &["~ALL"], &[], vec![Rule::CommitMessagePattern(p(PatternOperator::Contains, "WIP", true))])]);
    let e = evaluate(&s, "refs/heads/x", facts(UpdateKind::Update), &writer(1));
    assert_eq!(messages(&e), ["Commit message must not contain a matching pattern: WIP"]);
    assert!(!evaluate(&s, "refs/heads/x", facts(UpdateKind::Deletion), &writer(1)).any_failed());
}

#[test]
fn bypass_modes() {
    let mut r = rs(1, &["~ALL"], &[], vec![Rule::Deletion]);
    r.bypass_actors = vec![BypassActor { kind: BypassActorKind::User(5), mode: BypassMode::Always }];
    let s = set(vec![r.clone()]);
    let del = facts(UpdateKind::Deletion);
    let e = evaluate(&s, "refs/heads/x", del, &writer(5));
    assert!(e.any_failed() && !e.blocking());
    assert!(evaluate(&s, "refs/heads/x", del, &writer(6)).blocking());
    // A user bypass needs write access; anonymous never bypasses.
    let no_write = BypassContext { can_write: false, ..writer(5) };
    assert!(evaluate(&s, "refs/heads/x", del, &no_write).blocking());
    assert!(evaluate(&s, "refs/heads/x", del, &BypassContext::default()).blocking());
    // pull_request mode does not apply to direct writes.
    r.bypass_actors[0].mode = BypassMode::PullRequest;
    assert!(evaluate(&set(vec![r.clone()]), "refs/heads/x", del, &writer(5)).blocking());
    // exempt skips the rule.
    r.bypass_actors[0].mode = BypassMode::Exempt;
    let e = evaluate(&set(vec![r.clone()]), "refs/heads/x", del, &writer(5));
    assert_eq!(e.runs[0].result, RunResult::Skipped);
    // Admin role.
    r.bypass_actors = vec![BypassActor { kind: BypassActorKind::RepositoryRole(RepoRole::Admin), mode: BypassMode::Always }];
    let admin = BypassContext { is_admin: true, ..writer(9) };
    assert!(!evaluate(&set(vec![r.clone()]), "refs/heads/x", del, &admin).blocking());
    // Organization admins are not modelled: fail closed.
    r.bypass_actors = vec![BypassActor { kind: BypassActorKind::OrganizationAdmin, mode: BypassMode::Always }];
    assert!(evaluate(&set(vec![r]), "refs/heads/x", del, &admin).blocking());
}

#[test]
fn evaluate_mode_never_blocks() {
    let mut r = rs(1, &["~ALL"], &[], vec![Rule::Deletion]);
    r.enforcement = RulesetEnforcement::Evaluate;
    let e = evaluate(&set(vec![r]), "refs/heads/x", facts(UpdateKind::Deletion), &writer(1));
    assert_eq!(e.runs[0].result, RunResult::EvaluateFailed);
    assert!(!e.any_failed() && !e.blocking());
    assert_eq!(combine(&e, Outcome::Allowed), Combined::Allowed);
}

#[test]
fn runs_group_by_rule_type_and_messages_dedupe() {
    let mut org = rs(2, &["~ALL"], &[], vec![Rule::Deletion, Rule::Creation]);
    org.source = Source::Organization;
    let repo = rs(1, &["~ALL"], &[], vec![Rule::Creation]);
    let e = evaluate(&set(vec![org, repo]), "refs/heads/x", facts(UpdateKind::Creation), &writer(1));
    let order: Vec<(u64, &str)> = e.runs.iter().map(|r| (r.ruleset_id, r.rule_type.as_str())).collect();
    assert_eq!(order, [(1, "creation"), (2, "creation"), (2, "deletion")]);
    assert_eq!(messages(&e), ["Cannot create ref due to creations being restricted."]);
}

#[test]
fn combine_follows_check_rules() {
    let failing = set(vec![rs(1, &["~ALL"], &[], vec![Rule::Deletion])]);
    let e = evaluate(&failing, "refs/heads/x", facts(UpdateKind::Deletion), &writer(1));
    assert_eq!(
        combine(&e, Outcome::Allowed),
        Combined::RulesetViolation("Repository rule violations found\n\nCannot delete this branch\n\n".into())
    );
    let classic = Outcome::Rejected { message: "Cannot delete this branch".into() };
    assert_eq!(combine(&Evaluation::default(), classic.clone()), Combined::ProtectedBranch("Cannot delete this branch".into()));
    // Same message from both providers appears once.
    assert_eq!(
        combine(&e, classic),
        Combined::RulesetViolation("Repository rule violations found\n\nCannot delete this branch\n\n".into())
    );
    // A bypassed ruleset failure still turns a classic rejection into a ruleset violation.
    let mut r = rs(1, &["~ALL"], &[], vec![Rule::Deletion]);
    r.bypass_actors = vec![BypassActor { kind: BypassActorKind::User(1), mode: BypassMode::Always }];
    let e = evaluate(&set(vec![r]), "refs/heads/x", facts(UpdateKind::Deletion), &writer(1));
    assert_eq!(combine(&e, Outcome::Allowed), Combined::Allowed);
    assert_eq!(
        combine(&e, Outcome::Rejected { message: "Cannot change this locked branch".into() }),
        Combined::RulesetViolation("Repository rule violations found\n\nCannot change this locked branch\n\n".into())
    );
}

#[test]
fn needed_facts_only_for_matching_rules() {
    let s = set(vec![rs(1, &["refs/heads/main"], &[], vec![Rule::NonFastForward, Rule::RequiredLinearHistory])]);
    let n = needed_facts(&s, "refs/heads/main", UpdateKind::Update);
    assert!(n.fast_forward && n.merge_commits);
    assert_eq!(needed_facts(&s, "refs/heads/dev", UpdateKind::Update), NeededFacts::default());
    assert!(!needed_facts(&s, "refs/heads/main", UpdateKind::Creation).fast_forward);
}
