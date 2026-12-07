//! Integration tests for `MysqlCommentStore` against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test review_comments -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the tables of the files below are
//! recreated or emptied.

use gitvault_core::refs::Oid;
use gitvault_core::RepoId;
use gitvault_issues::ids::{IssueNumber, PullRequestId, UserId};
use gitvault_pulls::ports::{BackingIssue, IssueBacking, PullStore};
use gitvault_pulls::{BranchSide, PullRequest, Review, ReviewState, ReviewableState};
use gitvault_review_comments::diff::{Diff, DiffEntry};
use gitvault_review_comments::memory::MemDiffs;
use gitvault_review_comments::model::{
    Comment, CommentState, Reaction, ReactionId, ReviewCommentId, ReviewThreadId, Side, SubjectType, Thread,
};
use gitvault_review_comments::placement::Request;
use gitvault_review_comments::ports::CommentStore;
use gitvault_review_comments::service::{create, Actor, NewComment, Target};
use gitvault_store_mysql::pulls::{MysqlIssueBacking, MysqlPullStore};
use gitvault_store_mysql::review_comments::MysqlCommentStore;
use gitvault_timeline::reaction::Emotion;
use sqlx::{MySqlPool, Row};

mod common;

const ISSUES: &str = include_str!("../../../../schemas/issues_pull_requests/0001_issues.sql");
const PULLS: &str = include_str!("../../../../schemas/issues_pull_requests/0002_pull_requests.sql");
const REACTIONS: &str = include_str!("../../../../schemas/issues_pull_requests/0004_review_comment_reactions.sql");
/// For `repository_sequences` (number allocation).
const REPOSITORIES: &str = include_str!("../../../../schemas/repositories/0001_baseline.sql");

async fn setup() -> MySqlPool {
    let pool = common::connect().await;
    common::reset(&pool, &[ISSUES, PULLS, REACTIONS, REPOSITORIES]).await;
    common::exec(
        &pool,
        "INSERT INTO repository_sequences (repository_id, number, created_at, updated_at) VALUES (1, 0, NOW(), NOW())",
    )
    .await;
    pool
}

fn oid(c: char) -> Oid {
    Oid::new(&c.to_string().repeat(40)).unwrap()
}

fn repo() -> RepoId {
    RepoId::new(1).unwrap()
}

async fn open_pull(pool: &MySqlPool) -> PullRequest {
    let backing = MysqlIssueBacking::new(pool.clone(), pool.clone());
    let store = MysqlPullStore::new(pool.clone());
    let number = backing.allocate_number(repo()).await.unwrap();
    let issue_id = backing
        .create_backing_issue(&BackingIssue { repo: repo(), number, author: UserId(5), title: "t".into(), body: None })
        .await
        .unwrap();
    let side = |r: &str, sha| BranchSide { repo: Some(repo()), owner_login: None, ref_name: r.into(), sha };
    let mut pull = PullRequest {
        id: PullRequestId(0),
        issue_id,
        number,
        repo: repo(),
        author: UserId(5),
        title: "t".into(),
        body: None,
        base: side("main", oid('a')),
        head: side("topic", oid('c')),
        reviewable_state: ReviewableState::Ready,
        issue_open: true,
        merged: None,
        fork_collab_allowed: false,
        mergeable: None,
        merge_commit_sha: None,
    };
    pull.id = store.insert(&pull).await.unwrap();
    pull
}

fn thread(pull: &PullRequest) -> Thread {
    Thread {
        id: ReviewThreadId(0),
        repo: repo(),
        pull: pull.id,
        pull_number: pull.number,
        review: None,
        subject_type: SubjectType::Line,
        path: "src/a.txt".into(),
        commit_id: oid('c'),
        original_commit_id: oid('c'),
        original_base_commit_id: Some(oid('a')),
        position: Some(3),
        original_position: Some(3),
        diff_hunk: Some("@@ -1,2 +1,3 @@\n one\n+new".into()),
        left_blob: false,
        line: Some(4),
        original_line: Some(4),
        start_line: Some(2),
        original_start_line: Some(2),
        start_side: Some(Side::Left),
        start_position_offset: Some(1),
        resolved: false,
        outdated: false,
    }
}

