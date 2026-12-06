//! `gitvault_orgs::OrgStore` over the legacy tables.
//!
//! # Storage mapping
//!
//! | Model | Legacy storage |
//! |---|---|
//! | `Organization.id`, `.login` | `users` row with `type = 'Organization'` (STI); `display_login` is written equal to `login` |
//! | `Organization.business`, `Business.organizations` | `business_organization_memberships` (one business per org: unique `organization_id`) |
//! | owner / member | direct `abilities` User -> `Organization`, `admin` / `read` (`write` reads as member) (packages/orgs/app/models/organization.rb:1030-1050; `direct_admin_ids`, packages/orgs/app/models/organization/ability_dependency.rb:196-200) |
//! | org billing manager | direct `abilities` User -> `Organization::BillingManagement`, `write` (packages/billing/app/models/organization/billing_management.rb:14-16, :57-59) |
//! | outside collaborator | read only: users with a direct `abilities` row on a repo owned by the org who are not members |
//! | `Team` | `teams` row with `type = 'Team'`; parent from `tree_path` |
//! | `Business.id`, `.name`, `.slug` | `businesses` |
//! | enterprise owner | direct `abilities` User -> `Business`, `admin` (`owner?`, packages/admin/app/models/business.rb:2087-2089; packages/admin/app/models/user/business_dependency.rb:268-276) |
//! | enterprise billing manager | direct `abilities` User -> `Business::BillingManagement`, `write` (packages/billing/app/models/business/billing_management.rb:16) |
//!
//! # Atomicity
//!
//! * Team writes run in one `usersd` transaction that first locks the org's
//!   `users` row and then every team row of the org (`SELECT ... FOR UPDATE`),
//!   so slug generation, name/slug uniqueness and hierarchy validation see a
//!   stable sibling set (team.rb:795-818, :2562-2616). A moved team's
//!   descendants get their `tree_path` rewritten in the same transaction
//!   (lib/arvore/node.rb:67-84).
//! * Login uniqueness: the existing row is looked up `FOR UPDATE` (the
//!   `utf8mb4_unicode_520_ci` collation makes `=` case-insensitive and the
//!   unique index takes a next-key lock), and `index_users_on_login` backs it up.
//! * Business slug uniqueness: same pattern on `index_businesses_on_slug`
//!   (also `utf8mb4_unicode_520_ci`), soft-deleted rows included.
//! * Memberships live in `iam_abilities`, a different keyspace. They are
//!   written in a second transaction after the `usersd` one commits, with the
//!   existing rows locked `FOR UPDATE` and replaced by a diff. If creating an
//!   org or business fails in that second step, the `usersd` row is deleted
//!   again (best effort). Legacy has the same split (Vitess cross-keyspace).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

use gitvault_core::StorageError;
use gitvault_orgs::business::validate_slug;
use gitvault_orgs::team::{ancestor_ids, validate};
use gitvault_orgs::{Business, BusinessId, MemberRole, OrgError, OrgId, OrgStore, Organization, Team, TeamId, UserId};
use sqlx::mysql::MySqlRow;
use sqlx::{MySql, MySqlPool, Row, Transaction};

use crate::accounts::legacy::{self, ability_type as at, action, priority};
use crate::accounts::{bad_data, map_error};

/// One pool per legacy keyspace. Pass the same pool more than once if they share a database.
#[derive(Clone)]
pub struct OrgPools {
    /// `usersd`: users, teams, businesses, business_organization_memberships.
    pub users: MySqlPool,
    /// `iam_abilities`: abilities.
    pub abilities: MySqlPool,
    /// `repositories`: repositories (outside collaborators only).
    pub repositories: MySqlPool,
}

#[derive(Clone)]
pub struct MysqlOrgStore {
    pools: OrgPools,
}

// ---------------------------------------------------------------------------
// Rows and pure mappings
// ---------------------------------------------------------------------------

/// A direct User ability on an org or business subject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MembershipRow {
    pub id: u64,
    pub actor_id: u64,
    pub subject_type: String,
    pub action: u64,
}

/// Builds an `Organization` from its rows. The domain type always starts with
/// an owner; an org with none in the database (legacy allows orphaned orgs,
/// organization.rb:628-635) is built and then orphaned the only way the type allows.
pub fn org_from_rows(
    id: u64,
    login: String,
    business: Option<u64>,
    memberships: &[MembershipRow],
    repo_collaborators: &[u64],
) -> Result<Organization, StorageError> {
    let mut members = BTreeMap::new();
    let mut billing = BTreeSet::new();
    for m in memberships {
        let a = legacy::ability_action(m.action)?;
        match m.subject_type.as_str() {
            at::ORGANIZATION => {
                let role = if a == gitvault_authz::AbilityAction::Admin { MemberRole::Owner } else { MemberRole::Member };
                // Keep the higher role if both a read and an admin row exist.
                let e = members.entry(m.actor_id).or_insert(role);
                if role == MemberRole::Owner {
                    *e = role;
                }
            }
            at::ORG_BILLING => {
                if a >= gitvault_authz::AbilityAction::Write {
                    billing.insert(m.actor_id);
                }
            }
            other => return Err(bad_data(format!("unexpected org membership subject {other}"))),
        }
    }
    let first_owner = members.iter().find(|(_, r)| **r == MemberRole::Owner).map(|(u, _)| UserId(*u));
    let mut org = match first_owner {
        Some(o) => Organization::new(OrgId(id), login, o),
        None => {
            let placeholder = UserId(0);
            let mut o = Organization::new(OrgId(id), login, placeholder);
            o.can_be_orphaned = true;
            o.remove_member(placeholder, true).map_err(|e| bad_data(format!("{e:?}")))?;
            o.can_be_orphaned = false;
            o
        }
    };
    org.business = business.map(BusinessId);
    for (u, r) in &members {
        org.add_member(UserId(*u), *r).map_err(|e| bad_data(format!("{e:?}")))?;
    }
    for u in billing {
        org.add_billing_manager(UserId(u));
    }
    for u in repo_collaborators {
        if !members.contains_key(u) {
            org.add_outside_collaborator(UserId(*u));
        }
    }
    Ok(org)
}

