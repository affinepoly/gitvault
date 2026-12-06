//! `gitvault_apps::ports::TokenStore` (installation access tokens, `ghs_`)
//! over the legacy tables.
//!
//! # Storage mapping
//!
//! | Model | Legacy storage |
//! |---|---|
//! | `hashed_value`, `expires_at` | `authentication_tokens.hashed_value`, `.expires_at_timestamp` (lodge); `token_last_eight` is left NULL (the port does not carry it) |
//! | unscoped grant | `authenticatable_type = 'IntegrationInstallation'`, `authenticatable_id` = installation. Read back as `installation_grant` of the installation's *current* state, as legacy authenticates the installation itself |
//! | scoped grant | a `scoped_integration_installations` row (collab) with `authorization_details` (schema v1, [`crate::credentials::legacy::encode_authorization_details`]) and `expires_at`; the token points at it with `authenticatable_type = 'ScopedIntegrationInstallation'` |
//!
//! `SiteScopedIntegrationInstallation` tokens are not modelled and read as a
//! storage error.
//!
//! # Atomicity
//!
//! An unscoped insert is one statement. A scoped insert spans collab and
//! lodge: the scoped row is inserted and committed first, then the token row;
//! if the token insert fails the scoped row is deleted again (best effort).
//! An orphaned scoped row grants nothing, since no token points at it.

use gitvault_apps::installation::{Installation, RepositorySelection};
use gitvault_apps::ports::TokenStore;
use gitvault_apps::token::{installation_grant, AccessGrant, InstallationToken};
use gitvault_core::StorageError;
use sqlx::Row;

use crate::credentials::apps::MysqlAppStore;
use crate::credentials::legacy::{self, authenticatable_type as at, AuthorizationDetails};
use crate::credentials::{bad_data, map_error, CredentialPools};

#[derive(Clone)]
pub struct MysqlInstallationTokenStore {
    apps: MysqlAppStore,
}

/// The `authorization_details` for a scoped grant.
pub fn details_for_grant(grant: &AccessGrant) -> AuthorizationDetails {
    let (all, ids) = match &grant.repositories {
        RepositorySelection::All => (Some(true), Default::default()),
        RepositorySelection::Selected(s) => (Some(false), s.iter().map(|r| r.get()).collect()),
    };
    AuthorizationDetails {
        permissions: grant.permissions.clone(),
        repository_all: all,
        repository_ids: ids,
    }
}

/// Rebuilds a scoped grant from its details and the parent installation.
/// `parent` (or absent) repository selection inherits the installation's.
pub fn grant_from_details(
    details: AuthorizationDetails,
    parent: &Installation,
) -> Result<AccessGrant, StorageError> {
    let repositories = match details.repository_all {
        Some(true) => RepositorySelection::All,
        Some(false) => {
            RepositorySelection::Selected(crate::credentials::apps::repo_ids(&details.repository_ids)?)
        }
        None => parent.repository_selection.clone(),
    };
    Ok(AccessGrant {
        installation_id: parent.id,
        target: parent.target,
        permissions: details.permissions,
        repositories,
        scoped: true,
    })
}

impl MysqlInstallationTokenStore {
    pub fn new(pools: CredentialPools) -> Self {
        Self {
            apps: MysqlAppStore::new(pools),
        }
    }

    /// Shares an `AppStore` (and its configuration).
    pub fn from_app_store(apps: MysqlAppStore) -> Self {
        Self { apps }
    }

    fn pools(&self) -> &CredentialPools {
        &self.apps.pools
    }

