//! Runtime-selected stores of the mounted crates (see
//! `gitvault_api::stores` for the core ones): each type is the in-memory or
//! the MySQL adapter of one port, picked by [`crate::Full::with_persistence`].
//!
//! The delegating impls below are mechanical: every port method forwards to
//! the selected variant.

use std::sync::Arc;

use gitvault_api_timeline::memory::MemCommentStore;
use gitvault_api_timeline::CommentDeletion;
use gitvault_issues::ids::{IssueId, IssueNumber, LabelId, MilestoneId, RepoId, UserId};
use gitvault_issues::{Issue, IssueError, IssueStore, Label, LabelSpec, MemIssueStore, Milestone, MilestoneSpec, NewIssue, SubIssueGraph};
use gitvault_store_mysql::issues::{MysqlIssueStore, MysqlTimelineStore};
use gitvault_timeline::error::TimelineError;
use gitvault_timeline::ids::CommentId;
use gitvault_timeline::memory::{MemEvents, MemReactions};

/// Issues, labels, milestones, assignees and sub-issues.
///
/// # Note
/// One per application, behind an `Arc`: the in-memory variant's size does
/// not matter, so it is not boxed.
#[allow(clippy::large_enum_variant)]
pub enum AnyIssues {
    Memory(MemIssueStore),
    Mysql(MysqlIssueStore),
}

impl Default for AnyIssues {
    fn default() -> Self {
        Self::Memory(MemIssueStore::new())
    }
}

/// Issue comments.
pub enum AnyComments {
    Memory(MemCommentStore),
    Mysql(Arc<MysqlTimelineStore>),
}

/// Reactions on issues and comments.
pub enum AnyReactions {
    Memory(MemReactions),
    Mysql(Arc<MysqlTimelineStore>),
}

/// Issue events.
pub enum AnyEvents {
    Memory(MemEvents),
    Mysql(Arc<MysqlTimelineStore>),
}

impl CommentDeletion for AnyComments {
    async fn delete(&self, id: CommentId) -> Result<(), TimelineError> {
        match self {
            Self::Memory(s) => s.delete(id).await,
            Self::Mysql(s) => s.delete_comment(id).await,
        }
    }
}

impl IssueStore for AnyIssues {
    async fn allocate_number(&self, repo: RepoId) -> Result<IssueNumber, IssueError> {
        match self {
            Self::Memory(s) => s.allocate_number(repo).await,
            Self::Mysql(s) => s.allocate_number(repo).await,
        }
    }
    async fn current_number(&self, repo: RepoId) -> Result<u64, IssueError> {
        match self {
            Self::Memory(s) => s.current_number(repo).await,
            Self::Mysql(s) => s.current_number(repo).await,
        }
    }
    async fn create_issue(&self, new: NewIssue, assignee_limit: usize) -> Result<Issue, IssueError> {
        match self {
            Self::Memory(s) => s.create_issue(new, assignee_limit).await,
            Self::Mysql(s) => s.create_issue(new, assignee_limit).await,
        }
    }
    async fn issue(&self, repo: RepoId, number: IssueNumber) -> Result<Option<Issue>, IssueError> {
        match self {
            Self::Memory(s) => s.issue(repo, number).await,
            Self::Mysql(s) => s.issue(repo, number).await,
        }
    }
    async fn issue_by_id(&self, id: IssueId) -> Result<Option<Issue>, IssueError> {
        match self {
            Self::Memory(s) => s.issue_by_id(id).await,
            Self::Mysql(s) => s.issue_by_id(id).await,
        }
    }
    async fn save_issue<'a>(&'a self, issue: &'a Issue) -> Result<(), IssueError> {
        match self {
            Self::Memory(s) => s.save_issue(issue).await,
            Self::Mysql(s) => s.save_issue(issue).await,
        }
    }
    async fn update_comment_count(&self, id: IssueId, count: u64) -> Result<(), IssueError> {
        match self {
            Self::Memory(s) => s.update_comment_count(id, count).await,
            Self::Mysql(s) => s.update_comment_count(id, count).await,
        }
    }
    async fn list_issues(&self, repo: RepoId) -> Result<Vec<Issue>, IssueError> {
        match self {
            Self::Memory(s) => s.list_issues(repo).await,
            Self::Mysql(s) => s.list_issues(repo).await,
        }
    }
    async fn open_issue_count(&self, repo: RepoId) -> Result<u64, IssueError> {
        match self {
            Self::Memory(s) => s.open_issue_count(repo).await,
            Self::Mysql(s) => s.open_issue_count(repo).await,
        }
    }
    async fn delete_issue(&self, id: IssueId) -> Result<(), IssueError> {
        match self {
            Self::Memory(s) => s.delete_issue(id).await,
            Self::Mysql(s) => s.delete_issue(id).await,
        }
    }
    async fn create_label(&self, repo: RepoId, spec: LabelSpec) -> Result<Label, IssueError> {
        match self {
            Self::Memory(s) => s.create_label(repo, spec).await,
            Self::Mysql(s) => s.create_label(repo, spec).await,
        }
    }
    async fn update_label(&self, id: LabelId, spec: LabelSpec) -> Result<Label, IssueError> {
        match self {
            Self::Memory(s) => s.update_label(id, spec).await,
            Self::Mysql(s) => s.update_label(id, spec).await,
        }
    }
    async fn delete_label(&self, id: LabelId) -> Result<(), IssueError> {
        match self {
            Self::Memory(s) => s.delete_label(id).await,
            Self::Mysql(s) => s.delete_label(id).await,
        }
    }
    async fn label_by_name<'a>(&'a self, repo: RepoId, name: &'a str) -> Result<Option<Label>, IssueError> {
        match self {
            Self::Memory(s) => s.label_by_name(repo, name).await,
            Self::Mysql(s) => s.label_by_name(repo, name).await,
        }
    }
    async fn list_labels(&self, repo: RepoId) -> Result<Vec<Label>, IssueError> {
        match self {
            Self::Memory(s) => s.list_labels(repo).await,
            Self::Mysql(s) => s.list_labels(repo).await,
        }
    }
    async fn create_default_labels(&self, repo: RepoId) -> Result<Vec<Label>, IssueError> {
        match self {
            Self::Memory(s) => s.create_default_labels(repo).await,
            Self::Mysql(s) => s.create_default_labels(repo).await,
        }
    }
    async fn create_milestone(&self, repo: RepoId, spec: MilestoneSpec, by: UserId) -> Result<Milestone, IssueError> {
        match self {
            Self::Memory(s) => s.create_milestone(repo, spec, by).await,
            Self::Mysql(s) => s.create_milestone(repo, spec, by).await,
        }
    }
    async fn update_milestone(&self, id: MilestoneId, spec: MilestoneSpec) -> Result<Milestone, IssueError> {
        match self {
            Self::Memory(s) => s.update_milestone(id, spec).await,
            Self::Mysql(s) => s.update_milestone(id, spec).await,
        }
    }
    async fn delete_milestone(&self, id: MilestoneId) -> Result<(), IssueError> {
        match self {
            Self::Memory(s) => s.delete_milestone(id).await,
            Self::Mysql(s) => s.delete_milestone(id).await,
        }
    }
    async fn milestone(&self, repo: RepoId, number: u64) -> Result<Option<Milestone>, IssueError> {
        match self {
            Self::Memory(s) => s.milestone(repo, number).await,
            Self::Mysql(s) => s.milestone(repo, number).await,
        }
    }
    async fn list_milestones(&self, repo: RepoId) -> Result<Vec<Milestone>, IssueError> {
        match self {
            Self::Memory(s) => s.list_milestones(repo).await,
            Self::Mysql(s) => s.list_milestones(repo).await,
        }
    }
    async fn pin(&self, issue: IssueId) -> Result<bool, IssueError> {
        match self {
            Self::Memory(s) => s.pin(issue).await,
            Self::Mysql(s) => s.pin(issue).await,
        }
    }
    async fn unpin(&self, issue: IssueId) -> Result<bool, IssueError> {
        match self {
            Self::Memory(s) => s.unpin(issue).await,
            Self::Mysql(s) => s.unpin(issue).await,
        }
    }
    async fn pinned(&self, repo: RepoId) -> Result<Vec<IssueId>, IssueError> {
        match self {
            Self::Memory(s) => s.pinned(repo).await,
            Self::Mysql(s) => s.pinned(repo).await,
        }
    }
    async fn add_sub_issue(&self, parent: IssueId, child: IssueId) -> Result<(), IssueError> {
        match self {
            Self::Memory(s) => s.add_sub_issue(parent, child).await,
            Self::Mysql(s) => s.add_sub_issue(parent, child).await,
        }
    }
    async fn remove_sub_issue(&self, parent: IssueId, child: IssueId) -> Result<bool, IssueError> {
        match self {
            Self::Memory(s) => s.remove_sub_issue(parent, child).await,
            Self::Mysql(s) => s.remove_sub_issue(parent, child).await,
        }
    }
    async fn sub_issue_graph(&self) -> Result<SubIssueGraph, IssueError> {
        match self {
            Self::Memory(s) => s.sub_issue_graph().await,
            Self::Mysql(s) => s.sub_issue_graph().await,
        }
    }
}

/// The timeline ports, whose id types are the timeline crate's own.
mod timeline {
    use gitvault_timeline::comment::{CommentEdit, IssueComment, Minimized, NewComment};
    use gitvault_timeline::error::TimelineError;
    use gitvault_timeline::event::{IssueEvent, NewEvent};
    use gitvault_timeline::ids::{CommentId, IssueId, Timestamp, UserId};
    use gitvault_timeline::ports::{CommentStore, EventStore, ReactionStore};
    use gitvault_timeline::reaction::{Emotion, ReactStatus, Reaction, ReactionSubject};

    use super::{AnyComments, AnyEvents, AnyReactions};

