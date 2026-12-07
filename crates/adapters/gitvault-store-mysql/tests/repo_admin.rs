//! Integration tests for the repository administration and LFS adapters
//! against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test repo_admin -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the fixture recreates the tables of
//! `schemas/repo_admin` and `schemas/repositories/0001_baseline.sql`.

use gitvault_core::error::StorageError;
use gitvault_core::RepoId;
use gitvault_repo_admin::autolink::{Autolink, AutolinkStore};
use gitvault_repo_admin::deploy_key::{DeployKey, DeployKeyStore};
use gitvault_repo_admin::invitation::{Invitation, InvitationStore, InvitePermission};
use gitvault_repo_admin::star::{Star, StarStore};
use gitvault_repo_admin::topic::TopicStore;
use gitvault_store_mysql::lfs::{LfsLockRow, LfsObjectRow, MediaBlobState, MysqlLfs};
use gitvault_store_mysql::repo_admin::{MysqlAutolinks, MysqlDeployKeys, MysqlInvitations, MysqlStars, MysqlTopics};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

mod common;

const REPO_ADMIN: &str = include_str!("../../../../schemas/repo_admin/0001_baseline.sql");
const LFS_LOCKS: &str = include_str!("../../../../schemas/repo_admin/0002_lfs_locks.sql");
const REPOSITORIES: &str = include_str!("../../../../schemas/repositories/0001_baseline.sql");

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL").expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn pool() -> MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(8).connect(&url()).await.expect("connect");
    common::reset(&pool, &[REPO_ADMIN, LFS_LOCKS, REPOSITORIES]).await;
    sqlx::query(
        "INSERT INTO repositories (id, owner_id, name, owner_login, public, created_at, updated_at, active) \
         VALUES (7, 9, 'web', 'acme', 1, NOW(), NOW(), 1)",
    )
    .execute(&pool)
    .await
    .expect("repository");
    pool
}

fn repo() -> RepoId {
    RepoId::new(7).unwrap()
}

