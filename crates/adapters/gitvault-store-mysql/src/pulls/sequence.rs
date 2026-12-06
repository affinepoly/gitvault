//! Per-repository issue/pull request numbers (legacy `Sequence.next(repository)`,
//! packages/substrate/app/models/sequence.rb:148-170).
//!
//! `Repository#sequence_type` is `RepositorySequence`
//! (packages/repositories/app/models/repository/sequence.rb:17-19), so for a
//! repository context `Sequence` takes the *extracted* branch
//! (`extracted_context_sequence_class`, sequence.rb:225-237) and runs
//! `update_extracted_context_sequence` (sequence.rb:239-256) on
//! `repository_sequences`, not the generic `sequences` table:
//!
//! ```sql
//! UPDATE repository_sequences SET number = LAST_INSERT_ID(number + 1), updated_at = NOW()
//! WHERE repository_id = ?
//! ```
//!
//! and reads the number back with `last_insert_id`. The row is created with
//! the repository (`after_create :create_sequence`, repository.rb:945); a
//! missing row is an error, as in legacy (`raise Error, "No sequence ..."`).
//! The `UPDATE` is atomic on its own, so no transaction is needed.

use gitvault_core::{RepoId, StorageError};
use gitvault_issues::ids::IssueNumber;
use sqlx::MySqlPool;

use crate::pulls::{bad_data, se};

pub const NEXT_SQL: &str = "UPDATE repository_sequences SET number = LAST_INSERT_ID(number + 1), updated_at = NOW() \
     WHERE repository_id = ?";

/// Allocates the next number for `repo`. `pool` is the `repositories` keyspace.
pub async fn next_number(pool: &MySqlPool, repo: RepoId) -> Result<IssueNumber, StorageError> {
    let res = sqlx::query(NEXT_SQL)
        .bind(repo.get())
        .execute(pool)
        .await
        .map_err(se("repository_sequences"))?;
    number_from_result(res.rows_affected(), res.last_insert_id(), repo)
}

/// Pure check of the `UPDATE` result.
pub fn number_from_result(rows: u64, last_insert_id: u64, repo: RepoId) -> Result<IssueNumber, StorageError> {
    match (rows, last_insert_id) {
        (0, _) => Err(bad_data(format!("no sequence for repository {repo}"))),
        (_, 0) => Err(bad_data(format!("sequence for repository {repo} returned 0"))),
        (_, n) => Ok(IssueNumber(n)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_checks() {
        let r = RepoId::new(1).unwrap();
        assert_eq!(number_from_result(1, 5, r).unwrap(), IssueNumber(5));
        assert!(number_from_result(0, 0, r).is_err());
        assert!(number_from_result(1, 0, r).is_err());
    }
}