    impl CommentStore for AnyComments {
        async fn insert<'a>(&'a self, c: &'a NewComment) -> Result<IssueComment, TimelineError> {
            match self {
                Self::Memory(s) => s.insert(c).await,
                Self::Mysql(s) => s.insert(c).await,
            }
        }
        async fn get(&self, id: CommentId) -> Result<IssueComment, TimelineError> {
            match self {
                Self::Memory(s) => s.get(id).await,
                Self::Mysql(s) => s.get(id).await,
            }
        }
        async fn list_for_issue(&self, issue: IssueId) -> Result<Vec<IssueComment>, TimelineError> {
            match self {
                Self::Memory(s) => s.list_for_issue(issue).await,
                Self::Mysql(s) => CommentStore::list_for_issue(&**s, issue).await,
            }
        }
        async fn update_body<'a>(&'a self, id: CommentId, body: &'a str, editor: Option<UserId>, now: Timestamp,) -> Result<IssueComment, TimelineError> {
            match self {
                Self::Memory(s) => s.update_body(id, body, editor, now).await,
                Self::Mysql(s) => s.update_body(id, body, editor, now).await,
            }
        }
        async fn edits(&self, id: CommentId) -> Result<Vec<CommentEdit>, TimelineError> {
            match self {
                Self::Memory(s) => s.edits(id).await,
                Self::Mysql(s) => s.edits(id).await,
            }
        }
        async fn set_minimized(&self, id: CommentId, m: Minimized) -> Result<(), TimelineError> {
            match self {
                Self::Memory(s) => s.set_minimized(id, m).await,
                Self::Mysql(s) => s.set_minimized(id, m).await,
            }
        }
    }

    impl ReactionStore for AnyReactions {
        async fn react(&self, subject: ReactionSubject, user: UserId, emotion: Emotion, now: Timestamp,) -> Result<(Reaction, ReactStatus), TimelineError> {
            match self {
                Self::Memory(s) => s.react(subject, user, emotion, now).await,
                Self::Mysql(s) => s.react(subject, user, emotion, now).await,
            }
        }
        async fn unreact(&self, subject: ReactionSubject, user: UserId, emotion: Emotion,) -> Result<ReactStatus, TimelineError> {
            match self {
                Self::Memory(s) => s.unreact(subject, user, emotion).await,
                Self::Mysql(s) => s.unreact(subject, user, emotion).await,
            }
        }
        async fn list(&self, subject: ReactionSubject) -> Result<Vec<Reaction>, TimelineError> {
            match self {
                Self::Memory(s) => s.list(subject).await,
                Self::Mysql(s) => s.list(subject).await,
            }
        }
    }

    impl EventStore for AnyEvents {
        async fn append<'a>(&'a self, e: &'a NewEvent) -> Result<IssueEvent, TimelineError> {
            match self {
                Self::Memory(s) => s.append(e).await,
                Self::Mysql(s) => s.append(e).await,
            }
        }
        async fn list_for_issue(&self, issue: IssueId) -> Result<Vec<IssueEvent>, TimelineError> {
            match self {
                Self::Memory(s) => s.list_for_issue(issue).await,
                Self::Mysql(s) => EventStore::list_for_issue(&**s, issue).await,
            }
        }
    }
}

// ------------------------------------------------------- branch protections

/// Classic branch protections: the API's records and the core rule
/// engine's view of them.
///
/// # Note
/// On MySQL the rule engine reads the records through
/// `ProtectionRecord::to_core`, as in memory, so both backends enforce the
/// same rules.
pub enum AnyProtections {
    Memory(gitvault_api_protection::memory::MemProtectionStore),
    Mysql(gitvault_store_mysql::protection_rows::MysqlProtectionRows),
}

impl Default for AnyProtections {
    fn default() -> Self {
        Self::Memory(Default::default())
    }
}

mod protections {

    use gitvault_api_protection::model::{ActorSet, Level, ProtectionRecord, StatusCheck};
    use gitvault_api_protection::ProtectionWriter;
    use gitvault_core::ids::RepoId;
    use gitvault_core::ports::ProtectionStore;
    use gitvault_core::protection::BranchProtection;
    use gitvault_core::StorageError;
    use gitvault_store_mysql::protection_rows::{Actors, ProtectionRow};

    use super::AnyProtections;

    impl AnyProtections {
        /// Every protection of a repository, from synchronous code.
        ///
        /// # Parameters:
        /// - `repo`: the repository.
        ///
        /// # Returns
        /// Ok() and the records in id order on success, Err() otherwise.
        ///
        /// # Errors
        /// When the store fails, or cannot be waited for (no multi-threaded
        /// runtime).
        pub fn records_now(&self, repo: RepoId) -> Result<Vec<ProtectionRecord>, StorageError> {
            match self {
                Self::Memory(m) => Ok(m.all().into_iter().filter(|r| r.repo == repo).collect()),
                Self::Mysql(_) => gitvault_api::stores::wait_now(ProtectionWriter::list(self, repo))
                    .unwrap_or_else(|| Err(StorageError::Other("protection store did not answer".into()))),
            }
        }
    }

    /// Converts between the API record and the MySQL row (legacy levels
    /// are integers: 0 off, 1 non_admins, 2 everyone).
    struct RowCodec;

    impl RowCodec {
        fn level_int(l: Level) -> i32 {
            match l {
                Level::Off => 0,
                Level::NonAdmins => 1,
                Level::Everyone => 2,
            }
        }

        fn level(v: i32) -> Result<Level, StorageError> {
            match v {
                0 => Ok(Level::Off),
                1 => Ok(Level::NonAdmins),
                2 => Ok(Level::Everyone),
                other => Err(StorageError::Other(format!("protected_branches: unknown enforcement level {other}"))),
            }
        }

        fn actors(a: &ActorSet) -> Actors {
            Actors { users: a.users.clone(), teams: a.teams.clone(), apps: a.apps.clone() }
        }

        fn actor_set(a: Actors) -> ActorSet {
            ActorSet { users: a.users, teams: a.teams, apps: a.apps }
        }

        fn to_row(r: &ProtectionRecord) -> ProtectionRow {
            ProtectionRow {
                id: r.id,
                repository_id: r.repo.get(),
                name: r.name.clone(),
                creator_id: r.creator_id,
                created_at: r.created_at,
                updated_at: r.updated_at,
                required_status_checks_enforcement_level: RowCodec::level_int(r.required_status_checks_level),
                strict_required_status_checks_policy: r.strict,
                status_checks: r.status_checks.iter().map(|c| (c.context.clone(), c.app_id)).collect(),
                pull_request_reviews_enforcement_level: RowCodec::level_int(r.pull_request_reviews_level),
                dismiss_stale_reviews_on_push: r.dismiss_stale_reviews_on_push,
                require_code_owner_review: r.require_code_owner_review,
                required_approving_review_count: r.required_approving_review_count,
                require_last_push_approval: r.require_last_push_approval,
                ignore_approvals_from_contributors: r.ignore_approvals_from_contributors,
                authorized_dismissal_actors_only: r.authorized_dismissal_actors_only,
                dismissal_actors: RowCodec::actors(&r.dismissal_actors),
                pull_request_allowances: RowCodec::actors(&r.pull_request_allowances),
                force_push_allowances: RowCodec::actors(&r.force_push_allowances),
                signature_requirement_enforcement_level: RowCodec::level_int(r.signature_level),
                linear_history_requirement_enforcement_level: RowCodec::level_int(r.linear_history_level),
                block_force_pushes_enforcement_level: RowCodec::level_int(r.block_force_pushes_level),
                block_deletions_enforcement_level: RowCodec::level_int(r.block_deletions_level),
                merge_queue_enforcement_level: RowCodec::level_int(r.merge_queue_level),
                required_deployments_enforcement_level: RowCodec::level_int(r.required_deployments_level),
                required_deployment_environments: r.required_deployment_environments.clone(),
                required_review_thread_resolution_enforcement_level: RowCodec::level_int(r.review_thread_resolution_level),
                lock_branch_enforcement_level: RowCodec::level_int(r.lock_branch_level),
                lock_allows_fetch_and_merge: r.lock_allows_fetch_and_merge,
                create_protected: r.create_protected,
                admin_enforced: r.admin_enforced,
                authorized_actors_only: r.authorized_actors_only,
                authorized: RowCodec::actors(&r.authorized),
            }
        }

        fn from_row(r: ProtectionRow) -> Result<ProtectionRecord, StorageError> {
            let repo = RepoId::new(r.repository_id)
                .ok_or_else(|| StorageError::Other("protected_branches.repository_id is 0".into()))?;
            let mut rec = ProtectionRecord::new(repo, r.name, r.creator_id);
            rec.id = r.id;
            rec.created_at = r.created_at;
            rec.updated_at = r.updated_at;
            rec.required_status_checks_level = RowCodec::level(r.required_status_checks_enforcement_level)?;
            rec.strict = r.strict_required_status_checks_policy;
            rec.status_checks = r.status_checks.into_iter().map(|(context, app_id)| StatusCheck { context, app_id }).collect();
            rec.pull_request_reviews_level = RowCodec::level(r.pull_request_reviews_enforcement_level)?;
            rec.dismiss_stale_reviews_on_push = r.dismiss_stale_reviews_on_push;
            rec.require_code_owner_review = r.require_code_owner_review;
            rec.required_approving_review_count = r.required_approving_review_count;
            rec.require_last_push_approval = r.require_last_push_approval;
            rec.ignore_approvals_from_contributors = r.ignore_approvals_from_contributors;
            rec.authorized_dismissal_actors_only = r.authorized_dismissal_actors_only;
            rec.dismissal_actors = RowCodec::actor_set(r.dismissal_actors);
            rec.pull_request_allowances = RowCodec::actor_set(r.pull_request_allowances);
            rec.force_push_allowances = RowCodec::actor_set(r.force_push_allowances);
            rec.signature_level = RowCodec::level(r.signature_requirement_enforcement_level)?;
            rec.linear_history_level = RowCodec::level(r.linear_history_requirement_enforcement_level)?;
            rec.block_force_pushes_level = RowCodec::level(r.block_force_pushes_enforcement_level)?;
            rec.block_deletions_level = RowCodec::level(r.block_deletions_enforcement_level)?;
            rec.merge_queue_level = RowCodec::level(r.merge_queue_enforcement_level)?;
            rec.required_deployments_level = RowCodec::level(r.required_deployments_enforcement_level)?;
            rec.required_deployment_environments = r.required_deployment_environments;
            rec.review_thread_resolution_level = RowCodec::level(r.required_review_thread_resolution_enforcement_level)?;
            rec.lock_branch_level = RowCodec::level(r.lock_branch_enforcement_level)?;
            rec.lock_allows_fetch_and_merge = r.lock_allows_fetch_and_merge;
            rec.create_protected = r.create_protected;
            rec.admin_enforced = r.admin_enforced;
            rec.authorized_actors_only = r.authorized_actors_only;
            rec.authorized = RowCodec::actor_set(r.authorized);
            Ok(rec)
        }
    }

    impl ProtectionWriter for AnyProtections {
        async fn list(&self, repo: RepoId) -> Result<Vec<ProtectionRecord>, StorageError> {
            match self {
                Self::Memory(m) => m.list(repo).await,
                Self::Mysql(m) => m.list(repo.get()).await?.into_iter().map(RowCodec::from_row).collect(),
            }
        }

