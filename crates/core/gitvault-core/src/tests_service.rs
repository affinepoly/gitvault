#[cfg(test)]
mod tests {
    use crate::auth::Principal;
    use crate::error::{ErrorKind, GitError, ServiceError, StorageError};
    use crate::ids::RepoId;
    use crate::memory::{AllowAll, DenyAll, MemDb, MemHooks, MemProtections, MemReconcile, MemRefs, MemRulesets};
    use crate::refs::{Oid, RefName, UpdateRef};
    use crate::service::UpdateRefService;

    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";
    const Z: &str = "0000000000000000000000000000000000000000";

    fn repo() -> RepoId {
        RepoId::new(42).unwrap()
    }
    fn name() -> RefName {
        RefName::new("refs/heads/main").unwrap()
    }
    fn oid(s: &str) -> Oid {
        Oid::new(s).unwrap()
    }
    fn update(old: &str, new: &str) -> UpdateRef {
        UpdateRef::new(repo(), name(), oid(old), oid(new)).unwrap()
    }

    #[tokio::test]
    async fn happy_path_moves_ref_writes_history_and_outbox() {
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        let (db, rec) = (MemDb::default(), MemReconcile::default());
        let (prot, hooks) = (MemProtections::default(), MemHooks::default());
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &crate::memory::FailClosedStatusChecks };

        let out = svc.update_ref(&Principal::actor(7), update(A, B)).await.unwrap();

