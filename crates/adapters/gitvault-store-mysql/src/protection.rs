//! MySQL implementation of `gitvault_core::ports::ProtectionStore`, reading the
//! legacy classic branch protection tables (DDL in
//! `schemas/branch_protections/`).
//!
//! Legacy sources (`/work/decoded`):
//! - `packages/branch_protections/app/models/protected_branch.rb:60-64`
//!   `LEVELS = { off: 0, non_admins: 1, everyone: 2 }`, used by every
//!   `*_enforcement_level` enum (`:67-85`).
//! - `packages/branch_protections/app/models/branch_actor_allowance.rb:12-15`
//!   `TYPES = { pull_request: 0, force_push: 1 }` (`policy` column).
//! - `packages/app_security/app/models/ability.rb:54`
//!   `enum :priority, { indirect: 0, direct: 1 }`.
//! - `protected_branch.rb:1229-1238` `authorized_user_ids`: direct `User`
//!   abilities whose subject is the protected branch.
//! - `protected_branch.rb:225-275` `generate_rules`: which rule exists for
//!   which column (`*_enabled?` = level is not `off`, `:889-931`).
//!
//! Every gap is resolved toward **fail closed**: allowances and authorized
//! actors that are not plain users (teams, integrations, deploy keys) are
//! dropped, so they never grant a bypass the rewrite cannot verify. Unknown
//! enum integers and non-UTF-8 names are storage errors, not guesses.

use std::collections::{HashMap, HashSet};

use gitvault_core::error::StorageError;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::ProtectionStore;
use gitvault_core::protection::{BranchProtection, Enforcement, PullRequestRule};
use sqlx::{MySqlPool, Row};

/// Legacy `ProtectedBranch::LEVELS` (`protected_branch.rb:60-64`).
pub mod level {
    pub const OFF: i32 = 0;
    pub const NON_ADMINS: i32 = 1;
    pub const EVERYONE: i32 = 2;
}

/// Legacy `BranchActorAllowance::TYPES` (`branch_actor_allowance.rb:12-15`).
pub mod policy {
    pub const PULL_REQUEST: i32 = 0;
    pub const FORCE_PUSH: i32 = 1;
}

/// Legacy `Ability.priorities[:direct]` (`ability.rb:54`).
const ABILITY_PRIORITY_DIRECT: u8 = 1;

/// The `protected_branches` columns the rule engine reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtectedBranchRow {
    pub id: u64,
    pub name: Vec<u8>,
    pub create_protected: bool,
    pub authorized_actors_only: bool,
    pub required_status_checks_enforcement_level: i32,
    pub strict_required_status_checks_policy: bool,
    pub block_force_pushes_enforcement_level: i32,
    pub block_deletions_enforcement_level: i32,
    pub pull_request_reviews_enforcement_level: i32,
    pub signature_requirement_enforcement_level: i32,
    pub linear_history_requirement_enforcement_level: i32,
    pub merge_queue_enforcement_level: i32,
    pub required_deployments_enforcement_level: i32,
    pub required_review_thread_resolution_enforcement_level: i32,
    pub lock_branch_enforcement_level: i32,
}

/// Child rows of one protected branch, already filtered to what maps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProtectionChildren {
    /// `required_status_checks.context`, ordered by id (legacy `has_many ... order("id")`).
    pub status_check_contexts: Vec<Vec<u8>>,
    /// `required_status_checks.integration_id` where set, by context.
    pub status_check_integrations: Vec<(Vec<u8>, u64)>,
    /// `required_deployments.environment`, ordered by id.
    pub deployment_environments: Vec<String>,
    /// `branch_actor_allowances` with `actor_type = 'User'` and policy `pull_request`.
    pub pull_request_allowances: HashSet<u64>,
    /// `branch_actor_allowances` with `actor_type = 'User'` and policy `force_push`.
    pub force_push_allowances: HashSet<u64>,
    /// Direct `User` abilities on the protected branch.
    pub authorized_users: HashSet<u64>,
}

