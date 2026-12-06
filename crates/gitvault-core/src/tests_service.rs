#[cfg(test)]
mod tests {
    use crate::auth::Principal;
    use crate::error::{ErrorKind, GitError, ServiceError, StorageError};
    use crate::ids::RepoId;
    use crate::memory::{AllowAll, DenyAll, MemDb, MemReconcile, MemRefs};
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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll };

        let out = svc.update_ref(&Principal::Anonymous, update(A, B)).await.unwrap();

        assert_eq!(out.after, oid(B));
        assert_eq!(refs.get(repo(), &name()), Some(oid(B)));
        assert_eq!(db.records().len(), 1);
        assert_eq!(db.outbox().len(), 1);
        assert!(rec.queued().is_empty());
    }

    #[tokio::test]
    async fn denied_command_never_touches_git_or_db() {
        let refs = MemRefs::default();
        refs.set(repo(), &name(), oid(A));
        let (db, rec) = (MemDb::default(), MemReconcile::default());
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &DenyAll };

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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll };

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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll };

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
        let svc = UpdateRefService { refs: &refs, tx: &db, reconcile: &rec, authz: &AllowAll };

        svc.update_ref(&Principal::Anonymous, update(Z, A)).await.unwrap();

        assert_eq!(refs.get(repo(), &name()), Some(oid(A)));
    }
}
