//! The `UpdateRef` service: the one write path for refs (fundamental 01).
//!
//! Order, following legacy `Git::Ref#update` and `#write_ref`:
//!
//! 1. authorize (no write)
//! 2. rules (`check_rules`): repository rulesets and classic branch
//!    protections, evaluated as one legacy rule suite
//! 3. name guards for non-deletions (`write_ref`)
//! 4. custom pre-receive hooks (`check_custom_hooks`, inside `batch_write_refs`)
//! 5. git compare-and-swap
//! 6. one database transaction: history + outbox
//!
//! If step 6 fails after step 5 succeeded, the command is handed to the
//! reconciler and the caller gets a retryable error.

use crate::auth::{Action, Authorizer, Decision, Principal};
use crate::error::{Rejection, ServiceError};
use crate::outbox::{OutboxPayload, UnixMillis};
use crate::ports::{
    HookOutcome, OutboxEnvelope, PreReceiveHooks, ProtectionStore, PushRecord, ReconcileQueue, RefReader, RefStore,
    RulesetStore, StatusCheckCommits, StatusCheckOracle, StatusCheckQuery, Transactional,
};
use crate::memory::FailClosedStatusChecks;
use crate::protection::{self, Actor, Facts, RuleData, UpdateKind};
use crate::rulesets::{self, BypassContext, Combined, RuleSuite};
use crate::refs::UpdateRef;

/// Legacy `WorkflowUpdatesPolicy::WORKFLOW_DIRS`.
pub const WORKFLOW_DIRS: &[&str] = &[".gitvault/workflows/", ".gitvault/workflows-lab/"];

/// Legacy `GitVault::MAX_REF_LENGTH`.
pub const MAX_REF_LENGTH: usize = 255;

/// Proof that authorization passed. Only `authorize` can construct it, so the
/// write path cannot be reached without a decision (fundamental 07, decision 3).
#[derive(Debug)]
pub struct Authorized<T>(T);

impl<T> Authorized<T> {
    pub fn into_inner(self) -> T {
        self.0
    }
}

pub fn authorize<A: Authorizer>(
    authz: &A,
    principal: &Principal,
    cmd: UpdateRef,
) -> Result<Authorized<UpdateRef>, ServiceError> {
    match authz.decide(principal, Action::WriteRef, cmd.repo) {
        Decision::Allow => Ok(Authorized(cmd)),
        Decision::Deny => Err(ServiceError::Unauthorized),
    }
}

/// The ref write path. `C` answers required status checks; callers without
/// status data pass `&FailClosedStatusChecks`, which fails those rules closed.
pub struct UpdateRefService<'a, R, T, Q, A, P, H, S, C = FailClosedStatusChecks> {
    pub refs: &'a R,
    pub tx: &'a T,
    pub reconcile: &'a Q,
    pub authz: &'a A,
    pub protections: &'a P,
    pub hooks: &'a H,
    pub rulesets: &'a S,
    pub status_checks: &'a C,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Updated {
    pub repo: crate::ids::RepoId,
    pub ref_name: crate::refs::RefName,
    pub after: crate::refs::Oid,
}