    async fn insert_token_row(
        &self,
        kind: &str,
        id: i64,
        token: &InstallationToken,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO authentication_tokens \
             (authenticatable_id, authenticatable_type, hashed_value, created_at, updated_at, expires_at_timestamp) \
             VALUES (?, ?, ?, UTC_TIMESTAMP(), UTC_TIMESTAMP(), ?)",
        )
        .bind(id)
        .bind(kind)
        .bind(token.hashed_value.as_bytes())
        .bind(token.expires_at)
        .execute(&self.pools().lodge)
        .await
        .map(|_| ())
        .map_err(|e| map_error(&e, "authentication_tokens"))
    }

    async fn insert_token(&self, token: &InstallationToken) -> Result<(), StorageError> {
        let installation_id = token.grant.installation_id.0 as i64;
        if !token.grant.scoped {
            return self
                .insert_token_row(at::INSTALLATION, installation_id, token)
                .await;
        }
        let details = legacy::encode_authorization_details(
            &details_for_grant(&token.grant),
            token.grant.target,
        )?;
        let mut tx = self
            .pools()
            .collab
            .begin()
            .await
            .map_err(|e| map_error(&e, "transaction"))?;
        sqlx::query(
            "INSERT INTO scoped_integration_installations \
             (integration_installation_id, created_at, updated_at, expires_at, authorization_details) \
             VALUES (?, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6), ?, CAST(? AS JSON))",
        )
        .bind(installation_id)
        .bind(token.expires_at)
        .bind(details)
        .execute(&mut *tx)
        .await
        .map_err(|e| map_error(&e, "scoped_integration_installations"))?;
        let scoped_id: i64 = sqlx::query_scalar("SELECT CAST(LAST_INSERT_ID() AS SIGNED)")
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| map_error(&e, "scoped_integration_installations"))?;
        tx.commit()
            .await
            .map_err(|e| map_error(&e, "transaction"))?;

        if let Err(e) = self.insert_token_row(at::SCOPED, scoped_id, token).await {
            let _ = sqlx::query("DELETE FROM scoped_integration_installations WHERE id = ?")
                .bind(scoped_id)
                .execute(&self.pools().collab)
                .await;
            return Err(e);
        }
        Ok(())
    }

    async fn find(&self, hashed_value: &str) -> Result<Option<InstallationToken>, StorageError> {
        let r = sqlx::query(
            "SELECT authenticatable_id, CAST(authenticatable_type AS CHAR) AS authenticatable_type, \
             expires_at_timestamp FROM authentication_tokens WHERE hashed_value = ?",
        )
        .bind(hashed_value.as_bytes())
        .fetch_optional(&self.pools().lodge)
        .await
        .map_err(|e| map_error(&e, "authentication_tokens"))?;
        let Some(r) = r else { return Ok(None) };
        let (id, kind, expires_at) = (|| -> Result<(i64, String, Option<i64>), sqlx::Error> {
            Ok((
                r.try_get("authenticatable_id")?,
                r.try_get("authenticatable_type")?,
                r.try_get("expires_at_timestamp")?,
            ))
        })()
        .map_err(|e| map_error(&e, "authentication_tokens"))?;
        let expires_at = expires_at
            .ok_or_else(|| bad_data("installation token without expires_at_timestamp"))?;
        let id = u64::try_from(id).map_err(|_| bad_data("negative authenticatable_id"))?;

        let grant = match kind.as_str() {
            at::INSTALLATION => match self.apps.load_installation(id).await? {
                Some(inst) => installation_grant(&inst),
                None => return Ok(None),
            },
            at::SCOPED => {
                let row: Option<(i64, Option<String>)> = sqlx::query_as(
                    "SELECT integration_installation_id, CAST(authorization_details AS CHAR) \
                     FROM scoped_integration_installations WHERE id = ?",
                )
                .bind(id as i64)
                .fetch_optional(&self.pools().collab)
                .await
                .map_err(|e| map_error(&e, "scoped_integration_installations"))?;
                let Some((parent_id, details)) = row else {
                    return Ok(None);
                };
                let details = legacy::decode_authorization_details(&details.ok_or_else(|| {
                    bad_data("scoped installation without authorization_details")
                })?)?;
                let parent_id =
                    u64::try_from(parent_id).map_err(|_| bad_data("negative installation id"))?;
                let Some(parent) = self.apps.load_installation(parent_id).await? else {
                    return Ok(None);
                };
                grant_from_details(details, &parent)?
            }
            at::SITE_SCOPED => {
                return Err(bad_data(
                    "site-scoped installation tokens are not supported",
                ))
            }
            other => return Err(bad_data(format!("unknown authenticatable_type {other}"))),
        };
        Ok(Some(InstallationToken {
            hashed_value: hashed_value.to_owned(),
            grant,
            expires_at,
        }))
    }
}

impl TokenStore for MysqlInstallationTokenStore {
    async fn insert<'a>(&'a self, token: &'a InstallationToken) -> Result<(), StorageError> {
        self.insert_token(token).await
    }

    async fn find_by_hash<'a>(
        &'a self,
        hashed_value: &'a str,
    ) -> Result<Option<InstallationToken>, StorageError> {
        self.find(hashed_value).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_apps::installation::InstallationId;
    use gitvault_apps::integration::IntegrationId;
    use gitvault_apps::{Account, Level};
    use gitvault_core::RepoId;
    use std::collections::BTreeMap;

    fn rid(n: u64) -> RepoId {
        RepoId::new(n).unwrap()
    }

    fn parent() -> Installation {
        Installation {
            id: InstallationId(3),
            integration_id: IntegrationId(1),
            target: Account::org(8),
            repository_selection: RepositorySelection::Selected([rid(1), rid(2)].into()),
            version_number: 1,
            permissions: BTreeMap::new(),
            events: vec![],
            integrator_suspended_at: None,
            user_suspended: None,
        }
    }

    #[test]
    fn scoped_grant_round_trips() {
        let mut perms = BTreeMap::new();
        perms.insert("contents".to_owned(), Level::Read);
        let g = AccessGrant {
            installation_id: InstallationId(3),
            target: Account::org(8),
            permissions: perms,
            repositories: RepositorySelection::Selected([rid(2)].into()),
            scoped: true,
        };
        let json = legacy::encode_authorization_details(&details_for_grant(&g), g.target).unwrap();
        let back = grant_from_details(
            legacy::decode_authorization_details(&json).unwrap(),
            &parent(),
        )
        .unwrap();
        assert_eq!(back, g);
    }

    #[test]
    fn parent_selection_is_inherited() {
        let d = legacy::decode_authorization_details(
            r#"{"version":1,"selections":{"repository":"parent"}}"#,
        )
        .unwrap();
        assert_eq!(
            grant_from_details(d, &parent()).unwrap().repositories,
            parent().repository_selection
        );
    }
}
