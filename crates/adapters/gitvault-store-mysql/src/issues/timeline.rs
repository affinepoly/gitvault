//! Timeline ports (`CommentStore`, `ReactionStore`, `EventStore`) over the legacy tables.
//!
//! # Storage mapping
//!
//! | Model | Legacy storage |
//! |---|---|
//! | `IssueComment` | `issue_comments`; body is zstd `compressed_body`; `comment_hidden*` columns for `Minimized` (`legacy::hidden_by_*`, `legacy::classifier_from_db`) |
//! | `CommentEdit` | `issue_comment_edits`; `diff` is zstd `compressed_diff`; `editor_id` is NOT NULL, so a ghost editor (`None`) is stored as 0 and 0 reads as `None` |
//! | `Reaction` on `Issue` | `issue_reactions` (`issue_id`) |
//! | `Reaction` on `IssueComment` | `issue_comment_reactions` (`issue_comment_id`) |
//! | `Emotion` | `content` = `Emotion::content()` (emotion.rb:103-110) |
//! | `IssueEvent` | `issue_events` + at most one `issue_event_details` row (the lowest id is read) |
//! | `EventType` | `issue_events.event` enum string; legacy-only values (`abandoned_review`, `head_ref_cleaned`, ...) are storage errors |
//! | `EventPayload::None` | no detail row |
//! | `Label` | `label_id`, `label_name`, `label_color`, `label_text_color` (issue_event_detail.rb:42-48) |
//! | `State` | `state_reason` tinyint (`legacy::state_reason`) |
//! | `Assignment` | flipped (issue_event_detail.rb:52-54): `issue_events.actor_id` = assignee, detail `subject_id`/`subject_type='User'` = assigner |
//! | `Milestone` | `milestone_id`, `milestone_title` |
//! | `Rename` | `title_was`, `title_is` |
//! | `ReviewRequest` | `subject_id` + `subject_type` `User` (or `Bot`) / `Team` |
//! | `ReviewDismissed` | `pull_request_review_id`, `pull_request_review_state_was` (`legacy::review_state_*`), `message`, `after_commit_oid` (pull_request_review.rb:1558-1565) |
//! | `ProjectCard` | `card_id`, `subject_id` + `subject_type='Project'`, `column_name`, `previous_column_name` |
//! | `IssueType` | `issue_type_*`, `prev_issue_type_*` |
//! | `SubjectIssue` | `subject_id` + `subject_type='Issue'` |
//! | `Locked` | `lock_reason` |
//! | `Ref` | `ref` (truncated by `truncate_ref`, issue_event_detail.rb:90-96), `before_commit_oid`, `after_commit_oid` |
//! | `Deployment` | `deployment_id`, `deployment_status_id`, `ref` |
//!
//! # Atomicity
//!
//! * `CommentStore::update_body`: one transaction; the comment row is locked
//!   `FOR UPDATE`, the edit rows are appended and the body is replaced.
//! * `EventStore::append`: the event and its detail row in one transaction.
//! * `ReactionStore::react`: insert relying on the identity unique key
//!   (`index_issue_reactions_identity`); a duplicate-key error re-reads the
//!   existing row and returns `Exists` (`find_or_create_by`, reaction/common.rb:72-73).
//!
//! Columns are `DATETIME` (seconds) except reactions (`DATETIME(6)`), so
//! comment and event timestamps are truncated to the second on write; the
//! returned rows are re-read so callers see what was stored.

#![allow(clippy::manual_async_fn)] // explicit `Send` futures, as the ports require

use std::future::Future;

use gitvault_core::StorageError;
use gitvault_timeline::comment::{edits_for_body_change, CommentEdit, IssueComment, Minimized, NewComment};
use gitvault_timeline::error::TimelineError;
use gitvault_timeline::event::{truncate_ref, EventPayload, EventType, IssueEvent, IssueTypeRef, NewEvent, Reviewer};
use gitvault_timeline::ids::{
    CommentEditId, CommentId, DeploymentId, DeploymentStatusId, IssueEventId, IssueId, IssueTypeId, LabelId,
    MilestoneId, ProjectCardId, ProjectId, PullRequestReviewId, ReactionId, RepoId, TeamId, Timestamp, UserId,
};
use gitvault_timeline::ports::{CommentStore, EventStore, ReactionStore};
use gitvault_timeline::reaction::{Emotion, ReactStatus, Reaction, ReactionSubject};
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

use crate::issues::legacy::{self, id, subject_type as st};
use crate::issues::{bad_data, map_error, micros, AT_MICROS};

/// One pool on the `issues_pull_requests` keyspace; implements all three timeline ports.
#[derive(Clone)]
pub struct MysqlTimelineStore {
    pool: MySqlPool,
}

impl MysqlTimelineStore {
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }

    /// Deletes a comment with its reactions and edit history, in one
    /// transaction (legacy `IssueComment#destroy`: `has_many :reactions,
    /// dependent: :delete_all` and the user content edits). `NotFound` when
    /// no comment has this id. The issue's comment count is the caller's
    /// (`IssueStore::update_comment_count`).
    pub async fn delete_comment(&self, id: CommentId) -> Result<(), TimelineError> {
        let mut tx = self.pool.begin().await.map_err(se("issue_comments"))?;
        let gone = sqlx::query("DELETE FROM issue_comments WHERE id = ?")
            .bind(id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("issue_comments"))?
            .rows_affected();
        if gone == 0 {
            return Err(TimelineError::NotFound);
        }
        sqlx::query("DELETE FROM issue_comment_reactions WHERE issue_comment_id = ?")
            .bind(id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("issue_comment_reactions"))?;
        sqlx::query("DELETE FROM issue_comment_edits WHERE issue_comment_id = ?")
            .bind(id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("issue_comment_edits"))?;
        tx.commit().await.map_err(se("issue_comments"))
    }
}

fn se(table: &'static str) -> impl Fn(sqlx::Error) -> TimelineError {
    move |e| TimelineError::Storage(map_error(&e, table))
}

fn bad(e: StorageError) -> TimelineError {
    TimelineError::Storage(e)
}

fn repo_id(v: i64, column: &str) -> Result<RepoId, StorageError> {
    RepoId::new(id(v, column)?).ok_or_else(|| bad_data(format!("{column} is 0")))
}

