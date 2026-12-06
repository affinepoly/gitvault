//! The classic protection record the API reads and writes, and its
//! projection onto `gitvault_core::protection::BranchProtection`.
//!
//! Ported from `packages/branch_protections/app/models/protected_branch.rb`
//! (columns from `db/repositories-structure.sql:398-431`). Core's model only
//! carries what enforcement needs; this record also keeps the settings the
//! API shows (review options, dismissal restrictions, push restriction
//! teams and apps, ...).

use std::collections::{HashMap, HashSet};

use gitvault_core::ids::RepoId;
use gitvault_core::protection::{BranchProtection, Enforcement, PullRequestRule};

/// `ProtectedBranch::LEVELS` (`protected_branch.rb:59`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Off,
    NonAdmins,
    Everyone,
}

impl Level {
    pub fn enabled(self) -> bool {
        self != Level::Off
    }
    /// `required_status_checks_enforcement_level` as the deprecated branch
    /// payload shows it.
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Off => "off",
            Level::NonAdmins => "non_admins",
            Level::Everyone => "everyone",
        }
    }
    fn enforcement(self) -> Option<Enforcement> {
        match self {
            Level::Off => None,
            Level::NonAdmins => Some(Enforcement::NonAdmins),
            Level::Everyone => Some(Enforcement::Everyone),
        }
    }
}

/// Users, teams and apps (integrations) by id, in insertion order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActorSet {
    pub users: Vec<u64>,
    pub teams: Vec<u64>,
    pub apps: Vec<u64>,
}

impl ActorSet {
    pub fn len(&self) -> usize {
        self.users.len() + self.teams.len() + self.apps.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// One `required_status_checks` row: a context and the app that must
/// report it (`integration_id`, `NULL` for any source).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusCheck {
    pub context: String,
    pub app_id: Option<u64>,
}

/// `ProtectedBranch::MAX_AUTHORIZED_ACTORS` (`protected_branch.rb:32`).
pub const MAX_AUTHORIZED_ACTORS: usize = 100;
/// `ProtectedBranch::DEFAULT_REQUIRED_APPROVING_REVIEW_COUNT`.
pub const DEFAULT_REQUIRED_APPROVING_REVIEW_COUNT: u32 = 1;
/// `ProtectedBranch::MAX_REQUIRED_APPROVING_REVIEW_COUNT`.
pub const MAX_REQUIRED_APPROVING_REVIEW_COUNT: u32 = 255;
/// `TooManyPermittedActors` message (`protected_branch.rb:1052`).
pub const TOO_MANY_ACTORS: &str = "Only 100 users, teams, and apps can be specified.";

/// A `protected_branches` row with its children (required status checks,
/// review dismissal allowances, branch actor allowances, and the
/// authorized-actor abilities).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtectionRecord {
    /// 0 until stored.
    pub id: u64,
    pub repo: RepoId,
    /// Branch name or pattern, without `refs/heads/`.
    pub name: String,
    pub creator_id: u64,
    pub created_at: i64,
    pub updated_at: i64,

    pub required_status_checks_level: Level,
    /// `strict_required_status_checks_policy` (column default true).
    pub strict: bool,
    /// In id order.
    pub status_checks: Vec<StatusCheck>,

    pub pull_request_reviews_level: Level,
    pub dismiss_stale_reviews_on_push: bool,
    pub require_code_owner_review: bool,
    pub required_approving_review_count: u32,
    pub require_last_push_approval: bool,
    pub ignore_approvals_from_contributors: bool,
    pub authorized_dismissal_actors_only: bool,
    pub dismissal_actors: ActorSet,
    /// `branch_actor_allowances` with policy `pull_request`.
    pub pull_request_allowances: ActorSet,
    /// `branch_actor_allowances` with policy `force_push`.
    pub force_push_allowances: ActorSet,

    pub signature_level: Level,
    pub linear_history_level: Level,
    pub block_force_pushes_level: Level,
    pub block_deletions_level: Level,
    pub merge_queue_level: Level,
    pub required_deployments_level: Level,
    pub required_deployment_environments: Vec<String>,
    pub review_thread_resolution_level: Level,
    pub lock_branch_level: Level,
    pub lock_allows_fetch_and_merge: bool,
    pub create_protected: bool,
    pub admin_enforced: bool,