impl<R, T, Q, A, P, H, S, C> UpdateRefService<'_, R, T, Q, A, P, H, S, C>
where
    R: RefStore + RefReader,
    T: Transactional,
    Q: ReconcileQueue,
    A: Authorizer,
    P: ProtectionStore,
    H: PreReceiveHooks,
    S: RulesetStore,
    C: StatusCheckOracle,
{
    pub async fn update_ref(&self, principal: &Principal, cmd: UpdateRef) -> Result<Updated, ServiceError> {
        // 1. authorize: no write yet.
        let cmd = authorize(self.authz, principal, cmd)?.into_inner();

        // 1b. workflow files: tokens and apps only (legacy `workflow_scope_missing?`).
        self.check_workflow_files(principal, &cmd).await?;

        // 2. rules: rulesets and classic branch protections.
        let forced = self.check_rules(principal, &cmd).await?;

        // 3. name guards (legacy `write_ref`). The namespace guard applies to
        // every write, deletions included; the rest skip deletions.
        if !cmd.name.as_str().starts_with("refs/") {
            return Err(ServiceError::Rejected(Rejection::InvalidName(
                "Refusing to write ref outside the refs/ namespace".into(),
            )));
        }
        if !cmd.is_delete() {
            write_name_guard(cmd.name.as_str()).map_err(|m| ServiceError::Rejected(Rejection::InvalidName(m)))?;
        }

        // 4. custom pre-receive hooks.
        if let HookOutcome::Rejected { output } = self.hooks.run(&cmd, principal).await? {
            return Err(ServiceError::Rejected(Rejection::HookFailed { output }));
        }

        // 5. git CAS. On RefMoved nothing was written anywhere, so return the conflict.
        self.refs.compare_and_swap(&cmd).await?;

        // 6. one transaction for history and outbox.
        let record = PushRecord {
            repo: cmd.repo,
            ref_name: cmd.name.clone(),
            before: cmd.expected_old.clone(),
            after: cmd.new.clone(),
        };
        // `forced` is known only when a rule needed the fast-forward fact;
        // otherwise it stays `None` and consumers can compute it from git.
        let outbox = [OutboxEnvelope {
            repo: cmd.repo,
            occurred_at: UnixMillis::now(),
            actor: principal.actor_id(),
            payload: OutboxPayload::RefUpdated {
                ref_name: cmd.name.clone(),
                before: cmd.expected_old.clone(),
                after: cmd.new.clone(),
                forced,
            },
        }];

        match self.tx.commit_ref_update(&record, &outbox).await {
            Ok(()) => Ok(Updated { repo: cmd.repo, ref_name: cmd.name, after: cmd.new }),
            Err(e) => {
                // The git write already happened. Record the gap for repair and
                // report the error, never a silent success.
                self.reconcile.enqueue(&cmd).await;
                Err(ServiceError::Storage(e))
            }
        }
    }

    /// Legacy `RefUpdates::WorkflowUpdatesPolicy#check_ref_update`, as the
    /// ref API calls it (`git_refs.rb:181`, `:226`): `before_oid` is the null
    /// oid, so every workflow file in the new tree is considered. Only
    /// principals carrying a credential grant are checked
    /// (`workflow_scope_missing?` is false for sessions); a grant with
    /// `WriteWorkflowRef` skips the diff. Deletions add no files. A file whose
    /// blob already sits at the same path on any branch is allowed
    /// (`files_missing_from_branches`).
    async fn check_workflow_files(&self, principal: &Principal, cmd: &UpdateRef) -> Result<(), ServiceError> {
        let Some(grant) = principal.grant() else { return Ok(()) };
        if cmd.is_delete() || self.authz.decide(principal, Action::WriteWorkflowRef, cmd.repo) == Decision::Allow {
            return Ok(());
        }
        let files = self.refs.files_under(cmd.repo, &cmd.new, WORKFLOW_DIRS).await?;
        if files.is_empty() {
            return Ok(());
        }
        let branches = self.refs.list_refs(cmd.repo, "refs/heads/").await?;
        'files: for (path, oid) in files {
            for b in &branches {
                if self.refs.blob_at(cmd.repo, &b.oid, &path).await?.as_ref() == Some(&oid) {
                    continue 'files;
                }
            }
            return Err(ServiceError::Rejected(Rejection::WorkflowUpdate { path, kind: grant.kind() }));
        }
        Ok(())
    }

    /// Legacy `Git::Ref#check_rules` (`ref.rb:1299`): one rule suite with the
    /// `ref_ruleset` runs first and the `protected_branch` runs after. If any
    /// ruleset run failed the write fails with `RulesetViolation`, otherwise
    /// with `ProtectedBranch`. Returns whether the update is forced (not a
    /// fast-forward) when the rules computed it.
    async fn check_rules(&self, principal: &Principal, cmd: &UpdateRef) -> Result<Option<bool>, ServiceError> {
        let (suite, forced) = self.evaluate_rules_and_forced(principal, cmd).await?;
        match suite.combined() {
            Combined::Allowed => Ok(forced),
            Combined::ProtectedBranch(message) => Err(ServiceError::Rejected(Rejection::ProtectedBranch { message })),
            Combined::RulesetViolation(message) => Err(ServiceError::Rejected(Rejection::RulesetViolation { message })),
        }
    }

    /// Evaluates the rule suite for `cmd` as `principal` without writing
    /// anything: the runs behind [`Self::update_ref`]'s rule check. Pull
    /// request mergeability reads `RuleSuite::failed_rule_types` from it.
    /// Authorization is not checked here.
    pub async fn evaluate_rules(&self, principal: &Principal, cmd: &UpdateRef) -> Result<RuleSuite, ServiceError> {
        Ok(self.evaluate_rules_and_forced(principal, cmd).await?.0)
    }

    /// [`Self::evaluate_rules`], plus `Some(forced)` for an update when the
    /// fast-forward fact was looked up.
    async fn evaluate_rules_and_forced(
        &self,
        principal: &Principal,
        cmd: &UpdateRef,
    ) -> Result<(RuleSuite, Option<bool>), ServiceError> {
        let all = self.protections.protections(cmd.repo).await?;
        let sets = self.rulesets.rulesets(cmd.repo).await?;
        let rule = protection::select(&all, cmd.name.as_str());
        let kind = if cmd.is_create() {
            UpdateKind::Creation
        } else if cmd.is_delete() {
            UpdateKind::Deletion
        } else {
            UpdateKind::Update
        };
        let ref_exists = !cmd.is_create();

        // Look up only the git facts the rules will read.
        let mut needed = rulesets::needed_facts(&sets, cmd.name.as_str(), kind);
        if let Some(rule) = rule {
            let classic = protection::needed_facts(rule, kind, ref_exists);
            needed.fast_forward |= classic.fast_forward;
            needed.merge_commits |= classic.merge_commits;
        }
        let fast_forward = if needed.fast_forward {
            self.refs.is_ancestor(cmd.repo, &cmd.expected_old, &cmd.new).await?
        } else {
            true
        };
        let contains_merge_commit = if needed.merge_commits {
            let exclude = (!cmd.is_create()).then_some(&cmd.expected_old);
            self.refs.contains_merge_commit(cmd.repo, &cmd.new, exclude).await?
        } else {
            false
        };
        let facts = Facts { kind, fast_forward, contains_merge_commit };

        // Status check verdicts for every required_status_checks configuration.
        let mut requirements = rulesets::status_check_requirements(&sets, cmd.name.as_str(), kind);
        if let Some(req) = rule.and_then(|r| protection::status_check_requirement(r, kind, ref_exists)) {
            if !requirements.contains(&req) {
                requirements.push(req);
            }
        }
        let mut data = RuleData { origin: cmd.origin.clone(), status_checks: Vec::new() };
        if !requirements.is_empty() {
            // Without commit data the requirements get no verdict and fail closed.
            if let Some(commits) = self.status_check_commits(cmd).await? {
                let has_merge_queue =
                    rule.is_some_and(|r| r.merge_queue.is_some()) || rulesets::has_merge_queue(&sets, cmd.name.as_str());
                for req in requirements {
                    let query = StatusCheckQuery {
                        repo: cmd.repo,
                        ref_name: &cmd.name,
                        requirement: &req,
                        has_merge_queue,
                        commits: &commits,
                    };
                    let verdict = self.status_checks.evaluate(query).await?;
                    data.status_checks.push((req, verdict));
                }
            }
        }

        let actor_id = principal.actor_id();
        let ruleset_eval = if sets.rulesets.is_empty() {
            rulesets::Evaluation::default()
        } else {
            let ctx = BypassContext {
                actor_id,
                can_write: self.authz.decide(principal, Action::WriteRef, cmd.repo) == Decision::Allow,
                is_admin: self.authz.decide(principal, Action::AdminRepo, cmd.repo) == Decision::Allow,
                is_pull_request: cmd.pull_request_merge().is_some(),
            };
            rulesets::evaluate_with(&sets, cmd.name.as_str(), facts, &ctx, &data)
        };
        let classic = match rule {
            None => Vec::new(),
            Some(rule) => {
                let actor = Actor {
                    id: actor_id,
                    is_admin: self.authz.decide(principal, Action::BypassBranchProtection, cmd.repo) == Decision::Allow,
                };
                protection::evaluate_runs(rule, facts, &data, ref_exists, actor)
            }
        };
        let forced = (needed.fast_forward && kind == UpdateKind::Update).then_some(!fast_forward);
        Ok((RuleSuite { rulesets: ruleset_eval, classic }, forced))
    }

    /// The commit graph status checks are judged on, or `None` when the ref
    /// reader cannot describe the commits (fail closed).
    async fn status_check_commits(&self, cmd: &UpdateRef) -> Result<Option<StatusCheckCommits>, ServiceError> {
        let Some(after) = self.refs.commit_info(cmd.repo, &cmd.new).await? else {
            return Ok(None);
        };
        let before = (!cmd.is_create()).then(|| cmd.expected_old.clone());
        // A pull request merge is judged as legacy judges the test merge
        // commit: parents are the base tip and the head.
        let parent_oids = match (cmd.pull_request_merge(), &before) {
            (Some(m), Some(base)) => vec![base.clone(), m.head.clone()],
            _ => after.parents,
        };
        let mut parents = Vec::with_capacity(parent_oids.len());
        for p in parent_oids {
            let Some(info) = self.refs.commit_info(cmd.repo, &p).await? else {
                return Ok(None);
            };
            parents.push((p, info.tree));
        }
        Ok(Some(StatusCheckCommits { after: cmd.new.clone(), after_tree: after.tree, parents, before }))
    }
}

