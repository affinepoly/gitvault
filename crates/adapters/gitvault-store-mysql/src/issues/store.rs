//! `gitvault_issues::IssueStore` over the legacy tables.
//!
//! # Storage mapping
//!
//! | Model | Legacy storage |
//! |---|---|
//! | `Issue` | `issues` row; `kind` from `pull_request_id` (NULL = issue); `title` varbinary; `body` zstd `compressed_body` (`legacy::compress`) |
//! | `Issue.state`, `.state_reason` | `issues.state` enum, `issues.state_reason` tinyint (`legacy::state_reason`); `closed_at` set on close, cleared on open |
//! | `Issue.locked` | `issues.locked_at IS NOT NULL` |
//! | `Issue.lock_reason` | `issue_event_details.lock_reason` of the last `locked` event (issue.rb:1765-1770); read only |
//! | `Issue.closed_by` | `actor_id` of the last `closed` event (state.rb:390-401); read only |
//! | `Issue.labels` | `issues_labels` rows, in id order |
//! | `Issue.assignees` | `assignments` rows (`assignee_type = 'User'`), in id order; `issues.assignee_id` kept equal to the first (assignment_dependency.rb:104-105) |
//! | `Issue.author` | `issues.user_id`; NULL (deleted user) reads as `UserId(0)` |
//! | issue/PR numbers | `repository_sequences` row (`RepositorySequence`, packages/repositories/app/models/repository/sequence.rb:17-19), `UPDATE ... number = LAST_INSERT_ID(number + 1) WHERE repository_id = ?` (substrate sequence.rb:225-256); shared with the pulls adapter |
//! | `Label` | `labels` row; `lowercase_name` = `name.to_lowercase()` (labelable.rb:163-168), `label_name` = `name` (label.rb:409-411); NULL color reads as `ededed` |
//! | `Milestone` | `milestones` row; number from `repository_milestones_sequences` (milestone.rb:321-331, 590-595); `due_on` midnight UTC; counts are live `COUNT`s over `issues`, and the denormalized `open_issue_count`/`closed_issue_count` are rewritten on every issue write that touches the milestone (issue.rb:2319-2327) |
//! | pins | `pinned_issues` row; `sort` = `legacy::next_pin_sort` (pin_dependency.rb:15); `pinned_by_id` = 0 (the port has no actor) |
//! | sub-issues | `sub_issues` (`source_issue_id` = parent, `target_issue_id` = child, `priority` from `legacy::next_sub_issue_priority`, `actor_id` = 0); `sub_issue_lists` `total`/`completed` for the parent and `height` up the ancestor chain |
//!
//! # Atomicity
//!
//! Every write is one transaction:
//!
//! * `create_issue`: the `repository_sequences` row is locked by the `UPDATE` (or the
//!   explicit number checked `FOR UPDATE`), then the issue, label and
//!   assignment rows and milestone counts are written. Unlike legacy (where
//!   `Sequence` uses its own connection) a rolled-back create returns its
//!   number; the port allows either.
//! * `allocate_number` increments the `repository_sequences` row; it is created
//!   with the repository (`create_sequence`, repository/sequence.rb:12-15), so a
//!   missing row is a storage error.
//! * `save_issue`/`delete_issue` lock the `issues` row `FOR UPDATE`.
//! * Label and milestone uniqueness: the colliding rows are read `FOR UPDATE`
//!   (next-key lock on the repository's index range). For labels the unique
//!   key `index_labels_on_repository_id_and_label_name` (case-insensitive
//!   collation) backs this up; a duplicate-key error becomes "has already been taken".
//! * `pin` locks the issue row and the repository's pins before counting.
//! * `add_sub_issue` locks both issue rows and the parent's lowest-priority
//!   sub-issue (`FOR UPDATE`, sub_issues_dependency.rb:275-282).

#![allow(clippy::manual_async_fn)] // explicit `Send` futures, as the ports require

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

use gitvault_core::StorageError;
use gitvault_issues::ids::{IssueId, IssueNumber, LabelId, MilestoneId, PullRequestId, RepoId, UserId};
use gitvault_issues::label::DEFAULT_COLOR;
use gitvault_issues::{
    default_labels, Issue, IssueError, IssueKind, IssueState, IssueStore, Label, LabelSpec, LockReason, Milestone,
    MilestoneSpec, MilestoneState, NewIssue, SubIssueGraph, PINNED_ISSUES_LIMIT,
};
use sqlx::mysql::MySqlRow;
use sqlx::{MySql, MySqlPool, Row, Transaction};

use crate::issues::legacy::{self, id};
use crate::issues::{bad_data, map_error, placeholders};

#[derive(Clone)]
pub struct MysqlIssueStore {
    pool: MySqlPool,
}

impl MysqlIssueStore {
    /// `pool` points at the `issues_pull_requests` keyspace.
    pub fn new(pool: MySqlPool) -> Self {
        Self { pool }
    }
}

type Tx<'a> = Transaction<'a, MySql>;

fn se(table: &'static str) -> impl Fn(sqlx::Error) -> IssueError {
    move |e| IssueError::Storage(map_error(&e, table))
}

fn bad(e: StorageError) -> IssueError {
    IssueError::Storage(e)
}

// ---------------------------------------------------------------------------
// Rows and pure mappings
// ---------------------------------------------------------------------------

/// The `issues` columns this adapter reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueRow {
    pub id: i64,
    pub repository_id: i64,
    pub number: Option<i64>,
    pub pull_request_id: Option<i64>,
    pub user_id: Option<i64>,
    pub title: Option<Vec<u8>>,
    pub compressed_body: Option<Vec<u8>>,
    pub state: Option<String>,
    pub state_reason: Option<i64>,
    pub locked: bool,
    /// `created_at`, `updated_at`, `closed_at` as unix seconds (UTC DATETIME).
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub closed_at: Option<i64>,
    pub issue_comments_count: Option<i64>,
}

/// What is derived from other tables for one issue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueExtras {
    pub labels: Vec<u64>,
    pub assignees: Vec<u64>,
    pub milestone: Option<i64>,
    /// Actor of the last `closed` event.
    pub closed_by: Option<i64>,
    /// `lock_reason` of the last `locked` event's detail.
    pub lock_reason: Option<String>,
}

