//! The `required_status_checks` evaluator.
//!
//! Legacy: `packages/branch_protections/app/models/rule_engine/status_check_evaluator.rb`
//! (commit selection and per-check results), `.../status_check_evaluator/loader.rb`
//! (what counts as a reported check), and
//! `.../rule_engine/rules/required_status_checks_rule.rb` (the rejection
//! messages). Classic protections reach the same evaluator through
//! `ProtectedBranchRuleProvider`, so one evaluator serves both.
//!
//! The evaluator is pure: callers load the reported checks for
//! [`commits_to_check`] (see `service::load_reported`) and pass them in.

use gitvault_core::Oid;

use crate::state::State;
use crate::text::{pluralize, to_sentence};

/// One required context, optionally pinned to the integration (GitVault app)
/// that must report it (`InMemoryRequiredStatusCheck`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RequiredCheck {
    pub context: String,
    pub integration_id: Option<u64>,
}

impl RequiredCheck {
    pub fn new(context: impl Into<String>, integration_id: Option<u64>) -> Self {
        Self { context: context.into(), integration_id }
    }
}

/// Where a reported check came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReportedSource {
    Status { id: u64 },
    CheckRun { id: u64 },
}

/// A status or check run as the evaluator sees it (`Status` or
/// `CombinedStatus::CheckRunAdapter`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ReportedCheck {
    pub source: ReportedSource,
    /// Status context, or the check run's `visible_name`.
    pub context: String,
    pub state: State,
    /// Status creator's integration, or the check suite's app.
    pub integration_id: Option<u64>,
    pub commit: Oid,
}

/// The commits around the update (`StatusCheckEvaluator#rule_commit` and friends).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitGraph {
    /// The commit checks are looked up on: the PR's test merge commit for a
    /// merge through the UI, otherwise the pushed commit.
    pub rule_commit: Oid,
    pub rule_tree: Oid,
    /// Tree of the commit the ref will point at.
    pub after_tree: Oid,
    /// The rule commit's parents as (commit, tree), in parent order.
    pub rule_parents: Vec<(Oid, Oid)>,
    /// The ref's old value, if it existed.
    pub before: Option<Oid>,
}

impl CommitGraph {
    /// A direct push: the rule commit is the pushed commit.
    pub fn push(after: Oid, after_tree: Oid, parents: Vec<(Oid, Oid)>, before: Option<Oid>) -> Self {
        Self { rule_commit: after, rule_tree: after_tree.clone(), after_tree, rule_parents: parents, before }
    }

    fn is_merge(&self) -> bool {
        self.rule_parents.len() > 1
    }

    /// Parents other than `before` (status_check_evaluator.rb:99-104).
    fn relevant_parents(&self) -> Vec<&(Oid, Oid)> {
        self.rule_parents.iter().filter(|(c, _)| Some(c) != self.before.as_ref()).collect()
    }

    /// Parents with the rule commit's tree, other than `before`
    /// (status_check_evaluator.rb:267-274).
    fn same_tree_parents(&self) -> Vec<&Oid> {
        self.relevant_parents().into_iter().filter(|(_, t)| *t == self.rule_tree).map(|(c, _)| c).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct EvalOptions {
    /// `strict_required_status_checks_policy`: the branch must be up to date.
    pub strict: bool,
    /// A merge queue is configured for the ref; it disables strict.
    pub has_merge_queue: bool,
    /// `Git::Branch::Update#is_out_of_date_cached_merge?`: the rule commit is
    /// a stale cached merge.
    pub out_of_date_cached_merge: bool,
}

impl EvalOptions {
    fn strict_enabled(self) -> bool {
        self.strict && !self.has_merge_queue
    }
}

/// `StatusCheckResult::CODES`, worst first (status_check_evaluator.rb:303).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CheckCode {
    Missing,
    Unsuccessful,
    InvalidIntegration,
    Success,
}

/// Why a result was decided the way it was (the `decision_type` symbols).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecisionType {
    CachedMergeStrict,
    RuleCommit,
    RuleCommitTreeSame,
    Strict,
    LooseNoMerge,
    MergeParent,
    MergeMultiParent,
    MergeMultiParentOutOfDate,
    Unknown,
}