// ---------------------------------------------------------------------------
// Comments
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentRow {
    pub id: i64,
    pub issue_id: i64,
    pub repository_id: i64,
    pub user_id: Option<i64>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub compressed_body: Option<Vec<u8>>,
    pub hidden: bool,
    pub hidden_reason: Option<Vec<u8>>,
    pub hidden_classifier: Option<String>,
    pub hidden_by: Option<i32>,
}

/// NULL timestamps (legacy allows them) read as the epoch.
pub fn comment_from_row(r: CommentRow) -> Result<IssueComment, StorageError> {
    Ok(IssueComment {
        id: CommentId(id(r.id, "issue_comments.id")?),
        issue_id: IssueId(id(r.issue_id, "issue_comments.issue_id")?),
        repo_id: repo_id(r.repository_id, "issue_comments.repository_id")?,
        user_id: r.user_id.map(|u| id(u, "issue_comments.user_id").map(UserId)).transpose()?,
        body: r.compressed_body.as_deref().map(legacy::decompress).transpose()?.unwrap_or_default(),
        created_at: Timestamp(r.created_at.unwrap_or(0)),
        updated_at: Timestamp(r.updated_at.unwrap_or(0)),
        minimized: Minimized {
            hidden: r.hidden,
            reason: r.hidden_reason.map(|b| legacy::utf8(b, "comment_hidden_reason")).transpose()?,
            classifier: legacy::classifier_from_db(r.hidden_classifier.as_deref())?,
            by: legacy::hidden_by_from_db(r.hidden_by)?,
        },
    })
}

const COMMENT_COLS: &str = concat!(
    "CAST(id AS SIGNED) AS id, CAST(issue_id AS SIGNED) AS issue_id, CAST(repository_id AS SIGNED) AS repository_id, ",
    "CAST(user_id AS SIGNED) AS user_id, ",
    micros!("created_at"),
    " AS created_at, ",
    micros!("updated_at"),
    " AS updated_at, compressed_body, CAST(comment_hidden AS SIGNED) AS comment_hidden, comment_hidden_reason, ",
    "comment_hidden_classifier, CAST(comment_hidden_by AS SIGNED) AS comment_hidden_by"
);

fn comment_row(r: &MySqlRow) -> Result<CommentRow, sqlx::Error> {
    Ok(CommentRow {
        id: r.try_get("id")?,
        issue_id: r.try_get("issue_id")?,
        repository_id: r.try_get("repository_id")?,
        user_id: r.try_get("user_id")?,
        created_at: r.try_get("created_at")?,
        updated_at: r.try_get("updated_at")?,
        compressed_body: r.try_get("compressed_body")?,
        hidden: r.try_get::<i64, _>("comment_hidden")? != 0,
        hidden_reason: r.try_get("comment_hidden_reason")?,
        hidden_classifier: r.try_get("comment_hidden_classifier")?,
        hidden_by: r.try_get::<Option<i64>, _>("comment_hidden_by")?.map(|v| v as i32),
    })
}

async fn fetch_comments<'e, E: sqlx::Executor<'e, Database = sqlx::MySql>>(
    ex: E,
    clause: &'static str,
    key: u64,
) -> Result<Vec<IssueComment>, TimelineError> {
    let sql = format!("SELECT {COMMENT_COLS} FROM issue_comments WHERE {clause}");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(key).fetch_all(ex).await.map_err(se("issue_comments"))?;
    rows.iter()
        .map(|r| comment_row(r).map_err(se("issue_comments")).and_then(|c| comment_from_row(c).map_err(bad)))
        .collect()
}

/// `editor_id` is NOT NULL; a ghost editor is 0.
pub fn editor_to_db(u: Option<UserId>) -> u64 {
    u.map(|u| u.0).unwrap_or(0)
}

pub fn editor_from_db(v: i64) -> Result<Option<UserId>, StorageError> {
    Ok(match id(v, "issue_comment_edits.editor_id")? {
        0 => None,
        u => Some(UserId(u)),
    })
}

impl CommentStore for MysqlTimelineStore {
    fn insert<'a>(&'a self, c: &'a NewComment) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + 'a {
        async move {
            let body = legacy::compress(&c.body).map_err(bad)?;
            let sql = format!(
                "INSERT INTO issue_comments (issue_id, user_id, created_at, updated_at, repository_id, compressed_body) \
                 VALUES (?, ?, {AT_MICROS}, {AT_MICROS}, ?, ?)"
            );
            let mut conn = self.pool.acquire().await.map_err(se("issue_comments"))?;
            let res = sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(c.issue_id.0)
                .bind(c.user_id.0)
                .bind(c.at.0)
                .bind(c.at.0)
                .bind(c.repo_id.get())
                .bind(body)
                .execute(&mut *conn)
                .await
                .map_err(se("issue_comments"))?;
            fetch_comments(&mut *conn, "id = ?", res.last_insert_id()).await?.pop().ok_or(TimelineError::NotFound)
        }
    }

