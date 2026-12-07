//! Repository settings that legacy keeps in `configuration_entries`
//! (`gitvault_repos::RepoSettings`): discussions and the pull request merge
//! settings.
//!
//! Keys and values, as the legacy `Configurable` modules read and write
//! them (`Configuration::TRUE`/`FALSE` are `"true"`/`"false"`):
//!
//! | Setting | Key | Read | Write |
//! |---|---|---|---|
//! | `has_discussions` | `discussions.enable` (lib/configurable/discussions_enablement.rb) | `enabled?` | `enable!`/`disable!` (final) |
//! | `allow_merge_commit` | `merge_commits_disabled` (packages/pull_requests/.../merge_commits.rb) | not `enabled?` | allow: `delete`; disallow: `enable` |
//! | `allow_squash_merge` | `squash_commits_disabled` | not `enabled?` | as above |
//! | `allow_rebase_merge` | `rebase_commits_disabled` | not `enabled?` | as above |
//! | `allow_auto_merge` | `auto_merge` (lib/configurable/auto_merge.rb) | `enabled?` | `enable`/`disable` |
//! | `delete_branch_on_merge` | `allow_auto_deleting_branches` | `enabled?` | `enable!`/`disable!` (final) |
//! | `allow_update_branch` | `allow_update_branch` | `enabled?` | `enable!`/`disable!` (final) |
//! | `squash_merge_commit_title`, `squash_merge_commit_message`, `merge_commit_title`, `merge_commit_message` | the same names | `get(KEY) \|\| default` | `set` |
//!
//! `use_squash_pr_title_as_default` is not stored: legacy ignores it on
//! update (`update_merge_settings` never reads it) and serializes
//! `squash_pr_title_enabled?`, a `PR_TITLE` squash title
//! (app/api/serializer/repositories_dependency.rb:437-438).
//!
//! Reads apply the legacy cascade (global, business, owner, repository; see
//! [`super::config`]). Writes go to the repository's own entries; the
//! updater is the repository owner, because the settings port carries no
//! actor.

use gitvault_core::{RepoId, StorageError};
use gitvault_repos::settings::{
    RepoSettings, MERGE_MESSAGE_VALUES, MERGE_TITLE_VALUES, SQUASH_MESSAGE_VALUES, SQUASH_TITLE_VALUES,
};
use sqlx::MySqlPool;

use super::account::business_of;
use super::config;
use super::legacy::CONFIG_TRUE;
use super::Pools;
use crate::map_error;

/// `Configuration::FALSE`.
const CONFIG_FALSE: &str = "false";

/// The configuration keys, in [`MysqlRepoSettings::NAMES`] order.
mod key {
    pub const DISCUSSIONS: &str = "discussions.enable";
    pub const MERGE_DISABLED: &str = "merge_commits_disabled";
    pub const SQUASH_DISABLED: &str = "squash_commits_disabled";
    pub const REBASE_DISABLED: &str = "rebase_commits_disabled";
    pub const AUTO_MERGE: &str = "auto_merge";
    pub const DELETE_BRANCH: &str = "allow_auto_deleting_branches";
    pub const UPDATE_BRANCH: &str = "allow_update_branch";
    pub const SQUASH_TITLE: &str = "squash_merge_commit_title";
    pub const SQUASH_MESSAGE: &str = "squash_merge_commit_message";
    pub const MERGE_TITLE: &str = "merge_commit_title";
    pub const MERGE_MESSAGE: &str = "merge_commit_message";
}

/// One write to a repository's own entries.
enum Write {
    /// `set(name, value)` (`final` as given).
    Set(&'static str, &'static str, bool),
    /// `delete(name)`.
    Delete(&'static str),
}

/// Repository settings over `configuration_entries`.
#[derive(Clone)]
pub struct MysqlRepoSettings {
    pools: Pools,
}

impl MysqlRepoSettings {
    const NAMES: [&'static str; 11] = [
        key::DISCUSSIONS,
        key::MERGE_DISABLED,
        key::SQUASH_DISABLED,
        key::REBASE_DISABLED,
        key::AUTO_MERGE,
        key::DELETE_BRANCH,
        key::UPDATE_BRANCH,
        key::SQUASH_TITLE,
        key::SQUASH_MESSAGE,
        key::MERGE_TITLE,
        key::MERGE_MESSAGE,
    ];