        async fn save(&self, rec: ProtectionRecord) -> Result<ProtectionRecord, StorageError> {
            match self {
                Self::Memory(m) => m.save(rec).await,
                Self::Mysql(m) => RowCodec::from_row(m.save(RowCodec::to_row(&rec)).await?),
            }
        }

        async fn delete(&self, repo: RepoId, id: u64) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.delete(repo, id).await,
                Self::Mysql(m) => m.delete(repo.get(), id).await,
            }
        }
    }

    /// The rule engine's view: the records' `to_core`, the same on both
    /// backends.
    impl ProtectionStore for AnyProtections {
        async fn protections(&self, repo: RepoId) -> Result<Vec<BranchProtection>, StorageError> {
            match self {
                Self::Memory(m) => m.protections(repo).await,
                Self::Mysql(_) => {
                    Ok(ProtectionWriter::list(self, repo).await?.iter().map(ProtectionRecord::to_core).collect())
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_record_survives_the_row_conversion() {
            let mut rec = ProtectionRecord::new(RepoId::new(4).unwrap(), "main", 2);
            rec.id = 9;
            rec.pull_request_reviews_level = Level::NonAdmins;
            rec.status_checks = vec![StatusCheck { context: "ci".into(), app_id: Some(3) }];
            rec.authorized = ActorSet { users: vec![1], teams: vec![2], apps: vec![3] };
            rec.required_deployment_environments = vec!["prod".into()];
            assert_eq!(RowCodec::from_row(RowCodec::to_row(&rec)).unwrap(), rec);
            assert!(RowCodec::level(3).is_err());
        }
    }
}

// ---------------------------------------------------------------- rulesets

/// Repository and organization rulesets: the API's records.
///
/// # Note
/// On MySQL the records are the legacy ruleset tables
/// (`MysqlRulesetRows`); the rule engine reads them through
/// `RulesetRecord::to_core`, as in memory, so both backends enforce the
/// same rules.
pub enum AnyRulesets {
    Memory(gitvault_api_protection::memory::MemRulesetStore),
    Mysql(gitvault_store_mysql::repos::MysqlRulesetRows),
}

impl Default for AnyRulesets {
    fn default() -> Self {
        Self::Memory(Default::default())
    }
}

mod rulesets {
    use gitvault_api_protection::ruleset::{BypassActorRecord, Condition, Enforcement, RuleConfig, RulesetRecord, RulesetSource};
    use gitvault_api_protection::{Json, RulesetWriter};
    use gitvault_core::ids::RepoId;
    use gitvault_core::StorageError;
    use gitvault_store_mysql::repos::ruleset_rows::{BypassRow, ConditionRow, RuleRow, RulesetRow};

    use super::AnyRulesets;

    impl AnyRulesets {
        /// The rulesets that may apply to a repository, from synchronous
        /// code: its own and, when it belongs to an organization, the
        /// organization's.
        ///
        /// # Parameters:
        /// - `repo`: the repository.
        /// - `org`: the owning organization, if any.
        ///
        /// # Returns
        /// Ok() and the records in id order on success, Err() otherwise.
        ///
        /// # Errors
        /// When the store fails, or cannot be waited for (no multi-threaded
        /// runtime).
        pub fn candidates_now(&self, repo: RepoId, org: Option<u64>) -> Result<Vec<RulesetRecord>, StorageError> {
            match self {
                Self::Memory(m) => {
                    let mut rows: Vec<RulesetRecord> = m
                        .all()
                        .into_iter()
                        .filter(|r| match r.source {
                            RulesetSource::Repository(id) => id == repo,
                            RulesetSource::Organization(o) => Some(o) == org,
                        })
                        .collect();
                    rows.sort_by_key(|r| r.id);
                    Ok(rows)
                }
                Self::Mysql(_) => gitvault_api::stores::wait_now(self.candidates(repo, org))
                    .unwrap_or_else(|| Err(StorageError::Other("ruleset store did not answer".into()))),
            }
        }

        /// The rulesets that may apply to a repository: its own and, when
        /// it belongs to an organization, the organization's.
        ///
        /// # Parameters:
        /// - `repo`: the repository.
        /// - `org`: the owning organization, if any.
        ///
        /// # Returns
        /// Ok() and the records in id order on success, Err() otherwise.
        ///
        /// # Errors
        /// When the store fails.
        pub async fn candidates(&self, repo: RepoId, org: Option<u64>) -> Result<Vec<RulesetRecord>, StorageError> {
            let mut rows = RulesetWriter::list(self, RulesetSource::Repository(repo)).await?;
            if let Some(o) = org {
                rows.extend(RulesetWriter::list(self, RulesetSource::Organization(o)).await?);
            }
            rows.sort_by_key(|r| r.id);
            Ok(rows)
        }
    }

    impl RulesetWriter for AnyRulesets {
        async fn list(&self, source: RulesetSource) -> Result<Vec<RulesetRecord>, StorageError> {
            match self {
                Self::Memory(m) => m.list(source).await,
                Self::Mysql(s) => {
                    let rows = s.list(RowCodec::source_types(source), source.id()).await?;
                    rows.into_iter().map(|r| RowCodec::from_row(source, r)).collect()
                }
            }
        }

        async fn save(&self, rec: RulesetRecord) -> Result<RulesetRecord, StorageError> {
            match self {
                Self::Memory(m) => m.save(rec).await,
                Self::Mysql(s) => {
                    let source = rec.source;
                    let row = s.save(RowCodec::to_row(&rec)?).await?;
                    RowCodec::from_row(source, row)
                }
            }
        }

        async fn delete(&self, source: RulesetSource, id: u64) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.delete(source, id).await,
                Self::Mysql(s) => s.delete(RowCodec::source_type(source), source.id(), id).await,
            }
        }
    }

    /// Converts between the API record and the legacy rows: numeric
    /// targets, enforcement and bypass modes, `*BypassActor` types, and an
    /// organization source stored as `User` (the polymorphic base class).
    struct RowCodec;

    /// `(API target, legacy number)` (`repository_ruleset.rb` `target` enum).
    const TARGETS: [(&str, u8); 5] = [("branch", 0), ("tag", 1), ("push", 2), ("repository", 3), ("actions", 4)];

    /// `(API condition key, legacy number)` (`repository_rule_condition.rb` `target` enum).
    const CONDITIONS: [(&str, u8); 7] = [
        ("ref_name", 0),
        ("repository_name", 1),
        ("repository_id", 2),
        ("repository_property", 3),
        ("organization_name", 4),
        ("organization_id", 5),
        ("organization_property", 6),
    ];

    /// `(API bypass mode, legacy number)`.
    const MODES: [(&str, u8); 3] = [("always", 0), ("pull_request", 1), ("exempt", 2)];

    /// `(API actor_type, legacy type)`; the actor columns are NULL for the
    /// two that are not associations (`OrganizationAdmin`, `DeployKey`).
    const ACTORS: [(&str, &str); 6] = [
        ("User", "UserBypassActor"),
        ("RepositoryRole", "RepositoryRoleBypassActor"),
        ("Team", "TeamBypassActor"),
        ("Integration", "IntegrationBypassActor"),
        ("OrganizationAdmin", "OrganizationAdminBypassActor"),
        ("DeployKey", "DeployKeyBypassActor"),
    ];

    impl RowCodec {
        fn source_type(source: RulesetSource) -> &'static str {
            match source {
                RulesetSource::Repository(_) => "Repository",
                RulesetSource::Organization(_) => "User",
            }
        }

        fn source_types(source: RulesetSource) -> &'static [&'static str] {
            match source {
                RulesetSource::Repository(_) => &["Repository"],
                RulesetSource::Organization(_) => &["User", "Organization"],
            }
        }

        fn bad(what: &str, v: impl std::fmt::Display) -> StorageError {
            StorageError::Other(format!("ruleset: unknown {what} {v}"))
        }

        fn number(table: &[(&str, u8)], what: &str, name: &str) -> Result<u8, StorageError> {
            table.iter().find(|(n, _)| *n == name).map(|(_, v)| *v).ok_or_else(|| Self::bad(what, name))
        }

        fn name(table: &[(&str, u8)], what: &str, v: u8) -> Result<String, StorageError> {
            table.iter().find(|(_, n)| *n == v).map(|(s, _)| (*s).to_owned()).ok_or_else(|| Self::bad(what, v))
        }

        fn enforcement(e: Enforcement) -> u8 {
            match e {
                Enforcement::Disabled => 0,
                Enforcement::Active => 1,
                Enforcement::Evaluate => 2,
            }
        }

        fn enforcement_of(v: u8) -> Result<Enforcement, StorageError> {
            match v {
                0 => Ok(Enforcement::Disabled),
                1 => Ok(Enforcement::Active),
                2 => Ok(Enforcement::Evaluate),
                other => Err(Self::bad("enforcement", other)),
            }
        }

        fn to_row(r: &RulesetRecord) -> Result<RulesetRow, StorageError> {
            let mut bypass_actors = Vec::with_capacity(r.bypass_actors.len());
            for a in &r.bypass_actors {
                let kind = ACTORS
                    .iter()
                    .find(|(t, _)| *t == a.actor_type)
                    .map(|(_, k)| (*k).to_owned())
                    .ok_or_else(|| Self::bad("bypass actor type", &a.actor_type))?;
                let association = !matches!(a.actor_type.as_str(), "OrganizationAdmin" | "DeployKey");
                bypass_actors.push(BypassRow {
                    kind,
                    actor_type: association.then(|| a.actor_type.clone()),
                    actor_id: if association { a.actor_id } else { None },
                    bypass_mode: Self::number(&MODES, "bypass mode", &a.bypass_mode)?,
                });
            }
            let mut conditions = Vec::with_capacity(r.conditions.len());
            for c in &r.conditions {
                conditions.push(ConditionRow {
                    target: Self::number(&CONDITIONS, "condition", &c.target)?,
                    parameters: c.parameters.to_value(),
                });
            }
            Ok(RulesetRow {
                id: r.id,
                source_type: Self::source_type(r.source).to_owned(),
                source_id: r.source.id(),
                name: r.name.clone(),
                target: Self::number(&TARGETS, "target", &r.target)?,
                enforcement: Self::enforcement(r.enforcement),
                created_at: r.created_at,
                updated_at: r.updated_at,
                rules: r
                    .rules
                    .iter()
                    .map(|c| RuleRow { rule_type: c.rule_type.clone(), parameters: Some(c.parameters.to_value()) })
                    .collect(),
                conditions,
                bypass_actors,
            })
        }

        fn from_row(source: RulesetSource, r: RulesetRow) -> Result<RulesetRecord, StorageError> {
            let mut rec = RulesetRecord::new(source);
            rec.id = r.id;
            rec.name = r.name;
            rec.target = Self::name(&TARGETS, "target", r.target)?;
            rec.enforcement = Self::enforcement_of(r.enforcement)?;
            rec.created_at = r.created_at;
            rec.updated_at = r.updated_at;
            rec.rules = r
                .rules
                .into_iter()
                .map(|c| RuleConfig {
                    rule_type: c.rule_type,
                    parameters: Json::from_value(&c.parameters.unwrap_or_else(|| serde_json::json!({}))),
                })
                .collect();
            for c in r.conditions {
                rec.conditions.push(Condition {
                    target: Self::name(&CONDITIONS, "condition", c.target)?,
                    parameters: Json::from_value(&c.parameters),
                });
            }
            for b in r.bypass_actors {
                let actor_type = ACTORS
                    .iter()
                    .find(|(_, k)| *k == b.kind)
                    .map(|(t, _)| (*t).to_owned())
                    .ok_or_else(|| Self::bad("bypass actor type", &b.kind))?;
                let bypass_mode = Self::name(&MODES, "bypass mode", b.bypass_mode)?;
                rec.bypass_actors.push(BypassActorRecord { actor_id: b.actor_id, actor_type, bypass_mode });
            }
            Ok(rec)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn record_row_round_trip() {
            let org = RulesetSource::Organization(9);
            let mut rec = RulesetRecord::new(org);
            rec.id = 3;
            rec.name = "n".into();
            rec.target = "tag".into();
            rec.enforcement = Enforcement::Evaluate;
            rec.conditions.push(Condition {
                target: "repository_name".into(),
                parameters: Json::from_value(&serde_json::json!({"include": ["a"], "exclude": []})),
            });
            rec.rules.push(RuleConfig { rule_type: "deletion".into(), parameters: Json::from_value(&serde_json::json!({})) });
            rec.bypass_actors.push(BypassActorRecord { actor_id: Some(4), actor_type: "Team".into(), bypass_mode: "exempt".into() });
            rec.bypass_actors.push(BypassActorRecord { actor_id: None, actor_type: "OrganizationAdmin".into(), bypass_mode: "always".into() });
            let row = RowCodec::to_row(&rec).unwrap();
            assert_eq!((row.source_type.as_str(), row.source_id, row.target, row.enforcement), ("User", 9, 1, 2));
            assert_eq!(row.conditions[0].target, 1);
            assert_eq!(row.bypass_actors[0].kind, "TeamBypassActor");
            assert_eq!(row.bypass_actors[1].actor_type, None);
            assert_eq!(RowCodec::from_row(org, row).unwrap(), rec);

            let mut bad = rec.clone();
            bad.target = "nope".into();
            assert!(RowCodec::to_row(&bad).is_err());
        }
    }
}

