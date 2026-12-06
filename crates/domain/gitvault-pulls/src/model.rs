//! The pull request record (legacy `PullRequest`,
//! packages/pull_requests/app/models/pull_request.rb) and its create/update
//! validations.
//!
//! Title and body live on the backing issue in legacy (`Issue` validations,
//! packages/issues/app/models/issue.rb:137-147). They are validated here too,
//! because opening a pull request creates that issue in the same operation.

use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;
use gitvault_issues::ids::{IssueId, IssueNumber, PullRequestId, UserId};

use crate::error::{FieldError, PullError};

/// Legacy `Issue::TITLE_BYTESIZE_LIMIT` (issue.rb:123).
pub const TITLE_BYTESIZE_LIMIT: usize = 1024;
/// Legacy `MYSQL_UNICODE_BLOB_LIMIT` (lib/github/config/mysql.rb:253).
pub const BODY_BYTESIZE_LIMIT: usize = 262_144;
/// Legacy `length: { maximum: MYSQL_UNICODE_BLOB_LIMIT / 4, if: :new_record? }` (issue.rb:141-143).
pub const BODY_CHAR_LIMIT: usize = BODY_BYTESIZE_LIMIT / 4;
/// Legacy `MergeQueue::READ_ONLY_BRANCH_SHORT_PREFIX` (merge_queue.rb:13).
pub const MERGE_QUEUE_BRANCH_PREFIX: &str = "gh-readonly-queue/";

/// Legacy `enum :reviewable_state, { ready: 0, in_progress: 10, draft: 20 }`
/// (pull_request.rb:412). `draft?` is `reviewable_state == draft`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewableState {
    Ready,
    InProgress,
    Draft,
}

/// Legacy `PullRequest#state` (pull_request.rb:758-762).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullState {
    Open,
    Closed,
    Merged,
}

/// One side of a pull request. `repo` is `None` when the head fork was
/// deleted (legacy `head_repository` nil). `owner_login` is the repository
/// owner's display login, used in `head`, labels and the merge commit title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchSide {
    pub repo: Option<RepoId>,
    pub owner_login: Option<String>,
    /// Short branch name as stored (legacy `head_ref` / `base_ref`).
    pub ref_name: String,
    pub sha: Oid,
}

impl BranchSide {
    /// Legacy `safe_ref_name`: strips a leading `refs/heads/`.
    pub fn ref_short(&self) -> &str {
        self.ref_name
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.ref_name)
    }

    /// Legacy `qualified_base_ref_name` / `qualified_head_ref_name`.
    pub fn qualified_ref(&self) -> String {
        format!("refs/heads/{}", self.ref_short())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    pub by: UserId,
    /// The commit the base branch was moved to.
    pub merge_commit_sha: Oid,
    /// Base tip before the merge (legacy `base_sha_on_merge`).
    pub base_sha: Oid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    pub id: PullRequestId,
    /// The backing issue row; the number is shared with it.
    pub issue_id: IssueId,
    pub number: IssueNumber,
    /// Legacy `repository_id`, equal to `base_repository_id` outside advisory workspaces.
    pub repo: RepoId,
    pub author: UserId,
    pub title: String,
    pub body: Option<String>,
    pub base: BranchSide,
    pub head: BranchSide,
    pub reviewable_state: ReviewableState,
    /// State of the backing issue (`issues.state == "open"`).
    pub issue_open: bool,
    pub merged: Option<Merged>,
    /// Legacy `fork_collab_state == allowed` (pull_request.rb:421).
    pub fork_collab_allowed: bool,
    /// Legacy `mergeable` column: `None` unknown, `Some(false)` conflicts.
    pub mergeable: Option<bool>,
    /// Legacy `merge_commit_sha`: the prepared test-merge commit.
    pub merge_commit_sha: Option<Oid>,
}

impl PullRequest {
    pub fn is_draft(&self) -> bool {
        self.reviewable_state == ReviewableState::Draft
    }

    /// Legacy `open?` (pull_request.rb:706-708).
    pub fn is_open(&self) -> bool {
        self.issue_open
    }

    pub fn is_merged(&self) -> bool {
        self.merged.is_some()
    }

    /// Legacy `state` (pull_request.rb:758-762): open wins over merged.
    pub fn state(&self) -> PullState {
        if self.is_open() {
            PullState::Open
        } else if self.is_merged() {
            PullState::Merged
        } else {
            PullState::Closed
        }
    }