    /// The store.
    ///
    /// # Parameters:
    /// - `pools`: `configurations` for the entries, `repositories` for the
    ///   repository's owner, `users` for the owner's business.
    ///
    /// # Returns
    /// The store.
    pub fn new(pools: Pools) -> Self {
        Self { pools }
    }

    /// The repository's owner and the owner's business.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// `(owner_id, business_id)`, or `None` when the repository is gone.
    ///
    /// # Errors
    /// The query's storage error.
    async fn owner(&self, repo: RepoId) -> Result<Option<(u64, Option<u64>)>, StorageError> {
        let row: Option<(u64, Option<u64>)> =
            sqlx::query_as("SELECT owner_id, organization_id FROM repositories WHERE id = ?")
                .bind(repo.get())
                .fetch_optional(&self.pools.repositories)
                .await
                .map_err(|e| map_error(&e, "repositories"))?;
        let Some((owner, org)) = row else { return Ok(None) };
        let business = match org {
            Some(o) if o == owner => business_of(&self.pools.users, o).await?,
            _ => None,
        };
        Ok(Some((owner, business)))
    }

    /// The effective settings: legacy's defaults where no entry applies.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    ///
    /// # Returns
    /// The settings.
    ///
    /// # Errors
    /// A storage error from the reads.
    pub async fn get(&self, repo: RepoId) -> Result<RepoSettings, StorageError> {
        let Some((owner, business)) = self.owner(repo).await? else { return Ok(RepoSettings::defaults()) };
        let cfg = config::load(
            &self.pools.configurations,
            &Self::NAMES,
            config::Targets { business, user: Some(owner), repository: Some(repo.get()) },
        )
        .await?;
        let on = |k: &str| cfg.get(k).map(String::as_str) == Some(CONFIG_TRUE);
        let pick = |k: &str, values: &[&'static str], default: &'static str| -> &'static str {
            cfg.get(k).and_then(|v| values.iter().copied().find(|x| x == v)).unwrap_or(default)
        };
        let d = RepoSettings::defaults();
        let squash_title = pick(key::SQUASH_TITLE, &SQUASH_TITLE_VALUES, d.squash_merge_commit_title);
        let squash_message = pick(key::SQUASH_MESSAGE, &SQUASH_MESSAGE_VALUES, d.squash_merge_commit_message);
        Ok(RepoSettings {
            has_discussions: on(key::DISCUSSIONS),
            allow_merge_commit: !on(key::MERGE_DISABLED),
            allow_squash_merge: !on(key::SQUASH_DISABLED),
            allow_rebase_merge: !on(key::REBASE_DISABLED),
            allow_auto_merge: on(key::AUTO_MERGE),
            delete_branch_on_merge: on(key::DELETE_BRANCH),
            allow_update_branch: on(key::UPDATE_BRANCH),
            use_squash_pr_title_as_default: squash_title == "PR_TITLE",
            squash_merge_commit_title: squash_title,
            squash_merge_commit_message: squash_message,
            merge_commit_title: pick(key::MERGE_TITLE, &MERGE_TITLE_VALUES, d.merge_commit_title),
            merge_commit_message: pick(key::MERGE_MESSAGE, &MERGE_MESSAGE_VALUES, d.merge_commit_message),
        })
    }

