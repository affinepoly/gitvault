//! Raw rows and the pure row -> model mappings.

use gitvault_core::refs::Oid;
use gitvault_core::{RepoId, StorageError};
use gitvault_issues::ids::{IssueId, IssueNumber, PullRequestId, TeamId, UserId};
use gitvault_pulls::model::Merged;
use gitvault_pulls::review_requests::{ReviewRequest, ReviewRequestId, Reviewer};
use gitvault_pulls::reviews::ReviewId;
use gitvault_pulls::{BranchSide, PullRequest, Review};

use crate::pulls::legacy::{self, reviewer_type as rt};
use crate::pulls::bad_data;

/// `pull_requests` joined with its backing `issues` row, plus the actor of the
/// merge event (`PullRequest#merged_by`: the last merge event's actor,
/// pull_request.rb:1744-1747).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PullRow {
    pub id: u64,
    pub issue_id: u64,
    pub number: i32,
    pub repository_id: u64,
    pub pr_user_id: Option<u64>,
    pub issue_user_id: Option<u64>,
    pub title: Option<Vec<u8>>,
    /// zstd, as stored in `issues.compressed_body`.
    pub compressed_body: Option<Vec<u8>>,
    pub issue_state: Option<String>,
    pub base_repository_id: Option<u64>,
    pub head_repository_id: Option<u64>,
    pub base_ref: Option<Vec<u8>>,
    pub head_ref: Option<Vec<u8>>,
    pub base_sha: Option<String>,
    pub head_sha: Option<String>,
    pub merged: bool,
    pub merge_commit_sha: Option<String>,
    pub base_sha_on_merge: Option<String>,
    pub mergeable: Option<u8>,
    pub fork_collab_state: i32,
    pub reviewable_state: u8,
    pub merged_by: Option<u64>,
}

fn utf8(v: Vec<u8>, col: &str) -> Result<String, StorageError> {
    String::from_utf8(v).map_err(|_| bad_data(format!("{col}: invalid UTF-8")))
}

fn oid(v: Option<&str>, col: &str) -> Result<Oid, StorageError> {
    let raw = v.ok_or_else(|| bad_data(format!("{col}: NULL")))?;
    Oid::new(raw).ok_or_else(|| bad_data(format!("{col}: invalid oid {raw:?}")))
}

fn opt_oid(v: Option<&str>, col: &str) -> Result<Option<Oid>, StorageError> {
    v.filter(|s| !s.is_empty()).map(|s| oid(Some(s), col)).transpose()
}

fn repo(v: u64, col: &str) -> Result<RepoId, StorageError> {
    RepoId::new(v).ok_or_else(|| bad_data(format!("{col}: zero")))
}

/// Legacy `CompressedString` (lib/active_record/column_types/compressed_string.rb):
/// zstd level 3, blank stored as NULL (`compressed_body=` uses `presence`,
/// packages/issues/app/models/issue.rb:665-668).
pub fn compress_body(body: Option<&str>) -> Result<Option<Vec<u8>>, StorageError> {
    match body.filter(|b| !b.trim().is_empty()) {
        None => Ok(None),
        Some(b) => zstd::encode_all(b.as_bytes(), 3)
            .map(Some)
            .map_err(|e| bad_data(format!("issues.compressed_body: compress: {e}"))),
    }
}

pub fn decompress_body(raw: Option<Vec<u8>>) -> Result<Option<String>, StorageError> {
    match raw.filter(|r| !r.is_empty()) {
        None => Ok(None),
        Some(r) => {
            let bytes = zstd::decode_all(r.as_slice())
                .map_err(|e| bad_data(format!("issues.compressed_body: decompress: {e}")))?;
            utf8(bytes, "issues.compressed_body").map(Some)
        }
    }
}