/// Builds an `Issue`. A body column that is NULL is `None`; a lock reason is
/// only kept while locked; an unknown lock reason string is bad data.
pub fn issue_from_row(r: IssueRow, x: IssueExtras) -> Result<Issue, StorageError> {
    let repo = RepoId::new(id(r.repository_id, "issues.repository_id")?)
        .ok_or_else(|| bad_data("issues.repository_id is 0"))?;
    let state = legacy::issue_state(r.state.as_deref())?;
    let reason = r
        .state_reason
        .map(|v| u8::try_from(v).map_err(|_| bad_data(format!("issues.state_reason {v}"))))
        .transpose()?;
    let lock_reason = match (&x.lock_reason, r.locked) {
        (Some(s), true) => Some(LockReason::parse(s).ok_or_else(|| bad_data(format!("unknown lock_reason {s:?}")))?),
        _ => None,
    };
    let kind = match r.pull_request_id {
        Some(p) => IssueKind::PullRequest(PullRequestId(id(p, "issues.pull_request_id")?)),
        None => IssueKind::Issue,
    };
    Ok(Issue {
        id: IssueId(id(r.id, "issues.id")?),
        repo,
        number: IssueNumber(id(r.number.unwrap_or(0), "issues.number")?),
        kind,
        author: UserId(r.user_id.map(|u| id(u, "issues.user_id")).transpose()?.unwrap_or(0)),
        title: legacy::utf8(r.title.unwrap_or_default(), "issues.title")?,
        body: r.compressed_body.as_deref().map(legacy::decompress).transpose()?,
        state,
        state_reason: legacy::state_reason_from_db(reason)?,
        closed_by: x.closed_by.map(|u| id(u, "issue_events.actor_id").map(UserId)).transpose()?,
        locked: r.locked,
        lock_reason,
        labels: x.labels.into_iter().map(LabelId).collect(),
        assignees: x.assignees.into_iter().map(UserId).collect(),
        milestone: x.milestone.map(|m| id(m, "issues.milestone_id").map(MilestoneId)).transpose()?,
        created_at: r.created_at.unwrap_or(0),
        updated_at: r.updated_at.or(r.created_at).unwrap_or(0),
        closed_at: r.closed_at,
        comments: id(r.issue_comments_count.unwrap_or(0), "issues.issue_comments_count")?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelRow {
    pub id: i64,
    pub repository_id: Option<i64>,
    pub name: Vec<u8>,
    pub color: Option<String>,
    pub description: Option<Vec<u8>>,
}

pub fn label_from_row(r: LabelRow) -> Result<Label, StorageError> {
    let repo = r
        .repository_id
        .and_then(|v| u64::try_from(v).ok())
        .and_then(RepoId::new)
        .ok_or_else(|| bad_data(format!("label {} has no repository", r.id)))?;
    Ok(Label {
        id: LabelId(id(r.id, "labels.id")?),
        repo,
        name: legacy::utf8(r.name, "labels.name")?,
        color: r.color.unwrap_or_else(|| DEFAULT_COLOR.to_owned()),
        description: r.description.map(|d| legacy::utf8(d, "labels.description")).transpose()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MilestoneRow {
    pub id: i64,
    pub repository_id: i64,
    pub number: Option<i64>,
    pub title: Option<Vec<u8>>,
    pub description: Option<Vec<u8>>,
    pub state: Option<String>,
    /// `DATE_FORMAT(due_on, '%Y-%m-%d')`.
    pub due_on: Option<String>,
    pub created_by_id: i64,
    pub open: i64,
    pub closed: i64,
}

pub fn milestone_from_row(r: MilestoneRow) -> Result<Milestone, StorageError> {
    Ok(Milestone {
        id: MilestoneId(id(r.id, "milestones.id")?),
        repo: RepoId::new(id(r.repository_id, "milestones.repository_id")?)
            .ok_or_else(|| bad_data("milestones.repository_id is 0"))?,
        number: id(r.number.unwrap_or(0), "milestones.number")?,
        title: legacy::utf8(r.title.unwrap_or_default(), "milestones.title")?,
        description: r.description.map(|d| legacy::utf8(d, "milestones.description")).transpose()?,
        state: legacy::milestone_state(r.state.as_deref())?,
        due_on: r.due_on.as_deref().map(legacy::due_on_from_db).transpose()?,
        created_by: UserId(id(r.created_by_id, "milestones.created_by_id")?),
        open_issues: id(r.open, "count")?,
        closed_issues: id(r.closed, "count")?,
    })
}

/// Rows to delete and insert to turn `current` into `desired` (order of `desired` kept).
pub fn diff_ids(current: &[u64], desired: &[u64]) -> (Vec<u64>, Vec<u64>) {
    let cur: BTreeSet<u64> = current.iter().copied().collect();
    let want: BTreeSet<u64> = desired.iter().copied().collect();
    let remove = current.iter().copied().filter(|c| !want.contains(c)).collect();
    let add = desired.iter().copied().filter(|d| !cur.contains(d)).collect();
    (remove, add)
}

// ---------------------------------------------------------------------------
// SQL
// ---------------------------------------------------------------------------

const ISSUE_COLS: &str = "CAST(id AS SIGNED) AS id, CAST(repository_id AS SIGNED) AS repository_id, \
     CAST(number AS SIGNED) AS number, CAST(pull_request_id AS SIGNED) AS pull_request_id, \
     CAST(user_id AS SIGNED) AS user_id, title, compressed_body, CAST(state AS CHAR) AS state, \
     CAST(state_reason AS SIGNED) AS state_reason, CAST(locked_at IS NOT NULL AS SIGNED) AS locked, \
     CAST(milestone_id AS SIGNED) AS milestone_id, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) AS created_s, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', updated_at) AS updated_s, \
     TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', closed_at) AS closed_s, \
     CAST(issue_comments_count AS SIGNED) AS issue_comments_count";

fn issue_row(r: &MySqlRow) -> Result<(IssueRow, Option<i64>), sqlx::Error> {
    Ok((
        IssueRow {
            id: r.try_get("id")?,
            repository_id: r.try_get("repository_id")?,
            number: r.try_get("number")?,
            pull_request_id: r.try_get("pull_request_id")?,
            user_id: r.try_get("user_id")?,
            title: r.try_get("title")?,
            compressed_body: r.try_get("compressed_body")?,
            state: r.try_get("state")?,
            state_reason: r.try_get("state_reason")?,
            locked: r.try_get::<i64, _>("locked")? != 0,
            created_at: r.try_get("created_s")?,
            updated_at: r.try_get("updated_s")?,
            closed_at: r.try_get("closed_s")?,
            issue_comments_count: r.try_get("issue_comments_count")?,
        },
        r.try_get("milestone_id")?,
    ))
}

const LABEL_COLS: &str =
    "CAST(id AS SIGNED) AS id, CAST(repository_id AS SIGNED) AS repository_id, name, color, description";

fn label_row(r: &MySqlRow) -> Result<LabelRow, sqlx::Error> {
    Ok(LabelRow {
        id: r.try_get("id")?,
        repository_id: r.try_get("repository_id")?,
        name: r.try_get("name")?,
        color: r.try_get("color")?,
        description: r.try_get("description")?,
    })
}

const MILESTONE_COLS: &str = "CAST(m.id AS SIGNED) AS id, CAST(m.repository_id AS SIGNED) AS repository_id, \
     CAST(m.number AS SIGNED) AS number, m.title, m.description, m.state, \
     DATE_FORMAT(m.due_on, '%Y-%m-%d') AS due_on, CAST(m.created_by_id AS SIGNED) AS created_by_id, \
     (SELECT COUNT(*) FROM issues i WHERE i.milestone_id = m.id AND i.state = 'open') AS open_count, \
     (SELECT COUNT(*) FROM issues i WHERE i.milestone_id = m.id AND i.state = 'closed') AS closed_count";

fn milestone_row(r: &MySqlRow) -> Result<MilestoneRow, sqlx::Error> {
    Ok(MilestoneRow {
        id: r.try_get("id")?,
        repository_id: r.try_get("repository_id")?,
        number: r.try_get("number")?,
        title: r.try_get("title")?,
        description: r.try_get("description")?,
        state: r.try_get("state")?,
        due_on: r.try_get("due_on")?,
        created_by_id: r.try_get("created_by_id")?,
        open: r.try_get("open_count")?,
        closed: r.try_get("closed_count")?,
    })
}

/// Loads issues with their labels, assignees and event-derived fields.
async fn hydrate(conn: &mut sqlx::MySqlConnection, rows: Vec<MySqlRow>) -> Result<Vec<Issue>, IssueError> {
    let rows: Vec<(IssueRow, Option<i64>)> = rows.iter().map(issue_row).collect::<Result<_, _>>().map_err(se("issues"))?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<i64> = rows.iter().map(|(r, _)| r.id).collect();
    let ph = placeholders(ids.len());
    let mut extras: BTreeMap<i64, IssueExtras> = ids.iter().map(|i| (*i, IssueExtras::default())).collect();

    // Built from constants and placeholders only.
    let sql = format!(
        "SELECT CAST(issue_id AS SIGNED), CAST(label_id AS SIGNED) FROM issues_labels WHERE issue_id IN ({ph}) ORDER BY id"
    );
    let mut q = sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(sql));
    for i in &ids {
        q = q.bind(i);
    }
    for (issue, label) in q.fetch_all(&mut *conn).await.map_err(se("issues_labels"))? {
        if let Some(x) = extras.get_mut(&issue) {
            x.labels.push(id(label, "issues_labels.label_id").map_err(bad)?);
        }
    }

    let sql = format!(
        "SELECT CAST(issue_id AS SIGNED), CAST(assignee_id AS SIGNED) FROM assignments WHERE issue_id IN ({ph}) ORDER BY id"
    );
    let mut q = sqlx::query_as::<_, (i64, i64)>(sqlx::AssertSqlSafe(sql));
    for i in &ids {
        q = q.bind(i);
    }
    for (issue, user) in q.fetch_all(&mut *conn).await.map_err(se("assignments"))? {
        if let Some(x) = extras.get_mut(&issue) {
            x.assignees.push(id(user, "assignments.assignee_id").map_err(bad)?);
        }
    }

    // Last closed event per issue (state.rb:390-401).
    let sql = format!(
        "SELECT CAST(e.issue_id AS SIGNED), CAST(e.actor_id AS SIGNED) FROM issue_events e \
         WHERE e.id IN (SELECT MAX(id) FROM issue_events WHERE event = 'closed' AND issue_id IN ({ph}) GROUP BY issue_id)"
    );
    let mut q = sqlx::query_as::<_, (i64, Option<i64>)>(sqlx::AssertSqlSafe(sql));
    for i in &ids {
        q = q.bind(i);
    }
    for (issue, actor) in q.fetch_all(&mut *conn).await.map_err(se("issue_events"))? {
        if let Some(x) = extras.get_mut(&issue) {
            x.closed_by = actor;
        }
    }

    // Last locked event per issue (issue.rb:1765-1770).
    let sql = format!(
        "SELECT CAST(e.issue_id AS SIGNED), d.lock_reason FROM issue_events e \
         JOIN issue_event_details d ON d.issue_event_id = e.id \
         WHERE e.id IN (SELECT MAX(id) FROM issue_events WHERE event = 'locked' AND issue_id IN ({ph}) GROUP BY issue_id)"
    );
    let mut q = sqlx::query_as::<_, (i64, Option<String>)>(sqlx::AssertSqlSafe(sql));
    for i in &ids {
        q = q.bind(i);
    }
    for (issue, reason) in q.fetch_all(&mut *conn).await.map_err(se("issue_event_details"))? {
        if let Some(x) = extras.get_mut(&issue) {
            x.lock_reason = reason;
        }
    }

    rows.into_iter()
        .map(|(r, milestone)| {
            let mut x = extras.remove(&r.id).unwrap_or_default();
            x.milestone = milestone;
            issue_from_row(r, x).map_err(bad)
        })
        .collect()
}

async fn fetch_issues(
    conn: &mut sqlx::MySqlConnection,
    clause: &'static str,
    binds: &[u64],
) -> Result<Vec<Issue>, IssueError> {
    let sql = format!("SELECT {ISSUE_COLS} FROM issues WHERE {clause}");
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for b in binds {
        q = q.bind(*b);
    }
    let rows = q.fetch_all(&mut *conn).await.map_err(se("issues"))?;
    hydrate(conn, rows).await
}

/// `Sequence.next(repository)` through the extracted `RepositorySequence`
/// (packages/repositories/app/models/repository/sequence.rb:17-19;
/// packages/substrate/app/models/sequence.rb:148-167, 225-256). The row is
/// created with the repository; a missing row is a storage error.
async fn next_number(tx: &mut Tx<'_>, repo: RepoId) -> Result<IssueNumber, IssueError> {
    let res = sqlx::query(
        "UPDATE repository_sequences SET number = LAST_INSERT_ID(number + 1), updated_at = UTC_TIMESTAMP() \
         WHERE repository_id = ?",
    )
    .bind(repo.get())
    .execute(&mut **tx)
    .await
    .map_err(se("repository_sequences"))?;
    if res.rows_affected() != 1 {
        return Err(bad(bad_data(format!("no repository_sequences row for repository {}", repo.get()))));
    }
    Ok(IssueNumber(res.last_insert_id()))
}

/// `Sequence.set(repository, n) if n > Sequence.get(repository)` (issue.rb:3170;
/// sequence.rb:89-100, 240-256).
async fn raise_sequence(tx: &mut Tx<'_>, repo: RepoId, n: IssueNumber) -> Result<(), IssueError> {
    let cur: Option<i64> =
        sqlx::query_scalar("SELECT CAST(number AS SIGNED) FROM repository_sequences WHERE repository_id = ? FOR UPDATE")
            .bind(repo.get())
            .fetch_optional(&mut **tx)
            .await
            .map_err(se("repository_sequences"))?;
    let cur = cur.ok_or_else(|| bad(bad_data(format!("no repository_sequences row for repository {}", repo.get()))))?;
    if (n.0 as i64) > cur {
        sqlx::query(
            "UPDATE repository_sequences SET number = LAST_INSERT_ID(?), updated_at = UTC_TIMESTAMP() WHERE repository_id = ?",
        )
        .bind(n.0)
        .bind(repo.get())
        .execute(&mut **tx)
        .await
        .map_err(se("repository_sequences"))?;
    }
    Ok(())
}

/// Labels and milestone must belong to the repository (issue.rb:2338-2343).
async fn check_refs(tx: &mut Tx<'_>, repo: RepoId, labels: &[LabelId], milestone: Option<MilestoneId>) -> Result<(), IssueError> {
    let distinct: BTreeSet<u64> = labels.iter().map(|l| l.0).collect();
    if !distinct.is_empty() {
        let sql = format!(
            "SELECT COUNT(*) FROM labels WHERE repository_id = ? AND id IN ({})",
            placeholders(distinct.len())
        );
        let mut q = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql)).bind(repo.get());
        for l in &distinct {
            q = q.bind(*l);
        }
        let n = q.fetch_one(&mut **tx).await.map_err(se("labels"))?;
        if n as usize != distinct.len() {
            return Err(IssueError::invalid("labels", "must be valid"));
        }
    }
    if let Some(m) = milestone {
        let found: Option<i64> = sqlx::query_scalar("SELECT 1 FROM milestones WHERE id = ? AND repository_id = ?")
            .bind(m.0)
            .bind(repo.get())
            .fetch_optional(&mut **tx)
            .await
            .map_err(se("milestones"))?;
        if found.is_none() {
            return Err(IssueError::invalid("milestone", "must be valid"));
        }
    }
    Ok(())
}

/// Rewrites the denormalized counts (`update_milestone!`, issue.rb:2319-2327).
async fn refresh_milestone_counts(tx: &mut Tx<'_>, milestone: Option<u64>) -> Result<(), IssueError> {
    let Some(m) = milestone else { return Ok(()) };
    sqlx::query(
        "UPDATE milestones SET \
         open_issue_count = (SELECT COUNT(*) FROM issues WHERE milestone_id = ? AND state = 'open'), \
         closed_issue_count = (SELECT COUNT(*) FROM issues WHERE milestone_id = ? AND state = 'closed') \
         WHERE id = ?",
    )
    .bind(m)
    .bind(m)
    .bind(m)
    .execute(&mut **tx)
    .await
    .map_err(se("milestones"))?;
    Ok(())
}

async fn insert_labels(tx: &mut Tx<'_>, issue: u64, repo: RepoId, labels: &[u64]) -> Result<(), IssueError> {
    for l in labels {
        sqlx::query("INSERT INTO issues_labels (issue_id, label_id, repository_id) VALUES (?, ?, ?)")
            .bind(issue)
            .bind(*l)
            .bind(repo.get())
            .execute(&mut **tx)
            .await
            .map_err(se("issues_labels"))?;
    }
    Ok(())
}

async fn insert_assignees(tx: &mut Tx<'_>, issue: u64, repo: RepoId, users: &[u64]) -> Result<(), IssueError> {
    for u in users {
        sqlx::query(
            "INSERT INTO assignments (assignee_id, assignee_type, issue_id, created_at, updated_at, repository_id) \
             VALUES (?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP(), ?)",
        )
        .bind(*u)
        .bind(legacy::ASSIGNEE_TYPE_USER)
        .bind(issue)
        .bind(repo.get())
        .execute(&mut **tx)
        .await
        .map_err(se("assignments"))?;
    }
    Ok(())
}

async fn ids_of(tx: &mut Tx<'_>, sql: &'static str, key: u64, table: &'static str) -> Result<Vec<u64>, IssueError> {
    let v: Vec<i64> = sqlx::query_scalar(sql).bind(key).fetch_all(&mut **tx).await.map_err(se(table))?;
    v.into_iter().map(|x| id(x, table).map_err(bad)).collect()
}

/// Locks an issue row; `(repository_id, is_pr, milestone_id)`.
async fn lock_issue(tx: &mut Tx<'_>, issue: IssueId) -> Result<(RepoId, bool, Option<u64>), IssueError> {
    let row: Option<(i64, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT CAST(repository_id AS SIGNED), CAST(pull_request_id AS SIGNED), CAST(milestone_id AS SIGNED) \
         FROM issues WHERE id = ? FOR UPDATE",
    )
    .bind(issue.0)
    .fetch_optional(&mut **tx)
    .await
    .map_err(se("issues"))?;
    let (repo, pr, m) = row.ok_or(IssueError::NotFound)?;
    let repo = RepoId::new(id(repo, "issues.repository_id").map_err(bad)?).ok_or_else(|| bad(bad_data("repo 0")))?;
    Ok((repo, pr.is_some(), m.map(|m| id(m, "issues.milestone_id")).transpose().map_err(bad)?))
}

async fn load_graph(conn: &mut sqlx::MySqlConnection) -> Result<SubIssueGraph, IssueError> {
    let edges: Vec<(i64, i64)> =
        sqlx::query_as("SELECT CAST(source_issue_id AS SIGNED), CAST(target_issue_id AS SIGNED) FROM sub_issues")
            .fetch_all(&mut *conn)
            .await
            .map_err(se("sub_issues"))?;
    let edges = edges
        .into_iter()
        .map(|(p, c)| Ok((IssueId(id(p, "sub_issues.source_issue_id")?), IssueId(id(c, "sub_issues.target_issue_id")?))))
        .collect::<Result<Vec<_>, StorageError>>()
        .map_err(bad)?;
    Ok(SubIssueGraph::from_edges(edges))
}

/// Rewrites `sub_issue_lists` for `parent` (total, completed, height) and the
/// heights of its ancestors (sub_issue.rb:351-397).
async fn refresh_lists(tx: &mut Tx<'_>, parent: IssueId) -> Result<(), IssueError> {
    let graph = load_graph(&mut *tx).await?;
    let (total, completed): (i64, Option<i64>) = sqlx::query_as(
        "SELECT COUNT(*), CAST(SUM(i.state = 'closed') AS SIGNED) FROM sub_issues s \
         JOIN issues i ON i.id = s.target_issue_id WHERE s.source_issue_id = ?",
    )
    .bind(parent.0)
    .fetch_one(&mut **tx)
    .await
    .map_err(se("sub_issues"))?;
    let repo: Option<i64> = sqlx::query_scalar("SELECT CAST(repository_id AS SIGNED) FROM issues WHERE id = ?")
        .bind(parent.0)
        .fetch_optional(&mut **tx)
        .await
        .map_err(se("issues"))?;
    if let Some(repo) = repo {
        sqlx::query(
            "INSERT INTO sub_issue_lists (issue_id, repository_id, total, completed, created_at, updated_at, height) \
             VALUES (?, ?, ?, ?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6), ?) \
             ON DUPLICATE KEY UPDATE total = VALUES(total), completed = VALUES(completed), \
             height = VALUES(height), updated_at = VALUES(updated_at)",
        )
        .bind(parent.0)
        .bind(repo)
        .bind(total)
        .bind(completed.unwrap_or(0))
        .bind(graph.height(parent) as u64)
        .execute(&mut **tx)
        .await
        .map_err(se("sub_issue_lists"))?;
    }
    let mut node = graph.parent(parent);
    let mut guard = 0;
    while let Some(n) = node {
        sqlx::query("UPDATE sub_issue_lists SET height = ?, updated_at = UTC_TIMESTAMP(6) WHERE issue_id = ?")
            .bind(graph.height(n) as u64)
            .bind(n.0)
            .execute(&mut **tx)
            .await
            .map_err(se("sub_issue_lists"))?;
        guard += 1;
        if guard > gitvault_issues::MAXIMUM_HEIGHT * 2 {
            break;
        }
        node = graph.parent(n);
    }
    Ok(())
}

async fn label_taken(tx: &mut Tx<'_>, repo: RepoId, name: &str, except: Option<LabelId>) -> Result<bool, IssueError> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT CAST(id AS SIGNED) FROM labels WHERE repository_id = ? AND lowercase_name = ? FOR UPDATE",
    )
    .bind(repo.get())
    .bind(name.to_lowercase().into_bytes())
    .fetch_all(&mut **tx)
    .await
    .map_err(se("labels"))?;
    Ok(ids.iter().any(|i| Some(*i as u64) != except.map(|l| l.0)))
}

fn taken_on_conflict(table: &'static str, field: &'static str) -> impl Fn(sqlx::Error) -> IssueError {
    move |e| match map_error(&e, table) {
        StorageError::Conflict { .. } => IssueError::invalid(field, "has already been taken"),
        other => IssueError::Storage(other),
    }
}

async fn insert_label(tx: &mut Tx<'_>, repo: RepoId, spec: LabelSpec) -> Result<Label, IssueError> {
    let spec = spec.normalize_and_validate(true)?;
    if label_taken(tx, repo, &spec.name, None).await? {
        return Err(IssueError::invalid("name", "has already been taken"));
    }
    let color = spec.color.unwrap_or_default();
    let res = sqlx::query(
        "INSERT INTO labels (name, color, repository_id, created_at, updated_at, lowercase_name, description, label_name) \
         VALUES (?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP(), ?, ?, ?)",
    )
    .bind(spec.name.as_bytes())
    .bind(&color)
    .bind(repo.get())
    .bind(spec.name.to_lowercase().into_bytes())
    .bind(spec.description.as_ref().map(|d| d.as_bytes()))
    .bind(&spec.name)
    .execute(&mut **tx)
    .await
    .map_err(taken_on_conflict("labels", "name"))?;
    Ok(Label { id: LabelId(res.last_insert_id()), repo, name: spec.name, color, description: spec.description })
}

async fn fetch_milestone(conn: &mut sqlx::MySqlConnection, clause: &'static str, binds: &[u64]) -> Result<Vec<Milestone>, IssueError> {
    let sql = format!("SELECT {MILESTONE_COLS} FROM milestones m WHERE {clause}");
    let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
    for b in binds {
        q = q.bind(*b);
    }
    let rows = q.fetch_all(&mut *conn).await.map_err(se("milestones"))?;
    rows.iter()
        .map(|r| milestone_row(r).map_err(se("milestones")).and_then(|m| milestone_from_row(m).map_err(bad)))
        .collect()
}

async fn milestone_title_taken(tx: &mut Tx<'_>, repo: RepoId, title: &str, except: Option<MilestoneId>) -> Result<bool, IssueError> {
    let ids: Vec<i64> =
        sqlx::query_scalar("SELECT CAST(id AS SIGNED) FROM milestones WHERE repository_id = ? AND title = ? FOR UPDATE")
            .bind(repo.get())
            .bind(title.as_bytes())
            .fetch_all(&mut **tx)
            .await
            .map_err(se("milestones"))?;
    Ok(ids.iter().any(|i| Some(*i as u64) != except.map(|m| m.0)))
}

// ---------------------------------------------------------------------------
// Port
// ---------------------------------------------------------------------------

impl MysqlIssueStore {
    async fn begin(&self) -> Result<Tx<'static>, IssueError> {
        self.pool.begin().await.map_err(se("transaction"))
    }

    async fn commit(tx: Tx<'_>) -> Result<(), IssueError> {
        tx.commit().await.map_err(se("transaction"))
    }

    async fn create_issue_impl(&self, new: NewIssue, limit: usize) -> Result<Issue, IssueError> {
        new.validate(limit)?;
        let mut tx = self.begin().await?;
        check_refs(&mut tx, new.repo, &new.labels, new.milestone).await?;
        let number = match new.number {
            Some(n) if n.0 > 0 => {
                let taken: Option<i64> =
                    sqlx::query_scalar("SELECT 1 FROM issues WHERE repository_id = ? AND number = ? LIMIT 1 FOR UPDATE")
                        .bind(new.repo.get())
                        .bind(n.0)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(se("issues"))?;
                if taken.is_none() {
                    raise_sequence(&mut tx, new.repo, n).await?;
                    n
                } else {
                    next_number(&mut tx, new.repo).await?
                }
            }
            _ => next_number(&mut tx, new.repo).await?,
        };
        let mut issue = Issue {
            id: IssueId(0),
            repo: new.repo,
            number,
            kind: new.kind,
            author: new.author,
            title: new.title,
            body: new.body,
            state: IssueState::Open,
            state_reason: None,
            closed_by: None,
            locked: false,
            lock_reason: None,
            labels: Vec::new(),
            assignees: Vec::new(),
            milestone: new.milestone,
            created_at: 0,
            updated_at: 0,
            closed_at: None,
            comments: 0,
        };
        issue.set_labels(new.labels)?;
        issue.set_assignees(new.assignees, limit)?;
        let pr = match issue.kind {
            IssueKind::PullRequest(p) => Some(p.0),
            IssueKind::Issue => None,
        };
        let body = issue.body.as_deref().map(legacy::compress).transpose().map_err(bad)?;
        let res = sqlx::query(
            "INSERT INTO issues (repository_id, user_id, issue_comments_count, number, title, state, created_at, \
             updated_at, pull_request_id, milestone_id, assignee_id, compressed_body) \
             VALUES (?, ?, 0, ?, ?, 'open', UTC_TIMESTAMP(), UTC_TIMESTAMP(), ?, ?, ?, ?)",
        )
        .bind(issue.repo.get())
        .bind(issue.author.0)
        .bind(issue.number.0)
        .bind(issue.title.as_bytes())
        .bind(pr)
        .bind(issue.milestone.map(|m| m.0))
        .bind(issue.assignees.first().map(|u| u.0))
        .bind(body)
        .execute(&mut *tx)
        .await
        .map_err(se("issues"))?;
        issue.id = IssueId(res.last_insert_id());
        let labels: Vec<u64> = issue.labels.iter().map(|l| l.0).collect();
        let users: Vec<u64> = issue.assignees.iter().map(|u| u.0).collect();
        insert_labels(&mut tx, issue.id.0, issue.repo, &labels).await?;
        insert_assignees(&mut tx, issue.id.0, issue.repo, &users).await?;
        refresh_milestone_counts(&mut tx, issue.milestone.map(|m| m.0)).await?;
        let created: Option<i64> =
            sqlx::query_scalar("SELECT TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', created_at) FROM issues WHERE id = ?")
                .bind(issue.id.0)
                .fetch_one(&mut *tx)
                .await
                .map_err(se("issues"))?;
        issue.created_at = created.unwrap_or(0);
        issue.updated_at = issue.created_at;
        Self::commit(tx).await?;
        Ok(issue)
    }

    async fn save_issue_impl(&self, issue: &Issue) -> Result<(), IssueError> {
        let mut tx = self.begin().await?;
        let row: Option<(i64, Option<i64>, Option<String>)> = sqlx::query_as(
            "SELECT CAST(repository_id AS SIGNED), CAST(number AS SIGNED), CAST(state AS CHAR) FROM issues WHERE id = ? FOR UPDATE",
        )
        .bind(issue.id.0)
        .fetch_optional(&mut *tx)
        .await
        .map_err(se("issues"))?;
        let (repo, number, _) = row.ok_or(IssueError::NotFound)?;
        if repo as u64 != issue.repo.get() || number.unwrap_or(0) as u64 != issue.number.0 {
            return Err(IssueError::invalid("number", "is invalid"));
        }
        check_refs(&mut tx, issue.repo, &issue.labels, issue.milestone).await?;
        let old_milestone: Option<i64> = sqlx::query_scalar("SELECT CAST(milestone_id AS SIGNED) FROM issues WHERE id = ?")
            .bind(issue.id.0)
            .fetch_one(&mut *tx)
            .await
            .map_err(se("issues"))?;
        let body = issue.body.as_deref().map(legacy::compress).transpose().map_err(bad)?;
        sqlx::query(
            "UPDATE issues SET title = ?, compressed_body = ?, \
             closed_at = CASE WHEN ? = 'closed' THEN IF(state = 'closed', closed_at, UTC_TIMESTAMP()) ELSE NULL END, \
             state = ?, state_reason = ?, \
             locked_at = IF(?, COALESCE(locked_at, UTC_TIMESTAMP(6)), NULL), \
             milestone_id = ?, assignee_id = ?, updated_at = UTC_TIMESTAMP() WHERE id = ?",
        )
        .bind(issue.title.as_bytes())
        .bind(body)
        .bind(issue.state.as_str())
        .bind(issue.state.as_str())
        .bind(legacy::state_reason_to_db(issue.state_reason))
        .bind(issue.locked)
        .bind(issue.milestone.map(|m| m.0))
        .bind(issue.assignees.first().map(|u| u.0))
        .bind(issue.id.0)
        .execute(&mut *tx)
        .await
        .map_err(se("issues"))?;

        let cur = ids_of(&mut tx, "SELECT CAST(label_id AS SIGNED) FROM issues_labels WHERE issue_id = ? ORDER BY id FOR UPDATE", issue.id.0, "issues_labels").await?;
        let want: Vec<u64> = issue.labels.iter().map(|l| l.0).collect();
        let (remove, add) = diff_ids(&cur, &want);
        for l in remove {
            sqlx::query("DELETE FROM issues_labels WHERE issue_id = ? AND label_id = ?")
                .bind(issue.id.0)
                .bind(l)
                .execute(&mut *tx)
                .await
                .map_err(se("issues_labels"))?;
        }
        insert_labels(&mut tx, issue.id.0, issue.repo, &add).await?;

        let cur = ids_of(&mut tx, "SELECT CAST(assignee_id AS SIGNED) FROM assignments WHERE issue_id = ? ORDER BY id FOR UPDATE", issue.id.0, "assignments").await?;
        let want: Vec<u64> = issue.assignees.iter().map(|u| u.0).collect();
        let (remove, add) = diff_ids(&cur, &want);
        for u in remove {
            sqlx::query("DELETE FROM assignments WHERE issue_id = ? AND assignee_id = ?")
                .bind(issue.id.0)
                .bind(u)
                .execute(&mut *tx)
                .await
                .map_err(se("assignments"))?;
        }
        insert_assignees(&mut tx, issue.id.0, issue.repo, &add).await?;

        let old = old_milestone.map(|m| m as u64);
        let new = issue.milestone.map(|m| m.0);
        refresh_milestone_counts(&mut tx, old).await?;
        if new != old {
            refresh_milestone_counts(&mut tx, new).await?;
        }
        // A state change moves the parent's completed count.
        let parent: Option<i64> = sqlx::query_scalar("SELECT CAST(source_issue_id AS SIGNED) FROM sub_issues WHERE target_issue_id = ? LIMIT 1")
            .bind(issue.id.0)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("sub_issues"))?;
        if let Some(p) = parent {
            refresh_lists(&mut tx, IssueId(p as u64)).await?;
        }
        Self::commit(tx).await
    }

    async fn delete_issue_impl(&self, issue: IssueId) -> Result<(), IssueError> {
        let mut tx = self.begin().await?;
        let (_, is_pr, milestone) = lock_issue(&mut tx, issue).await?;
        if is_pr {
            return Err(IssueError::invalid("base", "pull requests cannot be deleted"));
        }
        let parent: Option<i64> = sqlx::query_scalar("SELECT CAST(source_issue_id AS SIGNED) FROM sub_issues WHERE target_issue_id = ? LIMIT 1")
            .bind(issue.0)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("sub_issues"))?;
        for (sql, table) in [
            ("DELETE FROM issues_labels WHERE issue_id = ?", "issues_labels"),
            ("DELETE FROM assignments WHERE issue_id = ?", "assignments"),
            ("DELETE FROM pinned_issues WHERE issue_id = ?", "pinned_issues"),
            ("DELETE FROM sub_issues WHERE target_issue_id = ?", "sub_issues"),
            ("DELETE FROM sub_issues WHERE source_issue_id = ?", "sub_issues"),
            ("DELETE FROM sub_issue_lists WHERE issue_id = ?", "sub_issue_lists"),
            ("DELETE FROM issues WHERE id = ?", "issues"),
        ] {
            sqlx::query(sql).bind(issue.0).execute(&mut *tx).await.map_err(se(table))?;
        }
        refresh_milestone_counts(&mut tx, milestone).await?;
        if let Some(p) = parent {
            refresh_lists(&mut tx, IssueId(p as u64)).await?;
        }
        Self::commit(tx).await
    }

    async fn update_label_impl(&self, label: LabelId, spec: LabelSpec) -> Result<Label, IssueError> {
        let mut tx = self.begin().await?;
        let sql = format!("SELECT {LABEL_COLS} FROM labels WHERE id = ? FOR UPDATE");
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(label.0)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("labels"))?
            .ok_or(IssueError::NotFound)?;
        let old = label_from_row(label_row(&row).map_err(se("labels"))?).map_err(bad)?;
        let spec = spec.normalize_and_validate(false)?;
        // Uniqueness only when the name changed (labelable.rb:190).
        if spec.name != old.name && label_taken(&mut tx, old.repo, &spec.name, Some(label)).await? {
            return Err(IssueError::invalid("name", "has already been taken"));
        }
        let color = spec.color.unwrap_or_default();
        sqlx::query(
            "UPDATE labels SET name = ?, lowercase_name = ?, label_name = ?, color = ?, description = ?, \
             updated_at = UTC_TIMESTAMP() WHERE id = ?",
        )
        .bind(spec.name.as_bytes())
        .bind(spec.name.to_lowercase().into_bytes())
        .bind(&spec.name)
        .bind(&color)
        .bind(spec.description.as_ref().map(|d| d.as_bytes()))
        .bind(label.0)
        .execute(&mut *tx)
        .await
        .map_err(taken_on_conflict("labels", "name"))?;
        Self::commit(tx).await?;
        Ok(Label { name: spec.name, color, description: spec.description, ..old })
    }

    async fn create_milestone_impl(&self, repo: RepoId, spec: MilestoneSpec, by: UserId) -> Result<Milestone, IssueError> {
        spec.validate()?;
        let mut tx = self.begin().await?;
        if milestone_title_taken(&mut tx, repo, &spec.title, None).await? {
            return Err(IssueError::invalid("title", "has already been taken"));
        }
        sqlx::query(
            "INSERT INTO repository_milestones_sequences (repository_id, number, created_at, updated_at) \
             VALUES (?, 0, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6)) ON DUPLICATE KEY UPDATE id = id",
        )
        .bind(repo.get())
        .execute(&mut *tx)
        .await
        .map_err(se("repository_milestones_sequences"))?;
        let res = sqlx::query(
            "UPDATE repository_milestones_sequences SET number = LAST_INSERT_ID(number + 1), \
             updated_at = UTC_TIMESTAMP(6) WHERE repository_id = ?",
        )
        .bind(repo.get())
        .execute(&mut *tx)
        .await
        .map_err(se("repository_milestones_sequences"))?;
        let number = res.last_insert_id();
        let state = spec.state.unwrap_or(MilestoneState::Open);
        let res = sqlx::query(
            "INSERT INTO milestones (title, description, due_on, created_by_id, repository_id, created_at, updated_at, \
             state, number, open_issue_count, closed_issue_count, closed_at) \
             VALUES (?, ?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP(), ?, ?, 0, 0, IF(? = 'closed', UTC_TIMESTAMP(), NULL))",
        )
        .bind(spec.title.as_bytes())
        .bind(spec.description.as_ref().map(|d| d.as_bytes()))
        .bind(spec.due_on.map(legacy::due_on_to_db))
        .bind(by.0)
        .bind(repo.get())
        .bind(state.as_str())
        .bind(number)
        .bind(state.as_str())
        .execute(&mut *tx)
        .await
        .map_err(se("milestones"))?;
        Self::commit(tx).await?;
        Ok(Milestone {
            id: MilestoneId(res.last_insert_id()),
            repo,
            number,
            title: spec.title,
            description: spec.description,
            state,
            due_on: spec.due_on,
            created_by: by,
            open_issues: 0,
            closed_issues: 0,
        })
    }

    async fn update_milestone_impl(&self, m: MilestoneId, spec: MilestoneSpec) -> Result<Milestone, IssueError> {
        let mut tx = self.begin().await?;
        let old = fetch_milestone(&mut tx, "m.id = ? FOR UPDATE", &[m.0]).await?.pop().ok_or(IssueError::NotFound)?;
        spec.validate()?;
        if milestone_title_taken(&mut tx, old.repo, &spec.title, Some(m)).await? {
            return Err(IssueError::invalid("title", "has already been taken"));
        }
        let state = spec.state.unwrap_or(old.state);
        sqlx::query(
            "UPDATE milestones SET title = ?, description = ?, due_on = ?, \
             closed_at = CASE WHEN ? = 'closed' THEN IF(state = 'closed', closed_at, UTC_TIMESTAMP()) ELSE NULL END, \
             state = ?, updated_at = UTC_TIMESTAMP() WHERE id = ?",
        )
        .bind(spec.title.as_bytes())
        .bind(spec.description.as_ref().map(|d| d.as_bytes()))
        .bind(spec.due_on.map(legacy::due_on_to_db))
        .bind(state.as_str())
        .bind(state.as_str())
        .bind(m.0)
        .execute(&mut *tx)
        .await
        .map_err(se("milestones"))?;
        Self::commit(tx).await?;
        Ok(Milestone { title: spec.title, description: spec.description, state, due_on: spec.due_on, ..old })
    }

    async fn pin_impl(&self, issue: IssueId) -> Result<bool, IssueError> {
        let mut tx = self.begin().await?;
        let (repo, is_pr, _) = lock_issue(&mut tx, issue).await?;
        if is_pr {
            return Err(IssueError::invalid("issue", "pull requests cannot be pinned"));
        }
        let pins: Vec<(i64, String)> =
            sqlx::query_as("SELECT CAST(issue_id AS SIGNED), sort FROM pinned_issues WHERE repository_id = ? FOR UPDATE")
                .bind(repo.get())
                .fetch_all(&mut *tx)
                .await
                .map_err(se("pinned_issues"))?;
        let elsewhere: Option<i64> = sqlx::query_scalar("SELECT 1 FROM pinned_issues WHERE issue_id = ? LIMIT 1")
            .bind(issue.0)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("pinned_issues"))?;
        if elsewhere.is_some() || pins.len() >= PINNED_ISSUES_LIMIT {
            return Ok(false);
        }
        let sort = legacy::next_pin_sort(pins.iter().map(|(_, s)| s.as_str()));
        sqlx::query(
            "INSERT INTO pinned_issues (repository_id, issue_id, pinned_by_id, sort, created_at, updated_at) \
             VALUES (?, ?, 0, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .bind(repo.get())
        .bind(issue.0)
        .bind(sort)
        .execute(&mut *tx)
        .await
        .map_err(se("pinned_issues"))?;
        Self::commit(tx).await?;
        Ok(true)
    }

    async fn add_sub_issue_impl(&self, parent: IssueId, child: IssueId) -> Result<(), IssueError> {
        let mut tx = self.begin().await?;
        // Lock in id order to avoid deadlocks between concurrent adds.
        let (first, second) = if parent.0 <= child.0 { (parent, child) } else { (child, parent) };
        let a = lock_issue(&mut tx, first).await?;
        let b = if first == second { a } else { lock_issue(&mut tx, second).await? };
        let ((p_repo, p_pr, _), (_, c_pr, _)) = if first == parent { (a, b) } else { (b, a) };
        let min: Option<u64> = sqlx::query_scalar(
            "SELECT priority FROM sub_issues WHERE source_issue_id = ? ORDER BY priority ASC LIMIT 1 FOR UPDATE",
        )
        .bind(parent.0)
        .fetch_optional(&mut *tx)
        .await
        .map_err(se("sub_issues"))?;
        let graph = load_graph(&mut tx).await?;
        graph.check_add(parent, child, p_pr, c_pr)?;
        let priority = legacy::next_sub_issue_priority(min).map_err(bad)?;
        sqlx::query(
            "INSERT INTO sub_issues (source_issue_id, source_repository_id, target_issue_id, priority, actor_id, \
             created_at, updated_at) VALUES (?, ?, ?, ?, 0, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))",
        )
        .bind(parent.0)
        .bind(p_repo.get())
        .bind(child.0)
        .bind(priority)
        .execute(&mut *tx)
        .await
        .map_err(se("sub_issues"))?;
        refresh_lists(&mut tx, parent).await?;
        Self::commit(tx).await
    }

    async fn remove_sub_issue_impl(&self, parent: IssueId, child: IssueId) -> Result<bool, IssueError> {
        let mut tx = self.begin().await?;
        let res = sqlx::query("DELETE FROM sub_issues WHERE source_issue_id = ? AND target_issue_id = ?")
            .bind(parent.0)
            .bind(child.0)
            .execute(&mut *tx)
            .await
            .map_err(se("sub_issues"))?;
        if res.rows_affected() == 0 {
            return Ok(false);
        }
        refresh_lists(&mut tx, parent).await?;
        Self::commit(tx).await?;
        Ok(true)
    }
}