/// The desired direct abilities for an org: `(actor, subject_type) -> action`.
pub fn org_memberships(org: &Organization) -> BTreeMap<(u64, &'static str), u8> {
    let mut m = BTreeMap::new();
    for (u, r) in org.members() {
        let a = match r {
            MemberRole::Owner => action::ADMIN,
            MemberRole::Member => action::READ,
        };
        m.insert((u.0, at::ORGANIZATION), a);
    }
    m
}

fn org_billing_managers(org: &Organization) -> Result<BTreeSet<u64>, StorageError> {
    Ok(org.billing_managers().iter().map(|u| u.0).collect())
}

fn business_billing_managers(b: &Business) -> Result<BTreeSet<u64>, StorageError> {
    Ok(b.billing_managers().iter().map(|u| u.0).collect())
}

/// A team row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamRow {
    pub id: u64,
    pub organization_id: Option<u64>,
    pub name: Option<String>,
    pub slug: Option<String>,
    pub privacy: i32,
    pub tree_path: Option<Vec<u8>>,
    pub deleted: bool,
}

/// `teams` row -> `Team`. `externally_managed` and `enterprise_team_managed`
/// come from tables this crate does not read (team sync group mappings,
/// enterprise team links); they are `false` here.
pub fn team_from_row(row: TeamRow) -> Result<Team, StorageError> {
    let org = row
        .organization_id
        .ok_or_else(|| bad_data(format!("team {} has no organization_id", row.id)))?;
    let mut t = Team::new(TeamId(row.id), OrgId(org), row.name.unwrap_or_default());
    t.slug = row.slug.unwrap_or_default();
    t.privacy = legacy::team_privacy(row.privacy)?;
    t.parent = legacy::parent_from_tree_path(row.id, row.tree_path.as_deref())?.map(TeamId);
    t.deleted = row.deleted;
    Ok(t)
}

/// The `tree_path` for `team` given the (validated) team set.
pub fn tree_path_for(team: &Team, teams: &[Team]) -> String {
    let mut chain: Vec<u64> = match team.parent {
        None => Vec::new(),
        Some(p) => {
            let mut v: Vec<u64> = ancestor_ids(p, teams).into_iter().map(|t| t.0).collect();
            v.reverse();
            v.push(p.0);
            v
        }
    };
    chain.retain(|id| *id != team.id.0);
    legacy::build_tree_path(&chain, team.id.0)
}

/// Builds a `Business` from its rows without re-validating a stored slug
/// (older legacy slugs may predate today's rules).
pub fn business_from_rows(
    id: u64,
    name: String,
    slug: String,
    memberships: &[MembershipRow],
    organizations: &[u64],
) -> Result<Business, StorageError> {
    let mut owners = BTreeSet::new();
    let mut billing = BTreeSet::new();
    for m in memberships {
        let a = legacy::ability_action(m.action)?;
        match m.subject_type.as_str() {
            at::BUSINESS => {
                if a == gitvault_authz::AbilityAction::Admin {
                    owners.insert(m.actor_id);
                }
            }
            at::BUSINESS_BILLING => {
                if a >= gitvault_authz::AbilityAction::Write {
                    billing.insert(m.actor_id);
                }
            }
            other => return Err(bad_data(format!("unexpected business membership subject {other}"))),
        }
    }
    let first = owners.iter().next().copied();
    let placeholder = UserId(0);
    let mut b = Business::new(BusinessId(id), name, "placeholder", first.map(UserId).unwrap_or(placeholder))
        .map_err(|e| bad_data(format!("{e:?}")))?;
    b.slug = slug;
    if first.is_none() {
        b.remove_owner(placeholder, true).map_err(|e| bad_data(format!("{e:?}")))?;
    }
    for o in owners {
        b.add_owner(UserId(o));
    }
    for u in billing {
        b.add_billing_manager(UserId(u));
    }
    b.organizations = organizations.iter().map(|o| OrgId(*o)).collect();
    Ok(b)
}

pub fn business_memberships(b: &Business, billing: &BTreeSet<u64>) -> BTreeMap<(u64, &'static str), u8> {
    let mut m = BTreeMap::new();
    for o in b.owners() {
        m.insert((o.0, at::BUSINESS), action::ADMIN);
    }
    for u in billing {
        m.insert((*u, at::BUSINESS_BILLING), action::WRITE);
    }
    m
}

/// A change to the `abilities` table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AbilityOp {
    Delete { id: u64 },
    SetAction { id: u64, action: u8 },
    Insert { actor_id: u64, subject_type: &'static str, action: u8 },
}

