//! Commit comments and their reactions against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test commit_comments -- --ignored --test-threads=1`
//! The database must be disposable: the commit comment tables are recreated.

use gitvault_commit_comments::model::CommitCommentId;
use gitvault_commit_comments::ports::{CommentRow, CommitCommentReactionStore, CommitCommentStore};
use gitvault_commit_comments::reaction::{Emotion, ReactStatus};
use gitvault_core::ids::RepoId;
use gitvault_store_mysql::commit_comments::MysqlCommitCommentStore;
use gitvault_timeline::ids::UserId;

mod common;

const SCHEMA: &str = include_str!("../../../../schemas/issues_pull_requests/0005_commit_comments.sql");

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn row(repo: u64, body: &str, path: Option<&str>) -> CommentRow {
    CommentRow {
        repo: RepoId::new(repo).unwrap(),
        user: UserId(7),
        commit_id: SHA.into(),
        body: body.into(),
        path: path.map(str::to_owned),
        position: path.map(|_| 3),
        line: path.map(|_| 12),
        created_at: 1_700_000_000,
        user_hidden: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn comments_round_trip() {
    let pool = common::connect().await;
    common::reset(&pool, &[SCHEMA]).await;
    let s = MysqlCommitCommentStore::new(pool);

    let a = s.insert(&row(1, "Looks good \u{1f44d}", None)).await.unwrap();
    let b = s.insert(&row(1, "inline", Some("src/main.rs"))).await.unwrap();
    let other = s.insert(&row(2, "elsewhere", None)).await.unwrap();
    assert_eq!(a.body, "Looks good \u{1f44d}");
    assert_eq!(a.user, Some(UserId(7)));
    assert_eq!((a.created_at, a.updated_at), (1_700_000_000, 1_700_000_000));
    assert!(!a.is_inline() && b.is_inline());
    assert_eq!((b.path.as_deref(), b.position, b.line), (Some("src/main.rs"), Some(3), Some(12)));

    let ids: Vec<_> = s.list_for_repo(RepoId::new(1).unwrap()).await.unwrap().into_iter().map(|c| c.id).collect();
    assert_eq!(ids, [a.id, b.id]);
    assert_eq!(s.list_for_commit(RepoId::new(1).unwrap(), SHA).await.unwrap().len(), 2);
    assert!(s.list_for_commit(RepoId::new(1).unwrap(), "ffff").await.unwrap().is_empty());
    assert!(CommitCommentStore::get(&s, RepoId::new(1).unwrap(), other.id).await.unwrap().is_none(), "another repository's comment");

    let same = s.update_body(RepoId::new(1).unwrap(), a.id, "Looks good \u{1f44d}", 1_700_000_500).await.unwrap().unwrap();
    assert_eq!(same.updated_at, 1_700_000_000, "an unchanged body keeps updated_at");
    let edited = s.update_body(RepoId::new(1).unwrap(), a.id, "edited", 1_700_000_600).await.unwrap().unwrap();
    assert_eq!((edited.body.as_str(), edited.updated_at), ("edited", 1_700_000_600));
    assert!(s.update_body(RepoId::new(2).unwrap(), a.id, "x", 1).await.unwrap().is_none());

    let (st, r) = s.react(a.id, UserId(9), Emotion::from_content("heart").unwrap(), false, 1_700_000_700).await.unwrap();
    assert_eq!(st, ReactStatus::Created);
    let (st, again) = s.react(a.id, UserId(9), Emotion::from_content("heart").unwrap(), false, 1_700_000_800).await.unwrap();
    assert_eq!((st, again.id, again.created_at), (ReactStatus::Exists, r.id, 1_700_000_700));
    s.react(a.id, UserId(10), Emotion::from_content("+1").unwrap(), true, 1).await.unwrap();
    assert_eq!(s.list(a.id).await.unwrap().len(), 2);
    assert_eq!(CommitCommentReactionStore::get(&s, a.id, r.id).await.unwrap(), Some(r.clone()));
    assert!(CommitCommentReactionStore::get(&s, b.id, r.id).await.unwrap().is_none());
    s.unreact(a.id, UserId(9), Emotion::from_content("heart").unwrap()).await.unwrap();
    assert_eq!(s.list(a.id).await.unwrap().len(), 1);
    assert!(s.react(CommitCommentId(999), UserId(9), Emotion::from_content("heart").unwrap(), false, 1).await.is_err());

    assert!(!s.delete(RepoId::new(2).unwrap(), a.id).await.unwrap());
    assert!(s.delete(RepoId::new(1).unwrap(), a.id).await.unwrap());
    assert!(s.list(a.id).await.unwrap().is_empty(), "reactions go with the comment");
    assert!(CommitCommentStore::get(&s, RepoId::new(1).unwrap(), a.id).await.unwrap().is_none());
}