    /// Push restrictions are on (`authorized_actors_only`).
    pub authorized_actors_only: bool,
    /// Who may push when restricted (abilities on the protected branch).
    pub authorized: ActorSet,
}

impl ProtectionRecord {
    /// A new row with the column defaults.
    pub fn new(repo: RepoId, name: impl Into<String>, creator_id: u64) -> Self {
        Self {
            id: 0,
            repo,
            name: name.into(),
            creator_id,
            created_at: 0,
            updated_at: 0,
            required_status_checks_level: Level::Off,
            strict: true,
            status_checks: Vec::new(),
            pull_request_reviews_level: Level::Off,
            dismiss_stale_reviews_on_push: false,
            require_code_owner_review: false,
            required_approving_review_count: DEFAULT_REQUIRED_APPROVING_REVIEW_COUNT,
            require_last_push_approval: false,
            ignore_approvals_from_contributors: false,
            authorized_dismissal_actors_only: false,
            dismissal_actors: ActorSet::default(),
            pull_request_allowances: ActorSet::default(),
            force_push_allowances: ActorSet::default(),
            signature_level: Level::Off,
            linear_history_level: Level::Off,
            block_force_pushes_level: Level::Everyone,
            block_deletions_level: Level::Everyone,
            merge_queue_level: Level::Off,
            required_deployments_level: Level::Off,
            required_deployment_environments: Vec::new(),
            review_thread_resolution_level: Level::Off,
            lock_branch_level: Level::Off,
            lock_allows_fetch_and_merge: false,
            create_protected: false,
            admin_enforced: false,
            authorized_actors_only: false,
            authorized: ActorSet::default(),
        }
    }

    /// `CONTAINS_WILDCARD` (`protected_branch.rb:386`).
    pub fn is_wildcard(&self) -> bool {
        self.name.contains(['*', '?', '\\', '['])
    }

    /// `admin_enforced?` (`protected_branch.rb:940`).
    pub fn admin_enforced(&self) -> bool {
        self.admin_enforced
            || [
                self.required_status_checks_level,
                self.pull_request_reviews_level,
                self.signature_level,
                self.linear_history_level,
                self.required_deployments_level,
                self.review_thread_resolution_level,
                self.merge_queue_level,
                self.lock_branch_level,
            ]
            .contains(&Level::Everyone)
    }

    /// `enabled_enforcement_level` (`protected_branch.rb:1578`).
    fn enabled_level(&self, non_admins_possible: bool) -> Level {
        if !non_admins_possible || self.admin_enforced() {
            Level::Everyone
        } else {
            Level::NonAdmins
        }
    }

    /// `admin_enforced=` (`protected_branch.rb:755`).
    pub fn set_admin_enforced(&mut self, value: bool) {
        let to = if value { Level::Everyone } else { Level::NonAdmins };
        for l in [
            &mut self.pull_request_reviews_level,
            &mut self.required_status_checks_level,
            &mut self.signature_level,
            &mut self.linear_history_level,
            &mut self.required_deployments_level,
            &mut self.review_thread_resolution_level,
            &mut self.merge_queue_level,
            &mut self.lock_branch_level,
        ] {
            if l.enabled() {
                *l = to;
            }
        }
        self.admin_enforced = value;
    }

    /// `update_required_status_checks` (`protected_branch.rb:438`). `checks`
    /// wins over `contexts`. App ids for plain contexts are not inferred
    /// from recent statuses (see the crate docs).
    pub fn update_required_status_checks(
        &mut self,
        include_admins: Option<bool>,
        strict: Option<bool>,
        contexts: Option<Vec<String>>,
        checks: Option<Vec<StatusCheck>>,
    ) {
        if let Some(inc) = include_admins {
            self.required_status_checks_level = if inc { Level::Everyone } else { Level::NonAdmins };
            self.admin_enforced = inc;
        }
        if !self.required_status_checks_level.enabled() {
            self.required_status_checks_level = Level::NonAdmins;
        }
        if let Some(s) = strict {
            self.strict = s;
        }
        if let Some(checks) = checks {
            self.replace_statuses(checks);
        } else if let Some(contexts) = contexts {
            self.replace_status_contexts(&contexts);
        }
    }