/// Diff of existing direct rows against the desired set. Duplicate rows for
/// one key (should not exist: `index_abilities_by_identity`) keep the first.
pub fn ability_diff(existing: &[MembershipRow], desired: &BTreeMap<(u64, &'static str), u8>) -> Vec<AbilityOp> {
    let mut ops = Vec::new();
    let mut seen = BTreeSet::new();
    for row in existing {
        let key = desired.keys().find(|(a, s)| *a == row.actor_id && *s == row.subject_type).copied();
        match key {
            Some(k) if seen.insert(k) => {
                let want = desired[&k];
                if row.action != want as u64 {
                    ops.push(AbilityOp::SetAction { id: row.id, action: want });
                }
            }
            _ => ops.push(AbilityOp::Delete { id: row.id }),
        }
    }
    for (k, a) in desired {
        if !seen.contains(k) {
            ops.push(AbilityOp::Insert { actor_id: k.0, subject_type: k.1, action: *a });
        }
    }
    ops
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

fn se(table: &'static str) -> impl Fn(sqlx::Error) -> OrgError {
    move |e| OrgError::Storage(map_error(&e, table))
}

const TEAM_COLUMNS: &str = "id, organization_id, name, slug, privacy, tree_path, deleted";

fn team_row(r: &MySqlRow) -> Result<TeamRow, sqlx::Error> {
    Ok(TeamRow {
        id: r.try_get("id")?,
        organization_id: r.try_get("organization_id")?,
        name: r.try_get("name")?,
        slug: r.try_get("slug")?,
        privacy: r.try_get("privacy")?,
        tree_path: r.try_get("tree_path")?,
        deleted: r.try_get("deleted")?,
    })
}

fn membership_row(r: &MySqlRow) -> Result<MembershipRow, sqlx::Error> {
    Ok(MembershipRow {
        id: r.try_get("id")?,
        actor_id: r.try_get("actor_id")?,
        subject_type: r.try_get("subject_type")?,
        action: r.try_get("action")?,
    })
}

async fn memberships<'e, E: sqlx::Executor<'e, Database = MySql>>(
    ex: E,
    subject_id: u64,
    types: [&'static str; 2],
    lock: bool,
) -> Result<Vec<MembershipRow>, OrgError> {
    let sql = format!(
        "SELECT id, actor_id, subject_type, CAST(action AS UNSIGNED) AS action FROM abilities \
         WHERE subject_id = ? AND subject_type IN (?, ?) AND actor_type = 'User' AND priority = ? \
         ORDER BY id{}",
        if lock { " FOR UPDATE" } else { "" }
    );
    // The SQL is built from constants only.
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(subject_id)
        .bind(types[0])
        .bind(types[1])
        .bind(priority::DIRECT)
        .fetch_all(ex)
        .await
        .map_err(se("abilities"))?;
    rows.iter().map(membership_row).collect::<Result<_, _>>().map_err(se("abilities"))
}

impl MysqlOrgStore {
    pub fn new(pools: OrgPools) -> Self {
        Self { pools }
    }

    /// Applies `desired` to the direct User abilities on `subject_id`, in one
    /// `iam_abilities` transaction. `owner_type` names the subject whose
    /// `admin` rows must not all disappear unless `allow_no_owner`.
    async fn sync_abilities(
        &self,
        subject_id: u64,
        types: [&'static str; 2],
        desired: &BTreeMap<(u64, &'static str), u8>,
        allow_no_owner: bool,
    ) -> Result<(), OrgError> {
        let mut tx = self.pools.abilities.begin().await.map_err(se("abilities"))?;
        let existing = memberships(&mut *tx, subject_id, types, true).await?;
        let owner_type = types[0];
        if !allow_no_owner && !desired.iter().any(|((_, s), a)| *s == owner_type && *a == action::ADMIN) {
            let removed = existing
                .iter()
                .find(|r| r.subject_type == owner_type && r.action == action::ADMIN as u64)
                .map(|r| r.actor_id)
                .unwrap_or(0);
            return Err(OrgError::LastOwner { user: UserId(removed) });
        }
        for op in ability_diff(&existing, desired) {
            let q = match op {
                AbilityOp::Delete { id } => sqlx::query("DELETE FROM abilities WHERE id = ?").bind(id),
                AbilityOp::SetAction { id, action } => {
                    sqlx::query("UPDATE abilities SET action = ?, updated_at = UTC_TIMESTAMP() WHERE id = ?")
                        .bind(action)
                        .bind(id)
                }
                AbilityOp::Insert { actor_id, subject_type, action } => sqlx::query(
                    "INSERT INTO abilities (actor_id, actor_type, action, subject_id, subject_type, priority, \
                     created_at, updated_at, parent_id) \
                     VALUES (?, 'User', ?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP(), 0)",
                )
                .bind(actor_id)
                .bind(action)
                .bind(subject_id)
                .bind(subject_type)
                .bind(priority::DIRECT),
            };
            q.execute(&mut *tx).await.map_err(se("abilities"))?;
        }
        tx.commit().await.map_err(se("abilities"))
    }

    fn org_desired(org: &Organization) -> Result<BTreeMap<(u64, &'static str), u8>, OrgError> {
        let mut desired = org_memberships(org);
        for u in org_billing_managers(org)? {
            desired.insert((u, at::ORG_BILLING), action::WRITE);
        }
        Ok(desired)
    }

    async fn set_org_business(tx: &mut Transaction<'_, MySql>, org: u64, business: Option<BusinessId>) -> Result<(), OrgError> {
        let current: Option<u64> = sqlx::query_scalar(
            "SELECT CAST(business_id AS UNSIGNED) FROM business_organization_memberships WHERE organization_id = ? FOR UPDATE",
        )
        .bind(org)
        .fetch_optional(&mut **tx)
        .await
        .map_err(se("business_organization_memberships"))?;
        if current == business.map(|b| b.0) {
            return Ok(());
        }
        sqlx::query("DELETE FROM business_organization_memberships WHERE organization_id = ?")
            .bind(org)
            .execute(&mut **tx)
            .await
            .map_err(se("business_organization_memberships"))?;
        if let Some(b) = business {
            sqlx::query(
                "INSERT INTO business_organization_memberships (business_id, organization_id, created_at, updated_at) \
                 VALUES (?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
            )
            .bind(b.0)
            .bind(org)
            .execute(&mut **tx)
            .await
            .map_err(se("business_organization_memberships"))?;
        }
        Ok(())
    }

    async fn create_org_impl(&self, org: &Organization) -> Result<(), OrgError> {
        let desired = Self::org_desired(org)?;
        let mut tx = self.pools.users.begin().await.map_err(se("users"))?;
        let taken: Option<u64> = sqlx::query_scalar("SELECT id FROM users WHERE id = ? OR login = ? LIMIT 1 FOR UPDATE")
            .bind(org.id.0)
            .bind(&org.login)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("users"))?;
        if taken.is_some() {
            return Err(StorageError::Conflict { table: "users" }.into());
        }
        sqlx::query(
            "INSERT INTO users (id, login, display_login, type, created_at, updated_at) \
             VALUES (?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .bind(org.id.0)
        .bind(&org.login)
        .bind(&org.login)
        .bind(legacy::USERS_TYPE_ORGANIZATION)
        .execute(&mut *tx)
        .await
        .map_err(se("users"))?;
        Self::set_org_business(&mut tx, org.id.0, org.business).await?;
        tx.commit().await.map_err(se("users"))?;

        let result =
            self.sync_abilities(org.id.0, [at::ORGANIZATION, at::ORG_BILLING], &desired, org.can_be_orphaned).await;
        if result.is_err() {
            // Compensate: the org must not exist without its memberships.
            let _ = sqlx::query("DELETE FROM business_organization_memberships WHERE organization_id = ?")
                .bind(org.id.0)
                .execute(&self.pools.users)
                .await;
            let _ = sqlx::query("DELETE FROM users WHERE id = ? AND type = 'Organization'")
                .bind(org.id.0)
                .execute(&self.pools.users)
                .await;
        }
        result
    }

    async fn get_org_impl(&self, id: OrgId) -> Result<Organization, OrgError> {
        let login: Option<String> = sqlx::query_scalar("SELECT login FROM users WHERE id = ? AND type = 'Organization'")
            .bind(id.0)
            .fetch_optional(&self.pools.users)
            .await
            .map_err(se("users"))?;
        let login = login.ok_or(OrgError::OrgNotFound(id))?;
        let business: Option<u64> = sqlx::query_scalar(
            "SELECT CAST(business_id AS UNSIGNED) FROM business_organization_memberships WHERE organization_id = ?",
        )
        .bind(id.0)
        .fetch_optional(&self.pools.users)
        .await
        .map_err(se("business_organization_memberships"))?;
        let rows = memberships(&self.pools.abilities, id.0, [at::ORGANIZATION, at::ORG_BILLING], false).await?;
        let collaborators = self.repo_collaborators(id.0).await?;
        org_from_rows(id.0, login, business, &rows, &collaborators).map_err(OrgError::Storage)
    }

    /// Users with a direct ability on a repository owned by the org.
    async fn repo_collaborators(&self, org: u64) -> Result<Vec<u64>, OrgError> {
        let repos: Vec<u64> =
            sqlx::query_scalar("SELECT id FROM repositories WHERE owner_id = ? AND organization_id = ? ORDER BY id")
                .bind(org)
                .bind(org)
                .fetch_all(&self.pools.repositories)
                .await
                .map_err(se("repositories"))?;
        let mut users = BTreeSet::new();
        for chunk in repos.chunks(500) {
            let marks = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT DISTINCT actor_id FROM abilities WHERE actor_type = 'User' AND subject_type = 'Repository' \
                 AND priority = ? AND subject_id IN ({marks})"
            );
            // Only `?` placeholders are interpolated; ids are bound.
            let mut q = sqlx::query_scalar::<_, u64>(sqlx::AssertSqlSafe(sql)).bind(priority::DIRECT);
            for r in chunk {
                q = q.bind(*r);
            }
            users.extend(q.fetch_all(&self.pools.abilities).await.map_err(se("abilities"))?);
        }
        Ok(users.into_iter().collect())
    }

    async fn update_org_impl(&self, org: &Organization) -> Result<(), OrgError> {
        let desired = Self::org_desired(org)?;
        let mut tx = self.pools.users.begin().await.map_err(se("users"))?;
        let login: Option<String> =
            sqlx::query_scalar("SELECT login FROM users WHERE id = ? AND type = 'Organization' FOR UPDATE")
                .bind(org.id.0)
                .fetch_optional(&mut *tx)
                .await
                .map_err(se("users"))?;
        let login = login.ok_or(OrgError::OrgNotFound(org.id))?;
        if login != org.login {
            let taken: Option<u64> = sqlx::query_scalar("SELECT id FROM users WHERE login = ? AND id <> ? FOR UPDATE")
                .bind(&org.login)
                .bind(org.id.0)
                .fetch_optional(&mut *tx)
                .await
                .map_err(se("users"))?;
            if taken.is_some() {
                return Err(StorageError::Conflict { table: "users" }.into());
            }
            sqlx::query("UPDATE users SET login = ?, display_login = ?, updated_at = UTC_TIMESTAMP() WHERE id = ?")
                .bind(&org.login)
                .bind(&org.login)
                .bind(org.id.0)
                .execute(&mut *tx)
                .await
                .map_err(se("users"))?;
        }
        Self::set_org_business(&mut tx, org.id.0, org.business).await?;
        tx.commit().await.map_err(se("users"))?;
        self.sync_abilities(org.id.0, [at::ORGANIZATION, at::ORG_BILLING], &desired, org.can_be_orphaned).await
    }

    async fn list_teams_impl(&self, org: OrgId) -> Result<Vec<Team>, OrgError> {
        let sql = format!("SELECT {TEAM_COLUMNS} FROM teams WHERE organization_id = ? AND type = 'Team' ORDER BY id");
        // The SQL is built from constants only.
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(org.0)
            .fetch_all(&self.pools.users)
            .await
            .map_err(se("teams"))?;
        rows.iter()
            .map(|r| team_row(r).map_err(se("teams")).and_then(|t| team_from_row(t).map_err(OrgError::Storage)))
            .collect()
    }

    async fn get_team_impl(&self, id: TeamId) -> Result<Team, OrgError> {
        let sql = format!("SELECT {TEAM_COLUMNS} FROM teams WHERE id = ? AND type = 'Team'");
        // The SQL is built from constants only.
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id.0)
            .fetch_optional(&self.pools.users)
            .await
            .map_err(se("teams"))?
            .ok_or(OrgError::TeamNotFound(id))?;
        team_from_row(team_row(&row).map_err(se("teams"))?).map_err(OrgError::Storage)
    }

    async fn locked_team(tx: &mut Transaction<'_, MySql>, id: TeamId) -> Result<Option<(Team, Option<Vec<u8>>)>, OrgError> {
        let sql = format!("SELECT {TEAM_COLUMNS} FROM teams WHERE id = ? AND type = 'Team' FOR UPDATE");
        // The SQL is built from constants only.
        let row = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id.0)
            .fetch_optional(&mut **tx)
            .await
            .map_err(se("teams"))?;
        match row {
            None => Ok(None),
            Some(r) => {
                let tr = team_row(&r).map_err(se("teams"))?;
                let path = tr.tree_path.clone();
                Ok(Some((team_from_row(tr).map_err(OrgError::Storage)?, path)))
            }
        }
    }

    async fn save_team(&self, mut team: Team, creating: bool) -> Result<Team, OrgError> {
        let mut tx = self.pools.users.begin().await.map_err(se("users"))?;
        // 1. Serialize every team write in this org on the org row.
        let org: Option<u64> = sqlx::query_scalar("SELECT id FROM users WHERE id = ? AND type = 'Organization' FOR UPDATE")
            .bind(team.org.0)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("users"))?;
        if org.is_none() {
            return Err(OrgError::OrgNotFound(team.org));
        }
        // 2. Lock and load the sibling set.
        let sql = format!("SELECT {TEAM_COLUMNS} FROM teams WHERE organization_id = ? AND type = 'Team' ORDER BY id FOR UPDATE");
        // The SQL is built from constants only.
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(team.org.0)
            .fetch_all(&mut *tx)
            .await
            .map_err(se("teams"))?;
        let mut siblings = Vec::with_capacity(rows.len());
        let mut paths = BTreeMap::new();
        for r in &rows {
            let tr = team_row(r).map_err(se("teams"))?;
            paths.insert(tr.id, tr.tree_path.clone());
            siblings.push(team_from_row(tr).map_err(OrgError::Storage)?);
        }
        // 3. The stored row, wherever it is.
        let stored = match siblings.iter().find(|t| t.id == team.id) {
            Some(t) => Some(t.clone()),
            None => Self::locked_team(&mut tx, team.id).await?.map(|(t, _)| t),
        };
        let name_changed = match &stored {
            Some(_) if creating => return Err(StorageError::Conflict { table: "teams" }.into()),
            // Moving a team between orgs is not a legacy operation.
            Some(old) if old.org != team.org => return Err(StorageError::Conflict { table: "teams" }.into()),
            Some(old) => old.name != team.name,
            None if !creating => return Err(OrgError::TeamNotFound(team.id)),
            None => true,
        };
        // 4. A parent outside the org must be visible to validation (ParentInOtherOrg).
        let mut view = siblings.clone();
        if let Some(p) = team.parent {
            if !view.iter().any(|t| t.id == p) {
                match Self::locked_team(&mut tx, p).await? {
                    Some((t, _)) => view.push(t),
                    // `Arvore::Node.create` raises ParentNotFound (lib/arvore/node.rb:54-57).
                    None => return Err(OrgError::TeamNotFound(p)),
                }
            }
        }
        team.assign_slug(name_changed, &siblings);
        validate(&team, &view).map_err(OrgError::InvalidTeam)?;

        let mut after: Vec<Team> = view.iter().filter(|t| t.id != team.id).cloned().collect();
        after.push(team.clone());
        let new_path = tree_path_for(&team, &after);
        if creating {
            sqlx::query(
                "INSERT INTO teams (id, organization_id, name, slug, privacy, tree_path, deleted, type, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
            )
            .bind(team.id.0)
            .bind(team.org.0)
            .bind(&team.name)
            .bind(&team.slug)
            .bind(legacy::privacy_value(team.privacy))
            .bind(new_path.as_bytes())
            .bind(team.deleted)
            .bind(legacy::TEAMS_TYPE_TEAM)
            .execute(&mut *tx)
            .await
            .map_err(se("teams"))?;
        } else {
            sqlx::query(
                "UPDATE teams SET name = ?, slug = ?, privacy = ?, tree_path = ?, deleted = ?, \
                 updated_at = UTC_TIMESTAMP() WHERE id = ?",
            )
            .bind(&team.name)
            .bind(&team.slug)
            .bind(legacy::privacy_value(team.privacy))
            .bind(new_path.as_bytes())
            .bind(team.deleted)
            .bind(team.id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("teams"))?;
            // Descendants keep their suffix under the new prefix (lib/arvore/node.rb:79-83).
            if let Some(Some(old)) = paths.get(&team.id.0) {
                if old.as_slice() != new_path.as_bytes() && !old.is_empty() {
                    let mut pattern = old.clone();
                    pattern.extend_from_slice(b"/%");
                    sqlx::query(
                        "UPDATE teams SET tree_path = CONCAT(?, SUBSTRING(tree_path, ?)) \
                         WHERE organization_id = ? AND tree_path LIKE ?",
                    )
                    .bind(new_path.as_bytes())
                    .bind(old.len() as u64 + 1)
                    .bind(team.org.0)
                    .bind(pattern)
                    .execute(&mut *tx)
                    .await
                    .map_err(se("teams"))?;
                }
            }
        }
        tx.commit().await.map_err(se("teams"))?;
        Ok(team)
    }

    async fn business_slug_taken(tx: &mut Transaction<'_, MySql>, slug: &str, except: Option<u64>) -> Result<bool, OrgError> {
        // `slug` is utf8mb4_unicode_520_ci, so `=` is case-insensitive (business.rb:540-548).
        let ids: Vec<u64> = sqlx::query_scalar("SELECT id FROM businesses WHERE slug = ? FOR UPDATE")
            .bind(slug)
            .fetch_all(&mut **tx)
            .await
            .map_err(se("businesses"))?;
        Ok(ids.into_iter().any(|id| Some(id) != except))
    }

    async fn set_business_orgs(tx: &mut Transaction<'_, MySql>, b: &Business) -> Result<(), OrgError> {
        let current: Vec<u64> = sqlx::query_scalar(
            "SELECT CAST(organization_id AS UNSIGNED) FROM business_organization_memberships WHERE business_id = ? FOR UPDATE",
        )
        .bind(b.id.0)
        .fetch_all(&mut **tx)
        .await
        .map_err(se("business_organization_memberships"))?;
        let current: BTreeSet<u64> = current.into_iter().collect();
        let want: BTreeSet<u64> = b.organizations.iter().map(|o| o.0).collect();
        for o in current.difference(&want) {
            sqlx::query("DELETE FROM business_organization_memberships WHERE business_id = ? AND organization_id = ?")
                .bind(b.id.0)
                .bind(*o)
                .execute(&mut **tx)
                .await
                .map_err(se("business_organization_memberships"))?;
        }
        for o in want.difference(&current) {
            // An org already in another business hits the unique key: Conflict.
            sqlx::query(
                "INSERT INTO business_organization_memberships (business_id, organization_id, created_at, updated_at) \
                 VALUES (?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
            )
            .bind(b.id.0)
            .bind(*o)
            .execute(&mut **tx)
            .await
            .map_err(se("business_organization_memberships"))?;
        }
        Ok(())
    }

    fn business_desired(b: &Business) -> Result<BTreeMap<(u64, &'static str), u8>, OrgError> {
        Ok(business_memberships(b, &business_billing_managers(b)?))
    }

    async fn create_business_impl(&self, b: &Business) -> Result<(), OrgError> {
        validate_slug(&b.slug)?;
        let desired = Self::business_desired(b)?;
        let mut tx = self.pools.users.begin().await.map_err(se("businesses"))?;
        if Self::business_slug_taken(&mut tx, &b.slug, None).await? {
            return Err(OrgError::BusinessSlugTaken);
        }
        let exists: Option<u64> = sqlx::query_scalar("SELECT id FROM businesses WHERE id = ? FOR UPDATE")
            .bind(b.id.0)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("businesses"))?;
        if exists.is_some() {
            return Err(StorageError::Conflict { table: "businesses" }.into());
        }
        sqlx::query(
            "INSERT INTO businesses (id, name, slug, created_at, updated_at) VALUES (?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP())",
        )
        .bind(b.id.0)
        .bind(&b.name)
        .bind(&b.slug)
        .execute(&mut *tx)
        .await
        .map_err(se("businesses"))?;
        Self::set_business_orgs(&mut tx, b).await?;
        tx.commit().await.map_err(se("businesses"))?;
        let result = self.sync_abilities(b.id.0, [at::BUSINESS, at::BUSINESS_BILLING], &desired, false).await;
        if result.is_err() {
            let _ = sqlx::query("DELETE FROM business_organization_memberships WHERE business_id = ?")
                .bind(b.id.0)
                .execute(&self.pools.users)
                .await;
            let _ = sqlx::query("DELETE FROM businesses WHERE id = ?").bind(b.id.0).execute(&self.pools.users).await;
        }
        result
    }

    async fn get_business_impl(&self, id: BusinessId) -> Result<Business, OrgError> {
        let row = sqlx::query("SELECT name, slug FROM businesses WHERE id = ?")
            .bind(id.0)
            .fetch_optional(&self.pools.users)
            .await
            .map_err(se("businesses"))?
            .ok_or(OrgError::BusinessNotFound(id))?;
        let name: String = row.try_get("name").map_err(se("businesses"))?;
        let slug: String = row.try_get("slug").map_err(se("businesses"))?;
        let orgs: Vec<u64> = sqlx::query_scalar(
            "SELECT CAST(organization_id AS UNSIGNED) FROM business_organization_memberships WHERE business_id = ? ORDER BY organization_id",
        )
        .bind(id.0)
        .fetch_all(&self.pools.users)
        .await
        .map_err(se("business_organization_memberships"))?;
        let rows = memberships(&self.pools.abilities, id.0, [at::BUSINESS, at::BUSINESS_BILLING], false).await?;
        business_from_rows(id.0, name, slug, &rows, &orgs).map_err(OrgError::Storage)
    }

    async fn update_business_impl(&self, b: &Business) -> Result<(), OrgError> {
        validate_slug(&b.slug)?;
        let desired = Self::business_desired(b)?;
        let mut tx = self.pools.users.begin().await.map_err(se("businesses"))?;
        let exists: Option<u64> = sqlx::query_scalar("SELECT id FROM businesses WHERE id = ? FOR UPDATE")
            .bind(b.id.0)
            .fetch_optional(&mut *tx)
            .await
            .map_err(se("businesses"))?;
        if exists.is_none() {
            return Err(OrgError::BusinessNotFound(b.id));
        }
        if Self::business_slug_taken(&mut tx, &b.slug, Some(b.id.0)).await? {
            return Err(OrgError::BusinessSlugTaken);
        }
        sqlx::query("UPDATE businesses SET name = ?, slug = ?, updated_at = UTC_TIMESTAMP() WHERE id = ?")
            .bind(&b.name)
            .bind(&b.slug)
            .bind(b.id.0)
            .execute(&mut *tx)
            .await
            .map_err(se("businesses"))?;
        Self::set_business_orgs(&mut tx, b).await?;
        tx.commit().await.map_err(se("businesses"))?;
        // `remove_owner(.., allow_removal_of_last_owner: true)` can legitimately leave none.
        self.sync_abilities(b.id.0, [at::BUSINESS, at::BUSINESS_BILLING], &desired, true).await
    }
}