    /// Legacy `cross_repo?` (pull_request.rb:2677-2679).
    pub fn is_cross_repo(&self) -> bool {
        self.head.repo != self.base.repo
    }

    /// Legacy `fork_collab_granted?` (pull_request.rb:5052-5054), serialized
    /// as `maintainer_can_modify` (app/api/serializer/pulls_dependency.rb:167).
    pub fn maintainer_can_modify(&self) -> bool {
        self.is_open() && self.fork_collab_allowed
    }

    /// Legacy `head` (pull_request.rb:607-609): `"owner:ref"`.
    pub fn head_label_qualified(&self) -> String {
        format!(
            "{}:{}",
            self.head.owner_login.as_deref().unwrap_or(""),
            self.head.ref_name
        )
    }

    /// Legacy `head_label` / `base_label` (pull_request.rb:612-630): qualified
    /// with the owner only for cross-repository pull requests.
    pub fn head_label(&self) -> String {
        label(&self.head, self.is_cross_repo())
    }

    pub fn base_label(&self) -> String {
        label(&self.base, self.is_cross_repo())
    }

    /// Legacy `set draft / ready`: `draft_state!` and `ready_state!` (pull_request.rb:1232-1240).
    pub fn set_draft(&mut self, draft: bool) {
        self.reviewable_state = if draft {
            ReviewableState::Draft
        } else {
            ReviewableState::Ready
        };
    }
}

fn label(side: &BranchSide, qualified: bool) -> String {
    if qualified {
        format!(
            "{}:{}",
            side.owner_login.as_deref().unwrap_or(""),
            side.ref_short()
        )
    } else {
        side.ref_short().to_owned()
    }
}

/// Input for opening a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewPullRequest {
    pub repo: RepoId,
    pub author: UserId,
    pub title: String,
    pub body: Option<String>,
    pub base: BranchSide,
    pub head: BranchSide,
    pub draft: bool,
    /// Legacy `maintainer_can_modify` request parameter.
    pub maintainer_can_modify: bool,
}

/// Facts the create validations read from git and other domains. The
/// service gathers them through ports; tests set them directly.
#[derive(Clone, Copy, Debug)]
pub struct CreateFacts {
    /// An open pull request with the same base/head refs and repositories exists
    /// (legacy `find_existing`, pull_request.rb:2661-2673).
    pub duplicate_open: bool,
    /// Legacy `commits_pending?`.
    pub commits_pending: bool,
    /// Legacy `common_ancestor_present?`.
    pub common_ancestor: bool,
    pub base_ref_exists: bool,
    pub head_ref_exists: bool,
    /// Legacy `base_repository.branch_being_renamed?(base_ref)`.
    pub base_being_renamed: bool,
    /// Legacy `head_repository.pushable_by?(issue.user)`, for `maintainer_can_modify`.
    pub head_pushable_by_author: bool,
}

impl Default for CreateFacts {
    fn default() -> Self {
        Self {
            duplicate_open: false,
            commits_pending: true,
            common_ancestor: true,
            base_ref_exists: true,
            head_ref_exists: true,
            base_being_renamed: false,
            head_pushable_by_author: true,
        }
    }
}