    /// `replace_statuses` (`protected_branch.rb:353`): existing contexts are
    /// updated in place, new ones appended, missing ones removed.
    fn replace_statuses(&mut self, checks: Vec<StatusCheck>) {
        let wanted: Vec<&str> = checks.iter().map(|c| c.context.as_str()).collect();
        let mut kept: Vec<StatusCheck> = Vec::new();
        for existing in &self.status_checks {
            if let Some(c) = checks.iter().find(|c| c.context == existing.context) {
                kept.push(c.clone());
            } else if !wanted.contains(&existing.context.as_str()) {
                continue;
            }
        }
        for c in checks {
            if !kept.iter().any(|k| k.context == c.context) {
                kept.push(c);
            }
        }
        self.status_checks = kept;
    }

    /// `replace_status_contexts` (`protected_branch.rb:336`).
    pub fn replace_status_contexts(&mut self, contexts: &[String]) {
        self.status_checks.retain(|c| contexts.contains(&c.context));
        self.create_required_status_checks(contexts);
    }

    /// `create_required_status_checks` (`protected_branch.rb:405`). A context
    /// already present is not duplicated (the unique index would refuse it;
    /// legacy answers 422, see `add_contexts`).
    pub fn create_required_status_checks(&mut self, contexts: &[String]) {
        for c in contexts {
            if !self.status_checks.iter().any(|s| &s.context == c) {
                self.status_checks.push(StatusCheck { context: c.clone(), app_id: None });
            }
        }
    }

    /// `destroy_required_status_checks` (`protected_branch.rb:420`).
    pub fn destroy_required_status_checks(&mut self, contexts: &[String]) {
        self.status_checks.retain(|c| !contexts.contains(&c.context));
    }

    /// `clear_required_status_checks` (`protected_branch.rb:454`).
    pub fn clear_required_status_checks(&mut self) {
        self.strict = true;
        self.required_status_checks_level = Level::Off;
        self.status_checks.clear();
    }

    /// `clear_required_pull_request_reviews` (`protected_branch.rb:540`).
    pub fn clear_required_pull_request_reviews(&mut self) {
        self.pull_request_reviews_level = Level::Off;
        self.dismiss_stale_reviews_on_push = false;
        self.require_code_owner_review = false;
        self.required_approving_review_count = DEFAULT_REQUIRED_APPROVING_REVIEW_COUNT;
        self.ignore_approvals_from_contributors = false;
        self.require_last_push_approval = false;
        self.clear_dismissal_restrictions();
        self.pull_request_allowances = ActorSet::default();
    }

    pub fn clear_dismissal_restrictions(&mut self) {
        self.dismissal_actors = ActorSet::default();
        self.authorized_dismissal_actors_only = false;
    }

    /// The scalar part of `enable_required_pull_request_reviews`
    /// (`protected_branch.rb:471-505`).
    pub fn enable_required_pull_request_reviews(
        &mut self,
        dismiss_stale_reviews: Option<bool>,
        require_code_owner_reviews: Option<bool>,
        required_approving_review_count: Option<u32>,
        require_last_push_approval: Option<bool>,
    ) {
        if !self.pull_request_reviews_level.enabled() {
            self.pull_request_reviews_level = self.enabled_level(true);
        }
        if let Some(v) = dismiss_stale_reviews {
            self.dismiss_stale_reviews_on_push = v;
        }
        if let Some(v) = require_code_owner_reviews {
            self.require_code_owner_review = v;
        }
        if let Some(v) = required_approving_review_count {
            self.required_approving_review_count = v;
        }
        if let Some(v) = require_last_push_approval {
            self.require_last_push_approval = v;
        }
    }