/// `off` -> `None`; `non_admins`/`everyone` -> `Some`. Anything else is an error.
pub fn enforcement(column: &str, value: i32) -> Result<Option<Enforcement>, StorageError> {
    match value {
        level::OFF => Ok(None),
        level::NON_ADMINS => Ok(Some(Enforcement::NonAdmins)),
        level::EVERYONE => Ok(Some(Enforcement::Everyone)),
        other => Err(StorageError::Other(format!("protected_branches.{column}: unknown enforcement level {other}"))),
    }
}

fn utf8(column: &str, id: u64, bytes: Vec<u8>) -> Result<String, StorageError> {
    String::from_utf8(bytes).map_err(|_| StorageError::Other(format!("{column} of protected branch {id} is not UTF-8")))
}

/// Maps one legacy row and its children to the domain model.
pub fn to_model(row: ProtectedBranchRow, children: ProtectionChildren) -> Result<BranchProtection, StorageError> {
    let id = row.id;
    let mut p = BranchProtection::new(id, utf8("protected_branches.name", id, row.name)?);
    p.create_protected = row.create_protected;
    p.required_linear_history = enforcement("linear_history_requirement_enforcement_level", row.linear_history_requirement_enforcement_level)?;
    p.merge_queue = enforcement("merge_queue_enforcement_level", row.merge_queue_enforcement_level)?;
    p.required_review_thread_resolution = enforcement(
        "required_review_thread_resolution_enforcement_level",
        row.required_review_thread_resolution_enforcement_level,
    )?;
    p.required_deployments = enforcement("required_deployments_enforcement_level", row.required_deployments_enforcement_level)?
        .map(|e| (e, children.deployment_environments));
    p.required_signatures = enforcement("signature_requirement_enforcement_level", row.signature_requirement_enforcement_level)?;
    p.pull_request = enforcement("pull_request_reviews_enforcement_level", row.pull_request_reviews_enforcement_level)?
        .map(|e| PullRequestRule { enforcement: e, allowances: children.pull_request_allowances });
    p.required_status_checks = match enforcement("required_status_checks_enforcement_level", row.required_status_checks_enforcement_level)? {
        None => None,
        Some(e) => {
            let contexts = children
                .status_check_contexts
                .into_iter()
                .map(|c| utf8("required_status_checks.context", id, c))
                .collect::<Result<Vec<_>, _>>()?;
            Some((e, contexts))
        }
    };
    p.strict_required_status_checks = row.strict_required_status_checks_policy;
    for (ctx, app) in children.status_check_integrations {
        p.required_status_check_apps.insert(utf8("required_status_checks.context", id, ctx)?, app);
    }
    // The non_fast_forward and deletion rules ignore the level's value
    // (`enabled_enforcement_level(non_admins_possible: false)`, :606, :628);
    // only `off` versus not-`off` matters, but unknown values still fail.
    p.block_force_pushes = enforcement("block_force_pushes_enforcement_level", row.block_force_pushes_enforcement_level)?
        .map(|_| children.force_push_allowances);
    p.block_deletions = enforcement("block_deletions_enforcement_level", row.block_deletions_enforcement_level)?.is_some();
    p.lock_branch = enforcement("lock_branch_enforcement_level", row.lock_branch_enforcement_level)?;
    // Legacy `has_authorized_actors?` (:1009) also requires the repository to
    // be organization-owned; that is not checked here (fail closed).
    p.authorized_actors = row.authorized_actors_only.then_some(children.authorized_users);
    Ok(p)
}

/// Reads protections from the `repositories` cluster and push restrictions
/// from the `abilities` cluster. Pass the same pool twice if both keyspaces
/// live in one database.
#[derive(Clone)]
pub struct MysqlProtectionStore {
    repositories: MySqlPool,
    abilities: MySqlPool,
}

fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}

impl MysqlProtectionStore {
    pub fn new(repositories: MySqlPool, abilities: MySqlPool) -> Self {
        Self { repositories, abilities }
    }