/// Legacy create validations, in declaration order (pull_request.rb:441-469,
/// then the issue's title/body validations, issue.rb:139-147).
///
/// Not ported (they need data this crate does not hold): content
/// authorization, interaction bans, the duplicate head-sha limit, advisory
/// workspace rules, and the `refs/heads/` prefix checks (behind the
/// `disallow_refs_heads_via_validation` flag, default off).
pub fn validate_new(new: &NewPullRequest, facts: CreateFacts) -> Result<(), PullError> {
    let mut errors = Vec::new();
    let head_ref = new.head.ref_name.as_str();
    let base_ref = new.base.ref_name.as_str();
    if head_ref.is_empty() {
        errors.push(FieldError::new("head_ref", "can't be blank"));
    }
    if base_ref.is_empty() {
        errors.push(FieldError::new("base_ref", "can't be blank"));
    }
    let cross_repo = new.head.repo != new.base.repo;
    let base_label = label(&new.base, cross_repo);
    let head_label = label(&new.head, cross_repo);
    // must_have_commits (pull_request.rb:4351-4357)
    if !facts.commits_pending {
        errors.push(FieldError::new(
            "base",
            format!("No commits between {base_label} and {head_label}"),
        ));
    }
    // must_have_common_ancestor (pull_request.rb:4360-4367)
    if !facts.common_ancestor {
        errors.push(FieldError::new(
            "base",
            format!("The {head_label} branch has no history in common with {base_label}"),
        ));
    }
    // duplicate_check (pull_request.rb:4494-4499)
    if facts.duplicate_open {
        errors.push(FieldError::new(
            "base",
            format!(
                "A pull request already exists for {}:{}.",
                new.head.owner_login.as_deref().unwrap_or(""),
                head_ref
            ),
        ));
    }
    // base_ref_is_not_being_renamed (pull_request.rb:4396-4402)
    if facts.base_being_renamed {
        errors.push(FieldError::new("base_ref", "is being renamed"));
    }
    // head_ref_is_real_branch (pull_request.rb:4405-4410)
    if !facts.head_ref_exists {
        errors.push(FieldError::new("head_ref", "must be a branch"));
    }
    // base_ref_is_real_branch (on create and when base_ref changes)
    if !facts.base_ref_exists {
        errors.push(FieldError::new("base_ref", "must be a branch"));
    }
    // head_ref_is_not_namespaced (pull_request.rb:4413-4419)
    if head_ref.starts_with("heads/") && !facts.head_ref_exists {
        errors.push(FieldError::new(
            "head",
            "must not include 'heads/' namespace",
        ));
    }
    // head_ref_is_not_from_merge_queue (pull_request.rb:4476-4482)
    if head_ref.starts_with(MERGE_QUEUE_BRANCH_PREFIX) {
        errors.push(FieldError::new("head", "must not be a merge queue branch"));
    }
    // valid_cross_repo_collab (pull_request.rb:5510-5522)
    if new.maintainer_can_modify {
        errors.extend(fork_collab_errors(
            cross_repo,
            new.head.repo.is_some(),
            facts.head_pushable_by_author,
        ));
    }
    errors.extend(validate_title(&new.title));
    errors.extend(validate_body(new.body.as_deref(), true));
    PullError::invalid(errors)
}

/// Legacy `valid_cross_repo_collab` when enabling `maintainer_can_modify`.
pub fn fork_collab_errors(
    cross_repo: bool,
    head_repo_present: bool,
    head_pushable_by_author: bool,
) -> Vec<FieldError> {
    if !cross_repo {
        vec![FieldError::new(
            "base",
            "Fork collab can only be enabled on cross-repo pull requests",
        )]
    } else if !head_repo_present {
        vec![FieldError::new(
            "base",
            "Fork collab can't be granted when the head repository is missing",
        )]
    } else if !head_pushable_by_author {
        vec![FieldError::new(
            "fork_collab",
            "Fork collab can't be granted by someone without permission",
        )]
    } else {
        Vec::new()
    }
}

/// Legacy issue title validations: presence, then bytesize (the bytesize
/// validator's default message reports `maximum / 4` characters,
/// lib/github/validations/bytesize.rb:27-31).
pub fn validate_title(title: &str) -> Vec<FieldError> {
    let mut errors = Vec::new();
    if title.trim().is_empty() {
        errors.push(FieldError::new("title", "can't be blank"));
    }
    if title.len() > TITLE_BYTESIZE_LIMIT {
        errors.push(FieldError::new(
            "title",
            format!(
                "is too long (maximum is {} characters)",
                TITLE_BYTESIZE_LIMIT / 4
            ),
        ));
    }
    errors
}

/// Legacy issue body validations (issue.rb:141-143). `on_create` adds the
/// character limit, which applies to new records only.
pub fn validate_body(body: Option<&str>, on_create: bool) -> Vec<FieldError> {
    let mut errors = Vec::new();
    let Some(body) = body.filter(|b| !b.trim().is_empty()) else {
        return errors;
    };
    if body.len() > BODY_BYTESIZE_LIMIT {
        errors.push(FieldError::new("body", "is too long"));
    }
    if on_create && body.chars().count() > BODY_CHAR_LIMIT {
        errors.push(FieldError::new(
            "body",
            format!("is too long (maximum is {BODY_CHAR_LIMIT} characters)"),
        ));
    }
    errors
}