impl DecisionType {
    /// `warning_map` (required_status_checks_rule.rb:39-44).
    pub fn warning(self) -> Option<&'static str> {
        match self {
            Self::MergeMultiParent => Some("The result of this required status check rule was based on multiple merge commit parents"),
            Self::MergeMultiParentOutOfDate => {
                Some("The result of this required status check rule may be based on an out-of-date merge commit")
            }
            _ => None,
        }
    }
}

/// The check that explains a result: the required placeholder (state
/// `expected`) or a reported check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    Expected(RequiredCheck),
    Reported(ReportedCheck),
}

impl Reason {
    pub fn context(&self) -> &str {
        match self {
            Reason::Expected(r) => &r.context,
            Reason::Reported(r) => &r.context,
        }
    }

    /// `InMemoryRequiredStatusCheck#state` is `expected`.
    pub fn state(&self) -> State {
        match self {
            Reason::Expected(_) => State::Expected,
            Reason::Reported(r) => r.state,
        }
    }
}

/// `StatusCheckResult`: one or more (reason, code) pairs. More than one only
/// for merge commits with several relevant parents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiredCheckResult {
    pub required: RequiredCheck,
    pub codes: Vec<(Reason, CheckCode)>,
    pub decision_type: DecisionType,
}

impl RequiredCheckResult {
    fn single(required: &RequiredCheck, code: CheckCode, reason: Reason, dt: DecisionType) -> Self {
        Self { required: required.clone(), codes: vec![(reason, code)], decision_type: dt }
    }

    pub fn success(&self) -> bool {
        self.codes.iter().all(|(_, c)| *c == CheckCode::Success)
    }

    /// `combined_code`: the worst code.
    pub fn code(&self) -> CheckCode {
        self.codes.iter().map(|(_, c)| *c).min().unwrap_or(CheckCode::Missing)
    }

    /// `reason_check`: the reason with the worst code (first on ties, as Ruby's
    /// stable `sort_by` keeps insertion order).
    pub fn reason(&self) -> &Reason {
        let worst = self.code();
        &self.codes.iter().find(|(_, c)| *c == worst).expect("non-empty").0
    }
}

/// `StatusCheckRuleDecision`, plus the legacy message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub results: Vec<RequiredCheckResult>,
}

impl Decision {
    /// `rules_fulfilled?`: every required check succeeded.
    pub fn fulfilled(&self) -> bool {
        self.results.iter().all(RequiredCheckResult::success)
    }

    /// The legacy rule-run message (required_status_checks_rule.rb:47-73), or
    /// `None` when fulfilled.
    pub fn message(&self) -> Option<String> {
        if self.fulfilled() {
            return None;
        }
        let total = self.results.len();
        let bad: Vec<&RequiredCheckResult> = self.results.iter().filter(|r| r.code() != CheckCode::Success).collect();
        let of = |code| bad.iter().filter(move |r| r.code() == code).map(|r| r.reason());
        let failed: Vec<&Reason> = of(CheckCode::Missing).chain(of(CheckCode::Unsuccessful)).collect();
        if !failed.is_empty() {
            return Some(status_failure_message(&failed, total));
        }
        let invalid: Vec<&Reason> = of(CheckCode::InvalidIntegration).collect();
        if !invalid.is_empty() {
            return Some(actor_failure_message(&invalid));
        }
        Some("Missing required status checks".into())
    }

    /// Per required context: the state the protection message reports
    /// (`expected` when missing), the code, and the decision type.
    pub fn summary(&self) -> Vec<(&str, State, CheckCode)> {
        self.results.iter().map(|r| (r.required.context.as_str(), r.reason().state(), r.code())).collect()
    }
}