fn comment(pull: &PullRequest, user: u64, at: i64) -> Comment {
    Comment {
        id: ReviewCommentId(0),
        repo: repo(),
        pull: pull.id,
        thread: ReviewThreadId(0),
        review: gitvault_review_comments::model::ReviewId(0),
        user: UserId(user),
        body: "looks good".into(),
        state: CommentState::Submitted,
        reply_to: None,
        created_at: at,
        updated_at: at,
        user_hidden: false,
    }
}

async fn json_col(pool: &MySqlPool, col: &str, path: &str, thread: ReviewThreadId) -> Option<String> {
    let sql = format!("SELECT JSON_UNQUOTE(JSON_EXTRACT({col}, '{path}')) FROM pull_request_review_threads WHERE id = ?");
    sqlx::query(sqlx::AssertSqlSafe(sql)).bind(thread.0).fetch_one(pool).await.unwrap().get(0)
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn threads_comments_replies_reactions_and_deletion() {
    let pool = setup().await;
    let pull = open_pull(&pool).await;
    let store = MysqlCommentStore::new(pool.clone());

    let review = store.next_review_id().await.unwrap();
    let mut t = thread(&pull);
    t.review = Some(review);
    let mut c = comment(&pull, 7, 1_700_000_000);
    c.review = review;
    let (t, root) = store.create(Some(t), c).await.unwrap();
    assert_eq!(root.thread, t.id);
    assert_eq!(store.thread(t.id).await.unwrap(), Some(t.clone()));

    // The positioning columns, as legacy writes them at creation.
    for col in ["original_positioning", "latest_positioning"] {
        assert_eq!(json_col(&pool, col, "$.type", t.id).await.as_deref(), Some("MULTILINE"));
        assert_eq!(json_col(&pool, col, "$.base_commit_oid", t.id).await, Some(oid('a').as_str().to_owned()));
        assert_eq!(json_col(&pool, col, "$.head_commit_oid", t.id).await, Some(oid('c').as_str().to_owned()));
        assert_eq!(json_col(&pool, col, "$.start_commit_oid", t.id).await, Some(oid('a').as_str().to_owned()));
        assert_eq!(json_col(&pool, col, "$.end_commit_oid", t.id).await, Some(oid('c').as_str().to_owned()));
        assert_eq!(json_col(&pool, col, "$.start_line", t.id).await.as_deref(), Some("2"));
        assert_eq!(json_col(&pool, col, "$.end_line", t.id).await.as_deref(), Some("4"));
        assert_eq!(json_col(&pool, col, "$.end_path", t.id).await.as_deref(), Some("src/a.txt"));
    }
    let row = sqlx::query(
        "SELECT original_start_commit_id, original_end_commit_id, blob_position, CAST(blob_path AS CHAR), \
         blob_commit_oid FROM pull_request_review_threads WHERE id = ?",
    )
    .bind(t.id.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    let cols: (String, String, u32, String, String) =
        (row.get(0), row.get(1), row.get(2), row.get(3), row.get(4));
    assert_eq!(cols, (oid('a').as_str().into(), oid('c').as_str().into(), 3, "src/a.txt".into(), oid('c').as_str().into()));

    // A reply, then edits.
    let mut reply = comment(&pull, 8, 1_700_000_100);
    reply.thread = t.id;
    reply.review = review;
    reply.reply_to = Some(root.id);
    let (_, reply) = store.create(None, reply).await.unwrap();
    let mut late = comment(&pull, 9, 1_700_000_200);
    late.thread = t.id;
    late.review = review;
    late.reply_to = Some(root.id);
    let (_, late) = store.create(None, late).await.unwrap();
    assert_eq!(store.thread_comments(t.id).await.unwrap(), vec![root.clone(), reply.clone(), late.clone()]);
    assert_eq!(store.pull_comments(pull.id).await.unwrap().len(), 3);
    assert_eq!(store.repo_comments(repo()).await.unwrap().len(), 3);
    assert_eq!(store.comment(repo(), reply.id).await.unwrap(), Some(reply.clone()));
    assert_eq!(store.comment(RepoId::new(2).unwrap(), reply.id).await.unwrap(), None);
    let mut edited = reply.clone();
    edited.body = "edited".into();
    edited.updated_at += 50;
    store.update_comment(edited.clone()).await.unwrap();
    assert_eq!(store.comment(repo(), reply.id).await.unwrap(), Some(edited));
    let mut missing = reply.clone();
    missing.id = ReviewCommentId(999);
    assert!(store.update_comment(missing).await.is_err());

    // Reactions: one per user and emotion.
    let r = Reaction {
        id: ReactionId(0),
        comment: root.id,
        user: UserId(8),
        emotion: Emotion::Heart,
        created_at: 1_700_000_300,
        user_hidden: false,
    };
    let (first, created) = store.react(r.clone()).await.unwrap();
    assert!(created);
    let (again, created) = store.react(r.clone()).await.unwrap();
    assert!(!created);
    assert_eq!(again, first);
    store.react(Reaction { emotion: Emotion::ThumbsUp, ..r.clone() }).await.unwrap();
    assert_eq!(store.reactions(root.id).await.unwrap().len(), 2);
    assert_eq!(store.reaction(root.id, first.id).await.unwrap(), Some(first.clone()));
    store.unreact(root.id, UserId(8), Emotion::ThumbsUp).await.unwrap();
    assert_eq!(store.reactions(root.id).await.unwrap(), vec![first]);

    // Deleting the root makes the oldest reply the parent of the rest.
    assert!(store.delete_comment(root.id).await.unwrap());
    assert!(!store.delete_comment(root.id).await.unwrap());
    let left = store.thread_comments(t.id).await.unwrap();
    assert_eq!(left.iter().map(|c| (c.id, c.reply_to)).collect::<Vec<_>>(), vec![(reply.id, None), (late.id, Some(reply.id))]);
    assert!(store.reactions(root.id).await.unwrap().is_empty());
    assert!(store.thread(t.id).await.unwrap().is_some());
    assert!(store.delete_comment(reply.id).await.unwrap());
    assert!(store.delete_comment(late.id).await.unwrap());
    assert_eq!(store.thread(t.id).await.unwrap(), None);
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn service_create_writes_legacy_positions_and_claims_the_review() {
    let pool = setup().await;
    let pull = open_pull(&pool).await;
    let pulls = MysqlPullStore::new(pool.clone());
    let store = MysqlCommentStore::new(pool.clone());
    let diffs = MemDiffs::default();
    diffs.set_commits(repo(), &oid('a'), &oid('c'), vec![oid('b'), oid('c')]);
    diffs.set_merge_base(repo(), &oid('a'), &oid('c'), oid('b'));
    diffs.set_diff(repo(), Diff {
        base: oid('b'),
        head: oid('c'),
        entries: vec![DiffEntry::from_patch("a.txt", None, Some("@@ -1,2 +1,3 @@\n one\n+new\n two"))],
    });
    let new = |target| NewComment {
        actor: Actor { user: UserId(7), can_push: false, blocked: false },
        body: "nit".into(),
        commit_id: None,
        target,
        conversation_locked: false,
        now: 1_700_000_000,
    };

    let line = Target::New(Request::Line { path: Some("a.txt".into()), line: 1, side: Side::Left, start: None });
    let (t, c) = create(&pulls, &store, &diffs, &pull, new(line)).await.unwrap();
    assert_eq!(t.original_base_commit_id, Some(oid('b')));
    assert_eq!(store.thread(t.id).await.unwrap(), Some(t.clone()));
    assert_eq!(json_col(&pool, "latest_positioning", "$.type", t.id).await.as_deref(), Some("LINE"));
    // Left side: the position is on the base (the merge base).
    assert_eq!(json_col(&pool, "latest_positioning", "$.commit_oid", t.id).await, Some(oid('b').as_str().to_owned()));
    assert_eq!(json_col(&pool, "original_positioning", "$.line", t.id).await.as_deref(), Some("1"));

    // The reserved review row was claimed by save_review.
    let reviews: Vec<Review> = pulls.reviews(pull.id).await.unwrap();
    assert_eq!(reviews.len(), 1);
    assert_eq!((reviews[0].id, reviews[0].state, reviews[0].comment_count), (c.review, ReviewState::Commented, 1));
    assert_eq!(reviews[0].merge_base_sha, Some(oid('b')));

    let file = Target::New(Request::File { path: Some("a.txt".into()), side: Side::Right });
    let (t, _) = create(&pulls, &store, &diffs, &pull, new(file)).await.unwrap();
    assert_eq!(store.thread(t.id).await.unwrap(), Some(t.clone()));
    assert_eq!(json_col(&pool, "original_positioning", "$.type", t.id).await.as_deref(), Some("FILE"));
    assert_eq!(json_col(&pool, "original_positioning", "$.commit_oid", t.id).await, Some(oid('c').as_str().to_owned()));
    assert_eq!(t.pull_number, IssueNumber(1));
}