    fn get(&self, comment: CommentId) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + '_ {
        async move { fetch_comments(&self.pool, "id = ?", comment.0).await?.pop().ok_or(TimelineError::NotFound) }
    }

    fn list_for_issue(&self, issue: IssueId) -> impl Future<Output = Result<Vec<IssueComment>, TimelineError>> + Send + '_ {
        async move { fetch_comments(&self.pool, "issue_id = ? ORDER BY id", issue.0).await }
    }

    fn update_body<'a>(
        &'a self,
        comment: CommentId,
        body: &'a str,
        editor: Option<UserId>,
        now: Timestamp,
    ) -> impl Future<Output = Result<IssueComment, TimelineError>> + Send + 'a {
        async move {
            let mut tx = self.pool.begin().await.map_err(se("transaction"))?;
            let current = fetch_comments(&mut *tx, "id = ? FOR UPDATE", comment.0).await?.pop().ok_or(TimelineError::NotFound)?;
            let has_history: Option<i64> = sqlx::query_scalar("SELECT 1 FROM issue_comment_edits WHERE issue_comment_id = ? LIMIT 1")
                .bind(comment.0)
                .fetch_optional(&mut *tx)
                .await
                .map_err(se("issue_comment_edits"))?;
            let edits = edits_for_body_change(&current, has_history.is_some(), body, editor, now);
            if edits.is_empty() {
                return Ok(current);
            }
            let sql = format!(
                "INSERT INTO issue_comment_edits (issue_comment_id, edited_at, editor_id, created_at, updated_at, \
                 compressed_diff, repository_id) VALUES (?, {AT_MICROS}, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP(), ?, ?)"
            );
            for (who, at, diff) in edits {
                sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
                    .bind(comment.0)
                    .bind(at.0)
                    .bind(editor_to_db(who))
                    .bind(legacy::compress(&diff).map_err(bad)?)
                    .bind(current.repo_id.get())
                    .execute(&mut *tx)
                    .await
                    .map_err(se("issue_comment_edits"))?;
            }
            let sql = format!("UPDATE issue_comments SET compressed_body = ?, updated_at = {AT_MICROS} WHERE id = ?");
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(legacy::compress(body).map_err(bad)?)
                .bind(now.0)
                .bind(comment.0)
                .execute(&mut *tx)
                .await
                .map_err(se("issue_comments"))?;
            let out = fetch_comments(&mut *tx, "id = ?", comment.0).await?.pop().ok_or(TimelineError::NotFound)?;
            tx.commit().await.map_err(se("transaction"))?;
            Ok(out)
        }
    }

    fn edits(&self, comment: CommentId) -> impl Future<Output = Result<Vec<CommentEdit>, TimelineError>> + Send + '_ {
        async move {
            let sql = concat!(
                "SELECT CAST(id AS SIGNED), CAST(editor_id AS SIGNED), ",
                micros!("edited_at"),
                ", compressed_diff, ",
                micros!("deleted_at"),
                ", CAST(deleted_by_id AS SIGNED) FROM issue_comment_edits WHERE issue_comment_id = ? ORDER BY id"
            );
            #[allow(clippy::type_complexity)]
            let rows: Vec<(i64, i64, i64, Option<Vec<u8>>, Option<i64>, Option<i64>)> =
                sqlx::query_as(sql).bind(comment.0).fetch_all(&self.pool).await.map_err(se("issue_comment_edits"))?;
            rows.into_iter()
                .map(|(eid, editor, at, diff, deleted_at, deleted_by)| {
                    Ok(CommentEdit {
                        id: CommentEditId(id(eid, "issue_comment_edits.id")?),
                        comment_id: comment,
                        editor_id: editor_from_db(editor)?,
                        edited_at: Timestamp(at),
                        diff: diff.as_deref().map(legacy::decompress).transpose()?.unwrap_or_default(),
                        deleted_at: deleted_at.map(Timestamp),
                        deleted_by: deleted_by.map(|u| id(u, "issue_comment_edits.deleted_by_id").map(UserId)).transpose()?,
                    })
                })
                .collect::<Result<_, StorageError>>()
                .map_err(bad)
        }
    }

    fn set_minimized(&self, comment: CommentId, m: Minimized) -> impl Future<Output = Result<(), TimelineError>> + Send + '_ {
        async move {
            let mut tx = self.pool.begin().await.map_err(se("transaction"))?;
            let found: Option<i64> = sqlx::query_scalar("SELECT 1 FROM issue_comments WHERE id = ? FOR UPDATE")
                .bind(comment.0)
                .fetch_optional(&mut *tx)
                .await
                .map_err(se("issue_comments"))?;
            if found.is_none() {
                return Err(TimelineError::NotFound);
            }
            sqlx::query(
                "UPDATE issue_comments SET comment_hidden = ?, comment_hidden_reason = ?, \
                 comment_hidden_classifier = ?, comment_hidden_by = ? WHERE id = ?",
            )
            .bind(m.hidden)
            .bind(m.reason.as_ref().map(|r| r.as_bytes()))
            .bind(m.classifier.map(|c| c.as_str()))
            .bind(legacy::hidden_by_to_db(m.by))
            .bind(comment.0)
            .execute(&mut *tx)
            .await
            .map_err(se("issue_comments"))?;
            tx.commit().await.map_err(se("transaction"))
        }
    }
}

// ---------------------------------------------------------------------------
// Reactions
// ---------------------------------------------------------------------------

/// `(table, subject column, parent table holding repository_id)` for a subject.
pub fn reaction_table(s: ReactionSubject) -> (&'static str, &'static str, &'static str, u64) {
    match s {
        ReactionSubject::Issue(i) => ("issue_reactions", "issue_id", "issues", i.0),
        ReactionSubject::IssueComment(c) => ("issue_comment_reactions", "issue_comment_id", "issue_comments", c.0),
    }
}

pub fn reaction_from_row(
    subject: ReactionSubject,
    rid: i64,
    user: i64,
    content: &str,
    created_at: i64,
    user_hidden: bool,
) -> Result<Reaction, StorageError> {
    Ok(Reaction {
        id: ReactionId(id(rid, "reactions.id")?),
        subject,
        user_id: UserId(id(user, "reactions.user_id")?),
        emotion: Emotion::from_content(content).ok_or_else(|| bad_data(format!("unknown reaction content {content:?}")))?,
        created_at: Timestamp(created_at),
        user_hidden,
    })
}

type ReactionTuple = (i64, i64, String, i64, i64);