    pub fn enable_required_signatures(&mut self) {
        self.signature_level = self.enabled_level(true);
    }
    pub fn clear_required_signatures(&mut self) {
        self.signature_level = Level::Off;
    }
    pub fn set_required_linear_history(&mut self, on: bool) {
        self.linear_history_level = if on { self.enabled_level(true) } else { Level::Off };
    }
    /// Force pushes and deletions are everyone or no one (`protected_branch.rb:600-635`).
    pub fn set_block_force_pushes(&mut self, on: bool) {
        self.block_force_pushes_level = if on { self.enabled_level(false) } else { Level::Off };
    }
    pub fn set_block_deletions(&mut self, on: bool) {
        self.block_deletions_level = if on { self.enabled_level(false) } else { Level::Off };
    }
    pub fn set_review_thread_resolution(&mut self, on: bool) {
        self.review_thread_resolution_level = if on { self.enabled_level(true) } else { Level::Off };
    }
    /// `enable_lock_branch` / `clear_lock_branch` (`protected_branch.rb:609-617`).
    pub fn set_lock_branch(&mut self, on: bool) {
        if on {
            self.lock_branch_level = self.enabled_level(true);
        } else {
            self.lock_branch_level = Level::Off;
            self.lock_allows_fetch_and_merge = false;
        }
    }

    /// `replace_authorized_actors` (`protected_branch.rb:1042`): turns
    /// restrictions on with exactly these actors.
    pub fn replace_authorized_actors(&mut self, actors: ActorSet) -> Result<(), &'static str> {
        if actors.len() > MAX_AUTHORIZED_ACTORS {
            return Err(TOO_MANY_ACTORS);
        }
        self.authorized_actors_only = true;
        self.authorized = actors;
        Ok(())
    }

    /// `clear_restrictions` (`protected_branch.rb:709`).
    pub fn clear_restrictions(&mut self) {
        self.authorized_actors_only = false;
        self.authorized = ActorSet::default();
    }

    /// `sync_create_protected` (`protected_branch.rb:1563`), a
    /// `before_validation` hook: creations are only blocked with push
    /// restrictions.
    pub fn sync_create_protected(&mut self) {
        if !self.authorized_actors_only {
            self.create_protected = false;
        }
    }

    /// A copy under another name, for `deep_copy_as!`
    /// (`protected_branch.rb:1363`): settings, allowances, status check
    /// contexts (without their app ids, as legacy copies only `context`) and
    /// push restrictions.
    pub fn deep_copy_as(&self, name: &str, creator_id: u64) -> Self {
        let mut c = self.clone();
        c.id = 0;
        c.name = name.to_owned();
        c.creator_id = creator_id;
        for s in &mut c.status_checks {
            s.app_id = None;
        }
        c
    }

    /// `has_authorized_actors?` (`protected_branch.rb:1009`): only for
    /// organization repositories.
    pub fn has_authorized_actors(&self, in_organization: bool) -> bool {
        self.authorized_actors_only && in_organization
    }

    /// `restricted_dismissed_reviews?` (`protected_branch.rb:1001`).
    pub fn restricted_dismissed_reviews(&self, in_organization: bool) -> bool {
        self.authorized_dismissal_actors_only && in_organization
    }

    /// The core model that enforcement reads. Team and app members of
    /// allowances and push restrictions are not expanded here: only user ids
    /// are carried (a MySQL adapter expands teams through abilities, as
    /// legacy does).
    pub fn to_core(&self) -> BranchProtection {
        let mut p = BranchProtection::new(self.id, self.name.clone());
        p.create_protected = self.create_protected;
        p.required_linear_history = self.linear_history_level.enforcement();
        p.merge_queue = self.merge_queue_level.enforcement();
        p.required_review_thread_resolution = self.review_thread_resolution_level.enforcement();
        p.required_deployments = self
            .required_deployments_level
            .enforcement()
            .map(|e| (e, self.required_deployment_environments.clone()));
        p.required_signatures = self.signature_level.enforcement();
        p.pull_request = self.pull_request_reviews_level.enforcement().map(|e| PullRequestRule {
            enforcement: e,
            allowances: self.pull_request_allowances.users.iter().copied().collect(),
        });
        p.required_status_checks = self
            .required_status_checks_level
            .enforcement()
            .map(|e| (e, self.status_checks.iter().map(|c| c.context.clone()).collect()));
        p.strict_required_status_checks = self.strict;
        p.required_status_check_apps = self
            .status_checks
            .iter()
            .filter_map(|c| c.app_id.map(|a| (c.context.clone(), a)))
            .collect::<HashMap<_, _>>();
        p.block_force_pushes = self
            .block_force_pushes_level
            .enabled()
            .then(|| self.force_push_allowances.users.iter().copied().collect::<HashSet<_>>());
        p.block_deletions = self.block_deletions_level.enabled();
        p.lock_branch = self.lock_branch_level.enforcement();
        p.authorized_actors = self.authorized_actors_only.then(|| self.authorized.users.iter().copied().collect());
        p
    }
}

