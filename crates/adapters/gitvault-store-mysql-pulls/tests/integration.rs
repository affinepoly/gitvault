//! Integration tests for `MysqlPullStore` and `MysqlIssueBacking` against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql-pulls --test integration -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: each test drops and recreates the tables
//! of schemas/issues_pull_requests/0002_pull_requests.sql plus the `issues`,
//! `issue_events`, `issue_event_details` and `repository_sequences` tables
//! below (verbatim from the legacy dumps; 0001 is owned elsewhere).
//! Table names are fixed constants, so the dynamic SQL is wrapped in `AssertSqlSafe`.
//!
//! These tests have **not been run yet**: no MySQL server was available when they were written.

use gitvault_core::refs::Oid;
use gitvault_core::{RepoId, StorageError};
use gitvault_issues::ids::{IssueNumber, PullRequestId, TeamId, UserId};
use gitvault_pulls::model::Merged;
use gitvault_pulls::ports::{BackingIssue, DuplicateKey, IssueBacking, PullStore};
use gitvault_pulls::review_requests::{ReviewRequest, ReviewRequestId, Reviewer};
use gitvault_pulls::reviews::{ReviewDismissed, ReviewId};
use gitvault_pulls::{BranchSide, PullRequest, Review, ReviewState, ReviewableState};
use gitvault_store_mysql_pulls::{MysqlIssueBacking, MysqlPullStore};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

const PULLS: &str = include_str!("../../../../schemas/issues_pull_requests/0002_pull_requests.sql");

/// Verbatim from legacy db/issues-pull-requests-structure.sql.
const ISSUES: &str = "
CREATE TABLE `issues` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint unsigned NOT NULL,
  `user_id` bigint unsigned DEFAULT NULL,
  `issue_comments_count` int DEFAULT '0',
  `number` int DEFAULT '0',
  `position` float DEFAULT '1',
  `title` varbinary(1024) DEFAULT NULL,
  `state` enum('closed','open') COLLATE utf8mb3_general_ci DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `closed_at` datetime DEFAULT NULL,
  `pull_request_id` bigint unsigned DEFAULT NULL,
  `milestone_id` bigint unsigned DEFAULT NULL,
  `assignee_id` bigint unsigned DEFAULT NULL,
  `contributed_at_timestamp` bigint DEFAULT NULL,
  `contributed_at_offset` mediumint DEFAULT NULL,
  `user_hidden` tinyint NOT NULL DEFAULT '0',
  `performed_by_integration_id` bigint unsigned DEFAULT NULL,
  `has_pull_request` tinyint(1) GENERATED ALWAYS AS ((`pull_request_id` is not null)) VIRTUAL NOT NULL,
  `locked_at` datetime(6) DEFAULT NULL,
  `compressed_body` mediumblob,
  `state_reason` tinyint unsigned DEFAULT NULL,
  `issue_type_id` bigint unsigned DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_issues_on_pull_request_id_unique` (`pull_request_id`),
  KEY `index_issues_on_milestone_id` (`milestone_id`),
  KEY `index_issues_on_user_id_and_state_and_pull_request_id` (`user_id`,`state`,`pull_request_id`),
  KEY `index_issues_on_repository_id_and_number` (`repository_id`,`number`),
  KEY `index_issues_on_user_id_and_user_hidden` (`user_id`,`user_hidden`),
  KEY `index_issues_on_repository_id_and_user_id` (`repository_id`,`user_id`),
  KEY `index_issues_on_repository_id_and_state_and_user_hidden` (`repository_id`,`state`,`user_hidden`),
  KEY `repository_id_and_state_and_pull_request_id_and_user` (`repository_id`,`state`,`pull_request_id`,`user_hidden`,`user_id`),
  KEY `index_issues_on_repository_id_and_pull_request_id_and_created_at` (`repository_id`,`pull_request_id`,`created_at`),
  KEY `index_issues_on_repository_id_and_pull_request_id_and_closed_at` (`repository_id`,`pull_request_id`,`closed_at`),
  KEY `index_issues_on_user_id_and_repository_id` (`user_id`,`repository_id`),
  KEY `index_issues_on_repository_id_and_user_hidden_and_user_id` (`repository_id`,`user_hidden`,`user_id`),
  KEY `repository_id_and_updated_at_and_state_and_pr_id_and_user` (`repository_id`,`updated_at`,`state`,`pull_request_id`,`user_hidden`,`user_id`),
  KEY `repository_id_and_created_at_and_state_and_pr_id_and_user` (`repository_id`,`created_at`,`state`,`pull_request_id`,`user_hidden`,`user_id`,`updated_at`),
  KEY `index_issues_on_user_id_and_created_at_and_pull_request_id` (`user_id`,`created_at`,`pull_request_id`),
  KEY `issues_on_repository_id_state_created_at_id_user_hidden_user_id` (`repository_id`,`state`,`created_at`,`id`,`user_hidden`,`user_id`,`pull_request_id`,`updated_at`),
  KEY `issues_on_repository_id_state_updated_at_id_user_hidden_user_id` (`repository_id`,`state`,`updated_at`,`id`,`user_hidden`,`user_id`,`pull_request_id`,`created_at`),
  KEY `index_issues_on_issue_type_id` (`issue_type_id`),
  KEY `repo_id_and_state_and_has_pr_and_created_at_and_user_and_pr_id` (`repository_id`,`state`,`has_pull_request`,`created_at`,`id`,`user_hidden`,`user_id`,`pull_request_id`),
  KEY `index_issues_repo_updated_at_id_pr_state_user_hidden_user` (`repository_id`,`updated_at`,`id`,`has_pull_request`,`state`,`user_hidden`,`user_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