async fn fetch_reactions(
    pool: &MySqlPool,
    subject: ReactionSubject,
    extra: &'static str,
    binds: (Option<u64>, Option<&'static str>),
) -> Result<Vec<Reaction>, TimelineError> {
    let (table, col, _, key) = reaction_table(subject);
    // Built from constants only.
    let sql = format!(
        "SELECT CAST(id AS SIGNED), CAST(user_id AS SIGNED), content, {}, CAST(user_hidden AS SIGNED) \
         FROM {table} WHERE {col} = ? {extra} ORDER BY created_at, id",
        micros!("created_at")
    );
    let mut q = sqlx::query_as::<_, ReactionTuple>(sqlx::AssertSqlSafe(sql)).bind(key);
    if let Some(u) = binds.0 {
        q = q.bind(u);
    }
    if let Some(c) = binds.1 {
        q = q.bind(c);
    }
    let rows = q.fetch_all(pool).await.map_err(se(table))?;
    rows.into_iter()
        .map(|(rid, u, c, at, h)| reaction_from_row(subject, rid, u, &c, at, h != 0).map_err(bad))
        .collect()
}

impl ReactionStore for MysqlTimelineStore {
    fn react(
        &self,
        subject: ReactionSubject,
        user: UserId,
        emotion: Emotion,
        now: Timestamp,
    ) -> impl Future<Output = Result<(Reaction, ReactStatus), TimelineError>> + Send + '_ {
        async move {
            let existing = || fetch_reactions(&self.pool, subject, "AND user_id = ? AND content = ?", (Some(user.0), Some(emotion.content())));
            if let Some(r) = existing().await?.pop() {
                return Ok((r, ReactStatus::Exists));
            }
            let (table, col, parent, key) = reaction_table(subject);
            let sql = format!("SELECT CAST(repository_id AS SIGNED) FROM {parent} WHERE id = ?");
            let repo: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                .bind(key)
                .fetch_optional(&self.pool)
                .await
                .map_err(se(parent))?;
            let repo = repo.ok_or(TimelineError::NotFound)?;
            let sql = format!(
                "INSERT INTO {table} ({col}, content, user_id, user_hidden, created_at, updated_at, repository_id) \
                 VALUES (?, ?, ?, 0, {AT_MICROS}, {AT_MICROS}, ?)"
            );
            let res = sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(key)
                .bind(emotion.content())
                .bind(user.0)
                .bind(now.0)
                .bind(now.0)
                .bind(repo)
                .execute(&self.pool)
                .await;
            match res {
                Ok(r) => Ok((
                    Reaction { id: ReactionId(r.last_insert_id()), subject, user_id: user, emotion, created_at: now, user_hidden: false },
                    ReactStatus::Created,
                )),
                Err(e) => match map_error(&e, table) {
                    StorageError::Conflict { .. } => {
                        let r = existing().await?.pop().ok_or(TimelineError::Storage(StorageError::Conflict { table }))?;
                        Ok((r, ReactStatus::Exists))
                    }
                    other => Err(TimelineError::Storage(other)),
                },
            }
        }
    }

    fn unreact(
        &self,
        subject: ReactionSubject,
        user: UserId,
        emotion: Emotion,
    ) -> impl Future<Output = Result<ReactStatus, TimelineError>> + Send + '_ {
        async move {
            let (table, col, _, key) = reaction_table(subject);
            let sql = format!("DELETE FROM {table} WHERE {col} = ? AND user_id = ? AND content = ?");
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(key)
                .bind(user.0)
                .bind(emotion.content())
                .execute(&self.pool)
                .await
                .map_err(se(table))?;
            Ok(ReactStatus::Deleted)
        }
    }

    fn list(&self, subject: ReactionSubject) -> impl Future<Output = Result<Vec<Reaction>, TimelineError>> + Send + '_ {
        async move { fetch_reactions(&self.pool, subject, "", (None, None)).await }
    }
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

/// The `issue_event_details` columns this adapter reads and writes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DetailRow {
    pub label_id: Option<i64>,
    pub label_name: Option<Vec<u8>>,
    pub label_color: Option<String>,
    pub label_text_color: Option<String>,
    pub milestone_id: Option<i64>,
    pub milestone_title: Option<Vec<u8>>,
    pub subject_id: Option<i64>,
    pub subject_type: Option<String>,
    pub title_was: Option<Vec<u8>>,
    pub title_is: Option<Vec<u8>>,
    pub deployment_id: Option<i64>,
    pub deployment_status_id: Option<i64>,
    pub ref_name: Option<String>,
    pub before_commit_oid: Option<String>,
    pub after_commit_oid: Option<String>,
    pub review_state_was: Option<i32>,
    pub message: Option<Vec<u8>>,
    pub pull_request_review_id: Option<i64>,
    pub column_name: Option<Vec<u8>>,
    pub previous_column_name: Option<Vec<u8>>,
    pub card_id: Option<i64>,
    pub lock_reason: Option<String>,
    pub state_reason: Option<i64>,
    pub issue_type_id: Option<i64>,
    pub issue_type_name: Option<String>,
    pub issue_type_color: Option<String>,
    pub prev_issue_type_id: Option<i64>,
    pub prev_issue_type_name: Option<String>,
    pub prev_issue_type_color: Option<String>,
}

fn sid(v: u64) -> Option<i64> {
    Some(v as i64)
}