// ------------------------------------------------------------ pull requests

/// Pull requests, reviews and review requests.
///
/// # Note
/// On MySQL the store writes the `merged` issue event itself when a pull
/// request is merged ([`AnyPulls::records_merge_event`]); review and review
/// request ids are reserved rows (see `gitvault_store_mysql::pulls::queries`).
/// The memory variant is the larger; there is one instance per process.
#[allow(clippy::large_enum_variant)]
pub enum AnyPulls {
    Memory(gitvault_api_pulls::memory::MemPulls),
    Mysql(gitvault_store_mysql::pulls::MysqlPullStore),
}

impl Default for AnyPulls {
    fn default() -> Self {
        Self::Memory(Default::default())
    }
}

mod pulls {
    use gitvault_api_pulls::{PullMeta, PullQueries};
    use gitvault_core::ids::RepoId;
    use gitvault_core::StorageError;
    use gitvault_issues::ids::{IssueNumber, PullRequestId};
    use gitvault_pulls::model::{Merged, PullRequest};
    use gitvault_pulls::ports::{DuplicateKey, PullStore};
    use gitvault_pulls::review_requests::{ReviewRequest, ReviewRequestId};
    use gitvault_pulls::reviews::{Review, ReviewDismissed, ReviewId};
    use gitvault_store_mysql::pulls::PullTimes;

    use super::AnyPulls;

    impl AnyPulls {
        /// Whether `mark_merged` also records the `merged` issue event (the
        /// MySQL store does, in its transaction), so the caller must not
        /// record a second one.
        ///
        /// # Returns
        /// `true` on MySQL.
        pub fn records_merge_event(&self) -> bool {
            matches!(self, Self::Mysql(_))
        }

        /// One pull request by id.
        ///
        /// # Parameters:
        /// - `id`: the pull request.
        ///
        /// # Returns
        /// Ok() and the pull request or None on success, Err() otherwise.
        ///
        /// # Errors
        /// When the store fails.
        pub async fn by_id(&self, id: PullRequestId) -> Result<Option<PullRequest>, StorageError> {
            match self {
                Self::Memory(m) => Ok(m.all().into_iter().find(|p| p.id == id)),
                Self::Mysql(s) => s.by_id(id).await,
            }
        }

        /// One pull request by id, from synchronous code.
        ///
        /// # Parameters:
        /// - `id`: the pull request.
        ///
        /// # Returns
        /// The pull request, or None when there is none or the store fails.
        pub fn by_id_now(&self, id: PullRequestId) -> Option<PullRequest> {
            gitvault_api::stores::wait_now(self.by_id(id)).and_then(Result::ok).flatten()
        }

        /// The pull request's timestamps, from synchronous code.
        ///
        /// # Parameters:
        /// - `id`: the pull request.
        ///
        /// # Returns
        /// The meta, or None when the store fails.
        pub fn meta_now(&self, id: PullRequestId) -> Option<PullMeta> {
            gitvault_api::stores::wait_now(PullQueries::meta(self, id)).and_then(Result::ok)
        }

        /// How many pull requests an author opened, from synchronous code:
        /// open ones in a repository, and all of them.
        ///
        /// # Parameters:
        /// - `author`: the user id.
        /// - `repo`: the repository for the open count.
        ///
        /// # Returns
        /// `(open in repo, site-wide)`; zeros when the store fails.
        pub fn author_counts_now(&self, author: u64, repo: RepoId) -> (u64, u64) {
            match self {
                Self::Memory(m) => m.all().iter().filter(|p| p.author.0 == author).fold((0, 0), |(open, all), p| {
                    (open + u64::from(p.repo == repo && p.issue_open), all + 1)
                }),
                Self::Mysql(s) => {
                    gitvault_api::stores::wait_now(s.author_counts(author, repo)).and_then(Result::ok).unwrap_or((0, 0))
                }
            }
        }

        /// The pull request a review belongs to.
        ///
        /// # Parameters:
        /// - `review`: the review.
        ///
        /// # Returns
        /// Ok() and the pull request or None on success, Err() otherwise.
        ///
        /// # Errors
        /// When the store fails.
        pub async fn review_pull(&self, review: ReviewId) -> Result<Option<PullRequestId>, StorageError> {
            match self {
                Self::Memory(m) => Ok(m.all().into_iter().find(|p| m.reviews_of(p.id).iter().any(|r| r.id == review)).map(|p| p.id)),
                Self::Mysql(s) => s.review_pull(review.0).await,
            }
        }
    }

    impl PullStore for AnyPulls {
        async fn open_duplicate_exists(&self, key: &DuplicateKey) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.open_duplicate_exists(key).await,
                Self::Mysql(s) => s.open_duplicate_exists(key).await,
            }
        }
        async fn insert(&self, pull: &PullRequest) -> Result<PullRequestId, StorageError> {
            match self {
                Self::Memory(m) => m.insert(pull).await,
                Self::Mysql(s) => s.insert(pull).await,
            }
        }
        async fn get(&self, repo: RepoId, number: IssueNumber) -> Result<Option<PullRequest>, StorageError> {
            match self {
                Self::Memory(m) => PullStore::get(m, repo, number).await,
                Self::Mysql(s) => PullStore::get(s, repo, number).await,
            }
        }
        async fn mark_merged(&self, pull: PullRequestId, merged: &Merged) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.mark_merged(pull, merged).await,
                Self::Mysql(s) => s.mark_merged(pull, merged).await,
            }
        }
        async fn reviews(&self, pull: PullRequestId) -> Result<Vec<Review>, StorageError> {
            match self {
                Self::Memory(m) => m.reviews(pull).await,
                Self::Mysql(s) => s.reviews(pull).await,
            }
        }
        async fn save_review(&self, review: &Review) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.save_review(review).await,
                Self::Mysql(s) => s.save_review(review).await,
            }
        }
        async fn record_dismissal(&self, event: &ReviewDismissed) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.record_dismissal(event).await,
                Self::Mysql(s) => s.record_dismissal(event).await,
            }
        }
        async fn review_requests(&self, pull: PullRequestId) -> Result<Vec<ReviewRequest>, StorageError> {
            match self {
                Self::Memory(m) => m.review_requests(pull).await,
                Self::Mysql(s) => s.review_requests(pull).await,
            }
        }
        async fn save_review_request(&self, request: &ReviewRequest) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.save_review_request(request).await,
                Self::Mysql(s) => s.save_review_request(request).await,
            }
        }
    }

    impl PullQueries for AnyPulls {
        async fn list(&self, repo: RepoId) -> Result<Vec<PullRequest>, StorageError> {
            match self {
                Self::Memory(m) => m.list(repo).await,
                Self::Mysql(s) => s.list(repo).await,
            }
        }
        async fn update(&self, pull: &PullRequest) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.update(pull).await,
                Self::Mysql(s) => s.update(pull).await,
            }
        }
        async fn meta(&self, pull: PullRequestId) -> Result<PullMeta, StorageError> {
            match self {
                Self::Memory(m) => m.meta(pull).await,
                Self::Mysql(s) => {
                    let t = s.times(pull).await?;
                    Ok(PullMeta {
                        created_at: t.created_at,
                        updated_at: t.updated_at,
                        closed_at: t.closed_at,
                        merged_at: t.merged_at,
                        locked: t.locked,
                    })
                }
            }
        }
        async fn set_meta(&self, pull: PullRequestId, meta: PullMeta) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.set_meta(pull, meta).await,
                Self::Mysql(s) => {
                    let t = PullTimes {
                        created_at: meta.created_at,
                        updated_at: meta.updated_at,
                        closed_at: meta.closed_at,
                        merged_at: meta.merged_at,
                        locked: meta.locked,
                    };
                    s.set_times(pull, t).await
                }
            }
        }
        async fn delete_review(&self, review: ReviewId) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.delete_review(review).await,
                Self::Mysql(s) => s.delete_review(review.0).await,
            }
        }
        async fn review_submitted_at(&self, review: ReviewId) -> Result<Option<u64>, StorageError> {
            match self {
                Self::Memory(m) => m.review_submitted_at(review).await,
                Self::Mysql(s) => s.review_submitted_at(review.0).await,
            }
        }
        async fn set_review_submitted_at(&self, review: ReviewId, at: u64) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.set_review_submitted_at(review, at).await,
                Self::Mysql(s) => s.set_review_submitted_at(review.0, at).await,
            }
        }
        async fn next_review_id(&self) -> Result<ReviewId, StorageError> {
            match self {
                Self::Memory(m) => m.next_review_id().await,
                Self::Mysql(s) => s.reserve_review_id().await.map(ReviewId),
            }
        }
        async fn next_review_request_id(&self) -> Result<ReviewRequestId, StorageError> {
            match self {
                Self::Memory(m) => m.next_review_request_id().await,
                Self::Mysql(s) => s.reserve_review_request_id().await.map(ReviewRequestId),
            }
        }
    }
}

