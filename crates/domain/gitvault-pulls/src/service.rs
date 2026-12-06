//! Operations that combine the pure rules with the ports: opening a pull
//! request, merging it, and dismissing stale reviews after a push.
//!
//! Merging follows legacy `PullRequest#merge` (pull_request.rb:2001-2075) and
//! `PullRequest::Merge#prepare_and_validate` / `#perform`
//! (pull_request/merge.rb:174-262, 360-500). The base branch moves through
//! [`RefWriter`], implemented by `gitvault_core::UpdateRefService`, so
//! authorization, rulesets, branch protections, name guards, pre-receive hooks,
//! the compare-and-swap and the history/outbox transaction all apply.

use std::future::Future;

use gitvault_core::auth::Authorizer;
use gitvault_core::auth::Principal;
use gitvault_core::error::{Rejection, ServiceError};
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{
    PreReceiveHooks, ProtectionStore, ReconcileQueue, RefReader, RefStore, RulesetStore, StatusCheckOracle,
    Transactional,
};
use gitvault_core::refs::{Oid, PullRequestMerge, RefName, ReviewVerdict, UpdateRef, WriteOrigin};
use gitvault_core::protection::PULL_REQUEST_REQUIRED;
use gitvault_core::{GitError, UpdateRefService, Updated};
use gitvault_issues::ids::{IssueId, PullRequestId, UserId};

use crate::error::{MergeFailCode, MergeFailure, PullError};
use crate::merge_method::{MergeMethod, MessageContext, MethodStatuses};
use crate::model::{self, CreateFacts, Merged, NewPullRequest, PullRequest, ReviewableState};
use crate::ports::{
    BackingIssue, DuplicateKey, IssueBacking, MergeCommits, MergeOutcome, MergeSpec, PullStore,
    Signature,
};
use crate::reviews::{self, ReviewStatus};

/// The ref write path, as this crate needs it.
pub trait RefWriter: Send + Sync {
    fn current<'a>(
        &'a self,
        repo: RepoId,
        name: &'a RefName,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a;

    fn update_ref<'a>(
        &'a self,
        principal: &'a Principal,
        cmd: UpdateRef,
    ) -> impl Future<Output = Result<Updated, ServiceError>> + 'a;
}

impl<R, T, Q, A, P, H, S, C> RefWriter for UpdateRefService<'_, R, T, Q, A, P, H, S, C>
where
    R: RefStore + RefReader + Sync,
    T: Transactional + Sync,
    Q: ReconcileQueue + Sync,
    A: Authorizer,
    P: ProtectionStore + Sync,
    H: PreReceiveHooks + Sync,
    S: RulesetStore + Sync,
    C: StatusCheckOracle + Sync,
    Self: Send + Sync,
{
    fn current<'a>(
        &'a self,
        repo: RepoId,
        name: &'a RefName,
    ) -> impl Future<Output = Result<Option<Oid>, GitError>> + Send + 'a {
        self.refs.current(repo, name)
    }

    fn update_ref<'a>(
        &'a self,
        principal: &'a Principal,
        cmd: UpdateRef,
    ) -> impl Future<Output = Result<Updated, ServiceError>> + 'a {
        UpdateRefService::update_ref(self, principal, cmd)
    }
}

