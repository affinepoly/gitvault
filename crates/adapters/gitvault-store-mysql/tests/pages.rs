//! Integration tests for the Pages adapters against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test pages -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the fixture recreates the tables of
//! `schemas/pages` and `schemas/repositories/0001_baseline.sql`.

use std::time::Duration;

use gitvault_core::outbox::UnixMillis;
use gitvault_core::RepoId;
use gitvault_pages::build::PageBuild;
use gitvault_pages::deployment::PageDeployment;
use gitvault_pages::engine::queue::{BuildQueue, BuildRequest, Enqueued};
use gitvault_pages::engine::statuses::DeploymentStatuses;
use gitvault_pages::ports::PagesStore;
use gitvault_pages::site::{BuildStatus, BuildType, Page};
use gitvault_store_mysql::pages::{MysqlBuildQueue, MysqlDeploymentStatuses, MysqlPagesStore};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

mod common;

const BASELINE: &str = include_str!("../../../../schemas/pages/0001_baseline.sql");
const ENGINE: &str = include_str!("../../../../schemas/pages/0002_build_engine.sql");
const REPOSITORIES: &str = include_str!("../../../../schemas/repositories/0001_baseline.sql");

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL").expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn pool() -> MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(8).connect(&url()).await.expect("connect");
    common::reset(&pool, &[BASELINE, ENGINE, REPOSITORIES]).await;
    sqlx::query(
        "INSERT INTO repositories (id, owner_id, name, owner_login, public, created_at, updated_at, active) \
         VALUES (7, 9, 'web', 'acme', 1, NOW(), NOW(), 1), (8, 10, 'site', 'beta', 1, NOW(), NOW(), 1)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

fn repo(id: u64) -> RepoId {
    RepoId::new(id).unwrap()
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn sites_builds_and_deployments_round_trip() {
    let pool = pool().await;
    let store = MysqlPagesStore::new(pool.clone());
    assert_eq!(store.page_for_repo(repo(7)).await.unwrap(), None);

    let mut page = Page::new(repo(7));
    page.cname = Some("www.Example.com".into());
    page.build_type = BuildType::Workflow;
    page.source_ref_name = Some("main".into());
    page.source_subdir = Some("/docs".into());
    page.public = true;
    page.https_redirect = true;
    page.hsts_max_age = Some(31_536_000);
    page.status = Some(BuildStatus::Built);
    let page = store.insert_page(page).await.unwrap();
    assert!(page.id > 0);
    assert_eq!(store.page_for_repo(repo(7)).await.unwrap().as_ref(), Some(&page));
    assert_eq!(store.page_by_cname("www.example.com").await.unwrap().map(|p| p.id), Some(page.id));
    assert_eq!(store.cname_owner(&["www.example.com".into()], 0).await.unwrap(), Some(9));
    assert_eq!(store.cname_owner(&["www.example.com".into()], page.id).await.unwrap(), None);

    let mut updated = page.clone();
    updated.deleted_at = Some(1_700_000_000);
    updated.built_revision = Some("a".repeat(40));
    store.update_page(&updated).await.unwrap();
    assert_eq!(store.page_for_repo(repo(7)).await.unwrap(), Some(updated.clone()));

    let mut first = PageBuild::track(page.id, Some("abc".into()), Some(9), None, 100);
    first = store.insert_build(first).await.unwrap();
    let mut second = store.insert_build(PageBuild::track(page.id, None, None, None, 200)).await.unwrap();
    second.fail("boom", 1500, 210);
    second.warning = Some("one\ntwo".into());
    store.update_build(&second).await.unwrap();
    let (builds, total) = store.list_builds(page.id, 0, 10).await.unwrap();
    assert_eq!(total, 2);
    assert_eq!(builds, vec![second.clone(), first.clone()]);
    assert_eq!(store.list_builds(page.id, 1, 10).await.unwrap().0, vec![first.clone()]);
    assert_eq!(store.get_build(page.id, second.id).await.unwrap(), Some(second.clone()));
    assert_eq!(store.get_build(page.id + 1, second.id).await.unwrap(), None);

    let d = PageDeployment {
        id: 0,
        page_id: page.id,
        ref_name: "main".into(),
        token: String::new(),
        revision: None,
        check_run_id: None,
        updated_at: 300,
    };
    let d = store.insert_deployment(d).await.unwrap();
    assert_eq!(d.token.len(), 10);
    assert_eq!(store.deployment_for_ref(page.id, "main").await.unwrap(), Some(d.clone()));
    let d2 = PageDeployment { revision: Some("b".repeat(40)), check_run_id: Some(5), updated_at: 400, ..d.clone() };
    store.update_deployment(&d2).await.unwrap();
    assert_eq!(store.deployment_by_id(page.id, d.id).await.unwrap(), Some(d2.clone()));
    assert_eq!(store.deployment_by_revision(page.id, &"b".repeat(40)).await.unwrap(), Some(d2));
    assert_eq!(store.deployment_by_id(page.id, d.id + 1).await.unwrap(), None);

    assert!(store.delete_page(page.id).await.unwrap());
    assert!(!store.delete_page(page.id).await.unwrap());
    assert_eq!(store.page_for_repo(repo(7)).await.unwrap(), None);
    assert_eq!(store.list_builds(page.id, 0, 10).await.unwrap().1, 0);
}

fn request(page_id: u64, commit: &str, key: Option<&str>) -> BuildRequest {
    BuildRequest {
        page_id,
        repo: repo(7),
        ref_name: Some("main".into()),
        commit: Some(commit.into()),
        pusher_id: Some(9),
        dedupe_key: key.map(str::to_owned),
    }
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn build_queue_coalesces_dedupes_and_leases() {
    let pool = pool().await;
    let q = MysqlBuildQueue::new(pool.clone());
    let lease = Duration::from_secs(60);
    let now = UnixMillis(1_000_000);

    let Enqueued::Queued(a) = q.enqueue(request(1, "a", Some("evt-1")), now).await.unwrap() else { panic!() };
    assert_eq!(q.enqueue(request(1, "a", Some("evt-1")), now).await.unwrap(), Enqueued::Duplicate);
    // A newer push replaces the waiting job of the same site.
    let Enqueued::Queued(b) = q.enqueue(request(1, "b", None), now).await.unwrap() else { panic!() };
    assert!(b > a);
    let Enqueued::Queued(c) = q.enqueue(request(2, "c", None), now).await.unwrap() else { panic!() };

    let jobs = q.claim("w1", now, lease, 10).await.unwrap();
    assert_eq!(jobs.iter().map(|j| j.id).collect::<Vec<_>>(), vec![b, c]);
    assert_eq!(jobs[0].request.commit.as_deref(), Some("b"));
    assert_eq!(jobs[0].request.ref_name.as_deref(), Some("main"));
    assert_eq!(jobs[0].request.pusher_id, Some(9));
    assert_eq!(jobs[0].attempts, 0);
    // Leased jobs are not claimed again; a new job for a busy site waits.
    let Enqueued::Queued(d) = q.enqueue(request(1, "d", None), now).await.unwrap() else { panic!() };
    assert!(q.claim("w2", now, lease, 10).await.unwrap().is_empty());

    assert!(!q.complete(b, "w2").await.unwrap());
    assert!(q.complete(b, "w1").await.unwrap());
    let jobs = q.claim("w2", now, lease, 10).await.unwrap();
    assert_eq!(jobs.iter().map(|j| j.id).collect::<Vec<_>>(), vec![d]);

    // Retry: released with a later due time.
    assert!(q.retry(c, "w1", 1, UnixMillis(now.0 + 5_000)).await.unwrap());
    assert!(q.claim("w3", UnixMillis(now.0 + 1_000), lease, 10).await.unwrap().is_empty());
    let jobs = q.claim("w3", UnixMillis(now.0 + 5_000), lease, 10).await.unwrap();
    assert_eq!(jobs.iter().map(|j| (j.id, j.attempts)).collect::<Vec<_>>(), vec![(c, 1)]);
    // An expired lease can be taken over.
    let later = UnixMillis(now.0 + 5_000 + 61_000);
    let jobs = q.claim("w4", later, lease, 1).await.unwrap();
    assert_eq!(jobs.iter().map(|j| j.id).collect::<Vec<_>>(), vec![c]);
    assert!(!q.complete(c, "w3").await.unwrap());
    assert!(q.complete(c, "w4").await.unwrap());
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn deployment_statuses_round_trip() {
    let pool = pool().await;
    let s = MysqlDeploymentStatuses::new(pool);
    assert_eq!(s.get(repo(7), "abc").await.unwrap(), None);
    assert_eq!(s.in_progress(repo(7)).await.unwrap(), None);
    s.set(repo(7), "abc", "deployment_in_progress").await.unwrap();
    s.set(repo(8), "xyz", "deployment_complete").await.unwrap();
    assert_eq!(s.get(repo(7), "abc").await.unwrap().as_deref(), Some("deployment_in_progress"));
    assert_eq!(s.in_progress(repo(7)).await.unwrap().as_deref(), Some("abc"));
    assert_eq!(s.in_progress(repo(8)).await.unwrap(), None);
    s.set(repo(7), "abc", "deployment_complete").await.unwrap();
    assert_eq!(s.in_progress(repo(7)).await.unwrap(), None);
    s.clear(repo(7), "abc").await.unwrap();
    assert_eq!(s.get(repo(7), "abc").await.unwrap(), None);
    assert_eq!(s.get(repo(8), "xyz").await.unwrap().as_deref(), Some("deployment_complete"));
}
