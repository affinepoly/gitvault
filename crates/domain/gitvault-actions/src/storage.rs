//! Artifacts and caches: the metadata Rails keeps, retention, and size limits.
//!
//! Artifact blobs live in the results service and cache entries entirely in
//! the cache service; Rails keeps artifact rows (`packages/actions/app/models/artifact.rb`)
//! and the two configurable limits (`lib/configurable/actions_retention_limit.rb`,
//! `packages/actions/app/models/configurable/actions_cache_size_limit.rb`).

use crate::error::ActionsError;
use crate::{Timestamp, DAY};

/// `ARTIFACT_DEFAULT_RETENTION_DAYS` (artifact.rb:40).
pub const ARTIFACT_DEFAULT_RETENTION_DAYS: i64 = 90;
/// `MAX_READ_LIMIT` (artifact.rb:35).
pub const ARTIFACT_MAX_READ_LIMIT: usize = 1_000;
/// `ARTIFACTS_V3_CUTOFF_DATE` 2025-05-10T00:00:00Z (artifact.rb:38).
pub const ARTIFACTS_V3_CUTOFF_DATE: Timestamp = 1_746_835_200;

/// An artifact row (artifact.rb:6-20).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
    pub id: u64,
    pub repository_id: u64,
    pub check_suite_id: u64,
    pub workflow_run_id: Option<u64>,
    pub name: String,
    pub size: u64,
    pub source_url: String,
    /// `upload_hash`, exposed as `digest`.
    pub digest: Option<String>,
    pub created_at: Timestamp,
    pub expires_at: Option<Timestamp>,
}

impl Artifact {
    /// Presence validations (artifact.rb:18-20); messages are ActiveModel's.
    pub fn validate(&self) -> Result<(), ActionsError> {
        for (field, blank) in [("Source url", self.source_url.is_empty()), ("Name", self.name.is_empty())] {
            if blank {
                return Err(ActionsError::invalid(format!("{field} can't be blank")));
            }
        }
        Ok(())
    }

    /// `effective_expires_at` (artifact.rb:66-73).
    pub fn effective_expires_at(&self) -> Timestamp {
        self.expires_at.unwrap_or(self.created_at + ARTIFACT_DEFAULT_RETENTION_DAYS * DAY)
    }

    /// `expired?` (artifact.rb:45-51).
    pub fn expired(&self, now: Timestamp) -> bool {
        self.effective_expires_at() < now
    }

    /// `expires_after_cutoff_date?` (artifact.rb:53-59).
    pub fn expires_after_cutoff_date(&self) -> bool {
        self.effective_expires_at() > ARTIFACTS_V3_CUTOFF_DATE
    }
}

/// `Configurable::ActionsRetentionLimit` bounds (actions_retention_limit.rb:9-13).
pub const RETENTION_MIN: u32 = 1;
pub const RETENTION_MAX: u32 = 400;
pub const RETENTION_DEFAULT: u32 = 90;
pub const RETENTION_DOTCOM_PUBLIC_REPO_MAX: u32 = 90;

/// Where a retention limit is being read or set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetentionContext {
    pub is_repository: bool,
    pub repository_public: bool,
    pub enterprise: bool,
    /// The configuration owner's effective limit, if the owner has one.
    pub owner_limit: Option<u32>,
}

/// `max_allowed_actions_retention_limit` (actions_retention_limit.rb:21-29).
pub fn max_allowed_retention(ctx: RetentionContext) -> u32 {
    let type_max = if !ctx.enterprise && ctx.is_repository && ctx.repository_public {
        RETENTION_DOTCOM_PUBLIC_REPO_MAX
    } else {
        RETENTION_MAX
    };
    ctx.owner_limit.unwrap_or(RETENTION_MAX).min(type_max)
}

/// `actions_retention_limit` (actions_retention_limit.rb:15-19).
pub fn effective_retention(configured: Option<u32>, ctx: RetentionContext) -> u32 {
    configured.unwrap_or(RETENTION_DEFAULT).min(max_allowed_retention(ctx)).max(RETENTION_MIN)
}

/// `set_actions_retention_limit` (actions_retention_limit.rb:31-36).
pub fn validate_retention(limit: u32, ctx: RetentionContext) -> Result<(), ActionsError> {
    let max = max_allowed_retention(ctx);
    if (RETENTION_MIN..=max).contains(&limit) {
        Ok(())
    } else {
        Err(ActionsError::invalid(format!("Retention value must be between {RETENTION_MIN} and {max}.")))
    }
}

/// `Configurable::ActionsCacheSizeLimit` in GB (actions_cache_size_limit.rb:9-11).
pub const CACHE_SIZE_MIN_GB: u32 = 1;
pub const CACHE_SIZE_MAX_GB: u32 = 25;
pub const CACHE_SIZE_DEFAULT_GB: u32 = 10;
/// Default page size for cache listings (app/api/actions_cache.rb:227-229).
pub const CACHE_DEFAULT_PER_PAGE: usize = 30;