/// Pull request review threads, comments and reactions.
///
/// # Note
/// On MySQL review ids are reserved `pull_request_reviews` rows, claimed by
/// the pull request store's `save_review`; in memory they count from
/// `REVIEW_BASE` (`mount::collab::review_comments`).
pub enum AnyReviewComments {
    Memory(gitvault_review_comments::memory::MemComments),
    Mysql(gitvault_store_mysql::review_comments::MysqlCommentStore),
}

mod review_comments {
    use gitvault_core::ids::RepoId;
    use gitvault_core::StorageError;
    use gitvault_issues::ids::{PullRequestId, UserId};
    use gitvault_review_comments::model::{
        Comment, Reaction, ReactionId, ReviewCommentId, ReviewId, ReviewThreadId, Thread,
    };
    use gitvault_review_comments::ports::CommentStore;
    use gitvault_timeline::reaction::Emotion;

    use super::AnyReviewComments;

    impl CommentStore for AnyReviewComments {
        async fn next_review_id(&self) -> Result<ReviewId, StorageError> {
            match self {
                Self::Memory(m) => m.next_review_id().await,
                Self::Mysql(s) => s.next_review_id().await,
            }
        }

        async fn create(&self, thread: Option<Thread>, comment: Comment) -> Result<(Thread, Comment), StorageError> {
            match self {
                Self::Memory(m) => m.create(thread, comment).await,
                Self::Mysql(s) => s.create(thread, comment).await,
            }
        }

        async fn thread(&self, id: ReviewThreadId) -> Result<Option<Thread>, StorageError> {
            match self {
                Self::Memory(m) => m.thread(id).await,
                Self::Mysql(s) => s.thread(id).await,
            }
        }

        async fn comment(&self, repo: RepoId, id: ReviewCommentId) -> Result<Option<Comment>, StorageError> {
            match self {
                Self::Memory(m) => m.comment(repo, id).await,
                Self::Mysql(s) => s.comment(repo, id).await,
            }
        }

        async fn repo_comments(&self, repo: RepoId) -> Result<Vec<Comment>, StorageError> {
            match self {
                Self::Memory(m) => m.repo_comments(repo).await,
                Self::Mysql(s) => s.repo_comments(repo).await,
            }
        }

        async fn pull_comments(&self, pull: PullRequestId) -> Result<Vec<Comment>, StorageError> {
            match self {
                Self::Memory(m) => m.pull_comments(pull).await,
                Self::Mysql(s) => s.pull_comments(pull).await,
            }
        }

        async fn thread_comments(&self, thread: ReviewThreadId) -> Result<Vec<Comment>, StorageError> {
            match self {
                Self::Memory(m) => m.thread_comments(thread).await,
                Self::Mysql(s) => s.thread_comments(thread).await,
            }
        }

        async fn update_comment(&self, comment: Comment) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.update_comment(comment).await,
                Self::Mysql(s) => s.update_comment(comment).await,
            }
        }

        async fn delete_comment(&self, id: ReviewCommentId) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.delete_comment(id).await,
                Self::Mysql(s) => s.delete_comment(id).await,
            }
        }

        async fn reactions(&self, comment: ReviewCommentId) -> Result<Vec<Reaction>, StorageError> {
            match self {
                Self::Memory(m) => m.reactions(comment).await,
                Self::Mysql(s) => s.reactions(comment).await,
            }
        }

        async fn react(&self, reaction: Reaction) -> Result<(Reaction, bool), StorageError> {
            match self {
                Self::Memory(m) => m.react(reaction).await,
                Self::Mysql(s) => s.react(reaction).await,
            }
        }

        async fn unreact(&self, comment: ReviewCommentId, user: UserId, emotion: Emotion) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.unreact(comment, user, emotion).await,
                Self::Mysql(s) => s.unreact(comment, user, emotion).await,
            }
        }

        async fn reaction(&self, comment: ReviewCommentId, id: ReactionId) -> Result<Option<Reaction>, StorageError> {
            match self {
                Self::Memory(m) => m.reaction(comment, id).await,
                Self::Mysql(s) => s.reaction(comment, id).await,
            }
        }
    }
}

/// Commit comments and their reactions.
pub enum AnyCommitComments {
    Memory(gitvault_commit_comments::memory::MemCommitComments),
    Mysql(gitvault_store_mysql::commit_comments::MysqlCommitCommentStore),
}

mod commit_comments {
    use gitvault_commit_comments::model::{CommitComment, CommitCommentId};
    use gitvault_commit_comments::ports::{CommentRow, CommitCommentReactionStore, CommitCommentStore};
    use gitvault_commit_comments::reaction::{CommitCommentReaction, Emotion, ReactStatus, ReactionId};
    use gitvault_core::ids::RepoId;
    use gitvault_core::StorageError;
    use gitvault_timeline::ids::UserId;

    use super::AnyCommitComments;

    impl CommitCommentStore for AnyCommitComments {
        async fn insert<'a>(&'a self, row: &'a CommentRow) -> Result<CommitComment, StorageError> {
            match self {
                Self::Memory(m) => m.insert(row).await,
                Self::Mysql(s) => s.insert(row).await,
            }
        }

        async fn get(&self, repo: RepoId, id: CommitCommentId) -> Result<Option<CommitComment>, StorageError> {
            match self {
                Self::Memory(m) => CommitCommentStore::get(m, repo, id).await,
                Self::Mysql(s) => CommitCommentStore::get(s, repo, id).await,
            }
        }

        async fn list_for_repo(&self, repo: RepoId) -> Result<Vec<CommitComment>, StorageError> {
            match self {
                Self::Memory(m) => m.list_for_repo(repo).await,
                Self::Mysql(s) => s.list_for_repo(repo).await,
            }
        }

        async fn list_for_commit<'a>(&'a self, repo: RepoId, commit_id: &'a str) -> Result<Vec<CommitComment>, StorageError> {
            match self {
                Self::Memory(m) => m.list_for_commit(repo, commit_id).await,
                Self::Mysql(s) => s.list_for_commit(repo, commit_id).await,
            }
        }

        async fn update_body<'a>(
            &'a self,
            repo: RepoId,
            id: CommitCommentId,
            body: &'a str,
            now: i64,
        ) -> Result<Option<CommitComment>, StorageError> {
            match self {
                Self::Memory(m) => m.update_body(repo, id, body, now).await,
                Self::Mysql(s) => s.update_body(repo, id, body, now).await,
            }
        }

        async fn delete(&self, repo: RepoId, id: CommitCommentId) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.delete(repo, id).await,
                Self::Mysql(s) => s.delete(repo, id).await,
            }
        }
    }

    impl CommitCommentReactionStore for AnyCommitComments {
        async fn list(&self, comment: CommitCommentId) -> Result<Vec<CommitCommentReaction>, StorageError> {
            match self {
                Self::Memory(m) => m.list(comment).await,
                Self::Mysql(s) => s.list(comment).await,
            }
        }

        async fn get(&self, comment: CommitCommentId, id: ReactionId) -> Result<Option<CommitCommentReaction>, StorageError> {
            match self {
                Self::Memory(m) => CommitCommentReactionStore::get(m, comment, id).await,
                Self::Mysql(s) => CommitCommentReactionStore::get(s, comment, id).await,
            }
        }

        async fn react(
            &self,
            comment: CommitCommentId,
            user: UserId,
            emotion: Emotion,
            user_hidden: bool,
            now: i64,
        ) -> Result<(ReactStatus, CommitCommentReaction), StorageError> {
            match self {
                Self::Memory(m) => m.react(comment, user, emotion, user_hidden, now).await,
                Self::Mysql(s) => s.react(comment, user, emotion, user_hidden, now).await,
            }
        }

        async fn unreact(&self, comment: CommitCommentId, user: UserId, emotion: Emotion) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.unreact(comment, user, emotion).await,
                Self::Mysql(s) => s.unreact(comment, user, emotion).await,
            }
        }
    }
}

/// Deploy keys: in memory, or `public_keys`.
pub enum AnyDeployKeys {
    Memory(gitvault_repo_admin::memory::MemDeployKeys),
    Mysql(gitvault_store_mysql::repo_admin::MysqlDeployKeys),
}

/// Stars: in memory, or `stars`.
pub enum AnyStars {
    Memory(gitvault_repo_admin::memory::MemStars),
    Mysql(gitvault_store_mysql::repo_admin::MysqlStars),
}

/// Applied topics: in memory, or `topics` and `repository_topics`.
pub enum AnyTopics {
    Memory(gitvault_repo_admin::memory::MemTopics),
    Mysql(gitvault_store_mysql::repo_admin::MysqlTopics),
}

/// Autolinks: in memory, or `key_links`.
pub enum AnyAutolinks {
    Memory(gitvault_repo_admin::memory::MemAutolinks),
    Mysql(gitvault_store_mysql::repo_admin::MysqlAutolinks),
}

/// Collaborator invitations: in memory, or `repository_invitations`.
pub enum AnyInvitations {
    Memory(gitvault_repo_admin::memory::MemInvitations),
    Mysql(gitvault_store_mysql::repo_admin::MysqlInvitations),
}

/// Git LFS object metadata: in memory, or `media_blobs`.
pub enum AnyLfsObjects {
    Memory(gitvault_lfs::MemLfsObjects),
    Mysql(gitvault_store_mysql::lfs::MysqlLfs),
}

/// Git LFS locks: in memory, or `lfs_locks`.
pub enum AnyLfsLocks {
    Memory(gitvault_lfs::MemLocks),
    Mysql(gitvault_store_mysql::lfs::MysqlLfs),
}