/// Legacy change-base duplicate message
/// (packages/pull_requests/app/models/pull_request.rb:121).
pub fn change_base_duplicate_message(new_base_ref: &str, head_ref: &str) -> String {
    format!("A pull request already exists for base branch '{new_base_ref}' and head branch '{head_ref}'")
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    pub fn oid(c: char) -> Oid {
        Oid::new(&c.to_string().repeat(40)).unwrap()
    }

    pub fn repo(n: u64) -> RepoId {
        RepoId::new(n).unwrap()
    }

    pub fn side(repo_id: u64, owner: &str, r: &str, sha: char) -> BranchSide {
        BranchSide {
            repo: Some(repo(repo_id)),
            owner_login: Some(owner.into()),
            ref_name: r.into(),
            sha: oid(sha),
        }
    }

    pub fn new_pull() -> NewPullRequest {
        NewPullRequest {
            repo: repo(1),
            author: UserId(7),
            title: "Add feature".into(),
            body: Some("Body".into()),
            base: side(1, "octo", "main", 'a'),
            head: side(1, "octo", "feature", 'b'),
            draft: false,
            maintainer_can_modify: false,
        }
    }

    pub fn pull() -> PullRequest {
        let n = new_pull();
        PullRequest {
            id: PullRequestId(1),
            issue_id: IssueId(10),
            number: IssueNumber(42),
            repo: n.repo,
            author: n.author,
            title: n.title,
            body: n.body,
            base: n.base,
            head: n.head,
            reviewable_state: ReviewableState::Ready,
            issue_open: true,
            merged: None,
            fork_collab_allowed: false,
            mergeable: Some(true),
            merge_commit_sha: Some(oid('c')),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    fn errs(r: Result<(), PullError>) -> Vec<String> {
        match r {
            Ok(()) => vec![],
            Err(PullError::Validation(e)) => e.iter().map(FieldError::full_message).collect(),
            Err(e) => panic!("{e:?}"),
        }
    }

    #[test]
    fn duplicate_uses_the_legacy_message() {
        let facts = CreateFacts {
            duplicate_open: true,
            ..Default::default()
        };
        assert_eq!(
            errs(validate_new(&new_pull(), facts)),
            vec!["A pull request already exists for octo:feature."]
        );
    }

    #[test]
    fn title_and_body_rules() {
        let mut n = new_pull();
        n.title = "  ".into();
        n.body = Some("x".repeat(BODY_CHAR_LIMIT + 1));
        assert_eq!(
            errs(validate_new(&n, CreateFacts::default())),
            vec![
                "Title can't be blank",
                "Body is too long (maximum is 65536 characters)"
            ]
        );
        n.title = "t".repeat(1025);
        n.body = None;
        assert_eq!(
            errs(validate_new(&n, CreateFacts::default())),
            vec!["Title is too long (maximum is 256 characters)"]
        );
    }

    #[test]
    fn git_facts_and_ref_rules() {
        let mut n = new_pull();
        n.head.ref_name = "gh-readonly-queue/main/pr-1".into();
        let facts = CreateFacts {
            commits_pending: false,
            ..Default::default()
        };
        assert_eq!(
            errs(validate_new(&n, facts)),
            vec![
                "No commits between main and gh-readonly-queue/main/pr-1",
                "Head must not be a merge queue branch"
            ]
        );
    }

    #[test]
    fn fork_collab_needs_a_cross_repo_pull() {
        let mut n = new_pull();
        n.maintainer_can_modify = true;
        assert_eq!(
            errs(validate_new(&n, CreateFacts::default())),
            vec!["Fork collab can only be enabled on cross-repo pull requests"]
        );
        n.head = side(2, "fork", "feature", 'b');
        assert!(errs(validate_new(&n, CreateFacts::default())).is_empty());
    }

    #[test]
    fn state_and_labels() {
        let mut p = pull();
        assert_eq!(p.state(), PullState::Open);
        p.head = side(2, "fork", "refs/heads/topic", 'b');
        assert_eq!(p.head_label(), "fork:topic");
        assert_eq!(p.base_label(), "octo:main");
        p.fork_collab_allowed = true;
        assert!(p.maintainer_can_modify());
        p.issue_open = false;
        assert!(!p.maintainer_can_modify());
        assert_eq!(p.state(), PullState::Closed);
        p.merged = Some(Merged {
            by: UserId(1),
            merge_commit_sha: oid('d'),
            base_sha: oid('a'),
        });
        assert_eq!(p.state(), PullState::Merged);
    }
}