    async fn load(&self, repo: RepoId) -> Result<Vec<BranchProtection>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, name, create_protected, authorized_actors_only, \
             required_status_checks_enforcement_level, strict_required_status_checks_policy, \
             block_force_pushes_enforcement_level, \
             block_deletions_enforcement_level, pull_request_reviews_enforcement_level, \
             signature_requirement_enforcement_level, linear_history_requirement_enforcement_level, \
             merge_queue_enforcement_level, required_deployments_enforcement_level, \
             required_review_thread_resolution_enforcement_level, lock_branch_enforcement_level \
             FROM protected_branches WHERE repository_id = ? ORDER BY id",
        )
        .bind(repo.get())
        .fetch_all(&self.repositories)
        .await
        .map_err(|e| map("protected_branches", &e))?;

        let mut branches = Vec::with_capacity(rows.len());
        for r in &rows {
            branches.push(decode_branch(r).map_err(|e| map("protected_branches", &e))?);
        }
        if branches.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<u64> = branches.iter().map(|b| b.id).collect();
        let mut children: HashMap<u64, ProtectionChildren> = ids.iter().map(|id| (*id, ProtectionChildren::default())).collect();
        let in_list = placeholders(ids.len());

        // The statements below interpolate only `?` placeholders.
        let sql = format!("SELECT protected_branch_id, context, integration_id FROM required_status_checks WHERE protected_branch_id IN ({in_list}) ORDER BY id");
        for r in self.fetch(&self.repositories, &sql, &ids, &[], "required_status_checks").await? {
            let (bid, ctx): (u64, Vec<u8>) = pair(&r, "context").map_err(|e| map("required_status_checks", &e))?;
            let app: Option<u64> = r.try_get("integration_id").map_err(|e| map("required_status_checks", &e))?;
            if let Some(c) = children.get_mut(&bid) {
                if let Some(app) = app {
                    c.status_check_integrations.push((ctx.clone(), app));
                }
                c.status_check_contexts.push(ctx);
            }
        }

        let sql = format!("SELECT protected_branch_id, environment FROM required_deployments WHERE protected_branch_id IN ({in_list}) ORDER BY id");
        for r in self.fetch(&self.repositories, &sql, &ids, &[], "required_deployments").await? {
            let (bid, env): (u64, String) = pair(&r, "environment").map_err(|e| map("required_deployments", &e))?;
            if let Some(c) = children.get_mut(&bid) {
                c.deployment_environments.push(env);
            }
        }

        let sql = format!(
            "SELECT protected_branch_id, actor_id, policy FROM branch_actor_allowances \
             WHERE repository_id = ? AND actor_type = 'User' AND protected_branch_id IN ({in_list})"
        );
        for r in self.fetch(&self.repositories, &sql, &ids, &[repo.get()], "branch_actor_allowances").await? {
            let decode = || -> Result<(u64, u64, i32), sqlx::Error> {
                Ok((r.try_get("protected_branch_id")?, r.try_get("actor_id")?, r.try_get("policy")?))
            };
            let (bid, actor, pol) = decode().map_err(|e| map("branch_actor_allowances", &e))?;
            let Some(c) = children.get_mut(&bid) else { continue };
            match pol {
                policy::PULL_REQUEST => c.pull_request_allowances.insert(actor),
                policy::FORCE_PUSH => c.force_push_allowances.insert(actor),
                other => return Err(StorageError::Other(format!("branch_actor_allowances.policy: unknown policy {other}"))),
            };
        }

        let restricted: Vec<u64> = branches.iter().filter(|b| b.authorized_actors_only).map(|b| b.id).collect();
        if !restricted.is_empty() {
            let sql = format!(
                "SELECT subject_id, actor_id FROM abilities \
                 WHERE subject_type = 'ProtectedBranch' AND actor_type = 'User' AND priority = {ABILITY_PRIORITY_DIRECT} \
                 AND subject_id IN ({})",
                placeholders(restricted.len())
            );
            for r in self.fetch(&self.abilities, &sql, &restricted, &[], "abilities").await? {
                let decode = || -> Result<(u64, u64), sqlx::Error> { Ok((r.try_get("subject_id")?, r.try_get("actor_id")?)) };
                let (bid, actor) = decode().map_err(|e| map("abilities", &e))?;
                if let Some(c) = children.get_mut(&bid) {
                    c.authorized_users.insert(actor);
                }
            }
        }

        branches
            .into_iter()
            .map(|b| {
                let c = children.remove(&b.id).unwrap_or_default();
                to_model(b, c)
            })
            .collect()
    }

    /// Runs `sql`, binding `leading` then `ids`.
    async fn fetch(
        &self,
        pool: &MySqlPool,
        sql: &str,
        ids: &[u64],
        leading: &[u64],
        table: &'static str,
    ) -> Result<Vec<sqlx::mysql::MySqlRow>, StorageError> {
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()));
        for v in leading.iter().chain(ids) {
            q = q.bind(*v);
        }
        q.fetch_all(pool).await.map_err(|e| map(table, &e))
    }
}

