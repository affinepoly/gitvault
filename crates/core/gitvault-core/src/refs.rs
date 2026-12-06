//! Ref updates (fundamental 01).

use crate::ids::RepoId;
use std::fmt;

/// Full ref name, such as `refs/heads/main`. Validated against git's rules
/// (a practical subset: no control characters, spaces, `..`, `@{`, `\`, `~^:?*[`,
/// no leading `-` or `/`, no trailing `/`, `.` or `.lock`, no empty components).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RefName(String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefNameError {
    Empty,
    TooLong,
    Invalid(&'static str),
}

impl fmt::Display for RefNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "ref name is empty"),
            Self::TooLong => write!(f, "ref name exceeds 1024 bytes"),
            Self::Invalid(why) => write!(f, "invalid ref name: {why}"),
        }
    }
}

impl std::error::Error for RefNameError {}

impl RefName {
    /// Schema column `ref_pushes.ref` is varbinary(1024).
    pub const MAX_BYTES: usize = 1024;

    pub fn new(raw: &str) -> Result<Self, RefNameError> {
        if raw.is_empty() {
            return Err(RefNameError::Empty);
        }
        if raw.len() > Self::MAX_BYTES {
            return Err(RefNameError::TooLong);
        }
        if raw.starts_with('/') || raw.ends_with('/') || raw.starts_with('-') {
            return Err(RefNameError::Invalid("leading or trailing '/' or leading '-'"));
        }
        if raw.ends_with('.') || raw.ends_with(".lock") {
            return Err(RefNameError::Invalid("ends with '.' or '.lock'"));
        }
        if raw.contains("..") || raw.contains("@{") || raw.contains("//") {
            return Err(RefNameError::Invalid("contains '..', '@{' or '//'"));
        }
        for c in raw.chars() {
            let bad = c.is_control() || matches!(c, ' ' | '~' | '^' | ':' | '?' | '*' | '[' | '\\');
            if bad {
                return Err(RefNameError::Invalid("contains a forbidden character"));
            }
        }
        for component in raw.split('/') {
            if component.starts_with('.') {
                return Err(RefNameError::Invalid("component starts with '.'"));
            }
        }
        Ok(Self(raw.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RefName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Git object id: 40 (SHA-1) or 64 (SHA-256) lowercase hex characters.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Oid(String);

impl Oid {
    pub fn new(raw: &str) -> Option<Self> {
        let ok = matches!(raw.len(), 40 | 64)
            && raw.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        ok.then(|| Self(raw.to_owned()))
    }

    /// The all-zero oid git uses to mean "no ref" (create or delete).
    pub fn is_zero(&self) -> bool {
        self.0.bytes().all(|b| b == b'0')
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Type of the object a ref points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectType {
    Commit,
    Tag,
    Tree,
    Blob,
}

impl ObjectType {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "commit" => Some(Self::Commit),
            "tag" => Some(Self::Tag),
            "tree" => Some(Self::Tree),
            "blob" => Some(Self::Blob),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Tag => "tag",
            Self::Tree => "tree",
            Self::Blob => "blob",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateRefError {
    InvalidOid,
    NoOp,
}

impl fmt::Display for UpdateRefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidOid => write!(f, "oid must be 40 or 64 lowercase hex characters"),
            Self::NoOp => write!(f, "old and new oid are equal; nothing to update"),
        }
    }
}

impl std::error::Error for UpdateRefError {}

/// The command at the center of fundamental 01. It is the only way ref state changes.
/// `expected_old` is the compare-and-swap precondition; the git write fails if the
/// ref has moved, and nothing is written to the database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateRef {
    pub repo: RepoId,
    pub name: RefName,
    pub expected_old: Oid,
    pub new: Oid,
    /// Where the write comes from. [`WriteOrigin::Direct`] unless trusted
    /// domain code (pull request merging) says otherwise; HTTP input must
    /// never set it.
    pub origin: WriteOrigin,
}

/// Where a ref write comes from, for the rules that treat pull request
/// merges differently (legacy `Git::Branch::Update#pull_request`, set by
/// `PullRequest#merge`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum WriteOrigin {
    /// A direct ref write (API or push).
    #[default]
    Direct,
    /// The base branch update of a pull request merge.
    PullRequestMerge(PullRequestMerge),
}

/// What the rules need to know about a pull request being merged. The
/// pull request domain computes it (`gitvault-pulls` `reviews`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequestMerge {
    pub number: u64,
    /// The pull request head commit. With the base tip it stands in for the
    /// parents of legacy's test merge commit (`rule_commit`) when status
    /// checks are evaluated.
    pub head: Oid,
    /// The review decision for the base branch's pull request policy
    /// (legacy `PullRequestReviewRule#check_reviews`).
    pub review: ReviewVerdict,
    /// Every non-pending conversation thread is resolved (legacy
    /// `ThreadResolutionRule#all_pull_request_review_threads_resolved?`).
    pub threads_resolved: bool,
}

/// The pull request review decision as the `pull_request` rule sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewVerdict {
    /// `rules_fulfilled?`: approved, or no approval required for a non-draft
    /// pull request.
    Fulfilled,
    /// Not fulfilled; `message` is the decision's legacy reason message.
    NotFulfilled { message: String },
}