/// Legacy `write_ref` name guards, for every write except deletions.
pub fn write_name_guard(name: &str) -> Result<(), String> {
    if is_sha_like_ref_name(name) {
        return Err("Sorry, branch or tag names consisting of 40 or 64 hex characters are not allowed.".into());
    }
    if has_refs_prefix_in_name(name) {
        return Err("Sorry, branch or tag names starting with 'refs/' are not allowed.".into());
    }
    if name.len() > MAX_REF_LENGTH {
        return Err(format!("Sorry, refs longer than {MAX_REF_LENGTH} bytes are not allowed."));
    }
    Ok(())
}

/// Legacy `SHA_LIKE_REF_NAME_REGEXP` (case-sensitive, the default):
/// `\Arefs/(heads|tags)/(?:[a-f0-9]{40}(?:[a-f0-9]{24})?)(?:/.*)?\z`.
pub fn is_sha_like_ref_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("refs/heads/").or_else(|| name.strip_prefix("refs/tags/")) else {
        return false;
    };
    let hex = rest.bytes().take_while(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')).count();
    // 64 hex characters, or exactly 40 (41-63 would make the optional group fail).
    let len = if hex >= 64 { 64 } else if hex >= 40 { 40 } else { return false };
    let tail = &rest[len..];
    tail.is_empty() || tail.starts_with('/')
}

