//! `gitvault-api-commit-comments`: commit comments and their reactions.
//!
//! Only `gitvault_api_commit_comments::common` is mounted (the
//! `comments/...` routes); the per-commit list and create are reached from
//! `crate::routes::commit_splat` through `super::commit_comments_list` and
//! `super::commit_comments_create`, so the crate's own `commits/{*ref}`
//! catch-all (which would conflict with that dispatcher) stays unmounted.
//!
//! Legacy reads `contents` for these routes, which is what the crate's
//! `ReadRefs` / `WriteRef` checks read for fine-grained tokens; the
//! credential layer (`Perm::Contents`) adds `oauth_allows_access?` for
//! classic writes (the crate's `ReadRefs` passes any classic token on a
//! public repository).

use gitvault_api_commit_comments::gitvault_commit_comments::memory::MemCommitComments;
use gitvault_api_commit_comments::gitvault_commit_comments::model::WriteFacts;
use gitvault_api_commit_comments::{CommentLookups, CommitCommentSettings, CommitCommentsBackend, CommitResolver, WriteKind};
use gitvault_api_timeline::gitvault_timeline::association::AuthorAssociation;
use gitvault_api_timeline::gitvault_timeline::ids::UserId;
use gitvault_core::error::StorageError;
use gitvault_core::ports::RepoInfo;
use gitvault_git::compare::CompareReader;

use super::discussions::author_association;
use crate::mount::people::simple_user_json;
use crate::state::{Core, Full};

pub fn settings(core: &Core) -> CommitCommentSettings {
    CommitCommentSettings {
        web_base: Some(core.config.web_base.clone()),
        help_url: core.config.docs_base.clone(),
        ..CommitCommentSettings::default()
    }
}

fn user_text(full: &Full, id: u64) -> Option<String> {
    let v = simple_user_json(full, id);
    (!v.is_null()).then(|| v.to_string())
}

impl CommitResolver for Full {
    async fn resolve<'a>(&'a self, repo: &'a RepoInfo, rev: &'a str) -> Result<Option<String>, StorageError> {
        match self.core.git.resolve_commit(repo.id, rev).await {
            Ok(oid) => Ok(oid.map(|o| o.as_str().to_owned())),
            Err(e) => Err(StorageError::Other(format!("git: {e:?}"))),
        }
    }
}

impl CommentLookups for Full {
    async fn user_hash(&self, user: Option<UserId>) -> Option<String> {
        user.and_then(|u| user_text(self, u.0))
    }
    async fn simple_user_hash(&self, user: UserId) -> Option<String> {
        user_text(self, user.0)
    }
    async fn author_association<'a>(
        &'a self,
        repo: &'a RepoInfo,
        author: Option<UserId>,
        _viewer: Option<UserId>,
    ) -> AuthorAssociation {
        match author.map(|a| author_association(self, repo.id, a.0)) {
            Some("OWNER") => AuthorAssociation::Owner,
            Some("COLLABORATOR") => AuthorAssociation::Collaborator,
            _ => AuthorAssociation::None,
        }
    }
    /// Email verification is not modelled.
    async fn must_verify_email(&self, _user: UserId) -> bool {
        false
    }
    /// Spam flags are not modelled.
    async fn is_spammy(&self, _user: UserId) -> bool {
        false
    }
    /// Blocks, interaction limits and commit locks are not modelled.
    async fn write_facts<'a>(&'a self, _repo: &'a RepoInfo, _actor: UserId, _commit_id: &'a str, _kind: WriteKind) -> WriteFacts {
        WriteFacts::default()
    }
}

impl CommitCommentsBackend for Full {
    type Api = Full;
    type Comments = MemCommitComments;
    type Commits = Full;
    type Lookups = Full;

    fn api(&self) -> &Full {
        self
    }
    fn comments(&self) -> &MemCommitComments {
        &self.collab.commit_comments
    }
    fn commits(&self) -> &Full {
        self
    }
    fn lookups(&self) -> &Full {
        self
    }
    fn settings(&self) -> &CommitCommentSettings {
        &self.collab.commit_comment_settings
    }
    fn now(&self) -> i64 {
        Full::now(self)
    }
}
