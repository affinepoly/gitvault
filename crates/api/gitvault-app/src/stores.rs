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