mod repo_admin {
    use gitvault_core::error::StorageError;
    use gitvault_core::RepoId;
    use gitvault_lfs::store::{LfsObject, LfsObjectStore, Lock, LockStore, ObjectState};
    use gitvault_repo_admin::autolink::{Autolink, AutolinkStore};
    use gitvault_repo_admin::deploy_key::{DeployKey, DeployKeyStore};
    use gitvault_repo_admin::invitation::{Invitation, InvitationStore};
    use gitvault_repo_admin::star::{Star, StarStore};
    use gitvault_repo_admin::topic::TopicStore;
    use gitvault_store_mysql::lfs::{LfsLockRow, LfsObjectRow, MediaBlobState};

    use super::{AnyAutolinks, AnyDeployKeys, AnyInvitations, AnyLfsLocks, AnyLfsObjects, AnyStars, AnyTopics};

    macro_rules! delegate {
        ($e:ident, $self:ident, $s:ident => $call:expr) => {
            match $self {
                $e::Memory($s) => $call.await,
                $e::Mysql($s) => $call.await,
            }
        };
    }

    impl Default for AnyDeployKeys {
        fn default() -> Self {
            Self::Memory(Default::default())
        }
    }
    impl Default for AnyStars {
        fn default() -> Self {
            Self::Memory(Default::default())
        }
    }
    impl Default for AnyTopics {
        fn default() -> Self {
            Self::Memory(Default::default())
        }
    }
    impl Default for AnyAutolinks {
        fn default() -> Self {
            Self::Memory(Default::default())
        }
    }
    impl Default for AnyInvitations {
        fn default() -> Self {
            Self::Memory(Default::default())
        }
    }
    impl Default for AnyLfsObjects {
        fn default() -> Self {
            Self::Memory(Default::default())
        }
    }
    impl Default for AnyLfsLocks {
        fn default() -> Self {
            Self::Memory(Default::default())
        }
    }

    impl DeployKeyStore for AnyDeployKeys {
        async fn list(&self, repo: RepoId) -> Result<Vec<DeployKey>, StorageError> {
            delegate!(AnyDeployKeys, self, s => s.list(repo))
        }
        async fn get(&self, repo: RepoId, id: u64) -> Result<Option<DeployKey>, StorageError> {
            delegate!(AnyDeployKeys, self, s => s.get(repo, id))
        }
        async fn find_by_fingerprint(&self, fingerprint_sha256: &str) -> Result<Option<DeployKey>, StorageError> {
            delegate!(AnyDeployKeys, self, s => s.find_by_fingerprint(fingerprint_sha256))
        }
        async fn find(&self, id: u64) -> Result<Option<DeployKey>, StorageError> {
            delegate!(AnyDeployKeys, self, s => s.find(id))
        }
        async fn fingerprint_in_use(&self, fingerprint_sha256: &str) -> Result<bool, StorageError> {
            delegate!(AnyDeployKeys, self, s => s.fingerprint_in_use(fingerprint_sha256))
        }
        async fn insert(&self, key: DeployKey) -> Result<DeployKey, StorageError> {
            delegate!(AnyDeployKeys, self, s => s.insert(key))
        }
        async fn delete(&self, repo: RepoId, id: u64) -> Result<bool, StorageError> {
            delegate!(AnyDeployKeys, self, s => s.delete(repo, id))
        }
    }

    impl StarStore for AnyStars {
        async fn for_repo(&self, repo: RepoId) -> Result<Vec<Star>, StorageError> {
            delegate!(AnyStars, self, s => s.for_repo(repo))
        }
        async fn for_user(&self, user: u64) -> Result<Vec<Star>, StorageError> {
            delegate!(AnyStars, self, s => s.for_user(user))
        }
        async fn get(&self, repo: RepoId, user: u64) -> Result<Option<Star>, StorageError> {
            delegate!(AnyStars, self, s => s.get(repo, user))
        }
        async fn add(&self, star: Star) -> Result<bool, StorageError> {
            delegate!(AnyStars, self, s => s.add(star))
        }
        async fn remove(&self, repo: RepoId, user: u64) -> Result<bool, StorageError> {
            delegate!(AnyStars, self, s => s.remove(repo, user))
        }
        async fn count(&self, repo: RepoId) -> Result<u64, StorageError> {
            delegate!(AnyStars, self, s => s.count(repo))
        }
    }

    impl TopicStore for AnyTopics {
        async fn list(&self, repo: RepoId) -> Result<Vec<String>, StorageError> {
            delegate!(AnyTopics, self, s => s.list(repo))
        }
        async fn set(&self, repo: RepoId, names: &[String]) -> Result<(), StorageError> {
            delegate!(AnyTopics, self, s => s.set(repo, names))
        }
    }

    impl AutolinkStore for AnyAutolinks {
        async fn list(&self, repo: RepoId) -> Result<Vec<Autolink>, StorageError> {
            delegate!(AnyAutolinks, self, s => s.list(repo))
        }
        async fn get(&self, repo: RepoId, id: u64) -> Result<Option<Autolink>, StorageError> {
            delegate!(AnyAutolinks, self, s => s.get(repo, id))
        }
        async fn insert(&self, link: Autolink) -> Result<Autolink, StorageError> {
            delegate!(AnyAutolinks, self, s => s.insert(link))
        }
        async fn delete(&self, repo: RepoId, id: u64) -> Result<bool, StorageError> {
            delegate!(AnyAutolinks, self, s => s.delete(repo, id))
        }
    }

    impl InvitationStore for AnyInvitations {
        async fn list_for_repo(&self, repo: RepoId) -> Result<Vec<Invitation>, StorageError> {
            delegate!(AnyInvitations, self, s => s.list_for_repo(repo))
        }
        async fn list_for_invitee(&self, user: u64) -> Result<Vec<Invitation>, StorageError> {
            delegate!(AnyInvitations, self, s => s.list_for_invitee(user))
        }
        async fn get(&self, id: u64) -> Result<Option<Invitation>, StorageError> {
            delegate!(AnyInvitations, self, s => s.get(id))
        }
        async fn find(&self, repo: RepoId, invitee: u64) -> Result<Option<Invitation>, StorageError> {
            delegate!(AnyInvitations, self, s => s.find(repo, invitee))
        }
        async fn count_since(&self, repo: RepoId, since: i64) -> Result<usize, StorageError> {
            delegate!(AnyInvitations, self, s => s.count_since(repo, since))
        }
        async fn insert(&self, inv: Invitation) -> Result<Invitation, StorageError> {
            delegate!(AnyInvitations, self, s => s.insert(inv))
        }
        async fn update(&self, inv: Invitation) -> Result<(), StorageError> {
            delegate!(AnyInvitations, self, s => s.update(inv))
        }
        async fn delete(&self, id: u64) -> Result<bool, StorageError> {
            delegate!(AnyInvitations, self, s => s.delete(id))
        }
    }

    impl AnyLfsObjects {
        /// A `media_blobs` row as the port's object.
        ///
        /// # Errors
        /// `StorageError::Other` for a state the port does not model
        /// (`starter`, `deleted`) or an originating repository id of 0.
        fn object(r: LfsObjectRow) -> Result<LfsObject, StorageError> {
            let state = match r.state {
                MediaBlobState::SAVED => ObjectState::Saved,
                MediaBlobState::VERIFIED => ObjectState::Verified,
                MediaBlobState::ARCHIVED => ObjectState::Archived,
                n => return Err(StorageError::Other(format!("media_blobs: state {n}"))),
            };
            Ok(LfsObject {
                network_id: r.network_id,
                oid: r.oid,
                size: r.size,
                state,
                pusher_id: r.pusher_id,
                originating_repo: RepoId::new(r.originating_repo)
                    .ok_or_else(|| StorageError::Other("media_blobs: originating_repository_id is 0".into()))?,
            })
        }
    }

    impl LfsObjectStore for AnyLfsObjects {
        async fn fetch_all(&self, network_id: u64, oids: &[String]) -> Result<Vec<LfsObject>, StorageError> {
            match self {
                Self::Memory(m) => m.fetch_all(network_id, oids).await,
                // Rows in states the port does not model (starter, deleted) are left out.
                Self::Mysql(s) => Ok(s.fetch_all(network_id, oids).await?.into_iter().filter_map(|r| Self::object(r).ok()).collect()),
            }
        }
        async fn save_all(&self, rows: Vec<LfsObject>) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.save_all(rows).await,
                Self::Mysql(s) => {
                    let rows: Vec<LfsObjectRow> = rows
                        .into_iter()
                        .map(|o| LfsObjectRow {
                            network_id: o.network_id,
                            oid: o.oid,
                            size: o.size,
                            state: MediaBlobState::SAVED,
                            pusher_id: o.pusher_id,
                            originating_repo: o.originating_repo.get(),
                        })
                        .collect();
                    s.save_all(&rows).await
                }
            }
        }
        async fn mark_verified(&self, network_id: u64, oid: &str) -> Result<bool, StorageError> {
            delegate!(AnyLfsObjects, self, s => s.mark_verified(network_id, oid))
        }
    }

    impl AnyLfsLocks {
        /// An `lfs_locks` row as the port's lock.
        ///
        /// # Errors
        /// `StorageError::Other` for a repository id of 0.
        fn lock(r: LfsLockRow) -> Result<Lock, StorageError> {
            Ok(Lock {
                id: r.id,
                repo: RepoId::new(r.repository_id).ok_or_else(|| StorageError::Other("lfs_locks: repository_id is 0".into()))?,
                path: r.path,
                ref_name: r.ref_name,
                owner_id: r.owner_id,
                locked_at: r.locked_at,
            })
        }
    }

    impl LockStore for AnyLfsLocks {
        async fn list(&self, repo: RepoId) -> Result<Vec<Lock>, StorageError> {
            match self {
                Self::Memory(m) => m.list(repo).await,
                Self::Mysql(s) => s.locks(repo.get()).await?.into_iter().map(Self::lock).collect(),
            }
        }
        async fn create(&self, lock: Lock) -> Result<Lock, Result<Lock, StorageError>> {
            match self {
                Self::Memory(m) => m.create(lock).await,
                Self::Mysql(s) => {
                    let row = LfsLockRow {
                        id: 0,
                        repository_id: lock.repo.get(),
                        path: lock.path,
                        ref_name: lock.ref_name,
                        owner_id: lock.owner_id,
                        locked_at: lock.locked_at,
                    };
                    match s.create_lock(row).await {
                        Ok(r) => Self::lock(r).map_err(Err),
                        Err(Ok(existing)) => Err(Self::lock(existing)),
                        Err(Err(e)) => Err(Err(e)),
                    }
                }
            }
        }
        async fn get(&self, repo: RepoId, id: u64) -> Result<Option<Lock>, StorageError> {
            match self {
                Self::Memory(m) => m.get(repo, id).await,
                Self::Mysql(s) => s.lock_by_id(repo.get(), id).await?.map(Self::lock).transpose(),
            }
        }
        async fn delete(&self, repo: RepoId, id: u64) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.delete(repo, id).await,
                Self::Mysql(s) => s.delete_lock(repo.get(), id).await,
            }
        }
    }
}

