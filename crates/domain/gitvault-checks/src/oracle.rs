//! The core `StatusCheckOracle` port, implemented over the status and check
//! stores and the [`crate::required`] evaluator, so classic branch
//! protections and rulesets in `gitvault-core` see real statuses.
//!
//! Legacy: `RequiredStatusChecksRule#bulk_evaluate` builds a
//! `StatusCheckEvaluator` per rule configuration
//! (`packages/branch_protections/app/models/rule_engine/rules/required_status_checks_rule.rb`)
//! and reports `Decision#message` when it is not fulfilled.

use gitvault_core::ports::{StatusCheckCommits, StatusCheckOracle, StatusCheckQuery};
use gitvault_core::protection::StatusCheckVerdict;
use gitvault_core::StorageError;

use crate::error::ChecksError;
use crate::ports::{CheckStore, StatusStore};
use crate::required::{CommitGraph, EvalOptions, RequiredCheck};
use crate::service::evaluate_required;

/// Answers required status checks from the statuses and check runs stores.
pub struct ChecksStatusOracle<'a, S, C> {
    pub statuses: &'a S,
    pub checks: &'a C,
}

/// The evaluator's commit graph for a core update. API writes and pull
/// request merges are never stale cached merges.
pub fn commit_graph(c: &StatusCheckCommits) -> CommitGraph {
    CommitGraph::push(c.after.clone(), c.after_tree.clone(), c.parents.clone(), c.before.clone())
}

fn storage(e: ChecksError) -> StorageError {
    match e {
        ChecksError::Storage(s) => s,
        other => StorageError::Other(other.to_string()),
    }
}

impl<S, C> StatusCheckOracle for ChecksStatusOracle<'_, S, C>
where
    S: StatusStore + Sync,
    C: CheckStore + Sync,
{
    async fn evaluate<'a>(&'a self, query: StatusCheckQuery<'a>) -> Result<StatusCheckVerdict, StorageError> {
        let required: Vec<RequiredCheck> = query
            .requirement
            .checks
            .iter()
            .map(|c| RequiredCheck::new(c.context.clone(), c.integration_id))
            .collect();
        let opts = EvalOptions {
            strict: query.requirement.strict,
            has_merge_queue: query.has_merge_queue,
            out_of_date_cached_merge: false,
        };
        let graph = commit_graph(query.commits);
        let decision = evaluate_required(self.statuses, self.checks, query.repo, &required, &graph, opts)
            .await
            .map_err(storage)?;
        Ok(match decision.message() {
            None => StatusCheckVerdict::Fulfilled,
            Some(message) => StatusCheckVerdict::Failed { message },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{MemChecks, MemStatuses};
    use crate::service::create_status;
    use crate::status::{NewStatus, PerShaLimit};
    use gitvault_core::protection::{RequiredStatusCheck, StatusCheckRequirement};
    use gitvault_core::{Oid, RefName, RepoId};

    fn oid(c: char) -> Oid {
        Oid::new(&c.to_string().repeat(40)).unwrap()
    }

    async fn status(s: &MemStatuses, sha: char, ctx: &str, state: &str, app: Option<u64>) {
        let new = NewStatus {
            repo: RepoId::new(1).unwrap(),
            sha: oid(sha).as_str().to_owned(),
            context: ctx.into(),
            state: state.into(),
            description: None,
            target_url: None,
            creator_id: 1,
            integration_id: app,
        };
        create_status(s, new, PerShaLimit::Off, 0).await.unwrap();
    }

    #[tokio::test]
    async fn verdicts_follow_the_evaluator_and_legacy_messages() {
        let (statuses, checks) = (MemStatuses::default(), MemChecks::default());
        let oracle = ChecksStatusOracle { statuses: &statuses, checks: &checks };
        let name = RefName::new("refs/heads/main").unwrap();
        let commits = StatusCheckCommits {
            after: oid('a'),
            after_tree: oid('1'),
            parents: vec![(oid('b'), oid('2'))],
            before: Some(oid('b')),
        };
        let req = StatusCheckRequirement {
            checks: vec![RequiredStatusCheck::new("ci", None), RequiredStatusCheck::new("lint", Some(7))],
            strict: false,
        };
        let q = StatusCheckQuery {
            repo: RepoId::new(1).unwrap(),
            ref_name: &name,
            requirement: &req,
            has_merge_queue: false,
            commits: &commits,
        };

        let v = oracle.evaluate(q).await.unwrap();
        assert_eq!(v, StatusCheckVerdict::Failed { message: "2 of 2 required status checks are expected.".into() });

        status(&statuses, 'a', "ci", "success", None).await;
        status(&statuses, 'a', "lint", "success", Some(8)).await;
        let v = oracle.evaluate(q).await.unwrap();
        assert_eq!(
            v,
            StatusCheckVerdict::Failed {
                message: "Required status check \"lint\" was not set by the expected GitVault app.".into()
            }
        );

        status(&statuses, 'a', "lint", "success", Some(7)).await;
        assert_eq!(oracle.evaluate(q).await.unwrap(), StatusCheckVerdict::Fulfilled);
    }
}