impl OrgStore for MysqlOrgStore {
    fn create_org<'a>(&'a self, org: &'a Organization) -> impl Future<Output = Result<(), OrgError>> + Send + 'a {
        self.create_org_impl(org)
    }
    fn get_org(&self, id: OrgId) -> impl Future<Output = Result<Organization, OrgError>> + Send + '_ {
        self.get_org_impl(id)
    }
    fn update_org<'a>(&'a self, org: &'a Organization) -> impl Future<Output = Result<(), OrgError>> + Send + 'a {
        self.update_org_impl(org)
    }
    fn list_teams(&self, org: OrgId) -> impl Future<Output = Result<Vec<Team>, OrgError>> + Send + '_ {
        self.list_teams_impl(org)
    }
    fn get_team(&self, id: TeamId) -> impl Future<Output = Result<Team, OrgError>> + Send + '_ {
        self.get_team_impl(id)
    }
    fn create_team(&self, team: Team) -> impl Future<Output = Result<Team, OrgError>> + Send + '_ {
        self.save_team(team, true)
    }
    fn update_team(&self, team: Team) -> impl Future<Output = Result<Team, OrgError>> + Send + '_ {
        self.save_team(team, false)
    }
    fn create_business<'a>(&'a self, b: &'a Business) -> impl Future<Output = Result<(), OrgError>> + Send + 'a {
        self.create_business_impl(b)
    }
    fn get_business(&self, id: BusinessId) -> impl Future<Output = Result<Business, OrgError>> + Send + '_ {
        self.get_business_impl(id)
    }
    fn update_business<'a>(&'a self, b: &'a Business) -> impl Future<Output = Result<(), OrgError>> + Send + 'a {
        self.update_business_impl(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_orgs::{BusinessRole, TeamPrivacy};

    fn m(id: u64, actor: u64, subject: &str, action: u64) -> MembershipRow {
        MembershipRow { id, actor_id: actor, subject_type: subject.into(), action }
    }

    #[test]
    fn org_rows_map_roles_billing_and_collaborators() {
        let rows = [
            m(1, 10, "Organization", 2),
            m(2, 11, "Organization", 0),
            m(3, 12, "Organization", 1),
            m(4, 13, "Organization::BillingManagement", 1),
            m(5, 14, "Organization::BillingManagement", 0),
        ];
        let o = org_from_rows(5, "acme".into(), Some(3), &rows, &[11, 20]).unwrap();
        assert_eq!(o.id, OrgId(5));
        assert_eq!(o.login, "acme");
        assert_eq!(o.business, Some(BusinessId(3)));
        assert_eq!(o.member_role(UserId(10)), Some(MemberRole::Owner));
        assert_eq!(o.member_role(UserId(11)), Some(MemberRole::Member));
        assert_eq!(o.member_role(UserId(12)), Some(MemberRole::Member));
        assert!(o.is_billing_manager(UserId(13)));
        assert!(!o.is_billing_manager(UserId(14)));
        assert!(o.is_outside_collaborator(UserId(20)));
        assert!(!o.is_outside_collaborator(UserId(11)));
        assert!(!o.can_be_orphaned);
    }

    #[test]
    fn org_rows_reject_bad_values_and_allow_orphans() {
        assert!(org_from_rows(1, "a".into(), None, &[m(1, 2, "Organization", 7)], &[]).is_err());
        assert!(org_from_rows(1, "a".into(), None, &[m(1, 2, "Team", 0)], &[]).is_err());
        let o = org_from_rows(1, "a".into(), None, &[m(1, 2, "Organization", 0)], &[]).unwrap();
        assert_eq!(o.owners().count(), 0);
        assert_eq!(o.members().collect::<Vec<_>>(), vec![(UserId(2), MemberRole::Member)]);
        // Owner wins over a duplicate read row.
        let o = org_from_rows(1, "a".into(), None, &[m(1, 2, "Organization", 0), m(2, 2, "Organization", 2)], &[]).unwrap();
        assert_eq!(o.member_role(UserId(2)), Some(MemberRole::Owner));
    }

    #[test]
    fn org_memberships_encode_roles() {
        let mut o = Organization::new(OrgId(1), "a", UserId(1));
        o.add_member(UserId(2), MemberRole::Member).unwrap();
        o.add_billing_manager(UserId(3));
        let d = org_memberships(&o);
        assert_eq!(d.get(&(1, "Organization")), Some(&2));
        assert_eq!(d.get(&(2, "Organization")), Some(&0));
        assert_eq!(org_billing_managers(&o).unwrap(), BTreeSet::from([3]));
    }

    fn row(id: u64, path: Option<&str>) -> TeamRow {
        TeamRow {
            id,
            organization_id: Some(1),
            name: Some("Ruby".into()),
            slug: Some("ruby".into()),
            privacy: 1,
            tree_path: path.map(|p| p.as_bytes().to_vec()),
            deleted: false,
        }
    }

    #[test]
    fn team_rows() {
        let t = team_from_row(row(16, Some("a/10"))).unwrap();
        assert_eq!((t.id, t.org, t.parent), (TeamId(16), OrgId(1), Some(TeamId(10))));
        assert_eq!((t.name.as_str(), t.slug.as_str(), t.privacy, t.deleted), ("Ruby", "ruby", TeamPrivacy::Closed, false));
        assert!(!t.externally_managed && !t.enterprise_team_managed);
        let t = team_from_row(TeamRow { privacy: 0, deleted: true, name: None, slug: None, ..row(10, Some("a")) }).unwrap();
        assert_eq!((t.parent, t.privacy, t.deleted, t.name.as_str()), (None, TeamPrivacy::Secret, true, ""));
        assert_eq!(team_from_row(row(10, None)).unwrap().parent, None);
        assert!(team_from_row(TeamRow { organization_id: None, ..row(1, None) }).is_err());
        assert!(team_from_row(TeamRow { privacy: 4, ..row(1, None) }).is_err());
        assert!(team_from_row(row(17, Some("a/10"))).is_err());
    }

    #[test]
    fn tree_paths_from_model() {
        let mut a = Team::new(TeamId(10), OrgId(1), "a");
        let mut b = Team::new(TeamId(31), OrgId(1), "b");
        let mut c = Team::new(TeamId(256), OrgId(1), "c");
        b.parent = Some(a.id);
        c.parent = Some(b.id);
        let all = vec![a.clone(), b.clone(), c.clone()];
        assert_eq!(tree_path_for(&a, &all), "a");
        assert_eq!(tree_path_for(&b, &all), "a/1f");
        assert_eq!(tree_path_for(&c, &all), "a/1f/100");
        a.parent = None;
        c.parent = None;
        b.parent = None;
        assert_eq!(tree_path_for(&c, &[a, b, c.clone()]), "100");
    }

    #[test]
    fn business_rows() {
        let rows = [
            m(1, 10, "Business", 2),
            m(2, 11, "Business", 0),
            m(3, 12, "Business::BillingManagement", 1),
        ];
        // A legacy slug that today's rules reject is still readable.
        let b = business_from_rows(4, "Acme".into(), "Acme_Old".into(), &rows, &[7, 8]).unwrap();
        assert_eq!((b.id, b.name.as_str(), b.slug.as_str()), (BusinessId(4), "Acme", "Acme_Old"));
        assert_eq!(b.owners().collect::<Vec<_>>(), vec![UserId(10)]);
        assert_eq!(b.role_of(UserId(11)), BusinessRole::Unaffiliated);
        assert_eq!(b.role_of(UserId(12)), BusinessRole::BillingManager);
        assert_eq!(b.organizations, BTreeSet::from([OrgId(7), OrgId(8)]));
        let none = business_from_rows(4, "Acme".into(), "acme".into(), &[], &[]).unwrap();
        assert_eq!(none.owners().count(), 0);
        assert!(business_from_rows(4, "A".into(), "a".into(), &[m(1, 1, "Business", 9)], &[]).is_err());
        assert!(business_from_rows(4, "A".into(), "a".into(), &[m(1, 1, "Organization", 2)], &[]).is_err());
        let d = business_memberships(&b, &BTreeSet::from([12]));
        assert_eq!(d.get(&(10, "Business")), Some(&2));
        assert_eq!(d.get(&(12, "Business::BillingManagement")), Some(&1));
        assert_eq!(d.len(), 2);
    }

    #[test]
    fn billing_managers_round_trip() {
        let mut o = Organization::new(OrgId(1), "a", UserId(1));
        assert_eq!(org_billing_managers(&o).unwrap(), BTreeSet::new());
        o.add_billing_manager(UserId(30));
        o.add_billing_manager(UserId(4));
        assert_eq!(org_billing_managers(&o).unwrap(), BTreeSet::from([4, 30]));
        let mut b = Business::new(BusinessId(1), "A", "acme", UserId(1)).unwrap();
        b.add_billing_manager(UserId(9));
        assert_eq!(business_billing_managers(&b).unwrap(), BTreeSet::from([9]));
    }

    #[test]
    fn diff_deletes_updates_inserts() {
        let existing = [
            m(1, 10, "Organization", 2),
            m(2, 11, "Organization", 0),
            m(3, 12, "Organization", 0),
            m(4, 12, "Organization", 0),
        ];
        let desired = BTreeMap::from([
            ((10, "Organization"), 0u8),
            ((12, "Organization"), 0u8),
            ((13, "Organization"), 2u8),
            ((13, "Organization::BillingManagement"), 1u8),
        ]);
        assert_eq!(
            ability_diff(&existing, &desired),
            vec![
                AbilityOp::SetAction { id: 1, action: 0 },
                AbilityOp::Delete { id: 2 },
                AbilityOp::Delete { id: 4 },
                AbilityOp::Insert { actor_id: 13, subject_type: "Organization", action: 2 },
                AbilityOp::Insert { actor_id: 13, subject_type: "Organization::BillingManagement", action: 1 },
            ]
        );
        assert!(ability_diff(&existing[..1], &BTreeMap::from([((10, "Organization"), 2u8)])).is_empty());
    }
}
