//! Integration tests for `MysqlPullStore` and `MysqlIssueBacking` against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test pulls -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: each test drops and recreates the tables
//! of schemas/issues_pull_requests/0002_pull_requests.sql plus the `issues`,
//! `issue_events`, `issue_event_details` and `repository_sequences` tables
//! below (verbatim from the legacy dumps; 0001 is owned elsewhere).
//! Table names are fixed constants, so the dynamic SQL is wrapped in `AssertSqlSafe`.
//!


use gitvault_core::refs::Oid;
use gitvault_core::{RepoId, StorageError};
use gitvault_issues::ids::{IssueNumber, PullRequestId, TeamId, UserId};
use gitvault_pulls::model::Merged;
use gitvault_pulls::ports::{BackingIssue, DuplicateKey, IssueBacking, PullStore};
use gitvault_pulls::review_requests::{ReviewRequest, ReviewRequestId, Reviewer};
use gitvault_pulls::reviews::{ReviewDismissed, ReviewId};
use gitvault_pulls::{BranchSide, PullRequest, Review, ReviewState, ReviewableState};
use gitvault_store_mysql::pulls::{MysqlIssueBacking, MysqlPullStore, PullTimes};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

mod common;

const ISSUES: &str = include_str!("../../../../schemas/issues_pull_requests/0001_issues.sql");
const PULLS: &str = include_str!("../../../../schemas/issues_pull_requests/0002_pull_requests.sql");
/// For `repository_sequences` (number allocation).
const REPOSITORIES: &str = include_str!("../../../../schemas/repositories/0001_baseline.sql");


fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned())).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

async fn setup() -> MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(4).connect(&url()).await.expect("connect");
    common::reset(&pool, &[ISSUES, PULLS, REPOSITORIES]).await;
    pool
}

fn oid(c: char) -> Oid {
    Oid::new(&c.to_string().repeat(40)).unwrap()
}

fn repo(n: u64) -> RepoId {
    RepoId::new(n).unwrap()
}

fn side(r: u64, name: &str, sha: char) -> BranchSide {
    BranchSide { repo: Some(repo(r)), owner_login: None, ref_name: name.into(), sha: oid(sha) }
}