/// `status_failure_message` (required_status_checks_rule.rb:143-164).
///
/// Legacy quirk kept: the multi-state sentence only counts the commit status
/// states (`Status::States`: expected, error, failure, pending, success), so
/// check run states such as `cancelled` or `in_progress` drop out of it.
pub fn status_failure_message(failed: &[&Reason], total: usize) -> String {
    let bad = failed.len();
    let checks = format!("{bad} of {total} required status {}", pluralize("check", total));
    let mut counts: Vec<(State, usize)> = Vec::new();
    for r in failed {
        match counts.iter_mut().find(|(s, _)| *s == r.state()) {
            Some((_, n)) => *n += 1,
            None => counts.push((r.state(), 1)),
        }
    }
    if bad == 1 {
        let r = failed[0];
        format!("Required status check \"{}\" is {}.", r.context(), r.state().adjective())
    } else if counts.len() == 1 {
        format!("{checks} {} {}.", pluralize("is", bad), failed[0].state().adjective())
    } else {
        let parts: Vec<String> = [State::Expected, State::Error, State::Failure, State::Pending, State::Success]
            .into_iter()
            .filter_map(|s| counts.iter().find(|(c, _)| *c == s).map(|(_, n)| format!("{n} {}", s.adjective())))
            .collect();
        format!("{checks} {} not succeeded: {}.", pluralize("has", bad), to_sentence(&parts))
    }
}

/// `actor_failure_message` (required_status_checks_rule.rb:166-175).
pub fn actor_failure_message(invalid: &[&Reason]) -> String {
    let mut contexts: Vec<String> = invalid.iter().map(|r| format!("\"{}\"", r.context())).collect();
    contexts.sort();
    let n = invalid.len();
    format!(
        "Required status {} {} {} not set by the expected GitVault {}.",
        pluralize("check", n),
        to_sentence(&contexts),
        pluralize("was", n),
        pluralize("app", n)
    )
}

/// The commits whose checks matter (`commits_to_check`,
/// status_check_evaluator.rb:91-106): the rule commit and its tree-same
/// parents, plus (unless strict without a merge queue) every parent other than
/// `before`.
pub fn commits_to_check(graph: &CommitGraph, opts: EvalOptions) -> Vec<Oid> {
    let mut out = vec![graph.rule_commit.clone()];
    out.extend(graph.same_tree_parents().into_iter().cloned());
    if !opts.strict_enabled() {
        out.extend(graph.relevant_parents().into_iter().map(|(c, _)| c.clone()));
    }
    out
}

/// `result_for_check` (status_check_evaluator.rb:203-228). A non-success
/// check (including pending ones) is `unsuccessful`; a success from the wrong
/// integration is `invalid_integration`.
fn result_for_check<'a>(
    required: &RequiredCheck,
    checks: impl IntoIterator<Item = &'a ReportedCheck>,
    dt: DecisionType,
) -> RequiredCheckResult {
    let (passing, failing): (Vec<_>, Vec<_>) = checks.into_iter().partition(|c| c.state.is_success());
    let (valid, invalid): (Vec<_>, Vec<_>) = match required.integration_id {
        Some(id) => passing.into_iter().partition(|c| c.integration_id == Some(id)),
        None => (passing, Vec::new()),
    };
    let (code, reason) = if let Some(f) = failing.first() {
        (CheckCode::Unsuccessful, Reason::Reported((*f).clone()))
    } else if let Some(v) = valid.first() {
        (CheckCode::Success, Reason::Reported((*v).clone()))
    } else if let Some(i) = invalid.first() {
        (CheckCode::InvalidIntegration, Reason::Reported((*i).clone()))
    } else {
        (CheckCode::Missing, Reason::Expected(required.clone()))
    };
    RequiredCheckResult::single(required, code, reason, dt)
}