/// Pages sites, builds and deployment records: in memory, or the legacy
/// `pages` tables.
pub enum AnyPagesStore {
    Memory(gitvault_pages::memory::MemPagesStore),
    Mysql(gitvault_store_mysql::pages::MysqlPagesStore),
}

/// The Pages build queue: in memory, or `pages_build_jobs`.
pub enum AnyBuildQueue {
    Memory(gitvault_pages::engine::queue::MemBuildQueue),
    Mysql(gitvault_store_mysql::pages::MysqlBuildQueue),
}

/// Pages deployment statuses: in memory, or `pages_deployment_statuses`.
pub enum AnyDeploymentStatuses {
    Memory(gitvault_pages::engine::statuses::MemDeploymentStatuses),
    Mysql(gitvault_store_mysql::pages::MysqlDeploymentStatuses),
}

mod pages {
    use std::time::Duration;

    use gitvault_core::error::StorageError;
    use gitvault_core::ids::RepoId;
    use gitvault_core::outbox::UnixMillis;
    use gitvault_pages::build::PageBuild;
    use gitvault_pages::deployment::PageDeployment;
    use gitvault_pages::engine::queue::{BuildJob, BuildQueue, BuildRequest, Enqueued};
    use gitvault_pages::engine::statuses::DeploymentStatuses;
    use gitvault_pages::ports::PagesStore;
    use gitvault_pages::site::Page;

    use super::{AnyBuildQueue, AnyDeploymentStatuses, AnyPagesStore};

    macro_rules! delegate {
        ($e:ident, $self:ident, $s:ident => $call:expr) => {
            match $self {
                $e::Memory($s) => $call.await,
                $e::Mysql($s) => $call.await,
            }
        };
    }

    impl Default for AnyPagesStore {
        fn default() -> Self {
            Self::Memory(Default::default())
        }
    }
    impl Default for AnyBuildQueue {
        fn default() -> Self {
            Self::Memory(Default::default())
        }
    }
    impl Default for AnyDeploymentStatuses {
        fn default() -> Self {
            Self::Memory(Default::default())
        }
    }

    impl AnyPagesStore {
        /// Records a repository's owner for `cname_owner`. MySQL reads the
        /// owner from `repositories`, so only the memory store keeps it.
        ///
        /// # Parameters:
        /// - `repo`: the repository.
        /// - `owner_id`: its owner.
        pub fn set_owner(&self, repo: RepoId, owner_id: u64) {
            if let Self::Memory(m) = self {
                m.set_owner(repo, owner_id);
            }
        }
    }

    impl PagesStore for AnyPagesStore {
        async fn page_for_repo(&self, repo: RepoId) -> Result<Option<Page>, StorageError> {
            delegate!(AnyPagesStore, self, s => s.page_for_repo(repo))
        }
        async fn page_by_cname(&self, cname: &str) -> Result<Option<Page>, StorageError> {
            delegate!(AnyPagesStore, self, s => s.page_by_cname(cname))
        }
        async fn insert_page(&self, page: Page) -> Result<Page, StorageError> {
            delegate!(AnyPagesStore, self, s => s.insert_page(page))
        }
        async fn update_page(&self, page: &Page) -> Result<(), StorageError> {
            delegate!(AnyPagesStore, self, s => s.update_page(page))
        }
        async fn delete_page(&self, page_id: u64) -> Result<bool, StorageError> {
            delegate!(AnyPagesStore, self, s => s.delete_page(page_id))
        }
        async fn cname_owner(&self, cnames: &[String], exclude_page: u64) -> Result<Option<u64>, StorageError> {
            delegate!(AnyPagesStore, self, s => s.cname_owner(cnames, exclude_page))
        }
        async fn list_builds(&self, page_id: u64, offset: u64, limit: u64) -> Result<(Vec<PageBuild>, u64), StorageError> {
            delegate!(AnyPagesStore, self, s => s.list_builds(page_id, offset, limit))
        }
        async fn get_build(&self, page_id: u64, id: u64) -> Result<Option<PageBuild>, StorageError> {
            delegate!(AnyPagesStore, self, s => s.get_build(page_id, id))
        }
        async fn insert_build(&self, build: PageBuild) -> Result<PageBuild, StorageError> {
            delegate!(AnyPagesStore, self, s => s.insert_build(build))
        }
        async fn update_build(&self, build: &PageBuild) -> Result<(), StorageError> {
            delegate!(AnyPagesStore, self, s => s.update_build(build))
        }
        async fn deployment_for_ref(&self, page_id: u64, ref_name: &str) -> Result<Option<PageDeployment>, StorageError> {
            delegate!(AnyPagesStore, self, s => s.deployment_for_ref(page_id, ref_name))
        }
        async fn deployment_by_id(&self, page_id: u64, id: u64) -> Result<Option<PageDeployment>, StorageError> {
            delegate!(AnyPagesStore, self, s => s.deployment_by_id(page_id, id))
        }
        async fn deployment_by_revision(&self, page_id: u64, revision: &str) -> Result<Option<PageDeployment>, StorageError> {
            delegate!(AnyPagesStore, self, s => s.deployment_by_revision(page_id, revision))
        }
        async fn insert_deployment(&self, d: PageDeployment) -> Result<PageDeployment, StorageError> {
            delegate!(AnyPagesStore, self, s => s.insert_deployment(d))
        }
        async fn update_deployment(&self, d: &PageDeployment) -> Result<(), StorageError> {
            delegate!(AnyPagesStore, self, s => s.update_deployment(d))
        }
    }

    impl BuildQueue for AnyBuildQueue {
        async fn enqueue(&self, request: BuildRequest, now: UnixMillis) -> Result<Enqueued, StorageError> {
            delegate!(AnyBuildQueue, self, s => s.enqueue(request, now))
        }
        async fn claim(&self, owner: &str, now: UnixMillis, lease: Duration, limit: usize) -> Result<Vec<BuildJob>, StorageError> {
            delegate!(AnyBuildQueue, self, s => s.claim(owner, now, lease, limit))
        }
        async fn complete(&self, id: u64, owner: &str) -> Result<bool, StorageError> {
            delegate!(AnyBuildQueue, self, s => s.complete(id, owner))
        }
        async fn retry(&self, id: u64, owner: &str, attempts: u32, due: UnixMillis) -> Result<bool, StorageError> {
            delegate!(AnyBuildQueue, self, s => s.retry(id, owner, attempts, due))
        }
    }

    impl DeploymentStatuses for AnyDeploymentStatuses {
        async fn set(&self, repo: RepoId, id: &str, status: &str) -> Result<(), StorageError> {
            delegate!(AnyDeploymentStatuses, self, s => s.set(repo, id, status))
        }
        async fn get(&self, repo: RepoId, id: &str) -> Result<Option<String>, StorageError> {
            delegate!(AnyDeploymentStatuses, self, s => s.get(repo, id))
        }
        async fn clear(&self, repo: RepoId, id: &str) -> Result<(), StorageError> {
            delegate!(AnyDeploymentStatuses, self, s => s.clear(repo, id))
        }
        async fn in_progress(&self, repo: RepoId) -> Result<Option<String>, StorageError> {
            delegate!(AnyDeploymentStatuses, self, s => s.in_progress(repo))
        }
    }
}

/// The SAML identity store (providers, identities, groups, credential
/// authorizations, SSO sessions): in memory, or the legacy tables.
pub enum AnySso {
    Memory(gitvault_sso::memory::MemSso),
    Mysql(gitvault_store_mysql::sso::MysqlSsoStore),
}

impl Default for AnySso {
    fn default() -> Self {
        Self::Memory(gitvault_sso::memory::MemSso::new())
    }
}

mod sso {
    use gitvault_core::StorageError;
    use gitvault_sso::credential::{CredentialAuthorization, CredentialRef};
    use gitvault_sso::group::ExternalGroup;
    use gitvault_sso::identity::ExternalIdentity;
    use gitvault_sso::ids::{CredentialAuthorizationId, IdentityId, OrgId, ProviderTarget, UserId};
    use gitvault_sso::provider::SamlProvider;
    use gitvault_sso::scim::GroupFilter;
    use gitvault_sso::session::ExternalIdentitySession;
    use gitvault_sso::store::{IdentityQuery, SsoStore};

    use super::AnySso;

    macro_rules! delegate {
        ($self:ident, $s:ident => $call:expr) => {
            match $self {
                AnySso::Memory($s) => $call.await,
                AnySso::Mysql($s) => $call.await,
            }
        };
    }

    impl SsoStore for AnySso {
        async fn provider(&self, target: ProviderTarget) -> Result<Option<SamlProvider>, StorageError> {
            delegate!(self, s => s.provider(target))
        }
        async fn save_provider(&self, provider: SamlProvider) -> Result<(), StorageError> {
            delegate!(self, s => s.save_provider(provider))
        }
        async fn delete_provider(&self, target: ProviderTarget) -> Result<bool, StorageError> {
            delegate!(self, s => s.delete_provider(target))
        }
        async fn identities(&self, target: ProviderTarget, query: IdentityQuery) -> Result<Vec<ExternalIdentity>, StorageError> {
            delegate!(self, s => s.identities(target, query))
        }
        async fn identity_by_guid<'a>(&'a self, target: ProviderTarget, guid: &'a str) -> Result<Option<ExternalIdentity>, StorageError> {
            delegate!(self, s => s.identity_by_guid(target, guid))
        }
        async fn identities_by_ids<'a>(&'a self, ids: &'a [IdentityId]) -> Result<Vec<ExternalIdentity>, StorageError> {
            delegate!(self, s => s.identities_by_ids(ids))
        }
        async fn insert_identity(&self, identity: ExternalIdentity) -> Result<ExternalIdentity, StorageError> {
            delegate!(self, s => s.insert_identity(identity))
        }
        async fn update_identity(&self, identity: ExternalIdentity) -> Result<(), StorageError> {
            delegate!(self, s => s.update_identity(identity))
        }
        async fn delete_identity(&self, id: IdentityId) -> Result<(), StorageError> {
            delegate!(self, s => s.delete_identity(id))
        }
        async fn groups(&self, target: ProviderTarget, filter: Option<GroupFilter>) -> Result<Vec<ExternalGroup>, StorageError> {
            delegate!(self, s => s.groups(target, filter))
        }
        async fn group_by_guid<'a>(&'a self, target: ProviderTarget, guid: &'a str) -> Result<Option<ExternalGroup>, StorageError> {
            delegate!(self, s => s.group_by_guid(target, guid))
        }
        async fn insert_group(&self, group: ExternalGroup) -> Result<ExternalGroup, StorageError> {
            delegate!(self, s => s.insert_group(group))
        }
        async fn update_group(&self, group: ExternalGroup) -> Result<(), StorageError> {
            delegate!(self, s => s.update_group(group))
        }
        async fn credential_authorizations(&self, org: OrgId) -> Result<Vec<CredentialAuthorization>, StorageError> {
            delegate!(self, s => s.credential_authorizations(org))
        }
        async fn authorizations_for_credential<'a>(
            &'a self,
            credential: &'a CredentialRef,
        ) -> Result<Vec<CredentialAuthorization>, StorageError> {
            delegate!(self, s => s.authorizations_for_credential(credential))
        }
        async fn credential_authorization(&self, id: CredentialAuthorizationId) -> Result<Option<CredentialAuthorization>, StorageError> {
            delegate!(self, s => s.credential_authorization(id))
        }
        async fn insert_credential_authorization(&self, auth: CredentialAuthorization) -> Result<CredentialAuthorization, StorageError> {
            delegate!(self, s => s.insert_credential_authorization(auth))
        }
        async fn update_credential_authorization(&self, auth: CredentialAuthorization) -> Result<(), StorageError> {
            delegate!(self, s => s.update_credential_authorization(auth))
        }
        async fn delete_credential_authorizations<'a>(&'a self, actor: UserId, orgs: &'a [OrgId]) -> Result<usize, StorageError> {
            delegate!(self, s => s.delete_credential_authorizations(actor, orgs))
        }
        async fn sessions(&self, identity: IdentityId) -> Result<Vec<ExternalIdentitySession>, StorageError> {
            delegate!(self, s => s.sessions(identity))
        }
        async fn insert_session(&self, session: ExternalIdentitySession) -> Result<ExternalIdentitySession, StorageError> {
            delegate!(self, s => s.insert_session(session))
        }
    }
}