async fn open_pull(backing: &MysqlIssueBacking, store: &MysqlPullStore) -> PullRequest {
    let number = backing.allocate_number(repo(1)).await.unwrap();
    let issue_id = backing
        .create_backing_issue(&BackingIssue {
            repo: repo(1),
            number,
            author: UserId(5),
            title: "Add feature".into(),
            body: Some("Body".into()),
        })
        .await
        .unwrap();
    let mut pull = PullRequest {
        id: PullRequestId(0),
        issue_id,
        number,
        repo: repo(1),
        author: UserId(5),
        title: "Add feature".into(),
        body: Some("Body".into()),
        base: side(1, "main", 'a'),
        head: side(2, "feature", 'b'),
        reviewable_state: ReviewableState::Draft,
        issue_open: true,
        merged: None,
        fork_collab_allowed: true,
        mergeable: None,
        merge_commit_sha: None,
    };
    pull.id = store.insert(&pull).await.unwrap();
    pull
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn numbers_come_from_repository_sequences() {
    let pool = setup().await;
    let backing = MysqlIssueBacking::new(pool.clone(), pool.clone());
    assert!(matches!(backing.allocate_number(repo(1)).await, Err(StorageError::Other(_))));
    exec(&pool, "INSERT INTO repository_sequences (repository_id, number, created_at, updated_at) VALUES (1, 41, NOW(), NOW())").await;
    assert_eq!(backing.allocate_number(repo(1)).await.unwrap(), IssueNumber(42));
    assert_eq!(backing.allocate_number(repo(1)).await.unwrap(), IssueNumber(43));
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn open_get_duplicate_merge() {
    let pool = setup().await;
    exec(&pool, "INSERT INTO repository_sequences (repository_id, number, created_at, updated_at) VALUES (1, 0, NOW(), NOW())").await;
    let backing = MysqlIssueBacking::new(pool.clone(), pool.clone());
    let store = MysqlPullStore::new(pool.clone());
    let pull = open_pull(&backing, &store).await;

    let got = store.get(repo(1), pull.number).await.unwrap().unwrap();
    assert_eq!(got, pull);
    assert!(store.get(repo(1), IssueNumber(99)).await.unwrap().is_none());

    let key = DuplicateKey {
        repo: repo(1),
        base_repo: Some(repo(1)),
        base_ref: "main".into(),
        head_repo: Some(repo(2)),
        head_ref: "feature".into(),
    };
    assert!(store.open_duplicate_exists(&key).await.unwrap());
    assert!(!store.open_duplicate_exists(&DuplicateKey { head_repo: None, ..key.clone() }).await.unwrap());

    // Same issue cannot back a second pull request.
    assert!(matches!(store.insert(&pull).await, Err(StorageError::Conflict { table: "issues" })));
    // Same number cannot back a second issue.
    let dup = BackingIssue { repo: repo(1), number: pull.number, author: UserId(5), title: "x".into(), body: None };
    assert!(matches!(backing.create_backing_issue(&dup).await, Err(StorageError::Conflict { table: "issues" })));

    let merged = Merged { by: UserId(9), merge_commit_sha: oid('c'), base_sha: oid('a') };
    store.mark_merged(pull.id, &merged).await.unwrap();
    assert!(matches!(
        store.mark_merged(pull.id, &merged).await,
        Err(StorageError::Conflict { table: "pull_requests" })
    ));
    assert!(matches!(store.mark_merged(PullRequestId(999), &merged).await, Err(StorageError::Other(_))));
    backing.close_for_merge(pull.issue_id, UserId(9)).await.unwrap();
    backing.close_for_merge(pull.issue_id, UserId(9)).await.unwrap();

    let got = store.get(repo(1), pull.number).await.unwrap().unwrap();
    assert_eq!(got.merged, Some(merged));
    assert!(!got.issue_open);
    assert!(!store.open_duplicate_exists(&key).await.unwrap());
    let closed: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM issue_events WHERE event = 'closed'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(closed, 1);
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn reviews_dismissal_and_requests() {
    let pool = setup().await;
    exec(&pool, "INSERT INTO repository_sequences (repository_id, number, created_at, updated_at) VALUES (1, 0, NOW(), NOW())").await;
    let backing = MysqlIssueBacking::new(pool.clone(), pool.clone());
    let store = MysqlPullStore::new(pool.clone());
    let pull = open_pull(&backing, &store).await;

    let mut review = Review {
        id: ReviewId(100),
        pull: pull.id,
        user: UserId(8),
        state: ReviewState::Approved,
        body: Some("lgtm".into()),
        head_sha: oid('b'),
        merge_base_sha: None,
        comment_count: 0,
    };
    store.save_review(&review).await.unwrap();
    review.state = ReviewState::Dismissed;
    store.save_review(&review).await.unwrap();
    store.save_review(&review).await.unwrap();
    assert_eq!(store.reviews(pull.id).await.unwrap(), vec![review.clone()]);
    let other = Review { pull: PullRequestId(999), ..review.clone() };
    assert!(matches!(store.save_review(&other).await, Err(StorageError::Conflict { .. })));

    let ev = ReviewDismissed {
        review: review.id,
        actor: UserId(3),
        state_was: ReviewState::Approved,
        after_commit_oid: None,
        message: Some("stale".into()),
    };
    store.record_dismissal(&ev).await.unwrap();
    let state_was: i32 = sqlx::query_scalar(
        "SELECT d.pull_request_review_state_was FROM issue_events e JOIN issue_event_details d \
         ON d.issue_event_id = e.id WHERE e.event = 'review_dismissed' AND d.pull_request_review_id = 100",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state_was, 40);

    let mut req = ReviewRequest {
        id: ReviewRequestId(7),
        pull: pull.id,
        reviewer: Reviewer::Team(TeamId(4)),
        fulfilled_by: vec![],
        dismissed: false,
        dismissed_via_assignment: false,
    };
    store.save_review_request(&req).await.unwrap();
    req.fulfilled_by = vec![review.id];
    req.dismiss(true);
    store.save_review_request(&req).await.unwrap();
    assert_eq!(store.review_requests(pull.id).await.unwrap(), vec![req]);
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn queries_list_update_times_reservations_and_review_deletion() {
    let pool = setup().await;
    exec(&pool, "INSERT INTO repository_sequences (repository_id, number, created_at, updated_at) VALUES (1, 0, NOW(), NOW())").await;
    let backing = MysqlIssueBacking::new(pool.clone(), pool.clone());
    let store = MysqlPullStore::new(pool.clone());
    let first = open_pull(&backing, &store).await;
    let second = open_pull(&backing, &store).await;

    let listed = store.list(repo(1)).await.unwrap();
    assert_eq!(listed, vec![first.clone(), second.clone()]);
    assert!(store.list(repo(2)).await.unwrap().is_empty());
    assert_eq!(store.by_id(second.id).await.unwrap(), Some(second.clone()));
    assert_eq!(store.by_id(PullRequestId(999)).await.unwrap(), None);

    let mut edited = first.clone();
    edited.base.ref_name = "develop".into();
    edited.base.sha = oid('c');
    edited.head.sha = oid('d');
    edited.mergeable = Some(true);
    edited.reviewable_state = ReviewableState::Ready;
    edited.fork_collab_allowed = false;
    store.update(&edited).await.unwrap();
    assert_eq!(store.by_id(first.id).await.unwrap(), Some(edited.clone()));
    let mut ghost = edited.clone();
    ghost.id = PullRequestId(999);
    assert!(matches!(store.update(&ghost).await, Err(StorageError::Other(_))));

    let times = PullTimes { created_at: 1_700_000_000, updated_at: 1_700_000_100, merged_at: None, ..PullTimes::default() };
    store.set_times(first.id, times).await.unwrap();
    let got = store.times(first.id).await.unwrap();
    assert_eq!((got.created_at, got.updated_at, got.merged_at, got.closed_at, got.locked), (1_700_000_000, 1_700_000_100, None, None, false));
    store.set_times(first.id, PullTimes { merged_at: Some(1_700_000_200), ..times }).await.unwrap();
    assert_eq!(store.times(first.id).await.unwrap().merged_at, Some(1_700_000_200));
    assert_eq!(store.times(PullRequestId(999)).await.unwrap(), PullTimes::default());

    assert_eq!(store.author_counts(5, repo(1)).await.unwrap(), (2, 2));
    assert_eq!(store.author_counts(5, repo(7)).await.unwrap(), (0, 2));
    assert_eq!(store.author_counts(6, repo(1)).await.unwrap(), (0, 0));

    // Reserved ids are unique, invisible, and claimed by the save.
    let a = store.reserve_review_id().await.unwrap();
    let b = store.reserve_review_id().await.unwrap();
    assert_ne!(a, b);
    assert_eq!(store.review_pull(a).await.unwrap(), None);
    let review = Review {
        id: ReviewId(a),
        pull: first.id,
        user: UserId(8),
        state: ReviewState::Pending,
        body: None,
        head_sha: oid('d'),
        merge_base_sha: None,
        comment_count: 0,
    };
    store.save_review(&review).await.unwrap();
    assert_eq!(store.reviews(first.id).await.unwrap(), vec![review.clone()]);
    assert_eq!(store.review_pull(a).await.unwrap(), Some(first.id));
    assert_eq!(store.review_submitted_at(a).await.unwrap(), None);
    store.set_review_submitted_at(a, 1_700_000_300).await.unwrap();
    assert_eq!(store.review_submitted_at(a).await.unwrap(), Some(1_700_000_300));

    let r = store.reserve_review_request_id().await.unwrap();
    let request = ReviewRequest {
        id: ReviewRequestId(r),
        pull: first.id,
        reviewer: Reviewer::User(UserId(8)),
        dismissed: false,
        dismissed_via_assignment: false,
        fulfilled_by: vec![ReviewId(a)],
    };
    store.save_review_request(&request).await.unwrap();
    assert_eq!(store.review_requests(first.id).await.unwrap(), vec![request.clone()]);

    assert!(store.delete_review(a).await.unwrap());
    assert!(!store.delete_review(a).await.unwrap());
    assert!(!store.delete_review(b).await.unwrap(), "a reservation is not a review");
    assert!(store.reviews(first.id).await.unwrap().is_empty());
    assert!(store.review_requests(first.id).await.unwrap()[0].fulfilled_by.is_empty());
}