impl UpdateRef {
    /// Validates a command. Authorization and branch rules are checked later, in the service layer.
    pub fn new(repo: RepoId, name: RefName, expected_old: Oid, new: Oid) -> Result<Self, UpdateRefError> {
        if expected_old == new {
            return Err(UpdateRefError::NoOp);
        }
        Ok(Self { repo, name, expected_old, new, origin: WriteOrigin::Direct })
    }

    /// Sets where the write comes from.
    pub fn with_origin(mut self, origin: WriteOrigin) -> Self {
        self.origin = origin;
        self
    }

    /// The pull request being merged, if this write is a merge.
    pub fn pull_request_merge(&self) -> Option<&PullRequestMerge> {
        match &self.origin {
            WriteOrigin::PullRequestMerge(m) => Some(m),
            WriteOrigin::Direct => None,
        }
    }

    /// Creates a ref: the old value is the zero oid.
    pub fn is_create(&self) -> bool {
        self.expected_old.is_zero()
    }

    /// Deletes a ref: the new value is the zero oid.
    pub fn is_delete(&self) -> bool {
        self.new.is_zero()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";
    const Z: &str = "0000000000000000000000000000000000000000";

    #[test]
    fn accepts_common_ref_names() {
        for ok in ["refs/heads/main", "refs/heads/feature/x-1", "refs/tags/v1.2.3"] {
            assert!(RefName::new(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn rejects_bad_ref_names() {
        for bad in [
            "", "/refs", "refs/", "refs//x", "refs/a..b", "refs/a b", "refs/a.lock",
            "refs/.hidden", "refs/x@{1}", "-x", "refs/a~1", "refs/a\\b",
        ] {
            assert!(RefName::new(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn rejects_overlong_ref_name() {
        let long = format!("refs/heads/{}", "a".repeat(RefName::MAX_BYTES));
        assert_eq!(RefName::new(&long), Err(RefNameError::TooLong));
    }

    #[test]
    fn oid_must_be_lowercase_hex_of_valid_length() {
        assert!(Oid::new(A).is_some());
        assert!(Oid::new(&"a".repeat(64)).is_some());
        assert!(Oid::new("ABCDEF").is_none());
        assert!(Oid::new(&"a".repeat(39)).is_none());
        assert!(Oid::new(&"g".repeat(40)).is_none());
    }

    #[test]
    fn update_ref_rejects_noop() {
        let repo = RepoId::new(1).unwrap();
        let name = RefName::new("refs/heads/main").unwrap();
        let a = Oid::new(A).unwrap();
        assert_eq!(UpdateRef::new(repo, name, a.clone(), a), Err(UpdateRefError::NoOp));
    }

    #[test]
    fn create_and_delete_are_detected_from_zero_oid() {
        let repo = RepoId::new(1).unwrap();
        let name = RefName::new("refs/heads/topic").unwrap();
        let zero = Oid::new(Z).unwrap();
        let a = Oid::new(A).unwrap();
        let b = Oid::new(B).unwrap();

        let create = UpdateRef::new(repo, name.clone(), zero.clone(), a.clone()).unwrap();
        assert!(create.is_create() && !create.is_delete());

        let delete = UpdateRef::new(repo, name.clone(), a.clone(), zero).unwrap();
        assert!(delete.is_delete() && !delete.is_create());

        let update = UpdateRef::new(repo, name, a, b).unwrap();
        assert!(!update.is_create() && !update.is_delete());
    }
}