/// The web sign-in store: sessions, pending sign-ins, reset tokens,
/// passwords, two-factor credentials, passkeys and attempt counters.
pub enum AnySignInStore {
    Memory(Box<gitvault_signin::memory::MemSignInStore>),
    Mysql(gitvault_store_mysql::signin::MysqlSignInStore),
}

mod signin {
    use gitvault_core::StorageError;
    use gitvault_signin::limits::{Counter, Limit};
    use gitvault_signin::model::{Passkey, PendingSignIn, ResetToken, TwoFactorRecord, WebSession};
    use gitvault_signin::SignInStore;

    use super::AnySignInStore;

    impl SignInStore for AnySignInStore {
        async fn password_hash(&self, user: u64) -> Result<Option<String>, StorageError> {
            match self {
                Self::Memory(m) => m.password_hash(user).await,
                Self::Mysql(s) => s.password_hash(user).await,
            }
        }

        async fn set_password_hash(&self, user: u64, hash: &str, now: u64) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.set_password_hash(user, hash, now).await,
                Self::Mysql(s) => s.set_password_hash(user, hash, now).await,
            }
        }

        async fn insert_session(&self, session: WebSession) -> Result<WebSession, StorageError> {
            match self {
                Self::Memory(m) => m.insert_session(session).await,
                Self::Mysql(s) => s.insert_session(session).await,
            }
        }

        async fn session_by_key(&self, hashed_key: &str) -> Result<Option<WebSession>, StorageError> {
            match self {
                Self::Memory(m) => m.session_by_key(hashed_key).await,
                Self::Mysql(s) => s.session_by_key(hashed_key).await,
            }
        }

        async fn session(&self, id: u64) -> Result<Option<WebSession>, StorageError> {
            match self {
                Self::Memory(m) => m.session(id).await,
                Self::Mysql(s) => s.session(id).await,
            }
        }

        async fn sessions_for_user(&self, user: u64) -> Result<Vec<WebSession>, StorageError> {
            match self {
                Self::Memory(m) => m.sessions_for_user(user).await,
                Self::Mysql(s) => s.sessions_for_user(user).await,
            }
        }

        async fn touch_session(&self, id: u64, now: u64, ip: &str) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.touch_session(id, now, ip).await,
                Self::Mysql(s) => s.touch_session(id, now, ip).await,
            }
        }

        async fn rotate_session(&self, id: u64, new_hashed_key: &str, sudo_until: Option<u64>) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.rotate_session(id, new_hashed_key, sudo_until).await,
                Self::Mysql(s) => s.rotate_session(id, new_hashed_key, sudo_until).await,
            }
        }

        async fn extend_sudo(&self, id: u64, sudo_until: u64) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.extend_sudo(id, sudo_until).await,
                Self::Mysql(s) => s.extend_sudo(id, sudo_until).await,
            }
        }

        async fn revoke_session(&self, id: u64, now: u64) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.revoke_session(id, now).await,
                Self::Mysql(s) => s.revoke_session(id, now).await,
            }
        }

        async fn revoke_user_sessions(&self, user: u64, except: Option<u64>, now: u64) -> Result<u64, StorageError> {
            match self {
                Self::Memory(m) => m.revoke_user_sessions(user, except, now).await,
                Self::Mysql(s) => s.revoke_user_sessions(user, except, now).await,
            }
        }

        async fn insert_pending(&self, pending: PendingSignIn) -> Result<PendingSignIn, StorageError> {
            match self {
                Self::Memory(m) => m.insert_pending(pending).await,
                Self::Mysql(s) => s.insert_pending(pending).await,
            }
        }

        async fn pending_by_handle(&self, hashed_handle: &str) -> Result<Option<PendingSignIn>, StorageError> {
            match self {
                Self::Memory(m) => m.pending_by_handle(hashed_handle).await,
                Self::Mysql(s) => s.pending_by_handle(hashed_handle).await,
            }
        }

        async fn fail_pending(&self, id: u64) -> Result<u32, StorageError> {
            match self {
                Self::Memory(m) => m.fail_pending(id).await,
                Self::Mysql(s) => s.fail_pending(id).await,
            }
        }

        async fn take_pending(&self, id: u64) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.take_pending(id).await,
                Self::Mysql(s) => s.take_pending(id).await,
            }
        }

        async fn delete_pending_for_user(&self, user: u64) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.delete_pending_for_user(user).await,
                Self::Mysql(s) => s.delete_pending_for_user(user).await,
            }
        }

        async fn replace_reset_token(&self, token: ResetToken) -> Result<ResetToken, StorageError> {
            match self {
                Self::Memory(m) => m.replace_reset_token(token).await,
                Self::Mysql(s) => s.replace_reset_token(token).await,
            }
        }

        async fn reset_token(&self, hashed_token: &str) -> Result<Option<ResetToken>, StorageError> {
            match self {
                Self::Memory(m) => m.reset_token(hashed_token).await,
                Self::Mysql(s) => s.reset_token(hashed_token).await,
            }
        }

        async fn mark_reset_two_factor(&self, id: u64, now: u64) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.mark_reset_two_factor(id, now).await,
                Self::Mysql(s) => s.mark_reset_two_factor(id, now).await,
            }
        }

        async fn reset_two_factor_at(&self, id: u64) -> Result<Option<u64>, StorageError> {
            match self {
                Self::Memory(m) => m.reset_two_factor_at(id).await,
                Self::Mysql(s) => s.reset_two_factor_at(id).await,
            }
        }

        async fn take_reset_token(&self, id: u64) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.take_reset_token(id).await,
                Self::Mysql(s) => s.take_reset_token(id).await,
            }
        }

        async fn delete_reset_tokens(&self, user: u64) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.delete_reset_tokens(user).await,
                Self::Mysql(s) => s.delete_reset_tokens(user).await,
            }
        }

        async fn two_factor(&self, user: u64) -> Result<Option<TwoFactorRecord>, StorageError> {
            match self {
                Self::Memory(m) => m.two_factor(user).await,
                Self::Mysql(s) => s.two_factor(user).await,
            }
        }

        async fn put_two_factor(&self, record: TwoFactorRecord) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.put_two_factor(record).await,
                Self::Mysql(s) => s.put_two_factor(record).await,
            }
        }

        async fn delete_two_factor(&self, user: u64) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.delete_two_factor(user).await,
                Self::Mysql(s) => s.delete_two_factor(user).await,
            }
        }

        async fn claim_totp_step(&self, user: u64, step: u64) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.claim_totp_step(user, step).await,
                Self::Mysql(s) => s.claim_totp_step(user, step).await,
            }
        }

        async fn set_recovery_codes(&self, user: u64, hashes: &[String]) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.set_recovery_codes(user, hashes).await,
                Self::Mysql(s) => s.set_recovery_codes(user, hashes).await,
            }
        }

        async fn consume_recovery_code(&self, user: u64, hash: &str, now: u64) -> Result<bool, StorageError> {
            match self {
                Self::Memory(m) => m.consume_recovery_code(user, hash, now).await,
                Self::Mysql(s) => s.consume_recovery_code(user, hash, now).await,
            }
        }

        async fn recovery_codes_left(&self, user: u64) -> Result<u32, StorageError> {
            match self {
                Self::Memory(m) => m.recovery_codes_left(user).await,
                Self::Mysql(s) => s.recovery_codes_left(user).await,
            }
        }

        async fn passkeys(&self, user: u64) -> Result<Vec<Passkey>, StorageError> {
            match self {
                Self::Memory(m) => m.passkeys(user).await,
                Self::Mysql(s) => s.passkeys(user).await,
            }
        }

        async fn insert_passkey(&self, key: Passkey) -> Result<Passkey, StorageError> {
            match self {
                Self::Memory(m) => m.insert_passkey(key).await,
                Self::Mysql(s) => s.insert_passkey(key).await,
            }
        }

        async fn delete_passkeys(&self, user: u64) -> Result<u64, StorageError> {
            match self {
                Self::Memory(m) => m.delete_passkeys(user).await,
                Self::Mysql(s) => s.delete_passkeys(user).await,
            }
        }

        async fn counter(&self, key: &str) -> Result<Counter, StorageError> {
            match self {
                Self::Memory(m) => m.counter(key).await,
                Self::Mysql(s) => s.counter(key).await,
            }
        }

        async fn hit(&self, key: &str, limit: &Limit, now: u64) -> Result<Counter, StorageError> {
            match self {
                Self::Memory(m) => m.hit(key, limit, now).await,
                Self::Mysql(s) => s.hit(key, limit, now).await,
            }
        }

        async fn clear_counter(&self, key: &str) -> Result<(), StorageError> {
            match self {
                Self::Memory(m) => m.clear_counter(key).await,
                Self::Mysql(s) => s.clear_counter(key).await,
            }
        }
    }
}