/// The detail row and the `issue_events.actor_id` to store for an event.
/// `None` detail for `EventPayload::None`.
pub fn detail_from_payload(e: &NewEvent) -> Result<(Option<UserId>, Option<DetailRow>), StorageError> {
    use EventPayload as P;
    let mut d = DetailRow::default();
    let mut actor = e.actor_id;
    match &e.payload {
        P::None => return Ok((actor, None)),
        P::Label { label_id, name, color, text_color } => {
            d.label_id = label_id.map(|l| l.0 as i64);
            d.label_name = Some(name.clone().into_bytes());
            d.label_color = Some(color.clone());
            d.label_text_color = text_color.clone();
        }
        P::State { state_reason } => {
            d.state_reason = match state_reason.as_deref() {
                None => None,
                Some(s) => {
                    let r = gitvault_issues::StateReason::parse(s).ok_or_else(|| bad_data(format!("unknown state_reason {s:?}")))?;
                    legacy::state_reason_to_db(Some(r)).map(i64::from)
                }
            };
        }
        P::Assignment { assignee, assigner } => {
            actor = Some(*assignee);
            d.subject_id = assigner.or(e.actor_id).and_then(|u| sid(u.0));
            d.subject_type = d.subject_id.map(|_| st::USER.to_owned());
        }
        P::Milestone { milestone_id, title } => {
            d.milestone_id = milestone_id.map(|m| m.0 as i64);
            d.milestone_title = Some(title.clone().into_bytes());
        }
        P::Rename { from, to } => {
            d.title_was = Some(from.clone().into_bytes());
            d.title_is = Some(to.clone().into_bytes());
        }
        P::ReviewRequest { reviewer } => {
            let (i, t) = match reviewer {
                Reviewer::User(u) => (u.0, st::USER),
                Reviewer::Team(t) => (t.0, st::TEAM),
            };
            d.subject_id = sid(i);
            d.subject_type = Some(t.to_owned());
        }
        P::ReviewDismissed { review_id, state_was, message, dismissal_commit_id } => {
            d.pull_request_review_id = sid(review_id.0);
            d.review_state_was = Some(legacy::review_state_to_db(state_was)?);
            d.message = message.clone().map(String::into_bytes);
            d.after_commit_oid = dismissal_commit_id.clone();
        }
        P::ProjectCard { card_id, project_id, column_name, previous_column_name } => {
            d.card_id = sid(card_id.0);
            d.subject_id = sid(project_id.0);
            d.subject_type = Some(st::PROJECT.to_owned());
            d.column_name = Some(column_name.clone().into_bytes());
            d.previous_column_name = previous_column_name.clone().map(String::into_bytes);
        }
        P::IssueType { issue_type, prev_issue_type } => {
            if let Some(t) = issue_type {
                d.issue_type_id = sid(t.id.0);
                d.issue_type_name = Some(t.name.clone());
                d.issue_type_color = Some(t.color.clone());
            }
            if let Some(t) = prev_issue_type {
                d.prev_issue_type_id = sid(t.id.0);
                d.prev_issue_type_name = Some(t.name.clone());
                d.prev_issue_type_color = Some(t.color.clone());
            }
        }
        P::SubjectIssue { issue } => {
            d.subject_id = sid(issue.0);
            d.subject_type = Some(st::ISSUE.to_owned());
        }
        P::Locked { lock_reason } => d.lock_reason = lock_reason.clone(),
        P::Ref { ref_name, before_commit_oid, after_commit_oid } => {
            d.ref_name = ref_name.as_deref().map(truncate_ref);
            d.before_commit_oid = before_commit_oid.clone();
            d.after_commit_oid = after_commit_oid.clone();
        }
        P::Deployment { deployment_id, deployment_status_id, ref_name } => {
            d.deployment_id = sid(deployment_id.0);
            d.deployment_status_id = deployment_status_id.and_then(|s| sid(s.0));
            d.ref_name = ref_name.as_deref().map(truncate_ref);
        }
    }
    Ok((actor, Some(d)))
}

fn opt_id(v: Option<i64>, column: &str) -> Result<Option<u64>, StorageError> {
    v.map(|x| id(x, column)).transpose()
}

fn req_id(v: Option<i64>, column: &str) -> Result<u64, StorageError> {
    opt_id(v, column)?.ok_or_else(|| bad_data(format!("{column} missing")))
}

fn opt_utf8(v: Option<Vec<u8>>, column: &str) -> Result<Option<String>, StorageError> {
    v.map(|b| legacy::utf8(b, column)).transpose()
}

/// Decodes the payload for `ty` and returns `(actor, payload)`, undoing the
/// assignment flip. No detail row is `EventPayload::None`.
pub fn payload_from_detail(
    ty: EventType,
    stored_actor: Option<i64>,
    detail: Option<DetailRow>,
) -> Result<(Option<UserId>, EventPayload), StorageError> {
    use EventPayload as P;
    use EventType as E;
    let actor = opt_id(stored_actor, "issue_events.actor_id")?.map(UserId);
    let Some(d) = detail else { return Ok((actor, P::None)) };
    let subject = |want: &[&str]| -> Result<u64, StorageError> {
        match d.subject_type.as_deref() {
            Some(t) if want.contains(&t) => req_id(d.subject_id, "issue_event_details.subject_id"),
            other => Err(bad_data(format!("unexpected subject_type {other:?} for {}", ty.as_str()))),
        }
    };
    let payload = match ty {
        E::Labeled | E::Unlabeled => P::Label {
            label_id: opt_id(d.label_id, "label_id")?.map(LabelId),
            name: opt_utf8(d.label_name.clone(), "label_name")?.unwrap_or_default(),
            color: d.label_color.clone().unwrap_or_default(),
            text_color: d.label_text_color.clone(),
        },
        E::Closed | E::Reopened => {
            let r = d.state_reason.map(|v| u8::try_from(v).map_err(|_| bad_data(format!("state_reason {v}")))).transpose()?;
            P::State { state_reason: legacy::state_reason_from_db(r)?.map(|r| r.as_str().to_owned()) }
        }
        E::Assigned | E::Unassigned => {
            let assignee = actor.ok_or_else(|| bad_data("assignment event without assignee (actor_id)"))?;
            let assigner = match d.subject_id {
                None => None,
                Some(_) => Some(UserId(subject(&[st::USER, st::BOT])?)),
            };
            return Ok((assigner, P::Assignment { assignee, assigner }));
        }
        E::Milestoned | E::Demilestoned => P::Milestone {
            milestone_id: opt_id(d.milestone_id, "milestone_id")?.map(MilestoneId),
            title: opt_utf8(d.milestone_title.clone(), "milestone_title")?.unwrap_or_default(),
        },
        E::Renamed => P::Rename {
            from: opt_utf8(d.title_was.clone(), "title_was")?.unwrap_or_default(),
            to: opt_utf8(d.title_is.clone(), "title_is")?.unwrap_or_default(),
        },
        E::ReviewRequested | E::ReviewRequestRemoved => {
            let reviewer = match d.subject_type.as_deref() {
                Some(st::TEAM) => Reviewer::Team(TeamId(subject(&[st::TEAM])?)),
                _ => Reviewer::User(UserId(subject(&[st::USER, st::BOT])?)),
            };
            P::ReviewRequest { reviewer }
        }
        E::ReviewDismissed => P::ReviewDismissed {
            review_id: PullRequestReviewId(req_id(d.pull_request_review_id, "pull_request_review_id")?),
            state_was: legacy::review_state_from_db(
                d.review_state_was.ok_or_else(|| bad_data("pull_request_review_state_was missing"))?,
            )?
            .to_owned(),
            message: opt_utf8(d.message.clone(), "message")?,
            dismissal_commit_id: d.after_commit_oid.clone(),
        },
        t if t.is_project_classic() => P::ProjectCard {
            card_id: ProjectCardId(req_id(d.card_id, "card_id")?),
            project_id: ProjectId(subject(&[st::PROJECT])?),
            column_name: opt_utf8(d.column_name.clone(), "column_name")?.unwrap_or_default(),
            previous_column_name: opt_utf8(d.previous_column_name.clone(), "previous_column_name")?,
        },
        t if t.is_issue_type() => {
            let mk = |i: Option<i64>, n: &Option<String>, c: &Option<String>| -> Result<Option<IssueTypeRef>, StorageError> {
                Ok(opt_id(i, "issue_type_id")?.map(|i| IssueTypeRef {
                    id: IssueTypeId(i),
                    name: n.clone().unwrap_or_default(),
                    color: c.clone().unwrap_or_default(),
                }))
            };
            P::IssueType {
                issue_type: mk(d.issue_type_id, &d.issue_type_name, &d.issue_type_color)?,
                prev_issue_type: mk(d.prev_issue_type_id, &d.prev_issue_type_name, &d.prev_issue_type_color)?,
            }
        }
        t if t.is_cross_issue_subject() => match d.subject_type.as_deref() {
            Some(st::ISSUE) => P::SubjectIssue { issue: IssueId(subject(&[st::ISSUE])?) },
            None if !(t.is_sub_issue() || t.is_dependency() || t.is_relates_to()) => P::None,
            other => return Err(bad_data(format!("unexpected subject_type {other:?} for {}", t.as_str()))),
        },
        E::Locked => P::Locked { lock_reason: d.lock_reason.clone() },
        E::Deployed | E::DeploymentEnvironmentChanged => P::Deployment {
            deployment_id: DeploymentId(req_id(d.deployment_id, "deployment_id")?),
            deployment_status_id: opt_id(d.deployment_status_id, "deployment_status_id")?.map(DeploymentStatusId),
            ref_name: d.ref_name.clone(),
        },
        t if P::Ref { ref_name: None, before_commit_oid: None, after_commit_oid: None }.fits(t) => P::Ref {
            ref_name: d.ref_name.clone(),
            before_commit_oid: d.before_commit_oid.clone(),
            after_commit_oid: d.after_commit_oid.clone(),
        },
        // Other types carry no payload; legacy may still have written a detail row
        // (e.g. performed_by_project_workflow_action_id), which is ignored.
        _ => P::None,
    };
    Ok((actor, payload))
}