/// Opens a pull request: validates, allocates the shared number, creates the
/// backing issue, then the pull request row. `facts.duplicate_open` is
/// looked up here; the other facts come from git.
pub async fn open_pull_request<S: PullStore, I: IssueBacking>(
    store: &S,
    issues: &I,
    new: NewPullRequest,
    mut facts: CreateFacts,
) -> Result<PullRequest, PullError> {
    let key = DuplicateKey {
        repo: new.repo,
        base_repo: new.base.repo,
        base_ref: new.base.ref_name.clone(),
        head_repo: new.head.repo,
        head_ref: new.head.ref_name.clone(),
    };
    facts.duplicate_open = store.open_duplicate_exists(&key).await?;
    model::validate_new(&new, facts)?;

    let number = issues.allocate_number(new.repo).await?;
    let issue_id: IssueId = issues
        .create_backing_issue(&BackingIssue {
            repo: new.repo,
            number,
            author: new.author,
            title: new.title.clone(),
            body: new.body.clone(),
        })
        .await?;
    let mut pull = PullRequest {
        id: PullRequestId(0),
        issue_id,
        number,
        repo: new.repo,
        author: new.author,
        title: new.title,
        body: new.body,
        base: new.base,
        head: new.head,
        reviewable_state: if new.draft {
            ReviewableState::Draft
        } else {
            ReviewableState::Ready
        },
        issue_open: true,
        merged: None,
        fork_collab_allowed: new.maintainer_can_modify,
        mergeable: None,
        merge_commit_sha: None,
    };
    pull.id = store.insert(&pull).await?;
    Ok(pull)
}

/// A merge request (legacy `PullRequest#merge` arguments).
#[derive(Clone, Debug)]
pub struct MergeRequest<'a> {
    pub pull: &'a PullRequest,
    pub actor: UserId,
    pub method: MergeMethod,
    pub title: Option<String>,
    pub message: Option<String>,
    /// Legacy `expected_head` (REST `sha`).
    pub expected_head: Option<Oid>,
    /// Statuses for this actor ([`crate::merge_method::merge_method_statuses`]).
    pub statuses: MethodStatuses,
    /// Default title/message inputs.
    pub messages: MessageContext<'a>,
    /// Merge commit author: the actor (merge), the pull request author (squash).
    pub author: Signature,
    /// Legacy web committer for merge and squash; the actor for rebase.
    pub committer: Signature,
    /// The review decision for the base branch's pull request policy
    /// ([`reviews::evaluate_review_policy`] over
    /// [`reviews::ReviewPolicy::most_restrictive`], or
    /// [`reviews::decision_without_policy`]). The write path's `pull_request`
    /// rule accepts the merge when it is fulfilled.
    pub review: reviews::ReviewDecision,
    /// Every conversation thread is resolved (legacy
    /// `all_pull_request_review_threads_resolved?`), for the
    /// `required_review_thread_resolution` rule.
    pub threads_resolved: bool,
}

