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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default() };

        let out = svc.update_ref(&Principal::Actor { id: 7 }, update(A, B)).await.unwrap();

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
    async fn denied_command_never_touches_git_or_db() {
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        let (db, rec) = (MemDb::default(), MemReconcile::default());
        let (prot, hooks) = (MemProtections::default(), MemHooks::default());
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &DenyAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default() };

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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default() };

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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default() };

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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default() };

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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default() };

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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default() };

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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &MemRulesets::default() };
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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &rs };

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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll, protections: &prot, hooks: &hooks, rulesets: &rs };

        svc.update_ref(&Principal::Anonymous, update(A, B)).await.unwrap();
        assert_eq!(refs.get(repo(), &name()), Some(oid(B)));
    }
}