impl IssueStore for MysqlIssueStore {
    fn allocate_number<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<IssueNumber, IssueError>> + Send + 'a {
        async move {
            let mut tx = self.begin().await?;
            let n = next_number(&mut tx, repo).await?;
            Self::commit(tx).await?;
            Ok(n)
        }
    }

    fn current_number<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<u64, IssueError>> + Send + 'a {
        async move {
            let n: Option<i64> = sqlx::query_scalar(
                "SELECT CAST(number AS SIGNED) FROM repository_sequences WHERE repository_id = ? LIMIT 1",
            )
            .bind(repo.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(se("repository_sequences"))?;
            id(n.unwrap_or(0), "repository_sequences.number").map_err(bad)
        }
    }

    fn create_issue<'a>(&'a self, new: NewIssue, assignee_limit: usize) -> impl Future<Output = Result<Issue, IssueError>> + Send + 'a {
        self.create_issue_impl(new, assignee_limit)
    }

    fn issue<'a>(&'a self, repo: RepoId, number: IssueNumber) -> impl Future<Output = Result<Option<Issue>, IssueError>> + Send + 'a {
        async move {
            let mut conn = self.pool.acquire().await.map_err(se("issues"))?;
            let mut v = fetch_issues(&mut conn, "repository_id = ? AND number = ? ORDER BY id LIMIT 1", &[repo.get(), number.0]).await?;
            Ok(v.pop())
        }
    }

    fn issue_by_id<'a>(&'a self, issue: IssueId) -> impl Future<Output = Result<Option<Issue>, IssueError>> + Send + 'a {
        async move {
            let mut conn = self.pool.acquire().await.map_err(se("issues"))?;
            Ok(fetch_issues(&mut conn, "id = ?", &[issue.0]).await?.pop())
        }
    }

    fn save_issue<'a>(&'a self, issue: &'a Issue) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        self.save_issue_impl(issue)
    }

    fn update_comment_count<'a>(&'a self, id: IssueId, count: u64) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        async move {
            let mut conn = self.pool.acquire().await.map_err(se("issues"))?;
            let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM issues WHERE id = ?")
                .bind(id.0)
                .fetch_optional(&mut *conn)
                .await
                .map_err(se("issues"))?;
            if exists.is_none() {
                return Err(IssueError::NotFound);
            }
            // `update_attribute`: timestamps move only when the value does.
            sqlx::query(
                "UPDATE issues SET issue_comments_count = ?, updated_at = UTC_TIMESTAMP() \
                 WHERE id = ? AND NOT (issue_comments_count <=> ?)",
            )
            .bind(count)
            .bind(id.0)
            .bind(count)
            .execute(&mut *conn)
            .await
            .map_err(se("issues"))?;
            Ok(())
        }
    }

    fn list_issues<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Issue>, IssueError>> + Send + 'a {
        async move {
            let mut conn = self.pool.acquire().await.map_err(se("issues"))?;
            fetch_issues(&mut conn, "repository_id = ? ORDER BY number, id", &[repo.get()]).await
        }
    }

    fn open_issue_count<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<u64, IssueError>> + Send + 'a {
        async move {
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM issues WHERE repository_id = ? AND state = 'open'")
                .bind(repo.get())
                .fetch_one(&self.pool)
                .await
                .map_err(se("issues"))?;
            Ok(u64::try_from(n).unwrap_or(0))
        }
    }

    fn delete_issue<'a>(&'a self, issue: IssueId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        self.delete_issue_impl(issue)
    }

    fn create_label<'a>(&'a self, repo: RepoId, spec: LabelSpec) -> impl Future<Output = Result<Label, IssueError>> + Send + 'a {
        async move {
            let mut tx = self.begin().await?;
            let l = insert_label(&mut tx, repo, spec).await?;
            Self::commit(tx).await?;
            Ok(l)
        }
    }

    fn update_label<'a>(&'a self, label: LabelId, spec: LabelSpec) -> impl Future<Output = Result<Label, IssueError>> + Send + 'a {
        self.update_label_impl(label, spec)
    }

    fn delete_label<'a>(&'a self, label: LabelId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        async move {
            let mut tx = self.begin().await?;
            sqlx::query("DELETE FROM issues_labels WHERE label_id = ?")
                .bind(label.0)
                .execute(&mut *tx)
                .await
                .map_err(se("issues_labels"))?;
            let res = sqlx::query("DELETE FROM labels WHERE id = ?")
                .bind(label.0)
                .execute(&mut *tx)
                .await
                .map_err(se("labels"))?;
            if res.rows_affected() == 0 {
                return Err(IssueError::NotFound);
            }
            Self::commit(tx).await
        }
    }

    fn label_by_name<'a>(&'a self, repo: RepoId, name: &'a str) -> impl Future<Output = Result<Option<Label>, IssueError>> + Send + 'a {
        async move {
            let sql = format!("SELECT {LABEL_COLS} FROM labels WHERE repository_id = ? AND lowercase_name = ? ORDER BY id LIMIT 1");
            let row = sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(repo.get())
                .bind(name.to_lowercase().into_bytes())
                .fetch_optional(&self.pool)
                .await
                .map_err(se("labels"))?;
            row.map(|r| label_row(&r).map_err(se("labels")).and_then(|l| label_from_row(l).map_err(bad))).transpose()
        }
    }

    fn list_labels<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Label>, IssueError>> + Send + 'a {
        async move {
            let sql = format!("SELECT {LABEL_COLS} FROM labels WHERE repository_id = ? ORDER BY lowercase_name, id");
            let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(repo.get())
                .fetch_all(&self.pool)
                .await
                .map_err(se("labels"))?;
            rows.iter().map(|r| label_row(r).map_err(se("labels")).and_then(|l| label_from_row(l).map_err(bad))).collect()
        }
    }

    fn create_default_labels<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Label>, IssueError>> + Send + 'a {
        async move {
            let mut tx = self.begin().await?;
            let mut out = Vec::new();
            for spec in default_labels() {
                if !label_taken(&mut tx, repo, &spec.name, None).await? {
                    out.push(insert_label(&mut tx, repo, spec).await?);
                }
            }
            Self::commit(tx).await?;
            Ok(out)
        }
    }

    fn create_milestone<'a>(&'a self, repo: RepoId, spec: MilestoneSpec, by: UserId) -> impl Future<Output = Result<Milestone, IssueError>> + Send + 'a {
        self.create_milestone_impl(repo, spec, by)
    }

    fn update_milestone<'a>(&'a self, m: MilestoneId, spec: MilestoneSpec) -> impl Future<Output = Result<Milestone, IssueError>> + Send + 'a {
        self.update_milestone_impl(m, spec)
    }

    fn delete_milestone<'a>(&'a self, m: MilestoneId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        async move {
            let mut tx = self.begin().await?;
            // `NullifyMilestoneIdReferencesJob`, done inline.
            sqlx::query("UPDATE issues SET milestone_id = NULL WHERE milestone_id = ?")
                .bind(m.0)
                .execute(&mut *tx)
                .await
                .map_err(se("issues"))?;
            let res = sqlx::query("DELETE FROM milestones WHERE id = ?")
                .bind(m.0)
                .execute(&mut *tx)
                .await
                .map_err(se("milestones"))?;
            if res.rows_affected() == 0 {
                return Err(IssueError::NotFound);
            }
            Self::commit(tx).await
        }
    }

    fn milestone<'a>(&'a self, repo: RepoId, number: u64) -> impl Future<Output = Result<Option<Milestone>, IssueError>> + Send + 'a {
        async move {
            let mut conn = self.pool.acquire().await.map_err(se("milestones"))?;
            Ok(fetch_milestone(&mut conn, "m.repository_id = ? AND m.number = ? ORDER BY m.id LIMIT 1", &[repo.get(), number]).await?.pop())
        }
    }

    fn list_milestones<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<Milestone>, IssueError>> + Send + 'a {
        async move {
            let mut conn = self.pool.acquire().await.map_err(se("milestones"))?;
            fetch_milestone(&mut conn, "m.repository_id = ? ORDER BY m.number, m.id", &[repo.get()]).await
        }
    }

    fn pin<'a>(&'a self, issue: IssueId) -> impl Future<Output = Result<bool, IssueError>> + Send + 'a {
        self.pin_impl(issue)
    }

    fn unpin<'a>(&'a self, issue: IssueId) -> impl Future<Output = Result<bool, IssueError>> + Send + 'a {
        async move {
            let res = sqlx::query("DELETE FROM pinned_issues WHERE issue_id = ?")
                .bind(issue.0)
                .execute(&self.pool)
                .await
                .map_err(se("pinned_issues"))?;
            Ok(res.rows_affected() > 0)
        }
    }

    fn pinned<'a>(&'a self, repo: RepoId) -> impl Future<Output = Result<Vec<IssueId>, IssueError>> + Send + 'a {
        async move {
            // `order("sort ASC")` (repository/pinned_issues_dependency.rb:17); id breaks ties.
            let v: Vec<i64> =
                sqlx::query_scalar("SELECT CAST(issue_id AS SIGNED) FROM pinned_issues WHERE repository_id = ? ORDER BY sort, id")
                    .bind(repo.get())
                    .fetch_all(&self.pool)
                    .await
                    .map_err(se("pinned_issues"))?;
            v.into_iter().map(|i| id(i, "pinned_issues.issue_id").map(IssueId).map_err(bad)).collect()
        }
    }

    fn add_sub_issue<'a>(&'a self, parent: IssueId, child: IssueId) -> impl Future<Output = Result<(), IssueError>> + Send + 'a {
        self.add_sub_issue_impl(parent, child)
    }

    fn remove_sub_issue<'a>(&'a self, parent: IssueId, child: IssueId) -> impl Future<Output = Result<bool, IssueError>> + Send + 'a {
        self.remove_sub_issue_impl(parent, child)
    }

    fn sub_issue_graph<'a>(&'a self) -> impl Future<Output = Result<SubIssueGraph, IssueError>> + Send + 'a {
        async move {
            let mut conn = self.pool.acquire().await.map_err(se("sub_issues"))?;
            load_graph(&mut conn).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_issues::{MilestoneState, StateReason};

    fn row() -> IssueRow {
        IssueRow {
            id: 7,
            repository_id: 3,
            number: Some(12),
            pull_request_id: None,
            user_id: Some(5),
            title: Some(b"Bug".to_vec()),
            compressed_body: Some(legacy::compress("body").unwrap()),
            state: Some("closed".into()),
            state_reason: Some(1),
            locked: true,
            created_at: Some(100),
            updated_at: Some(200),
            closed_at: Some(150),
            issue_comments_count: Some(3),
        }
    }

    #[test]
    fn issue_row_maps_all_fields() {
        let x = IssueExtras {
            labels: vec![1, 2],
            assignees: vec![9],
            milestone: Some(4),
            closed_by: Some(5),
            lock_reason: Some("too heated".into()),
        };
        let i = issue_from_row(row(), x).unwrap();
        assert_eq!(i.id, IssueId(7));
        assert_eq!(i.repo, RepoId::new(3).unwrap());
        assert_eq!(i.number, IssueNumber(12));
        assert_eq!(i.kind, IssueKind::Issue);
        assert_eq!(i.title, "Bug");
        assert_eq!(i.body.as_deref(), Some("body"));
        assert_eq!(i.state, IssueState::Closed);
        assert_eq!(i.state_reason, Some(StateReason::NotPlanned));
        assert_eq!(i.closed_by, Some(UserId(5)));
        assert_eq!(i.lock_reason, Some(LockReason::TooHeated));
        assert_eq!(i.labels, vec![LabelId(1), LabelId(2)]);
        assert_eq!(i.assignees, vec![UserId(9)]);
        assert_eq!(i.milestone, Some(MilestoneId(4)));
        assert_eq!((i.created_at, i.updated_at, i.closed_at, i.comments), (100, 200, Some(150), 3));
    }

    #[test]
    fn issue_row_edge_cases() {
        let mut r = row();
        r.pull_request_id = Some(99);
        r.user_id = None;
        r.compressed_body = None;
        r.locked = false;
        let i = issue_from_row(r, IssueExtras { lock_reason: Some("spam".into()), ..Default::default() }).unwrap();
        assert_eq!(i.kind, IssueKind::PullRequest(PullRequestId(99)));
        assert_eq!(i.author, UserId(0));
        assert_eq!(i.body, None);
        assert_eq!(i.lock_reason, None, "reason only while locked");

        let mut r = row();
        r.state_reason = Some(7);
        assert!(issue_from_row(r, IssueExtras::default()).is_err());
        let mut r = row();
        r.state = Some("merged".into());
        assert!(issue_from_row(r, IssueExtras::default()).is_err());
        let r = row();
        assert!(issue_from_row(r, IssueExtras { lock_reason: Some("bored".into()), ..Default::default() }).is_err());
        let mut r = row();
        r.title = Some(vec![0xff]);
        assert!(issue_from_row(r, IssueExtras::default()).is_err());
    }

    #[test]
    fn label_row_defaults_color() {
        let l = label_from_row(LabelRow {
            id: 1,
            repository_id: Some(2),
            name: b"bug".to_vec(),
            color: None,
            description: Some(b"d".to_vec()),
        })
        .unwrap();
        assert_eq!(l.color, "ededed");
        assert_eq!(l.description.as_deref(), Some("d"));
        assert!(label_from_row(LabelRow { id: 1, repository_id: None, name: vec![], color: None, description: None }).is_err());
    }

    #[test]
    fn milestone_row_maps() {
        let m = milestone_from_row(MilestoneRow {
            id: 1,
            repository_id: 2,
            number: Some(3),
            title: Some(b"v1".to_vec()),
            description: None,
            state: Some("closed".into()),
            due_on: Some("2030-01-31".into()),
            created_by_id: 4,
            open: 5,
            closed: 6,
        })
        .unwrap();
        assert_eq!(m.number, 3);
        assert_eq!(m.state, MilestoneState::Closed);
        assert_eq!(m.due_on.unwrap().day, 31);
        assert_eq!((m.open_issues, m.closed_issues), (5, 6));
    }

    #[test]
    fn diff_keeps_desired_order() {
        assert_eq!(diff_ids(&[1, 2, 3], &[3, 4, 1, 5]), (vec![2], vec![4, 5]));
        assert_eq!(diff_ids(&[], &[]), (vec![], vec![]));
    }
}
