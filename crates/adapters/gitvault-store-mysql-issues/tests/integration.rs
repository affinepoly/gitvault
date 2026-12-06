//! Integration tests against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql-issues --test integration -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: each test drops and recreates the
//! `issues_pull_requests` issue tables and `repository_sequences`.
//! Table names are fixed constants, so the dynamic SQL is wrapped in `AssertSqlSafe`.
//!
//! These tests have **not been run yet**: no MySQL server was available when they were written.

use gitvault_core::RepoId;
use gitvault_issues::ids::{IssueNumber, UserId};
use gitvault_issues::{IssueError, IssueState, IssueStore, LabelSpec, MilestoneSpec, NewIssue, StateReason};
use gitvault_store_mysql_issues::{MysqlIssueStore, MysqlTimelineStore};
use gitvault_timeline::comment::NewComment;
use gitvault_timeline::event::{EventPayload, EventType, NewEvent};
use gitvault_timeline::ids::Timestamp;
use gitvault_timeline::ports::{CommentStore, EventStore, ReactionStore};
use gitvault_timeline::reaction::{Emotion, ReactStatus, ReactionSubject};
use sqlx::mysql::MySqlPoolOptions;
use sqlx::MySqlPool;

const ISSUES: &str = include_str!("../../../../schemas/issues_pull_requests/0001_issues.sql");
const REPOSITORIES: &str = include_str!("../../../../schemas/repositories/0001_baseline.sql");

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL").expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn exec(pool: &MySqlPool, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned())).execute(pool).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