/// Legacy `REFS_PREFIX_REF_NAME = /\Arefs\/(heads|tags)\/(refs\/.*)\z/`.
pub fn has_refs_prefix_in_name(name: &str) -> bool {
    name.strip_prefix("refs/heads/").or_else(|| name.strip_prefix("refs/tags/")).is_some_and(|r| r.starts_with("refs/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha_like_names_match_the_legacy_regex() {
        let h40 = "a".repeat(40);
        let h64 = "b".repeat(64);
        assert!(is_sha_like_ref_name(&format!("refs/heads/{h40}")));
        assert!(is_sha_like_ref_name(&format!("refs/tags/{h64}")));
        assert!(is_sha_like_ref_name(&format!("refs/heads/{h40}/x")));
        assert!(!is_sha_like_ref_name(&format!("refs/heads/{h40}x")));
        assert!(!is_sha_like_ref_name(&format!("refs/heads/{}", "a".repeat(41))));
        assert!(!is_sha_like_ref_name(&format!("refs/heads/{}", "A".repeat(40))));
        assert!(!is_sha_like_ref_name(&format!("refs/notes/{h40}")));
    }

    #[test]
    fn write_guards_in_legacy_order() {
        assert!(write_name_guard("refs/heads/refs/x").unwrap_err().contains("starting with 'refs/'"));
        let long = format!("refs/heads/{}", "x".repeat(250));
        assert_eq!(write_name_guard(&long).unwrap_err(), "Sorry, refs longer than 255 bytes are not allowed.");
        assert!(write_name_guard("refs/heads/main").is_ok());
    }
}