/// Evaluates required checks against the reported checks for
/// [`commits_to_check`] (`check_config`, status_check_evaluator.rb:109-200).
///
/// `reported` should be the current statuses (latest per sha and context)
/// followed by the latest check runs, each in id order, as legacy's `Loader`
/// returns them; the first failing match is the one reported.
pub fn evaluate(required: &[RequiredCheck], reported: &[ReportedCheck], graph: &CommitGraph, opts: EvalOptions) -> Decision {
    let strict = opts.strict_enabled();
    let same_tree = graph.same_tree_parents();
    let relevant = graph.relevant_parents();
    let results = required
        .iter()
        .map(|req| {
            if opts.out_of_date_cached_merge && strict {
                return RequiredCheckResult::single(req, CheckCode::Missing, Reason::Expected(req.clone()), DecisionType::CachedMergeStrict);
            }
            let for_ctx: Vec<&ReportedCheck> = reported.iter().filter(|c| c.context == req.context).collect();
            let on = |oids: &[&Oid]| for_ctx.iter().copied().filter(|c| oids.contains(&&c.commit)).collect::<Vec<_>>();

            let on_rule = on(&[&graph.rule_commit]);
            if !on_rule.is_empty() {
                return result_for_check(req, on_rule, DecisionType::RuleCommit);
            }
            if !same_tree.is_empty() {
                return result_for_check(req, on(&same_tree), DecisionType::RuleCommitTreeSame);
            }
            if strict {
                return RequiredCheckResult::single(req, CheckCode::Missing, Reason::Expected(req.clone()), DecisionType::Strict);
            }
            if graph.rule_tree != graph.after_tree || !graph.is_merge() {
                return RequiredCheckResult::single(req, CheckCode::Missing, Reason::Expected(req.clone()), DecisionType::LooseNoMerge);
            }
            // Loose rule: every relevant parent must pass. Checks are grouped
            // by the tree of the parent they were reported on.
            let parent_results: Vec<RequiredCheckResult> = relevant
                .iter()
                .map(|(_, tree)| {
                    let checks = for_ctx.iter().copied().filter(|c| {
                        relevant.iter().any(|(pc, pt)| *pc == c.commit && pt == tree)
                    });
                    result_for_check(req, checks, DecisionType::MergeParent)
                })
                .collect();
            match parent_results.len() {
                0 => RequiredCheckResult::single(req, CheckCode::Missing, Reason::Expected(req.clone()), DecisionType::Unknown),
                1 => parent_results.into_iter().next().expect("one"),
                _ => {
                    let dt = if relevant.len() == graph.rule_parents.len() {
                        DecisionType::MergeMultiParentOutOfDate
                    } else {
                        DecisionType::MergeMultiParent
                    };
                    let mut codes: Vec<(Reason, CheckCode)> = Vec::new();
                    // Legacy builds a Hash keyed by reason check, so equal
                    // reasons collapse (status_check_evaluator.rb:193).
                    for r in parent_results {
                        let pair = (r.reason().clone(), r.code());
                        match codes.iter_mut().find(|(reason, _)| *reason == pair.0) {
                            Some(slot) => *slot = pair,
                            None => codes.push(pair),
                        }
                    }
                    RequiredCheckResult { required: req.clone(), codes, decision_type: dt }
                }
            }
        })
        .collect();
    Decision { results }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oid(c: char) -> Oid {
        Oid::new(&c.to_string().repeat(40)).unwrap()
    }

    fn rep(id: u64, ctx: &str, state: State, commit: char, app: Option<u64>) -> ReportedCheck {
        ReportedCheck {
            source: ReportedSource::Status { id },
            context: ctx.into(),
            state,
            integration_id: app,
            commit: oid(commit),
        }
    }

    fn push() -> CommitGraph {
        CommitGraph::push(oid('a'), oid('1'), vec![(oid('b'), oid('2'))], Some(oid('b')))
    }

    #[test]
    fn missing_single_and_all() {
        let d = evaluate(&[RequiredCheck::new("ci", None)], &[], &push(), EvalOptions::default());
        assert_eq!(d.message().unwrap(), "Required status check \"ci\" is expected.");
        let req = [RequiredCheck::new("ci", None), RequiredCheck::new("lint", None)];
        let d = evaluate(&req, &[], &push(), EvalOptions::default());
        assert_eq!(d.message().unwrap(), "2 of 2 required status checks are expected.");
        assert_eq!(d.results[0].decision_type, DecisionType::LooseNoMerge);
    }

    #[test]
    fn mixed_states_message() {
        let req = [RequiredCheck::new("ci", None), RequiredCheck::new("lint", None), RequiredCheck::new("e2e", None), RequiredCheck::new("ok", None)];
        let reported = [
            rep(1, "ci", State::Failure, 'a', None),
            rep(2, "lint", State::Pending, 'a', None),
            rep(3, "ok", State::Success, 'a', None),
        ];
        let d = evaluate(&req, &reported, &push(), EvalOptions::default());
        assert!(!d.fulfilled());
        assert_eq!(d.message().unwrap(), "3 of 4 required status checks have not succeeded: 1 expected, 1 failing, and 1 pending.");
        assert_eq!(
            d.summary(),
            vec![
                ("ci", State::Failure, CheckCode::Unsuccessful),
                ("lint", State::Pending, CheckCode::Unsuccessful),
                ("e2e", State::Expected, CheckCode::Missing),
                ("ok", State::Success, CheckCode::Success)
            ]
        );
    }

    #[test]
    fn check_run_states_drop_out_of_multi_state_sentence() {
        let req = [RequiredCheck::new("a", None), RequiredCheck::new("b", None)];
        let reported = [rep(1, "a", State::Cancelled, 'a', None), rep(2, "b", State::Failure, 'a', None)];
        let d = evaluate(&req, &reported, &push(), EvalOptions::default());
        assert_eq!(d.message().unwrap(), "2 of 2 required status checks have not succeeded: 1 failing.");
    }

    #[test]
    fn integration_pinning() {
        let req = [RequiredCheck::new("ci", Some(7))];
        let d = evaluate(&req, &[rep(1, "ci", State::Success, 'a', Some(8))], &push(), EvalOptions::default());
        assert_eq!(d.message().unwrap(), "Required status check \"ci\" was not set by the expected GitVault app.");
        let d = evaluate(&req, &[rep(1, "ci", State::Success, 'a', Some(8)), rep(2, "ci", State::Neutral, 'a', Some(7))], &push(), EvalOptions::default());
        assert!(d.fulfilled());
        assert_eq!(d.message(), None);
    }

    #[test]
    fn tree_same_parent_and_strict() {
        // Squash-style: rule commit has no checks, but a non-before parent with the same tree does.
        let g = CommitGraph {
            rule_commit: oid('a'),
            rule_tree: oid('1'),
            after_tree: oid('1'),
            rule_parents: vec![(oid('b'), oid('2')), (oid('c'), oid('1'))],
            before: Some(oid('b')),
        };
        let req = [RequiredCheck::new("ci", None)];
        let d = evaluate(&req, &[rep(1, "ci", State::Success, 'c', None)], &g, EvalOptions { strict: true, ..Default::default() });
        assert!(d.fulfilled());
        assert_eq!(d.results[0].decision_type, DecisionType::RuleCommitTreeSame);
        let d = evaluate(&req, &[], &push(), EvalOptions { strict: true, ..Default::default() });
        assert_eq!(d.results[0].decision_type, DecisionType::Strict);
        let d = evaluate(&req, &[rep(1, "ci", State::Success, 'a', None)], &push(), EvalOptions { strict: true, out_of_date_cached_merge: true, ..Default::default() });
        assert_eq!(d.results[0].decision_type, DecisionType::CachedMergeStrict);
        assert_eq!(commits_to_check(&g, EvalOptions { strict: true, ..Default::default() }), vec![oid('a'), oid('c')]);
        assert_eq!(commits_to_check(&g, EvalOptions::default()), vec![oid('a'), oid('c'), oid('c')]);
    }

    #[test]
    fn loose_merge_parents() {
        let g = CommitGraph {
            rule_commit: oid('f'),
            rule_tree: oid('9'),
            after_tree: oid('9'),
            rule_parents: vec![(oid('b'), oid('2')), (oid('c'), oid('3'))],
            before: Some(oid('b')),
        };
        let req = [RequiredCheck::new("ci", None)];
        let d = evaluate(&req, &[rep(1, "ci", State::Success, 'c', None)], &g, EvalOptions::default());
        assert!(d.fulfilled());
        assert_eq!(d.results[0].decision_type, DecisionType::MergeParent);
        // Base moved: neither parent is `before`, so both must pass.
        let g2 = CommitGraph { before: Some(oid('e')), ..g };
        let d = evaluate(&req, &[rep(1, "ci", State::Success, 'c', None)], &g2, EvalOptions::default());
        assert!(!d.fulfilled());
        assert_eq!(d.results[0].decision_type, DecisionType::MergeMultiParentOutOfDate);
        assert_eq!(d.results[0].decision_type.warning().unwrap(), "The result of this required status check rule may be based on an out-of-date merge commit");
    }
}