pub fn pull_from_row(r: PullRow) -> Result<PullRequest, StorageError> {
    let author = r
        .pr_user_id
        .or(r.issue_user_id)
        .ok_or_else(|| bad_data("pull_requests.user_id and issues.user_id: NULL"))?;
    let merge_commit_sha = opt_oid(r.merge_commit_sha.as_deref(), "pull_requests.merge_commit_sha")?;
    let base_sha = oid(r.base_sha.as_deref(), "pull_requests.base_sha")?;
    let merged = if r.merged {
        let by = r.merged_by.ok_or_else(|| bad_data("merged pull request without a merge event actor"))?;
        let commit = merge_commit_sha
            .clone()
            .ok_or_else(|| bad_data("merged pull request without merge_commit_sha"))?;
        // Very old merges predate `base_sha_on_merge`; fall back to `base_sha`.
        let base = opt_oid(r.base_sha_on_merge.as_deref(), "pull_requests.base_sha_on_merge")?
            .unwrap_or_else(|| base_sha.clone());
        Some(Merged { by: UserId(by), merge_commit_sha: commit, base_sha: base })
    } else {
        None
    };
    let number = u64::try_from(r.number)
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| bad_data(format!("issues.number: invalid {}", r.number)))?;
    Ok(PullRequest {
        id: PullRequestId(r.id),
        issue_id: IssueId(r.issue_id),
        number: IssueNumber(number),
        repo: repo(r.repository_id, "pull_requests.repository_id")?,
        author: UserId(author),
        title: utf8(r.title.unwrap_or_default(), "issues.title")?,
        body: decompress_body(r.compressed_body)?,
        base: BranchSide {
            repo: r.base_repository_id.map(|v| repo(v, "base_repository_id")).transpose()?,
            owner_login: None,
            ref_name: utf8(r.base_ref.unwrap_or_default(), "pull_requests.base_ref")?,
            sha: base_sha,
        },
        head: BranchSide {
            repo: r.head_repository_id.map(|v| repo(v, "head_repository_id")).transpose()?,
            owner_login: None,
            ref_name: utf8(r.head_ref.unwrap_or_default(), "pull_requests.head_ref")?,
            sha: oid(r.head_sha.as_deref(), "pull_requests.head_sha")?,
        },
        reviewable_state: legacy::reviewable(r.reviewable_state)?,
        issue_open: legacy::issue_open(r.issue_state.as_deref())?,
        merged,
        fork_collab_allowed: legacy::fork_collab(r.fork_collab_state)?,
        mergeable: legacy::mergeable(r.mergeable)?,
        merge_commit_sha,
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewRow {
    pub id: u64,
    pub pull_request_id: u64,
    pub user_id: u64,
    pub state: i32,
    pub head_sha: String,
    pub body: Option<Vec<u8>>,
    pub merge_base_sha: Option<String>,
    pub comment_count: i64,
}

pub fn review_from_row(r: ReviewRow) -> Result<Review, StorageError> {
    Ok(Review {
        id: ReviewId(r.id),
        pull: PullRequestId(r.pull_request_id),
        user: UserId(r.user_id),
        state: legacy::review_state(r.state)?,
        body: r.body.map(|b| utf8(b, "pull_request_reviews.body")).transpose()?,
        head_sha: oid(Some(&r.head_sha), "pull_request_reviews.head_sha")?,
        merge_base_sha: opt_oid(r.merge_base_sha.as_deref(), "pull_request_reviews.merge_base_sha")?,
        comment_count: usize::try_from(r.comment_count).map_err(|_| bad_data("negative comment count"))?,
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewRequestRow {
    pub id: u64,
    pub pull_request_id: u64,
    pub reviewer_id: u64,
    pub reviewer_type: String,
    pub dismissed: bool,
    pub dismissed_via_assignment: bool,
}

pub fn reviewer_from_row(kind: &str, id: u64) -> Result<Reviewer, StorageError> {
    match kind {
        rt::USER => Ok(Reviewer::User(UserId(id))),
        rt::TEAM => Ok(Reviewer::Team(TeamId(id))),
        rt::BUSINESS_TEAM => Ok(Reviewer::BusinessTeam(id)),
        other => Err(bad_data(format!("review_requests.reviewer_type: unknown value {other:?}"))),
    }
}

pub fn reviewer_columns(r: Reviewer) -> (&'static str, u64) {
    match r {
        Reviewer::User(u) => (rt::USER, u.0),
        Reviewer::Team(t) => (rt::TEAM, t.0),
        Reviewer::BusinessTeam(b) => (rt::BUSINESS_TEAM, b),
    }
}

/// `fulfilled_by` comes from `pull_request_reviews_review_requests` rows
/// `(review_request_id, pull_request_review_id)`.
pub fn review_request_from_row(r: ReviewRequestRow, links: &[(u64, u64)]) -> Result<ReviewRequest, StorageError> {
    let mut fulfilled_by: Vec<ReviewId> =
        links.iter().filter(|(req, _)| *req == r.id).map(|(_, rev)| ReviewId(*rev)).collect();
    fulfilled_by.sort();
    Ok(ReviewRequest {
        id: ReviewRequestId(r.id),
        pull: PullRequestId(r.pull_request_id),
        reviewer: reviewer_from_row(&r.reviewer_type, r.reviewer_id)?,
        fulfilled_by,
        dismissed: r.dismissed,
        dismissed_via_assignment: r.dismissed_via_assignment,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_pulls::{ReviewState, ReviewableState};

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const C: &str = "cccccccccccccccccccccccccccccccccccccccc";

    fn row() -> PullRow {
        PullRow {
            id: 7,
            issue_id: 70,
            number: 3,
            repository_id: 1,
            pr_user_id: Some(5),
            issue_user_id: Some(5),
            title: Some(b"Fix it".to_vec()),
            compressed_body: compress_body(Some("body text")).unwrap(),
            issue_state: Some("open".into()),
            base_repository_id: Some(1),
            head_repository_id: Some(2),
            base_ref: Some(b"main".to_vec()),
            head_ref: Some(b"feature".to_vec()),
            base_sha: Some(A.into()),
            head_sha: Some(B.into()),
            merged: false,
            merge_commit_sha: None,
            base_sha_on_merge: None,
            mergeable: Some(1),
            fork_collab_state: 1,
            reviewable_state: 20,
            merged_by: None,
        }
    }

    #[test]
    fn open_pull_maps() {
        let p = pull_from_row(row()).unwrap();
        assert_eq!(p.id, PullRequestId(7));
        assert_eq!(p.issue_id, IssueId(70));
        assert_eq!(p.number, IssueNumber(3));
        assert_eq!(p.title, "Fix it");
        assert_eq!(p.body.as_deref(), Some("body text"));
        assert_eq!(p.base.ref_name, "main");
        assert_eq!(p.head.repo, RepoId::new(2));
        assert_eq!(p.reviewable_state, ReviewableState::Draft);
        assert!(p.issue_open && p.fork_collab_allowed && p.merged.is_none());
        assert_eq!(p.mergeable, Some(true));
    }

    #[test]
    fn merged_pull_uses_event_actor_and_falls_back_to_base_sha() {
        let mut r = row();
        r.merged = true;
        r.issue_state = Some("closed".into());
        r.merge_commit_sha = Some(C.into());
        r.merged_by = Some(9);
        let m = pull_from_row(r.clone()).unwrap().merged.unwrap();
        assert_eq!(m.by, UserId(9));
        assert_eq!(m.merge_commit_sha.as_str(), C);
        assert_eq!(m.base_sha.as_str(), A);
        r.base_sha_on_merge = Some(B.into());
        assert_eq!(pull_from_row(r.clone()).unwrap().merged.unwrap().base_sha.as_str(), B);
        r.merged_by = None;
        assert!(pull_from_row(r).is_err());
    }

    #[test]
    fn bad_rows_are_errors() {
        let mut r = row();
        r.reviewable_state = 3;
        assert!(pull_from_row(r).is_err());
        let mut r = row();
        r.head_sha = None;
        assert!(pull_from_row(r).is_err());
        let mut r = row();
        r.number = 0;
        assert!(pull_from_row(r).is_err());
        let mut r = row();
        r.compressed_body = Some(b"not zstd".to_vec());
        assert!(pull_from_row(r).is_err());
    }

    #[test]
    fn blank_body_is_null() {
        assert_eq!(compress_body(Some("  ")).unwrap(), None);
        assert_eq!(decompress_body(None).unwrap(), None);
    }

    #[test]
    fn review_maps() {
        let r = review_from_row(ReviewRow {
            id: 1,
            pull_request_id: 7,
            user_id: 8,
            state: 30,
            head_sha: A.into(),
            body: Some(b"nope".to_vec()),
            merge_base_sha: Some(String::new()),
            comment_count: 2,
        })
        .unwrap();
        assert_eq!(r.state, ReviewState::ChangesRequested);
        assert_eq!(r.merge_base_sha, None);
        assert_eq!(r.comment_count, 2);
        assert!(review_from_row(ReviewRow { state: 7, head_sha: A.into(), ..Default::default() }).is_err());
    }

    #[test]
    fn review_request_maps() {
        let base = ReviewRequestRow {
            id: 4,
            pull_request_id: 7,
            reviewer_id: 11,
            reviewer_type: "Team".into(),
            dismissed: true,
            dismissed_via_assignment: false,
        };
        let r = review_request_from_row(base.clone(), &[(4, 9), (5, 1), (4, 2)]).unwrap();
        assert_eq!(r.reviewer, Reviewer::Team(TeamId(11)));
        assert_eq!(r.fulfilled_by, vec![ReviewId(2), ReviewId(9)]);
        assert!(r.dismissed);
        for rev in [Reviewer::User(UserId(1)), Reviewer::Team(TeamId(2)), Reviewer::BusinessTeam(3)] {
            let (k, id) = reviewer_columns(rev);
            assert_eq!(reviewer_from_row(k, id).unwrap(), rev);
        }
        assert!(review_request_from_row(ReviewRequestRow { reviewer_type: "Bot".into(), ..base }, &[]).is_err());
    }
}