fn key(fp: &str) -> DeployKey {
    DeployKey {
        id: 0,
        repository_id: repo(),
        key: format!("ssh-ed25519 AAAA{fp}"),
        stored_title: Some("deploy".into()),
        fingerprint_sha256: fp.into(),
        read_only: true,
        verified: true,
        creator_id: Some(3),
        created_at: 1_700_000_000,
        accessed_at: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn repo_admin_round_trips() {
    let pool = pool().await;

    // Deploy keys.
    let keys = MysqlDeployKeys::new(pool.clone());
    let k = keys.insert(key("fp1")).await.unwrap();
    assert_eq!(keys.list(repo()).await.unwrap(), vec![k.clone()]);
    assert_eq!(keys.find(k.id).await.unwrap(), Some(k.clone()));
    assert_eq!(keys.find_by_fingerprint("fp1").await.unwrap(), Some(k.clone()));
    assert_eq!(keys.get(RepoId::new(8).unwrap(), k.id).await.unwrap(), None);
    assert!(keys.fingerprint_in_use("fp1").await.unwrap());
    assert!(matches!(keys.insert(key("fp1")).await, Err(StorageError::Conflict { .. })));
    sqlx::query("INSERT INTO public_keys (user_id, `key`, username, fingerprint_sha256) VALUES (3, 'ssh-rsa X', 'u', 'userfp')")
        .execute(&pool)
        .await
        .unwrap();
    assert!(keys.fingerprint_in_use("userfp").await.unwrap());
    assert_eq!(keys.find_by_fingerprint("userfp").await.unwrap(), None, "user keys are not deploy keys");
    assert!(keys.delete(repo(), k.id).await.unwrap());
    assert!(!keys.delete(repo(), k.id).await.unwrap());

    // Stars.
    let stars = MysqlStars::new(pool.clone());
    assert!(stars.add(Star { user_id: 3, repository_id: repo(), created_at: 1_700_000_000 }).await.unwrap());
    assert!(!stars.add(Star { user_id: 3, repository_id: repo(), created_at: 1_700_000_001 }).await.unwrap());
    assert!(stars.add(Star { user_id: 4, repository_id: repo(), created_at: 1_700_000_100 }).await.unwrap());
    assert_eq!(stars.count(repo()).await.unwrap(), 2);
    assert_eq!(stars.for_repo(repo()).await.unwrap().iter().map(|s| s.user_id).collect::<Vec<_>>(), vec![3, 4]);
    assert_eq!(stars.for_user(4).await.unwrap()[0].created_at, 1_700_000_100);
    assert!(stars.get(repo(), 3).await.unwrap().is_some());
    assert!(stars.remove(repo(), 3).await.unwrap());
    assert_eq!(stars.count(repo()).await.unwrap(), 1);

    // Topics.
    let topics = MysqlTopics::new(pool.clone());
    topics.set(repo(), &["rust".into(), "git".into()]).await.unwrap();
    assert_eq!(topics.list(repo()).await.unwrap(), vec!["rust".to_owned(), "git".to_owned()]);
    topics.set(repo(), &["git".into(), "mysql".into()]).await.unwrap();
    assert_eq!(topics.list(repo()).await.unwrap(), vec!["git".to_owned(), "mysql".to_owned()]);
    topics.set(repo(), &[]).await.unwrap();
    assert!(topics.list(repo()).await.unwrap().is_empty());

    // Autolinks.
    let links = MysqlAutolinks::new(pool.clone());
    let l = links
        .insert(Autolink {
            id: 0,
            repository_id: repo(),
            key_prefix: "TICKET-".into(),
            url_template: "https://t.example.com/<num>".into(),
            is_alphanumeric: false,
        })
        .await
        .unwrap();
    assert_eq!(links.get(repo(), l.id).await.unwrap(), Some(l.clone()));
    assert!(matches!(links.insert(Autolink { id: 0, ..l.clone() }).await, Err(StorageError::Conflict { .. })));
    assert!(links.delete(repo(), l.id).await.unwrap());
    assert!(links.list(repo()).await.unwrap().is_empty());

    // Invitations.
    let invs = MysqlInvitations::new(pool.clone());
    let inv = invs
        .insert(Invitation {
            id: 0,
            repository_id: repo(),
            invitee_id: 5,
            inviter_id: 9,
            permission: Some(InvitePermission::Maintain),
            created_at: 1_700_000_000,
            can_expire: true,
        })
        .await
        .unwrap();
    assert_eq!(invs.find(repo(), 5).await.unwrap(), Some(inv.clone()));
    assert!(matches!(invs.insert(Invitation { id: 0, ..inv.clone() }).await, Err(StorageError::Conflict { .. })));
    assert_eq!(invs.count_since(repo(), 1_699_999_999).await.unwrap(), 1);
    assert_eq!(invs.count_since(repo(), 1_700_000_001).await.unwrap(), 0);
    invs.update(Invitation { permission: None, ..inv.clone() }).await.unwrap();
    assert_eq!(invs.get(inv.id).await.unwrap().unwrap().permission_string(), "write");
    assert_eq!(invs.list_for_invitee(5).await.unwrap().len(), 1);
    assert!(invs.delete(inv.id).await.unwrap());
    assert!(invs.list_for_repo(repo()).await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn lfs_objects_and_locks() {
    let lfs = MysqlLfs::new(pool().await);
    let oid = "A".repeat(64);
    let row = LfsObjectRow {
        network_id: 3,
        oid: oid.clone(),
        size: 10,
        state: MediaBlobState::SAVED,
        pusher_id: Some(2),
        originating_repo: 7,
    };
    lfs.save_all(std::slice::from_ref(&row)).await.unwrap();
    let got = lfs.fetch_all(3, std::slice::from_ref(&oid)).await.unwrap();
    assert_eq!(got, vec![LfsObjectRow { oid: oid.to_ascii_lowercase(), ..row.clone() }]);
    assert!(lfs.mark_verified(3, &oid).await.unwrap());
    assert!(!lfs.mark_verified(4, &oid).await.unwrap());
    // A verified object keeps its size.
    lfs.save_all(&[LfsObjectRow { size: 99, ..row.clone() }]).await.unwrap();
    let got = &lfs.fetch_all(3, &[oid.to_ascii_lowercase()]).await.unwrap()[0];
    assert_eq!((got.size, got.state), (10, MediaBlobState::VERIFIED));

    let lock = LfsLockRow { id: 0, repository_id: 7, path: "a/b.bin".into(), ref_name: Some("refs/heads/main".into()), owner_id: 2, locked_at: 1_700_000_000 };
    let l = lfs.create_lock(lock.clone()).await.unwrap();
    assert_eq!(lfs.create_lock(lock.clone()).await, Err(Ok(l.clone())));
    assert_eq!(lfs.locks(7).await.unwrap(), vec![l.clone()]);
    assert_eq!(lfs.lock_by_id(7, l.id).await.unwrap(), Some(l.clone()));
    assert!(lfs.delete_lock(7, l.id).await.unwrap());
    assert!(lfs.locks(7).await.unwrap().is_empty());
}