/// `actions_cache_size_limit` (actions_cache_size_limit.rb:13-16).
pub fn effective_cache_size_gb(configured: Option<u32>, max_configured: Option<u32>) -> u32 {
    configured.unwrap_or(CACHE_SIZE_DEFAULT_GB).min(max_configured.unwrap_or(CACHE_SIZE_MAX_GB))
}

/// `set_actions_cache_size_limit` (actions_cache_size_limit.rb:36-42).
pub fn validate_cache_size_gb(limit: u32, max_configured: Option<u32>) -> Result<(), ActionsError> {
    let max = max_configured.unwrap_or(CACHE_SIZE_MAX_GB);
    if (CACHE_SIZE_MIN_GB..=max).contains(&limit) {
        Ok(())
    } else {
        Err(ActionsError::invalid(format!("Repository cache size limit must be between {CACHE_SIZE_MIN_GB} and {max}.")))
    }
}

/// `set_actions_cache_size_limit_enterprise` (actions_cache_size_limit.rb:23-34).
pub fn validate_cache_size_enterprise(limit: Option<u32>, upper_limit: Option<u32>, current_max: Option<u32>) -> Result<(), ActionsError> {
    if let Some(upper) = upper_limit {
        if upper < CACHE_SIZE_MIN_GB {
            return Err(ActionsError::invalid(format!(
                "Maximum repository cache size limit (max_repo_cache_size_limit_in_gb) must be greater than or equal to {CACHE_SIZE_MIN_GB}"
            )));
        }
        if let Some(l) = limit.filter(|l| !(CACHE_SIZE_MIN_GB..=upper).contains(l)) {
            return Err(ActionsError::invalid(format!(
                "Repository cache size limit of {l} must be between {CACHE_SIZE_MIN_GB} and {upper}(max_repo_cache_size_limit_in_gb)."
            )));
        }
    } else {
        let max = current_max.unwrap_or(CACHE_SIZE_MAX_GB);
        if let Some(l) = limit.filter(|l| !(CACHE_SIZE_MIN_GB..=max).contains(l)) {
            return Err(ActionsError::invalid(format!(
                "Repository cache size limit of {l} must be between {CACHE_SIZE_MIN_GB} and {max}(max_repo_cache_size_limit_in_gb)."
            )));
        }
    }
    Ok(())
}

/// A cache entry as the cache service reports it (cache_entry.rb:4-24).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheEntry {
    pub id: u64,
    /// The ref scope, e.g. `refs/heads/main`.
    pub scope: String,
    pub key: String,
    pub version: String,
    pub size: u64,
    pub created_at: Option<Timestamp>,
    pub last_accessed_at: Option<Timestamp>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(public: bool) -> RetentionContext {
        RetentionContext { is_repository: true, repository_public: public, enterprise: false, owner_limit: None }
    }

    #[test]
    fn artifact_expiry() {
        let a = Artifact {
            id: 1,
            repository_id: 1,
            check_suite_id: 1,
            workflow_run_id: None,
            name: "a".into(),
            size: 1,
            source_url: "u".into(),
            digest: None,
            created_at: 0,
            expires_at: None,
        };
        assert!(!a.expired(90 * DAY));
        assert!(a.expired(90 * DAY + 1));
        let b = Artifact { expires_at: Some(10), ..a.clone() };
        assert!(b.expired(11));
        assert!(Artifact { name: String::new(), ..a }.validate().is_err());
    }

    #[test]
    fn retention() {
        assert_eq!(effective_retention(None, ctx(false)), 90);
        assert_eq!(effective_retention(Some(400), ctx(true)), 90);
        assert_eq!(effective_retention(Some(0), ctx(false)), 1);
        let owned = RetentionContext { owner_limit: Some(30), ..ctx(false) };
        assert_eq!(effective_retention(Some(200), owned), 30);
        assert_eq!(validate_retention(91, ctx(true)).unwrap_err().message(), "Retention value must be between 1 and 90.");
        assert!(validate_retention(400, ctx(false)).is_ok());
    }

    #[test]
    fn cache_limits() {
        assert_eq!(effective_cache_size_gb(None, None), 10);
        assert_eq!(effective_cache_size_gb(Some(30), Some(20)), 20);
        assert_eq!(validate_cache_size_gb(26, None).unwrap_err().message(), "Repository cache size limit must be between 1 and 25.");
        assert!(validate_cache_size_enterprise(Some(50), Some(100), None).is_ok());
        assert!(validate_cache_size_enterprise(None, Some(0), None).is_err());
    }
}
