//! Gist records (`packages/gists/app/models/gist.rb`, `gist_comment.rb`,
//! `gist_star.rb`).

use gitvault_core::ids::RepoId;
use gitvault_core::refs::Oid;

/// Legacy `Gist::MAX_PUBLIC_GISTS_TO_PAGINATE` (`gist.rb:37`).
pub const MAX_PUBLIC_GISTS_TO_PAGINATE: u64 = 3_000;

/// Fallback default branch (`Gist#gist_repo_default_branch`, `gist.rb:1678`:
/// `user&.default_new_repo_branch || "main"`).
pub const DEFAULT_BRANCH: &str = "main";

/// A gist row (`gists` table).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gist {
    /// Database id (`gists.id`).
    pub id: u64,
    /// The public identifier (`gists.repo_name`), a random hex string
    /// (`Gist.generate_unique_repo_name`, `gist.rb:332`). The API calls it `id`.
    pub repo_name: String,
    /// The id the gist's git repository is stored under. Gist repositories
    /// live in their own namespace (`gist/<repo_name>`, `gist.rb:712`); the
    /// locator for this id must not overlap repository ids.
    pub repo_id: RepoId,
    /// `gists.user_id`; `None` for anonymous gists.
    pub owner_id: Option<u64>,
    /// `gists.public`. Secret gists are reachable by anyone with the id.
    pub public: bool,
    pub description: Option<String>,
    /// `gists.parent_id` for forks.
    pub parent_id: Option<u64>,
    /// The branch holding the files (`Gist#default_branch`).
    pub default_branch: String,
    /// `gists.comments_enabled`.
    pub comments_enabled: bool,
    /// Unix seconds.
    pub created_at: i64,
    pub updated_at: i64,
}

impl Gist {
    /// `Gist#visibility` (`gist.rb:1002`).
    pub fn visibility(&self) -> &'static str {
        if self.public {
            "public"
        } else {
            "secret"
        }
    }

    /// `Gist#ownership` (`gist.rb:643`).
    pub fn ownership(&self) -> &'static str {
        if self.owner_id.is_none() {
            "anonymous"
        } else {
            "owned"
        }
    }

    pub fn is_fork(&self) -> bool {
        self.parent_id.is_some()
    }

    /// The fully qualified branch name.
    pub fn branch_ref(&self) -> String {
        format!("refs/heads/{}", self.default_branch)
    }
}

/// Fields of a gist about to be inserted; the store assigns `id`,
/// `repo_name` and `repo_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewGist {
    pub owner_id: Option<u64>,
    pub public: bool,
    pub description: Option<String>,
    pub parent_id: Option<u64>,
    pub default_branch: String,
    pub now: i64,
}

/// A file in a gist at some revision, with its content cut to the read
/// budget (see [`crate::files`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GistFile {
    pub name: String,
    /// Blob oid.
    pub oid: Oid,
    /// Full size in bytes.
    pub size: u64,
    /// Content as loaded; shorter than `size` when truncated.
    pub data: Vec<u8>,
    pub truncated: bool,
}

impl GistFile {
    /// `TreeEntry#binary?`: legacy tests the first `MAX_BINARY_TEST_SIZE`
    /// bytes (`gist.rb:53`, `:969`) for a NUL byte or invalid UTF-8.
    pub fn is_binary(&self) -> bool {
        let head = &self.data[..self.data.len().min(crate::files::MAX_BINARY_TEST_SIZE)];
        if head.contains(&0) {
            return true;
        }
        match std::str::from_utf8(head) {
            Ok(_) => false,
            // A multibyte character cut at the end of the window is fine.
            Err(e) => e.error_len().is_some(),
        }
    }
}

/// One commit in a gist's history (`gist_history`,
/// `app/api/serializer/gists_dependency.rb`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub oid: Oid,
    pub author_name: String,
    pub author_email: String,
    /// Authored time, Unix seconds.
    pub authored_at: i64,
    /// `change_status`; `None` when the stats were not computed.
    pub stats: Option<ChangeStats>,
}

/// `commit_stats` (`gists_dependency.rb`): additions and deletions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeStats {
    pub additions: u64,
    pub deletions: u64,
}

impl ChangeStats {
    pub fn total(&self) -> u64 {
        self.additions + self.deletions
    }
}

/// A gist comment (`gist_comment.rb`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GistComment {
    pub id: u64,
    pub gist_id: u64,
    pub user_id: u64,
    pub body: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What the domain needs to know about a user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GistUser {
    pub id: u64,
    pub login: String,
    /// `User#default_new_repo_branch`, if set.
    pub default_branch: Option<String>,
    /// `!User#must_verify_email?`.
    pub verified_email: bool,
    /// The commit author email used for this user's gist commits.
    pub email: String,
}

/// A page request: 1-based page, items per page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub page: u64,
    pub per_page: u64,
}

impl Page {
    pub fn offset(&self) -> usize {
        ((self.page.max(1) - 1) * self.per_page) as usize
    }
}

/// Which gists a listing returns. Every listing is active, not spammy and
/// ordered newest first (`most_recent`: `gists.id DESC`, `gist.rb:115`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListFilter {
    /// `user.gists`.
    pub owner: Option<u64>,
    /// `user.starred_gists`.
    pub starred_by: Option<u64>,
    /// `forks` of this gist.
    pub fork_of: Option<u64>,
    /// `are_public`.
    pub public_only: bool,
    /// `since` scope: `updated_at >= since` (`gist.rb:116`).
    pub since: Option<i64>,
}