/// The write origin of a pull request merge: what the core rules need from
/// the review decision (legacy `PullRequestReviewRule#check_reviews`,
/// pull_request_review_rule.rb:551-733).
pub fn merge_origin(pull: &PullRequest, review: &reviews::ReviewDecision, threads_resolved: bool) -> WriteOrigin {
    let review = if review.fulfilled {
        ReviewVerdict::Fulfilled
    } else {
        ReviewVerdict::NotFulfilled { message: review.message.clone().unwrap_or_else(|| PULL_REQUEST_REQUIRED.into()) }
    };
    WriteOrigin::PullRequestMerge(PullRequestMerge {
        number: pull.number.0,
        head: pull.head.sha.clone(),
        review,
        threads_resolved,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeResult {
    pub sha: Oid,
    /// Title and message used and whether both were defaults (legacy
    /// `determine_merging_message`, for the `pull_request.merge` event).
    pub title: Option<String>,
    pub message: Option<String>,
    pub uses_defaults: bool,
}

fn fail(code: MergeFailCode, message: &str) -> PullError {
    PullError::Merge(MergeFailure::new(code, message))
}

/// Legacy `PullRequest#merge`. Content authorization, email verification,
/// archived repositories and the merge queue are the caller's checks (they
/// need other domains); see the crate report for gaps.
pub async fn merge<W, S, I, M>(
    writer: &W,
    store: &S,
    issues: &I,
    merger: &M,
    principal: &Principal,
    req: MergeRequest<'_>,
) -> Result<MergeResult, PullError>
where
    W: RefWriter,
    S: PullStore,
    I: IssueBacking,
    M: MergeCommits,
{
    let pull = req.pull;
    // prepare_and_validate (merge.rb:174-205)
    if pull.is_draft() {
        return Err(fail(MergeFailCode::Draft, "Pull Request is still a draft"));
    }
    if !pull.is_open() || pull.is_merged() {
        return Err(fail(
            MergeFailCode::NotMergeable,
            "Pull Request is not mergeable",
        ));
    }
    match req.method {
        MergeMethod::Merge if !req.statuses.allows(MergeMethod::Merge) => {
            return Err(fail(
                MergeFailCode::MergeCommitBlocked,
                "Merge commits are not allowed on this repository.",
            ))
        }
        MergeMethod::Squash if !req.statuses.allows(MergeMethod::Squash) => {
            return Err(fail(
                MergeFailCode::SquashMergeBlocked,
                "Squash merges are not allowed on this repository.",
            ))
        }
        MergeMethod::Rebase if !req.statuses.allows(MergeMethod::Rebase) => {
            return Err(fail(
                MergeFailCode::RebaseMergeBlocked,
                "Rebase merges are not allowed on this repository.",
            ))
        }
        _ => {}
    }
    let base_repo = pull.base.repo.unwrap_or(pull.repo);
    let base_ref = RefName::new(&pull.base.qualified_ref())
        .map_err(|_| fail(MergeFailCode::BaseMissing, "Base branch no longer exists"))?;
    let Some(base_tip) = writer.current(base_repo, &base_ref).await? else {
        return Err(fail(
            MergeFailCode::BaseMissing,
            "Base branch no longer exists",
        ));
    };
    if pull.mergeable == Some(false) {
        return Err(fail(
            MergeFailCode::MergeConflict,
            "Pull Request has merge conflicts",
        ));
    }
    if req
        .expected_head
        .as_ref()
        .is_some_and(|h| *h != pull.head.sha)
    {
        return Err(fail(
            MergeFailCode::HeadMismatch,
            "Head branch was modified. Review and try the merge again.",
        ));
    }

    // perform (merge.rb:146-160): build the new commit(s), objects only.
    let message =
        req.messages
            .commit_message(req.method, req.title.as_deref(), req.message.as_deref());
    let spec = MergeSpec {
        repo: base_repo,
        method: req.method,
        base: base_tip.clone(),
        head: pull.head.sha.clone(),
        message,
        author: req.author.clone(),
        committer: req.committer.clone(),
    };
    let new_sha = match merger.create(&spec).await? {
        MergeOutcome::Created(oid) => oid,
        MergeOutcome::Conflict { .. } if req.method == MergeMethod::Rebase => {
            return Err(fail(MergeFailCode::Rebase, "This branch can't be rebased"))
        }
        MergeOutcome::Conflict { .. } => {
            return Err(fail(
                MergeFailCode::MergeConflict,
                "Pull Request has merge conflicts",
            ))
        }
    };
    if new_sha == base_tip {
        return Err(fail(
            MergeFailCode::Rewrite,
            "Could not re-write the merge commit for some reason",
        ));
    }

    // merge_base_ref.update (pull_request.rb:2029-2034) through the write path.
    let cmd =
        UpdateRef::new(base_repo, base_ref, base_tip.clone(), new_sha.clone()).map_err(|_| {
            fail(
                MergeFailCode::Rewrite,
                "Could not re-write the merge commit for some reason",
            )
        })?
        .with_origin(merge_origin(pull, &req.review, req.threads_resolved));
    match writer.update_ref(principal, cmd).await {
        Ok(_) => {}
        Err(ServiceError::Rejected(Rejection::ProtectedBranch { message })) => {
            return Err(PullError::Merge(MergeFailure::new(
                MergeFailCode::ProtectedBranch,
                message,
            )))
        }
        Err(ServiceError::Git(GitError::RefMoved { .. })) => {
            return Err(fail(
                MergeFailCode::ParentMismatch,
                "Base branch was modified. Review and try the merge again.",
            ))
        }
        Err(e) => return Err(PullError::Service(e)),
    }

    // post_merge (pull_request.rb:2079-2110): mark merged and close the issue.
    let merged = Merged {
        by: req.actor,
        merge_commit_sha: new_sha.clone(),
        base_sha: base_tip,
    };
    store.mark_merged(pull.id, &merged).await?;
    issues.close_for_merge(pull.issue_id, req.actor).await?;

    let (title, message, uses_defaults) =
        req.messages.determine(req.method, req.title, req.message);
    Ok(MergeResult {
        sha: new_sha,
        title,
        message,
        uses_defaults,
    })
}

/// Legacy `PullRequests::UpdateReviewsJob` dismissal step
/// (packages/pull_requests/app/jobs/pull_requests/update_reviews_job.rb):
/// after a push to the head, dismisses stale approvals when the base branch
/// asks for it. `statuses` come from [`reviews::review_statuses`] over the
/// latest enforced reviews. Returns the dismissals recorded.
pub async fn dismiss_stale_reviews_after_push<S: PullStore>(
    store: &S,
    pull: &PullRequest,
    actor: UserId,
    dismiss_stale_on_push: bool,
    require_last_push_approval: bool,
    statuses: &[(reviews::ReviewId, ReviewStatus)],
) -> Result<Vec<reviews::ReviewDismissed>, PullError> {
    let all = store.reviews(pull.id).await?;
    let approved = |id| all.iter().any(|r| r.id == id && r.is_approved());
    if !reviews::should_dismiss_stale_reviews(
        pull.is_open(),
        dismiss_stale_on_push,
        require_last_push_approval,
        false,
        false,
        statuses,
        approved,
    ) {
        return Ok(Vec::new());
    }
    let refs: Vec<&reviews::Review> = all.iter().collect();
    let plan = reviews::stale_dismissals(
        &refs,
        statuses,
        false,
        dismiss_stale_on_push,
        &pull.head.sha,
    );
    let mut events = Vec::new();
    for (id, reason) in plan {
        let Some(mut review) = all.iter().find(|r| r.id == id).cloned() else {
            continue;
        };
        // A halted dismissal (closed pull request) is skipped, as in legacy.
        if let Ok(event) = reviews::dismiss(&mut review, actor, reason, pull.is_open()) {
            store.save_review(&review).await?;
            store.record_dismissal(&event).await?;
            events.push(event);
        }
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::{MemIssueBacking, MemMerger, MemPullStore};
    use crate::merge_method::{merge_method_statuses, RepoMergeSettings};
    use crate::model::fixtures::{new_pull, oid, repo};
    use crate::reviews::{Review, ReviewId, ReviewState};
    use gitvault_core::memory::{
        AllowAll, MemDb, MemHooks, MemProtections, MemReconcile, MemRefs, MemRulesets,
    };
    use gitvault_core::protection::{BranchProtection, Enforcement};

    fn sig() -> Signature {
        Signature {
            name: "Mona".into(),
            email: "mona@example.com".into(),
            time: 0,
            tz: "+0000".into(),
        }
    }

    fn main_ref() -> RefName {
        RefName::new("refs/heads/main").unwrap()
    }

    #[tokio::test]
    async fn open_allocates_shared_number_and_rejects_duplicates() {
        let (store, issues) = (MemPullStore::default(), MemIssueBacking::default());
        issues.seed_numbers(repo(1), 41);
        let pull = open_pull_request(&store, &issues, new_pull(), CreateFacts::default())
            .await
            .unwrap();
        assert_eq!(pull.number.0, 42);
        assert_eq!(issues.issues()[0].1.number.0, 42);
        assert!(pull.is_open());

        let err = open_pull_request(&store, &issues, new_pull(), CreateFacts::default())
            .await
            .unwrap_err();
        let PullError::Validation(e) = err else {
            panic!()
        };
        assert_eq!(
            e[0].full_message(),
            "A pull request already exists for octo:feature."
        );
        assert_eq!(
            issues.issues().len(),
            1,
            "no issue is created for an invalid pull request"
        );
    }

    async fn setup() -> (MemPullStore, MemIssueBacking, PullRequest) {
        let (store, issues) = (MemPullStore::default(), MemIssueBacking::default());
        let mut pull = open_pull_request(&store, &issues, new_pull(), CreateFacts::default())
            .await
            .unwrap();
        pull.mergeable = Some(true);
        store.put(pull.clone());
        (store, issues, pull)
    }

    fn request<'a>(
        pull: &'a PullRequest,
        settings: &'a RepoMergeSettings,
        method: MergeMethod,
    ) -> MergeRequest<'a> {
        MergeRequest {
            pull,
            actor: UserId(9),
            method,
            title: None,
            message: None,
            expected_head: None,
            statuses: merge_method_statuses(settings, None),
            messages: MessageContext {
                settings,
                number: pull.number.0,
                title: &pull.title,
                body: pull.body.as_deref(),
                head_owner_login: "octo",
                head_ref: "feature",
                commits: &[],
                author_emails: &[],
                corrupt: false,
            },
            author: sig(),
            committer: sig(),
            review: reviews::decision_without_policy(&[]),
            threads_resolved: true,
        }
    }

    #[tokio::test]
    async fn merge_origin_satisfies_pull_request_rule() {
        use gitvault_core::memory::MemStatusChecks;
        use gitvault_core::protection::PullRequestRule;
        use std::collections::HashSet;

        let (store, issues, pull) = setup().await;
        let refs = MemRefs::default();
        refs.set(repo(1), &main_ref(), oid('a'));
        let (db, rec, hooks, rules) = (
            MemDb::default(),
            MemReconcile::default(),
            MemHooks::default(),
            MemRulesets::default(),
        );
        let prot = MemProtections::default();
        let mut bp = BranchProtection::new(1, "main");
        bp.pull_request = Some(PullRequestRule {
            enforcement: Enforcement::Everyone,
            allowances: HashSet::new(),
        });
        bp.required_review_thread_resolution = Some(Enforcement::Everyone);
        prot.add(repo(1), bp);
        let checks = MemStatusChecks::default();
        let svc = UpdateRefService {
            refs: &refs,
            tx: &db,
            reconcile: &rec,
            authz: &AllowAll,
            protections: &prot,
            hooks: &hooks,
            rulesets: &rules,
            status_checks: &checks,
        };
        let merger = MemMerger::new(oid('d'));
        let settings = RepoMergeSettings::default();
        let p = Principal::actor(9);

        // Review policy not met: the rule fails with the decision's message.
        let mut r = request(&pull, &settings, MergeMethod::Merge);
        r.review = reviews::ReviewDecision {
            fulfilled: false,
            code: reviews::DecisionCode::ReviewPolicyNotSatisfied,
            summary: Some("Review required".into()),
            message: Some(reviews::required_reviews_message(1)),
        };
        let err = merge(&svc, &store, &issues, &merger, &p, r).await.unwrap_err();
        let PullError::Merge(f) = err else { panic!("{err:?}") };
        assert_eq!(f.code, MergeFailCode::ProtectedBranch);
        assert_eq!(f.message, "At least 1 approving review is required by reviewers with write access.");

        // Unresolved threads still block.
        let mut r = request(&pull, &settings, MergeMethod::Merge);
        r.threads_resolved = false;
        let err = merge(&svc, &store, &issues, &merger, &p, r).await.unwrap_err();
        let PullError::Merge(f) = err else { panic!("{err:?}") };
        assert_eq!(f.message, "All comments must be resolved.");

        // A direct write is still refused.
        let direct = UpdateRef::new(repo(1), main_ref(), oid('a'), oid('e')).unwrap();
        let err = svc.update_ref(&p, direct).await.unwrap_err();
        assert_eq!(
            err,
            ServiceError::Rejected(Rejection::ProtectedBranch {
                message: format!("All comments must be resolved. {PULL_REQUEST_REQUIRED}")
            })
        );

        // Review fulfilled, threads resolved: the merge goes through.
        merge(&svc, &store, &issues, &merger, &p, request(&pull, &settings, MergeMethod::Merge))
            .await
            .unwrap();
        assert_eq!(refs.get(repo(1), &main_ref()), Some(oid('d')));
        assert!(checks.queries().is_empty(), "no status checks are required");
    }

    #[tokio::test]
    async fn merge_moves_base_through_update_ref_and_closes_issue() {
        let (store, issues, pull) = setup().await;
        let refs = MemRefs::default();
        refs.set(repo(1), &main_ref(), oid('a'));
        let (db, rec, prot, hooks, rules) = (
            MemDb::default(),
            MemReconcile::default(),
            MemProtections::default(),
            MemHooks::default(),
            MemRulesets::default(),
        );
        let svc = UpdateRefService {
            refs: &refs,
            tx: &db,
            reconcile: &rec,
            authz: &AllowAll,
            protections: &prot,
            hooks: &hooks,
            rulesets: &rules,
            status_checks: &gitvault_core::memory::FailClosedStatusChecks,
        };
        let merger = MemMerger::new(oid('d'));
        let settings = RepoMergeSettings::default();

        let out = merge(
            &svc,
            &store,
            &issues,
            &merger,
            &Principal::actor(9),
            request(&pull, &settings, MergeMethod::Merge),
        )
        .await
        .unwrap();

        assert_eq!(out.sha, oid('d'));
        assert!(out.uses_defaults);
        assert_eq!(
            out.title.as_deref(),
            Some("Merge pull request #1 from octo/feature")
        );
        assert_eq!(refs.get(repo(1), &main_ref()), Some(oid('d')));
        assert_eq!(
            db.records().len(),
            1,
            "history and outbox are written by the write path"
        );
        assert_eq!(
            merger.calls()[0].message,
            "Merge pull request #1 from octo/feature\n\nAdd feature"
        );
        let stored = store.get(repo(1), pull.number).await.unwrap().unwrap();
        assert!(stored.is_merged() && !stored.is_open());
        assert_eq!(issues.is_open(pull.issue_id), Some(false));
    }

    #[tokio::test]
    async fn protections_and_moved_base_are_merge_failures() {
        let (store, issues, pull) = setup().await;
        let refs = MemRefs::default();
        refs.set(repo(1), &main_ref(), oid('a'));
        let (db, rec, hooks, rules) = (
            MemDb::default(),
            MemReconcile::default(),
            MemHooks::default(),
            MemRulesets::default(),
        );
        let prot = MemProtections::default();
        let mut bp = BranchProtection::new(1, "main");
        bp.lock_branch = Some(Enforcement::Everyone);
        prot.add(repo(1), bp);
        let svc = UpdateRefService {
            refs: &refs,
            tx: &db,
            reconcile: &rec,
            authz: &AllowAll,
            protections: &prot,
            hooks: &hooks,
            rulesets: &rules,
            status_checks: &gitvault_core::memory::FailClosedStatusChecks,
        };
        let merger = MemMerger::new(oid('d'));
        let settings = RepoMergeSettings::default();

        let err = merge(
            &svc,
            &store,
            &issues,
            &merger,
            &Principal::actor(9),
            request(&pull, &settings, MergeMethod::Squash),
        )
        .await
        .unwrap_err();
        let PullError::Merge(f) = err else {
            panic!("{err:?}")
        };
        assert_eq!(f.code, MergeFailCode::ProtectedBranch);
        assert_eq!(f.message, "Cannot change this locked branch");
        assert_eq!(refs.get(repo(1), &main_ref()), Some(oid('a')));
        assert!(!store
            .get(repo(1), pull.number)
            .await
            .unwrap()
            .unwrap()
            .is_merged());
    }

    #[tokio::test]
    async fn validation_failures_use_legacy_messages() {
        let (store, issues, mut pull) = setup().await;
        let refs = MemRefs::default();
        let (db, rec, prot, hooks, rules) = (
            MemDb::default(),
            MemReconcile::default(),
            MemProtections::default(),
            MemHooks::default(),
            MemRulesets::default(),
        );
        let svc = UpdateRefService {
            refs: &refs,
            tx: &db,
            reconcile: &rec,
            authz: &AllowAll,
            protections: &prot,
            hooks: &hooks,
            rulesets: &rules,
            status_checks: &gitvault_core::memory::FailClosedStatusChecks,
        };
        let merger = MemMerger::new(oid('d'));
        let p = Principal::actor(9);

        let settings = RepoMergeSettings {
            allow_squash: false,
            ..Default::default()
        };
        let err = merge(
            &svc,
            &store,
            &issues,
            &merger,
            &p,
            request(&pull, &settings, MergeMethod::Squash),
        )
        .await
        .unwrap_err();
        assert_eq!(
            err,
            fail(
                MergeFailCode::SquashMergeBlocked,
                "Squash merges are not allowed on this repository."
            )
        );

        let settings = RepoMergeSettings::default();
        let err = merge(
            &svc,
            &store,
            &issues,
            &merger,
            &p,
            request(&pull, &settings, MergeMethod::Merge),
        )
        .await
        .unwrap_err();
        assert_eq!(
            err,
            fail(MergeFailCode::BaseMissing, "Base branch no longer exists")
        );

        refs.set(repo(1), &main_ref(), oid('a'));
        let mut r = request(&pull, &settings, MergeMethod::Merge);
        r.expected_head = Some(oid('9'));
        let err = merge(&svc, &store, &issues, &merger, &p, r)
            .await
            .unwrap_err();
        assert_eq!(
            err,
            fail(
                MergeFailCode::HeadMismatch,
                "Head branch was modified. Review and try the merge again."
            )
        );

        merger.push(Ok(MergeOutcome::Conflict {
            paths: vec!["a.txt".into()],
        }));
        let err = merge(
            &svc,
            &store,
            &issues,
            &merger,
            &p,
            request(&pull, &settings, MergeMethod::Rebase),
        )
        .await
        .unwrap_err();
        assert_eq!(
            err,
            fail(MergeFailCode::Rebase, "This branch can't be rebased")
        );

        pull.set_draft(true);
        let err = merge(
            &svc,
            &store,
            &issues,
            &merger,
            &p,
            request(&pull, &settings, MergeMethod::Merge),
        )
        .await
        .unwrap_err();
        assert_eq!(
            err,
            fail(MergeFailCode::Draft, "Pull Request is still a draft")
        );
        assert_eq!(refs.cas_calls(), 0);
    }

    #[tokio::test]
    async fn stale_approvals_are_dismissed_after_push() {
        let (store, _issues, pull) = setup().await;
        let mk = |id, user, state| Review {
            id: ReviewId(id),
            pull: pull.id,
            user: UserId(user),
            state,
            body: None,
            head_sha: oid('1'),
            merge_base_sha: None,
            comment_count: 0,
        };
        store
            .save_review(&mk(1, 8, ReviewState::Approved))
            .await
            .unwrap();
        store
            .save_review(&mk(2, 9, ReviewState::Approved))
            .await
            .unwrap();
        let statuses = [
            (ReviewId(1), ReviewStatus::StaleHeadChanged),
            (ReviewId(2), ReviewStatus::Current),
        ];

        let none =
            dismiss_stale_reviews_after_push(&store, &pull, UserId(1), false, false, &statuses)
                .await
                .unwrap();
        assert!(none.is_empty());
        let events =
            dismiss_stale_reviews_after_push(&store, &pull, UserId(1), true, false, &statuses)
                .await
                .unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].after_commit_oid, Some(pull.head.sha.clone()));
        let reviews = store.reviews(pull.id).await.unwrap();
        assert_eq!(reviews[0].state, ReviewState::Dismissed);
        assert_eq!(reviews[1].state, ReviewState::Approved);
        assert_eq!(store.dismissals().len(), 1);
    }
}