const EVENT_SELECT: &str = concat!(
    "SELECT CAST(e.id AS SIGNED) AS id, CAST(e.issue_id AS SIGNED) AS issue_id, ",
    "CAST(e.repository_id AS SIGNED) AS repository_id, CAST(e.actor_id AS SIGNED) AS actor_id, ",
    "CAST(e.event AS CHAR) AS event, e.commit_id, CAST(e.commit_repository_id AS SIGNED) AS commit_repository_id, ",
    "TIMESTAMPDIFF(MICROSECOND, '1970-01-01 00:00:00', e.created_at) AS created_at, ",
    "CAST(d.id AS SIGNED) AS detail_id, CAST(d.label_id AS SIGNED) AS label_id, d.label_name, d.label_color, ",
    "d.label_text_color, CAST(d.milestone_id AS SIGNED) AS milestone_id, d.milestone_title, ",
    "CAST(d.subject_id AS SIGNED) AS subject_id, d.subject_type, d.title_was, d.title_is, ",
    "CAST(d.deployment_id AS SIGNED) AS deployment_id, CAST(d.deployment_status_id AS SIGNED) AS deployment_status_id, ",
    "d.ref, d.before_commit_oid, d.after_commit_oid, ",
    "CAST(d.pull_request_review_state_was AS SIGNED) AS pull_request_review_state_was, d.message, ",
    "CAST(d.pull_request_review_id AS SIGNED) AS pull_request_review_id, d.column_name, d.previous_column_name, ",
    "CAST(d.card_id AS SIGNED) AS card_id, d.lock_reason, CAST(d.state_reason AS SIGNED) AS state_reason, ",
    "CAST(d.issue_type_id AS SIGNED) AS issue_type_id, d.issue_type_name, d.issue_type_color, ",
    "CAST(d.prev_issue_type_id AS SIGNED) AS prev_issue_type_id, d.prev_issue_type_name, d.prev_issue_type_color ",
    "FROM issue_events e LEFT JOIN issue_event_details d ON d.id = ",
    "(SELECT MIN(x.id) FROM issue_event_details x WHERE x.issue_event_id = e.id) "
);

fn event_from_row(r: &MySqlRow) -> Result<IssueEvent, TimelineError> {
    let s = se("issue_events");
    let detail = if r.try_get::<Option<i64>, _>("detail_id").map_err(&s)?.is_some() {
        Some(DetailRow {
            label_id: r.try_get("label_id").map_err(&s)?,
            label_name: r.try_get("label_name").map_err(&s)?,
            label_color: r.try_get("label_color").map_err(&s)?,
            label_text_color: r.try_get("label_text_color").map_err(&s)?,
            milestone_id: r.try_get("milestone_id").map_err(&s)?,
            milestone_title: r.try_get("milestone_title").map_err(&s)?,
            subject_id: r.try_get("subject_id").map_err(&s)?,
            subject_type: r.try_get("subject_type").map_err(&s)?,
            title_was: r.try_get("title_was").map_err(&s)?,
            title_is: r.try_get("title_is").map_err(&s)?,
            deployment_id: r.try_get("deployment_id").map_err(&s)?,
            deployment_status_id: r.try_get("deployment_status_id").map_err(&s)?,
            ref_name: r.try_get("ref").map_err(&s)?,
            before_commit_oid: r.try_get("before_commit_oid").map_err(&s)?,
            after_commit_oid: r.try_get("after_commit_oid").map_err(&s)?,
            review_state_was: r.try_get::<Option<i64>, _>("pull_request_review_state_was").map_err(&s)?.map(|v| v as i32),
            message: r.try_get("message").map_err(&s)?,
            pull_request_review_id: r.try_get("pull_request_review_id").map_err(&s)?,
            column_name: r.try_get("column_name").map_err(&s)?,
            previous_column_name: r.try_get("previous_column_name").map_err(&s)?,
            card_id: r.try_get("card_id").map_err(&s)?,
            lock_reason: r.try_get("lock_reason").map_err(&s)?,
            state_reason: r.try_get("state_reason").map_err(&s)?,
            issue_type_id: r.try_get("issue_type_id").map_err(&s)?,
            issue_type_name: r.try_get("issue_type_name").map_err(&s)?,
            issue_type_color: r.try_get("issue_type_color").map_err(&s)?,
            prev_issue_type_id: r.try_get("prev_issue_type_id").map_err(&s)?,
            prev_issue_type_name: r.try_get("prev_issue_type_name").map_err(&s)?,
            prev_issue_type_color: r.try_get("prev_issue_type_color").map_err(&s)?,
        })
    } else {
        None
    };
    let event: String = r.try_get("event").map_err(&s)?;
    let ty = EventType::parse(&event).ok_or_else(|| bad(bad_data(format!("unsupported issue_events.event {event:?}"))))?;
    let (actor, payload) = payload_from_detail(ty, r.try_get("actor_id").map_err(&s)?, detail).map_err(bad)?;
    let issue: Option<i64> = r.try_get("issue_id").map_err(&s)?;
    let repo: Option<i64> = r.try_get("repository_id").map_err(&s)?;
    let commit_repo: Option<i64> = r.try_get("commit_repository_id").map_err(&s)?;
    let created: Option<i64> = r.try_get("created_at").map_err(&s)?;
    Ok(IssueEvent {
        id: IssueEventId(id(r.try_get("id").map_err(&s)?, "issue_events.id").map_err(bad)?),
        issue_id: IssueId(req_id(issue, "issue_events.issue_id").map_err(bad)?),
        repo_id: RepoId::new(req_id(repo, "issue_events.repository_id").map_err(bad)?)
            .ok_or_else(|| bad(bad_data("issue_events.repository_id is 0")))?,
        actor_id: actor,
        event: ty,
        commit_id: r.try_get("commit_id").map_err(&s)?,
        commit_repo_id: opt_id(commit_repo, "commit_repository_id").map_err(bad)?.and_then(RepoId::new),
        created_at: Timestamp(created.unwrap_or(0)),
        payload,
    })
}