        assert_eq!(out.after, oid(B));
        assert_eq!(refs.get(repo(), &name()), Some(oid(B)));
        assert_eq!(db.records().len(), 1);
        let outbox = db.outbox();
        assert_eq!(outbox.len(), 1);
        assert_eq!(outbox[0].actor, Some(7));
        assert_eq!(outbox[0].repo, repo());
        assert_eq!(
            outbox[0].payload,
            crate::outbox::OutboxPayload::RefUpdated { ref_name: name(), before: oid(A), after: oid(B), forced: None }
        );
        assert!(rec.queued().is_empty());
    }

    #[tokio::test]
    async fn forced_is_recorded_when_the_rules_computed_fast_forward() {
        use crate::outbox::OutboxPayload;
        use crate::protection::BranchProtection;
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        let (db, rec, hooks) = (MemDb::default(), MemReconcile::default(), MemHooks::default());
        let prot = MemProtections::default();
        // Force pushes blocked, but actor 7 may force push.
        let mut p = BranchProtection::new(1, "main");
        p.block_force_pushes = Some(std::collections::HashSet::from([7]));
        prot.add(repo(), p);
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &crate::memory::FailClosedStatusChecks };

        svc.update_ref(&Principal::actor(7), update(A, B)).await.unwrap();
        let OutboxPayload::RefUpdated { forced, .. } = &db.outbox()[0].payload else { panic!() };
        assert_eq!(*forced, Some(true), "B does not descend from A");
    }

    #[tokio::test]
    async fn denied_command_never_touches_git_or_db() {
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        let (db, rec) = (MemDb::default(), MemReconcile::default());
        let (prot, hooks) = (MemProtections::default(), MemHooks::default());
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &DenyAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &crate::memory::FailClosedStatusChecks };

        let err = svc.update_ref(&Principal::Anonymous, update(A, B)).await.unwrap_err();

        assert_eq!(err, ServiceError::Unauthorized);
        assert_eq!(refs.cas_calls(), 0);
        assert!(db.records().is_empty());
    }

    #[tokio::test]
    async fn cas_mismatch_is_a_conflict_and_writes_nothing() {
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(B)); // someone else moved it
        let (db, rec) = (MemDb::default(), MemReconcile::default());
        let (prot, hooks) = (MemProtections::default(), MemHooks::default());
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &crate::memory::FailClosedStatusChecks };

        let err = svc.update_ref(&Principal::Anonymous, update(A, Z)).await.unwrap_err();

        assert_eq!(err.kind(), ErrorKind::Conflict);
        assert_eq!(err, ServiceError::Git(GitError::RefMoved { actual: Some(oid(B)) }));
        assert_eq!(refs.get(repo(), &name()), Some(oid(B)));
        assert!(db.records().is_empty());
        assert!(db.outbox().is_empty());
        assert!(rec.queued().is_empty());
    }

    #[tokio::test]
    async fn db_failure_after_git_success_is_retryable_and_reconcile_is_queued() {
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        let db = MemDb::default();
        db.fail_next(StorageError::Deadlock);
        let rec = MemReconcile::default();
        let (prot, hooks) = (MemProtections::default(), MemHooks::default());
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &crate::memory::FailClosedStatusChecks };

        let err = svc.update_ref(&Principal::Anonymous, update(A, B)).await.unwrap_err();

        assert_eq!(err.kind(), ErrorKind::Retryable);
        // git moved; the gap is recorded for the reconciler, not silently dropped.
        assert_eq!(refs.get(repo(), &name()), Some(oid(B)));
        assert_eq!(rec.queued().len(), 1);
        assert!(db.records().is_empty());
    }

    #[tokio::test]
    async fn create_uses_zero_old_oid() {
        let refs = MemRefs::default();
        let (db, rec) = (MemDb::default(), MemReconcile::default());
        let (prot, hooks) = (MemProtections::default(), MemHooks::default());
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &crate::memory::FailClosedStatusChecks };

        svc.update_ref(&Principal::Anonymous, update(Z, A)).await.unwrap();

        assert_eq!(refs.get(repo(), &name()), Some(oid(A)));
    }

    #[tokio::test]
    async fn protection_rejection_happens_before_git_and_db() {
        use crate::error::Rejection;
        use crate::protection::BranchProtection;
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        let (db, rec, hooks) = (MemDb::default(), MemReconcile::default(), MemHooks::default());
        let prot = MemProtections::default();
        let mut p = BranchProtection::new(1, "main");
        p.block_force_pushes = Some(Default::default()); // A -> B is not a fast-forward here
        prot.add(repo(), p);
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &crate::memory::FailClosedStatusChecks };

        let err = svc.update_ref(&Principal::Anonymous, update(A, B)).await.unwrap_err();

        assert_eq!(err, ServiceError::Rejected(Rejection::ProtectedBranch { message: "Cannot force-push to this branch".into() }));
        assert_eq!(refs.cas_calls(), 0);
        assert_eq!(hooks.calls(), 0, "rules run before hooks");
        assert!(db.records().is_empty());
    }

    #[tokio::test]
    async fn hook_rejection_stops_the_write() {
        use crate::error::Rejection;
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        let (db, rec, prot, hooks) = (MemDb::default(), MemReconcile::default(), MemProtections::default(), MemHooks::default());
        hooks.reject_when_name_contains("main", "no pushes to main\n");
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &crate::memory::FailClosedStatusChecks };

        let err = svc.update_ref(&Principal::Anonymous, update(A, B)).await.unwrap_err();

        assert_eq!(err, ServiceError::Rejected(Rejection::HookFailed { output: "no pushes to main\n".into() }));
        assert_eq!(refs.cas_calls(), 0);
    }

    #[tokio::test]
    async fn writes_outside_refs_namespace_are_refused_even_deletes() {
        use crate::error::Rejection;
        use crate::refs::RefName;
        let refs = MemRefs::default();
        let (db, rec, prot, hooks) = (MemDb::default(), MemReconcile::default(), MemProtections::default(), MemHooks::default());
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &crate::memory::FailClosedStatusChecks };
        let cmd = UpdateRef::new(repo(), RefName::new("HEAD").unwrap(), oid(A), Oid::new(&"0".repeat(40)).unwrap()).unwrap();
        let err = svc.update_ref(&Principal::Anonymous, cmd).await.unwrap_err();
        assert_eq!(err, ServiceError::Rejected(Rejection::InvalidName("Refusing to write ref outside the refs/ namespace".into())));
        assert_eq!(refs.cas_calls(), 0);
    }

    fn ruleset(id: u64, rules: Vec<crate::rulesets::Rule>) -> crate::rulesets::Ruleset {
        use crate::rulesets::*;
        Ruleset {
            id,
            name: format!("rs{id}"),
            source: Source::Repository,
            target: Target::Branch,
            enforcement: RulesetEnforcement::Active,
            ref_name: Some(RefNameCondition { include: vec!["~DEFAULT_BRANCH".into()], exclude: vec![] }),
            bypass_actors: vec![],
            rules,
        }
    }

    #[tokio::test]
    async fn ruleset_violation_happens_before_git_and_lists_classic_failures_too() {
        use crate::error::Rejection;
        use crate::protection::BranchProtection;
        use crate::rulesets::Rule;
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        let (db, rec, hooks) = (MemDb::default(), MemReconcile::default(), MemHooks::default());
        let prot = MemProtections::default();
        let mut p = BranchProtection::new(1, "main");
        p.lock_branch = Some(crate::protection::Enforcement::Everyone);
        prot.add(repo(), p);
        let rs = MemRulesets::default();
        rs.set_default_branch(repo(), "main");
        rs.add(repo(), ruleset(7, vec![Rule::NonFastForward]));
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &rs, status_checks: &crate::memory::FailClosedStatusChecks };

        let err = svc.update_ref(&Principal::Anonymous, update(A, B)).await.unwrap_err();

        let message = "Repository rule violations found\n\nCannot force-push to this branch\n\nCannot change this locked branch\n\n";
        assert_eq!(err, ServiceError::Rejected(Rejection::RulesetViolation { message: message.into() }));
        assert_eq!(refs.cas_calls(), 0);
        assert_eq!(hooks.calls(), 0);
    }

    #[tokio::test]
    async fn evaluate_mode_ruleset_never_blocks() {
        use crate::rulesets::{Rule, RulesetEnforcement};
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        let (db, rec, prot, hooks) = (MemDb::default(), MemReconcile::default(), MemProtections::default(), MemHooks::default());
        let rs = MemRulesets::default();
        rs.set_default_branch(repo(), "main");
        let mut r = ruleset(1, vec![Rule::Update, Rule::NonFastForward]);
        r.enforcement = RulesetEnforcement::Evaluate;
        rs.add(repo(), r);
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &rs, status_checks: &crate::memory::FailClosedStatusChecks };

        svc.update_ref(&Principal::Anonymous, update(A, B)).await.unwrap();
        assert_eq!(refs.get(repo(), &name()), Some(oid(B)));
    }

    mod workflows {
        use super::*;
        use crate::auth::{Action, CredentialAuthorizer, CredentialGrant, CredentialKind, Grant, RepoFacts};
        use crate::error::Rejection;
        use crate::memory::{MemGrants, MemRepoFacts};
        use std::sync::Arc;

        const W1: &str = "3333333333333333333333333333333333333333";
        const W2: &str = "4444444444444444444444444444444444444444";

        /// Writes refs; `workflows` adds the workflow permission.
        #[derive(Debug)]
        struct Tok {
            workflows: bool,
            kind: CredentialKind,
        }
        impl CredentialGrant for Tok {
            fn kind(&self) -> CredentialKind {
                self.kind
            }
            fn permits(&self, a: Action, _: &RepoFacts) -> bool {
                match a {
                    Action::ReadRefs | Action::WriteRef => true,
                    Action::WriteWorkflowRef => self.workflows,
                    _ => false,
                }
            }
        }

        struct Fx {
            refs: MemRefs,
            authz: CredentialAuthorizer<MemGrants, MemRepoFacts>,
        }

        /// `main` at A has `ci.yml` = W1. B changes it to W2 and adds a README.
        fn fx() -> Fx {
            let refs = MemRefs::default();
            refs.set(repo(), &name(), oid(A));
            refs.add_file(oid(A), ".gitvault/workflows/ci.yml", oid(W1));
            refs.add_file(oid(B), ".gitvault/workflows/ci.yml", oid(W2));
            refs.add_file(oid(B), "README", oid(W1));
            let users = MemGrants::default();
            users.grant(7, Action::WriteRef, repo());
            let facts = MemRepoFacts::default();
            facts.insert(RepoFacts { id: repo(), public: false, owner_id: 1, owner_is_org: false });
            Fx { refs, authz: CredentialAuthorizer::new(users, facts) }
        }

        async fn run(f: &Fx, p: &Principal, cmd: UpdateRef) -> Result<(), ServiceError> {
            let (db, rec, prot, hooks) = (MemDb::default(), MemReconcile::default(), MemProtections::default(), MemHooks::default());
            let svc = UpdateRefService { refs: &f.refs, tx: &db, reconcile: &rec, authz: &f.authz, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &crate::memory::FailClosedStatusChecks };
            svc.update_ref(p, cmd).await.map(|_| ())
        }

        fn token(workflows: bool, kind: CredentialKind) -> Principal {
            Principal::with_grant(7, Arc::new(Tok { workflows, kind }))
        }

        #[tokio::test]
        async fn token_without_workflow_scope_cannot_change_workflow_files() {
            let f = fx();
            let err = run(&f, &token(false, CredentialKind::PersonalAccessToken), update(A, B)).await.unwrap_err();
            assert_eq!(
                err,
                ServiceError::Rejected(Rejection::WorkflowUpdate {
                    path: ".gitvault/workflows/ci.yml".into(),
                    kind: CredentialKind::PersonalAccessToken
                })
            );
            assert_eq!(f.refs.cas_calls(), 0);
        }

        #[tokio::test]
        async fn workflow_scope_or_session_may_change_workflow_files() {
            let f = fx();
            run(&f, &token(true, CredentialKind::PersonalAccessToken), update(A, B)).await.unwrap();
            let f = fx();
            run(&f, &Principal::actor(7), update(A, B)).await.unwrap();
        }

        #[tokio::test]
        async fn installation_without_workflows_permission_is_rejected() {
            let f = fx();
            let inst = Principal::Installation {
                installation_id: 1,
                bot_id: 99,
                grant: Grant::new(Tok { workflows: false, kind: CredentialKind::App }),
            };
            let err = run(&f, &inst, update(A, B)).await.unwrap_err();
            assert!(matches!(err, ServiceError::Rejected(Rejection::WorkflowUpdate { kind: CredentialKind::App, .. })));
        }

        #[tokio::test]
        async fn files_already_on_a_branch_and_deletions_are_allowed() {
            // B's workflow blob is already on another branch.
            let f = fx();
            let other = RefName::new("refs/heads/other").unwrap();
            f.refs.set(repo(), &other, oid(W2));
            f.refs.add_file(oid(W2), ".gitvault/workflows/ci.yml", oid(W2));
            run(&f, &token(false, CredentialKind::FineGrainedToken), update(A, B)).await.unwrap();

            // Unchanged workflow file (still at its `main` blob).
            let f = fx();
            f.refs.add_file(oid(B), ".gitvault/workflows/ci.yml", oid(W1));
            run(&f, &token(false, CredentialKind::FineGrainedToken), update(A, B)).await.unwrap();

            let f = fx();
            run(&f, &token(false, CredentialKind::FineGrainedToken), update(A, Z)).await.unwrap();
        }
    }

    #[tokio::test]
    async fn status_checks_are_judged_on_the_commit_graph_and_pr_merges_use_the_head() {
        use crate::error::Rejection;
        use crate::memory::MemStatusChecks;
        use crate::ports::{CommitInfo, StatusCheckCommits};
        use crate::protection::{BranchProtection, Enforcement, StatusCheckVerdict};
        use crate::refs::{PullRequestMerge, ReviewVerdict, WriteOrigin};
        const C: &str = "3333333333333333333333333333333333333333";
        const T1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        const T2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        refs.add_commit(oid(A), CommitInfo { tree: oid(T1), parents: vec![] });
        // B: a squash commit on A, with the head C's tree.
        refs.add_commit(oid(B), CommitInfo { tree: oid(T2), parents: vec![oid(A)] });
        refs.add_commit(oid(C), CommitInfo { tree: oid(T2), parents: vec![oid(A)] });
        let (db, rec, hooks) = (MemDb::default(), MemReconcile::default(), MemHooks::default());
        let prot = MemProtections::default();
        let mut p = BranchProtection::new(1, "main");
        p.required_status_checks = Some((Enforcement::Everyone, vec!["ci".into()]));
        prot.add(repo(), p);
        let checks = MemStatusChecks::default();
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &checks };

        let err = svc.update_ref(&Principal::Anonymous, update(A, B)).await.unwrap_err();
        assert_eq!(err, ServiceError::Rejected(Rejection::ProtectedBranch { message: "Required status check \"ci\" is expected.".into() }));
        assert_eq!(
            checks.queries()[0],
            StatusCheckCommits { after: oid(B), after_tree: oid(T2), parents: vec![(oid(A), oid(T1))], before: Some(oid(A)) }
        );

        // A pull request merge is judged with the base tip and the head as parents.
        checks.set(&["ci"], StatusCheckVerdict::Fulfilled);
        let merge = update(A, B).with_origin(WriteOrigin::PullRequestMerge(PullRequestMerge {
            number: 1,
            head: oid(C),
            review: ReviewVerdict::Fulfilled,
            threads_resolved: true,
        }));
        svc.update_ref(&Principal::Anonymous, merge).await.unwrap();
        assert_eq!(checks.queries()[1].parents, vec![(oid(A), oid(T1)), (oid(C), oid(T2))]);
        assert_eq!(refs.get(repo(), &name()), Some(oid(B)));
    }

    #[tokio::test]
    async fn status_checks_fail_closed_without_commit_data() {
        use crate::error::Rejection;
        use crate::memory::MemStatusChecks;
        use crate::protection::{BranchProtection, Enforcement, StatusCheckVerdict};
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        let (db, rec, hooks) = (MemDb::default(), MemReconcile::default(), MemHooks::default());
        let prot = MemProtections::default();
        let mut p = BranchProtection::new(1, "main");
        p.required_status_checks = Some((Enforcement::Everyone, vec!["ci".into()]));
        prot.add(repo(), p);
        let checks = MemStatusChecks::default();
        checks.set(&["ci"], StatusCheckVerdict::Fulfilled);
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default(), status_checks: &checks };

        let err = svc.update_ref(&Principal::Anonymous, update(A, B)).await.unwrap_err();
        assert_eq!(err, ServiceError::Rejected(Rejection::ProtectedBranch { message: "Required status check \"ci\" is expected.".into() }));
        assert!(checks.queries().is_empty());
    }
}