    /// The entry writes that turn `before` into `after`.
    ///
    /// # Parameters:
    /// - `before`: the current settings.
    /// - `after`: the new settings.
    ///
    /// # Returns
    /// One write per changed setting, as legacy's `Configurable` methods
    /// write it.
    fn writes(before: &RepoSettings, after: &RepoSettings) -> Vec<Write> {
        let flag = |v: bool| if v { CONFIG_TRUE } else { CONFIG_FALSE };
        let mut w = Vec::new();
        if before.has_discussions != after.has_discussions {
            w.push(Write::Set(key::DISCUSSIONS, flag(after.has_discussions), true));
        }
        for (b, a, k) in [
            (before.allow_merge_commit, after.allow_merge_commit, key::MERGE_DISABLED),
            (before.allow_squash_merge, after.allow_squash_merge, key::SQUASH_DISABLED),
            (before.allow_rebase_merge, after.allow_rebase_merge, key::REBASE_DISABLED),
        ] {
            if b != a {
                w.push(if a { Write::Delete(k) } else { Write::Set(k, CONFIG_TRUE, false) });
            }
        }
        if before.allow_auto_merge != after.allow_auto_merge {
            w.push(Write::Set(key::AUTO_MERGE, flag(after.allow_auto_merge), false));
        }
        if before.delete_branch_on_merge != after.delete_branch_on_merge {
            w.push(Write::Set(key::DELETE_BRANCH, flag(after.delete_branch_on_merge), true));
        }
        if before.allow_update_branch != after.allow_update_branch {
            w.push(Write::Set(key::UPDATE_BRANCH, flag(after.allow_update_branch), true));
        }
        for (b, a, k) in [
            (before.squash_merge_commit_title, after.squash_merge_commit_title, key::SQUASH_TITLE),
            (before.squash_merge_commit_message, after.squash_merge_commit_message, key::SQUASH_MESSAGE),
            (before.merge_commit_title, after.merge_commit_title, key::MERGE_TITLE),
            (before.merge_commit_message, after.merge_commit_message, key::MERGE_MESSAGE),
        ] {
            if b != a {
                w.push(Write::Set(k, a, false));
            }
        }
        w
    }

    /// Writes the settings that changed, in one transaction.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `before`: the settings the change was computed from.
    /// - `after`: the new settings.
    ///
    /// # Note
    /// `use_squash_pr_title_as_default` has no entry of its own (see the
    /// module docs).
    ///
    /// # Errors
    /// `StorageError::Other` when the repository is gone; a storage error
    /// from the writes.
    pub async fn put(&self, repo: RepoId, before: &RepoSettings, after: &RepoSettings) -> Result<(), StorageError> {
        let writes = Self::writes(before, after);
        if writes.is_empty() {
            return Ok(());
        }
        let Some((owner, _)) = self.owner(repo).await? else {
            return Err(StorageError::Other(format!("repositories: no repository {}", repo.get())));
        };
        let err = |e: sqlx::Error| map_error(&e, "configuration_entries");
        let mut tx = self.pools.configurations.begin().await.map_err(err)?;
        for w in writes {
            match w {
                Write::Set(name, value, is_final) => {
                    sqlx::query(
                        "INSERT INTO configuration_entries (target_id, target_type, updater_id, name, value, final, created_at, updated_at) \
                         VALUES (?, 'Repository', ?, ?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP()) \
                         ON DUPLICATE KEY UPDATE value = VALUES(value), final = VALUES(final), \
                         updater_id = VALUES(updater_id), updated_at = UTC_TIMESTAMP()",
                    )
                    .bind(repo.get())
                    .bind(owner)
                    .bind(name)
                    .bind(value)
                    .bind(is_final)
                    .execute(&mut *tx)
                    .await
                    .map_err(err)?;
                }
                Write::Delete(name) => {
                    sqlx::query("DELETE FROM configuration_entries WHERE target_type = 'Repository' AND target_id = ? AND name = ?")
                        .bind(repo.get())
                        .bind(name)
                        .execute(&mut *tx)
                        .await
                        .map_err(err)?;
                }
            }
        }
        tx.commit().await.map_err(err)
    }

    /// The pool the entries are in.
    ///
    /// # Returns
    /// The `configurations` pool.
    pub fn pool(&self) -> &MySqlPool {
        &self.pools.configurations
    }
}