fn statements(file: &str) -> Vec<String> {
    let body: String = file.lines().filter(|l| !l.trim_start().starts_with("--")).collect::<Vec<_>>().join("\n");
    body.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

fn table_name(stmt: &str) -> &str {
    stmt.split('`').nth(1).expect("CREATE TABLE `name`")
}

const REPO: u64 = 1;

async fn setup() -> MySqlPool {
    let pool = MySqlPoolOptions::new().max_connections(4).connect(&url()).await.expect("connect");
    let mut stmts = statements(ISSUES);
    stmts.extend(statements(REPOSITORIES).into_iter().filter(|s| table_name(s) == "repository_sequences"));
    for s in &stmts {
        exec(&pool, &format!("DROP TABLE IF EXISTS `{}`", table_name(s))).await;
        exec(&pool, s).await;
    }
    exec(&pool, "INSERT INTO repository_sequences (repository_id, number, created_at, updated_at) VALUES (1, 0, NOW(), NOW())").await;
    pool
}

fn repo() -> RepoId {
    RepoId::new(REPO).unwrap()
}

#[tokio::test]
#[ignore]
async fn numbers_come_from_repository_sequences() {
    let pool = setup().await;
    let s = MysqlIssueStore::new(pool);
    assert_eq!(s.allocate_number(repo()).await.unwrap(), IssueNumber(1));
    let i = s.create_issue(NewIssue::new(repo(), UserId(5), "t"), 10).await.unwrap();
    assert_eq!(i.number, IssueNumber(2));
    let mut n = NewIssue::new(repo(), UserId(5), "explicit");
    n.number = Some(IssueNumber(10));
    assert_eq!(s.create_issue(n, 10).await.unwrap().number, IssueNumber(10));
    assert_eq!(s.current_number(repo()).await.unwrap(), 10);
    // Missing sequence row: storage error, never created implicitly.
    let other = RepoId::new(2).unwrap();
    assert!(matches!(s.allocate_number(other).await, Err(IssueError::Storage(_))));
}

#[tokio::test]
#[ignore]
async fn issue_round_trip_with_labels_milestone_pins_and_sub_issues() {
    let pool = setup().await;
    let s = MysqlIssueStore::new(pool);
    let bug = s.create_label(repo(), LabelSpec::new("Bug", None, None)).await.unwrap();
    assert!(s.create_label(repo(), LabelSpec::new("bug", None, None)).await.is_err());
    let m = s.create_milestone(repo(), MilestoneSpec::new("v1"), UserId(5)).await.unwrap();
    assert_eq!(m.number, 1);
    let mut n = NewIssue::new(repo(), UserId(5), "title");
    n.body = Some("body".into());
    n.labels = vec![bug.id];
    n.assignees = vec![UserId(7), UserId(8)];
    n.milestone = Some(m.id);
    let mut i = s.create_issue(n, 10).await.unwrap();
    assert_eq!(s.issue_by_id(i.id).await.unwrap().unwrap(), i);

    i.close(UserId(5), Some(StateReason::NotPlanned)).unwrap();
    i.closed_by = None; // derived from events, not stored by save_issue
    i.set_assignees(vec![UserId(8)], 10).unwrap();
    s.save_issue(&i).await.unwrap();
    let back = s.issue(repo(), i.number).await.unwrap().unwrap();
    assert_eq!(back.state, IssueState::Closed);
    assert_eq!(back.state_reason, Some(StateReason::NotPlanned));
    assert_eq!(back.assignees, vec![UserId(8)]);
    assert_eq!(s.milestone(repo(), 1).await.unwrap().unwrap().closed_issues, 1);

    assert!(s.pin(i.id).await.unwrap());
    assert!(!s.pin(i.id).await.unwrap());
    assert_eq!(s.pinned(repo()).await.unwrap(), vec![i.id]);

    let child = s.create_issue(NewIssue::new(repo(), UserId(5), "child"), 10).await.unwrap();
    s.add_sub_issue(i.id, child.id).await.unwrap();
    assert!(s.add_sub_issue(child.id, i.id).await.is_err(), "cycle");
    assert_eq!(s.sub_issue_graph().await.unwrap().parent(child.id), Some(i.id));
    s.delete_issue(i.id).await.unwrap();
    assert!(s.pinned(repo()).await.unwrap().is_empty());
    assert_eq!(s.sub_issue_graph().await.unwrap().parent(child.id), None);
}

#[tokio::test]
#[ignore]
async fn timeline_round_trip() {
    let pool = setup().await;
    let issues = MysqlIssueStore::new(pool.clone());
    let t = MysqlTimelineStore::new(pool);
    let i = issues.create_issue(NewIssue::new(repo(), UserId(5), "t"), 10).await.unwrap();

    let c = t
        .insert(&NewComment { issue_id: i.id, repo_id: repo(), user_id: UserId(5), body: "one".into(), at: Timestamp(1_000_000) })
        .await
        .unwrap();
    let c2 = t.update_body(c.id, "two", Some(UserId(6)), Timestamp(2_000_000)).await.unwrap();
    assert_eq!(c2.body, "two");
    let edits = t.edits(c.id).await.unwrap();
    assert_eq!(edits.iter().map(|e| e.diff.as_str()).collect::<Vec<_>>(), ["one", "two"]);

    let subj = ReactionSubject::IssueComment(c.id);
    assert_eq!(t.react(subj, UserId(9), Emotion::Heart, Timestamp(3)).await.unwrap().1, ReactStatus::Created);
    assert_eq!(t.react(subj, UserId(9), Emotion::Heart, Timestamp(4)).await.unwrap().1, ReactStatus::Exists);
    assert_eq!(t.list(subj).await.unwrap().len(), 1);
    t.unreact(subj, UserId(9), Emotion::Heart).await.unwrap();
    assert!(t.list(subj).await.unwrap().is_empty());

    let e = t
        .append(&NewEvent {
            issue_id: i.id,
            repo_id: repo(),
            actor_id: Some(UserId(5)),
            event: EventType::Locked,
            commit_id: None,
            commit_repo_id: None,
            at: Timestamp(5_000_000),
            payload: EventPayload::Locked { lock_reason: Some("spam".into()) },
        })
        .await
        .unwrap();
    assert_eq!(EventStore::list_for_issue(&t, i.id).await.unwrap(), vec![e]);
}