async fn fetch_events<'e, E: sqlx::Executor<'e, Database = sqlx::MySql>>(
    ex: E,
    clause: &'static str,
    key: u64,
) -> Result<Vec<IssueEvent>, TimelineError> {
    let sql = format!("{EVENT_SELECT} WHERE {clause}");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(key).fetch_all(ex).await.map_err(se("issue_events"))?;
    rows.iter().map(event_from_row).collect()
}

impl EventStore for MysqlTimelineStore {
    fn append<'a>(&'a self, e: &'a NewEvent) -> impl Future<Output = Result<IssueEvent, TimelineError>> + Send + 'a {
        async move {
            let (actor, detail) = detail_from_payload(e).map_err(bad)?;
            let mut tx = self.pool.begin().await.map_err(se("transaction"))?;
            let sql = format!(
                "INSERT INTO issue_events (issue_id, actor_id, repository_id, event, commit_id, created_at, commit_repository_id) \
                 VALUES (?, ?, ?, ?, ?, {AT_MICROS}, ?)"
            );
            let res = sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(e.issue_id.0)
                .bind(actor.map(|u| u.0))
                .bind(e.repo_id.get())
                .bind(e.event.as_str())
                .bind(e.commit_id.as_deref())
                .bind(e.at.0)
                .bind(e.commit_repo_id.map(|r| r.get()))
                .execute(&mut *tx)
                .await
                .map_err(se("issue_events"))?;
            let event_id = res.last_insert_id();
            if let Some(d) = detail {
                sqlx::query(
                    "INSERT INTO issue_event_details (issue_event_id, label_id, label_name, label_color, label_text_color, \
                     milestone_id, milestone_title, subject_id, subject_type, title_was, title_is, deployment_id, \
                     deployment_status_id, ref, before_commit_oid, after_commit_oid, pull_request_review_state_was, message, \
                     pull_request_review_id, column_name, previous_column_name, card_id, lock_reason, state_reason, \
                     issue_type_id, issue_type_name, issue_type_color, prev_issue_type_id, prev_issue_type_name, \
                     prev_issue_type_color, repository_id, created_at, updated_at) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, \
                     UTC_TIMESTAMP(), UTC_TIMESTAMP())",
                )
                .bind(event_id)
                .bind(d.label_id)
                .bind(d.label_name)
                .bind(d.label_color)
                .bind(d.label_text_color)
                .bind(d.milestone_id)
                .bind(d.milestone_title)
                .bind(d.subject_id)
                .bind(d.subject_type)
                .bind(d.title_was)
                .bind(d.title_is)
                .bind(d.deployment_id)
                .bind(d.deployment_status_id)
                .bind(d.ref_name)
                .bind(d.before_commit_oid)
                .bind(d.after_commit_oid)
                .bind(d.review_state_was)
                .bind(d.message)
                .bind(d.pull_request_review_id)
                .bind(d.column_name)
                .bind(d.previous_column_name)
                .bind(d.card_id)
                .bind(d.lock_reason)
                .bind(d.state_reason)
                .bind(d.issue_type_id)
                .bind(d.issue_type_name)
                .bind(d.issue_type_color)
                .bind(d.prev_issue_type_id)
                .bind(d.prev_issue_type_name)
                .bind(d.prev_issue_type_color)
                .bind(e.repo_id.get())
                .execute(&mut *tx)
                .await
                .map_err(se("issue_event_details"))?;
            }
            let out = fetch_events(&mut *tx, "e.id = ?", event_id).await?.pop().ok_or(TimelineError::NotFound)?;
            tx.commit().await.map_err(se("transaction"))?;
            Ok(out)
        }
    }

    fn list_for_issue(&self, issue: IssueId) -> impl Future<Output = Result<Vec<IssueEvent>, TimelineError>> + Send + '_ {
        async move { fetch_events(&self.pool, "e.issue_id = ? ORDER BY e.id", issue.0).await }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_timeline::comment::{Classifier, HiddenBy};

    fn new_event(event: EventType, payload: EventPayload) -> NewEvent {
        NewEvent {
            issue_id: IssueId(1),
            repo_id: RepoId::new(2).unwrap(),
            actor_id: Some(UserId(3)),
            event,
            commit_id: None,
            commit_repo_id: None,
            at: Timestamp(0),
            payload,
        }
    }

