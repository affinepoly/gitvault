//! Deleting analyses (`DELETE /repositories/{id}/code-scanning/analyses/{id}`,
//! described in app/api/description/operations/code-scanning/delete-analysis.yaml).
//!
//! Analyses of one configuration (ref, tool, category) form a set; only the
//! latest of a set is deletable, and deleting the last one of a set needs
//! `confirm_delete`. Deleting is an undo: the set's instances are
//! recomputed from the analyses that remain, so alerts it opened or fixed
//! go back to their earlier state, and alerts only it reported disappear.

use std::collections::{HashMap, HashSet};

use gitvault_core::{RepoId, StorageError};

use crate::ingest::InstanceSync;
use crate::model::{Analysis, InstanceSet};
use crate::ports::CodeScanningStore;

/// Why a deletion was refused, with legacy's status and message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeleteError {
    /// 404 `No analysis found for analysis ID <id>`.
    NotFound(u64),
    /// 400 with the message.
    Refused(&'static str),
    /// A store failed.
    Storage(StorageError),
}

impl From<StorageError> for DeleteError {
    fn from(e: StorageError) -> Self {
        DeleteError::Storage(e)
    }
}

/// Which analyses are the latest of their set.
pub struct AnalysisSets;

impl AnalysisSets {
    /// The ids of the latest analysis of each set.
    ///
    /// # Parameters:
    /// - `analyses`: a repository's analyses.
    ///
    /// # Returns
    /// The deletable ids.
    pub fn deletable(analyses: &[Analysis]) -> HashSet<u64> {
        let mut latest: HashMap<&InstanceSet, &Analysis> = HashMap::new();
        for a in analyses {
            match latest.get(&a.set) {
                Some(b) if b.order_key() >= a.order_key() => {}
                _ => {
                    latest.insert(&a.set, a);
                }
            }
        }
        latest.values().map(|a| a.id).collect()
    }
}

/// Deletes analyses.
pub struct AnalysisDeletion<'a, S> {
    /// The store.
    pub store: &'a S,
}

impl<S: CodeScanningStore> AnalysisDeletion<'_, S> {
    /// Refused: not the latest of its set.
    pub const NOT_DELETABLE: &'static str = "Analysis specified is not deletable.";
    /// Refused: the last of its set without `confirm_delete`.
    pub const LAST_OF_TYPE: &'static str =
        "Analysis is last of its type and deletion may result in the loss of historical alert data. Please specify confirm_delete.";

    /// Deletes an analysis.
    ///
    /// # Parameters:
    /// - `repo`: the repository.
    /// - `id`: the analysis.
    /// - `confirm_delete`: whether the request has `confirm_delete`.
    /// - `now`: the current time (Unix seconds).
    ///
    /// # Returns
    /// The id of the set's new latest analysis, or `None` when the set is
    /// now empty.
    ///
    /// # Errors
    /// 404 for an unknown analysis, 400 when it is not deletable or is the
    /// last of its set without confirmation, storage errors otherwise.
    pub async fn delete(&self, repo: RepoId, id: u64, confirm_delete: bool, now: u64) -> Result<Option<u64>, DeleteError> {
        let analyses = self.store.analyses(repo).await?;
        let target = analyses.iter().find(|a| a.id == id).ok_or(DeleteError::NotFound(id))?;
        let mut set: Vec<&Analysis> = analyses.iter().filter(|a| a.set == target.set).collect();
        set.sort_by_key(|a| a.order_key());
        if set.last().map(|a| a.id) != Some(id) {
            return Err(DeleteError::Refused(Self::NOT_DELETABLE));
        }
        if set.len() == 1 && !confirm_delete {
            return Err(DeleteError::Refused(Self::LAST_OF_TYPE));
        }
        let next = set.len().checked_sub(2).map(|i| set[i].id);
        let key = target.set.clone();
        self.store.delete_analysis(repo, id).await?;
        InstanceSync { store: self.store }.apply(repo, &key, now).await?;
        Ok(next)
    }
}