fn map(table: &'static str, e: &sqlx::Error) -> StorageError {
    crate::map_error(e, table)
}

fn pair<T>(r: &sqlx::mysql::MySqlRow, col: &str) -> Result<(u64, T), sqlx::Error>
where
    T: for<'r> sqlx::Decode<'r, sqlx::MySql> + sqlx::Type<sqlx::MySql>,
{
    Ok((r.try_get("protected_branch_id")?, r.try_get(col)?))
}

fn decode_branch(r: &sqlx::mysql::MySqlRow) -> Result<ProtectedBranchRow, sqlx::Error> {
    Ok(ProtectedBranchRow {
        id: r.try_get("id")?,
        name: r.try_get("name")?,
        create_protected: r.try_get("create_protected")?,
        authorized_actors_only: r.try_get("authorized_actors_only")?,
        required_status_checks_enforcement_level: r.try_get("required_status_checks_enforcement_level")?,
        strict_required_status_checks_policy: r.try_get("strict_required_status_checks_policy")?,
        block_force_pushes_enforcement_level: r.try_get("block_force_pushes_enforcement_level")?,
        block_deletions_enforcement_level: r.try_get("block_deletions_enforcement_level")?,
        pull_request_reviews_enforcement_level: r.try_get("pull_request_reviews_enforcement_level")?,
        signature_requirement_enforcement_level: r.try_get("signature_requirement_enforcement_level")?,
        linear_history_requirement_enforcement_level: r.try_get("linear_history_requirement_enforcement_level")?,
        merge_queue_enforcement_level: r.try_get("merge_queue_enforcement_level")?,
        required_deployments_enforcement_level: r.try_get("required_deployments_enforcement_level")?,
        required_review_thread_resolution_enforcement_level: r.try_get("required_review_thread_resolution_enforcement_level")?,
        lock_branch_enforcement_level: r.try_get("lock_branch_enforcement_level")?,
    })
}