    /// Writes then reads back through the pure mappings.
    fn round_trip(event: EventType, payload: EventPayload) -> (Option<UserId>, EventPayload) {
        let e = new_event(event, payload);
        let (actor, detail) = detail_from_payload(&e).unwrap();
        payload_from_detail(event, actor.map(|u| u.0 as i64), detail).unwrap()
    }

    #[test]
    fn payloads_round_trip() {
        use EventPayload as P;
        use EventType as E;
        let cases = vec![
            (E::Closed, P::None),
            (E::Closed, P::State { state_reason: Some("not_planned".into()) }),
            (E::Reopened, P::State { state_reason: None }),
            (E::Labeled, P::Label { label_id: Some(LabelId(4)), name: "bug".into(), color: "d73a4a".into(), text_color: None }),
            (E::Milestoned, P::Milestone { milestone_id: Some(MilestoneId(5)), title: "v1".into() }),
            (E::Renamed, P::Rename { from: "a".into(), to: "b".into() }),
            (E::ReviewRequested, P::ReviewRequest { reviewer: Reviewer::Team(TeamId(6)) }),
            (E::ReviewRequestRemoved, P::ReviewRequest { reviewer: Reviewer::User(UserId(7)) }),
            (
                E::ReviewDismissed,
                P::ReviewDismissed {
                    review_id: PullRequestReviewId(8),
                    state_was: "approved".into(),
                    message: Some("stale".into()),
                    dismissal_commit_id: Some("abc".into()),
                },
            ),
            (
                E::MovedColumnsInProject,
                P::ProjectCard {
                    card_id: ProjectCardId(9),
                    project_id: ProjectId(10),
                    column_name: "Done".into(),
                    previous_column_name: Some("To do".into()),
                },
            ),
            (
                E::IssueTypeChanged,
                P::IssueType {
                    issue_type: Some(IssueTypeRef { id: IssueTypeId(1), name: "Bug".into(), color: "red".into() }),
                    prev_issue_type: None,
                },
            ),
            (E::SubIssueAdded, P::SubjectIssue { issue: IssueId(11) }),
            (E::MarkedAsDuplicate, P::SubjectIssue { issue: IssueId(12) }),
            (E::Locked, P::Locked { lock_reason: Some("spam".into()) }),
            (E::HeadRefForcePushed, P::Ref { ref_name: Some("main".into()), before_commit_oid: Some("a".into()), after_commit_oid: Some("b".into()) }),
            (E::Deployed, P::Deployment { deployment_id: DeploymentId(13), deployment_status_id: Some(DeploymentStatusId(14)), ref_name: None }),
        ];
        for (ty, p) in cases {
            let (actor, back) = round_trip(ty, p.clone());
            assert_eq!(back, p, "{ty:?}");
            assert_eq!(actor, Some(UserId(3)), "{ty:?}");
        }
    }

    #[test]
    fn assignment_is_flipped_in_storage() {
        let e = new_event(EventType::Assigned, EventPayload::Assignment { assignee: UserId(20), assigner: Some(UserId(3)) });
        let (stored_actor, detail) = detail_from_payload(&e).unwrap();
        let d = detail.unwrap();
        assert_eq!(stored_actor, Some(UserId(20)), "actor_id holds the assignee");
        assert_eq!((d.subject_id, d.subject_type.as_deref()), (Some(3), Some("User")));
        let (actor, p) = payload_from_detail(EventType::Assigned, Some(20), Some(d)).unwrap();
        assert_eq!(actor, Some(UserId(3)));
        assert_eq!(p, EventPayload::Assignment { assignee: UserId(20), assigner: Some(UserId(3)) });
    }

    #[test]
    fn bad_details_are_errors() {
        let d = DetailRow { subject_id: Some(1), subject_type: Some("Repository".into()), ..Default::default() };
        assert!(payload_from_detail(EventType::SubIssueAdded, None, Some(d.clone())).is_err());
        assert!(payload_from_detail(EventType::ReviewRequested, None, Some(d)).is_err());
        let d = DetailRow { state_reason: Some(9), ..Default::default() };
        assert!(payload_from_detail(EventType::Closed, None, Some(d)).is_err());
        assert!(payload_from_detail(EventType::ReviewDismissed, None, Some(DetailRow::default())).is_err());
        let e = new_event(EventType::Closed, EventPayload::State { state_reason: Some("bogus".into()) });
        assert!(detail_from_payload(&e).is_err());
    }

    #[test]
    fn ref_is_truncated_on_write() {
        let long = "r".repeat(300);
        let e = new_event(EventType::HeadRefDeleted, EventPayload::Ref { ref_name: Some(long), before_commit_oid: None, after_commit_oid: None });
        let (_, d) = detail_from_payload(&e).unwrap();
        assert_eq!(d.unwrap().ref_name.unwrap().len(), 255);
    }

    #[test]
    fn comment_row_maps() {
        let c = comment_from_row(CommentRow {
            id: 1,
            issue_id: 2,
            repository_id: 3,
            user_id: None,
            created_at: Some(1_000_000),
            updated_at: None,
            compressed_body: Some(legacy::compress("hi").unwrap()),
            hidden: true,
            hidden_reason: Some(b"r".to_vec()),
            hidden_classifier: Some("spam".into()),
            hidden_by: Some(1),
        })
        .unwrap();
        assert_eq!(c.body, "hi");
        assert_eq!(c.user_id, None);
        assert_eq!(c.created_at, Timestamp(1_000_000));
        assert_eq!(c.updated_at, Timestamp(0));
        assert_eq!(c.minimized.classifier, Some(Classifier::Spam));
        assert_eq!(c.minimized.by, Some(HiddenBy::Maintainer));
    }

    #[test]
    fn editor_ghost_is_zero() {
        assert_eq!(editor_to_db(None), 0);
        assert_eq!(editor_from_db(0).unwrap(), None);
        assert_eq!(editor_from_db(5).unwrap(), Some(UserId(5)));
    }

    #[test]
    fn reactions_map_content() {
        let s = ReactionSubject::IssueComment(CommentId(1));
        let r = reaction_from_row(s, 1, 2, "tada", 5, false).unwrap();
        assert_eq!(r.emotion, Emotion::Hooray);
        assert!(reaction_from_row(s, 1, 2, "hooray", 5, false).is_err(), "labels are not stored values");
        assert_eq!(reaction_table(s).0, "issue_comment_reactions");
    }
}