";

/// Verbatim from legacy db/issues-pull-requests-structure.sql.
const ISSUE_EVENTS: &str = "
CREATE TABLE `issue_events` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `issue_id` bigint unsigned DEFAULT NULL,
  `actor_id` bigint unsigned DEFAULT NULL,
  `repository_id` bigint unsigned DEFAULT NULL,
  `event` enum('abandoned_review','added_to_merge_queue','added_to_project','assigned','auto_merge_disabled','auto_merge_enabled','auto_rebase_enabled','auto_squash_enabled','automatic_base_change_failed','automatic_base_change_succeeded','base_ref_changed','base_ref_deleted','base_ref_force_pushed','closed','comment_deleted','connected','convert_to_draft','converted_note_to_issue','converted_to_discussion','demilestoned','deployed','deployment_environment_changed','disconnected','head_ref_cleaned','head_ref_deleted','head_ref_force_pushed','head_ref_restored','labeled','locked','marked_as_duplicate','mentioned','merged','milestoned','moved_columns_in_project','pinned','ready_for_review','referenced','removed_from_merge_queue','removed_from_project','renamed','reopened','reverted','review_abandoned','review_dismissed','review_request_removed','review_requested','review_unrequested','signoff','signoff_canceled','slash_command_executed','subscribed','transferred','unassigned','unlabeled','unlocked','unmarked_as_duplicate','unpinned','unsubscribed','user_blocked','converted_from_draft','added_to_project_v2','removed_from_project_v2','project_v2_item_status_changed','sub_issue_added','sub_issue_removed','parent_issue_added','parent_issue_removed','issue_type_added','issue_type_removed','issue_type_changed','copilot_work_started','copilot_work_finished','copilot_work_finished_failure','blocked_by_added','blocked_by_removed','blocking_added','blocking_removed','issue_field_added','issue_field_removed','issue_field_changed','issue_comment_pinned','issue_comment_unpinned','archived','unarchived','copilot_pull_request_created','added_to_stack','removed_from_stack','relates_to_added','relates_to_removed') COLLATE utf8mb3_general_ci NOT NULL,
  `commit_id` varchar(64) COLLATE utf8mb3_general_ci DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `commit_repository_id` bigint unsigned DEFAULT NULL,
  `referencing_issue_id` bigint unsigned DEFAULT NULL,
  `performed_by_integration_id` bigint unsigned DEFAULT NULL,
  `user_hidden` tinyint NOT NULL DEFAULT '0',
  `source_id` varchar(36) DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_issue_events_on_issue_id_and_event_and_commit_id` (`issue_id`,`event`,`commit_id`),
  UNIQUE KEY `index_issue_events_on_issue_id_and_ref_issue_id` (`issue_id`,`event`,`referencing_issue_id`),
  UNIQUE KEY `idx_issue_events_event_source_id_issue_id` (`event`,`source_id`,`issue_id`),
  KEY `index_issue_events_on_repository_id_event` (`repository_id`,`event`),
  KEY `index_issue_events_on_repo_id_issue_id_and_event` (`repository_id`,`issue_id`,`event`),
  KEY `index_issue_events_on_actor_id_and_event_and_created_at` (`actor_id`,`event`,`created_at`),
  KEY `index_issue_events_on_repository_id_and_created_at` (`repository_id`,`created_at`),
  KEY `index_issue_events_on_issue_id_and_event_and_created_at` (`issue_id`,`event`,`created_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
";