/// The protection that governs `branch`: exact names before wildcards, then
/// the lowest id (`Git::Ref#protected_branch`, the same order as
/// `gitvault_core::protection::select`).
pub fn governing<'a>(records: &'a [ProtectionRecord], branch: &str) -> Option<&'a ProtectionRecord> {
    let qualified = format!("refs/heads/{branch}");
    let mut ordered: Vec<&ProtectionRecord> = records.iter().collect();
    ordered.sort_by_key(|p| (p.is_wildcard(), p.id));
    ordered.into_iter().find(|p| {
        if p.is_wildcard() {
            gitvault_core::protection::fnmatch_pathname(&format!("refs/heads/{}", p.name), &qualified)
        } else {
            p.name == branch
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> RepoId {
        RepoId::new(1).unwrap()
    }

    #[test]
    fn defaults_block_force_pushes_and_deletions() {
        let p = ProtectionRecord::new(repo(), "main", 1);
        let core = p.to_core();
        assert!(core.block_deletions);
        assert!(core.block_force_pushes.is_some());
        assert!(core.required_status_checks.is_none());
        assert!(core.strict_required_status_checks);
    }

    #[test]
    fn admin_enforcement_moves_enabled_levels() {
        let mut p = ProtectionRecord::new(repo(), "main", 1);
        p.enable_required_signatures();
        assert_eq!(p.signature_level, Level::NonAdmins);
        p.set_admin_enforced(true);
        assert_eq!(p.signature_level, Level::Everyone);
        assert_eq!(p.linear_history_level, Level::Off);
        p.set_required_linear_history(true);
        assert_eq!(p.linear_history_level, Level::Everyone);
        p.set_admin_enforced(false);
        assert!(!p.admin_enforced());
        assert_eq!(p.linear_history_level, Level::NonAdmins);
    }

    #[test]
    fn governing_prefers_exact_then_lowest_id() {
        let mut a = ProtectionRecord::new(repo(), "rel*", 1);
        a.id = 5;
        let mut b = ProtectionRecord::new(repo(), "r*", 1);
        b.id = 3;
        let mut c = ProtectionRecord::new(repo(), "release", 1);
        c.id = 9;
        let all = vec![a, b, c];
        assert_eq!(governing(&all, "release").unwrap().id, 9);
        assert_eq!(governing(&all, "relx").unwrap().id, 3);
        assert!(governing(&all, "main").is_none());
        assert!(governing(&all, "r/x").is_none());
    }

    #[test]
    fn replace_statuses_updates_in_place() {
        let mut p = ProtectionRecord::new(repo(), "main", 1);
        p.update_required_status_checks(None, Some(false), Some(vec!["a".into(), "b".into()]), None);
        assert_eq!(p.required_status_checks_level, Level::NonAdmins);
        p.update_required_status_checks(
            None,
            None,
            None,
            Some(vec![StatusCheck { context: "c".into(), app_id: Some(7) }, StatusCheck { context: "b".into(), app_id: None }]),
        );
        let got: Vec<_> = p.status_checks.iter().map(|c| (c.context.as_str(), c.app_id)).collect();
        assert_eq!(got, vec![("b", None), ("c", Some(7))]);
        assert!(!p.strict);
    }
}