impl ProtectionStore for MysqlProtectionStore {
    fn protections(&self, repo: RepoId) -> impl std::future::Future<Output = Result<Vec<BranchProtection>, StorageError>> + Send + '_ {
        self.load(repo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row as legacy creates it with defaults (`repositories-structure.sql:398-431`):
    /// block_force_pushes and block_deletions default to 2, everything else 0.
    fn default_row() -> ProtectedBranchRow {
        ProtectedBranchRow {
            id: 7,
            name: b"main".to_vec(),
            create_protected: false,
            authorized_actors_only: false,
            required_status_checks_enforcement_level: 0,
            strict_required_status_checks_policy: true,
            block_force_pushes_enforcement_level: 2,
            block_deletions_enforcement_level: 2,
            pull_request_reviews_enforcement_level: 0,
            signature_requirement_enforcement_level: 0,
            linear_history_requirement_enforcement_level: 0,
            merge_queue_enforcement_level: 0,
            required_deployments_enforcement_level: 0,
            required_review_thread_resolution_enforcement_level: 0,
            lock_branch_enforcement_level: 0,
        }
    }

    #[test]
    fn default_row_blocks_force_pushes_and_deletions_only() {
        let p = to_model(default_row(), ProtectionChildren::default()).unwrap();
        let mut want = BranchProtection::new(7, "main");
        want.block_force_pushes = Some(HashSet::new());
        want.block_deletions = true;
        assert_eq!(p, want);
    }

    #[test]
    fn levels_map_to_enforcement() {
        assert_eq!(enforcement("x", 0).unwrap(), None);
        assert_eq!(enforcement("x", 1).unwrap(), Some(Enforcement::NonAdmins));
        assert_eq!(enforcement("x", 2).unwrap(), Some(Enforcement::Everyone));
        assert!(enforcement("x", 3).is_err());
        assert!(enforcement("x", -1).is_err());
    }

    #[test]
    fn every_column_maps_to_its_rule() {
        let row = ProtectedBranchRow {
            name: b"release/*".to_vec(),
            create_protected: true,
            authorized_actors_only: true,
            required_status_checks_enforcement_level: 2,
            block_force_pushes_enforcement_level: 1,
            block_deletions_enforcement_level: 0,
            pull_request_reviews_enforcement_level: 1,
            signature_requirement_enforcement_level: 2,
            linear_history_requirement_enforcement_level: 1,
            merge_queue_enforcement_level: 2,
            required_deployments_enforcement_level: 1,
            required_review_thread_resolution_enforcement_level: 2,
            lock_branch_enforcement_level: 1,
            ..default_row()
        };
        let children = ProtectionChildren {
            status_check_contexts: vec![b"ci".to_vec(), b"lint".to_vec()],
            status_check_integrations: vec![(b"lint".to_vec(), 9)],
            deployment_environments: vec!["staging".into()],
            pull_request_allowances: HashSet::from([3]),
            force_push_allowances: HashSet::from([4]),
            authorized_users: HashSet::from([5, 6]),
        };
        let p = to_model(row, children).unwrap();
        assert_eq!(p.pattern, "release/*");
        assert!(p.create_protected);
        assert_eq!(p.required_status_checks, Some((Enforcement::Everyone, vec!["ci".into(), "lint".into()])));
        assert_eq!(p.required_status_check_apps, HashMap::from([("lint".to_owned(), 9)]));
        assert!(p.strict_required_status_checks);
        assert_eq!(p.block_force_pushes, Some(HashSet::from([4])));
        assert!(!p.block_deletions);
        assert_eq!(p.pull_request, Some(PullRequestRule { enforcement: Enforcement::NonAdmins, allowances: HashSet::from([3]) }));
        assert_eq!(p.required_signatures, Some(Enforcement::Everyone));
        assert_eq!(p.required_linear_history, Some(Enforcement::NonAdmins));
        assert_eq!(p.merge_queue, Some(Enforcement::Everyone));
        assert_eq!(p.required_deployments, Some((Enforcement::NonAdmins, vec!["staging".into()])));
        assert_eq!(p.required_review_thread_resolution, Some(Enforcement::Everyone));
        assert_eq!(p.lock_branch, Some(Enforcement::NonAdmins));
        assert_eq!(p.authorized_actors, Some(HashSet::from([5, 6])));
    }

    #[test]
    fn children_are_ignored_when_their_rule_is_off() {
        let children = ProtectionChildren {
            status_check_contexts: vec![b"ci".to_vec()],
            deployment_environments: vec!["prod".into()],
            pull_request_allowances: HashSet::from([1]),
            authorized_users: HashSet::from([1]),
            ..Default::default()
        };
        let p = to_model(default_row(), children).unwrap();
        assert_eq!(p.required_status_checks, None);
        assert_eq!(p.required_deployments, None);
        assert_eq!(p.pull_request, None);
        assert_eq!(p.authorized_actors, None);
    }

    #[test]
    fn restricted_branch_with_no_users_restricts_everyone() {
        let row = ProtectedBranchRow { authorized_actors_only: true, ..default_row() };
        assert_eq!(to_model(row, ProtectionChildren::default()).unwrap().authorized_actors, Some(HashSet::new()));
    }

    #[test]
    fn unknown_level_and_bad_utf8_are_errors() {
        let row = ProtectedBranchRow { lock_branch_enforcement_level: 9, ..default_row() };
        assert!(matches!(to_model(row, ProtectionChildren::default()), Err(StorageError::Other(_))));
        let row = ProtectedBranchRow { name: vec![0xff, 0xfe], ..default_row() };
        assert!(matches!(to_model(row, ProtectionChildren::default()), Err(StorageError::Other(_))));
        let row = ProtectedBranchRow { required_status_checks_enforcement_level: 1, ..default_row() };
        let children = ProtectionChildren { status_check_contexts: vec![vec![0xff]], ..Default::default() };
        assert!(to_model(row, children).is_err());
    }

    #[test]
    fn placeholders_are_only_question_marks() {
        assert_eq!(placeholders(3), "?, ?, ?");
    }
}