/// Verbatim from legacy db/issues-pull-requests-structure.sql.
const ISSUE_EVENT_DETAILS: &str = "
CREATE TABLE `issue_event_details` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `issue_event_id` bigint unsigned NOT NULL,
  `label_id` bigint DEFAULT NULL,
  `label_name` varbinary(1024) DEFAULT NULL,
  `label_color` varchar(6) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `label_text_color` varchar(6) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `milestone_title` varbinary(1024) DEFAULT NULL,
  `subject_id` bigint unsigned DEFAULT NULL,
  `subject_type` varchar(20) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `title_was` varbinary(1024) DEFAULT NULL,
  `title_is` varbinary(1024) DEFAULT NULL,
  `deployment_id` bigint unsigned DEFAULT NULL,
  `ref` varchar(255) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `before_commit_oid` char(64) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `after_commit_oid` char(64) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `pull_request_review_state_was` int DEFAULT NULL,
  `message` mediumblob,
  `pull_request_review_id` bigint unsigned DEFAULT NULL,
  `column_name` varbinary(1024) DEFAULT NULL,
  `previous_column_name` varbinary(1024) DEFAULT NULL,
  `card_id` bigint unsigned DEFAULT NULL,
  `review_request_id` bigint unsigned DEFAULT NULL,
  `performed_by_project_workflow_action_id` bigint unsigned DEFAULT NULL,
  `lock_reason` varchar(30) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `milestone_id` bigint unsigned DEFAULT NULL,
  `deployment_status_id` bigint unsigned DEFAULT NULL,
  `created_at` datetime DEFAULT NULL,
  `updated_at` datetime DEFAULT NULL,
  `block_duration_days` int DEFAULT NULL,
  `repository_id` bigint unsigned DEFAULT NULL,
  `state_reason` tinyint unsigned DEFAULT NULL,
  `project_id` bigint unsigned DEFAULT NULL,
  `project_previous_status` text COLLATE utf8mb4_unicode_520_ci,
  `project_status` text COLLATE utf8mb4_unicode_520_ci,
  `issue_type_id` bigint unsigned DEFAULT NULL,
  `issue_type_name` varchar(64) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `issue_type_color` varchar(6) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `prev_issue_type_id` bigint unsigned DEFAULT NULL,
  `prev_issue_type_name` varchar(64) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `prev_issue_type_color` varchar(6) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `trigger_source_type` varchar(255) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `trigger_source_url` text COLLATE utf8mb4_unicode_520_ci,
  `issue_field_id` bigint unsigned DEFAULT NULL,
  `issue_field_name` varchar(255) COLLATE utf8mb4_unicode_520_ci DEFAULT NULL,
  `issue_field_data_type` tinyint DEFAULT NULL,
  `issue_field_value` json DEFAULT NULL,
  `prev_issue_field_value` json DEFAULT NULL,
  `issue_field_value_color` int DEFAULT NULL,
  `prev_issue_field_value_color` int DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `index_issue_event_details_on_issue_event_id_and_subject_type` (`issue_event_id`,`subject_type`),
  KEY `index_issue_event_details_on_subject_id_and_subject_type` (`subject_id`,`subject_type`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_520_ci;
";

/// Verbatim from legacy db/repositories-structure.sql (also in schemas/repositories).
const REPOSITORY_SEQUENCES: &str = "
CREATE TABLE `repository_sequences` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `repository_id` bigint unsigned NOT NULL,
  `number` int NOT NULL DEFAULT '0',
  `created_at` datetime NOT NULL,
  `updated_at` datetime NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `index_repository_sequences_on_repository_id` (`repository_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb3;
";

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL")
        .expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned())).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

fn statements(file: &str) -> Vec<String> {
    let body: String = file.lines().filter(|l| !l.trim_start().starts_with("--")).collect::<Vec<_>>().join("\n");
    body.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

fn table_name(create: &str) -> &str {
    create.split('`').nth(1).expect("table name")
}

async fn setup() -> MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(4).connect(&url()).await.expect("connect");
    let mut all = statements(PULLS);
    for s in [ISSUES, ISSUE_EVENTS, ISSUE_EVENT_DETAILS, REPOSITORY_SEQUENCES] {
        all.extend(statements(s));
    }
    for create in &all {
        exec(&pool, &format!("DROP TABLE IF EXISTS `{}`", table_name(create))).await;
        exec(&pool, create).await;
    }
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
#[ignore]
async fn numbers_come_from_repository_sequences() {
    let pool = setup().await;
    let backing = MysqlIssueBacking::new(pool.clone(), pool.clone());
    assert!(matches!(backing.allocate_number(repo(1)).await, Err(StorageError::Other(_))));
    exec(&pool, "INSERT INTO repository_sequences (repository_id, number, created_at, updated_at) VALUES (1, 41, NOW(), NOW())").await;
    assert_eq!(backing.allocate_number(repo(1)).await.unwrap(), IssueNumber(42));
    assert_eq!(backing.allocate_number(repo(1)).await.unwrap(), IssueNumber(43));
}

#[tokio::test]
#[ignore]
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
#[ignore]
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
